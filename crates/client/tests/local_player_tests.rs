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

use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::model::HudModel;
use client::battle_hud::result::{ResultScreen, ViewerResult};
use client::battle_hud::HudGeometry;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use client::battle_presentation::BattlePresentation;
use client::input_bindings::STOP_KEY;
use client::input_policy::UiGeometry;
use client::minimap::alerts::AlertLog;
use client::runtime_battle::{BattleDefinition, MapObject, SKIRMISH_SCENARIO};
use client::scene_controller::RenderEntityMap;
use client::skirmish::content::SkirmishContent;
use client::{ClientMode, LabState, RtsCamera};
use sim_types::{EntityId, PlayerId, ResourceKind, SimScalar, SimVec2};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness};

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
