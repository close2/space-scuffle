//! A second batch of `StarCraft` II 5.0.14 gaps in orders, abilities and weapons, end to end (plan
//! `2026-12-13-sc2-ability-mode-and-slop-gaps`, §7).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, the properties of the batch's
//! latent work packages:
//! - P-1 (WP1): the removed `CloakToggle` variant is refused by the loader.
//! - P-2, P-3 (WP2): Smart Servos re-times the Viking analogue's switches and its landing glide,
//!   and the loader refuses a glide re-timing that could leave the channel or the mode's landing.
//! - P-6 (WP3): Neural Parasite from burrow. P-7 (re-execution, Amendment 1) and B-364 are in
//!   `graviton_beam_tests.rs`, beside the scratch channel they reuse.
//! - P-10, P-11 (WP4): the Drone analogue brakes to rest before it burrows.
//! - P-12 (WP5): the Warp Gate analogue's back morph holds the Gateway's automatic morph off.
//! - P-8, P-9 (WP6): Neural Parasite's tentacle flies its mover's two phases; Fungal Growth's
//!   missile keeps its constant speed; the loader checks a spell missile's phases.
//! - P-14 (WP7): the release check reads each weapon's own `RangeSlop` (P-13, the census, is in
//!   `runtime_catalog_tests.rs`).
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
use sim_core::effects::state::ActiveMissile;
use sim_core::world::channels::ChannelEnd;
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilitySource, EffectContext, EffectTarget, EntityId, ModeDirection,
    PlayerId, RenderSnapshot, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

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
        match_rules: sim_fixtures::MATCH_RULES_RON,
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

/// A cast order of `unit`'s ability `index` on `target`.
fn cast_on(index: u8, target: EntityId) -> UnitOrder {
    UnitOrder::CastAbility {
        ability_index: index,
        target_pos: None,
        target_entity: Some(target),
    }
}

/// Why `caster`'s channel ended in the last tick, if it did.
fn ended(world: &SimWorld, caster: EntityId) -> Option<ChannelEnd> {
    world
        .channel_ends()
        .iter()
        .find(|record| record.caster == caster)
        .map(|record| record.reason)
}

/// The unit `caster`'s channel holds, if it channels.
fn channel_target(world: &SimWorld, caster: EntityId) -> Option<EntityId> {
    world
        .entities
        .get(&caster)
        .and_then(|entity| entity.channel)
        .map(|channel| channel.target)
}

const INFESTOR: &str = "mycelium_shaman";
const PARASITE: &str = "Neural Parasite";

/// A world with blue's Infestor analogue burrowed at (20.5, 20.5) with full energy, Burrow and
/// Neural Parasite researched, and red's Zergling analogue holding 5 east of it; both ids.
fn burrowed_infestor() -> (SimWorld, EntityId, EntityId) {
    let mut world = world(7);
    for research in ["burrow", "neural_parasite"] {
        world
            .research_upgrade(BLUE, research)
            .expect("the research completes");
    }
    let infestor = world
        .spawn_unit(kind(&world, INFESTOR), BLUE, at(20.5, 20.5))
        .expect("spawned");
    world.entities.get_mut(&infestor).expect("spawned").energy = SimScalar::from_num(200);
    let burrow = UnitOrder::SwitchMode {
        ability_index: switch_index(&world, infestor, "burrowed"),
        direction: ModeDirection::Enter,
        target: None,
    };
    step_with(&mut world, vec![command(BLUE, infestor, burrow, false)]);
    for _ in 0..30 {
        step(&mut world);
    }
    assert_eq!(
        world.entities[&infestor].active_mode.as_deref(),
        Some("burrowed")
    );
    let zergling = world
        .spawn_unit(kind(&world, "razor_mantis"), RED, at(25.5, 20.5))
        .expect("spawned");
    hold(&mut world, zergling);
    // One tick computes vision, which a cast on an enemy needs.
    step(&mut world);
    (world, infestor, zergling)
}

/// Casts Neural Parasite from blue's burrowed Infestor analogue on the Zergling analogue and
/// steps until the tentacle lands (the target changes hands).
fn burrowed_take(world: &mut SimWorld, infestor: EntityId, zergling: EntityId) {
    let index = ability_index(world, infestor, PARASITE);
    step_with(
        world,
        vec![command(BLUE, infestor, cast_on(index, zergling), false)],
    );
    assert_eq!(
        channel_target(world, infestor),
        Some(zergling),
        "the cast commits"
    );
    let landed = (0..60).any(|_| {
        step(world);
        world.entities[&zergling].owner == BLUE
    });
    assert!(landed, "the tentacle lands");
    assert_eq!(
        world.entities[&infestor].active_mode.as_deref(),
        Some("burrowed"),
        "cast from burrow"
    );
}

/// P-6 (WP3, B-69): a burrowed Infestor analogue casts Neural Parasite on a Zergling analogue
/// in range and holds it; a queued Unburrow waits for the channel, a non-queued one ends it at
/// once (`Ordered`; Q0218 U-50); Fungal Growth and Microbial Shroud stay refused while burrowed.
#[test]
fn burrowed_neural_parasite() {
    let (mut world, infestor, zergling) = burrowed_infestor();
    for name in ["Fungal Growth", "Microbial Shroud"] {
        let index = ability_index(&world, infestor, name);
        assert!(
            !world.would_accept_cast_order(infestor, index, Some(at(25.5, 20.5)), None),
            "{name} is refused while burrowed"
        );
    }
    burrowed_take(&mut world, infestor, zergling);
    let unburrow = UnitOrder::SwitchMode {
        ability_index: switch_index(&world, infestor, "burrowed"),
        direction: ModeDirection::Leave,
        target: None,
    };
    step_with(
        &mut world,
        vec![command(BLUE, infestor, unburrow.clone(), true)],
    );
    for _ in 0..10 {
        step(&mut world);
    }
    assert_eq!(
        channel_target(&world, infestor),
        Some(zergling),
        "a queued unburrow waits"
    );
    assert_eq!(world.entities[&zergling].owner, BLUE, "still held");
    assert_eq!(
        world.entities[&infestor].active_mode.as_deref(),
        Some("burrowed")
    );

    let (mut world, infestor, zergling) = burrowed_infestor();
    burrowed_take(&mut world, infestor, zergling);
    step_with(&mut world, vec![command(BLUE, infestor, unburrow, false)]);
    assert_eq!(ended(&world, infestor), Some(ChannelEnd::Ordered));
    assert_eq!(world.entities[&zergling].owner, RED, "control returns");
}

/// The `abilities` of `slug`'s `burrowed` mode in the shipped catalogs, derived rows included.
fn burrowed_abilities(slug: &str) -> sim_types::StanceAbilities {
    let catalogs = sim_fixtures::shipped_catalogs();
    let arch = catalogs.units.get_by_slug(slug).expect("a shipped row");
    arch.get_mode("burrowed")
        .expect("a burrowed mode")
        .abilities
        .clone()
}

/// P-17 (WP3 part): the Nocturne Coven twin of the Infestor analogue carries its burrowed
/// stance's ability list, Neural Parasite only.
#[test]
fn the_coven_twin_casts_neural_parasite_from_burrow() {
    let source = burrowed_abilities(INFESTOR);
    assert_eq!(
        source,
        sim_types::StanceAbilities::Only(vec![PARASITE.to_owned()])
    );
    assert_eq!(burrowed_abilities("necro_acolyte"), source);
}

const DRONE: &str = "nectar_worker";

/// Blue's Drone analogue walking east at full speed (40 ticks into a long move), Burrow
/// researched; the world and the unit.
fn walking_drone(seed: u64) -> (SimWorld, EntityId) {
    let mut world = world(seed);
    world
        .research_upgrade(BLUE, "burrow")
        .expect("the research completes");
    let drone = world
        .spawn_unit(kind(&world, DRONE), BLUE, at(8.5, 30.5))
        .expect("spawned");
    let go = UnitOrder::Move {
        target: at(60.5, 30.5),
    };
    step_with(&mut world, vec![command(BLUE, drone, go, false)]);
    for _ in 0..40 {
        step(&mut world);
    }
    (world, drone)
}

/// The order to enter `unit`'s burrowed mode.
fn burrow(world: &SimWorld, unit: EntityId) -> UnitOrder {
    UnitOrder::SwitchMode {
        ability_index: switch_index(world, unit, "burrowed"),
        direction: ModeDirection::Enter,
        target: None,
    }
}

/// The ticks the braking law of `CastStart::WaitForRest` glides a unit at `speed` with
/// `deceleration` before it halts: every tick whose speed at its start, less one tick's
/// braking, is still above zero.
fn braking_ticks(speed: SimScalar, deceleration: SimScalar) -> u32 {
    let mut left = speed;
    let mut ticks = 0;
    while left.saturating_sub(deceleration) > SimScalar::ZERO {
        left = left.saturating_sub(deceleration);
        ticks += 1;
    }
    ticks
}

/// P-10 (WP4, B-362): a Drone analogue at full speed ordered to burrow brakes at its
/// deceleration with the switch held at its queue's front and no goal, and its channel starts on
/// the tick the braking law brings it to rest, not on the order's; a still one channels at once,
/// as does a Siege Tank analogue ordered to siege on the move (its stance brakes within a tick).
#[test]
fn drone_waits_to_stop() {
    let (mut world, drone) = walking_drone(17);
    let speed = world.entities[&drone].own_velocity.length();
    let arch = world.catalog.get(kind(&world, DRONE)).expect("registered");
    let deceleration = arch.default_locomotion().deceleration;
    assert!(
        speed > deceleration,
        "it is moving faster than one tick's braking"
    );
    let expected = braking_ticks(speed, deceleration);
    assert!(
        expected >= 15,
        "the analogue brakes over many ticks: {expected}"
    );
    let order = burrow(&world, drone);
    step_with(&mut world, vec![command(BLUE, drone, order.clone(), false)]);
    let mut braked = 0;
    let mut last = speed;
    while world.entities[&drone].channeling_remaining_ticks == 0 {
        let entity = &world.entities[&drone];
        assert_eq!(
            entity.order_queue.front(),
            Some(&order),
            "the switch is held"
        );
        let now = entity.own_velocity.length();
        assert!(now < last, "it brakes: {now} after {last}");
        last = now;
        braked += 1;
        assert!(braked < 60, "it comes to rest");
        step(&mut world);
    }
    assert_eq!(braked, expected, "it channels on the tick it comes to rest");

    // A still Drone analogue channels on the order's tick.
    let mut world = self::world(17);
    world
        .research_upgrade(BLUE, "burrow")
        .expect("the research completes");
    let still = world
        .spawn_unit(kind(&world, DRONE), BLUE, at(8.5, 30.5))
        .expect("spawned");
    let order = burrow(&world, still);
    step_with(&mut world, vec![command(BLUE, still, order, false)]);
    assert!(world.entities[&still].channeling_remaining_ticks > 0);

    // A Siege Tank analogue sieges on the order's tick, on the move.
    let mut world = self::world(17);
    let tank = world
        .spawn_unit(kind(&world, "railgun_crawler"), BLUE, at(8.5, 30.5))
        .expect("spawned");
    let go = UnitOrder::Move {
        target: at(60.5, 30.5),
    };
    step_with(&mut world, vec![command(BLUE, tank, go, false)]);
    for _ in 0..40 {
        step(&mut world);
    }
    assert!(world.entities[&tank].own_velocity.length() > SimScalar::ZERO);
    let siege = UnitOrder::SwitchMode {
        ability_index: switch_index(&world, tank, "siege_mode"),
        direction: ModeDirection::Enter,
        target: None,
    };
    step_with(&mut world, vec![command(BLUE, tank, siege, false)]);
    assert!(world.entities[&tank].channeling_remaining_ticks > 0);
}

/// P-11 (WP4, Q0218 U-47): a non-queued Move given to a braking Drone analogue replaces the
/// held burrow, and no channel starts; a queued Move waits behind it, and the burrow channels.
#[test]
fn drone_held_switch_replaced() {
    let (mut world, drone) = walking_drone(19);
    let order = burrow(&world, drone);
    step_with(&mut world, vec![command(BLUE, drone, order.clone(), false)]);
    step(&mut world);
    let back = UnitOrder::Move {
        target: at(4.5, 30.5),
    };
    step_with(&mut world, vec![command(BLUE, drone, back.clone(), false)]);
    for _ in 0..40 {
        assert_eq!(world.entities[&drone].channeling_remaining_ticks, 0);
        step(&mut world);
    }
    assert_eq!(world.entities[&drone].active_mode, None, "never burrowed");

    let (mut world, drone) = walking_drone(19);
    step_with(&mut world, vec![command(BLUE, drone, order.clone(), false)]);
    step(&mut world);
    step_with(&mut world, vec![command(BLUE, drone, back.clone(), true)]);
    assert_eq!(
        world.entities[&drone]
            .order_queue
            .iter()
            .collect::<Vec<_>>(),
        [&order, &back],
        "the move waits behind the held burrow"
    );
    let channelled = (0..60).any(|_| {
        step(&mut world);
        world.entities[&drone].channeling_remaining_ticks > 0
    });
    assert!(channelled, "the burrow channels");
}

/// P-17 (WP4 part): the Nocturne Coven twin of the Drone analogue brakes and burrows as its
/// source does (the wait follows from data: the same locomotion, and a burrow that does not
/// glide).
#[test]
fn the_coven_drone_twin_waits_to_stop() {
    let catalogs = sim_fixtures::shipped_catalogs();
    let source = catalogs.units.get_by_slug(DRONE).expect("a shipped row");
    let twin = catalogs
        .units
        .get_by_slug("ghoul_thrall")
        .expect("a derived row");
    assert_eq!(twin.default_locomotion(), source.default_locomotion());
    let glides = |arch: &sim_core::UnitArchetype| {
        arch.get_mode("burrowed")
            .expect("a burrowed mode")
            .glides_to_rest
    };
    assert!(!glides(source));
    assert!(!glides(twin));
}

/// The effect context of a spell cast by `caster` at `target`, launched from the caster.
fn cast_context(world: &SimWorld, caster: EntityId, target: EffectTarget) -> EffectContext {
    let entity = &world.entities[&caster];
    EffectContext {
        owner: entity.owner,
        caster: Some(caster),
        ability: AbilitySource::default(),
        origin: entity.position,
        source_point: entity.position,
        target,
        cast_point: None,
    }
}

/// The one live spell missile of `world`.
fn the_missile(world: &SimWorld) -> Option<ActiveMissile> {
    world.effects().missiles().first().copied()
}

/// The impact tick of a tentacle flying `path` world units to a still target, counted from
/// the launch by the phase law of §2.2 rule 6 in the simulation's fixed point: each tick first
/// enters phase 1 once 4.5 has been flown, then flies the mean of its two speeds, and impacts
/// when the path left is at most that step.
fn tentacle_impact_tick(path: SimScalar) -> u32 {
    let acceleration = SimScalar::from_num(0.06272);
    let (mut speed, mut flown, mut max) =
        (SimScalar::ZERO, SimScalar::ZERO, SimScalar::from_num(0.672));
    (1..1000)
        .find(|_| {
            if flown >= SimScalar::from_num(4.5) {
                max = SimScalar::from_num(2.24);
            }
            let next = (speed + acceleration).min(max);
            let step = (speed + next) / 2;
            if path - flown <= step {
                return true;
            }
            flown += step;
            speed = next;
            false
        })
        .expect("invariant: the law reaches any path below 1000 ticks")
}

/// P-8 (WP6, D-8, B-325): Neural Parasite's tentacle starts at rest, gains 0.06272 a tick to
/// 0.672 until it has flown 4.5, then gains 0.06272 a tick to 2.24; it reaches a still target
/// 9 away (edge path) on the tick the phase law gives.
#[test]
fn tentacle_two_phases() {
    let mut world = world(23);
    let infestor = world
        .spawn_unit(kind(&world, "mycelium_shaman"), BLUE, at(10.0, 20.0))
        .expect("a free spot");
    let target_kind = kind(&world, "pulse_bot");
    let radius = world
        .catalog
        .get(target_kind)
        .expect("listed")
        .collision_radius;
    let path = SimScalar::from_num(9);
    let target_at = SimVec2::new(
        SimScalar::from_num(10) + path + radius,
        SimScalar::from_num(20),
    );
    let target = world
        .spawn_unit(target_kind, RED, target_at)
        .expect("a free spot");
    hold(&mut world, infestor);
    hold(&mut world, target);
    step(&mut world);
    let root = world
        .catalog
        .spells()
        .effect_id("neural_parasite")
        .expect("a shipped effect");
    let context = cast_context(&world, infestor, EffectTarget::Unit(target));
    world.run_effect(root, context);
    let launched = the_missile(&world).expect("the tentacle is launched");
    assert_eq!(launched.speed, SimScalar::ZERO, "at rest");
    let acceleration = SimScalar::from_num(0.06272);
    let (mut previous, mut ticks) = (launched, 0_u32);
    while let Some(missile) = {
        step(&mut world);
        ticks += 1;
        the_missile(&world)
    } {
        let max = if missile.phase == 0 { 0.672 } else { 2.24 };
        let expected = (previous.speed + acceleration).min(SimScalar::from_num(max));
        assert_eq!(
            missile.speed, expected,
            "tick {ticks}: one tick's gain, capped"
        );
        assert_eq!(
            missile.phase,
            u8::from(previous.flown >= SimScalar::from_num(4.5)),
            "tick {ticks}: phase 1 once 4.5 has been flown"
        );
        previous = missile;
        assert!(ticks < 100, "the tentacle arrives");
    }
    assert!(previous.phase == 1 && previous.speed > SimScalar::from_num(0.672));
    assert_eq!(
        ticks,
        tentacle_impact_tick(path),
        "the impact tick of the law"
    );
}

/// P-9 (WP6): Fungal Growth's missile keeps its constant 0.672 a tick from its launch and carries
/// no flight state.
#[test]
fn fungal_missile_unchanged() {
    let mut world = world(29);
    let infestor = world
        .spawn_unit(kind(&world, "mycelium_shaman"), BLUE, at(10.0, 20.0))
        .expect("a free spot");
    hold(&mut world, infestor);
    step(&mut world);
    let root = world
        .catalog
        .spells()
        .effect_id("fungal_growth")
        .expect("a shipped effect");
    let context = cast_context(&world, infestor, EffectTarget::Point(at(19.0, 20.0)));
    world.run_effect(root, context);
    let mut x = the_missile(&world).expect("launched").position.x;
    while let Some(missile) = {
        step(&mut world);
        the_missile(&world)
    } {
        assert_eq!(
            missile.position.x - x,
            SimScalar::from_num(0.672),
            "constant speed"
        );
        assert_eq!(
            (missile.speed, missile.flown, missile.phase),
            (SimScalar::ZERO, SimScalar::ZERO, 0)
        );
        x = missile.position.x;
    }
}

/// D-8's validation: a spell missile sets exactly one of `speed` and `phases`, and its phases
/// follow the weapon missile's rules (an end on every phase but the last, none on the last, no
/// throw or turn).
#[test]
fn spell_missile_phases_are_validated() {
    let phase = "(speed: None, acceleration: 0.1, max_speed: 1.0, ends: Some(Flown(2.0)))";
    let last = "(speed: None, acceleration: 0.1, max_speed: 1.0, ends: None)";
    let missile = |flight: &str| {
        format!(
            r#"(name: "scratch_phased", node: LaunchMissile((to: TargetPoint, {flight},
                impact: Damage((amount: 1.0)))))"#
        )
    };
    let load = |flight: &str| {
        sim_fixtures::spells_with(
            "(statuses: [])",
            &format!("(effects: [{}])", missile(flight)),
        )
    };
    let good = load(&format!("phases: Some([{phase}, {last}])"));
    assert!(good.is_ok(), "{good:?}");
    assert!(load("speed: Some(0.5)").is_ok());
    for refused in [
        format!("speed: Some(0.5), phases: Some([{last}])"),
        String::from("view: Projectile"),
        String::from("phases: Some([])"),
        format!("phases: Some([{phase}])"),
        format!("phases: Some([{last}, {last}])"),
        format!("phases: Some([{last}])").replace("max_speed: 1.0", "max_speed: 0.0"),
        format!("phases: Some([{phase}, {last}])").replacen("Flown(2.0)", "Flown(0.0)", 1),
    ] {
        assert!(load(&refused).is_err(), "refused: {refused}");
    }
}

/// Whether a swing of `slug` (BLUE) at a held Roach analogue discharges when the target is moved,
/// during the wind-up, to `beyond` world units past the weapon's engagement band (its range plus
/// both radii, centre to centre). `windup` gives the row's weapons that damage point first, for
/// a weapon that releases on the tick it starts.
fn discharges(slug: &str, beyond: f32, windup: Option<u16>) -> bool {
    let mut world = world(31);
    let attacker_kind = kind(&world, slug);
    let target_kind = kind(&world, "rhino_beetle");
    let arch = world.catalog.get_mut(attacker_kind).expect("listed");
    if let Some(ticks) = windup {
        for weapon in [
            &mut arch.weapon,
            &mut arch.ground_weapon,
            &mut arch.air_weapon,
        ]
        .into_iter()
        .flatten()
        {
            weapon.damage_point_ticks = ticks;
        }
    }
    let arch = world.catalog.get(attacker_kind).expect("listed");
    let range = arch
        .ground_weapon
        .as_ref()
        .or(arch.weapon.as_ref())
        .expect("a ground weapon")
        .max_range;
    let radii = arch.collision_radius
        + world
            .catalog
            .get(target_kind)
            .expect("listed")
            .collision_radius;
    let band = range + radii;
    let x = |gap: SimScalar| SimScalar::from_num(20) + band + gap;
    let attacker = world
        .spawn_unit(attacker_kind, BLUE, at(20.0, 20.0))
        .expect("a free spot");
    let target = world
        .spawn_unit(
            target_kind,
            RED,
            SimVec2::new(x(-SimScalar::HALF), SimScalar::from_num(20)),
        )
        .expect("a free spot");
    hold(&mut world, target);
    step(&mut world);
    step_with(
        &mut world,
        vec![command(BLUE, attacker, UnitOrder::attack(target), false)],
    );
    let wound_up = (0..60).any(|_| {
        let windup = matches!(
            world.entities[&attacker].weapon_phase,
            sim_core::WeaponPhase::Windup { .. }
        );
        if !windup {
            step(&mut world);
        }
        windup
    });
    assert!(wound_up, "{slug} winds up");
    let unit = world.entities.get_mut(&target).expect("alive");
    unit.position = SimVec2::new(x(SimScalar::from_num(beyond)), SimScalar::from_num(20));
    unit.pos_at_tick_start = unit.position;
    for _ in 0..10 {
        step(&mut world);
        if !matches!(
            world.entities[&attacker].weapon_phase,
            sim_core::WeaponPhase::Windup { .. }
        ) {
            break;
        }
    }
    world.entities[&attacker].weapon_cooldown_remaining > 0
}

/// P-14 (WP7, D-9, B-6): the release check reads each weapon's own `RangeSlop`: the Mutalisk
/// analogue's (2, given a scratch wind-up, since the shipped weapon releases on the tick it
/// starts) discharges at 1.9 beyond its band and not at 2.1; the Colossus analogue's (0) does not
/// discharge at 0.01 beyond; the Marine analogue's (1) discharges at 0.9, which the old constant
/// 0.5 refused, and not at 1.1.
#[test]
fn release_slop_per_weapon() {
    assert!(discharges("sonic_bat", 1.9, Some(3)));
    assert!(!discharges("sonic_bat", 2.1, Some(3)));
    assert!(!discharges("tripod_annihilator", 0.01, None));
    assert!(discharges("pulse_bot", 0.9, None));
    assert!(!discharges("pulse_bot", 1.1, None));
}
