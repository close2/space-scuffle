//! Drives the player's HUD through the real client plugin with real input events.
//!
//! # Responsibility
//! Boots the production client in [`ClientMode::Skirmish`] on the shipped skirmish, and proves what
//! the HUD promises: the inspector is gone, the panels reserve space that the world cannot be
//! clicked through, the feed reports refusals to their player only, and refreshing costs nothing
//! on a frame without change.
//!
//! # Limits
//! There is no window and no renderer here, so what egui painted is known only from the rectangles
//! recorded in [`HudGeometry`]. Clicks are real Bevy events, and egui resolves them.
//!
//! # Invariants
//! The pointer tests each contain a control: the same gesture over open ground does reach the
//! world, so a test cannot pass merely because input was not being delivered.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use client::battle_hud::catalog::CommandCatalog;
use client::battle_hud::feed::{BattleFeed, FeedTone, FEED_LINES};
use client::battle_hud::first_hint::FIRST_HINT_DELAY;
use client::battle_hud::match_notices::MatchNotices;
use client::battle_hud::model::HudModel;
use client::battle_hud::panels::{
    COMMAND_PANEL_HEIGHT, MAX_SIMULATION_SPEED, MIN_SIMULATION_SPEED, RESOURCE_BAR_HEIGHT,
};
use client::battle_hud::{HudGeometry, HudLayout};
use client::battle_pipeline::commands::{SessionGeneration, SubmissionError};
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::battle_selection::BattleSelection;
use client::input_policy::{InputOwnership, UiGeometry};
use client::media::{ClientMediaError, ClientMediaStatus};
use client::minimap::alerts::{AlertKind, AlertLog};
use client::runtime_battle::SKIRMISH_SCENARIO;

use client::{window_title, ClientMode, FlipbookRegistry, LabState, RtsCamera};
use sim_core::UnitArchetype;
use sim_map::ResourceKind;
use sim_types::{
    CommandSubject, EntityId, MatchResult, PlayerId, PlayerSlot, ResourceNodeId, ShapeKind,
    SimScalar, SimVec2, Tick, UnitOrder, UnitTypeId,
};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{Harness, PointerInput, PoweredBase, LOCAL_PLAYER};

const ENEMY: PlayerId = PlayerId(1);

/// Boots the skirmish with the local workers in view.
fn skirmish() -> Harness {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let position = harness.simulated_position(worker);
    harness.look_at(position);
    harness
}

/// `owner`'s mobile units, ordered by ID.
fn workers(harness: &Harness, owner: PlayerId) -> Vec<EntityId> {
    harness
        .world()
        .entities
        .values()
        .filter(|unit| unit.owner == owner && !unit.is_immobile)
        .map(|unit| unit.id)
        .collect()
}

fn structure_of(harness: &Harness, owner: PlayerId) -> EntityId {
    harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == owner && unit.is_immobile)
        .expect("the scenario gives each player a base")
        .id
}

fn hud(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

fn model(harness: &Harness) -> &HudModel {
    harness.app.world().resource::<HudModel>()
}

fn point(rect: egui::Rect) -> Vec2 {
    Vec2::new(rect.center().x, rect.center().y)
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

/// Queues `order` for `recipients` the way a HUD control does.
fn submit(harness: &mut Harness, player: PlayerId, recipients: &[EntityId], order: UnitOrder) {
    let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
    let (world, queue) = session.world_and_commands();
    queue
        .submit_selection(
            world.expect("committed battle"),
            player,
            recipients,
            order,
            false,
        )
        .expect("the client must admit this order");
}

/// The first unit `player`'s view says can be trained.
fn trainable(harness: &Harness) -> UnitTypeId {
    model(harness)
        .view
        .options
        .iter()
        .find_map(|option| match option.subject {
            CommandSubject::Train(unit_type) if option.lock.is_none() => Some(unit_type),
            _ => None,
        })
        .expect("a base must be able to train something")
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

// --- Finding one's own units ---------------------------------------------------------------------

/// Where `id` stands on screen, if inside the world's room.
fn in_view(harness: &mut Harness, id: EntityId) -> bool {
    let at = harness.unit_on_screen(id);
    let world = harness.app.world().resource::<UiGeometry>().world.unwrap();
    world.contains(egui::pos2(at.x, at.y))
}

#[test]
fn the_idle_worker_button_and_key_walk_the_idle_workers_and_show_each() {
    let mut harness = skirmish();
    let workers = workers(&harness, LOCAL_PLAYER);
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &workers,
        UnitOrder::HoldPosition,
    );
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(hud(&harness).idle_workers, None, "holding is an order");

    submit(&mut harness, LOCAL_PLAYER, &workers[..2], UnitOrder::Stop);
    run_ticks(&mut harness, 2);
    harness.step(1);
    let enemy_corner = harness.simulated_position(structure_of(&harness, ENEMY));
    harness.look_at(enemy_corner);
    assert!(!in_view(&mut harness, workers[0]));
    let button = point(hud(&harness).idle_workers.expect("two workers idle"));
    harness.click(MouseButton::Left, button);
    harness.step(2);
    assert_eq!(harness.selection().ids(), [workers[0]]);
    assert!(in_view(&mut harness, workers[0]));
    for expected in [workers[1], workers[0]] {
        harness.tap_key(client::input_bindings::IDLE_WORKER_KEY);
        assert_eq!(harness.selection().ids(), [expected]);
    }
}

#[test]
fn ctrl_with_the_idle_worker_key_or_button_selects_them_all_and_keeps_the_view() {
    let mut harness = skirmish();
    let workers = workers(&harness, LOCAL_PLAYER);
    let mut every = workers.clone();
    every.sort_unstable();
    submit(&mut harness, LOCAL_PLAYER, &workers, UnitOrder::Stop);
    run_ticks(&mut harness, 2);
    harness.step(1);
    let enemy_corner = harness.simulated_position(structure_of(&harness, ENEMY));
    harness.look_at(enemy_corner);
    harness.step(1);
    let at = harness.unit_on_screen(workers[0]);

    let key = client::input_bindings::IDLE_WORKER_KEY;
    harness.with_key_held(KeyCode::ControlLeft, |harness| harness.tap_key(key));
    harness.step(2);
    assert_eq!(harness.selection().ids(), every);
    assert_eq!(harness.unit_on_screen(workers[0]), at, "the view moved");

    harness.select(workers[0]);
    let button = point(hud(&harness).idle_workers.expect("all workers idle"));
    harness.with_key_held(KeyCode::ControlRight, |harness| {
        harness.click(MouseButton::Left, button);
        harness.step(2);
    });
    assert_eq!(harness.selection().ids(), every);
    assert_eq!(harness.unit_on_screen(workers[0]), at, "the view moved");

    // One sent back to work is not selected by the next press.
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &workers[..1],
        UnitOrder::HoldPosition,
    );
    run_ticks(&mut harness, 2);
    harness.step(1);
    harness.with_key_held(KeyCode::ControlLeft, |harness| harness.tap_key(key));
    harness.step(2);
    every.retain(|&id| id != workers[0]);
    assert_eq!(harness.selection().ids(), every);
}

/// The lines at the top of the world, after checking that they cover no other part of the HUD.
fn notices(harness: &Harness) -> Vec<String> {
    let geometry = hud(harness);
    if let Some(notice) = geometry.match_notices {
        for other in [geometry.top, geometry.bottom, geometry.feed]
            .into_iter()
            .flatten()
        {
            assert!(!notice.intersects(other), "{notice:?} covers {other:?}");
        }
    }
    let shown = harness.app.world().resource::<MatchNotices>();
    shown.lines().map(str::to_owned).collect()
}

/// A newcomer is told to select the workers and then where to send them, until the first of them
/// goes; whoever sends them out at once is told nothing.
#[test]
fn a_newcomer_is_told_how_to_mine_until_a_worker_is_sent() {
    let select = "Select your workers: press I, or drag a box around them";
    let mut harness = skirmish();
    let workers = workers(&harness, LOCAL_PLAYER);
    let delay = u32::try_from(FIRST_HINT_DELAY.as_millis() / 40).unwrap();
    run_ticks(&mut harness, delay - 10);
    assert_eq!(notices(&harness), [""; 0], "too early");
    run_ticks(&mut harness, 12);
    assert_eq!(notices(&harness), [select]);
    assert!(hud(&harness).match_notices.is_some());

    let hall = structure_of(&harness, LOCAL_PLAYER);
    harness.select(hall);
    harness.step(2);
    assert_eq!(notices(&harness), [select], "a building does not mine");
    harness.tap_key(client::input_bindings::IDLE_WORKER_KEY);
    harness.step(2);
    assert_eq!(notices(&harness), ["Right-click a crystal to mine"]);

    // Another order is not yet the lesson.
    let mover = harness.world().entities[&workers[0]].position;
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &workers[..1],
        UnitOrder::Move { target: mover },
    );
    run_ticks(&mut harness, 2);
    assert_eq!(notices(&harness).len(), 1);

    let nodes = harness.world().map.resources();
    let crystal = nodes
        .iter()
        .position(|node| node.kind == ResourceKind::Mineral);
    let target = ResourceNodeId(u32::try_from(crystal.unwrap()).unwrap());
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &workers[..1],
        UnitOrder::Harvest { target },
    );
    run_ticks(&mut harness, 2);
    assert_eq!(notices(&harness), [""; 0]);
    submit(&mut harness, LOCAL_PLAYER, &workers, UnitOrder::Stop);
    run_ticks(&mut harness, 10);
    assert!(hud(&harness).idle_workers.is_some());
    assert_eq!(notices(&harness), [""; 0], "it was learnt");
}

#[test]
fn a_control_group_key_pressed_twice_shows_the_group() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let group = client::input_bindings::CONTROL_GROUP_KEYS[2];
    harness.select(worker);
    harness.with_key_held(KeyCode::ControlLeft, |harness| harness.tap_key(group));
    let enemy_corner = harness.simulated_position(structure_of(&harness, ENEMY));
    harness.look_at(enemy_corner);
    harness.tap_key(group);
    harness.step(1);
    assert!(!in_view(&mut harness, worker), "one press only selects");
    harness.tap_key(group);
    harness.step(1);
    assert!(in_view(&mut harness, worker));
}

// --- The inspector is gone (G-17, D-1) -----------------------------------------------------------

#[test]
fn the_player_profile_shows_no_inspector_and_no_other_players_data() {
    let mut harness = skirmish();
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = 1234;
    harness.world_mut().player_resources[PlayerSlot::ALL[1]].minerals = 5678;
    run_ticks(&mut harness, 1);

    let geometry = harness.app.world().resource::<UiGeometry>();
    assert_eq!(geometry.inspector, None);
    assert!(geometry.targets.iter().all(Option::is_none));

    let model = model(&harness);
    assert_eq!(model.viewer, Some(LOCAL_PLAYER));
    assert_eq!(model.view.viewer, LOCAL_PLAYER);
    assert_eq!(model.view.status.minerals, 1234);
    assert!(model.resource_line.contains("1234"));
    assert!(!model.resource_line.contains("5678"));
}

#[test]
fn the_sandbox_keeps_its_inspector_and_has_no_hud() {
    let harness = Harness::battle();
    assert!(harness
        .app
        .world()
        .resource::<UiGeometry>()
        .inspector
        .is_some());
    let geometry = hud(&harness);
    assert_eq!(geometry.top, None);
    assert_eq!(geometry.bottom, None);
    assert_eq!(model(&harness).viewer, None);
}

#[test]
fn only_the_skirmish_window_drops_the_lab_title() {
    assert_eq!(window_title(ClientMode::Skirmish), "Space Scuffle");
    for mode in [
        ClientMode::VisualLab,
        ClientMode::LiveBattle,
        ClientMode::SwarmStressTest,
    ] {
        assert!(window_title(mode).contains("Visual Lab"));
    }
}

// --- The world rectangle is the hit test (D-4) ---------------------------------------------------

#[test]
fn the_world_viewport_excludes_both_panels() {
    let mut harness = skirmish();
    let (top, bottom) = {
        let geometry = hud(&harness);
        (geometry.top.unwrap(), geometry.bottom.unwrap())
    };
    assert_eq!(top.top(), 0.0);
    assert_eq!(top.height(), RESOURCE_BAR_HEIGHT);
    assert_eq!(bottom.bottom(), 720.0);
    assert_eq!(bottom.height(), COMMAND_PANEL_HEIGHT);

    let world = harness.app.world_mut();
    let camera = world
        .query_filtered::<&Camera, With<RtsCamera>>()
        .single(world);
    let viewport = camera.viewport.as_ref().expect("a world viewport");
    assert_eq!(viewport.physical_position.x, 0);
    assert_eq!(viewport.physical_size.x, 1280);
    assert_eq!(viewport.physical_position.y as f32, top.bottom().ceil());
    assert_eq!(
        (viewport.physical_position.y + viewport.physical_size.y) as f32,
        bottom.top().floor()
    );
}

#[test]
fn a_layout_without_the_command_panel_gives_its_room_to_the_world() {
    let mut harness = skirmish();
    harness.app.insert_resource(HudLayout {
        command_panel: false,
        minimap: false,
    });
    harness.step(2);
    let top = {
        let geometry = hud(&harness);
        assert_eq!(geometry.bottom, None, "the command panel must not be drawn");
        assert_eq!(geometry.card_column, None);
        geometry.top.unwrap()
    };
    assert_eq!(top.height(), RESOURCE_BAR_HEIGHT);
    let viewport = {
        let world = harness.app.world_mut();
        let camera = world
            .query_filtered::<&Camera, With<RtsCamera>>()
            .single(world);
        camera.viewport.clone().expect("a world viewport")
    };
    assert_eq!(viewport.physical_position.y as f32, top.bottom().ceil());
    assert_eq!(viewport.physical_position.y + viewport.physical_size.y, 720);

    // The control: the default layout draws the panel again and takes its room back.
    harness.app.insert_resource(HudLayout::default());
    harness.step(2);
    let bottom = hud(&harness).bottom.unwrap();
    assert_eq!(bottom.height(), COMMAND_PANEL_HEIGHT);
}

#[test]
fn the_parts_of_the_command_panel_stand_side_by_side_and_do_not_move() {
    let mut harness = skirmish();
    let rooms = |harness: &Harness| {
        let hud = hud(harness);
        [
            hud.minimap.unwrap(),
            hud.portrait.unwrap(),
            hud.selection_column.unwrap(),
            hud.card_column.unwrap(),
        ]
    };
    let empty = rooms(&harness);
    let bottom = hud(&harness).bottom.unwrap();
    for pair in empty.windows(2) {
        assert!(pair[0].right() < pair[1].left(), "{pair:?}");
    }
    for room in empty {
        assert!(bottom.contains_rect(room), "{room:?} is outside {bottom:?}");
        assert!(room.width() > 100.0, "{room:?}");
    }
    let queue = hud(&harness).queue_column.unwrap();
    assert!(
        empty[2].contains_rect(queue),
        "the queue is at the selection's foot"
    );
    let base = structure_of(&harness, LOCAL_PLAYER);
    harness.select(base);
    harness.step(2);
    assert_eq!(rooms(&harness), empty, "a selection moves nothing");
}

/// A square of the grid is its unit: a click selects it alone, and with Shift takes it out, as a
/// click on the unit in the world does.
#[test]
fn a_click_on_a_grid_square_selects_its_unit_and_shift_takes_it_out() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let select_crew = |harness: &mut Harness| {
        let mut selection = harness.app.world_mut().resource_mut::<BattleSelection>();
        selection.clear();
        selection.extend(crew.iter().copied());
        harness.step(3);
        assert_eq!(model(harness).tiles().count(), crew.len());
    };
    select_crew(&mut harness);
    assert_eq!(
        model(&harness).lead.unwrap().id,
        model(&harness).tiles().next().unwrap().id
    );
    let first = model(&harness).tiles().next().unwrap().id;
    let square = point(hud(&harness).first_tile.expect("the grid is drawn"));
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Left, square);
    });
    assert_eq!(harness.selection().ids().len(), crew.len() - 1);
    assert!(!harness.selection().contains(first));

    select_crew(&mut harness);
    harness.click(MouseButton::Left, square);
    assert_eq!(harness.selection().ids(), [first]);
    harness.step(2);
    assert_eq!(hud(&harness).first_tile, None, "one unit shows its bars");
}

/// Selects `units` as a box would and draws the panel.
fn choose(harness: &mut Harness, units: &[EntityId]) {
    let mut selection = harness.app.world_mut().resource_mut::<BattleSelection>();
    selection.clear();
    selection.extend(units.iter().copied());
    harness.step(3);
}

/// With Ctrl, or as a double click, a click on a square takes its kind out of the selection: not
/// the units of that kind that were not selected, and no job of the queue that the first click of
/// the two brought under the pointer.
#[test]
fn ctrl_and_double_click_on_a_square_leave_only_its_kind_selected() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let base = structure_of(&harness, LOCAL_PLAYER);
    let (chosen, spare) = crew.split_at(crew.len() - 1);
    let all: Vec<_> = chosen.iter().copied().chain([base]).collect();
    // The hall costs most and stands first, a worker last.
    choose(&mut harness, &all);
    let (hall, worker) = {
        let geometry = hud(&harness);
        (geometry.first_tile.unwrap(), geometry.last_tile.unwrap())
    };
    let (hall, worker) = (point(hall), point(worker));

    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.click(MouseButton::Left, worker);
    });
    assert_eq!(harness.selection().ids(), chosen, "Ctrl");
    assert!(!harness.selection().contains(spare[0]));

    choose(&mut harness, &all);
    harness.click(MouseButton::Left, worker);
    assert_eq!(harness.selection().ids().len(), 1, "one click, one unit");
    harness.click(MouseButton::Left, worker);
    assert_eq!(harness.selection().ids(), chosen, "a double click");

    choose(&mut harness, &all);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.with_key_held(KeyCode::ShiftLeft, |harness| {
            harness.click(MouseButton::Left, worker);
        });
    });
    assert_eq!(
        harness.selection().ids(),
        [base],
        "Shift takes the kind out"
    );

    choose(&mut harness, &all);
    harness.click(MouseButton::Left, hall);
    harness.click(MouseButton::Left, hall);
    assert_eq!(harness.selection().ids(), [base]);
    assert_eq!(harness.pending_orders(), 0);
}

/// An army too large for a square each shows a square per kind, which is clicked like the others.
#[test]
fn a_click_on_the_square_of_a_kind_selects_that_kind() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let base = structure_of(&harness, LOCAL_PLAYER);
    let (kind, at) = {
        let entity = &harness.world().entities[&crew[0]];
        (entity.unit_type_id, entity.position)
    };
    let mut army = crew;
    for index in 0..200 {
        let place = at + SimVec2::from_i32(index % 20, index / 20);
        army.extend(harness.world_mut().spawn_unit(kind, LOCAL_PLAYER, place));
    }
    run_ticks(&mut harness, 2);
    army.sort_unstable();
    let all: Vec<_> = army.iter().copied().chain([base]).collect();
    choose(&mut harness, &all);
    let kinds = model(&harness).kinds().len();
    assert_eq!(kinds, 2);
    let last = hud(&harness).last_tile.expect("the workers' square");
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Left, point(last));
    });
    assert_eq!(harness.selection().ids(), [base], "Shift takes them out");

    choose(&mut harness, &all);
    harness.click(MouseButton::Left, point(last));
    assert_eq!(harness.selection().ids(), army);
    harness.click(MouseButton::Left, point(last));
    assert_eq!(
        harness.selection().ids(),
        army,
        "nor does a second click pick one"
    );
}

/// Playtest 9, F3: a death moved every later square and could resize them all, so that a click in a
/// fight took the neighbour. The places stand until the player selects again.
#[test]
fn a_death_moves_no_square_until_the_player_selects_again() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let choose = |harness: &mut Harness, units: &[EntityId]| {
        let mut selection = harness.app.world_mut().resource_mut::<BattleSelection>();
        selection.clear();
        selection.extend(units.iter().copied());
        harness.step(3);
    };
    choose(&mut harness, &crew);
    let drawn = |harness: &Harness| {
        let geometry = hud(harness);
        (geometry.first_tile, geometry.last_tile.expect("the grid"))
    };
    let (first, last) = drawn(&harness);
    let (lost, survivor) = (crew[1], *crew.last().unwrap());
    let unit = harness.world_mut().entities.get_mut(&lost);
    unit.expect("alive").hp = SimScalar::ZERO;
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert!(!harness.selection().contains(lost));
    assert_eq!(drawn(&harness), (first, last));
    let empty = model(&harness).places()[1];
    assert_eq!(empty, None);

    // A click on the empty place takes nothing, one on a square its own unit.
    let (first, side) = (first.unwrap(), last.width());
    let gap = first.center() + egui::vec2(side + 2.0, 0.0);
    harness.click(MouseButton::Left, Vec2::new(gap.x, gap.y));
    assert_eq!(harness.selection().ids().len(), crew.len() - 1);
    harness.click(MouseButton::Left, point(last));
    assert_eq!(harness.selection().ids(), [survivor]);

    let left: Vec<_> = crew.iter().copied().filter(|id| *id != lost).collect();
    choose(&mut harness, &left);
    assert!(model(&harness).places().iter().all(Option::is_some));

    // Playtest 10, T7: when all of them are dead, no empty square stays either.
    for id in &left {
        let unit = harness.world_mut().entities.get_mut(id);
        unit.expect("alive").hp = SimScalar::ZERO;
    }
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(model(&harness).places(), []);
    assert_eq!(model(&harness).kinds(), []);
    let geometry = hud(&harness);
    assert_eq!((geometry.first_tile, geometry.last_tile), (None, None));
}

#[test]
fn a_click_on_the_bottom_panel_moves_nothing() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    let panel = point(hud(&harness).bottom.unwrap());

    harness.click(MouseButton::Left, panel);
    harness.click(MouseButton::Right, panel);
    assert_eq!(
        harness.selection().ids(),
        [worker],
        "left click selects nothing"
    );
    assert_eq!(harness.pending_orders(), 0, "right click orders nothing");

    // Control: the same click on open ground does order the worker.
    let ground = harness.open_ground(harness.near(worker, Vec2::ZERO), 3.0);
    let ground = harness.ground_on_screen(ground);
    harness.click(MouseButton::Right, ground);
    assert_eq!(
        harness.pending_orders(),
        1,
        "the click must reach the world"
    );
}

#[test]
fn a_right_click_on_the_top_panel_moves_nothing() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    let bar = hud(&harness).top.unwrap();

    harness.click(MouseButton::Right, point(bar));
    harness.click(MouseButton::Left, point(bar));
    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(harness.selection().ids(), [worker]);
}

#[test]
fn a_drag_from_the_world_ends_over_the_panel_and_still_selects() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let position = harness.unit_on_screen(worker);
    let panel = hud(&harness).bottom.unwrap();

    harness.drag(
        position - Vec2::new(30.0, 30.0),
        Vec2::new(position.x + 30.0, panel.center().y),
    );

    assert!(
        harness.selection().ids().contains(&worker),
        "a box released over a panel must still select"
    );
}

/// Where a test's floating surface was drawn on the latest frame.
#[derive(Resource, Default)]
struct FloatingSurface {
    rect: Option<egui::Rect>,
}

/// Top-left corner of a floating surface: clear of the units, inside the world rectangle.
const FLOATING_CORNER: egui::Pos2 = egui::pos2(950.0, 60.0);

/// Size of a floating surface's content, in egui points.
const FLOATING_SIZE: egui::Vec2 = egui::vec2(280.0, 200.0);

/// A stand-in for the result window of a later package.
fn draw_window(mut contexts: EguiContexts<'_, '_>, mut surface: ResMut<'_, FloatingSurface>) {
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let response = egui::Window::new("floating")
        .fixed_pos(FLOATING_CORNER)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.allocate_space(FLOATING_SIZE);
        });
    surface.rect = response.map(|shown| shown.response.rect);
}

/// A solid surface that asks for no clicks, so no widget of it claims the pointer on a press.
fn draw_hover_area(mut contexts: EguiContexts<'_, '_>, mut surface: ResMut<'_, FloatingSurface>) {
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let response = egui::Area::new(egui::Id::new("floating"))
        .fixed_pos(FLOATING_CORNER)
        .sense(egui::Sense::hover())
        .show(ctx, |ui| {
            ui.allocate_space(FLOATING_SIZE);
        });
    surface.rect = Some(response.response.rect);
}

fn assert_surface_keeps_clicks<Marker>(draw: impl IntoSystemConfigs<Marker>) {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    harness.app.init_resource::<FloatingSurface>().add_systems(
        Update,
        draw.before(client::lab_ui_system)
            .in_set(BattleSet::CollectIntent),
    );
    harness.step(4);
    let surface = harness
        .app
        .world()
        .resource::<FloatingSurface>()
        .rect
        .expect("the surface must be drawn");
    let world = harness.app.world().resource::<UiGeometry>().world.unwrap();
    assert!(
        world.contains_rect(surface),
        "a floating surface reserves nothing, so the world rectangle cannot protect it"
    );

    harness.click(MouseButton::Right, point(surface));
    assert_eq!(
        harness.pending_orders(),
        0,
        "the surface took the right click"
    );
    assert_eq!(
        harness.status(),
        "",
        "the world must not have tried to order anything"
    );
    harness.click(MouseButton::Left, point(surface));
    assert_eq!(
        harness.selection().ids(),
        [worker],
        "the surface took the left click"
    );

    // Control: the same click beside the surface does reach the world.
    let ground = harness.open_ground(harness.near(worker, Vec2::ZERO), 3.0);
    let ground = harness.ground_on_screen(ground);
    assert!(!surface.contains(egui::pos2(ground.x, ground.y)));
    harness.click(MouseButton::Right, ground);
    assert_eq!(
        harness.pending_orders(),
        1,
        "the click must reach the world"
    );
}

#[test]
fn a_floating_window_keeps_the_click_on_the_frame_of_the_press() {
    assert_surface_keeps_clicks(draw_window);
}

#[test]
fn a_floating_surface_that_senses_no_click_still_keeps_it_from_the_world() {
    assert_surface_keeps_clicks(draw_hover_area);
}

// --- The feed passes clicks through (D-4) --------------------------------------------------------

fn refuse(harness: &mut Harness, error: &SubmissionError) {
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>()
        .commands
        .reject(error);
    harness.step(3);
}

#[test]
fn the_feed_does_not_block_a_click_beneath_it() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    // Halfway between the bases there is map beneath the feed, wherever it stands on screen.
    let bases = [LOCAL_PLAYER, ENEMY].map(|owner| structure_of(&harness, owner));
    let middle = bases.map(|base| harness.simulated_position(base));
    harness.look_at((middle[0] + middle[1]) * 0.5);
    refuse(&mut harness, &SubmissionError::EmptySelection);
    let feed = hud(&harness).feed.expect("a line must be on screen");
    assert!(feed.is_positive(), "{feed:?}");
    let world = harness.app.world().resource::<UiGeometry>().world.unwrap();
    assert!(world.contains_rect(feed), "the feed floats over the world");

    harness.move_cursor(point(feed));
    assert!(
        harness.app.world().resource::<InputOwnership>().pointer,
        "the world keeps the pointer under the feed"
    );
    harness.click(MouseButton::Right, point(feed));
    assert_eq!(
        harness.pending_orders(),
        1,
        "the order lands beneath the feed: {}",
        harness.status()
    );

    harness.click(MouseButton::Left, point(feed));
    assert_eq!(
        harness.selection().ids().len(),
        0,
        "a click on the ground beneath the feed clears the selection"
    );
}

// --- Resources and selection ---------------------------------------------------------------------

#[test]
fn resources_show_the_bank_and_change_with_income() {
    let mut harness = skirmish();
    let status = model(&harness).view.status;
    assert_eq!(
        status.minerals,
        harness.world().player_resources[PlayerSlot::ALL[0]].minerals
    );
    assert_eq!(
        model(&harness).resource_line,
        format!(
            "Minerals {}    Gas {}    Supply {} / {}",
            status.minerals, status.gas, status.supply_used, status.supply_max
        )
    );

    let crew = workers(&harness, LOCAL_PLAYER);
    let origin = harness.world().entities[&crew[0]].position;
    let world = harness.world();
    let (worker_x, worker_y) = world.map.world_to_cell(origin).expect("worker on the map");
    let node = world
        .map
        .resources()
        .iter()
        .zip(0_u32..)
        .filter(|(node, _)| node.kind == ResourceKind::Mineral)
        .min_by_key(|(node, _)| node.cell.0.abs_diff(worker_x) + node.cell.1.abs_diff(worker_y))
        .expect("the map has minerals")
        .1;
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &crew,
        UnitOrder::Harvest {
            target: ResourceNodeId(node),
        },
    );
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .simulation_speed = MAX_SIMULATION_SPEED;
    harness.resume();
    let before = model(&harness).resource_line.clone();
    let mut frames = 0;
    while model(&harness).resource_line == before {
        harness.step(1);
        frames += 1;
        assert!(frames < 3000, "harvesting must earn income");
    }
    let earned = model(&harness).view.status.minerals;
    assert!(earned > status.minerals);
    assert!(model(&harness).resource_line.contains(&earned.to_string()));
}

#[test]
fn the_clock_follows_the_simulation() {
    let mut harness = skirmish();
    assert_eq!(model(&harness).clock_line, "0:00");
    run_ticks(&mut harness, 75);
    let seconds = harness.world().current_tick / 25;
    assert_eq!(model(&harness).clock_line, format!("0:{seconds:02}"));
    assert!(seconds >= 3);
}

#[test]
fn the_selection_panel_summarizes_by_type_even_while_paused() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let name = {
        let world = harness.world();
        let unit_type = world.entities[&crew[0]].unit_type_id;
        world.catalog.get(unit_type).unwrap().display_name.clone()
    };
    assert_eq!(model(&harness).focus, None);

    harness.select(crew[0]);
    let focus = model(&harness).focus.expect("one unit shows its bars");
    assert_eq!(focus.health, 1.0);
    assert_eq!(model(&harness).selection_groups().len(), 1);
    assert_eq!(model(&harness).selection_groups()[0].count, 1);

    let base = structure_of(&harness, LOCAL_PLAYER);
    let base_on_screen = harness.unit_on_screen(base);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Left, base_on_screen);
    });
    assert_eq!(model(&harness).focus, None, "two units show as a list");
    let groups = model(&harness).selection_groups();
    assert_eq!(groups.len(), 2);
    assert!(groups[0].unit_type < groups[1].unit_type);
    assert!(
        groups
            .iter()
            .any(|group| group.label == format!("1 × {name}")),
        "{groups:?}"
    );
}

/// A shipped identity with a shield, so these tests hold for whatever data ships.
fn shielded_identity(harness: &Harness) -> UnitTypeId {
    let world = harness.app.world();
    let status = world.resource::<ClientMediaStatus>();
    let registry = world.resource::<FlipbookRegistry>();
    harness
        .world()
        .catalog
        .archetypes()
        .find(|arch: &&UnitArchetype| {
            arch.max_shields > SimScalar::ZERO
                && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && status.presentable(registry, arch.unit_type_id).is_ok()
        })
        .expect("the catalog must have a presentable shielded unit")
        .unit_type_id
}

#[test]
fn an_inspected_enemy_shows_name_and_health_only() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let identity = shielded_identity(&harness);
    let place = harness.open_ground(harness.simulated_position(worker), 4.0);
    let at = battle_harness::sim_position(place);
    let own = harness
        .world_mut()
        .spawn_unit(identity, LOCAL_PLAYER, at)
        .unwrap();
    let foe = {
        let beside = battle_harness::sim_position(harness.open_ground(place, 3.0));
        harness
            .world_mut()
            .spawn_unit(identity, ENEMY, beside)
            .unwrap()
    };
    run_ticks(&mut harness, 2);

    harness.select(own);
    let focus = model(&harness).focus.expect("one unit shows its bars");
    assert!(focus.shield.is_some(), "the player sees their own shield");

    harness.select(foe);
    assert_eq!(harness.selection().inspected(), Some(foe));
    let focus = model(&harness)
        .focus
        .expect("an inspected unit shows its bar");
    assert_eq!(focus.unit_type, identity);
    assert_eq!(focus.shield, None, "another player's shield stays private");
}

/// HC-14 (plan `2026-12-01-death-spawns-and-hangar-commands` §6.5): the focused hangar unit's
/// panel shows a members line read from the view (docked, out, building with progress, the
/// switch), rewritten only when a number changes, and none for another player's hangar unit.
#[test]
fn a_focused_hangar_unit_shows_its_members_line() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let kind = harness
        .world()
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.hangar.is_some())
        .expect("the catalog ships a hangar unit")
        .unit_type_id;
    let member = harness
        .world()
        .catalog
        .get(kind)
        .unwrap()
        .capabilities
        .hangar
        .unwrap()
        .member;
    let member_name = harness
        .world()
        .catalog
        .get(member)
        .unwrap()
        .display_name
        .clone();
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .unwrap()
        .minerals = 15;
    let place = harness.open_ground(harness.simulated_position(worker), 4.0);
    let own = harness
        .world_mut()
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(place))
        .unwrap();
    run_ticks(&mut harness, 2);

    harness.select(own);
    let focus = model(&harness).focus.expect("one unit shows its bars");
    let hangar = focus.hangar.expect("the player sees their own hangar");
    assert_eq!((hangar.docked, hangar.launched, hangar.queued), (4, 0, 1));
    let line = model(&harness).hangar_line.clone();
    assert!(
        line.starts_with(&format!("{member_name}s: 4 docked, 0 out, building 1 (")),
        "{line}"
    );
    assert!(line.ends_with("· auto-build on"), "{line}");
    let pointer = (
        model(&harness).hangar_line.as_ptr(),
        model(&harness).hangar_line.capacity(),
    );
    // Paused, nothing changes for 100 frames, and the line is never rewritten.
    for _ in 0..100 {
        harness.step(1);
        assert_eq!(model(&harness).hangar_line, line);
        assert_eq!(
            (
                model(&harness).hangar_line.as_ptr(),
                model(&harness).hangar_line.capacity()
            ),
            pointer
        );
    }
    run_ticks(&mut harness, 10);
    assert_ne!(model(&harness).hangar_line, line, "progress rewrote it");

    // An enemy hangar unit, spawned only now so neither fights the other before this point.
    let foe = {
        let beside = battle_harness::sim_position(harness.open_ground(place, 4.0));
        harness.world_mut().spawn_unit(kind, ENEMY, beside).unwrap()
    };
    run_ticks(&mut harness, 2);
    harness.select(foe);
    assert_eq!(harness.selection().inspected(), Some(foe));
    let focus = model(&harness)
        .focus
        .expect("an inspected unit shows its bar");
    assert_eq!(focus.hangar, None, "another player's hangar stays private");
    assert_eq!(model(&harness).hangar_line, "");
}

// --- The bar's controls --------------------------------------------------------------------------

#[test]
fn the_bar_pauses_and_changes_speed_within_its_bounds() {
    let mut harness = skirmish();
    let speed = |harness: &Harness| harness.app.world().resource::<LabState>().simulation_speed;
    let paused = |harness: &Harness| harness.app.world().resource::<LabState>().battle_paused;
    assert!(paused(&harness));

    harness.click(MouseButton::Left, point(hud(&harness).pause.unwrap()));
    harness.step(2);
    assert!(!paused(&harness), "the click must reach the button");

    let up = point(hud(&harness).speed_up.unwrap());
    let steps = MAX_SIMULATION_SPEED - MIN_SIMULATION_SPEED + 1;
    for _ in 0..steps {
        harness.click(MouseButton::Left, up);
        harness.step(2);
    }
    assert_eq!(speed(&harness), MAX_SIMULATION_SPEED);

    let down = point(hud(&harness).speed_down.unwrap());
    for _ in 0..steps {
        harness.click(MouseButton::Left, down);
        harness.step(2);
    }
    assert_eq!(speed(&harness), MIN_SIMULATION_SPEED);
}

// --- The feed ------------------------------------------------------------------------------------

#[test]
fn a_refused_order_appears_in_the_feed() {
    let mut harness = skirmish();
    let base = structure_of(&harness, LOCAL_PLAYER);
    let unit_type = trainable(&harness);
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = 0;
    let needed = harness.world().catalog.get(unit_type).unwrap().mineral_cost;

    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[base],
        UnitOrder::Produce { unit_type },
    );
    run_ticks(&mut harness, 2);

    assert_eq!(
        feed_lines(&harness),
        [format!(
            "Order rejected: not enough minerals (need {needed}, have 0)"
        )]
    );
}

#[test]
fn a_refund_is_reported() {
    let mut harness = skirmish();
    let base = structure_of(&harness, LOCAL_PLAYER);
    let unit_type = trainable(&harness);
    let price = harness.world().catalog.get(unit_type).unwrap().mineral_cost;
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = price;
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[base],
        UnitOrder::Produce { unit_type },
    );
    run_ticks(&mut harness, 1);
    assert_eq!(model(&harness).view.jobs.len(), 1, "the job must be queued");

    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[base],
        UnitOrder::CancelProduction { job_index: 0 },
    );
    run_ticks(&mut harness, 1);

    assert_eq!(
        feed_lines(&harness),
        [format!("Cancelled: refunded {price} minerals, 0 gas")]
    );
}

#[test]
fn an_accepted_order_is_not_reported() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let target =
        battle_harness::sim_position(harness.open_ground(harness.near(crew[0], Vec2::ZERO), 3.0));
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &crew,
        UnitOrder::Move { target },
    );
    assert_eq!(harness.pending_orders(), 1);
    run_ticks(&mut harness, 2);
    assert_eq!(feed_lines(&harness), Vec::<String>::new());
}

#[test]
fn a_refused_order_of_another_player_stays_out_of_the_feed() {
    let mut harness = skirmish();
    let base = structure_of(&harness, ENEMY);
    let unit_type = trainable(&harness);
    harness.world_mut().player_resources[PlayerSlot::ALL[1]].minerals = 0;

    submit(
        &mut harness,
        ENEMY,
        &[base],
        UnitOrder::Produce { unit_type },
    );
    run_ticks(&mut harness, 2);

    assert!(
        !harness
            .app
            .world()
            .resource::<BattleSession>()
            .outcome_status
            .is_empty(),
        "the simulation must have answered"
    );
    assert_eq!(feed_lines(&harness), Vec::<String>::new());
}

/// Gives a unit a task naming a node that does not exist. The simulation reports how that task
/// ended, through the same event path as any other. Only direct order injection can do this,
/// because admission refuses such a node.
fn give_a_doomed_task(harness: &mut Harness, unit: EntityId) {
    harness
        .world_mut()
        .entities
        .get_mut(&unit)
        .unwrap()
        .order_queue
        .push_front(UnitOrder::Harvest {
            target: ResourceNodeId(u32::MAX),
        });
}

#[test]
fn a_task_event_of_another_player_stays_out_of_the_feed() {
    let mut harness = skirmish();
    let theirs = workers(&harness, ENEMY)[0];
    give_a_doomed_task(&mut harness, theirs);
    run_ticks(&mut harness, 2);
    assert_eq!(feed_lines(&harness), Vec::<String>::new());

    // Control: the same event of the viewer's own unit is reported.
    let ours = workers(&harness, LOCAL_PLAYER)[0];
    give_a_doomed_task(&mut harness, ours);
    run_ticks(&mut harness, 2);
    assert_eq!(feed_lines(&harness), ["That resource node is unavailable"]);
}

#[test]
fn an_order_pending_when_the_match_ends_appears_once() {
    let mut harness = skirmish();
    let crew = workers(&harness, LOCAL_PLAYER);
    let target =
        battle_harness::sim_position(harness.open_ground(harness.near(crew[0], Vec2::ZERO), 3.0));
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &crew,
        UnitOrder::Move { target },
    );
    harness.world_mut().match_state.result = MatchResult::Draw { tick: Tick(0) };

    run_ticks(&mut harness, 3);
    run_ticks(&mut harness, 3);

    assert_eq!(feed_lines(&harness), ["Order rejected: the match is over"]);
}

#[test]
fn an_immediate_refusal_appears_once_even_while_paused() {
    let mut harness = skirmish();
    refuse(&mut harness, &SubmissionError::NoDestination);
    harness.step(10);
    assert_eq!(
        feed_lines(&harness),
        ["Order rejected: there is no walkable ground there"]
    );
    refuse(&mut harness, &SubmissionError::NoDestination);
    assert_eq!(
        feed_lines(&harness).len(),
        1,
        "the same refusal again replaces its line"
    );
}

#[test]
fn the_routine_status_of_a_queue_is_not_news() {
    let mut harness = skirmish();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    let ground = harness.open_ground(harness.near(worker, Vec2::ZERO), 3.0);
    let ground = harness.ground_on_screen(ground);
    harness.click(MouseButton::Right, ground);
    assert!(harness.status().contains("queued"));
    assert_eq!(feed_lines(&harness), Vec::<String>::new());
}

#[test]
fn refusals_differing_only_in_a_number_merge() {
    let mut harness = skirmish();
    let base = structure_of(&harness, LOCAL_PLAYER);
    let unit_type = trainable(&harness);
    let needed = harness.world().catalog.get(unit_type).unwrap().mineral_cost;
    for have in [1, 2, 3] {
        harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = have;
        submit(
            &mut harness,
            LOCAL_PLAYER,
            &[base],
            UnitOrder::Produce { unit_type },
        );
        run_ticks(&mut harness, 2);
    }
    assert_eq!(
        feed_lines(&harness),
        [format!(
            "Order rejected: not enough minerals (need {needed}, have 3)"
        )]
    );
}

#[test]
fn a_paused_match_says_so_in_the_view() {
    let mut harness = skirmish();
    assert!(hud(&harness).paused.is_some());
    harness.resume();
    harness.step(2);
    assert_eq!(hud(&harness).paused, None);
}

#[test]
fn the_clock_stops_at_the_verdict() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 30);
    harness.world_mut().match_state.result = MatchResult::Draw { tick: Tick(30) };
    run_ticks(&mut harness, 40);
    assert_eq!(model(&harness).clock_line, "0:01");
    assert!(model(&harness).view.tick > Tick(60), "the battle ran on");
    harness.step(2);
    assert_eq!(
        hud(&harness).paused,
        None,
        "the verdict stands, not a pause"
    );
}

#[test]
fn the_feed_keeps_only_its_newest_lines_and_lets_them_expire() {
    let mut harness = skirmish();
    let mut feed = harness.app.world_mut().resource_mut::<BattleFeed>();
    let now = 0.0;
    for index in 0..=FEED_LINES {
        feed.begin_line(FeedTone::Notice, now)
            .push_str(&index.to_string());
    }
    assert_eq!(feed_lines(&harness).len(), FEED_LINES);
    // Eight seconds of 40 ms frames, and a margin.
    harness.step(220);
    assert_eq!(feed_lines(&harness).len(), 0);
    assert_eq!(hud(&harness).feed, None, "an empty feed draws nothing");
}

// --- No allocation on a frame without change (charter 3.3) ---------------------------------------

/// Address and capacity of every retained buffer, which an allocation would move or grow.
fn buffers(model: &HudModel) -> Vec<(usize, usize)> {
    let view = &model.view;
    let groups = model.selection_groups();
    vec![
        (
            model.resource_line.as_ptr() as usize,
            model.resource_line.capacity(),
        ),
        (
            model.clock_line.as_ptr() as usize,
            model.clock_line.capacity(),
        ),
        (
            view.visibility.as_ptr() as usize,
            view.visibility.capacity(),
        ),
        (view.options.as_ptr() as usize, view.options.capacity()),
        (
            view.completed_types.as_ptr() as usize,
            view.completed_types.capacity(),
        ),
        (
            view.visible_nodes.as_ptr() as usize,
            view.visible_nodes.capacity(),
        ),
        (view.rallies.as_ptr() as usize, view.rallies.capacity()),
        (groups.as_ptr() as usize, groups.len()),
        (
            groups[0].label.as_ptr() as usize,
            groups[0].label.capacity(),
        ),
    ]
}

#[test]
fn the_model_allocates_nothing_on_a_frame_without_change() {
    let mut harness = skirmish();
    harness.select(workers(&harness, LOCAL_PLAYER)[0]);
    let warmed = buffers(model(&harness));
    let refills = model(&harness).refills();
    harness.step(200);
    assert_eq!(buffers(model(&harness)), warmed);
    assert_eq!(
        model(&harness).refills(),
        refills,
        "nothing changed, so nothing may be rewritten"
    );
}

#[test]
fn the_model_reuses_its_buffers_on_every_tick() {
    let mut harness = skirmish();
    harness.select(workers(&harness, LOCAL_PLAYER)[0]);
    run_ticks(&mut harness, 30);
    let warmed = buffers(model(&harness));
    let refills = model(&harness).refills();
    run_ticks(&mut harness, 200);
    assert_eq!(buffers(model(&harness)), warmed);
    assert!(
        model(&harness).refills() > refills,
        "each tick must have refreshed the model"
    );
}

#[test]
fn a_changed_selection_refreshes_the_model_without_a_tick() {
    let mut harness = skirmish();
    let refills = model(&harness).refills();
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    assert_eq!(harness.world().current_tick, 0, "the battle stayed paused");
    assert!(model(&harness).refills() > refills);
    assert_eq!(model(&harness).selection_groups().len(), 1);
}

// --- Failures (G-18) -----------------------------------------------------------------------------

fn fail_simulation(harness: &mut Harness) {
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_failure = Some("simulation failed: a test stopped it".to_owned());
    harness.app.update();
    harness.app.update();
}

#[test]
fn a_presentation_failure_is_visible_without_the_inspector() {
    let mut harness = skirmish();
    assert_eq!(hud(&harness).failure, None);
    let reported = ClientMediaError::UnknownIdentity {
        unit_type: UnitTypeId(u16::MAX),
    };
    harness
        .app
        .world_mut()
        .resource_mut::<ClientMediaStatus>()
        .record_failure(reported);
    for _ in 0..3 {
        harness.app.update();
    }

    let geometry = hud(&harness);
    let banner = geometry.failure.expect("the failure must be shown");
    assert_eq!(geometry.reset, None, "resetting cannot repair media");
    assert!(
        geometry.failure_setup.is_some(),
        "but another match may work"
    );
    let world = harness.app.world().resource::<UiGeometry>().world.unwrap();
    assert!(
        !banner.intersects(world),
        "the banner reserves its own space"
    );
    assert_eq!(harness.app.world().resource::<UiGeometry>().inspector, None);
}

/// A stopped battle no longer clears the session's lists, so they must not be read twice.
#[test]
fn a_failure_does_not_repeat_the_last_evidence_of_the_battle() {
    let mut harness = skirmish();
    let base = structure_of(&harness, LOCAL_PLAYER);
    let unit_type = trainable(&harness);
    harness.world_mut().player_resources[PlayerSlot::ALL[0]].minerals = 0;
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[base],
        UnitOrder::Produce { unit_type },
    );
    harness.resume();
    let mut frames = 0;
    while feed_lines(&harness).is_empty() {
        harness.step(1);
        frames += 1;
        assert!(frames < 100, "the refusal must reach the feed");
    }
    assert!(
        !harness
            .app
            .world()
            .resource::<BattleSession>()
            .notices
            .is_empty(),
        "the refusal is still in the session's list"
    );

    fail_simulation(&mut harness);
    for _ in 0..5 {
        harness.app.update();
    }

    assert_eq!(feed_lines(&harness).len(), 1);
}

#[test]
fn a_failed_battle_offers_a_reset_that_recovers_it() {
    let mut harness = skirmish();
    let before = harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .generation();
    fail_simulation(&mut harness);
    let reset = point(
        hud(&harness)
            .reset
            .expect("a simulation failure can be reset"),
    );
    assert!(hud(&harness).pause.is_some(), "the bar stays on screen");

    harness.click_during_failure(reset);
    for _ in 0..8 {
        harness.app.update();
    }

    let lab = harness.app.world().resource::<LabState>();
    assert_eq!(lab.battle_failure, None, "a new world recovers the failure");
    assert_eq!(hud(&harness).failure, None);
    let after = harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .generation();
    assert!(after > before, "{after:?} must replace {before:?}");
    assert!(after > Some(SessionGeneration::FIRST));
}

#[test]
fn a_failure_with_no_battle_still_sets_the_world_rectangle_and_shows() {
    let mut harness = skirmish();
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>()
        .release_world();
    fail_simulation(&mut harness);
    harness.app.update();

    let geometry = hud(&harness);
    assert!(geometry.failure.is_some());
    assert_eq!(
        geometry.top, None,
        "with no battle there is nothing to show"
    );
    assert_eq!(geometry.bottom, None);
    assert!(harness.app.world().resource::<UiGeometry>().world.is_some());
}

// --- The catalog ---------------------------------------------------------------------------------

#[test]
fn the_catalog_derives_labels_and_capabilities_from_data() {
    let harness = skirmish();
    let world = harness.world();
    let catalog: &CommandCatalog = &model(&harness).catalog;
    let status = harness.app.world().resource::<ClientMediaStatus>();
    let registry = harness.app.world().resource::<FlipbookRegistry>();
    let mut builders = 0;
    for archetype in world.catalog.archetypes() {
        let id = archetype.unit_type_id;
        let entry = catalog.archetype(id).expect("every identity is listed");
        assert_eq!(entry.label, archetype.display_name);
        assert_eq!(catalog.label(id), archetype.display_name);
        assert_eq!(entry.mobile, !archetype.is_immobile_by_default());
        assert_eq!(entry.overclock, archetype.overclock.is_some());
        assert_eq!(entry.harvester, archetype.capabilities.harvester.is_some());
        assert_eq!(entry.carrier, archetype.capabilities.transport.is_some());
        assert_eq!(
            entry.structure,
            matches!(archetype.shape, ShapeKind::BuildingDome { .. })
        );
        assert_eq!(
            entry.unpresentable.is_none(),
            status.presentable(registry, id).is_ok(),
            "{}",
            archetype.slug
        );
        for product in &entry.trains {
            assert!(!catalog.archetype(*product).unwrap().structure);
        }
        for upgrade in &entry.researches {
            let definition = world.upgrade_catalog.get_by_id(*upgrade).unwrap();
            assert_eq!(
                catalog.upgrade(*upgrade).unwrap().label,
                definition.display_name
            );
        }
        builders += usize::from(!entry.raises.is_empty());
        for raised in &entry.raises {
            assert!(archetype.can_raise(world.catalog.get(*raised).unwrap()));
        }
    }
    assert!(builders > 0, "the catalog must have a builder");
    assert_eq!(catalog.label(UnitTypeId(u16::MAX)), "");
    assert_eq!(catalog.upgrade(u32::MAX), None);
}

/// Plan `2026-11-23-production-queue` D-10: a selected structure whose front job waits for supply
/// marks the first slot of its queue panel.
#[test]
fn a_job_waiting_for_supply_is_marked_in_the_queue_panel() {
    let mut harness = skirmish();
    let base = structure_of(&harness, LOCAL_PLAYER);
    let worker = workers(&harness, LOCAL_PLAYER)[0];
    let product = harness.world().entities[&worker].unit_type_id;
    let world = harness.world_mut();
    let slot = PlayerSlot::ALL[0];
    world.player_resources[slot].minerals = 100_000;
    // Place workers until one more fits, so the first job takes the last supply.
    let supply = world
        .catalog
        .get(product)
        .expect("the worker type")
        .supply_cost;
    let mut position = world.entities[&worker].position;
    // In half units.
    while world.player_resources[slot].supply_max.halves()
        - world.player_resources[slot].supply_used.halves()
        >= 2 * supply.halves()
    {
        position.y += SimScalar::from_num(0.5);
        world
            .spawn_unit(product, LOCAL_PLAYER, position)
            .expect("a placed worker");
    }
    for _ in 0..2 {
        world
            .try_queue_production(LOCAL_PLAYER, &[base], product)
            .expect("the base trains its worker");
    }
    let build_time = world
        .catalog
        .get(product)
        .expect("the worker type")
        .build_time_ticks;
    harness.look_at_unit(base);
    harness.select(base);
    run_ticks(&mut harness, build_time + 2);
    let panel = harness
        .app
        .world()
        .resource::<client::battle_hud::queue::QueuePanel>();
    assert_eq!(panel.structure, Some(base));
    assert!(panel.supply_blocked, "the front job waits for supply");
    assert!(!panel.exit_blocked);
}

// --- Losing power --------------------------------------------------------------------------------

fn power_lines(harness: &Harness) -> Vec<String> {
    let mut lines = feed_lines(harness);
    lines.retain(|line| line.contains("no power"));
    lines
}

fn power_alerts(harness: &Harness) -> usize {
    harness
        .app
        .world()
        .resource::<AlertLog>()
        .alerts()
        .iter()
        .filter(|alert| alert.kind == AlertKind::PowerLost)
        .count()
}

const DRAWING: [&str; 3] = [
    "warp_gate_dome",
    "templar_conclave_dome",
    "crystalline_forge_dome",
];

#[test]
fn three_structures_losing_their_power_are_one_message_until_it_was_back() {
    let mut harness = skirmish();
    let near = workers(&harness, LOCAL_PLAYER)[0];
    let mut base = PoweredBase::spawn(&mut harness, LOCAL_PLAYER, near, &DRAWING);
    run_ticks(&mut harness, 2);
    assert_eq!(power_lines(&harness), Vec::<String>::new());

    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(power_lines(&harness), ["3 structures have no power"]);
    assert_eq!(power_alerts(&harness), 1);
    assert_eq!(harness.app.world().resource::<AlertLog>().pings().len(), 1);

    // It lasts: no second message and no second ring.
    run_ticks(&mut harness, 40);
    assert_eq!(power_alerts(&harness), 1);
    assert!(power_lines(&harness).len() <= 1);

    base.restore(&mut harness);
    run_ticks(&mut harness, 2);
    assert_eq!(model(&harness).unpowered, Vec::<EntityId>::new());
    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(power_alerts(&harness), 2, "lost again is news again");
}

#[test]
fn one_structure_losing_its_power_is_named() {
    let mut harness = skirmish();
    let near = workers(&harness, LOCAL_PLAYER)[0];
    let base = PoweredBase::spawn(&mut harness, LOCAL_PLAYER, near, &DRAWING[1..2]);
    run_ticks(&mut harness, 2);
    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    harness.step(1);
    assert_eq!(
        power_lines(&harness),
        ["Templar Conclave Dome has no power"]
    );
}

#[test]
fn an_enemy_structure_without_power_says_nothing() {
    let mut harness = skirmish();
    let near = workers(&harness, LOCAL_PLAYER)[0];
    let base = PoweredBase::spawn(&mut harness, ENEMY, near, &DRAWING);
    run_ticks(&mut harness, 2);
    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    let enemy = base.structures[0];
    assert!(harness.world().is_unpowered(enemy));
    harness.look_at_unit(enemy);
    harness.select(enemy);
    harness.step(1);
    assert!(model(&harness).focus.is_some_and(|focus| !focus.unpowered));
    assert_eq!(model(&harness).unpowered, Vec::<EntityId>::new());
    assert_eq!(model(&harness).power_line, "");
    assert!(hud(&harness).power_line.is_none());
    assert_eq!(power_lines(&harness), Vec::<String>::new());
    assert_eq!(power_alerts(&harness), 0);
}

#[test]
fn a_selection_without_power_reuses_its_buffers_on_every_tick() {
    let mut harness = skirmish();
    let near = workers(&harness, LOCAL_PLAYER)[0];
    let base = PoweredBase::spawn(&mut harness, LOCAL_PLAYER, near, &DRAWING);
    base.cut(&mut harness);
    run_ticks(&mut harness, 2);
    harness.look_at_unit(base.structures[0]);
    harness.select(base.structures[0]);
    run_ticks(&mut harness, 30);
    assert_ne!(model(&harness).power_line, "");
    let warmed: Vec<_> = model(&harness).retained_buffers().collect();
    run_ticks(&mut harness, 200);
    let after: Vec<_> = model(&harness).retained_buffers().collect();
    assert_eq!(after, warmed);
}

/// Each gesture clicks the pause button `clicks` times: it is played at a few pictures a second,
/// and the pause must flip that often.
#[test]
fn a_button_counts_every_click_and_no_drag_however_slow_the_picture_is() {
    use PointerInput::{Down, To, Up};
    let mut harness = skirmish();
    harness.step(2);
    let at = point(hud(&harness).pause.expect("the pause button"));
    let near = at + Vec2::new(3.0, 2.0);
    let off = at + Vec2::new(0.0, 300.0);
    let gestures: [(&str, u64, u32, &[&[PointerInput]]); 12] = [
        ("in one frame", 250, 1, &[&[Down, Up]]),
        ("in two frames", 250, 1, &[&[Down], &[Up]]),
        (
            "held for a second",
            250,
            1,
            &[&[Down], &[], &[], &[], &[Up]],
        ),
        ("pictures a second apart", 1000, 1, &[&[Down], &[Up]]),
        ("moving a little", 250, 1, &[&[Down], &[To(near)], &[Up]]),
        (
            "gone in the frame of the click",
            250,
            1,
            &[&[Down, Up, To(off)]],
        ),
        (
            "gone in the frame of the release",
            250,
            1,
            &[&[Down], &[Up, To(off)]],
        ),
        (
            "come and gone",
            250,
            1,
            &[&[To(off)], &[To(at), Down], &[Up, To(off)]],
        ),
        ("two in one frame", 250, 2, &[&[Down, Up, Down, Up]]),
        ("dragged off", 250, 0, &[&[Down], &[To(off)], &[Up]]),
        (
            "dragged off and back",
            250,
            0,
            &[&[Down], &[To(off)], &[To(at)], &[Up]],
        ),
        ("dragged within a frame", 250, 0, &[&[Down, To(off), Up]]),
    ];
    let mut wrong = Vec::new();
    for (name, frame_ms, clicks, frames) in gestures {
        harness.play_slowly(250, &[&[To(at)]]);
        let before = harness.app.world().resource::<LabState>().battle_paused;
        harness.play_slowly(frame_ms, frames);
        let flipped = harness.app.world().resource::<LabState>().battle_paused != before;
        if flipped != (clicks % 2 == 1) {
            wrong.push(name);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}
