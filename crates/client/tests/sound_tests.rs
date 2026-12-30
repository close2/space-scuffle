//! The game's sounds as a player gets them, up to the commands for the device.
//!
//! Boots the production client on the shipped skirmish with a sound for every effect of the shipped
//! vocabulary, whose clips are written here, and reads what the mixer would be told. What the choice and
//! the mixer do with it is tested in `client::sound`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::mpsc::{sync_channel, Receiver};

use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::card::CommandCard;
use client::battle_hud::HudGeometry;
use client::battle_pipeline::session::BattleSession;
use client::battle_presentation::{BattlePresentation, PlayerPresentation};
use client::effects::catalog::EffectCatalog;
use client::input_bindings::CANCEL_KEY;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::skirmish::screen::SetupGeometry;
use client::skirmish::settings::{PlayerStart, SettingsFile};
use client::sound::catalog::Sounds;
use client::sound::mixer::Command;
use client::sound::volume::SoundVolume;
use client::ClientMode;
use sim_core::SimWorld;
use sim_types::{EntityId, ModeDirection, PlayerId, PlayerSlot, ResourceNodeId, UnitOrder};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[path = "support/named_sounds.rs"]
mod named_sounds;

use battle_harness::{assets, sim_position, Harness, LOCAL_PLAYER};

const ENEMY: PlayerId = PlayerId(1);

/// A slot the skirmish does not seat, for a fight the viewer takes no part in.
const THIRD_PARTY: PlayerId = PlayerId(2);

/// A soldier with a weapon.
const SOLDIER: &str = "pulse_bot";

/// The sound that [`sounds`] gives the shots of the sieged gun.
const SIEGED: &str = "siege";

/// The names of [`sounds`]: every effect of the shipped vocabulary, and [`SIEGED`].
fn battle_names() -> Vec<String> {
    let effects = EffectCatalog::load(&assets().join("catalog/effects.ron"), &assets()).unwrap();
    let names = effects.effects.iter().map(|effect| effect.name.clone());
    names.chain([SIEGED.to_owned()]).collect()
}

/// Sounds for every effect of the shipped vocabulary, and the shipped exception for the siege gun.
fn sounds() -> Sounds {
    let names = battle_names();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let gun = r#"unit: "railgun_crawler", mode: "siege_mode", effect: "cannon_tracer""#;
    named_sounds::sounds_and_shots(&names, &format!(r#"({gun}, sound: "{SIEGED}")"#))
}

/// The shipped skirmish with sounds, and what the mixer is told.
fn skirmish() -> (Harness, Receiver<Command>) {
    let (send, commands) = sync_channel(4_096);
    let harness =
        Harness::boot_root_with(&assets(), ClientMode::Skirmish, SKIRMISH_SCENARIO, |app| {
            client::sound::install(app, sounds(), send);
        });
    (harness, commands)
}

/// Puts two soldiers that are enemies beside each other at `place`.
fn stage_fight(harness: &mut Harness, sides: [PlayerId; 2], place: Vec2) {
    let world = harness.world_mut();
    let soldier = world.catalog.id_by_slug(SOLDIER).unwrap();
    for (side, offset) in sides.into_iter().zip([-1.5, 1.5]) {
        let place = place + Vec2::X * offset;
        world
            .spawn_unit(soldier, side, sim_position(place))
            .expect("open ground");
    }
}

/// Makes [`THIRD_PARTY`] an owner the client can present, in the enemy's colour.
fn seat_the_third_party(harness: &mut Harness) {
    let world = harness.app.world_mut();
    let players = &mut world.resource_mut::<BattleSession>().metadata.players;
    let mut third = players[1].clone();
    third.owner = THIRD_PARTY;
    players.push(third.clone());
    let mut presentation = world.resource_mut::<BattlePresentation>();
    presentation.players.push(PlayerPresentation {
        owner: THIRD_PARTY,
        label: third.label,
        color: third.color,
        roster: Vec::new(),
        mobile: 0,
        armed: 0,
        overclock: 0,
    });
}

/// How many sounds start in the next `frames` frames of the running battle.
fn heard(harness: &mut Harness, commands: &Receiver<Command>, frames: usize) -> usize {
    commands.try_iter().for_each(drop);
    harness.resume();
    harness.step(frames);
    let starts = |command: &Command| matches!(command, Command::Start { .. });
    commands.try_iter().filter(starts).count()
}

#[test]
fn a_fight_is_heard_where_the_player_looks() {
    let (mut harness, commands) = skirmish();
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(told.first(), Some(Command::Volume(volume)) if (volume - 0.49).abs() < 1e-6),
        "{told:?}"
    );
    let army = harness.local_army();
    let home = harness.simulated_position(army[0]);
    harness.look_at(home);
    stage_fight(&mut harness, [LOCAL_PLAYER, ENEMY], home);
    let near = heard(&mut harness, &commands, 40);
    assert!(near > 0, "the fight must be heard");

    // The same kind of fight goes on, but the camera is elsewhere.
    harness.look_at(home + Vec2::splat(60.0));
    stage_fight(&mut harness, [LOCAL_PLAYER, ENEMY], home);
    let far = heard(&mut harness, &commands, 40);
    assert_eq!(far, 0, "nothing of a fight far outside the view is heard");
}

#[test]
fn a_siege_gun_sounds_otherwise_than_the_same_gun_driving() {
    let (mut harness, commands) = skirmish();
    let army = harness.local_army();
    let home = harness.simulated_position(army[0]);
    harness.look_at(home);
    let world = harness.world_mut();
    let gun = world.catalog.id_by_slug("railgun_crawler").unwrap();
    let gun = world
        .spawn_unit(gun, LOCAL_PLAYER, sim_position(home))
        .expect("open ground");
    // How often the clip of the sieged gun starts while enemies stand in its reach.
    let sieged_shots = |harness: &mut Harness| {
        for offset in [-3.0, 0.0, 3.0] {
            let place = home + Vec2::new(8.0, offset);
            let world = harness.world_mut();
            let soldier = world.catalog.id_by_slug(SOLDIER).unwrap();
            let place = sim_position(place);
            world
                .spawn_unit(soldier, ENEMY, place)
                .expect("open ground");
        }
        commands.try_iter().for_each(drop);
        harness.resume();
        harness.step(120);
        let names = battle_names();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let started = named_sounds::started(&commands, &names);
        started.iter().filter(|&&name| name == SIEGED).count()
    };
    assert_eq!(sieged_shots(&mut harness), 0, "it drives");
    let world = harness.world_mut();
    assert!(world.switch_mode(gun, 0, ModeDirection::Enter, None));
    let settled = (0..40).any(|_| {
        harness.step(10);
        let gun = &harness.world().entities[&gun];
        gun.active_mode.is_some() && gun.channeling_remaining_ticks == 0
    });
    assert!(settled, "it takes its stand");
    assert!(sieged_shots(&mut harness) > 0, "it is sieged");
}

#[test]
fn a_fight_in_the_fog_is_not_heard() {
    let (mut harness, commands) = skirmish();
    let mut theirs = harness.world().entities.values();
    let enemy = theirs.find(|unit| unit.owner == ENEMY && !unit.is_immobile);
    let enemy = enemy.expect("an enemy").id;
    seat_the_third_party(&mut harness);
    let place = harness.simulated_position(enemy);
    harness.look_at(place);
    stage_fight(&mut harness, [ENEMY, THIRD_PARTY], place);
    let before = harness.world().entities.len();
    let hidden = heard(&mut harness, &commands, 200);
    assert!(harness.world().entities.len() < before, "somebody must die");
    assert_eq!(hidden, 0, "the player may not know of it");
}

#[test]
fn the_volume_is_chosen_in_the_match_menu() {
    let (mut harness, commands) = skirmish();
    let press = |harness: &mut Harness, place: fn(&HudGeometry) -> Option<egui::Rect>| {
        let place = place(harness.app.world().resource::<HudGeometry>());
        let center = place.expect("the control must be drawn").center();
        harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
        harness.step(2);
    };
    press(&mut harness, |hud| hud.menu);
    let hud = harness.app.world().resource::<HudGeometry>();
    let window = hud.menu_window.expect("the menu is open");
    assert!(
        window.top() >= 0.0 && window.bottom() <= 720.0,
        "the menu must fit the window: {window:?}"
    );
    commands.try_iter().for_each(drop);
    press(&mut harness, |hud| hud.menu_volumes[0]);
    let chosen = *harness.app.world().resource::<SoundVolume>();
    assert_eq!(chosen, SoundVolume::Off);
    let told: Vec<_> = commands.try_iter().collect();
    assert!(
        matches!(told[..], [Command::Volume(volume)] if volume == 0.0),
        "{told:?}"
    );
}

/// Boots the setup screen with sounds and the settings in `folder`.
fn boot_setup(folder: &Path) -> Harness {
    Harness::boot_setup_with(&assets(), |app| {
        let (send, _) = sync_channel(1);
        client::sound::install(app, sounds(), send);
        let start = PlayerStart {
            file: Some(SettingsFile::within(folder)),
            ..PlayerStart::default()
        };
        start.apply(app);
    })
}

#[test]
fn the_volume_is_there_at_the_next_start() {
    let folder = tempfile::tempdir().unwrap();
    let mut first = boot_setup(folder.path());
    let volume = |harness: &Harness| *harness.app.world().resource::<SoundVolume>();
    assert_eq!(volume(&first), SoundVolume::High);
    first.app.insert_resource(SoundVolume::Low);
    first.step(1);
    drop(first);
    assert_eq!(volume(&boot_setup(folder.path())), SoundVolume::Low);
}

/// What the tests of the interface can hear.
const NAMES: &[&str] = &[
    "ui_click",
    "ui_back",
    "ui_refusal",
    "ui_order_move",
    "ui_order_attack",
    "ui_group",
    "ui_place",
    "ui_ping",
    "alert_unit_attack",
    "alert_base_attack",
    "alert_supply",
    "alert_complete",
    "alert_research",
    "alert_unit_ready",
    "alert_trouble",
    "alert_depleted",
    "match_start",
    "match_defeat",
    "units/pulse_bot/select",
    "units/pulse_bot/order",
];

const SELECT: &str = "units/pulse_bot/select";
const ORDER: &str = "units/pulse_bot/order";

/// A client that has a sound for each of [`NAMES`] and none for the battle.
struct Listening {
    harness: Harness,
    commands: Receiver<Command>,
}

impl Listening {
    fn skirmish() -> Self {
        let (send, commands) = sync_channel(4_096);
        let harness =
            Harness::boot_root_with(&assets(), ClientMode::Skirmish, SKIRMISH_SCENARIO, |app| {
                client::sound::install(app, named_sounds::sounds(NAMES), send);
            });
        Self { harness, commands }
    }

    /// Lets every sound end, and returns what started since this was last asked.
    fn heard(&mut self) -> Vec<&'static str> {
        self.harness.step(10);
        named_sounds::started(&self.commands, NAMES)
    }

    fn press(&mut self, place: fn(&HudGeometry) -> Option<egui::Rect>) {
        let place = place(self.harness.app.world().resource::<HudGeometry>());
        let center = place.expect("the control must be drawn").center();
        self.harness
            .click(MouseButton::Left, Vec2::new(center.x, center.y));
    }

    /// A soldier of `owner` on open ground `distance` units from the player's base.
    fn soldier(&mut self, owner: PlayerId, distance: f32) -> EntityId {
        let home = self.harness.local_structure();
        let home = self.harness.simulated_position(home);
        let place = self.harness.open_ground(home, distance);
        let world = self.harness.world_mut();
        let soldier = world.catalog.id_by_slug(SOLDIER).unwrap();
        let id = world
            .spawn_unit(soldier, owner, sim_position(place))
            .expect("open ground");
        self.harness.resume();
        self.harness.step(2);
        self.harness.pause();
        self.harness.look_at(place);
        self.harness.step(2);
        id
    }

    /// Gives `order` to `units` as the client's input does.
    fn order(&mut self, units: &[EntityId], order: UnitOrder) {
        let mut session = self.harness.app.world_mut().resource_mut::<BattleSession>();
        let (world, queue) = session.world_and_commands();
        let sent = queue.submit_selection(world.unwrap(), LOCAL_PLAYER, units, order, false);
        if let Err(error) = sent {
            queue.reject(&error);
        }
    }
}

impl Listening {
    /// Lets the battle run until `done`.
    fn run_until(&mut self, what: &str, done: impl Fn(&Harness) -> bool) {
        self.harness.resume();
        for _ in 0..1_500 {
            self.harness.step(1);
            if done(&self.harness) {
                return;
            }
        }
        panic!("{what} must come: {}", self.harness.status());
    }

    fn worker(&self) -> EntityId {
        let world = self.harness.world();
        let mut units = world.entities.values();
        let gathers = |unit: &&sim_core::entity::Entity| {
            let archetype = world.catalog.get(unit.unit_type_id).unwrap();
            unit.owner == LOCAL_PLAYER && archetype.capabilities.harvester.is_some()
        };
        units.find(gathers).expect("a worker").id
    }

    /// Orders a building on [`SITE`].
    fn build(&mut self) {
        let world = self.harness.world_mut();
        let purse = world.player_resources.get_mut(LOCAL_PLAYER).unwrap();
        purse.minerals = 10_000;
        let order = UnitOrder::Build {
            structure_type: world.catalog.id_by_slug(BUILDING).unwrap(),
            cell_x: SITE.0,
            cell_y: SITE.1,
        };
        self.order(&[self.worker()], order);
    }
}

/// A building a worker of the skirmish can found from the start, and open ground for it.
const BUILDING: &str = "assembly_bay_dome";
const SITE: (u32, u32) = (12, 2);

const UPGRADE: &str = "infantry_weapons_1";

#[test]
fn a_button_clicks_and_a_menu_that_closes_sounds_different() {
    let mut client = Listening::skirmish();
    client.heard();
    client.press(|hud| hud.menu);
    assert_eq!(client.heard(), ["ui_click"]);
    client.press(|hud| hud.menu_close);
    assert_eq!(client.heard(), ["ui_back"], "one press, one sound");
}

#[test]
fn a_button_of_the_start_screen_clicks() {
    let (send, commands) = sync_channel(64);
    let mut harness = Harness::boot_setup_with(&assets(), |app| {
        client::sound::install(app, named_sounds::sounds(NAMES), send);
    });
    let maps = &harness.app.world().resource::<SetupGeometry>().maps;
    let map = maps.first().expect("the maps are offered").center();
    harness.click(MouseButton::Left, Vec2::new(map.x, map.y));
    harness.step(2);
    assert_eq!(named_sounds::started(&commands, NAMES), ["ui_click"]);
}

#[test]
fn a_unit_answers_a_selection_and_an_order_one_answer_at_a_time() {
    let mut client = Listening::skirmish();
    let soldier = client.soldier(LOCAL_PLAYER, 9.0);
    client.heard();
    let place = client.harness.select(soldier);
    assert_eq!(client.heard(), [SELECT]);
    // The second click falls into the answer to the first.
    client.harness.click(MouseButton::Left, place);
    client.harness.click(MouseButton::Left, place);
    assert_eq!(client.heard(), [SELECT], "two clicks, one answer");

    let to = client.harness.near(soldier, Vec2::new(0.0, 4.0));
    let to = client.harness.ground_on_screen(to);
    client.harness.right_clicks_in_one_frame(&[to]);
    assert_eq!(sorted(client.heard()), ["ui_order_move", ORDER]);
    let target = sim_position(client.harness.near(soldier, Vec2::new(4.0, 0.0)));
    for _ in 0..3 {
        client.order(&[soldier], UnitOrder::AttackMove { target });
    }
    assert_eq!(sorted(client.heard()), ["ui_order_attack", ORDER]);
    client
        .harness
        .with_key_held(KeyCode::ControlLeft, |harness| {
            harness.tap_key(KeyCode::Digit1);
        });
    assert_eq!(client.heard(), ["ui_group"]);
    client.order(&[], UnitOrder::Stop);
    assert_eq!(client.heard(), ["ui_refusal"]);
}

fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_unstable();
    names
}

#[test]
fn an_enemy_unit_does_not_answer() {
    let mut client = Listening::skirmish();
    let enemy = client.soldier(ENEMY, 6.0);
    client.heard();
    client.harness.select(enemy);
    let selection = client.harness.selection();
    assert_eq!(selection.inspected(), Some(enemy));
    assert_eq!(client.heard(), [""; 0]);
}

#[test]
fn an_attack_is_told_as_often_as_the_minimap_tells_it_and_not_where_it_is_seen() {
    let mut client = Listening::skirmish();
    let base = client.harness.local_structure();
    let soldier = client.soldier(LOCAL_PLAYER, 9.0);
    client.heard();
    client.harness.damage(soldier, SOLDIER);
    assert_eq!(client.heard(), [""; 0], "the player looks at it");
    let mut client = Listening::skirmish();
    let soldier = client.soldier(LOCAL_PLAYER, 9.0);
    let away = client.harness.near(base, Vec2::splat(60.0));
    client.harness.look_at(away);
    client.heard();
    client.harness.damage(soldier, SOLDIER);
    client.harness.damage(soldier, SOLDIER);
    assert_eq!(client.heard(), ["alert_unit_attack"]);
    let mut client = Listening::skirmish();
    client.heard();
    client.harness.damage(base, SOLDIER);
    client.harness.damage(base, SOLDIER);
    let heard = client.heard();
    let alerts: Vec<_> = heard.iter().filter(|n| n.starts_with("alert")).collect();
    assert_eq!(alerts, [&"alert_base_attack"]);
}

#[test]
fn a_unit_is_ready_once_and_not_in_a_past_that_is_caught_up_with() {
    let mut client = Listening::skirmish();
    client.harness.resume();
    assert_eq!(
        client.heard(),
        ["match_start"],
        "whoever is there is no news"
    );
    client.soldier(LOCAL_PLAYER, 9.0);
    client.soldier(LOCAL_PLAYER, 12.0);
    assert_eq!(
        client.heard(),
        ["alert_unit_ready"],
        "no news twice at once"
    );
    client.harness.step(100);
    assert_eq!(client.heard(), [""; 0]);

    // The window was hidden while the next one came.
    let base = client.harness.local_structure();
    let place = client.harness.near(base, Vec2::ZERO);
    let place = client.harness.open_ground(place, 9.0);
    let world = client.harness.world_mut();
    let soldier = world.catalog.id_by_slug(SOLDIER).unwrap();
    world
        .spawn_unit(soldier, LOCAL_PLAYER, sim_position(place))
        .expect("open ground");
    client.harness.resume();
    client.harness.play_slowly(1_000, &[&[], &[]]);
    assert_eq!(client.heard(), [""; 0]);
}

#[test]
fn a_match_that_is_given_up_is_lost_once() {
    let mut client = Listening::skirmish();
    client.harness.resume();
    client.heard();
    let mut session = client
        .harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>();
    let (world, queue) = session.world_and_commands();
    queue
        .submit_surrender(world.unwrap(), LOCAL_PLAYER)
        .expect("the match runs");
    client.harness.step(20);
    assert_eq!(client.heard(), ["match_defeat"]);
}

#[test]
fn a_unit_that_is_taken_over_is_not_ready() {
    let mut client = Listening::skirmish();
    client.soldier(LOCAL_PLAYER, 9.0);
    let enemy = client.soldier(ENEMY, 6.0);
    client.harness.step(300);
    client.heard();
    // As a mind control leaves it.
    let taken = client.harness.world_mut().entities.get_mut(&enemy).unwrap();
    (taken.owner, taken.controlled_from) = (LOCAL_PLAYER, Some(ENEMY));
    client.harness.resume();
    assert!(!client.heard().contains(&"alert_unit_ready"));
}

#[test]
fn a_key_of_the_card_sounds_as_the_mouse_on_its_button() {
    let mut client = Listening::skirmish();
    let soldier = client.soldier(LOCAL_PLAYER, 9.0);
    client.harness.select(soldier);
    client.harness.step(2);
    let card = client.harness.app.world().resource::<CommandCard>();
    let places = card.slots.iter().chain(&card.fixed).enumerate();
    let slots = places.filter_map(|(place, slot)| Some((place, slot.as_ref()?)));
    let buttons: Vec<_> = slots
        .filter(|(_, slot)| slot.enabled)
        .map(|(place, slot)| (place, slot.key, slot.action.clone()))
        .collect();
    assert!(buttons.len() >= 3, "attack, stop and hold: {buttons:?}");
    for (place, key, action) in buttons {
        client.heard();
        client.harness.tap_key(key);
        let by_key = client.heard();
        client.harness.tap_key(CANCEL_KEY);
        client.heard();
        let hud = client.harness.app.world().resource::<HudGeometry>();
        let mut drawn = hud.card.iter().chain(&hud.card_fixed);
        let button = drawn.nth(place).copied().flatten();
        let center = button.expect("the button is drawn").center();
        let center = Vec2::new(center.x, center.y);
        client.harness.click(MouseButton::Left, center);
        let by_mouse = client.heard();
        assert_eq!(by_key, by_mouse, "{action:?}");
        let presses = by_key.iter().filter(|name| name.starts_with("ui_"));
        assert_eq!(presses.count(), 1, "{action:?}: {by_key:?}");
        client.harness.tap_key(CANCEL_KEY);
    }
}

#[test]
fn a_button_that_gives_an_order_is_heard_as_the_order_alone() {
    let mut client = Listening::skirmish();
    client.heard();
    let mut session = client
        .harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>();
    session.commands.note_press();
    let worker = client.worker();
    let target = sim_position(client.harness.near(worker, Vec2::new(0.0, 3.0)));
    client.order(&[worker], UnitOrder::Move { target });
    assert_eq!(client.heard(), ["ui_order_move"]);
}

/// The name of a sound, and what brings it about.
type News = (&'static str, fn(&mut Listening));

/// Every alert and answer that something in the battle has to bring about.
const NEWS: &[News] = &[
    ("ui_place", Listening::build),
    ("ui_ping", |client| {
        let hud = client.harness.app.world().resource::<HudGeometry>();
        let center = hud.minimap.expect("the minimap is drawn").center();
        client.harness.with_key_held(KeyCode::AltLeft, |harness| {
            harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
        });
    }),
    ("alert_supply", |client| {
        let base = client.harness.local_structure();
        let worker = client.worker();
        let world = client.harness.world_mut();
        let unit_type = world.entities[&worker].unit_type_id;
        let at = world.entities[&worker].position;
        let cost = world.catalog.get(unit_type).unwrap().supply_cost.halves();
        let free = |world: &SimWorld| {
            let purse = &world.player_resources[PlayerSlot::ALL[0]];
            purse.supply_max.halves() - purse.supply_used.halves()
        };
        while free(world) >= cost {
            world.spawn_unit(unit_type, LOCAL_PLAYER, at).unwrap();
        }
        client.order(&[base], UnitOrder::Produce { unit_type });
        client.harness.resume();
    }),
    ("alert_complete", |client| {
        client.build();
        let laid = |harness: &Harness| {
            let mut units = harness.world().entities.values();
            units
                .find(|unit| unit.construction.is_some())
                .map(|unit| unit.id)
        };
        client.run_until("the foundation", |harness| laid(harness).is_some());
        let laid = laid(&client.harness).unwrap();
        let laid = client.harness.world_mut().entities.get_mut(&laid).unwrap();
        laid.construction.as_mut().unwrap().remaining_ticks = 2;
        client.run_until("the building", |harness| {
            let mut units = harness.world().entities.values();
            !units.any(|unit| unit.construction.is_some())
        });
    }),
    ("alert_research", |client| {
        let world = client.harness.world_mut();
        let upgrade = world.upgrade_catalog.get_by_slug(UPGRADE).unwrap().clone();
        let lab = world.catalog.id_by_slug(&upgrade.researched_at).unwrap();
        world
            .spawn_structure(lab, LOCAL_PLAYER, SITE.0, SITE.1)
            .expect("a free site");
        client.harness.resume();
        client.harness.step(10);
        let world = client.harness.world_mut();
        world.research_upgrade(LOCAL_PLAYER, UPGRADE).unwrap();
    }),
    ("alert_trouble", |client| {
        client.build();
        client.harness.resume();
        client.harness.step(5);
        let world = client.harness.world_mut();
        let building = world.catalog.id_by_slug(BUILDING).unwrap();
        world
            .spawn_structure(building, LOCAL_PLAYER, SITE.0, SITE.1)
            .expect("a free site");
        client.harness.step(400);
    }),
    ("alert_depleted", |client| {
        let target = ResourceNodeId(0);
        client.order(&[client.worker()], UnitOrder::Harvest { target });
        client.harness.resume();
        client.harness.step(5);
        for node in client.harness.world_mut().map.resources_mut() {
            node.remaining = 0;
        }
        client.harness.step(400);
    }),
];

#[test]
fn every_alert_is_heard_for_what_it_is_about() {
    for &(name, bring_about) in NEWS {
        let mut client = Listening::skirmish();
        client.heard();
        bring_about(&mut client);
        let heard = client.heard();
        let told = heard.iter().filter(|heard| **heard == name);
        assert_eq!(told.count(), 1, "{name}: {heard:?}");
    }
}
