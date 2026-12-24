//! Surveillance Mode, end to end (plan `2026-12-09-permanent-cloak-and-thor-modes` WP4, P-14,
//! P-15 and the Observer half of P-3).
//!
//! # Responsibility
//! Proves on the shipped catalog, loaded as the game loads it, that the Observer analogue's
//! `surveillance` stance (5.0.14's `ObserverSiegeMode`) behaves as rule 2 of the plan states:
//! - P-14: both switches take 13 ticks; in the stance the unit neither moves under an order nor
//!   yields to a pushing ally; it sees and detects 13.75 (a cloaked enemy 13 away is revealed to
//!   its owner only in the stance); its detection keeps the completion and suppression filters
//!   in both stances.
//! - P-15: the loader refuses a `detection_radius_override` on a non-detector, one that is not
//!   above zero, and one above the stance's sight, each naming the field.
//! - P-3 (Observer half): the permanent cloak holds through both switches.
//!
//! # How it fits
//! Behaviour is reached through `SimWorld::step`, `PlayerCommand`, `SimWorld::switch_mode` and
//! the public `PlayerView`; the detection-suppressing status is a scratch catalog entry applied
//! through an `ApplyStatus` node (the shared effect fixture). Rows are named by slug, as tests
//! may (charter §3.3 binds production code).
//!
//! # Invariants
//! - No step raises a diagnostic.
//! - Positions are world units; an update is one tick.

#![allow(clippy::expect_used)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::{SimCoreError, SimWorld, UnitCatalog};
use sim_types::{
    EffectTarget, EntityId, ModeDirection, PlayerCommand, PlayerId, PlayerView, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder,
};

const BLUE: PlayerId = PlayerId(0);
const RED: PlayerId = PlayerId(1);

/// The shipped Observer analogue.
const OBSERVER: &str = "stealth_eye_orb";
/// The shipped Dark Templar analogue: a permanently cloaked ground enemy to detect.
const DARK_TEMPLAR: &str = "shadow_visitor";
/// The Observer analogue's stance.
const SURVEILLANCE: &str = "surveillance";
/// The scratch status that suppresses detection, and the effect that applies it.
const STATUSES: &str = r#"(name: "no_detect", duration_ticks: 400.0, suppress_detection: true),"#;
const EFFECTS: &str = r#"(name: "no_detect", node: ApplyStatus((status: "no_detect"))),"#;

/// A flat 64 × 64 world with the shipped catalog and the scratch status.
fn world() -> SimWorld {
    support::world(STATUSES, EFFECTS)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Spawns the shipped unit `slug` for `owner` at `(x, y)`.
fn spawn(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let kind = world.catalog.id_by_slug(slug).expect("a shipped unit");
    world
        .spawn_unit(kind, owner, at(x, y))
        .expect("invariant: a free spot")
}

/// Spawns `slug` for `owner` at `(x, y)` holding position.
fn held(world: &mut SimWorld, slug: &str, owner: PlayerId, x: f32, y: f32) -> EntityId {
    let id = spawn(world, slug, owner, x, y);
    world
        .entities
        .get_mut(&id)
        .expect("spawned")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// Steps one tick with `commands`; panics on a diagnostic.
fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn steps(world: &mut SimWorld, count: u32) {
    for _ in 0..count {
        support::step(world);
    }
}

/// The index of the Observer analogue's Surveillance Mode switch.
fn switch_index(world: &SimWorld, id: EntityId) -> u8 {
    let arch = world
        .catalog
        .get(world.entities[&id].unit_type_id)
        .expect("registered");
    let index = arch
        .abilities
        .iter()
        .position(|ability| ability.name == "Surveillance Mode")
        .expect("the Observer analogue has Surveillance Mode");
    u8::try_from(index).expect("invariant: at most four abilities")
}

/// Switches `id` in `direction` now and steps until its stance changes; returns the number of
/// steps the switch took.
fn settle(world: &mut SimWorld, id: EntityId, direction: ModeDirection) -> u32 {
    let before = world.entities[&id].active_mode.clone();
    let index = switch_index(world, id);
    assert!(
        world.switch_mode(id, index, direction, None),
        "{direction:?} admitted"
    );
    (1..=40)
        .find(|_| {
            support::step(world);
            world.entities[&id].active_mode != before
        })
        .expect("the stance changes within 40 ticks")
}

/// Whether `id` lives and is concealed from enemies without detection.
fn concealed(world: &SimWorld, id: EntityId) -> bool {
    world
        .entities
        .get(&id)
        .is_some_and(|unit| unit.is_cloaked && unit.is_concealed())
}

/// The cloaked enemies `player` currently detects.
fn revealed(world: &SimWorld, player: PlayerId) -> Vec<EntityId> {
    let mut view = PlayerView::default();
    world.write_player_view(player, &mut view);
    view.revealed
}

/// A blue Observer analogue at (20.5, 30.5) and a red Dark Templar analogue holding 13 east of
/// it: beyond the default stance's 11, within the stance's 13.75.
fn watch_world() -> (SimWorld, EntityId, EntityId) {
    let mut world = world();
    let eye = spawn(&mut world, OBSERVER, BLUE, 20.5, 30.5);
    let hidden = held(&mut world, DARK_TEMPLAR, RED, 33.5, 30.5);
    steps(&mut world, 2);
    (world, eye, hidden)
}

/// P-14 and P-3: both switches take the shipped 13 ticks (0.75 Normal s, no random extra) and
/// leave the unit permanently cloaked throughout.
#[test]
fn p14_both_switches_take_13_ticks_and_keep_the_cloak() {
    let mut world = world();
    let eye = spawn(&mut world, OBSERVER, BLUE, 20.5, 30.5);
    steps(&mut world, 2);
    assert!(concealed(&world, eye), "premise: permanently cloaked");
    for direction in [ModeDirection::Enter, ModeDirection::Leave] {
        let before = world.entities[&eye].active_mode.clone();
        let index = switch_index(&world, eye);
        assert!(world.switch_mode(eye, index, direction, None));
        for tick in 1..=13 {
            assert!(
                concealed(&world, eye),
                "{direction:?}: cloaked while switching"
            );
            support::step(&mut world);
            let changed = world.entities[&eye].active_mode != before;
            assert_eq!(
                changed,
                tick == 13,
                "{direction:?}: changes on tick 13 only, tick {tick}"
            );
        }
        assert!(
            concealed(&world, eye),
            "{direction:?}: cloaked once switched"
        );
    }
    assert_eq!(
        world.entities[&eye].active_mode, None,
        "back in the default stance"
    );
}

/// P-14: in the stance a move order leaves the unit where it is, and an ally that comes to rest
/// on its spot does not push it; the same ally spreads it aside in the default stance (idle
/// friendly flyers spread out, moving ones overlap freely; owner answer Q0267). The ally is sent
/// a short way, from beside the unit: one sent from afar takes the free place beside it and
/// touches nobody in either stance (`movement::cleanroom::free_places`, Q0284).
#[test]
fn p14_the_stance_neither_moves_nor_yields() {
    let mut world = world();
    let eye = spawn(&mut world, OBSERVER, BLUE, 20.5, 30.5);
    steps(&mut world, 2);
    // Control: in the default stance an ally that stops on the spot spreads it aside.
    let ally = spawn(&mut world, OBSERVER, BLUE, 19.5, 30.5);
    let start = world.entities[&eye].position;
    let fly_onto = |world: &mut SimWorld, ally: EntityId, spot: SimVec2| {
        step_with(
            world,
            vec![PlayerCommand {
                player_id: BLUE,
                entities: vec![ally],
                order: UnitOrder::Move { target: spot },
                queue: false,
            }],
        );
        steps(world, 120);
    };
    fly_onto(&mut world, ally, start);
    let pushed = world.entities[&eye].position;
    assert_ne!(
        pushed, start,
        "premise: the default stance yields to an ally"
    );

    assert_eq!(settle(&mut world, eye, ModeDirection::Enter), 13);
    assert_eq!(
        world.entities[&eye].active_mode.as_deref(),
        Some(SURVEILLANCE)
    );
    let anchored = world.entities[&eye].position;
    step_with(
        &mut world,
        vec![PlayerCommand {
            player_id: BLUE,
            entities: vec![eye],
            order: UnitOrder::Move {
                target: at(40.5, 40.5),
            },
            queue: false,
        }],
    );
    steps(&mut world, 60);
    assert_eq!(
        world.entities[&eye].position, anchored,
        "a move order does not move it"
    );
    assert_eq!(
        world.entities[&eye].active_mode.as_deref(),
        Some(SURVEILLANCE),
        "a move order does not leave the stance"
    );
    let ally = world
        .spawn_unit(
            world.entities[&ally].unit_type_id,
            BLUE,
            SimVec2::new(anchored.x - SimScalar::ONE, anchored.y),
        )
        .expect("invariant: a free spot");
    fly_onto(&mut world, ally, anchored);
    assert_eq!(
        world.entities[&eye].position, anchored,
        "an ally does not push it"
    );
}

/// P-14: a cloaked enemy 13 away is revealed to the Observer analogue's owner only while it
/// surveils, from the tick the stance applies to the tick the stance ends.
#[test]
fn p14_the_stance_detects_13_75() {
    let (mut world, eye, hidden) = watch_world();
    assert_eq!(revealed(&world, BLUE), [], "11 does not reach 13");
    settle(&mut world, eye, ModeDirection::Enter);
    assert_eq!(revealed(&world, BLUE), [hidden], "13.75 reaches 13");
    assert!(
        !revealed(&world, RED).contains(&eye),
        "the surveilling unit stays hidden from an enemy without detection"
    );
    settle(&mut world, eye, ModeDirection::Leave);
    assert_eq!(revealed(&world, BLUE), [], "back to 11");
}

/// P-14: a detection-suppressing status silences the detector in both stances, and the stance
/// detects again once it expires.
#[test]
fn p14_suppressed_detection_reveals_nothing_in_either_stance() {
    let (mut world, eye, hidden) = watch_world();
    // Within 11 as well, so the default stance would reveal it.
    let near = held(&mut world, DARK_TEMPLAR, RED, 26.5, 30.5);
    steps(&mut world, 1);
    assert_eq!(
        revealed(&world, BLUE),
        [near],
        "premise: the default stance detects 6"
    );
    let ctx = support::context(&world, None, EffectTarget::Unit(eye));
    support::run(&mut world, "no_detect", ctx);
    steps(&mut world, 1);
    assert_eq!(
        revealed(&world, BLUE),
        [],
        "suppressed in the default stance"
    );
    settle(&mut world, eye, ModeDirection::Enter);
    assert_eq!(revealed(&world, BLUE), [], "suppressed in the stance");
    steps(&mut world, 400);
    let mut seen = revealed(&world, BLUE);
    seen.sort();
    let mut both = vec![hidden, near];
    both.sort();
    assert_eq!(seen, both, "the stance detects once the status expires");
}

/// P-14: a detector that is not complete detects nothing in the stance (the completion filter
/// reads the same radius the stance sets).
#[test]
fn p14_an_incomplete_detector_detects_nothing_in_the_stance() {
    let (mut world, eye, hidden) = watch_world();
    settle(&mut world, eye, ModeDirection::Enter);
    assert_eq!(
        revealed(&world, BLUE),
        [hidden],
        "premise: the stance detects"
    );
    world.entities.get_mut(&eye).expect("alive").is_completed = false;
    steps(&mut world, 1);
    assert_eq!(
        revealed(&world, BLUE),
        [],
        "an incomplete detector detects nothing"
    );
}

/// The field a refused load of `units` names, or `None` when it loads.
fn refusal(units: &str) -> Option<String> {
    let factions = sim_fixtures::shipped_factions();
    let structures = include_str!("../../../assets/catalog/structures.ron");
    match UnitCatalog::from_ron_str_bundle(&factions, units, structures) {
        Ok(_) => None,
        Err(SimCoreError::CatalogInvalidValue { field, .. }) => Some(field),
        Err(other) => Some(format!("another error: {other}")),
    }
}

/// P-15: the loader refuses a `detection_radius_override` on a non-detector archetype, one that
/// is not above zero, and one above the stance's sight; the shipped row loads.
#[test]
fn p15_the_loader_checks_the_stance_detection() {
    let units = include_str!("../../../assets/catalog/units.ron");
    let shipped = "detection_radius_override: Some(13.75),";
    assert_eq!(
        units.matches(shipped).count(),
        1,
        "premise: one shipped override"
    );
    assert_eq!(refusal(units), None, "the shipped catalog loads");
    let field = "modes.surveillance.detection_radius_override";
    for edited in [
        units.replacen(shipped, "detection_radius_override: Some(0.0),", 1),
        units.replacen(shipped, "detection_radius_override: Some(13.8),", 1),
        units.replacen(
            "detection_radius: Some(11.0),\n            // 5.0.14 Observer: FlagArray Cloaked",
            "detection_radius: None,\n            // 5.0.14 Observer: FlagArray Cloaked",
            1,
        ),
    ] {
        assert_ne!(edited, units, "premise: the edit applies");
        assert_eq!(refusal(&edited).as_deref(), Some(field));
    }
    // A negative radius is refused by the mode's own range check, naming the same field.
    let negative = units.replacen(shipped, "detection_radius_override: Some(-1.0),", 1);
    assert_eq!(refusal(&negative).as_deref(), Some(field));
}
