//! The command card, the queue panel and the placement ghost, played with real input.
//!
//! # Responsibility
//! Boots the production client on the shipped skirmish, presses what `HudGeometry` says was drawn
//! and the keys a player would, and asserts on the commands captured and on what the simulation
//! then did. What appears on a card for which selection is tested beside the derivation, in
//! `battle_hud::card`. This file proves that a press reaches it.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer, so the ghost is
//! checked by its visibility, transform and material handle.
//!
//! # Invariants
//! - Setup may fund a player or spawn a unit through `world_mut`, as the harness allows. Every
//!   order under test arrives through an input event.
//! - No test here writes into the shipped root: the media is the shipped media, as a player gets
//!   it. The two tests of a card entry without media boot a temporary root of links to the
//!   shipped files with one raised structure's atlas left out, because every structure the
//!   worker raises now ships media (Veo batch 4). The placeholder label test boots a temporary
//!   root whose placeholder list is the shipped one plus a fixture unit entry and a fixture
//!   retained mode atlas, because the shipped list is empty since mode hand-in v2 WP4.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::card::{
    CardAction, CardLabel, CardLock, CardPage, CardSlot, CommandCard, NO_MEDIA_TEXT,
    TRANSFORMING_TEXT, UNPOWERED_TEXT,
};
use client::battle_hud::feed::{BattleFeed, FeedTone};
use client::battle_hud::model::{HudModel, MapObjectLook, NodeAmount, TowerHolder};
use client::battle_hud::module_hosts::{ModuleHostMarker, ModuleHostMarkers};
use client::battle_hud::placement::{PlacementGhost, PlacementGhostAssets, PlacementPreview};
use client::battle_hud::planned_sites::PlannedSiteMarker;
use client::battle_hud::queue::{QueuePanel, QUEUE_ROWS, SINGLE_LINE_ROWS};
use client::battle_hud::zone_rings::ZoneRingPool;
use client::battle_hud::HudGeometry;
use client::battle_input::command_mode::{placement_cell, CommandMode};
use client::battle_pipeline::session::BattleSession;
use client::battle_selection::MapObjectId;
use client::input_bindings::{
    ALERT_JUMP_KEY, BUILD_KEY, CANCEL_BUILD_KEY, CANCEL_KEY, CANCEL_MORPH_KEY, COMMAND_CARD_KEYS,
    COMMAND_CARD_SLOTS, CONTROL_MODIFIERS, HOLD_POSITION_KEY, RALLY_KEYS, SHIFT_MODIFIERS,
    STOP_KEY,
};
use client::minimap::alerts::{AlertKind, AlertLog};
use client::runtime_battle::{MapPresentation, SKIRMISH_SCENARIO};
use client::{ClientMode, LabState, RtsCamera};
use sim_core::production::construction::CONSTRUCTION_CANCEL_REFUND_PERCENT;
use sim_types::{
    AutocastKey, EntityId, MatchResult, PlayerCommand, PlayerId, PlayerSlot, ResourceKind,
    ResourceNodeId, SimScalar, SimVec2, SiteRefusal, Tick, UnitOrder, UnitTypeId,
};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness, PointerInput, PoweredBase, LOCAL_PLAYER};

/// A structure with shipped media whose only prerequisite is the starting base.
const STRUCTURE: &str = "assembly_bay_dome";

/// A unit with an overclock that must be researched.
const OVERCLOCKED: &str = "pulse_bot";

/// Minimum corner of open plateau in the skirmish, clear of the home player's nodes. It moved
/// from (2, 2) to (12, 2) when plan 2026-11-20-resource-footprints Amendment 2 put a geyser at
/// (1, 1), whose 3×3 covers (0..2, 0..2).
const SITE_CORNER: (u32, u32) = (12, 2);

/// Minimum corner of a site on the skirmish map's central high ground, which no ramp climbs.
const MESA_SITE: (u32, u32) = (30, 30);

/// More minerals than any test can spend.
const RICH: u32 = 100_000;

/// Frames a builder gets to reach a site, at 25 ticks a second.
const WALK_FRAMES: usize = 900;

const ENEMY: PlayerId = PlayerId(1);

fn skirmish() -> Harness {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = worker(&harness);
    let position = harness.simulated_position(worker);
    harness.look_at(position);
    harness
}

/// The local player's first worker.
fn worker(harness: &Harness) -> EntityId {
    let world = harness.world();
    world
        .entities
        .values()
        .find(|unit| {
            unit.owner == LOCAL_PLAYER
                && world
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|archetype| archetype.capabilities.can_construct())
        })
        .expect("the skirmish starts with workers")
        .id
}

fn slug(harness: &Harness, slug: &str) -> UnitTypeId {
    harness
        .world()
        .catalog
        .id_by_slug(slug)
        .expect("the catalog ships this identity")
}

fn minerals(harness: &Harness) -> u32 {
    harness
        .world()
        .player_resources
        .get(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .minerals
}

fn fund(harness: &mut Harness) {
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .minerals = RICH;
}

fn card(harness: &Harness) -> &CommandCard {
    harness.app.world().resource::<CommandCard>()
}

fn mode(harness: &Harness) -> CommandMode {
    *harness.app.world().resource::<CommandMode>()
}

fn preview(harness: &Harness) -> &PlacementPreview {
    harness.app.world().resource::<PlacementPreview>()
}

fn model(harness: &Harness) -> &HudModel {
    harness.app.world().resource::<HudModel>()
}

fn panel(harness: &Harness) -> &QueuePanel {
    harness.app.world().resource::<QueuePanel>()
}

fn geometry(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

fn point(rect: egui::Rect) -> Vec2 {
    Vec2::new(rect.center().x, rect.center().y)
}

fn pending(harness: &Harness) -> Vec<PlayerCommand> {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| command.clone())
        .collect()
}

fn feed_lines(harness: &Harness) -> Vec<String> {
    harness
        .app
        .world()
        .resource::<BattleFeed>()
        .lines()
        .map(|line| line.text.clone())
        .collect()
}

/// The position of the slot `wanted` accepts, on the card on show.
fn position_of(harness: &Harness, wanted: impl Fn(&CardAction) -> bool) -> Option<usize> {
    card(harness)
        .slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|slot| wanted(&slot.action)))
}

fn position_of_label(harness: &Harness, label: CardLabel) -> usize {
    card(harness)
        .slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|slot| slot.label == label))
        .unwrap_or_else(|| panic!("{label:?} is not on the card: {:?}", card(harness).slots))
}

fn key_at(harness: &Harness, position: usize) -> KeyCode {
    card(harness).slots[position]
        .as_ref()
        .expect("a filled slot")
        .key
}

/// Clicks the button drawn at card position `position`.
///
/// A selection made on the latest frame is drawn on the next, so the card gets that frame first.
fn click_slot(harness: &mut Harness, position: usize) {
    harness.step(1);
    let rect = geometry(harness).card[position].expect("the slot was drawn");
    harness.click(MouseButton::Left, point(rect));
}

/// Taps the key of the slot labelled `label`.
fn tap_label(harness: &mut Harness, label: CardLabel) {
    let key = key_at(harness, position_of_label(harness, label));
    harness.tap_key(key);
}

/// Clicks the fixed Build button.
fn click_build(harness: &mut Harness) {
    harness.step(1);
    let (position, _) = fixed_slot(harness, CardLabel::Build).expect("Build on the card");
    let rect = geometry(harness).card_fixed[position].expect("the button was drawn");
    harness.click(MouseButton::Left, point(rect));
}

/// The position in the fixed row of the entry labelled `label`, and its slot.
fn fixed_slot(harness: &Harness, label: CardLabel) -> Option<(usize, CardSlot)> {
    card(harness)
        .fixed
        .iter()
        .enumerate()
        .find_map(|(position, slot)| {
            let slot = slot.as_ref().filter(|slot| slot.label == label)?;
            Some((position, slot.clone()))
        })
}

/// Shows the page of the build list holding `structure`, by key, and returns its position.
fn turn_to(harness: &mut Harness, structure: UnitTypeId) -> usize {
    let wanted = CardAction::Mode(CommandMode::Place(structure));
    loop {
        if let Some(position) = position_of(harness, |action| *action == wanted) {
            return position;
        }
        tap_label(harness, CardLabel::More);
    }
}

/// Selects a funded worker with the free site in view, and returns the worker and the site.
fn worker_and_site(harness: &mut Harness) -> (EntityId, Vec2) {
    let worker = worker(harness);
    fund(harness);
    let site = Vec2::new(SITE_CORNER.0 as f32 + 1.5, SITE_CORNER.1 as f32 + 1.5);
    let worker_at = harness.simulated_position(worker);
    harness.look_at((worker_at + site) * 0.5);
    harness.select(worker);
    assert_eq!(harness.selection().ids(), [worker]);
    (worker, site)
}

/// Runs the battle until a foundation stands.
fn run_until_laid(harness: &mut Harness) -> EntityId {
    harness.resume();
    for _ in 0..WALK_FRAMES {
        harness.step(1);
        let laid = harness
            .world()
            .entities
            .values()
            .find(|unit| unit.construction.is_some())
            .map(|unit| unit.id);
        if let Some(foundation) = laid {
            harness.pause();
            return foundation;
        }
    }
    panic!("no foundation was laid: {}", harness.status());
}

fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    let mut frames = 0;
    while harness.world().current_tick < goal {
        harness.step(1);
        frames += 1;
        assert!(frames < 10_000, "the battle stopped ticking");
    }
    harness.pause();
}

fn assert_build_at_site(harness: &Harness, worker: EntityId, structure: UnitTypeId) {
    let orders = pending(harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(orders[0].entities, [worker]);
    assert_eq!(
        orders[0].order,
        UnitOrder::Build {
            structure_type: structure,
            cell_x: SITE_CORNER.0,
            cell_y: SITE_CORNER.1,
        }
    );
}

fn assert_foundation_paid(harness: &mut Harness, structure: UnitTypeId) {
    let foundation = run_until_laid(harness);
    let unit = &harness.world().entities[&foundation];
    assert_eq!(unit.unit_type_id, structure);
    let cost = harness.world().catalog.get(structure).unwrap().mineral_cost;
    assert_eq!(minerals(harness), RICH - cost, "paid on arrival");
    let bubble = harness
        .world()
        .entities
        .get(&foundation)
        .is_some_and(|unit| !unit.is_completed);
    assert!(bubble, "a foundation is unfinished");
}

/// Spawns a unit of `owner` on open ground beside `near`, with its bubble presented.
fn spawn_beside(
    harness: &mut Harness,
    near: EntityId,
    unit_type: UnitTypeId,
    owner: PlayerId,
) -> EntityId {
    let at = harness.open_ground(harness.simulated_position(near), 3.0);
    let unit = harness
        .world_mut()
        .spawn_unit(unit_type, owner, battle_harness::sim_position(at))
        .expect("open ground beside a unit");
    run_ticks(harness, 1);
    unit
}

/// Sends keyboard events that all arrive within one frame.
fn chord(harness: &mut Harness, events: &[(KeyCode, ButtonState)]) {
    for (key_code, state) in events {
        harness.queue_key(*key_code, *state);
    }
    harness.step(1);
}

fn tap_events(key: KeyCode) -> [(KeyCode, ButtonState); 2] {
    [(key, ButtonState::Pressed), (key, ButtonState::Released)]
}

// --- Building, by key and by mouse --------------------------------------------------------------

#[test]
fn build_key_then_structure_key_then_click_raises_a_building() {
    let mut harness = skirmish();
    let (worker, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);

    harness.tap_key(BUILD_KEY);
    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });
    let position = turn_to(&mut harness, structure);
    harness.tap_key(key_at(&harness, position));
    assert_eq!(mode(&harness), CommandMode::Place(structure));

    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);

    assert_build_at_site(&harness, worker, structure);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_foundation_paid(&mut harness, structure);
}

#[test]
fn the_same_flow_works_by_mouse_alone() {
    let mut harness = skirmish();
    let (worker, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);

    click_build(&mut harness);
    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });
    harness.step(1);
    let wanted = CardAction::Mode(CommandMode::Place(structure));
    let position = position_of(&harness, |action| *action == wanted)
        .expect("the structure opens the list, which is in catalog order");
    click_slot(&mut harness, position);
    assert_eq!(mode(&harness), CommandMode::Place(structure));

    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);

    assert_build_at_site(&harness, worker, structure);
    assert_foundation_paid(&mut harness, structure);
}

/// At four pictures a second an armed command and a press on the minimap act where the button
/// went down, though the cursor has left by the end of the frame.
#[test]
fn an_armed_press_and_a_minimap_press_act_at_their_place_when_the_picture_is_slow() {
    use PointerInput::{Down, RightDown, RightUp, To, Up};
    let mut harness = skirmish();
    let (worker, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let at = harness.ground_on_screen(site);
    let away = harness.ground_on_screen(site + Vec2::new(-4.0, 3.0));
    let square = geometry(&harness).minimap.expect("the minimap is drawn");
    let minimap = point(square);
    let place = CommandMode::Place(structure);
    let mut wrong = Vec::new();

    for armed in [CommandMode::AttackMove, place] {
        let gestures: [&[&[PointerInput]]; 3] = [
            &[&[To(at), Down, Up, To(away)]],
            &[&[To(at), Down, To(away)], &[Up]],
            &[&[To(at), Down, Up, To(minimap)]],
        ];
        for (index, frames) in gestures.into_iter().enumerate() {
            *harness.app.world_mut().resource_mut::<CommandMode>() = armed;
            let before = harness.pending_orders();
            harness.play_slowly(250, frames);
            let given = pending(&harness).split_off(before);
            let right = matches!(&given[..], [command] if match command.order {
                UnitOrder::Build { cell_x, cell_y, .. } => (cell_x, cell_y) == SITE_CORNER,
                UnitOrder::AttackMove { target } =>
                    Vec2::from_array(target.to_f32_array()).distance(site) < 0.5,
                _ => false,
            });
            if !right || harness.selection().ids() != [worker] {
                let ids = harness.selection().ids();
                wrong.push(format!(
                    "{armed:?} gesture {index}: {given:?}, {ids:?} selected"
                ));
            }
            *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::Normal;
        }
    }

    // On the minimap a left press moves the camera and a right press orders; the world under the
    // place the cursor went to hears of neither.
    harness.select(worker);
    let target = |harness: &mut Harness| {
        let world = harness.app.world_mut();
        world.query::<&RtsCamera>().single(world).target
    };
    let camera = target(&mut harness);
    let before = harness.pending_orders();
    harness.play_slowly(250, &[&[To(minimap), Down, Up, To(away)]]);
    if target(&mut harness).distance(camera) < 1.0 {
        wrong.push("minimap left: the camera".to_owned());
    }
    if harness.selection().ids() != [worker] || harness.pending_orders() != before {
        wrong.push("minimap left: the world".to_owned());
    }
    harness.look_at_unit(worker);
    harness.select(worker);
    harness.play_slowly(250, &[&[To(minimap), RightDown, RightUp, To(away)]]);
    let given = pending(&harness).split_off(before);
    let middle = harness.world().map.width() as f32 * 0.5;
    let far = matches!(&given[..], [command] if match command.order {
        UnitOrder::Move { target } => (target.x.to_f32() - middle).abs() < 2.0,
        _ => false,
    });
    if !far {
        wrong.push(format!("minimap right: {given:?}"));
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The inputs of the frames, the orders they give, each as (is it a building, is it queued),
/// and whether the worker is still selected afterwards.
type OrderCase<'a> = (&'a str, &'a [&'a [PointerInput]], &'a [(bool, bool)], bool);

/// At four pictures a second a command's key and the click it is meant for share a frame, and act
/// in the order the player made them, as do Escape and the release of Shift around a click.
#[test]
fn a_command_key_and_a_click_in_one_slow_frame_act_in_their_order() {
    use PointerInput::{Down, KeyDown, KeyUp, Tap, To, Up};
    let mut harness = skirmish();
    let (worker, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let at = harness.ground_on_screen(site);
    let away = harness.ground_on_screen(site + Vec2::new(-4.0, 3.0));
    let attack = position_of_label(&harness, CardLabel::Attack);
    let attack = key_at(&harness, attack);
    harness.tap_key(BUILD_KEY);
    let place = turn_to(&mut harness, structure);
    let place = key_at(&harness, place);
    harness.tap_key(CANCEL_KEY);
    let shift = SHIFT_MODIFIERS[0];

    let cases: [OrderCase<'_>; 13] = [
        (
            "attack key, click",
            &[&[To(at), Tap(attack), Down, Up, To(away)]],
            &[(false, false)],
            true,
        ),
        (
            "click, attack key",
            &[&[To(at), Down, Up, Tap(attack)]],
            &[],
            false,
        ),
        (
            "attack key and press, release in the next frame",
            &[
                &[To(at), KeyDown(attack), Down, To(away)],
                &[KeyUp(attack), Up],
            ],
            &[(false, false)],
            true,
        ),
        (
            "build keys, click",
            &[&[To(at), Tap(BUILD_KEY), Tap(place), Down, Up, To(away)]],
            &[(true, false)],
            true,
        ),
        (
            "build key, structure key with the click",
            &[&[Tap(BUILD_KEY)], &[To(at), Tap(place), Down, Up]],
            &[(true, false)],
            true,
        ),
        (
            "attack key, Escape, click",
            &[&[To(at), Tap(attack), Tap(CANCEL_KEY), Down, Up]],
            &[],
            false,
        ),
        (
            "armed before, Escape, click",
            &[&[To(at), Tap(attack)], &[Tap(CANCEL_KEY), Down, Up]],
            &[],
            false,
        ),
        (
            "armed before, click, Escape",
            &[&[To(at), Tap(attack)], &[Down, Up, Tap(CANCEL_KEY)]],
            &[(false, false)],
            true,
        ),
        (
            "Shift around two clicks, then a plain one",
            &[&[
                To(at),
                Tap(attack),
                KeyDown(shift),
                Down,
                Up,
                Down,
                Up,
                KeyUp(shift),
                Down,
                Up,
            ]],
            &[(false, true), (false, true)],
            false,
        ),
        (
            "armed before, Shift around a click",
            &[
                &[To(at), Tap(attack)],
                &[KeyDown(shift), Down, Up, KeyUp(shift)],
                &[Down, Up],
            ],
            &[(false, true)],
            false,
        ),
        (
            "kept by Shift, a click, then Shift up",
            &[
                &[To(at), Tap(attack), KeyDown(shift), Down, Up],
                &[Down, Up, KeyUp(shift)],
            ],
            &[(false, true), (false, true)],
            true,
        ),
        (
            "kept by Shift, Shift up, then a click",
            &[
                &[To(at), Tap(attack), KeyDown(shift), Down, Up],
                &[KeyUp(shift), Down, Up],
            ],
            &[(false, true)],
            false,
        ),
        (
            "Shift tapped before the click",
            &[&[To(at), Tap(attack), Tap(shift), Down, Up]],
            &[(false, false)],
            true,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, frames, orders, selected) in cases {
        // A click soon after another is a double click, which selects every worker.
        harness.play_slowly(250, &[]);
        harness.select(worker);
        assert_eq!(mode(&harness), CommandMode::Normal, "before {name}");
        let before = harness.pending_orders();
        harness.play_slowly(250, frames);
        let given = pending(&harness).split_off(before);
        let as_meant = given.len() == orders.len()
            && given.iter().zip(orders).all(|(command, &(build, queued))| {
                command.queue == queued
                    && match command.order {
                        UnitOrder::Build { cell_x, cell_y, .. } => {
                            build && (cell_x, cell_y) == SITE_CORNER
                        }
                        UnitOrder::AttackMove { target } => {
                            !build && Vec2::from_array(target.to_f32_array()).distance(site) < 0.5
                        }
                        _ => false,
                    }
            });
        let kept = harness.selection().ids() == [worker];
        if !as_meant || kept != selected || mode(&harness) != CommandMode::Normal {
            let mode = mode(&harness);
            wrong.push(format!("{name}: {given:?}, selected {kept}, {mode:?}"));
        }
        *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::Normal;
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Shift keeps an armed command for the next order, and only Shift does: once it is released the
/// next plain click selects again, for an attack as for a building.
#[test]
fn a_command_shift_kept_armed_ends_when_shift_is_released() {
    let mut harness = skirmish();
    let (worker, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let build = CommandMode::Place(structure);
    for armed in [CommandMode::AttackMove, build] {
        if armed == build {
            harness.tap_key(BUILD_KEY);
            let position = turn_to(&mut harness, structure);
            harness.tap_key(key_at(&harness, position));
        } else {
            tap_label(&mut harness, CardLabel::Attack);
        }
        // Shift pressed and released without an order keeps what the player has just armed.
        harness.with_key_held(SHIFT_MODIFIERS[0], |harness| harness.step(1));
        assert_eq!(mode(&harness), armed);

        let at = harness.ground_on_screen(site);
        let before = harness.pending_orders();
        harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
            harness.click(MouseButton::Left, at);
            assert_eq!(mode(harness), armed, "status: {}", harness.status());
            harness.click(MouseButton::Left, at);
            assert_eq!(mode(harness), armed, "kept for the next");
        });
        let given = harness.pending_orders();
        assert_eq!(given, before + 2, "status: {}", harness.status());
        assert!(pending(&harness).iter().all(|command| command.queue));
        assert_eq!(mode(&harness), CommandMode::Normal, "{armed:?} is over");

        harness.click(MouseButton::Left, at);
        assert_eq!(
            harness.pending_orders(),
            given,
            "a plain click orders nothing"
        );
        harness.select(worker);
    }
}

#[test]
fn a_whole_build_chord_in_one_frame_reaches_the_structure_page() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);

    // Learn the structure's key, then come home.
    harness.tap_key(BUILD_KEY);
    let position = turn_to(&mut harness, structure);
    let structure_key = key_at(&harness, position);
    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });
    harness.tap_key(CANCEL_KEY);
    assert_eq!(card(&harness).page, CardPage::HOME);

    let mut events = tap_events(BUILD_KEY).to_vec();
    events.extend(tap_events(structure_key));
    chord(&mut harness, &events);

    assert_eq!(mode(&harness), CommandMode::Place(structure));
}

#[test]
fn a_key_after_a_group_recall_in_one_frame_meets_the_recalled_selection() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);
    harness.with_key_held(CONTROL_MODIFIERS[0], |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    let base = harness.local_structure();
    harness.select(base);
    assert!(fixed_slot(&harness, CardLabel::Build).is_none());

    let mut events = tap_events(KeyCode::Digit1).to_vec();
    events.extend(tap_events(BUILD_KEY));
    chord(&mut harness, &events);
    harness.step(2);

    assert_eq!(harness.selection().ids(), [worker]);
    assert_eq!(
        card(&harness).page,
        CardPage::Build { page: 0 },
        "the refresh after the keys must not close the page they opened"
    );
}

#[test]
fn a_click_on_a_card_button_does_not_reach_the_world() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);
    click_build(&mut harness);

    assert_eq!(
        harness.selection().ids(),
        [worker],
        "nothing was deselected"
    );
    assert_eq!(harness.pending_orders(), 0);
}

// --- Pages and modes ----------------------------------------------------------------------------

#[test]
fn escape_leaves_a_mode_before_it_leaves_a_page() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);

    // Attack is armed from the root, and the list opens on top of it.
    tap_label(&mut harness, CardLabel::Attack);
    assert_eq!(mode(&harness), CommandMode::AttackMove);
    harness.tap_key(BUILD_KEY);

    harness.tap_key(CANCEL_KEY);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });

    harness.tap_key(CANCEL_KEY);
    assert_eq!(card(&harness).page, CardPage::HOME);
}

#[test]
fn more_and_back_walk_the_build_list() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    harness.tap_key(BUILD_KEY);

    tap_label(&mut harness, CardLabel::More);
    assert_eq!(card(&harness).page, CardPage::Build { page: 1 });
    tap_label(&mut harness, CardLabel::Back);
    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });
    tap_label(&mut harness, CardLabel::Back);
    assert_eq!(card(&harness).page, CardPage::HOME);
}

#[test]
fn a_new_selection_returns_the_card_to_its_root() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    harness.tap_key(BUILD_KEY);

    let base = harness.local_structure();
    harness.look_at_unit(base);
    harness.select(base);

    assert_eq!(harness.selection().ids(), [base]);
    assert_eq!(card(&harness).page, CardPage::HOME);
}

#[test]
fn a_finished_placement_returns_the_card_to_its_root() {
    let mut harness = skirmish();
    let (_, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    harness.tap_key(BUILD_KEY);
    let position = turn_to(&mut harness, structure);
    harness.tap_key(key_at(&harness, position));

    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);
    harness.step(1);

    assert_eq!(card(&harness).page, CardPage::HOME);
}

#[test]
fn ctrl_with_a_card_key_does_nothing() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);

    harness.with_key_held(CONTROL_MODIFIERS[0], |harness| {
        harness.tap_key(BUILD_KEY);
    });

    assert_eq!(card(&harness).page, CardPage::HOME);
}

#[test]
fn a_new_session_ends_a_mode_with_no_reset_of_its_own() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    tap_label(&mut harness, CardLabel::Attack);
    assert_eq!(mode(&harness), CommandMode::AttackMove);

    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_reset_requested = true;
    harness.step(4);

    assert_eq!(harness.selection().ids().len(), 0);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert!(card(&harness).slots.iter().all(Option::is_none));
}

// --- Who gets a card ----------------------------------------------------------------------------

#[test]
fn an_inspected_enemy_gives_an_empty_card() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    let enemy_type = harness.world().entities[&worker].unit_type_id;
    let spawned = spawn_beside(&mut harness, worker, enemy_type, ENEMY);

    harness.select(spawned);

    assert_eq!(harness.selection().inspected(), Some(spawned));
    assert!(card(&harness).slots.iter().all(Option::is_none));
    assert!(card(&harness).fixed.iter().all(Option::is_none));
}

#[test]
fn a_finished_match_hides_the_card_and_keys_do_nothing() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);
    assert!(card(&harness).slots.iter().any(Option::is_some));

    harness.world_mut().match_state.result = MatchResult::Draw { tick: Tick(1) };
    run_ticks(&mut harness, 1);

    assert!(card(&harness).slots.iter().all(Option::is_none));
    harness.tap_key(BUILD_KEY);
    assert_eq!(card(&harness).page, CardPage::HOME);
    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(geometry(&harness).card, [None; 15]);
}

#[test]
fn the_sandbox_has_no_card_keys() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    harness.select(army[0]);

    harness.tap_key(KeyCode::KeyQ);

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert!(card(&harness).slots.iter().all(Option::is_none));
}

// --- Locks --------------------------------------------------------------------------------------

/// Whether the shipped root holds no atlas manifest for `structure`.
fn ships_no_atlas(harness: &Harness, structure: UnitTypeId) -> bool {
    let slug = &harness
        .world()
        .catalog
        .get(structure)
        .expect("the worker raises catalog identities")
        .slug;
    !assets()
        .join("textures")
        .join(format!("{slug}.flipbook.ron"))
        .exists()
}

/// Every structure the selected worker can raise, from the HUD's catalog.
fn raised_by(harness: &Harness, worker: EntityId) -> Vec<UnitTypeId> {
    let raiser = harness.world().entities[&worker].unit_type_id;
    harness
        .app
        .world()
        .resource::<HudModel>()
        .catalog
        .archetype(raiser)
        .expect("the HUD catalog lists the worker")
        .raises
        .clone()
}

/// The skirmish booted on a temporary root that mirrors the shipped one by symbolic links,
/// with the atlas of the first structure the worker raises that the scenario does not start
/// with left out, and that structure.
///
/// Every structure the worker raises ships media, so the test makes its own root instead of
/// naming an identity (Veo plan D-9: the catalog and the root decide, not the test). The
/// directory must outlive the harness. Unix only: the mirror is made of symbolic links.
#[cfg(unix)]
fn skirmish_with_one_structure_unshipped() -> (tempfile::TempDir, Harness, UnitTypeId) {
    let shipped = skirmish();
    // A structure already standing in the scenario must be presentable, or the battle stops.
    let standing = |structure: &UnitTypeId| {
        shipped
            .world()
            .entities
            .values()
            .any(|entity| entity.unit_type_id == *structure)
    };
    let structure = raised_by(&shipped, worker(&shipped))
        .into_iter()
        .find(|structure| !standing(structure))
        .expect("the worker raises a structure the scenario does not start with");
    let slug = shipped
        .world()
        .catalog
        .get(structure)
        .expect("the worker raises catalog identities")
        .slug
        .clone();
    drop(shipped);

    let directory = tempfile::tempdir().expect("temporary root");
    let textures = directory.path().join("textures");
    std::fs::create_dir(&textures).expect("temporary textures directory");
    for entry in std::fs::read_dir(assets()).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "textures" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped directory");
        }
    }
    let unshipped = format!("{slug}.");
    for entry in std::fs::read_dir(assets().join("textures")).expect("shipped textures") {
        let entry = entry.expect("shipped texture");
        if !entry.file_name().to_string_lossy().starts_with(&unshipped) {
            std::os::unix::fs::symlink(entry.path(), textures.join(entry.file_name()))
                .expect("link to a shipped texture");
        }
    }

    let mut harness = Harness::boot_root(directory.path(), ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let position = harness.simulated_position(worker(&harness));
    harness.look_at(position);
    assert!(
        harness
            .app
            .world()
            .resource::<HudModel>()
            .catalog
            .archetype(structure)
            .is_some_and(|entry| entry.unpresentable.is_some()),
        "{slug} must be unpresentable without its atlas"
    );
    (directory, harness, structure)
}

#[test]
fn exactly_the_structures_without_shipped_media_are_unpresentable() {
    let mut harness = skirmish();
    let (worker, _) = worker_and_site(&mut harness);
    let raised = raised_by(&harness, worker);
    assert_ne!(raised.len(), 0, "the worker raises no structure");
    let model = harness.app.world().resource::<HudModel>();
    for structure in raised {
        let entry = model.catalog.archetype(structure).expect("a raised entry");
        assert_eq!(
            entry.unpresentable.is_some(),
            ships_no_atlas(&harness, structure),
            "{:?}: {:?}",
            structure,
            entry.unpresentable
        );
    }
}

#[cfg(unix)]
#[test]
fn a_card_entry_without_media_is_disabled_for_want_of_media() {
    let (_root, mut harness, structure) = skirmish_with_one_structure_unshipped();
    worker_and_site(&mut harness);
    harness.tap_key(BUILD_KEY);

    let position = turn_to(&mut harness, structure);

    let slot = card(&harness).slots[position].as_ref().unwrap();
    assert!(!slot.enabled);
    assert_eq!(slot.lock, Some(CardLock::NoMedia));
    assert_eq!(card(&harness).text[position].tooltip, NO_MEDIA_TEXT);
}

#[cfg(unix)]
#[test]
fn a_disabled_entry_issues_nothing_and_says_why() {
    let (_root, mut harness, structure) = skirmish_with_one_structure_unshipped();
    worker_and_site(&mut harness);
    harness.tap_key(BUILD_KEY);
    let position = turn_to(&mut harness, structure);
    assert!(!card(&harness).slots[position].as_ref().unwrap().enabled);
    let reason = card(&harness).text[position].tooltip.clone();
    assert_eq!(reason, NO_MEDIA_TEXT);

    // By mouse: a disabled button takes no click, and its tooltip is the explanation.
    click_slot(&mut harness, position);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(harness.pending_orders(), 0);

    // By key: the same sentence reaches the feed.
    harness.tap_key(key_at(&harness, position));
    harness.step(1);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(harness.pending_orders(), 0);
    assert!(harness.status().contains(&reason), "{}", harness.status());
    assert!(
        feed_lines(&harness)
            .iter()
            .any(|line| line.contains(&reason)),
        "{:?}",
        feed_lines(&harness)
    );
}

#[test]
fn overclock_before_research_issues_nothing_by_mouse_or_key() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    let unit_type = slug(&harness, OVERCLOCKED);
    let unit = spawn_beside(&mut harness, worker, unit_type, LOCAL_PLAYER);
    harness.select(unit);
    assert_eq!(harness.selection().ids(), [unit]);

    let position = position_of_label(&harness, CardLabel::Overclock);
    let slot = card(&harness).slots[position].as_ref().unwrap();
    assert!(!slot.enabled);
    assert_eq!(slot.action, CardAction::Order(UnitOrder::UseStim));
    let reason = card(&harness).text[position].tooltip.clone();
    assert!(reason.starts_with("Needs the research "), "{reason}");

    click_slot(&mut harness, position);
    assert_eq!(harness.pending_orders(), 0, "the mouse path");

    harness.tap_key(key_at(&harness, position));
    assert_eq!(harness.pending_orders(), 0, "the hotkey path");
    assert!(harness.status().contains(&reason), "{}", harness.status());
}

// --- Stop and Hold ------------------------------------------------------------------------------

#[test]
fn stop_and_hold_appear_and_their_keys_still_work() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);
    harness.step(1);
    let fixed = geometry(&harness).card_fixed;
    let (stop, hold) = (fixed[0].expect("Stop"), fixed[1].expect("Hold"));

    harness.click(MouseButton::Left, point(stop));
    harness.click(MouseButton::Left, point(hold));
    let by_mouse: Vec<_> = pending(&harness).into_iter().map(|c| c.order).collect();
    assert_eq!(by_mouse, [UnitOrder::Stop, UnitOrder::HoldPosition]);
    assert_eq!(harness.selection().ids(), [worker]);

    run_ticks(&mut harness, 1);
    harness.tap_key(STOP_KEY);
    harness.tap_key(HOLD_POSITION_KEY);
    let by_key: Vec<_> = pending(&harness).into_iter().map(|c| c.order).collect();
    assert_eq!(
        by_key,
        [UnitOrder::Stop, UnitOrder::HoldPosition],
        "each key issues its order once"
    );
}

/// Plan `2026-11-23-anchored-commands` D-4: a unit anchored in a stance that keeps Stop but not
/// Hold Position (found by the mode's data, never by name) shows an empty Hold slot, and its Stop
/// slot works by mouse and by key.
#[test]
fn an_anchored_selection_shows_stop_and_an_empty_hold_slot() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    let tank_type = harness
        .world()
        .catalog
        .archetypes()
        .find(|archetype| {
            archetype
                .modes
                .iter()
                .any(|mode| mode.is_immobile && mode.orders.stop && !mode.orders.hold_position)
                && harness
                    .app
                    .world()
                    .resource::<HudModel>()
                    .catalog
                    .archetype(archetype.unit_type_id)
                    .is_some_and(|commands| commands.unpresentable.is_none())
        })
        .expect("a presentable unit anchoring in a stance without Hold Position")
        .unit_type_id;
    let tank = spawn_beside(&mut harness, worker, tank_type, LOCAL_PLAYER);
    harness.select(tank);
    harness.step(1);
    let enter = position_of(&harness, |action| {
        matches!(action, CardAction::SwitchMode { .. })
    })
    .expect("the mode entry");
    harness.tap_key(key_at(&harness, enter));
    assert_eq!(pending(&harness).len(), 1, "status: {}", harness.status());
    run_ticks(&mut harness, 120);
    assert!(harness.world().entities[&tank].active_mode.is_some());
    assert!(harness.world().entities[&tank].is_immobile, "anchored");

    harness.step(1);
    assert!(card(&harness).fixed[1].is_none(), "no Hold in this stance");
    let fixed = geometry(&harness).card_fixed;
    assert!(fixed[1].is_none(), "the Hold slot is drawn empty");
    let stop = fixed[0].expect("Stop");
    harness.click(MouseButton::Left, point(stop));
    let by_mouse: Vec<_> = pending(&harness).into_iter().map(|c| c.order).collect();
    assert_eq!(by_mouse, [UnitOrder::Stop]);
    assert_eq!(harness.selection().ids(), [tank]);

    run_ticks(&mut harness, 1);
    harness.tap_key(STOP_KEY);
    harness.tap_key(HOLD_POSITION_KEY);
    let by_key: Vec<_> = pending(&harness).into_iter().map(|c| c.order).collect();
    assert_eq!(by_key, [UnitOrder::Stop], "Hold reaches no one");
}

/// Whether the HUD can present `unit_type` (its media ships).
fn shows(harness: &Harness, unit_type: UnitTypeId) -> bool {
    harness
        .app
        .world()
        .resource::<HudModel>()
        .catalog
        .archetype(unit_type)
        .is_some_and(|commands| commands.unpresentable.is_none())
}

/// Spawns a completed structure of `unit_type` for `owner` on the first free cells of a spiral
/// round `near`'s cell, and returns it.
fn structure_near(
    harness: &mut Harness,
    near: EntityId,
    unit_type: UnitTypeId,
    owner: PlayerId,
) -> EntityId {
    let origin = harness.simulated_position(near);
    let world = harness.world_mut();
    let (cx, cy) = world
        .map
        .world_to_cell(battle_harness::sim_position(origin))
        .expect("the unit stands on the map");
    let (cx, cy) = (i64::from(cx), i64::from(cy));
    for ring in 6_i64..30 {
        for (dx, dy) in [
            (ring, 0),
            (0, ring),
            (-ring, 0),
            (0, -ring),
            (ring, ring),
            (-ring, -ring),
        ] {
            let (Ok(x), Ok(y)) = (u32::try_from(cx + dx), u32::try_from(cy + dy)) else {
                continue;
            };
            if let Ok(structure) = world.spawn_structure(unit_type, owner, x, y) {
                return structure;
            }
        }
    }
    panic!("no free cells for the structure near {origin}");
}

/// Whether `unit` carries an attack it was told to make.
fn has_explicit_attack(harness: &Harness, unit: EntityId) -> bool {
    harness.world().entities[&unit]
        .order_queue
        .iter()
        .any(|order| {
            matches!(
                order,
                UnitOrder::AttackTarget {
                    origin: sim_types::AttackOrigin::Explicit,
                    ..
                }
            )
        })
}

/// Runs ticks until `unit` has a target of its own choosing, and returns it.
fn acquired_target(harness: &mut Harness, unit: EntityId) -> EntityId {
    for _ in 0..200 {
        if let Some(target) = harness.world().entities[&unit].current_target {
            return target;
        }
        run_ticks(harness, 1);
    }
    panic!("{unit:?} acquired nothing: {}", harness.status());
}

/// The rally entry, then a click on a soldier who stands on the rally spot: the unit built next
/// goes to the spot and fights an enemy that comes near it. (With the rally hung on the soldier it
/// followed him, sought no target and stood by.)
#[test]
fn a_unit_built_after_a_rally_onto_a_soldier_joins_the_fight_there() {
    let mut harness = skirmish();
    fund(&mut harness);
    let worker = worker(&harness);
    let fighter = |arch: &sim_core::UnitArchetype| {
        arch.ground_weapon.is_some()
            && arch.capabilities.harvester.is_none()
            && !arch.is_immobile_by_default()
            && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
            && shows(&harness, arch.unit_type_id)
    };
    let (structure_type, soldier_type) = {
        let catalog = &harness.world().catalog;
        catalog
            .archetypes()
            .filter(|arch| arch.is_immobile_by_default() && shows(&harness, arch.unit_type_id))
            .flat_map(|arch| {
                arch.trains_units
                    .iter()
                    .filter_map(|slug| catalog.get(catalog.id_by_slug(slug)?).ok())
                    .map(move |unit| (arch.unit_type_id, unit))
            })
            .filter(|(_, unit)| fighter(unit) && unit.gas_cost == 0)
            .min_by_key(|(_, unit)| unit.mineral_cost)
            .map(|(structure, unit)| (structure, unit.unit_type_id))
            .expect("a presentable structure that trains a soldier")
    };
    let structure = structure_near(&mut harness, worker, structure_type, LOCAL_PLAYER);
    let spot = harness.open_ground(harness.simulated_position(structure), 7.0);
    let standing = harness
        .world_mut()
        .spawn_unit(
            soldier_type,
            LOCAL_PLAYER,
            battle_harness::sim_position(spot),
        )
        .expect("open ground");
    run_ticks(&mut harness, 3);
    harness.look_at_unit(structure);
    harness.select(structure);
    harness.step(1);
    harness.tap_key(RALLY_KEYS[0]);
    assert!(matches!(mode(&harness), CommandMode::Rally { .. }));
    let at = harness.unit_on_screen(standing);
    harness.click(MouseButton::Left, at);
    let train = position_of(&harness, |action| {
        *action == CardAction::Train(soldier_type)
    })
    .expect("the soldier's entry");
    harness.tap_key(key_at(&harness, train));
    let known: Vec<EntityId> = harness.world().entities.keys().copied().collect();
    let mut built = None;
    for _ in 0..200 {
        run_ticks(&mut harness, 10);
        built = harness
            .world()
            .entities
            .values()
            .find(|unit| {
                unit.owner == LOCAL_PLAYER
                    && unit.unit_type_id == soldier_type
                    && !known.contains(&unit.id)
            })
            .map(|unit| unit.id);
        if built.is_some_and(|unit| harness.simulated_position(unit).distance(spot) < 2.5) {
            break;
        }
    }
    let built = built.unwrap_or_else(|| panic!("a soldier is built: {}", harness.status()));
    assert!(harness.simulated_position(built).distance(spot) < 2.5);
    run_ticks(&mut harness, 25);

    let enemy_at = harness.open_ground(spot, 4.0);
    let enemy = harness
        .world_mut()
        .spawn_unit(soldier_type, ENEMY, battle_harness::sim_position(enemy_at))
        .expect("open ground");
    let mut fought = false;
    for _ in 0..50 {
        run_ticks(&mut harness, 1);
        fought |= harness.world().entities[&built].current_target == Some(enemy);
    }
    assert!(
        fought,
        "the new soldier stood by: {:?}",
        harness.world().entities[&built].order_queue
    );
}

/// Plan `2026-11-23-stance-checked-orders` P-5 (B-171): an armed producing structure (found by
/// property) told to attack one enemy drops that attack on Stop, by key and by its card button,
/// and then picks the target it picks when idle at the same spot; its production queue and its
/// rally survive the Stop (5.0.14 `CAbilStop` drops orders only, `core` AbilData:1013-1027).
#[test]
fn stop_on_an_armed_structure_drops_its_attack_and_keeps_production_and_rally() {
    let mut harness = skirmish();
    fund(&mut harness);
    let worker = worker(&harness);
    let (structure_type, enemy_type) = {
        let world = harness.world();
        let structure_type = world
            .catalog
            .archetypes()
            .find(|archetype| {
                archetype.is_immobile_by_default()
                    && archetype.stance_armed(None)
                    && !archetype.trains_units.is_empty()
                    && archetype.ground_weapon.is_some()
                    && shows(&harness, archetype.unit_type_id)
            })
            .expect("a presentable armed structure that trains units")
            .unit_type_id;
        let enemy_type = world
            .catalog
            .archetypes()
            .filter(|archetype| {
                !archetype.is_immobile_by_default()
                    && archetype.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && shows(&harness, archetype.unit_type_id)
            })
            .max_by_key(|archetype| archetype.max_hp)
            .expect("a ground unit")
            .unit_type_id;
        (structure_type, enemy_type)
    };
    let structure = structure_near(&mut harness, worker, structure_type, LOCAL_PLAYER);
    let (centre, reach) = {
        let world = harness.world();
        let archetype = world.catalog.get(structure_type).expect("its archetype");
        let range = archetype
            .ground_weapon
            .as_ref()
            .expect("a ground weapon")
            .max_range
            .to_f32();
        let radius = archetype.collision_radius.to_f32()
            + world
                .catalog
                .get(enemy_type)
                .expect("enemy")
                .collision_radius
                .to_f32();
        (harness.simulated_position(structure), (radius, range))
    };
    // Two held enemies in range, one nearer than the other; the setup holds them so that they
    // stand still, and every order under test arrives by input.
    let (radius, range) = reach;
    let mut enemies = Vec::new();
    for (side, gap) in [(1.0_f32, 0.5_f32), (-1.0, range - 1.0)] {
        let at = centre + Vec2::new(side * (radius + gap), 0.0);
        let world = harness.world_mut();
        let enemy = world
            .spawn_unit(enemy_type, ENEMY, battle_harness::sim_position(at))
            .expect("an enemy beside the structure");
        world
            .entities
            .get_mut(&enemy)
            .expect("just spawned")
            .issue_order(UnitOrder::HoldPosition, false)
            .expect("a hold");
        enemies.push(enemy);
    }
    let idle = acquired_target(&mut harness, structure);
    let focus = *enemies
        .iter()
        .find(|enemy| **enemy != idle)
        .expect("two enemies");

    harness.look_at_unit(structure);
    harness.select(structure);
    harness.step(1);
    let rally_at = harness.open_ground(centre, 8.0);
    let on_screen = harness.ground_on_screen(rally_at);
    harness.click(MouseButton::Right, on_screen);
    let train = position_of(&harness, |action| matches!(action, CardAction::Train(_)))
        .expect("the structure trains something");
    harness.tap_key(key_at(&harness, train));
    run_ticks(&mut harness, 1);
    let (queue, rally) = {
        let unit = &harness.world().entities[&structure];
        (unit.production_queue.clone(), unit.rallies.clone())
    };
    assert!(!queue.is_empty(), "a job: {}", harness.status());
    assert!(!rally.is_empty(), "a rally: {}", harness.status());

    for by_key in [true, false] {
        harness
            .world_mut()
            .entities
            .get_mut(&structure)
            .expect("the structure")
            .issue_order(UnitOrder::attack(focus), false)
            .expect("an attack");
        run_ticks(&mut harness, 1);
        assert!(has_explicit_attack(&harness, structure), "told to attack");
        assert_eq!(
            harness.world().entities[&structure].current_target,
            Some(focus)
        );
        if by_key {
            harness.tap_key(STOP_KEY);
        } else {
            harness.step(1);
            let stop = geometry(&harness).card_fixed[0].expect("Stop on the card");
            harness.click(MouseButton::Left, point(stop));
        }
        assert_eq!(
            pending(&harness)
                .into_iter()
                .map(|c| c.order)
                .collect::<Vec<_>>(),
            [UnitOrder::Stop],
            "by key {by_key}: {}",
            harness.status()
        );
        run_ticks(&mut harness, 1);
        assert!(!has_explicit_attack(&harness, structure), "by key {by_key}");
        assert_eq!(
            acquired_target(&mut harness, structure),
            idle,
            "by key {by_key}"
        );
        let unit = &harness.world().entities[&structure];
        assert_eq!(unit.production_queue.len(), queue.len(), "by key {by_key}");
        assert_eq!(unit.rallies, rally, "by key {by_key}");
    }
}

/// Arms the Attack mode by the key of the card's Attack entry.
fn arm_attack(harness: &mut Harness) {
    harness.step(1);
    tap_label(harness, CardLabel::Attack);
    assert_eq!(mode(harness), CommandMode::AttackMove);
}

/// Plan `2026-11-23-stance-checked-orders` P-7 (B-173): an armed structure shows Attack, and an
/// A-click on an enemy in its range attacks that enemy; the unarmed base shows no Attack.
#[test]
fn an_armed_structure_attacks_an_enemy_clicked_in_attack_mode() {
    let mut harness = skirmish();
    let base = harness.local_structure();
    harness.look_at_unit(base);
    harness.select(base);
    harness.step(1);
    assert!(
        !labels_on_card(&harness).contains(&CardLabel::Attack),
        "the unarmed base has no Attack"
    );
    let worker = worker(&harness);
    let structure_type = harness
        .world()
        .catalog
        .archetypes()
        .find(|archetype| {
            archetype.is_immobile_by_default()
                && archetype.stance_armed(None)
                && archetype.ground_weapon.is_some()
                // Placed with no power source: one that needs power would hold its weapon.
                && archetype.capabilities.power_user.is_none()
                && shows(&harness, archetype.unit_type_id)
        })
        .expect("a presentable armed structure with a ground weapon")
        .unit_type_id;
    let structure = structure_near(&mut harness, worker, structure_type, LOCAL_PLAYER);
    let enemy_type = harness.world().entities[&worker].unit_type_id;
    let centre = harness.simulated_position(structure);
    let reach = {
        let archetype = harness.world().catalog.get(structure_type).unwrap();
        archetype.collision_radius.to_f32() + 1.0
    };
    let enemy = harness
        .world_mut()
        .spawn_unit(
            enemy_type,
            ENEMY,
            battle_harness::sim_position(centre + Vec2::new(reach, 0.0)),
        )
        .expect("an enemy beside the structure");
    run_ticks(&mut harness, 1);
    harness.look_at_unit(structure);
    harness.select(structure);
    arm_attack(&mut harness);
    let on_screen = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Left, on_screen);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(orders[0].order, UnitOrder::attack(enemy));
    assert_eq!(orders[0].entities, [structure]);
    run_ticks(&mut harness, 1);
    assert!(
        has_explicit_attack(&harness, structure) || !harness.world().entities.contains_key(&enemy)
    );
}

/// Plan `2026-11-23-stance-checked-orders` P-7 and D-6: a mobile armed unit A-clicked on an
/// enemy attacks that unit, not the ground it stood on.
#[test]
fn a_walker_attacks_an_enemy_clicked_in_attack_mode() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    let worker_type = harness.world().entities[&worker].unit_type_id;
    let enemy = spawn_beside(&mut harness, worker, worker_type, ENEMY);
    harness.look_at_unit(worker);
    harness.select(worker);
    arm_attack(&mut harness);
    let on_screen = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Left, on_screen);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(
        orders[0].order,
        UnitOrder::attack(enemy),
        "not an attack-move"
    );
    assert_eq!(orders[0].entities, [worker]);
    assert_eq!(mode(&harness), CommandMode::Normal);
}

/// The labels of the card on show.
fn labels_on_card(harness: &Harness) -> Vec<CardLabel> {
    card(harness)
        .slots
        .iter()
        .flatten()
        .map(|slot| slot.label)
        .collect()
}

#[test]
fn a_card_order_is_queued_with_shift() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    harness.select(worker);
    harness.step(1);
    let stop = geometry(&harness).card_fixed[0].expect("Stop");

    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.click(MouseButton::Left, point(stop));
    });

    let orders = pending(&harness);
    assert_eq!(orders.len(), 1);
    assert!(orders[0].queue);
}

// --- Training and the queue panel ---------------------------------------------------------------

/// Selects the base with a funded player, and returns it with the position of its first product.
fn base_and_product(harness: &mut Harness) -> (EntityId, usize) {
    fund(harness);
    let base = harness.local_structure();
    harness.look_at_unit(base);
    harness.select(base);
    assert_eq!(harness.selection().ids(), [base]);
    let position = position_of(harness, |action| matches!(action, CardAction::Train(_)))
        .expect("a base trains something");
    (base, position)
}

#[test]
fn train_cancel_and_refund_through_the_queue_panel() {
    let mut harness = skirmish();
    let (base, position) = base_and_product(&mut harness);

    click_slot(&mut harness, position);
    assert_eq!(pending(&harness)[0].entities, [base]);
    run_ticks(&mut harness, 1);

    let CardAction::Train(product) = card(&harness).slots[position].as_ref().unwrap().action else {
        panic!("the slot changed");
    };
    let cost = harness.world().catalog.get(product).unwrap().mineral_cost;
    assert_eq!(minerals(&harness), RICH - cost);
    assert_eq!(panel(&harness).structure, Some(base));
    harness.step(1);
    let row = geometry(&harness).queue[0].expect("the job has a row");

    harness.click(MouseButton::Left, point(row));
    assert_eq!(
        pending(&harness)[0].order,
        UnitOrder::CancelProduction { job_index: 0 }
    );
    assert_eq!(pending(&harness)[0].entities, [base]);
    assert_eq!(harness.selection().ids(), [base], "a row is not the world");

    // While it waits for its tick, a second click cannot address a stale index.
    harness.click(MouseButton::Left, point(row));
    assert_eq!(pending(&harness).len(), 1);

    run_ticks(&mut harness, 1);
    assert_eq!(minerals(&harness), RICH, "a cancelled job refunds in full");
    assert_eq!(panel(&harness).structure, None);
    assert_eq!(geometry(&harness).queue[0], None);
}

#[test]
fn a_train_key_issues_exactly_one_job() {
    let mut harness = skirmish();
    let (base, position) = base_and_product(&mut harness);

    harness.tap_key(key_at(&harness, position));

    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(orders[0].entities, [base]);
    assert!(matches!(orders[0].order, UnitOrder::Produce { .. }));
}

/// At the smallest window the game is laid out for, a full queue shows each job's picture with its bar
/// inside it, side by side, clear of the card.
#[test]
fn a_small_window_shows_the_whole_queue_beside_the_card() {
    let mut harness = skirmish();
    let (_, position) = base_and_product(&mut harness);
    let window = harness.window();
    let mut entity = harness.app.world_mut().entity_mut(window);
    let mut window = entity.get_mut::<Window>().expect("a window");
    window.resolution.set(1024.0, 768.0);
    harness.step(3);
    for _ in 0..SINGLE_LINE_ROWS {
        harness.tap_key(key_at(&harness, position));
        run_ticks(&mut harness, 1);
    }
    harness.step(2);

    let shown = geometry(&harness);
    let card = shown.card_column.expect("the card");
    assert!(card.right() <= 1024.0, "{card:?}");
    let room = shown.queue_column.expect("the queue's room");
    assert!(room.right() < card.left(), "{room:?} under {card:?}");
    let mut left = room.left();
    let jobs = shown.queue.iter().zip(&shown.queue_bars);
    for (picture, bar) in jobs.take(SINGLE_LINE_ROWS) {
        let (picture, bar) = (picture.expect("a job"), bar.expect("its bar"));
        assert!(picture.left() >= left, "{picture:?} over its neighbour");
        assert!(room.contains_rect(picture), "{picture:?} outside {room:?}");
        assert!(picture.width() >= 30.0, "{picture:?} is no target");
        assert!(picture.contains_rect(bar), "{bar:?} outside {picture:?}");
        left = picture.right();
    }
}

/// A laptop of 1920 × 1080 at twice the scale has 960 × 540 points: every place of the queue is whole
/// there, none covers another, and a click on a job cancels that job.
#[test]
fn a_laptop_at_twice_the_scale_shows_and_cancels_all_five_jobs() {
    let mut harness = skirmish();
    let (base, position) = base_and_product(&mut harness);
    let window = harness.window();
    let mut entity = harness.app.world_mut().entity_mut(window);
    let mut window = entity.get_mut::<Window>().expect("a window");
    window.resolution.set(960.0, 540.0);
    harness.step(3);
    for _ in 0..SINGLE_LINE_ROWS {
        harness.tap_key(key_at(&harness, position));
        run_ticks(&mut harness, 1);
    }
    harness.step(2);

    let shown = geometry(&harness);
    // Places are rounded to pixels.
    let room = shown.queue_column.expect("the queue's room").expand(0.5);
    let jobs = &shown.queue[..SINGLE_LINE_ROWS];
    let pictures: Vec<_> = jobs.iter().map(|job| job.expect("a job")).collect();
    for (index, picture) in pictures.iter().enumerate() {
        assert!(room.contains_rect(*picture), "{picture:?} outside {room:?}");
        // What is cut off is not in the rectangle, so a cut place is narrower than it is high.
        assert!(
            (picture.width() - picture.height()).abs() < 0.1,
            "{picture:?}"
        );
        let mut others = pictures[index + 1..].iter();
        assert!(others.all(|other| !picture.intersects(*other)));
    }

    // From the last to the first, so that the others keep their places and numbers.
    for (index, picture) in pictures.iter().enumerate().rev() {
        harness.click(MouseButton::Left, point(*picture));
        let orders = pending(&harness);
        assert_eq!(orders.len(), 1, "status: {}", harness.status());
        assert_eq!(orders[0].entities, [base]);
        let job_index = u32::try_from(index).unwrap();
        assert_eq!(orders[0].order, UnitOrder::CancelProduction { job_index });
        run_ticks(&mut harness, 1);
        harness.step(1);
        let left = &harness.world().entities[&base].production_queue;
        assert_eq!(left.len(), index);
    }
}

/// The bay a pod touches shows two large pictures with their own bars and the longer queue, in the
/// smallest window too; both panels say what the pod does, and a press goes to the bay whose next
/// line is free first.
#[test]
fn a_bay_beside_a_pod_shows_two_units_at_work() {
    let mut harness = skirmish();
    fund(&mut harness);
    let worker = worker(&harness);
    let [bay_type, pod_type] =
        ["assembly_bay_dome", "duplicator_module_pod"].map(|name| slug(&harness, name));
    let plain = structure_near(&mut harness, worker, bay_type, LOCAL_PLAYER);
    let bay = structure_near(&mut harness, worker, bay_type, LOCAL_PLAYER);
    let corner = harness.world().map.structures()[&bay].top_left;
    let beside = [(3, 0), (0, 3), (-2, 0), (0, -2)];
    let pod = beside
        .into_iter()
        .find_map(|(dx, dy)| {
            let x = corner.0.checked_add_signed(dx)?;
            let y = corner.1.checked_add_signed(dy)?;
            let world = harness.world_mut();
            world.spawn_structure(pod_type, LOCAL_PLAYER, x, y).ok()
        })
        .expect("free cells beside the bay");
    run_ticks(&mut harness, 2);
    // Where the pod touches both bays, the older one has it.
    let link = model(&harness).view.module_link(pod).copied();
    let served = link.and_then(|link| link.serves).expect("the pod serves");
    let (plain, bay) = if served == bay {
        (plain, bay)
    } else {
        (bay, plain)
    };

    harness.look_at_unit(pod);
    harness.select(pod);
    harness.step(1);
    assert_eq!(
        model(&harness).module_line,
        "Assembly Bay Dome beside it: 2 units at once"
    );
    assert!(geometry(&harness).module_line.is_some());

    harness.look_at_unit(bay);
    harness.select(bay);
    let train = position_of(&harness, |action| matches!(action, CardAction::Train(_)))
        .expect("the bay trains something");
    let CardAction::Train(unit_type) = card(&harness).slots[train].as_ref().unwrap().action else {
        panic!("found as one");
    };
    // One job in each bay: the plain one is busy, the other has a line free.
    for structure in [plain, bay] {
        let world = harness.world_mut();
        let queued = world.try_queue_production(LOCAL_PLAYER, &[structure], unit_type);
        queued.expect("a funded bay trains");
    }
    run_ticks(&mut harness, 1);
    let halfway = (harness.simulated_position(plain) + harness.simulated_position(bay)) * 0.5;
    harness.look_at(halfway);
    harness.select(bay);
    let spot = harness.unit_on_screen(plain);
    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.click(MouseButton::Left, spot);
    });
    assert_eq!(harness.selection().ids().len(), 2);
    harness.tap_key(key_at(&harness, train));
    run_ticks(&mut harness, 1);
    let jobs = |id| harness.world().entities[&id].production_queue.len();
    assert_eq!((jobs(plain), jobs(bay)), (1, 2));

    harness.look_at_unit(bay);
    harness.select(bay);
    for _ in 2..QUEUE_ROWS {
        harness.tap_key(key_at(&harness, train));
        run_ticks(&mut harness, 1);
    }
    let window = harness.window();
    let mut entity = harness.app.world_mut().entity_mut(window);
    let mut window = entity.get_mut::<Window>().expect("a window");
    window.resolution.set(1024.0, 768.0);
    harness.step(3);
    assert_eq!(
        model(&harness).module_line,
        "Duplicator Module Pod: 2 units at once"
    );
    let shown = geometry(&harness);
    let room = shown.queue_column.expect("the queue's room");
    let pictures = shown.queue.map(|picture| picture.expect("a job"));
    assert!(pictures.iter().all(|picture| room.contains_rect(*picture)));
    for (index, picture) in pictures.iter().enumerate() {
        let mut others = pictures[index + 1..].iter();
        assert!(others.all(|other| !picture.intersects(*other)));
    }
    assert_eq!(pictures[0].size(), pictures[1].size());
    assert!(pictures[1].width() > pictures[2].width());
    assert!(
        pictures[2].width() >= 18.0,
        "{:?} is no target",
        pictures[2]
    );
    let stands = panel(&harness).rows.map(|row| row.expect("a job").stands);
    assert_eq!(stands[..3], [false, false, true]);
}

#[test]
fn train_goes_to_the_shorter_queue() {
    let mut harness = skirmish();
    let (first, position) = base_and_product(&mut harness);
    let base_type = harness.world().entities[&first].unit_type_id;
    let at = harness.world().entities[&first].position;
    let (x, y) = harness.world().map.world_to_cell(at).unwrap();
    let second = harness
        .world_mut()
        .spawn_structure(base_type, LOCAL_PLAYER, x + 8, y)
        .expect("open ground beside the base");
    run_ticks(&mut harness, 1);
    let spot = harness.unit_on_screen(second);
    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.click(MouseButton::Left, spot);
    });
    assert_eq!(harness.selection().ids().len(), 2);
    let (low, high) = (first.min(second), first.max(second));

    harness.tap_key(key_at(&harness, position));
    run_ticks(&mut harness, 1);
    harness.tap_key(key_at(&harness, position));
    harness.tap_key(key_at(&harness, position));

    let chosen: Vec<_> = pending(&harness).iter().map(|c| c.entities[0]).collect();
    assert_eq!(
        chosen,
        [high, low],
        "the empty queue first, then the tie goes to the lower ID"
    );
    assert!(!panel(&harness).lines().is_empty());
}

#[test]
fn cancelling_a_foundation_refunds_three_quarters() {
    let mut harness = skirmish();
    let (_, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    harness.tap_key(BUILD_KEY);
    let position = turn_to(&mut harness, structure);
    harness.tap_key(key_at(&harness, position));
    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);
    let foundation = run_until_laid(&mut harness);
    let cost = harness.world().catalog.get(structure).unwrap().mineral_cost;
    assert_eq!(minerals(&harness), RICH - cost);

    harness.look_at_unit(foundation);
    harness.select(foundation);
    assert_eq!(harness.selection().ids(), [foundation]);
    assert!(panel(&harness).foundation.is_some());
    harness.step(1);
    let cancel = geometry(&harness)
        .queue_cancel
        .expect("the panel offers it");
    harness.click(MouseButton::Left, point(cancel));
    assert_eq!(
        pending(&harness)[0].order,
        UnitOrder::CancelConstruction,
        "status: {}",
        harness.status()
    );
    run_ticks(&mut harness, 1);

    let refund = cost * CONSTRUCTION_CANCEL_REFUND_PERCENT / 100;
    assert_eq!(minerals(&harness), RICH - cost + refund);
    assert!(!harness.world().entities.contains_key(&foundation));
}

/// The key that trains in the finished structure does nothing destructive while it is raised: no
/// key of a card position cancels, only the Cancel's own key and its button beside Hold.
#[test]
fn no_card_position_cancels_an_unfinished_building() {
    let mut harness = skirmish();
    let (_, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    harness.tap_key(BUILD_KEY);
    let position = turn_to(&mut harness, structure);
    harness.tap_key(key_at(&harness, position));
    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);
    let foundation = run_until_laid(&mut harness);
    harness.look_at_unit(foundation);
    harness.select(foundation);
    harness.step(1);
    for key in COMMAND_CARD_KEYS {
        harness.tap_key(key);
        assert!(pending(&harness).is_empty(), "{:?}", pending(&harness));
        harness.tap_key(CANCEL_KEY);
    }

    let (position, slot) = fixed_slot(&harness, CardLabel::CancelBuild).expect("Cancel build");
    assert_eq!(slot.key, CANCEL_BUILD_KEY);
    harness.tap_key(CANCEL_BUILD_KEY);
    assert_eq!(pending(&harness).len(), 1);
    assert_eq!(pending(&harness)[0].order, UnitOrder::CancelConstruction);
    harness.step(1);
    let button = geometry(&harness).card_fixed[position].expect("drawn");
    harness.click(MouseButton::Left, point(button));
    assert_eq!(pending(&harness).len(), 2);
    assert_eq!(pending(&harness)[1].order, UnitOrder::CancelConstruction);
}

#[test]
fn the_build_key_opens_the_list_with_a_foundation_in_the_selection() {
    let mut harness = skirmish();
    let (builder, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    arm_placement(&mut harness, structure);
    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);
    let foundation = run_until_laid(&mut harness);
    select_together(&mut harness, &[builder, foundation]);

    harness.tap_key(BUILD_KEY);

    assert_eq!(card(&harness).page, CardPage::Build { page: 0 });
}

// --- Ordered and not begun ----------------------------------------------------------------------

/// The sites the planned-site markers stand on, as minimum corners read back from their quads,
/// sorted.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a marker lies on the map, so its corner is a small non-negative cell"
)]
fn marked(harness: &mut Harness) -> Vec<(u32, u32)> {
    let world = harness.app.world_mut();
    let mut sites: Vec<(u32, u32)> = world
        .query_filtered::<(&Transform, &Visibility), With<PlannedSiteMarker>>()
        .iter(world)
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(at, _)| {
            (
                (at.translation.x - at.scale.x / 2.0) as u32,
                (at.translation.z - at.scale.z / 2.0) as u32,
            )
        })
        .collect();
    sites.sort_unstable();
    sites
}

fn order(harness: &mut Harness, player: PlayerId, unit: EntityId, order: UnitOrder, queue: bool) {
    let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
    let (world, commands) = session.world_and_commands();
    commands
        .submit_selection(
            world.expect("committed battle"),
            player,
            &[unit],
            order,
            queue,
        )
        .expect("the client admits the order");
}

fn build_at(structure: UnitTypeId, cell: (u32, u32)) -> UnitOrder {
    UnitOrder::Build {
        structure_type: structure,
        cell_x: cell.0,
        cell_y: cell.1,
    }
}

/// A second free site for `structure`, clear of the one at [`SITE_CORNER`].
fn second_site(harness: &Harness, player: PlayerId, structure: UnitTypeId) -> (u32, u32) {
    (4..24_u32)
        .map(|step| (SITE_CORNER.0 + step, SITE_CORNER.1))
        .find(|&(x, y)| {
            harness
                .world()
                .preview_site(player, structure, x, y)
                .is_ok()
        })
        .expect("the plateau has room for a second site")
}

/// Runs the battle until `done` holds.
fn run_until(harness: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    harness.resume();
    for _ in 0..2 * WALK_FRAMES {
        if done(harness) {
            harness.pause();
            return;
        }
        harness.step(1);
    }
    panic!("{what}: {}", harness.status());
}

fn structures_of(harness: &Harness, structure: UnitTypeId) -> usize {
    harness
        .world()
        .entities
        .values()
        .filter(|unit| unit.unit_type_id == structure && unit.owner == LOCAL_PLAYER)
        .count()
}

fn dropped(harness: &Harness) -> Vec<String> {
    let feed = harness.app.world().resource::<BattleFeed>();
    feed.dropped().map(|line| line.text.clone()).collect()
}

#[test]
fn a_planned_site_is_marked_from_the_order_until_its_foundation_is_laid() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let second = second_site(&harness, LOCAL_PLAYER, structure);
    let standing = structures_of(&harness, structure);
    assert_eq!(marked(&mut harness), []);

    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    harness.step(2);
    assert_eq!(harness.pending_orders(), 1, "the match is paused");
    assert_eq!(marked(&mut harness), [SITE_CORNER], "marked at once");
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, second),
        true,
    );
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(
        marked(&mut harness),
        [SITE_CORNER, second],
        "a queue of two"
    );

    run_until(&mut harness, "the first foundation", |harness| {
        structures_of(harness, structure) == standing + 1
    });
    harness.step(2);
    assert_eq!(marked(&mut harness), [second], "the first one is laid");
    run_until(&mut harness, "the second foundation", |harness| {
        structures_of(harness, structure) == standing + 2
    });
    harness.step(2);
    assert_eq!(marked(&mut harness), []);
    assert_eq!(dropped(&harness), Vec::<String>::new());
}

#[test]
fn a_stopped_building_order_loses_its_marker_without_a_message() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(marked(&mut harness), [SITE_CORNER]);

    order(&mut harness, LOCAL_PLAYER, builder, UnitOrder::Stop, false);
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(marked(&mut harness), []);
    assert_eq!(dropped(&harness), Vec::<String>::new());
}

#[test]
fn a_dropped_building_order_says_so_marks_the_minimap_and_outlasts_other_news() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let archetype = harness.world().catalog.get(structure).unwrap().clone();
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    run_ticks(&mut harness, 2);
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = 0;
    run_until(&mut harness, "the order is dropped", |harness| {
        harness.world().entities[&builder].order_queue.is_empty()
    });
    harness.step(2);

    assert_eq!(marked(&mut harness), []);
    let line = format!(
        "{} not built: not enough minerals (need {}, have 0)",
        archetype.display_name, archetype.mineral_cost
    );
    assert_eq!(dropped(&harness), std::slice::from_ref(&line));
    assert!(geometry(&harness).dropped.is_some(), "drawn");
    let log = harness.app.world().resource::<AlertLog>();
    assert!(
        log.alerts()
            .iter()
            .any(|alert| alert.kind == AlertKind::DroppedBuild),
        "Space jumps to the site"
    );
    assert_eq!(log.pings().len(), 1, "the minimap rings the site");

    let mut feed = harness.app.world_mut().resource_mut::<BattleFeed>();
    for text in ["one", "two", "three", "four", "five", "six"] {
        feed.begin_line(FeedTone::Refusal, 0.0).push_str(text);
    }
    assert_eq!(dropped(&harness), [line]);
}

/// The reason line of the one building order that ended, once the builder's queue is empty.
fn drop_line(harness: &mut Harness, builder: EntityId) -> String {
    run_until(harness, "the order is dropped", |harness| {
        harness
            .world()
            .entities
            .get(&builder)
            .is_none_or(|unit| unit.order_queue.is_empty())
    });
    harness.step(2);
    let lines = dropped(harness);
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.concat()
}

#[test]
fn a_site_a_unit_holds_is_reported_with_what_keeps_it() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let squatter_type = slug(&harness, OVERCLOCKED);
    let name = harness
        .world()
        .catalog
        .get(structure)
        .unwrap()
        .display_name
        .clone();
    let middle = SimVec2::new(
        SimScalar::from_num(SITE_CORNER.0 + 1) + SimScalar::HALF,
        SimScalar::from_num(SITE_CORNER.1 + 1) + SimScalar::HALF,
    );
    let squatter = harness
        .world_mut()
        .spawn_unit(squatter_type, LOCAL_PLAYER, middle)
        .expect("the site is open ground");
    run_ticks(&mut harness, 1);
    order(
        &mut harness,
        LOCAL_PLAYER,
        squatter,
        UnitOrder::HoldPosition,
        false,
    );
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    run_ticks(&mut harness, 2);
    assert_eq!(
        drop_line(&mut harness, builder),
        format!("{name} not built: a unit on Hold Position stands on the site")
    );
}

#[test]
fn a_site_no_path_leads_to_is_reported_as_unreachable() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let name = harness
        .world()
        .catalog
        .get(structure)
        .unwrap()
        .display_name
        .clone();
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, MESA_SITE),
        false,
    );
    run_ticks(&mut harness, 2);
    assert_eq!(
        drop_line(&mut harness, builder),
        format!("{name} not built: the builder could not reach the site")
    );
}

/// A worker that cannot get to its field stands idle: the feed says which unit and which task, and
/// Space leads there.
#[test]
fn a_worker_that_cannot_reach_its_minerals_is_named_and_space_leads_to_it() {
    let mut harness = skirmish();
    let kind = harness.world().entities[&worker(&harness)].unit_type_id;
    let name = harness
        .world()
        .catalog
        .get(kind)
        .unwrap()
        .display_name
        .clone();
    let mesa = SimVec2::new(
        SimScalar::from_num(MESA_SITE.0) + SimScalar::HALF,
        SimScalar::from_num(MESA_SITE.1) + SimScalar::HALF,
    );
    let stranded = harness
        .world_mut()
        .spawn_unit(kind, LOCAL_PLAYER, mesa)
        .expect("the mesa is open ground");
    run_ticks(&mut harness, 1);
    let minerals = UnitOrder::Harvest {
        target: ResourceNodeId(0),
    };
    order(&mut harness, LOCAL_PLAYER, stranded, minerals, false);
    run_ticks(&mut harness, 2);
    run_until(&mut harness, "the worker gives up", |harness| {
        harness.world().entities[&stranded].order_queue.is_empty()
    });
    harness.step(2);

    let feed = harness.app.world().resource::<BattleFeed>();
    let lines: Vec<&str> = feed.lines().map(|line| line.text.as_str()).collect();
    assert_eq!(lines, [format!("{name} could not reach the minerals")]);

    harness.look_at(Vec2::ZERO);
    harness.tap_key(ALERT_JUMP_KEY);
    let at = harness.simulated_position(stranded);
    let world = harness.app.world_mut();
    let camera = world.query::<&RtsCamera>().single(world);
    assert!(camera.target.distance(at) < 1.0, "{:?}", camera.target);
}

/// Kills `builder` while it walks to the sites of its building orders.
fn lose(harness: &mut Harness, builder: EntityId, orders: usize) {
    run_ticks(harness, 2);
    harness.step(2);
    assert_eq!(marked(harness).len(), orders, "{}", harness.status());
    harness
        .world_mut()
        .entities
        .get_mut(&builder)
        .expect("the builder walks")
        .hp = SimScalar::ZERO;
}

#[test]
fn a_builder_lost_on_the_way_says_so_and_marks_the_site() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let name = harness
        .world()
        .catalog
        .get(structure)
        .unwrap()
        .display_name
        .clone();
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    lose(&mut harness, builder, 1);
    assert_eq!(
        drop_line(&mut harness, builder),
        format!("{name} not built: the builder was lost")
    );
    assert_eq!(marked(&mut harness), []);
    let log = harness.app.world().resource::<AlertLog>();
    assert!(
        log.alerts()
            .iter()
            .any(|alert| alert.kind == AlertKind::DroppedBuild),
        "Space jumps to the site"
    );
    assert_eq!(log.pings().len(), 1, "the minimap rings the site");
}

#[test]
fn a_lost_builder_with_queued_buildings_gives_one_notice_with_their_count() {
    let mut harness = skirmish();
    let (builder, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let second = second_site(&harness, LOCAL_PLAYER, structure);
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, SITE_CORNER),
        false,
    );
    order(
        &mut harness,
        LOCAL_PLAYER,
        builder,
        build_at(structure, second),
        true,
    );
    lose(&mut harness, builder, 2);
    assert_eq!(
        drop_line(&mut harness, builder),
        "2 buildings not built: the builder was lost"
    );
    let log = harness.app.world().resource::<AlertLog>();
    assert_eq!(log.pings().len(), 1, "one notice, one ring");
}

#[test]
fn an_enemy_building_order_shows_nothing() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    harness.world_mut().player_resources[PlayerSlot::ALL[1]].minerals = RICH;
    let theirs = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == ENEMY && !unit.is_immobile)
        .expect("the enemy has a worker")
        .id;
    order(
        &mut harness,
        ENEMY,
        theirs,
        build_at(structure, SITE_CORNER),
        false,
    );
    harness.step(2);
    assert_eq!(harness.pending_orders(), 1);
    assert_eq!(marked(&mut harness), [], "not while it waits");
    run_ticks(&mut harness, 2);
    harness.step(2);
    assert_eq!(
        harness.world().entities[&theirs].order_queue.len(),
        1,
        "the control: the enemy holds the order"
    );
    assert_eq!(marked(&mut harness), []);
    harness
        .world_mut()
        .entities
        .get_mut(&theirs)
        .expect("the enemy worker walks")
        .hp = SimScalar::ZERO;
    run_ticks(&mut harness, 1);
    harness.step(2);
    assert!(!harness.world().entities.contains_key(&theirs));
    assert_eq!(dropped(&harness), Vec::<String>::new());
    let log = harness.app.world().resource::<AlertLog>();
    assert_eq!(log.pings().len(), 0);
}

// --- The ghost ----------------------------------------------------------------------------------

fn ghost(harness: &mut Harness) -> (Visibility, Transform, Handle<StandardMaterial>) {
    let world = harness.app.world_mut();
    let (visibility, transform, material) = world
        .query_filtered::<(&Visibility, &Transform, &MeshMaterial3d<StandardMaterial>), With<PlacementGhost>>()
        .single(world);
    (*visibility, *transform, material.0.clone())
}

fn assert_ghost_is(harness: &mut Harness, legal: bool) {
    let (visibility, _, material) = ghost(harness);
    assert_ne!(visibility, Visibility::Hidden);
    let assets = harness.app.world().resource::<PlacementGhostAssets>();
    let wanted = if legal {
        &assets.legal
    } else {
        &assets.refused
    };
    assert_eq!(material, *wanted);
}

/// While a module is placed, the buildings that could take one are marked, and a red site says why
/// at the pointer: one that already has a module, finished or not, takes no second.
#[test]
fn placing_a_module_marks_who_could_take_it_and_says_why_beside_the_pointer() {
    let mut harness = skirmish();
    fund(&mut harness);
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .gas = RICH;
    let worker = worker(&harness);
    let [bay_type, pod_type] =
        ["assembly_bay_dome", "duplicator_module_pod"].map(|name| slug(&harness, name));
    let free = structure_near(&mut harness, worker, bay_type, LOCAL_PLAYER);
    let taken = structure_near(&mut harness, worker, bay_type, LOCAL_PLAYER);
    let corner = harness.world().map.structures()[&taken].top_left;
    let pod = [(3, 0), (0, 3), (-2, 0), (0, -2)]
        .into_iter()
        .find_map(|(dx, dy)| {
            let x = corner.0.checked_add_signed(dx)?;
            let y = corner.1.checked_add_signed(dy)?;
            let world = harness.world_mut();
            world.spawn_structure(pod_type, LOCAL_PLAYER, x, y).ok()
        })
        .expect("free cells beside the bay");
    run_ticks(&mut harness, 2);
    harness.select(worker);
    assert_eq!(hosts(&harness), [], "nothing is being placed");
    arm_placement(&mut harness, pod_type);
    harness.step(1);
    assert_eq!(hosts(&harness), [free]);
    assert_eq!(shown_host_marks(&mut harness), 1);

    // Still being built, a module holds its building as a finished one does.
    harness
        .world_mut()
        .entities
        .get_mut(&pod)
        .expect("the pod")
        .is_completed = false;
    run_ticks(&mut harness, 1);
    assert_eq!(hosts(&harness), [free]);

    // A site with a gap to every building is red, and says so under the pointer.
    let spot = {
        let world = harness.world();
        let archetype = world.catalog.get(pod_type).unwrap();
        let origin = harness.simulated_position(free);
        (-8..=8)
            .flat_map(|x| (-8..=8).map(move |y| origin + Vec2::new(x as f32, y as f32)))
            .filter(|point| {
                placement_cell(world, archetype, point.x, point.y).is_some_and(|cell| {
                    world.preview_site(LOCAL_PLAYER, pod_type, cell.0, cell.1)
                        == Err(SiteRefusal::NothingToServe)
                })
            })
            .min_by(|a, b| a.distance(origin).total_cmp(&b.distance(origin)))
            .expect("there is open ground about the bay")
    };
    harness.look_at(spot);
    let on_screen = harness.ground_on_screen(spot);
    harness.move_cursor(on_screen);
    harness.step(3);
    assert_eq!(
        preview(&harness).verdict,
        Some(Err(SiteRefusal::NothingToServe))
    );
    let note = geometry(&harness).site_note.expect("the reason is drawn");
    assert!((note.center().x - on_screen.x).abs() < 2.0, "{note:?}");
    assert!(
        note.top() > on_screen.y && note.top() - on_screen.y < 60.0,
        "{note:?}"
    );

    let kept = |harness: &Harness| {
        let markers = harness.app.world().resource::<ModuleHostMarkers>();
        (markers.retained_buffers(), markers.pool)
    };
    let before = kept(&harness);
    run_ticks(&mut harness, 3);
    harness.step(3);
    assert_eq!(kept(&harness), before);

    harness.tap_key(CANCEL_KEY);
    harness.step(1);
    assert_eq!(hosts(&harness), []);
    assert_eq!(shown_host_marks(&mut harness), 0);
    assert_eq!(geometry(&harness).site_note, None);
}

/// The buildings marked as able to take the module being placed.
fn hosts(harness: &Harness) -> &[EntityId] {
    &harness.app.world().resource::<ModuleHostMarkers>().hosts
}

/// How many of the marks under them are on screen.
fn shown_host_marks(harness: &mut Harness) -> usize {
    let world = harness.app.world_mut();
    let mut marks = world.query_filtered::<&Visibility, With<ModuleHostMarker>>();
    marks
        .iter(world)
        .filter(|&&visibility| visibility != Visibility::Hidden)
        .count()
}

/// A left click on a watchtower names it, says who holds it and shows how far it sees, and selects
/// nothing to order.
#[test]
fn a_left_click_on_a_watchtower_names_it_and_shows_its_sight() {
    let mut harness = skirmish();
    let worker = worker(&harness);
    let (at, reveal) = {
        let tower = &harness.world().map.watchtowers()[0];
        (
            Vec2::new(tower.pos.x.to_f32(), tower.pos.y.to_f32()),
            tower.reveal_radius.to_f32(),
        )
    };
    harness.select(worker);
    harness.look_at(at);
    let picture = harness.app.world().resource::<MapPresentation>().objects
        [harness.world().map.resources().len()]
    .position;
    let on_screen = harness.screen_position(picture);
    harness.click(MouseButton::Left, on_screen);
    harness.step(2);

    assert_eq!(
        harness.selection().map_object(),
        Some(MapObjectId::Tower(0))
    );
    assert_eq!(harness.selection().ids(), []);
    assert_eq!(
        model(&harness).map_object,
        Some(MapObjectLook::Tower(TowerHolder::Nobody))
    );
    assert_eq!(model(&harness).map_object_line, TowerHolder::Nobody.words());
    let words = &model(&harness).catalog.map_object_words().watchtower;
    assert!(!words.name.is_empty() && !words.says.is_empty());
    let card = geometry(&harness)
        .map_object_card
        .expect("the tower is named");
    let room = geometry(&harness).selection_column.expect("the column");
    assert!(room.expand(1.0).contains_rect(card), "{card:?} in {room:?}");
    let ring = |harness: &Harness| {
        let rings = harness.app.world().resource::<ZoneRingPool>().shown();
        rings.iter().map(|ring| ring.radius).collect::<Vec<_>>()
    };
    assert_eq!(ring(&harness), [reveal]);

    // A unit beside it holds it, and the panel says so.
    let kind = harness.world().entities[&worker].unit_type_id;
    let beside = battle_harness::sim_position(at + Vec2::new(2.5, 0.0));
    let world = harness.world_mut();
    world
        .spawn_unit(kind, LOCAL_PLAYER, beside)
        .expect("free ground beside the tower");
    run_ticks(&mut harness, 2);
    assert_eq!(
        model(&harness).map_object,
        Some(MapObjectLook::Tower(TowerHolder::You))
    );
    assert_eq!(
        harness.selection().map_object(),
        Some(MapObjectId::Tower(0))
    );

    // Picking anything else ends the look.
    harness.look_at_unit(worker);
    harness.select(worker);
    harness.step(2);
    assert_eq!(harness.selection().map_object(), None);
    assert_eq!(model(&harness).map_object, None);
    assert_eq!(geometry(&harness).map_object_card, None);
    let none: [f32; 0] = [];
    assert_eq!(ring(&harness), none);
}

/// Left clicks on the picture of the resource node `index`, and returns the node now looked at: the
/// pictures of one mineral line overlap, so it may be a neighbour.
fn click_node(harness: &mut Harness, index: usize) -> Option<usize> {
    let pos = harness.world().map.resources()[index].pos;
    harness.look_at(Vec2::new(pos.x.to_f32(), pos.y.to_f32()));
    let picture = harness.app.world().resource::<MapPresentation>().objects[index].position;
    let on_screen = harness.screen_position(picture);
    harness.click(MouseButton::Left, on_screen);
    harness.step(2);
    match harness.selection().map_object() {
        Some(MapObjectId::Node(id)) => Some(id.0 as usize),
        _ => None,
    }
}

/// The node of `kind` nearest to the first worker, of those the viewer sees or of those they do not.
fn nearest_node(harness: &Harness, kind: ResourceKind, in_sight: bool) -> usize {
    let home = harness.simulated_position(worker(harness));
    let seen = &model(harness).view.visible_nodes;
    let nodes = harness.world().map.resources().iter().enumerate();
    let (index, _) = nodes
        .filter(|(index, node)| {
            node.kind == kind && seen.iter().any(|seen| seen.id.0 as usize == *index) == in_sight
        })
        .map(|(index, node)| {
            let at = Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32());
            (index, at.distance(home))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("the map has such a node");
    index
}

fn set_remaining(harness: &mut Harness, node: usize, remaining: u32) {
    harness.world_mut().map.resources_mut()[node].remaining = remaining;
    run_ticks(harness, 2);
}

/// A left click on a mineral field in sight names it and follows what is left of it, until it is
/// spent.
#[test]
fn a_left_click_on_a_mineral_field_says_how_much_is_left() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 2);
    let unit = worker(&harness);
    harness.select(unit);
    let near = nearest_node(&harness, ResourceKind::Mineral, true);
    let node = click_node(&mut harness, near).expect("a mineral field is looked at");

    assert_eq!(harness.selection().ids(), []);
    let words = model(&harness).catalog.map_object_words();
    let words = words.node(ResourceKind::Mineral);
    assert!(!words.name.is_empty() && !words.says.is_empty());
    let card = geometry(&harness)
        .map_object_card
        .expect("the field is named");
    let room = geometry(&harness).selection_column.expect("the column");
    assert!(room.expand(1.0).contains_rect(card), "{card:?} in {room:?}");

    let held = harness.world().map.resources()[node].remaining;
    assert_eq!(model(&harness).map_object_line, format!("{held} left"));
    let storage = model(&harness).map_object_line.as_ptr();
    set_remaining(&mut harness, node, 640);
    let held = harness.world().map.resources()[node].remaining;
    assert!(held <= 640);
    assert_eq!(model(&harness).map_object_line, format!("{held} left"));
    assert_eq!(model(&harness).map_object_line.as_ptr(), storage);

    set_remaining(&mut harness, node, 0);
    assert_eq!(harness.selection().map_object(), None);
    assert_eq!(model(&harness).map_object, None);
    assert_eq!(geometry(&harness).map_object_card, None);
}

/// Out of sight the panel says what the player last saw, and nothing of what they never saw.
#[test]
fn a_node_out_of_sight_tells_only_what_was_seen_of_it() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 2);
    let mineral = ResourceKind::Mineral;
    let far = nearest_node(&harness, mineral, false);
    let node = click_node(&mut harness, far).expect("a mineral field is looked at");
    let look = |harness: &Harness| model(harness).map_object;
    let known = |amount| Some(MapObjectLook::Node(mineral, amount));
    assert_eq!(look(&harness), known(NodeAmount::Unseen));
    let line = &model(&harness).map_object_line;
    assert!(
        !line.is_empty() && !line.contains(|letter: char| letter.is_ascii_digit()),
        "{line}"
    );

    // A scout sees it, and goes.
    set_remaining(&mut harness, node, 730);
    assert_eq!(look(&harness), known(NodeAmount::Unseen));
    let pos = harness.world().map.resources()[node].pos;
    let kind = harness.world().entities[&worker(&harness)].unit_type_id;
    let place = harness.open_ground(Vec2::new(pos.x.to_f32(), pos.y.to_f32()), 3.0);
    let scout = |harness: &mut Harness| {
        let world = harness.world_mut();
        let scout = world
            .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(place))
            .expect("free ground beside the field");
        run_ticks(harness, 2);
        scout
    };
    let first = scout(&mut harness);
    assert_eq!(look(&harness), known(NodeAmount::InSight(730)));
    let gone = harness.world_mut().entities.get_mut(&first);
    gone.expect("the scout").hp = SimScalar::ZERO;
    run_ticks(&mut harness, 60);
    assert_eq!(look(&harness), known(NodeAmount::LastSeen(730)));

    // What happens to it now stays unknown, its end included, until somebody looks again.
    set_remaining(&mut harness, node, 215);
    assert_eq!(look(&harness), known(NodeAmount::LastSeen(730)));
    assert!(model(&harness).map_object_line.contains("730"));
    set_remaining(&mut harness, node, 0);
    assert_eq!(look(&harness), known(NodeAmount::LastSeen(730)));
    scout(&mut harness);
    assert_eq!(look(&harness), None);
    assert_eq!(harness.selection().map_object(), None);
}

/// A gas geyser is named while it is free; with a building on it, a click never looks at it.
#[test]
fn a_geyser_is_looked_at_only_without_a_building_on_it() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 2);
    let gas = nearest_node(&harness, ResourceKind::Gas, true);
    assert_eq!(click_node(&mut harness, gas), Some(gas));
    let held = harness.world().map.resources()[gas].remaining;
    let look = MapObjectLook::Node(ResourceKind::Gas, NodeAmount::InSight(held));
    assert_eq!(model(&harness).map_object, Some(look));

    let (kind, corner) = {
        let world = harness.world();
        let faction = world.entities[&worker(&harness)].unit_type_id;
        let faction = world.catalog.get(faction).expect("the worker").faction;
        let building = world
            .catalog
            .archetypes()
            .find(|arch| arch.capabilities.is_gas_extractor && arch.faction == faction)
            .expect("the faction has a gas building");
        let placed = world.map.resources()[gas].placed.expect("it stands");
        (building.unit_type_id, placed.footprint.top_left)
    };
    let world = harness.world_mut();
    let building = world
        .spawn_structure(kind, LOCAL_PLAYER, corner.0, corner.1)
        .expect("the geyser is free");
    run_ticks(&mut harness, 2);
    assert_eq!(click_node(&mut harness, gas), None);
    assert_eq!(harness.selection().ids(), [building]);
}

/// Arms placement of `structure` through the card.
fn arm_placement(harness: &mut Harness, structure: UnitTypeId) {
    harness.tap_key(BUILD_KEY);
    let position = turn_to(harness, structure);
    harness.tap_key(key_at(harness, position));
    assert_eq!(mode(harness), CommandMode::Place(structure));
}

#[test]
fn the_ghost_follows_the_pointer_and_hides_with_the_mode() {
    let mut harness = skirmish();
    let (_, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    assert_eq!(ghost(&mut harness).0, Visibility::Hidden);
    arm_placement(&mut harness, structure);

    let on_screen = harness.ground_on_screen(site);
    harness.move_cursor(on_screen);
    harness.step(1);

    assert_eq!(preview(&harness).cell, Some(SITE_CORNER));
    assert_eq!(preview(&harness).verdict, Some(Ok(())));
    assert_ghost_is(&mut harness, true);
    let (_, transform, _) = ghost(&mut harness);
    assert_eq!(transform.scale.x, 3.0);
    assert_eq!(transform.scale.z, 3.0);

    harness.tap_key(CANCEL_KEY);
    harness.step(1);
    assert_eq!(ghost(&mut harness).0, Visibility::Hidden);
    assert_eq!(preview(&harness).cell, None);
}

#[test]
fn the_ghost_keeps_its_cell_while_the_pointer_is_over_a_panel() {
    let mut harness = skirmish();
    let (_, site) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    arm_placement(&mut harness, structure);
    let on_screen = harness.ground_on_screen(site);
    harness.move_cursor(on_screen);
    harness.step(1);

    let over_panel = point(geometry(&harness).bottom.unwrap());
    harness.click(MouseButton::Left, over_panel);
    harness.step(1);

    assert_eq!(preview(&harness).cell, Some(SITE_CORNER));
    assert_eq!(harness.pending_orders(), 0, "a click there places nothing");
    assert_eq!(mode(&harness), CommandMode::Place(structure));
}

#[test]
fn a_site_on_a_cliff_shows_refused_and_issues_nothing() {
    let mut harness = skirmish();
    let (worker, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let origin = harness.simulated_position(worker);
    let spot = {
        let world = harness.world();
        let archetype = world.catalog.get(structure).unwrap();
        let (width, height) = (world.map.width(), world.map.height());
        (0..width)
            .flat_map(|x| (0..height).map(move |y| Vec2::new(x as f32 + 0.5, y as f32 + 0.5)))
            .filter(|point| {
                placement_cell(world, archetype, point.x, point.y).is_some_and(|cell| {
                    matches!(
                        world.preview_site(LOCAL_PLAYER, structure, cell.0, cell.1),
                        Err(SiteRefusal::CliffLevelMismatch | SiteRefusal::UnbuildableTerrain)
                    )
                })
            })
            .min_by(|a, b| a.distance(origin).total_cmp(&b.distance(origin)))
            .expect("the skirmish map has cliffs")
    };
    arm_placement(&mut harness, structure);
    harness.look_at(spot);

    let on_screen = harness.ground_on_screen(spot);
    harness.move_cursor(on_screen);
    harness.step(1);

    assert!(
        matches!(preview(&harness).verdict, Some(Err(_))),
        "{:?}",
        preview(&harness).verdict
    );
    assert_ghost_is(&mut harness, false);
    let reason = preview(&harness)
        .refusal()
        .expect("a refused site says why");
    assert!(geometry(&harness).site_note.is_some(), "and that is drawn");

    harness.click(MouseButton::Left, on_screen);
    harness.step(1);

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(
        mode(&harness),
        CommandMode::Place(structure),
        "try elsewhere"
    );
    assert!(harness.status().contains(reason), "{}", harness.status());
}

/// The local worker's town hall analogue: the structure it raises that refuses `NearResources`
/// (plan `2026-11-19-footprint-flags` §8), read from the catalog.
fn town_hall(harness: &Harness, worker: EntityId) -> UnitTypeId {
    let world = harness.world();
    raised_by(harness, worker)
        .into_iter()
        .find(|structure| {
            world.catalog.get(*structure).is_ok_and(|archetype| {
                archetype
                    .placement_excludes
                    .has(sim_types::PlacementFlag::NearResources)
            })
        })
        .expect("the worker raises a town hall analogue")
}

/// Plan `2026-11-19-footprint-flags` §8: a town hall analogue's ghost two cells from a home
/// mineral node is red, and the status line says it is too close to resources.
#[test]
fn a_town_hall_near_resources_shows_refused_and_says_why() {
    let mut harness = skirmish();
    let (worker, _) = worker_and_site(&mut harness);
    let hall = town_hall(&harness, worker);
    let origin = harness.simulated_position(worker);
    let (site, spot) = {
        let world = harness.world();
        let archetype = world.catalog.get(hall).unwrap();
        world
            .map
            .resources()
            .iter()
            .filter(|node| node.kind == ResourceKind::Mineral)
            .flat_map(|node| {
                let (x, y) = (i64::from(node.cell.0), i64::from(node.cell.1));
                // The hall's face two empty cells from the node, on each side.
                [
                    (x + 3, y - 2),
                    (x - 7, y - 2),
                    (x - 2, y + 3),
                    (x - 2, y - 7),
                ]
            })
            .filter_map(|(x, y)| Some((u32::try_from(x).ok()?, u32::try_from(y).ok()?)))
            .filter(|&(x, y)| {
                world.preview_site(LOCAL_PLAYER, hall, x, y) == Err(SiteRefusal::NearResources)
            })
            .map(|(x, y)| ((x, y), Vec2::new(x as f32 + 2.5, y as f32 + 2.5)))
            .filter(|(site, spot)| placement_cell(world, archetype, spot.x, spot.y) == Some(*site))
            .min_by(|a, b| a.1.distance(origin).total_cmp(&b.1.distance(origin)))
            .expect("a site two cells from a mineral node")
    };
    arm_placement(&mut harness, hall);
    harness.look_at(spot);
    let on_screen = harness.ground_on_screen(spot);
    harness.move_cursor(on_screen);
    harness.step(1);

    assert_eq!(preview(&harness).cell, Some(site));
    assert_eq!(
        preview(&harness).verdict,
        Some(Err(SiteRefusal::NearResources))
    );
    assert_ghost_is(&mut harness, false);

    harness.click(MouseButton::Left, on_screen);
    harness.step(1);
    assert_eq!(harness.pending_orders(), 0);
    assert!(
        harness.status().contains("too close to resources"),
        "{}",
        harness.status()
    );
}

/// Plan `2026-11-19-footprint-flags` §8 and WP4: on the shipped map the player's own start keeps
/// every resource ring off its town hall's cells, so with the starting hall gone the same town
/// hall's ghost on the start is green.
#[test]
fn a_town_hall_on_its_own_start_shows_legal() {
    let mut harness = skirmish();
    let (worker, _) = worker_and_site(&mut harness);
    let hall = town_hall(&harness, worker);
    let home = harness.local_structure();
    let start = harness.world().map.structures()[&home].top_left;
    let at = harness.simulated_position(home);
    // Another structure keeps the player in the match while the starting hall is removed.
    let keeper = slug(&harness, STRUCTURE);
    harness
        .world_mut()
        .spawn_structure(keeper, LOCAL_PLAYER, SITE_CORNER.0, SITE_CORNER.1)
        .expect("a structure stands on the open site");
    harness
        .world_mut()
        .entities
        .get_mut(&home)
        .expect("the hall")
        .hp = SimScalar::ZERO;
    harness.resume();
    harness.step(5);
    harness.pause();
    assert!(
        !harness.world().entities.contains_key(&home),
        "the hall is gone"
    );

    arm_placement(&mut harness, hall);
    harness.look_at(at);
    let on_screen = harness.ground_on_screen(at);
    harness.move_cursor(on_screen);
    harness.step(1);
    assert_eq!(preview(&harness).cell, Some(start));
    assert_eq!(preview(&harness).verdict, Some(Ok(())));
    assert_ghost_is(&mut harness, true);
}

#[test]
fn a_hidden_enemy_structure_does_not_turn_the_preview_red() {
    let mut harness = skirmish();
    let (_, _) = worker_and_site(&mut harness);
    let structure = slug(&harness, STRUCTURE);
    let enemy_base = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == ENEMY && unit.is_immobile)
        .expect("the enemy has a base")
        .id;
    let at = harness.simulated_position(enemy_base);
    arm_placement(&mut harness, structure);
    harness.look_at(at);

    let on_screen = harness.ground_on_screen(at);
    harness.move_cursor(on_screen);
    harness.step(1);

    assert_eq!(preview(&harness).verdict, Some(Ok(())));
    assert_ghost_is(&mut harness, true);
    assert_eq!(geometry(&harness).site_note, None);

    // Control: the player's own base, which the player knows of, is refused.
    let home = harness.local_structure();
    let at = harness.simulated_position(home);
    harness.look_at(at);
    let on_screen = harness.ground_on_screen(at);
    harness.move_cursor(on_screen);
    harness.step(1);
    assert_eq!(
        preview(&harness).verdict,
        Some(Err(SiteRefusal::KnownStructure))
    );
    assert_ghost_is(&mut harness, false);
}

/// The fixed positions of the card's rally entries and their slots, in position order.
fn rally_entries(harness: &Harness) -> Vec<(usize, u8)> {
    card(harness)
        .fixed
        .iter()
        .enumerate()
        .filter_map(|(position, slot)| match slot.as_ref()?.action {
            CardAction::Mode(CommandMode::Rally { slot }) => Some((position, slot)),
            _ => None,
        })
        .collect()
}

/// Plan `2026-11-25-rallies` D-8 (B-164, B-214): the card shows one rally entry per rally slot of
/// the selected structures, named by data, each on a key of its own. A one-slot producer shows one;
/// a structure with a worker slot shows two, named by its slots' labels; a selection of both
/// shows the union, two entries, each named by the first selected structure that has the slot.
/// The shipped structures with a worker slot have no media, so the skirmish base is given that
/// ability in a temporary catalog ([`battle_harness::root_with_two_rally_slots`]).
#[cfg(unix)]
#[test]
fn rally_entries_follow_the_selected_structures_slots() {
    let slug = {
        let shipped = skirmish();
        let world = shipped.world();
        let base = shipped.local_structure();
        world
            .catalog
            .get(world.entities[&base].unit_type_id)
            .expect("base")
            .slug
            .clone()
    };
    let root = battle_harness::root_with_two_rally_slots(&slug);
    let mut harness = Harness::boot_root(root.path(), ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let position = harness.simulated_position(worker(&harness));
    harness.look_at(position);
    let two = harness.local_structure();
    let labels = |harness: &Harness, unit_type: UnitTypeId| -> Vec<String> {
        harness
            .world()
            .catalog
            .get(unit_type)
            .expect("an archetype")
            .rally
            .iter()
            .flat_map(|rally| rally.slots.iter().map(|slot| slot.label.clone()))
            .collect()
    };
    let two_type = harness.world().entities[&two].unit_type_id;
    let two_labels = labels(&harness, two_type);
    assert_eq!(two_labels.len(), 2, "the edited base has two slots");
    // A presentable one-slot producer of the base's faction, placed near it.
    let faction = harness.world().catalog.get(two_type).expect("base").faction;
    let one_type = {
        let model = harness.app.world().resource::<HudModel>();
        harness
            .world()
            .catalog
            .archetypes()
            .find(|arch| {
                arch.faction == faction
                    && arch.unit_type_id != two_type
                    && arch
                        .rally
                        .as_ref()
                        .is_some_and(|rally| rally.slots.len() == 1)
                    && model
                        .catalog
                        .archetype(arch.unit_type_id)
                        .is_some_and(|entry| entry.unpresentable.is_none())
            })
            .expect("a presentable one-slot producer")
            .unit_type_id
    };
    let one_labels = labels(&harness, one_type);
    let ground = harness.open_ground(harness.simulated_position(two), 10.0);
    let world = harness.world_mut();
    let (x, y) = world
        .map
        .world_to_cell(battle_harness::sim_position(ground))
        .expect("on the map");
    let one = world
        .spawn_structure(one_type, LOCAL_PLAYER, x, y)
        .expect("open ground near the base");
    harness.resume();
    harness.step(3);
    harness.pause();
    let slots = |harness: &Harness| -> Vec<u8> {
        rally_entries(harness).iter().map(|entry| entry.1).collect()
    };
    let captions = |harness: &Harness| -> Vec<String> {
        rally_entries(harness)
            .iter()
            .map(|&(position, _)| card(harness).fixed_text[position].caption.clone())
            .collect()
    };

    harness.select(one);
    harness.step(1);
    assert_eq!(slots(&harness), [0]);
    assert!(
        captions(&harness)[0].contains(one_labels[0].as_str()),
        "{:?}",
        captions(&harness)
    );

    harness.select(two);
    harness.step(1);
    assert_eq!(slots(&harness), [0, 1]);
    for (caption, label) in captions(&harness).iter().zip(&two_labels) {
        assert!(
            caption.contains(label.as_str()),
            "{caption} against {label}"
        );
    }

    harness.select(one);
    let at = harness.unit_on_screen(two);
    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.click(MouseButton::Left, at);
    });
    harness.step(1);
    assert!(harness.selection().contains(one) && harness.selection().contains(two));
    assert_eq!(slots(&harness), [0, 1], "the union of the slots");
    let captions = captions(&harness);
    assert!(captions[0].contains(one_labels[0].as_str()), "{captions:?}");
    assert!(captions[1].contains(two_labels[1].as_str()), "{captions:?}");
}

// --- The hangar's entries (plan 2026-12-01-death-spawns-and-hangar-commands §6.5) ---------------

/// The shipped hangar unit's type, found by property.
fn hangar_type(harness: &Harness) -> UnitTypeId {
    harness
        .world()
        .catalog
        .archetypes()
        .find(|archetype| archetype.capabilities.hangar.is_some())
        .expect("the catalog ships a hangar unit")
        .unit_type_id
}

/// Two hangar units of the local player beside its first worker, both selected by clicks (the
/// second with Shift), with the minerals set to `minerals`.
fn two_hangars(harness: &mut Harness, minerals: u32) -> (EntityId, EntityId) {
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .minerals = minerals;
    let worker = worker(harness);
    let kind = hangar_type(harness);
    let a = spawn_beside(harness, worker, kind, LOCAL_PLAYER);
    let b = spawn_beside(harness, a, kind, LOCAL_PLAYER);
    let middle = (harness.simulated_position(a) + harness.simulated_position(b)) * 0.5;
    harness.look_at(middle);
    harness.select(a);
    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.select(b);
    });
    harness.step(1);
    let mut selected = harness.selection().ids().to_vec();
    selected.sort();
    let mut wanted = vec![a, b];
    wanted.sort();
    assert_eq!(selected, wanted, "both hangar units are selected");
    (a, b)
}

/// HC-12: E (and a click on its slot) sends one `HangarBuild` with the whole selection; R sends
/// `HangarCancelLast` to the selected hangar unit with the most builds queued; T sends
/// `SetHangarAutoBuild { enabled: false }`, after which the entry reads Off; a refusal of the
/// simulation reaches the feed with its sentence.
#[test]
fn hc12_hangar_keys_and_clicks_reach_the_simulation() {
    let mut harness = skirmish();
    let (a, b) = two_hangars(&mut harness, 0);
    let build = CardLabel::HangarBuild(
        harness
            .world()
            .catalog
            .get(hangar_type(&harness))
            .unwrap()
            .capabilities
            .hangar
            .unwrap()
            .member,
    );
    let position = position_of_label(&harness, build);
    assert_eq!(
        key_at(&harness, position),
        KeyCode::KeyE,
        "Attack Q, Build E"
    );

    tap_label(&mut harness, CardLabel::HangarAutoBuild { on: true });
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1);
    assert_eq!(
        orders[0].order,
        UnitOrder::SetHangarAutoBuild { enabled: false }
    );
    run_ticks(&mut harness, 1);
    harness.step(1);
    assert!(
        position_of(&harness, |action| {
            *action == CardAction::Order(UnitOrder::SetHangarAutoBuild { enabled: true })
        })
        .is_some(),
        "the switch now reads Off: {:?}",
        card(&harness).slots
    );

    // With no minerals the simulation refuses, and the feed says why.
    harness.tap_key(KeyCode::KeyE);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].order, UnitOrder::HangarBuild);
    let mut recipients = orders[0].entities.clone();
    recipients.sort();
    let mut both = vec![a, b];
    both.sort();
    assert_eq!(recipients, both, "a build goes to the whole selection");
    run_ticks(&mut harness, 1);
    harness.step(1);
    assert!(
        feed_lines(&harness)
            .iter()
            .any(|line| line.contains("not enough minerals")),
        "{:?}",
        feed_lines(&harness)
    );

    // Funded, a click builds one in each; a second build in b makes b the one a cancel takes.
    fund(&mut harness);
    click_slot(&mut harness, position);
    assert_eq!(pending(&harness)[0].order, UnitOrder::HangarBuild);
    run_ticks(&mut harness, 1);
    let order_b = PlayerCommand {
        player_id: LOCAL_PLAYER,
        entities: vec![b],
        order: UnitOrder::HangarBuild,
        queue: false,
    };
    let session = harness.app.world_mut().resource_mut::<BattleSession>();
    let session = session.into_inner();
    let (world, queue) = session.world_and_commands();
    queue
        .submit(world.expect("a world"), order_b)
        .expect("admitted");
    run_ticks(&mut harness, 1);
    harness.step(1);
    let queued = |harness: &Harness, id: EntityId| {
        harness.world().entities[&id]
            .hangar()
            .map_or(0, |state| state.queued)
    };
    assert_eq!((queued(&harness, a), queued(&harness, b)), (1, 2));
    tap_label(&mut harness, CardLabel::HangarCancel { requeue: false });
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].order, UnitOrder::HangarCancelLast);
    assert_eq!(orders[0].entities, [b], "the one with the most queued");
}

// --- Morphs (plan `2026-12-02-morphs-larva-warpin-power` WP3) -----------------------------------

/// The local structure that can morph, its first morph's target, and that morph's increment in
/// minerals, all by data.
fn morph_source(harness: &Harness) -> (EntityId, UnitTypeId, u32) {
    let world = harness.world();
    let source = world
        .entities
        .values()
        .filter(|unit| unit.owner == LOCAL_PLAYER && unit.is_completed)
        .find(|unit| {
            world
                .catalog
                .get(unit.unit_type_id)
                .is_ok_and(|arch| !arch.capabilities.morphs.is_empty())
        })
        .expect("the skirmish starts with a structure that morphs");
    let arch = world.catalog.get(source.unit_type_id).unwrap();
    let target = world
        .catalog
        .get_by_slug(&arch.capabilities.morphs[0].into)
        .expect("the morph's target");
    let increment =
        sim_core::UnitCatalog::morph_increment(arch, target, arch.capabilities.morphs[0].count)
            .unwrap();
    (source.id, target.unit_type_id, increment.minerals)
}

/// Spawns, for the local player, every structure the source's first morph requires.
fn meet_morph_requirements(harness: &mut Harness, source: EntityId) {
    let world = harness.world();
    let arch = world
        .catalog
        .get(world.entities[&source].unit_type_id)
        .unwrap();
    let required: Vec<UnitTypeId> = arch.capabilities.morphs[0]
        .requires_structures
        .iter()
        .map(|slug| world.catalog.id_by_slug(slug).unwrap())
        .collect();
    for (index, structure) in required.into_iter().enumerate() {
        let x = SITE_CORNER.0 + 6 * u32::try_from(index).unwrap();
        harness
            .world_mut()
            .spawn_structure(structure, LOCAL_PLAYER, x, SITE_CORNER.1)
            .expect("open plateau for the required structure");
    }
    run_ticks(harness, 1);
}

/// WP3: the structure's morph entry is pressed by its key and sends one `Morph`; the queue panel
/// lists the morph with its progress, the structure's card says what it becomes with a bar, its
/// command card offers only the cancel and its rally, and the cancel entry returns 75 % of the
/// increment (5.0.14 `RefundFraction` -0.75) and clears the panel, the line and the bar.
#[test]
fn a_morph_is_started_from_its_card_shown_in_progress_and_cancelled() {
    let mut harness = skirmish();
    fund(&mut harness);
    let (source, target, increment) = morph_source(&harness);
    let source_type = harness.world().entities[&source].unit_type_id;
    meet_morph_requirements(&mut harness, source);
    harness.look_at_unit(source);
    harness.select(source);
    assert_eq!(harness.selection().ids(), [source]);
    let position = position_of_label(&harness, CardLabel::Morph(target));
    assert!(card(&harness).slots[position].as_ref().unwrap().enabled);

    harness.tap_key(key_at(&harness, position));
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(orders[0].entities, [source]);
    assert_eq!(orders[0].order, UnitOrder::Morph { into: target });
    run_ticks(&mut harness, 1);
    assert_eq!(
        minerals(&harness),
        RICH - increment,
        "the increment is paid"
    );

    run_ticks(&mut harness, 20);
    harness.step(1);
    let row = panel(&harness).rows[0].expect("the morph has a row");
    assert_eq!(panel(&harness).structure, Some(source));
    assert_eq!(row.item, sim_types::QueuedItem::Morph(target));
    assert!(row.progress > 0.0 && row.progress < 1.0, "{}", row.progress);
    let model = harness.app.world().resource::<HudModel>();
    let morph = model
        .focus
        .and_then(|focus| focus.morph)
        .expect("the card shows the morph");
    assert_eq!(morph.target, target);
    assert!((morph.progress - row.progress).abs() < f32::EPSILON);
    assert_eq!(
        model.morph_line,
        format!("Morphing into {}", model.catalog.label(target))
    );
    assert!(geometry(&harness).morph_line.is_some(), "the line is drawn");
    for slot in card(&harness).slots.iter().flatten() {
        assert!(!slot.enabled, "{slot:?}");
    }
    let rally = rally_entries(&harness);
    assert_ne!(rally.len(), 0);
    for (position, _) in rally {
        let slot = card(&harness).fixed[position].as_ref().unwrap();
        assert!(slot.enabled, "{slot:?}");
    }

    harness.tap_key(CANCEL_MORPH_KEY);
    assert_eq!(pending(&harness)[0].order, UnitOrder::CancelMorph);
    run_ticks(&mut harness, 1);
    harness.step(1);
    assert_eq!(
        minerals(&harness),
        RICH - increment + increment * 75 / 100,
        "a running morph returns 75 %"
    );
    assert_eq!(
        harness.world().entities[&source].unit_type_id,
        source_type,
        "a cancelled morph leaves the structure as it was"
    );
    assert_eq!(panel(&harness).structure, None);
    let model = harness.app.world().resource::<HudModel>();
    assert_eq!(model.focus.and_then(|focus| focus.morph), None);
    assert_eq!(model.morph_line, "");
    assert_eq!(geometry(&harness).morph_line, None);
    assert!(labels_on_card(&harness).contains(&CardLabel::Morph(target)));
}

/// D-3: the worker's structure list offers no morph-only row.
#[test]
fn the_build_list_offers_no_morph_only_row() {
    let mut harness = skirmish();
    let (worker, _) = worker_and_site(&mut harness);
    let raised = raised_by(&harness, worker);
    assert_ne!(raised.len(), 0);
    for structure in raised {
        assert!(
            !harness.world().catalog.get(structure).unwrap().morph_only,
            "{structure:?} is offered"
        );
    }
    let (source, ..) = morph_source(&harness);
    let source = harness.world().entities[&source].unit_type_id;
    assert!(raised_by(&harness, worker).contains(&source));
}

/// The shipped placeholder list's file name inside `media/`.
fn placeholder_list_name() -> std::ffi::OsString {
    std::path::Path::new(asset_baker::placeholders::PLACEHOLDER_LIST_FILE)
        .file_name()
        .expect("invariant: the placeholder list path names a file")
        .to_os_string()
}

/// A temporary assets root, the shipped one but for its placeholder list, which is the shipped
/// list plus fixture grants: for the first faction the shipped list does not grant, one of its
/// mobile units outside the required set that lives off creep, shown with another catalog
/// identity as its donor; and the first shipped mode atlas, retained under its faction. Every other file links to the shipped one, so the client loads the
/// shipped catalog and media through its production path; the fixture list lives only in the
/// returned directory (charter §1.2), which must outlive the harness booted from it. The
/// identities are chosen from the data, never named. Unix only: the mirror is made of links.
#[cfg(unix)]
fn root_with_a_unit_placeholder() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(assets()).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "media" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped directory");
        }
    }
    let media = directory.path().join("media");
    std::fs::create_dir(&media).expect("temporary media directory");
    for entry in std::fs::read_dir(assets().join("media")).expect("shipped media") {
        let entry = entry.expect("shipped media file");
        if entry.file_name() != placeholder_list_name() {
            std::os::unix::fs::symlink(entry.path(), media.join(entry.file_name()))
                .expect("link to a shipped media file");
        }
    }
    let catalog = asset_baker::load_catalogs(&assets())
        .expect("the shipped catalogs")
        .units;
    let required = asset_baker::provenance::RequiredSet::load(
        &assets().join(asset_baker::provenance::REQUIRED_SET_FILE),
        &catalog,
    )
    .expect("the shipped required set");
    let text =
        std::fs::read_to_string(assets().join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE))
            .expect("the shipped placeholder list");
    let shipped: asset_baker::placeholders::PlaceholderList =
        ron::from_str(&text).expect("the shipped list parses");
    let granted: std::collections::BTreeSet<&str> = shipped
        .grants
        .iter()
        .map(|grant| grant.faction.as_str())
        .collect();
    let (faction, slug, donor) = catalog
        .factions()
        .factions()
        .filter(|faction| !granted.contains(faction.slug.as_str()))
        .find_map(|faction| {
            let unit = catalog.archetypes().find(|arch| {
                arch.faction == faction.faction_id
                    && !arch.is_immobile_by_default()
                    && arch.capabilities.larva_body.is_none()
                    && required.tier_of(&arch.slug).is_none()
            })?;
            let donor = catalog
                .archetypes()
                .find(|arch| arch.unit_type_id != unit.unit_type_id)?;
            Some((faction.slug.clone(), unit.slug.clone(), donor.slug.clone()))
        })
        .expect("an ungranted faction with a mobile unit outside the required set");
    // A retained mode atlas (owner decision of 2026-12-16): the shipped list retains none since
    // mode hand-in v2 WP4 re-baked both from g3 clips, so the fixture retains the first shipped
    // mode atlas, under its identity's faction.
    let (mode_faction, mode_slug, mode) = catalog
        .archetypes()
        .flat_map(|arch| arch.modes.iter().map(move |mode| (arch, mode)))
        .find(|(arch, mode)| {
            assets()
                .join("textures")
                .join(format!("{}-{}.png", arch.slug, mode.mode_name))
                .is_file()
        })
        .and_then(|(arch, mode)| {
            let faction = catalog.factions().faction(arch.faction)?.slug.clone();
            Some((faction, arch.slug.clone(), mode.mode_name.clone()))
        })
        .expect("the bundle ships a mode atlas");
    assert!(
        !granted.contains(mode_faction.as_str()),
        "the mode atlas's faction is not granted by the shipped list"
    );
    let retained = format!("mode_atlases: [(slug: \"{mode_slug}\", mode: \"{mode}\")]");
    let unit_grant = |modes: &str| {
        format!(
            "\n        (\n            authority: \"fixture\",\n            faction: \"{faction}\",\n            \
             placeholders: [(slug: \"{slug}\", donor: \"{donor}\")],{modes}\n        ),"
        )
    };
    let grants = if mode_faction == faction {
        unit_grant(&format!("\n            {retained},"))
    } else {
        format!(
            "{}\n        (\n            authority: \"fixture\",\n            faction: \"{mode_faction}\",\n            \
             placeholders: [],\n            {retained},\n        ),",
            unit_grant("")
        )
    };
    let start = text.find("grants: [").expect("the list's grants") + "grants: [".len();
    let fixture = format!("{}{grants}{}", &text[..start], &text[start..]);
    std::fs::write(media.join(placeholder_list_name()), fixture).expect("the fixture list");
    directory
}

/// P-8 (plan `2026-12-15-swarm-playable` D-6): a unit shown with interim placeholder media
/// carries, on its focus card, one muted line naming its donor; a unit with its own media does
/// not; and the media summary counts the placeholders. Since every identity ships its own atlas
/// and every mode atlas is g3, the unit placeholder and the retained mode atlas are fixture
/// entries added to the shipped list in a temporary root ([`root_with_a_unit_placeholder`]). The
/// identities are read from the lists, never named here.
#[cfg(unix)]
#[test]
fn a_placeholder_identity_is_labelled_on_its_focus_card_and_a_real_one_is_not() {
    let root = root_with_a_unit_placeholder();
    let mut harness = Harness::boot_root(root.path(), ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let position = harness.simulated_position(worker(&harness));
    harness.look_at(position);
    let list: asset_baker::placeholders::PlaceholderList = ron::from_str(
        &std::fs::read_to_string(
            root.path()
                .join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE),
        )
        .expect("the fixture placeholder list"),
    )
    .expect("the list parses");
    // A listed mobile unit that lives off creep, so it can stand beside the Directorate worker.
    let (unit_type, donor_name) = list
        .entries()
        .find_map(|(_, entry)| {
            let catalog = &harness.world().catalog;
            let arch = catalog.get_by_slug(&entry.slug)?;
            let donor = catalog.get_by_slug(&entry.donor)?;
            (!arch.is_immobile_by_default() && arch.capabilities.larva_body.is_none())
                .then(|| (arch.unit_type_id, donor.display_name.clone()))
        })
        .expect("the list names a mobile unit");
    let line = format!("Interim placeholder media: shows {donor_name}");

    let worker = worker(&harness);
    let placeholder = spawn_beside(&mut harness, worker, unit_type, LOCAL_PLAYER);
    harness.look_at_unit(placeholder);
    harness.select(placeholder);
    harness.step(1);
    let model = harness.app.world().resource::<HudModel>();
    assert_eq!(model.focus.map(|focus| focus.unit_type), Some(unit_type));
    assert_eq!(model.catalog.placeholder(unit_type), Some(line.as_str()));
    assert!(
        geometry(&harness).placeholder_line.is_some(),
        "the line is drawn"
    );

    harness.look_at_unit(worker);
    harness.select(worker);
    harness.step(1);
    let worker_type = harness.world().entities[&worker].unit_type_id;
    let model = harness.app.world().resource::<HudModel>();
    assert_eq!(model.focus.map(|focus| focus.unit_type), Some(worker_type));
    assert_eq!(model.catalog.placeholder(worker_type), None);
    assert_eq!(geometry(&harness).placeholder_line, None);

    let summary = harness
        .app
        .world()
        .resource::<client::media::ClientMediaStatus>()
        .summary_text()
        .to_string();
    assert!(
        summary.contains(&format!(
            "{} interim placeholders ({})",
            list.len() + list.mode_entries().count(),
            list.authorities()
        )),
        "{summary}"
    );
    // A retained mode atlas (owner decision of 2026-12-16: its clips left the bundle with
    // `assets/videos/`) labels its unit, naming the mode.
    assert!(
        list.mode_entries().next().is_some(),
        "the fixture list retains a mode atlas"
    );
    for (_, retained) in list.mode_entries() {
        let unit = harness
            .world()
            .catalog
            .get_by_slug(&retained.slug)
            .expect("the list's slug is a catalog identity")
            .unit_type_id;
        let model = harness.app.world().resource::<HudModel>();
        let line = model.catalog.placeholder(unit).unwrap_or_default();
        assert!(
            line.contains(&format!("{} mode keeps its earlier atlas", retained.mode)),
            "{}: {line:?}",
            retained.slug
        );
    }
}

/// The local player's first two workers.
fn two_workers(harness: &Harness) -> [EntityId; 2] {
    let first = worker(harness);
    let unit_type = harness.world().entities[&first].unit_type_id;
    let second = harness
        .world()
        .entities
        .values()
        .find(|unit| {
            unit.owner == LOCAL_PLAYER && unit.unit_type_id == unit_type && unit.id != first
        })
        .expect("the skirmish starts with several workers")
        .id;
    [first, second]
}

/// Selects `units`: a click on the first, a Shift-click on each other one.
fn select_together(harness: &mut Harness, units: &[EntityId]) {
    harness.look_at_unit(units[0]);
    harness.select(units[0]);
    for &unit in &units[1..] {
        harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
            harness.select(unit);
        });
    }
    harness.step(1);
    let mut wanted = units.to_vec();
    wanted.sort_unstable();
    assert_eq!(harness.selection().ids(), wanted, "{}", harness.status());
}

/// Builds the local player's gas extractor on the nearest free geyser and returns that node.
fn gas_extractor(harness: &mut Harness, near: EntityId) -> ResourceNodeId {
    let origin = harness.world().entities[&near].position;
    let world = harness.world();
    let extractors: Vec<UnitTypeId> = world
        .catalog
        .archetypes()
        .filter(|archetype| archetype.capabilities.is_gas_extractor)
        .map(|archetype| archetype.unit_type_id)
        .collect();
    let mut gas: Vec<(SimScalar, usize, (u32, u32))> = world
        .map
        .resources()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == ResourceKind::Gas)
        .map(|(index, node)| (node.pos.distance_sq(origin), index, node.cell))
        .collect();
    gas.sort_unstable();
    let index = gas
        .into_iter()
        .find_map(|(_, index, cell)| {
            harness
                .world_mut()
                .spawn_structure(extractors[0], LOCAL_PLAYER, cell.0 - 1, cell.1 - 1)
                .ok()
                .map(|_| index)
        })
        .expect("a geyser near home takes an extractor");
    run_ticks(harness, 1);
    ResourceNodeId(u32::try_from(index).expect("few nodes"))
}

/// Sends `worker` to gather at `node` and runs until it has gone inside, out of the selection.
fn send_inside(harness: &mut Harness, worker: EntityId, node: ResourceNodeId) {
    order(
        harness,
        LOCAL_PLAYER,
        worker,
        UnitOrder::Harvest { target: node },
        false,
    );
    run_until(harness, "the worker goes into the extractor", |harness| {
        !harness.selection().ids().contains(&worker)
    });
    harness.step(2);
}

#[test]
fn a_worker_gone_into_an_extractor_keeps_the_build_page_and_the_chosen_building() {
    let mut harness = skirmish();
    fund(&mut harness);
    let [first, second] = two_workers(&harness);
    let node = gas_extractor(&mut harness, first);
    select_together(&mut harness, &[first, second]);
    harness.tap_key(BUILD_KEY);
    let structure = slug(&harness, STRUCTURE);
    let position = turn_to(&mut harness, structure);
    let page = card(&harness).page;
    let key = key_at(&harness, position);

    send_inside(&mut harness, first, node);

    assert_eq!(harness.selection().ids(), [second]);
    assert_eq!(card(&harness).page, page, "the build page stays open");
    harness.tap_key(key);
    assert_eq!(mode(&harness), CommandMode::Place(structure));
}

#[test]
fn an_armed_building_outlives_a_builder_and_ends_with_the_last_one() {
    let mut harness = skirmish();
    fund(&mut harness);
    let [first, second] = two_workers(&harness);
    let node = gas_extractor(&mut harness, first);
    let soldier = slug(&harness, OVERCLOCKED);
    let soldier = spawn_beside(&mut harness, second, soldier, LOCAL_PLAYER);
    select_together(&mut harness, &[first, second, soldier]);
    harness.tap_key(BUILD_KEY);
    let structure = slug(&harness, STRUCTURE);
    let position = turn_to(&mut harness, structure);
    let page = card(&harness).page;
    harness.tap_key(key_at(&harness, position));

    send_inside(&mut harness, first, node);

    assert_eq!(mode(&harness), CommandMode::Place(structure));
    assert_eq!(card(&harness).page, page, "a builder is left");

    send_inside(&mut harness, second, node);

    assert_eq!(harness.selection().ids(), [soldier]);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(
        card(&harness).page,
        page,
        "the root's commands do not come under the keys of the build list"
    );
    assert_eq!(
        position_of(&harness, |action| matches!(
            action,
            CardAction::Mode(CommandMode::Place(_))
        )),
        None
    );
    assert!(fixed_slot(&harness, CardLabel::Build).is_none());
}

/// The command under each card key, whatever its lock.
fn keys(harness: &Harness) -> [Option<CardAction>; COMMAND_CARD_SLOTS] {
    std::array::from_fn(|position| {
        let slot = card(harness).slots[position].as_ref();
        slot.map(|slot| slot.action.clone())
    })
}

/// Every key of `before` still gives its command or none.
fn assert_no_key_changed(harness: &Harness, before: &[Option<CardAction>; COMMAND_CARD_SLOTS]) {
    let after = keys(harness);
    for (position, (before, after)) in before.iter().zip(&after).enumerate() {
        assert!(
            before.is_none() || after.is_none() || before == after,
            "position {position}: {before:?} became {after:?}"
        );
    }
}

/// Kills `units`, which the local player has selected with others, and shows the loss.
fn kill(harness: &mut Harness, units: &[EntityId]) {
    for unit in units {
        let unit = harness.world_mut().entities.get_mut(unit);
        unit.expect("the unit lives").hp = SimScalar::ZERO;
    }
    run_ticks(harness, 2);
    harness.step(2);
    assert!(units
        .iter()
        .all(|unit| !harness.selection().ids().contains(unit)));
}

/// The shipped Coven start, with its pair of ghouls and one of the units that morphs into the
/// Plague Mortar beside its first worker, and the mortar's type.
fn coven() -> (Harness, [EntityId; 2], EntityId, UnitTypeId) {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, "scenarios/coven_skirmish.ron");
    fund(&mut harness);
    let near = worker(&harness);
    let position = harness.simulated_position(near);
    harness.look_at(position);
    let mortar = slug(&harness, "necro_mortar");
    let source = harness
        .world()
        .catalog
        .archetypes()
        .find(|row| {
            let mut morphs = row.capabilities.morphs.iter();
            morphs.any(|morph| morph.into == "necro_mortar")
        })
        .expect("a unit morphs into the mortar")
        .unit_type_id;
    let ghoul = slug(&harness, "crypt_stalker");
    let ghouls = [ghoul, ghoul].map(|kind| spawn_beside(&mut harness, near, kind, LOCAL_PLAYER));
    let source = spawn_beside(&mut harness, near, source, LOCAL_PLAYER);
    (harness, ghouls, source, mortar)
}

/// Playtest 6, fault 4: with the last ghoul dead, "Morph into Plague Mortar" went from G to F.
#[test]
fn the_mortar_morph_keeps_its_key_when_the_last_ghoul_dies() {
    let (mut harness, ghouls, source, mortar) = coven();
    select_together(&mut harness, &[ghouls[0], ghouls[1], source]);
    let before = keys(&harness);
    let morph = CardAction::Order(UnitOrder::Morph { into: mortar });
    let place = position_of(&harness, |action| *action == morph).expect("the morph is offered");

    kill(&mut harness, &ghouls[..1]);
    assert_eq!(keys(&harness), before, "a ghoul is left");
    kill(&mut harness, &ghouls[1..]);

    assert_eq!(harness.selection().ids(), [source]);
    assert_no_key_changed(&harness, &before);
    assert_eq!(
        position_of(&harness, |action| *action == morph),
        Some(place)
    );
}

/// The same units under a control group: a recall is a new selection, so the card is laid out by
/// the types that are left, also when the group was selected all along.
#[test]
fn a_recalled_group_whose_type_died_is_laid_out_afresh() {
    let (mut harness, ghouls, _, _) = coven();
    // The casts of the one stand behind the cast of the other.
    let [first, behind] = ["blood_spitter", "vampire_matriarch"].map(|name| {
        let kind = slug(&harness, name);
        spawn_beside(&mut harness, ghouls[0], kind, LOCAL_PLAYER)
    });
    select_together(&mut harness, &[behind]);
    let alone = keys(&harness);
    select_together(&mut harness, &[first, behind]);
    harness.with_key_held(CONTROL_MODIFIERS[0], |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    let before = keys(&harness);
    kill(&mut harness, &[first]);
    assert_no_key_changed(&harness, &before);
    assert_ne!(keys(&harness), alone, "the lost unit's place is kept");

    harness.tap_key(KeyCode::Digit1);
    harness.step(1);

    assert_eq!(harness.selection().ids(), [behind]);
    assert_eq!(keys(&harness), alone);
}

/// A unit that becomes another type while it is selected, through its cocoon: its own entries come
/// on free keys, and no other entry moves. A new selection lays them out in order.
#[test]
fn a_unit_that_morphs_in_the_selection_moves_no_key() {
    let (mut harness, [ghoul, other], source, _) = coven();
    meet_morph_requirements(&mut harness, ghoul);
    let mut bank = harness.world_mut().player_resources.get_mut(LOCAL_PLAYER);
    bank.as_mut().expect("a player slot").gas = RICH;
    let kind = harness.world().entities[&ghoul].unit_type_id;
    let catalog = &harness.world().catalog;
    let into = &catalog.get(kind).unwrap().capabilities.morphs[0].into;
    let into = catalog.id_by_slug(into).expect("the morph's target");
    select_together(&mut harness, &[ghoul, other, source]);
    let before = keys(&harness);
    order(
        &mut harness,
        LOCAL_PLAYER,
        ghoul,
        UnitOrder::Morph { into },
        false,
    );
    run_ticks(&mut harness, 3);
    harness.step(1);
    assert!(harness.world().entities[&ghoul].is_morphing());
    assert_no_key_changed(&harness, &before);

    run_until(&mut harness, "the morph ends", |harness| {
        harness.world().entities[&ghoul].unit_type_id == into
    });
    run_ticks(&mut harness, 2);

    assert_eq!(harness.selection().ids().len(), 3);
    let after = keys(&harness);
    for (position, action) in before.iter().enumerate() {
        assert!(action.is_none() || *action == after[position], "{after:?}");
    }
    let own = after.iter().flatten().filter(|action| {
        let known = |known: &CardAction| known == *action;
        !before.iter().flatten().any(known)
    });
    assert!(own.count() > 0, "the new type's entries came: {after:?}");
}

/// Playtest 6, fault 4: with the last interceptor dead, Overclock went from F to T, where Assault
/// Mode had been.
#[test]
fn overclock_keeps_its_key_when_the_last_interceptor_dies() {
    let mut harness = skirmish();
    let near = worker(&harness);
    let [soldier, flyer] = [OVERCLOCKED, "vector_interceptor"].map(|name| {
        let kind = slug(&harness, name);
        spawn_beside(&mut harness, near, kind, LOCAL_PLAYER)
    });
    select_together(&mut harness, &[soldier, flyer]);
    let before = keys(&harness);
    let overclock = position_of_label(&harness, CardLabel::Overclock);

    kill(&mut harness, &[flyer]);

    assert_no_key_changed(&harness, &before);
    assert_eq!(position_of_label(&harness, CardLabel::Overclock), overclock);
    let mode_left = |action: &CardAction| matches!(action, CardAction::SwitchMode { .. });
    assert_eq!(
        position_of(&harness, mode_left),
        None,
        "no unit is left for it"
    );
}

#[test]
fn a_unit_the_player_takes_out_returns_the_card_to_its_root() {
    let mut harness = skirmish();
    let [first, second] = two_workers(&harness);
    select_together(&mut harness, &[first, second]);
    harness.tap_key(BUILD_KEY);

    harness.with_key_held(SHIFT_MODIFIERS[0], |harness| {
        harness.select(first);
    });
    harness.step(1);

    assert_eq!(harness.selection().ids(), [second]);
    assert_eq!(card(&harness).page, CardPage::HOME);
}

/// The unit each card position makes, by training or by warp-in.
fn made_positions(harness: &Harness) -> Vec<(usize, UnitTypeId)> {
    card(harness)
        .slots
        .iter()
        .enumerate()
        .filter_map(|(position, slot)| match slot.as_ref()?.action {
            CardAction::Train(unit) | CardAction::Mode(CommandMode::WarpIn(unit)) => {
                Some((position, unit))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_gate_warps_a_unit_in_on_the_key_that_trained_it() {
    let mut harness = skirmish();
    let near = worker(&harness);
    let gate = slug(&harness, "warp_gate_dome");
    let gate = structure_near(&mut harness, near, gate, LOCAL_PLAYER);
    let warp_gate = slug(&harness, "phase_gate_dome");
    let warp_gate = structure_near(&mut harness, near, warp_gate, LOCAL_PLAYER);
    run_ticks(&mut harness, 1);

    select_together(&mut harness, &[gate]);
    let trained = made_positions(&harness);
    assert_eq!(trained.first().map(|made| made.0), Some(0), "{trained:?}");

    select_together(&mut harness, &[warp_gate]);
    assert_eq!(made_positions(&harness), trained);
    let morph = position_of(&harness, |action| {
        matches!(action, CardAction::Order(UnitOrder::Morph { .. }))
    });
    assert_eq!(morph, Some(trained.len()), "the morph follows the units");

    // Half-morphed gates in one group: every unit is still trained on its key.
    select_together(&mut harness, &[gate, warp_gate]);
    let mixed = made_positions(&harness);
    assert_eq!(mixed[..trained.len()], trained[..]);

    // With a mobile unit in the group its A command keeps the first key, and the warp-ins
    // still stand where the trains stood.
    select_together(&mut harness, &[near, gate]);
    let trained = made_positions(&harness);
    assert!(trained.iter().all(|made| made.0 > 0), "{trained:?}");
    select_together(&mut harness, &[near, warp_gate]);
    assert_eq!(made_positions(&harness), trained);
}

/// Every structure of the catalog that makes units shows them first, whatever abilities or
/// attack it has, so a structure that morphs into another keeps its units on their keys.
#[test]
fn every_structure_shows_the_units_it_makes_first() {
    let mut harness = skirmish();
    let producers: Vec<UnitTypeId> = {
        let model = harness.app.world().resource::<HudModel>();
        harness
            .world()
            .catalog
            .archetypes()
            .map(|archetype| archetype.unit_type_id)
            .filter(|&unit_type| {
                model.catalog.archetype(unit_type).is_some_and(|commands| {
                    commands.structure && !(commands.trains.is_empty() && commands.warps.is_empty())
                })
            })
            .collect()
    };
    let mut wrong = Vec::new();
    for unit_type in producers {
        // Anywhere on the map: there are more producers than the home plateau has room for.
        let world = harness.world_mut();
        let structure = (0..128_u32)
            .flat_map(|y| (0..128_u32).map(move |x| (x, y)))
            .find_map(|(x, y)| world.spawn_structure(unit_type, LOCAL_PLAYER, x, y).ok())
            .expect("the map has room for one of each producer");
        run_ticks(&mut harness, 1);
        select_together(&mut harness, &[structure]);
        let positions: Vec<usize> = made_positions(&harness).iter().map(|made| made.0).collect();
        if positions.is_empty() || positions.iter().enumerate().any(|(at, &p)| at != p) {
            let slug = harness.world().catalog.get(unit_type).unwrap().slug.clone();
            wrong.push((slug, positions));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

// --- Structures changing form -------------------------------------------------------------------

/// Spawns a gate with a power source beside it, so its morph is admitted and its warp form is
/// powered.
fn powered_gate(harness: &mut Harness, near: EntityId, gate: &str) -> EntityId {
    let gate = slug(harness, gate);
    let gate = structure_near(harness, near, gate, LOCAL_PLAYER);
    let at = harness.simulated_position(gate);
    let world = harness.world_mut();
    let network = world
        .catalog
        .get(world.entities[&gate].unit_type_id)
        .unwrap()
        .capabilities
        .power_user
        .as_ref()
        .expect("a gate draws power")
        .network;
    let source = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities
                .power_sources
                .iter()
                .any(|source| source.network == network && !source.only_while_morphing)
        })
        .expect("the catalog has a power source")
        .unit_type_id;
    let (cx, cy) = world
        .map
        .world_to_cell(battle_harness::sim_position(at))
        .expect("on the map");
    let powered = (-4_i64..=4)
        .flat_map(|dy| (-4_i64..=4).map(move |dx| (dx, dy)))
        .any(|(dx, dy)| {
            let x = u32::try_from(i64::from(cx) + dx);
            let y = u32::try_from(i64::from(cy) + dy);
            matches!((x, y), (Ok(x), Ok(y))
                if world.spawn_structure(source, LOCAL_PLAYER, x, y).is_ok())
        });
    assert!(powered, "no room for a power source");
    run_ticks(harness, 1);
    gate
}

/// The first morph's target of the structure `source`.
fn morph_target_of(harness: &Harness, source: EntityId) -> UnitTypeId {
    let world = harness.world();
    let arch = world
        .catalog
        .get(world.entities[&source].unit_type_id)
        .unwrap();
    world
        .catalog
        .id_by_slug(&arch.capabilities.morphs[0].into)
        .expect("the morph's target")
}

/// Grants the upgrades the first morph of `source` requires.
fn research_for_morph(harness: &mut Harness, source: EntityId) {
    let world = harness.world_mut();
    let upgrades = world
        .catalog
        .get(world.entities[&source].unit_type_id)
        .unwrap()
        .capabilities
        .morphs[0]
        .requires_upgrades
        .clone();
    for upgrade in upgrades {
        world
            .research_upgrade(LOCAL_PLAYER, &upgrade)
            .expect("the upgrade is granted");
    }
}

/// Whether the structure's queue ends in a morph, which closes it.
fn is_changing_form(harness: &Harness, structure: EntityId) -> bool {
    harness.world().entities[&structure]
        .production_queue
        .back()
        .is_some_and(|job| matches!(job.item, sim_core::production::ProductionItem::Morph(_)))
}

fn slot_at(harness: &Harness, position: usize) -> &CardSlot {
    card(harness).slots[position]
        .as_ref()
        .unwrap_or_else(|| panic!("no slot {position}: {:?}", card(harness).slots))
}

/// Where the rally's button is drawn.
fn rally_button(harness: &Harness) -> egui::Rect {
    let (position, _) = rally_entries(harness)[0];
    let slot = card(harness).fixed[position].as_ref().unwrap();
    assert_eq!(slot.key, RALLY_KEYS[0]);
    geometry(harness).card_fixed[position].expect("drawn")
}

/// The key at `position` issues nothing and the status line says the structure is changing form.
fn assert_key_only_says_why(harness: &mut Harness, position: usize) {
    let slot = slot_at(harness, position);
    assert!(!slot.enabled, "{slot:?}");
    assert_eq!(slot.lock, Some(CardLock::Transforming), "{slot:?}");
    let key = slot.key;
    assert!(card(harness).text[position]
        .tooltip
        .contains(TRANSFORMING_TEXT));
    harness.tap_key(key);
    assert!(pending(harness).is_empty(), "{:?}", pending(harness));
    assert_eq!(mode(harness), CommandMode::Normal);
    assert!(
        harness.status().contains(TRANSFORMING_TEXT),
        "{}",
        harness.status()
    );
}

#[test]
fn a_gate_changing_form_keeps_its_keys_until_the_morph_ends() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let gate = powered_gate(&mut harness, near, "warp_gate_dome");
    let warp = morph_target_of(&harness, gate);
    select_together(&mut harness, &[gate]);
    let trained = made_positions(&harness);
    let rally = rally_button(&harness);
    assert!(!trained.is_empty() && rally.is_positive());
    assert!(slot_at(&harness, 0).enabled);

    research_for_morph(&mut harness, gate);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert!(
        is_changing_form(&harness, gate),
        "the gate morphs by itself"
    );
    assert_eq!(made_positions(&harness), trained);
    assert_eq!(rally_button(&harness), rally, "rally keeps its key");
    for &(position, _) in &trained {
        assert!(!slot_at(&harness, position).enabled);
    }
    assert_key_only_says_why(&mut harness, 0);
    let (_, cancel) = fixed_slot(&harness, CardLabel::CancelMorph).expect("Cancel morph");
    assert!(cancel.enabled);

    run_until(&mut harness, "the morph ends", |harness| {
        harness.world().entities[&gate].unit_type_id == warp
    });
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(
        made_positions(&harness),
        trained,
        "{:?} {:?}",
        harness.selection().ids(),
        card(&harness).slots
    );
    let first = slot_at(&harness, 0);
    assert!(first.enabled, "{first:?}");
    assert!(matches!(
        first.action,
        CardAction::Mode(CommandMode::WarpIn(_))
    ));
}

#[test]
fn finished_gates_work_beside_gates_changing_form() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let changing = powered_gate(&mut harness, near, "warp_gate_dome");
    let staying = powered_gate(&mut harness, near, "warp_gate_dome");
    let finished = powered_gate(&mut harness, near, "phase_gate_dome");
    let into = morph_target_of(&harness, changing);
    order(
        &mut harness,
        LOCAL_PLAYER,
        staying,
        UnitOrder::SetAutocast {
            ability: AutocastKey::Morph { into },
            on: false,
        },
        false,
    );
    run_ticks(&mut harness, 1);
    select_together(&mut harness, &[changing]);
    let trained = made_positions(&harness);
    research_for_morph(&mut harness, changing);
    run_ticks(&mut harness, 2);
    assert!(is_changing_form(&harness, changing) && !is_changing_form(&harness, staying));

    // Beside a gate that keeps its form: it trains, and the morph is still on offer.
    select_together(&mut harness, &[changing, staying]);
    assert_eq!(made_positions(&harness), trained);
    assert!(slot_at(&harness, 0).enabled);
    assert!(slot_at(&harness, trained.len()).enabled, "the morph");

    // Beside a finished gate: it warps in, and no unit stands on the card twice.
    select_together(&mut harness, &[changing, finished]);
    assert_eq!(made_positions(&harness), trained);
    // The finished gate's morph back has its key already; the other gate's morph waits after it.
    let back = slot_at(&harness, trained.len());
    assert!(back.enabled, "{back:?}");
    let waiting = slot_at(&harness, trained.len() + 1);
    assert_eq!(waiting.label, CardLabel::Morph(into), "{waiting:?}");
    assert_eq!(waiting.lock, Some(CardLock::Transforming));
    let first = slot_at(&harness, 0);
    assert!(first.enabled, "{first:?}");
    harness.tap_key(first.key);
    assert!(matches!(mode(&harness), CommandMode::WarpIn(_)));
}

/// The warping gate's second warp-in is refused by the simulation, and the key of the locked
/// entry after it: one refusal, so one text in the feed.
#[test]
fn a_recharging_gate_is_said_once_by_the_order_and_by_the_key() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let gate = powered_gate(&mut harness, near, "phase_gate_dome");
    select_together(&mut harness, &[gate]);
    let (position, product) = made_positions(&harness)[0];

    // The first point of the power field that takes the unit.
    let at = harness.simulated_position(gate);
    let recharging = |harness: &Harness| {
        harness
            .app
            .world()
            .resource::<HudModel>()
            .view
            .warp_gates
            .iter()
            .any(|view| view.entity == gate && !view.is_ready())
    };
    let warp_in = |harness: &mut Harness, offset: (f32, f32)| {
        let point = battle_harness::sim_position(at + Vec2::new(offset.0, offset.1));
        let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
        let (world, commands) = session.world_and_commands();
        let order = UnitOrder::WarpIn { product, point };
        let world = world.expect("committed battle");
        // A point the client itself refuses is one to pass over.
        let _ = commands.submit_selection(world, LOCAL_PLAYER, &[gate], order, false);
        run_ticks(harness, 1);
        harness.step(1);
    };
    let offsets = (2_u8..8).flat_map(|r| {
        let r = f32::from(r);
        [(r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r), (r, r), (-r, -r)]
    });
    let mut warped = None;
    for offset in offsets {
        warp_in(&mut harness, offset);
        if recharging(&harness) {
            warped = Some(offset);
            break;
        }
    }
    let offset = warped.expect("the power field has room for the unit");

    warp_in(&mut harness, offset);
    let lines = |harness: &Harness| {
        feed_lines(harness)
            .into_iter()
            .filter(|line| line.to_lowercase().contains("recharging"))
            .collect::<Vec<_>>()
    };
    assert_eq!(lines(&harness).len(), 1, "{:?}", feed_lines(&harness));

    let slot = slot_at(&harness, position);
    assert_eq!(slot.lock, Some(CardLock::Recharging), "{slot:?}");
    harness.tap_key(slot.key);
    harness.step(1);
    assert_eq!(lines(&harness).len(), 1, "{:?}", feed_lines(&harness));
}

/// Left-clicks the ground at map position `point`.
fn click_ground(harness: &mut Harness, point: Vec2) {
    let position = harness.ground_on_screen(point);
    harness.click(MouseButton::Left, position);
}

/// Points around `gate`, nearest rings first, where `owner`'s power level is `powered`.
fn warp_spots(harness: &Harness, gate: EntityId, powered: bool) -> Vec<Vec2> {
    let at = harness.simulated_position(gate);
    let world = harness.world();
    let network = world
        .catalog
        .get(world.entities[&gate].unit_type_id)
        .unwrap()
        .capabilities
        .warp_train
        .as_ref()
        .expect("a gate warps in")
        .network;
    (3_u8..14)
        .flat_map(|r| {
            let r = f32::from(r);
            [(r, 0.0), (-r, 0.0), (0.0, -r), (r, -r), (-r, -r)]
        })
        .map(|(x, y)| at + Vec2::new(x, y))
        .filter(|&point| {
            let point = battle_harness::sim_position(point);
            (world.power_level_at(LOCAL_PLAYER, network, point) > 0) == powered
        })
        .collect()
}

/// A refused warp-in keeps its mode and the selection, whether the click knows the reason (no
/// power field) or only the simulation does (no room); a good click ends the mode.
#[test]
fn a_refused_warp_in_stays_armed_and_a_good_click_ends_it() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let gate = powered_gate(&mut harness, near, "phase_gate_dome");
    select_together(&mut harness, &[gate]);
    let (position, product) = made_positions(&harness)[0];
    let key = slot_at(&harness, position).key;
    let armed = CommandMode::WarpIn(product);
    let refusals = |harness: &Harness, reason: &str| {
        let line = format!("Order rejected: {reason}");
        feed_lines(harness).iter().filter(|l| **l == line).count()
    };
    harness.tap_key(key);
    assert_eq!(mode(&harness), armed);

    // Outside the field: said at the click, and no command leaves.
    let outside = warp_spots(&harness, gate, false)[0];
    click_ground(&mut harness, outside);
    assert_eq!(pending(&harness), []);
    assert_eq!(mode(&harness), armed);
    assert_eq!(harness.selection().ids(), [gate]);
    assert_eq!(
        refusals(&harness, "must be warped into a power field"),
        1,
        "{:?}",
        feed_lines(&harness)
    );

    // On the gate itself: only the simulation knows there is no room, and arms the mode again.
    let on_gate = harness.simulated_position(gate);
    click_ground(&mut harness, on_gate);
    assert_eq!(pending(&harness).len(), 1, "{}", harness.status());
    assert_eq!(mode(&harness), CommandMode::Normal);
    run_ticks(&mut harness, 1);
    harness.step(1);
    assert_eq!(mode(&harness), armed, "{:?}", feed_lines(&harness));
    assert_eq!(harness.selection().ids(), [gate]);
    assert_eq!(refusals(&harness, "there is no room to warp in there"), 1);

    // Left by the cancel key, it stays left.
    harness.tap_key(CANCEL_KEY);
    harness.step(3);
    assert_eq!(mode(&harness), CommandMode::Normal);
    harness.tap_key(key);
    assert_eq!(mode(&harness), armed);

    // A spot with room takes the unit and ends the mode; one without arms it again.
    let warped = warp_spots(&harness, gate, true).into_iter().any(|spot| {
        click_ground(&mut harness, spot);
        run_ticks(&mut harness, 1);
        harness.step(1);
        harness
            .world()
            .entities
            .values()
            .any(|unit| unit.unit_type_id == product && unit.is_warping())
    });
    assert!(warped, "{:?}", feed_lines(&harness));
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(harness.selection().ids(), [gate]);
}

#[test]
fn a_gate_morphing_back_keeps_its_warp_ins_locked_on_their_keys() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let gate = powered_gate(&mut harness, near, "phase_gate_dome");
    let into = morph_target_of(&harness, gate);
    select_together(&mut harness, &[gate]);
    let warped = made_positions(&harness);
    order(
        &mut harness,
        LOCAL_PLAYER,
        gate,
        UnitOrder::Morph { into },
        false,
    );
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert!(is_changing_form(&harness, gate));
    assert_eq!(made_positions(&harness), warped);
    assert_key_only_says_why(&mut harness, 0);
}

#[test]
fn a_hall_changing_form_keeps_its_worker_locked_on_its_key() {
    let mut harness = skirmish();
    fund(&mut harness);
    let (hall, target, _) = morph_source(&harness);
    meet_morph_requirements(&mut harness, hall);
    harness.look_at_unit(hall);
    select_together(&mut harness, &[hall]);
    let trained = made_positions(&harness);
    let morph = position_of_label(&harness, CardLabel::Morph(target));
    let rally = rally_button(&harness);

    order(
        &mut harness,
        LOCAL_PLAYER,
        hall,
        UnitOrder::Morph { into: target },
        false,
    );
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(made_positions(&harness), trained);
    assert_eq!(position_of_label(&harness, CardLabel::Morph(target)), morph);
    assert_eq!(rally_button(&harness), rally);
    assert_key_only_says_why(&mut harness, trained[0].0);
    assert_key_only_says_why(&mut harness, morph);
}

#[test]
fn a_larva_spawner_changing_form_still_hatches_its_larva() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let spawner_type = harness
        .world()
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.larva.is_some() && !arch.capabilities.morphs.is_empty())
        .expect("a larva spawner that morphs")
        .unit_type_id;
    // A spawner with room beside it for a larva.
    let spawner = (0..6)
        .find_map(|_| {
            let spawner = structure_near(&mut harness, near, spawner_type, LOCAL_PLAYER);
            let larva = harness.world_mut().spawn_larva(spawner);
            larva.expect("a sound spawner").map(|_| spawner)
        })
        .expect("room for a larva beside one of the spawners");
    let into = morph_target_of(&harness, spawner);
    meet_morph_requirements(&mut harness, spawner);
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .gas = RICH;
    run_ticks(&mut harness, 1);
    select_together(&mut harness, &[spawner]);
    // The first product that needs no further structure.
    let hatch = card(&harness)
        .slots
        .iter()
        .position(|slot| {
            slot.as_ref()
                .is_some_and(|slot| slot.enabled && matches!(slot.action, CardAction::Hatch(_)))
        })
        .unwrap_or_else(|| panic!("no product to hatch: {:?}", card(&harness).slots));

    order(
        &mut harness,
        LOCAL_PLAYER,
        spawner,
        UnitOrder::Morph { into },
        false,
    );
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert!(is_changing_form(&harness, spawner));
    assert!(slot_at(&harness, hatch).enabled, "larva keep hatching");
    for &(position, _) in &made_positions(&harness) {
        assert_eq!(
            slot_at(&harness, position).lock,
            Some(CardLock::Transforming),
            "what it trains itself waits"
        );
    }
    harness.tap_key(slot_at(&harness, hatch).key);
    assert_eq!(pending(&harness).len(), 1, "{}", harness.status());
}

// --- Structures without power -------------------------------------------------------------------

/// The card position of the action `wanted` accepts, locked for want of power, whose key says so
/// and issues nothing.
fn assert_locked_without_power(harness: &mut Harness, wanted: impl Fn(&CardAction) -> bool) {
    let position = position_of(harness, wanted)
        .unwrap_or_else(|| panic!("no such entry: {:?}", card(harness).slots));
    let slot = slot_at(harness, position);
    assert_eq!(slot.lock, Some(CardLock::Unpowered), "{slot:?}");
    let key = slot.key;
    let tooltip = &card(harness).text[position].tooltip;
    assert!(tooltip.starts_with(UNPOWERED_TEXT), "{tooltip}");
    harness.tap_key(key);
    assert!(pending(harness).is_empty(), "{:?}", pending(harness));
    assert_eq!(mode(harness), CommandMode::Normal);
}

fn front_progress(harness: &Harness) -> f32 {
    panel(harness).rows[0].expect("a job is queued").progress
}

#[test]
fn a_gate_without_power_says_so_stands_still_and_still_cancels() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let mut base = PoweredBase::spawn(&mut harness, LOCAL_PLAYER, near, &["warp_gate_dome"]);
    let gate = base.structures[0];
    let into = morph_target_of(&harness, gate);
    order(
        &mut harness,
        LOCAL_PLAYER,
        gate,
        UnitOrder::SetAutocast {
            ability: AutocastKey::Morph { into },
            on: false,
        },
        false,
    );
    research_for_morph(&mut harness, gate);
    run_ticks(&mut harness, 2);
    harness.look_at_unit(gate);
    select_together(&mut harness, &[gate]);
    let train = position_of(&harness, |a| matches!(a, CardAction::Train(_))).expect("a train");
    let train_action = slot_at(&harness, train).action.clone();
    harness.tap_key(key_at(&harness, train));
    run_ticks(&mut harness, 10);
    harness.step(1);
    assert_eq!(model(&harness).power_line, "");
    assert!(!panel(&harness).unpowered);
    assert!(front_progress(&harness) > 0.0);

    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(model(&harness).power_line, "No power");
    assert!(geometry(&harness).power_line.is_some(), "the line is drawn");
    assert!(
        panel(&harness).unpowered,
        "the queue's bars are drawn paused"
    );
    let stood = front_progress(&harness);
    run_ticks(&mut harness, 30);
    harness.step(1);
    assert!((front_progress(&harness) - stood).abs() < f32::EPSILON);
    assert_locked_without_power(&mut harness, |action| *action == train_action);
    assert_locked_without_power(&mut harness, |action| {
        *action == CardAction::Order(UnitOrder::Morph { into })
    });

    // Cancel stays: the queue row's click takes the job out.
    let row = geometry(&harness).queue[0].expect("the row is drawn");
    harness.click(MouseButton::Left, point(row));
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(panel(&harness).rows[0], None, "{}", harness.status());

    base.restore(&mut harness);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(model(&harness).power_line, "");
    assert!(geometry(&harness).power_line.is_none());
    assert!(!panel(&harness).unpowered);
    let train = position_of(&harness, |action| *action == train_action).expect("still there");
    assert!(
        slot_at(&harness, train).enabled,
        "{:?}",
        card(&harness).slots
    );
}

#[test]
fn research_and_a_weapon_without_power_are_locked() {
    let mut harness = skirmish();
    fund(&mut harness);
    let near = worker(&harness);
    let slugs = ["templar_conclave_dome", "tesla_sentinel_dome"];
    let base = PoweredBase::spawn(&mut harness, LOCAL_PLAYER, near, &slugs);
    let (conclave, sentinel) = (base.structures[0], base.structures[1]);
    base.cut(&mut harness);
    run_ticks(&mut harness, 2);

    harness.look_at_unit(conclave);
    select_together(&mut harness, &[conclave]);
    let research = |action: &CardAction| matches!(action, CardAction::Research(_));
    assert_locked_without_power(&mut harness, research);
    assert!(card(&harness)
        .slots
        .iter()
        .flatten()
        .filter(|slot| research(&slot.action))
        .all(|slot| slot.lock == Some(CardLock::Unpowered)));

    harness.look_at_unit(sentinel);
    harness.select(sentinel);
    harness.step(1);
    assert_eq!(model(&harness).power_line, "No power");
    assert_locked_without_power(&mut harness, |action| {
        *action == CardAction::Mode(CommandMode::AttackMove)
    });
    let stop = card(&harness).fixed.iter().flatten().next().expect("Stop");
    assert!(stop.enabled, "{stop:?}");

    // Several selected: the line counts them.
    select_together(&mut harness, &[conclave, sentinel]);
    assert_eq!(model(&harness).power_line, "No power: 2 of 2 selected");
}
