//! Who the person at the screen is, through the real client plugin: the first slot without a word
//! from the scenario, and the second for the guest of a network match
//! (plan `2026-12-22-lockstep-multiplayer` §6 point 1).
//!
//! # Responsibility
//! Boots the production client on the shipped skirmish with the local player on either slot, and
//! proves that control, camera, sight, economy, orders, alerts and the verdict are that player's,
//! and that a match opens on that player's hall, workers and resource field.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer. Its helpers that
//! name the local player (`local_army`, `frame_army`) mean the first slot and are not used here.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use bevy::input::keyboard::Key;
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use client::battle_hud::model::HudModel;
use client::battle_hud::result::{ResultScreen, ViewerResult};
use client::battle_hud::HudGeometry;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use client::battle_presentation::BattlePresentation;
use client::battle_selection::BattleSelection;
use client::input_bindings::{BASE_KEY, IDLE_WORKER_KEY, STOP_KEY};
use client::input_policy::{world_to_window, UiGeometry};
use client::minimap::alerts::AlertLog;
use client::runtime_battle::{BattleDefinition, MapObject, SKIRMISH_SCENARIO};
use client::scene_controller::RenderEntityMap;
use client::skirmish::content::SkirmishContent;
use client::skirmish::SkirmishSetup;
use client::{ClientMode, LabState, RtsCamera};
use sim_types::{EntityId, PlayerId, ResourceKind, SimScalar, SimVec2};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, sim_position, Harness};

/// The slot of a match's host.
const HOST: PlayerId = PlayerId(0);
/// The slot of a match's guest.
const GUEST: PlayerId = PlayerId(1);

/// Catalog slug of the unit that strikes in the alert test.
const SOLDIER: &str = "pulse_bot";

/// Frames allowed for a staged end to reach the screen.
const END_FRAMES: usize = 200;

/// The shipped skirmish, its scenario naming `local_player`, after the ticks that give sight.
fn battle(local_player: Option<u8>) -> Harness {
    let mut harness =
        Harness::boot_root_with(&assets(), ClientMode::Skirmish, SKIRMISH_SCENARIO, |app| {
            app.world_mut()
                .resource_mut::<BattleDefinition>()
                .scenario
                .local_player = local_player;
        });
    run_ticks(&mut harness, 2);
    harness
}

fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    for _ in 0..1_000 {
        if harness.world().current_tick >= goal {
            harness.pause();
            return;
        }
        harness.step(1);
    }
    panic!("the battle stopped ticking");
}

/// The first of `owner`'s units, structures if `immobile`, by ID.
fn first(harness: &Harness, owner: PlayerId, immobile: bool) -> EntityId {
    harness
        .world()
        .entities
        .values()
        .filter(|unit| unit.owner == owner && unit.is_immobile == immobile)
        .map(|unit| unit.id)
        .min()
        .expect("the skirmish starts each player with a hall and workers")
}

/// Whether Bevy would draw the bubble of unit `id`.
fn drawn(harness: &Harness, id: EntityId) -> bool {
    let world = harness.app.world();
    let bubble = world.resource::<RenderEntityMap>().get(id).expect("bubble");
    world.get::<InheritedVisibility>(bubble).unwrap().get()
}

/// Control, camera, sight and economy are `local`'s, and `other` is the opponent.
fn assert_presented_to(harness: &mut Harness, local: PlayerId, other: PlayerId) {
    let presentation = harness.app.world().resource::<BattlePresentation>();
    assert_eq!(presentation.controlled, Some(local));
    assert_eq!(presentation.target, Some(other));

    let starts = &harness
        .app
        .world()
        .resource::<LabState>()
        .battle_start_positions;
    let [near, far] = [local, other]
        .map(|player| Vec2::new(starts[&player].x.to_f32(), starts[&player].y.to_f32()));
    // The map's edge stops the camera short of a base in a corner.
    let world = harness.app.world_mut();
    let target = world.query::<&RtsCamera>().single(world).target;
    assert!(
        target.distance(near) * 3.0 < target.distance(far),
        "the camera looks at {target}, the local base is at {near}, the other at {far}"
    );

    for (player, minerals) in [(local, 777), (other, 111)] {
        let bank = harness.world_mut().player_resources.get_mut(player);
        bank.expect("a player slot").minerals = minerals;
    }
    run_ticks(harness, 1);
    let model = harness.app.world().resource::<HudModel>();
    assert_eq!(model.viewer, Some(local));
    assert_eq!(model.view.viewer, local);
    assert_eq!(model.view.status.minerals, 777);
    // The minimap, its alerts, the effects and the ground take their viewer from the fog.
    assert_eq!(
        harness.app.world().resource::<BattleFog>().viewer(),
        Some(local)
    );
    assert!(drawn(harness, first(harness, local, false)));
    assert!(drawn(harness, first(harness, local, true)));
    assert!(!drawn(harness, first(harness, other, false)));
    assert!(!drawn(harness, first(harness, other, true)));
}

#[test]
fn without_the_field_the_first_slot_is_the_local_player() {
    assert_presented_to(&mut battle(None), HOST, GUEST);
}

#[test]
fn a_local_player_on_the_second_slot_is_presented_its_own_side() {
    assert_presented_to(&mut battle(Some(1)), GUEST, HOST);
}

#[test]
fn an_order_of_the_guest_goes_out_as_the_second_player() {
    let mut harness = battle(Some(1));
    let worker = first(&harness, GUEST, false);
    let position = harness.simulated_position(worker);
    harness.look_at(position);
    harness.select(worker);
    assert_eq!(harness.selection().ids(), [worker]);

    harness.tap_key(STOP_KEY);
    harness.step(1);

    let session = harness.app.world().resource::<BattleSession>();
    let issuers: Vec<PlayerId> = session
        .commands
        .pending_commands()
        .map(|(_, command)| command.player_id)
        .collect();
    assert_eq!(issuers, [GUEST]);
}

#[test]
fn only_the_guests_losses_raise_the_guests_alerts() {
    let mut harness = battle(Some(1));
    let alerts = |harness: &Harness| harness.app.world().resource::<AlertLog>().alerts().len();

    let theirs = first(&harness, HOST, false);
    harness.damage(theirs, SOLDIER);
    assert_eq!(alerts(&harness), 0, "a strike on the other player");

    let own = first(&harness, GUEST, false);
    harness.damage(own, SOLDIER);
    assert_eq!(alerts(&harness), 1);
}

#[test]
fn the_verdict_is_the_guests() {
    for (razed, verdict) in [(HOST, ViewerResult::Victory), (GUEST, ViewerResult::Defeat)] {
        let mut harness = battle(Some(1));
        for unit in harness.world_mut().entities.values_mut() {
            if unit.owner == razed && unit.is_immobile {
                unit.hp = SimScalar::ZERO;
            }
        }
        harness.resume();
        let shown = |harness: &Harness| harness.app.world().resource::<ResultScreen>().verdict();
        for _ in 0..END_FRAMES {
            if shown(&harness).is_some() {
                break;
            }
            harness.step(1);
        }
        assert_eq!(shown(&harness), Some(verdict), "{razed:?} lost everything");
    }
}

#[test]
fn a_local_player_outside_the_match_is_refused() {
    let mut definition = BattleDefinition::load(&assets(), SKIRMISH_SCENARIO.as_ref()).unwrap();
    definition.scenario.local_player = Some(5);
    assert!(CommittedBattleMetadata::from_definition(&definition).is_err());
}

/// A window with too little height to keep the field clear of the hints, in logical pixels.
const SMALL_WINDOW: Vec2 = Vec2::new(1024.0, 600.0);

/// Window sizes a match is opened in, in logical pixels: the usual ones, an ultrawide one and a
/// small one.
const WINDOWS: [Vec2; 4] = [
    Vec2::new(1280.0, 720.0),
    Vec2::new(1920.0, 1080.0),
    Vec2::new(3440.0, 1440.0),
    SMALL_WINDOW,
];

/// Ticks after which the first hint is on the screen.
const HINT_TICKS: u32 = 210;

/// The skirmish on `map` as the player on slot `local` sees it.
fn battle_on(map: &Path, local: PlayerId) -> Harness {
    let mut harness =
        Harness::boot_root_with(&assets(), ClientMode::Skirmish, SKIRMISH_SCENARIO, |app| {
            let mut definition = app.world_mut().resource_mut::<BattleDefinition>();
            let mut scenario = definition.scenario.clone();
            scenario.map = map.into();
            scenario.local_player = Some(local.0);
            let source = definition.source.clone();
            let catalogs = definition.catalogs.clone();
            *definition = BattleDefinition::from_scenario(&assets(), source, scenario, catalogs)
                .expect("an offered map");
        });
    run_ticks(&mut harness, 2);
    harness
}

/// The rectangle of the window that `points` of the world are drawn within.
fn drawn_within(harness: &mut Harness, points: &[Vec3]) -> egui::Rect {
    let mut rect = egui::Rect::NOTHING;
    for point in points {
        let at = harness.screen_position(*point);
        rect.extend_with(egui::pos2(at.x, at.y));
    }
    rect
}

/// What the opening view owes `local`, with the rectangle of the window each is drawn in: the
/// hall, the workers where the match starts them, and the pictures of the resource nodes.
fn opening_sights(harness: &mut Harness, local: PlayerId) -> Vec<(String, egui::Rect)> {
    let start = harness.app.world().resource::<BattleDefinition>();
    let start = start.instantiate().expect("a valid match");
    let mut sights = Vec::new();
    let mut hall = SimVec2::ZERO;
    for unit in start.entities.values().filter(|unit| unit.owner == local) {
        let archetype = start.catalog.get(unit.unit_type_id).unwrap();
        let radius = archetype.drawn_radius().to_f32();
        if unit.is_immobile {
            hall = unit.position;
        }
        let ground = Vec3::new(
            unit.position.x.to_f32(),
            start.map.terrain_altitude_scalar(unit.position).to_f32(),
            unit.position.y.to_f32(),
        );
        let rim = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::Y];
        let rim = rim.map(|side| ground + side * radius);
        sights.push((archetype.name.clone(), drawn_within(harness, &rim)));
    }
    assert!(sights.len() > 1, "a hall and workers");

    let mut nodes: Vec<_> = start.map.resources().iter().enumerate().collect();
    nodes.sort_by_key(|(_, node)| node.pos.distance(hall));
    nodes.truncate(10);
    let minerals = nodes
        .iter()
        .filter(|(_, node)| node.kind == ResourceKind::Mineral);
    assert_eq!(
        minerals.count(),
        8,
        "a start has eight minerals and two gas"
    );
    for (index, node) in nodes {
        let world = harness.app.world_mut();
        let (_, picture) = world
            .query::<(&MapObject, &GlobalTransform)>()
            .iter(world)
            .find(|(object, _)| object.index() == index)
            .expect("a node has a picture");
        let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
            .map(|(x, y)| picture.transform_point(Vec3::new(x, y, 0.0)));
        let name = format!("{:?} at {:?}", node.kind, node.cell);
        sights.push((name, drawn_within(harness, &corners)));
    }
    sights
}

/// Every start of every offered map opens on the hall, the workers and the whole resource field,
/// in the part of the window that the panels leave free, at every window size, and clear of the
/// hints in all but the small one.
#[test]
fn a_match_opens_on_the_hall_the_workers_and_the_whole_field() {
    let mut hidden = Vec::new();
    let mut hints = 0;
    let catalogs = BattleDefinition::load(&assets(), SKIRMISH_SCENARIO.as_ref())
        .expect("the skirmish")
        .catalogs;
    let offered = SkirmishContent::discover(&assets(), &catalogs.units).maps;
    assert!(offered.len() >= 2);
    for map in &offered {
        for local in [HOST, GUEST] {
            let mut harness = battle_on(&map.path, local);
            run_ticks(&mut harness, HINT_TICKS);
            for size in WINDOWS {
                let window = harness.window();
                let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
                window.resolution.set(size.x, size.y);
                harness.step(40);
                let world = harness.app.world();
                let free = world.resource::<UiGeometry>().world.unwrap();
                let hud = world.resource::<HudGeometry>();
                let hint = [hud.match_notices, hud.feed];
                hints += hint.iter().flatten().count();
                for (name, rect) in opening_sights(&mut harness, local) {
                    let covered = size != SMALL_WINDOW
                        && hint.iter().flatten().any(|hint| hint.intersects(rect));
                    if !free.contains_rect(rect) || covered {
                        hidden.push(format!(
                            "{} {local:?} {size}: {name} {rect:?}, free {free:?}, hints {hint:?}",
                            map.path.display()
                        ));
                    }
                }
            }
        }
    }
    assert!(hints > 0, "the hint must be up to be kept clear of");
    assert!(hidden.is_empty(), "{}", hidden.join("\n"));
}

/// The sign of a pause moves the hint only as far as it must, and with the sign gone the hint is back in
/// its usual place.
#[test]
fn a_hint_makes_room_for_the_sign_of_a_pause_and_returns_after_it() {
    let map = assets().join("maps/twin_terraces.scmap.ron");
    let mut harness = battle_on(&map, GUEST);
    set_window(&mut harness, WINDOWS[0]);
    run_ticks(&mut harness, HINT_TICKS);
    let places = |harness: &Harness| {
        let hud = harness.app.world().resource::<HudGeometry>();
        (hud.match_notices.expect("a hint"), hud.paused)
    };
    let (beside, sign) = places(&harness);
    let sign = sign.expect("the sign of the pause");
    assert!(beside.bottom() < sign.top(), "{beside:?}, {sign:?}");

    harness.resume();
    // The HUD is drawn from the model of the frame before.
    harness.step(2);
    let (usual, sign) = places(&harness);
    assert_eq!(sign, None);
    let top = harness
        .app
        .world()
        .resource::<UiGeometry>()
        .world
        .unwrap()
        .top();
    assert!((usual.top() - top - 52.0).abs() < 1.0, "{usual:?}");

    harness.pause();
    assert_eq!(places(&harness).0, beside);
}

// --- The way back to a base ----------------------------------------------------------------------

/// The match on Twin Terraces of the player who starts in the south, in a window of 1280 by 720.
fn southern_battle() -> Harness {
    let map = assets().join("maps/twin_terraces.scmap.ron");
    let mut harness = battle_on(&map, GUEST);
    set_window(&mut harness, WINDOWS[0]);
    let hall = harness.simulated_position(first(&harness, GUEST, true));
    let enemy = harness.simulated_position(first(&harness, HOST, true));
    assert!(hall.y > enemy.y, "the guest starts in the south");
    harness
}

fn set_window(harness: &mut Harness, size: Vec2) {
    let window = harness.window();
    let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
    window.resolution.set(size.x, size.y);
    harness.step(40);
}

/// The camera's target and distance.
fn view(harness: &mut Harness) -> (Vec2, f32) {
    let world = harness.app.world_mut();
    let camera = world.query::<&RtsCamera>().single(world);
    (camera.target, camera.distance)
}

/// Points the camera at `target` as a player does, without a zoom, and lets it settle.
fn scroll_to(harness: &mut Harness, target: Vec2) {
    let world = harness.app.world_mut();
    world.query::<&mut RtsCamera>().single_mut(world).target = target;
    harness.step(40);
}

fn press(harness: &mut Harness, key: KeyCode) {
    harness.tap_key(key);
    harness.step(40);
}

/// Whether unit `id` stands in the part of the window that the panels leave free.
fn is_seen(harness: &mut Harness, id: EntityId) -> bool {
    let place = harness.world().entities[&id].position;
    let height = harness.world().map.terrain_altitude_scalar(place);
    let ground = Vec3::new(place.x.to_f32(), height.to_f32(), place.y.to_f32());
    let world = harness.app.world_mut();
    let (camera, at) = world
        .query_filtered::<(&Camera, &GlobalTransform), With<RtsCamera>>()
        .single(world);
    let place = world_to_window(camera, at, ground);
    let free = world.resource::<UiGeometry>().world.unwrap();
    place.is_some_and(|at| free.contains(egui::pos2(at.x, at.y)))
}

/// Asserts that the hall, the workers' starts and the whole field of the guest are in view.
fn assert_base_shown(harness: &mut Harness) {
    let free = harness.app.world().resource::<UiGeometry>().world.unwrap();
    for (name, rect) in opening_sights(harness, GUEST) {
        assert!(free.contains_rect(rect), "{name} {rect:?}, free {free:?}");
    }
}

/// Gives the guest a second hall at a field in the middle of the map, far from both starts.
fn second_hall(harness: &mut Harness) -> EntityId {
    let halls = [HOST, GUEST].map(|player| first(harness, player, true));
    let world = harness.world();
    let places = halls.map(|id| world.entities[&id].position);
    let away = |at: SimVec2| places.map(|hall| hall.distance(at)).into_iter().min();
    let nodes = world.map.resources().iter();
    let node = nodes
        .filter(|node| node.kind == ResourceKind::Mineral)
        .max_by_key(|node| away(node.pos))
        .expect("a field");
    let (x, y) = node.cell;
    let kind = world.entities[&halls[1]].unit_type_id;
    let id = (5..12)
        .flat_map(|off| [(x + off, y), (x - off, y), (x, y + off), (x, y - off)])
        .find_map(|(x, y)| {
            let world = harness.world_mut();
            world.spawn_structure(kind, GUEST, x, y).ok()
        })
        .expect("room beside the field");
    run_ticks(harness, 2);
    id
}

/// The key frames the base as the opening does, keeps the zoom and the selection, and ends the
/// opening's framing: a window that then changes its size leaves the view where it is.
#[test]
fn the_base_key_shows_a_southern_base_clear_of_the_panel() {
    let mut harness = southern_battle();
    let hall = first(&harness, GUEST, true);
    let worker = first(&harness, GUEST, false);
    harness.select(worker);
    // From the opening itself, and from far away.
    for from in [None, Some(Vec2::splat(20.0))] {
        if let Some(from) = from {
            scroll_to(&mut harness, from);
            assert!(!is_seen(&mut harness, hall));
        }
        let distance = view(&mut harness).1;
        press(&mut harness, BASE_KEY);
        assert_base_shown(&mut harness);
        assert!((view(&mut harness).1 - distance).abs() < f32::EPSILON);
        assert_eq!(harness.selection().ids(), [worker]);
        let shown = view(&mut harness);
        set_window(&mut harness, SMALL_WINDOW);
        assert_eq!(view(&mut harness), shown);
        set_window(&mut harness, WINDOWS[0]);
    }
}

#[test]
fn the_base_key_goes_from_hall_to_hall_and_round_again() {
    let mut harness = southern_battle();
    let old = first(&harness, GUEST, true);
    let new = second_hall(&mut harness);
    // The first hall is in view, so the second one is next.
    for expected in [new, old, new] {
        press(&mut harness, BASE_KEY);
        for hall in [old, new] {
            assert_eq!(is_seen(&mut harness, hall), hall == expected);
        }
    }
    // With none in view the nearest one is first.
    let base = harness.simulated_position(old);
    let enemy = harness.simulated_position(first(&harness, HOST, true));
    for (near, expected) in [(base.lerp(enemy, 0.2), old), (enemy, new)] {
        scroll_to(&mut harness, near);
        assert!(!is_seen(&mut harness, old) && !is_seen(&mut harness, new));
        press(&mut harness, BASE_KEY);
        assert!(is_seen(&mut harness, expected));
    }
    // So near that a hall and its field do not fit, the presses still take turns.
    let world = harness.app.world_mut();
    world.query::<&mut RtsCamera>().single_mut(world).distance = 4.0;
    let targets = [(); 4].map(|()| {
        press(&mut harness, BASE_KEY);
        view(&mut harness).0
    });
    assert_eq!((targets[0], targets[1]), (targets[2], targets[3]));
    assert!(targets[0].distance(targets[1]) > 10.0);
}

/// An unfinished hall is none, and without one nothing happens.
#[test]
fn without_a_hall_the_base_key_does_nothing() {
    let mut harness = southern_battle();
    let hall = first(&harness, GUEST, true);
    let unfinished = harness.world_mut().entities.get_mut(&hall).unwrap();
    unfinished.is_completed = false;
    scroll_to(&mut harness, Vec2::splat(20.0));
    let before = view(&mut harness);
    press(&mut harness, BASE_KEY);
    assert_eq!(view(&mut harness), before);
}

/// Nodes the player has seen run dry are no part of the field; those that ran dry unseen are.
#[test]
fn the_base_key_leaves_out_what_the_player_saw_run_dry() {
    let mut harness = southern_battle();
    let hall = first(&harness, GUEST, true);
    let place = harness.simulated_position(hall);
    let empty = |harness: &mut Harness| {
        for node in harness.world_mut().map.resources_mut() {
            node.remaining = 0;
        }
    };
    press(&mut harness, BASE_KEY);
    let whole = view(&mut harness).0;
    empty(&mut harness);
    press(&mut harness, BASE_KEY);
    assert_eq!(view(&mut harness).0, whole, "not seen yet");
    run_ticks(&mut harness, 2);
    press(&mut harness, BASE_KEY);
    let bare = view(&mut harness).0;
    assert!(
        bare.distance(place) < whole.distance(place),
        "{bare} {whole}"
    );
    assert!(is_seen(&mut harness, hall));
}

/// What a text field in the window holds.
#[derive(Resource)]
struct Typed(String);

fn draw_field(mut contexts: EguiContexts<'_, '_>, mut typed: ResMut<'_, Typed>) {
    egui::Window::new("field").show(contexts.ctx_mut(), |ui| {
        ui.text_edit_singleline(&mut typed.0).request_focus();
    });
}

/// Backspace belongs to a text field that has the keyboard, and to the match menu.
#[test]
fn while_typing_or_in_the_menu_the_base_key_moves_nothing() {
    let mut harness = southern_battle();
    scroll_to(&mut harness, Vec2::splat(20.0));
    let before = view(&mut harness);
    harness
        .app
        .world_mut()
        .resource_mut::<SkirmishSetup>()
        .menu_open = true;
    press(&mut harness, BASE_KEY);
    assert_eq!(view(&mut harness), before, "the menu is open");
    harness
        .app
        .world_mut()
        .resource_mut::<SkirmishSetup>()
        .menu_open = false;

    harness.app.insert_resource(Typed("base".to_owned()));
    harness.app.add_systems(Update, draw_field);
    harness.step(3);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        harness.queue_typed(BASE_KEY, Key::Backspace, state);
        harness.step(2);
    }
    assert_eq!(harness.app.world().resource::<Typed>().0, "bas");
    assert_eq!(view(&mut harness), before, "a letter was deleted");
}

/// An idle worker at the field is shown with the whole base, one elsewhere in the middle.
#[test]
fn the_idle_worker_key_shows_a_southern_field_with_its_worker() {
    let mut harness = southern_battle();
    let worker = first(&harness, GUEST, false);
    scroll_to(&mut harness, Vec2::splat(20.0));
    press(&mut harness, IDLE_WORKER_KEY);
    assert_eq!(harness.selection().ids(), [worker]);
    assert!(is_seen(&mut harness, worker));
    assert_base_shown(&mut harness);

    let away = Vec2::splat(32.0);
    harness
        .world_mut()
        .entities
        .get_mut(&worker)
        .unwrap()
        .position = sim_position(away);
    run_ticks(&mut harness, 2);
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();
    press(&mut harness, IDLE_WORKER_KEY);
    assert_eq!(harness.selection().ids(), [worker]);
    assert!(view(&mut harness).0.distance(away) < 1.0);
}
