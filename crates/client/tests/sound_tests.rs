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
use client::sound::catalog::{Sound, Sounds};
use client::sound::clip::Clip;
use client::sound::mixer::Command;
use client::sound::volume::SoundVolume;
use client::ClientMode;
use sim_core::SimWorld;
use sim_types::{
    EntityId, ModeDirection, PlayerId, PlayerSlot, ResourceNodeId, SimScalar, UnitOrder, UnitTypeId,
};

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
    let gun = r#"unit: "railgun_crawler", mode: Some("siege_mode"), effect: "cannon_tracer""#;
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

/// How loud `sound` arrives in the middle of the view, in dB: its loudest quarter of a second, without the
/// rumble below 500 Hz, which carries most of a shot's level and little of what the ear makes of it.
fn arrives_with(sound: &Sound, clip: &Clip) -> f64 {
    let rate = f64::from(clip.rate());
    let keeps = 1.0 / (1.0 + std::f64::consts::TAU * 500.0 / rate);
    let (mut before, mut high) = (0.0, 0.0);
    let mut power = Vec::new();
    for [left, right] in (0..).map_while(|index| clip.frame(index)) {
        let level = f64::from(sound.gain * f32::midpoint(left, right));
        high = keeps * (high + level - before);
        before = level;
        power.push(high * high);
    }
    let window = clip.rate() as usize / 4;
    power.resize(power.len().max(window), 0.0);
    let loudest = power.windows(window).step_by(100);
    let loudest = loudest
        .map(|part| part.iter().sum::<f64>())
        .fold(0.0, f64::max);
    10.0 * (loudest / (rate / 4.0)).log10()
}

/// The clips and gains of the shipped catalog: in a fight the player must hear that units die.
#[test]
fn a_death_stands_out_among_the_shots_and_alone_stays_below_the_limit() {
    let sounds = Sounds::load(&assets()).unwrap();
    let named = |name| sounds.sound(sounds.id(name).unwrap());
    let death = named("glass_shatter");
    let levels = death.clips.iter().map(|clip| arrives_with(death, clip));
    let quietest = levels.fold(f64::INFINITY, f64::min);
    let shots = [
        "gauss_tracer",
        "railgun_siege",
        "plasma_bolt",
        "acid_spit",
        "claw_rake",
        "rocket_hit",
    ];
    for name in shots {
        let shot = named(name);
        for clip in &shot.clips {
            let above = quietest - arrives_with(shot, clip);
            assert!(above > 2.0, "{name}: a death is {above:.1} dB louder");
        }
    }
    // The mixer presses together what is above 0.8; the middle of the view gives each ear 0.71.
    for clip in &death.clips {
        let samples = (0..).map_while(|index| clip.frame(index)).flatten();
        let peak = samples.fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak * death.gain * std::f32::consts::FRAC_1_SQRT_2 < 0.8);
    }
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

/// A worker of the player's.
fn worker_of(world: &SimWorld) -> EntityId {
    let mut units = world.entities.values();
    let gathers = |unit: &&sim_core::entity::Entity| {
        let archetype = world.catalog.get(unit.unit_type_id).unwrap();
        unit.owner == LOCAL_PLAYER && archetype.capabilities.harvester.is_some()
    };
    units.find(gathers).expect("a worker").id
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
        worker_of(self.harness.world())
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

/// What the tests of the world can hear; [`LOOPS`] are loops.
const WORLD: &[&str] = &[
    "build_start_automaton_directorate",
    "build_start_cosmic_enclave",
    "building_destroyed_automaton_directorate",
    "building_destroyed_sylvan_swarm",
    "building_destroyed_nocturne_coven",
    "building_burns",
    "egg_hatch",
    "gather_minerals",
    "deliver_cargo",
    "engineer_repair",
    "heal_beam",
    "inject_larva",
    "singularity_cannon",
    "interceptor_launch",
    "brood_launch",
    "acid_spit",
    "glass_shatter",
    "burrow_trail",
    "select_building_automaton_directorate",
    "units/pulse_bot/select",
];

/// A start whose player has the Swarm.
const SWARM_SCENARIO: &str = "scenarios/swarm_skirmish.ron";

const LOOPS: &[&str] = &[
    "building_burns",
    "engineer_repair",
    "heal_beam",
    "burrow_trail",
];

/// A client that has a sound for each of [`WORLD`], and what the shipped catalog gives single units.
struct World {
    harness: Harness,
    commands: Receiver<Command>,
    playing: named_sounds::Playing<'static>,
}

impl World {
    fn boot(scenario: &str) -> Self {
        let shipped = std::fs::read_to_string(assets().join("catalog/sounds.ron")).unwrap();
        let own = &shipped[shipped.find("    shots: [").unwrap()..];
        let own = &own[..own.find("    ],\n    sounds: [").unwrap()];
        let sounds = named_sounds::sounds_and_own(WORLD, LOOPS, &format!("{own}]"));
        let (send, commands) = sync_channel(4_096);
        let mut harness =
            Harness::boot_root_with(&assets(), ClientMode::Skirmish, scenario, |app| {
                client::sound::install(app, sounds, send);
            });
        let base = harness.local_structure();
        harness.look_at_unit(base);
        let playing = named_sounds::Playing::default();
        Self {
            harness,
            commands,
            playing,
        }
    }

    fn skirmish() -> Self {
        Self::boot(SKIRMISH_SCENARIO)
    }

    fn type_of(&self, slug: &str) -> UnitTypeId {
        let id = self.harness.world().catalog.id_by_slug(slug);
        id.unwrap_or_else(|| panic!("no {slug}"))
    }

    /// Runs the battle for `frames` and returns what started.
    fn hear(&mut self, frames: usize) -> Vec<&'static str> {
        self.harness.resume();
        self.harness.step(frames);
        self.playing.listen(&self.commands, WORLD);
        std::mem::take(&mut self.playing.started)
    }

    /// Runs the battle until a sound called `name` starts, and returns what else did until then.
    fn until(&mut self, name: &str) -> Vec<&'static str> {
        let mut before = Vec::new();
        for _ in 0..3_000 {
            before.extend(self.hear(1));
            if before.contains(&name) {
                return before;
            }
        }
        panic!(
            "{name} must be heard, not {before:?}: {}",
            self.harness.status()
        );
    }

    /// Which loops sound after the battle went on for `frames`.
    fn loops(&mut self, frames: usize) -> Vec<&'static str> {
        self.hear(frames);
        self.playing.loops.iter().map(|&(_, name)| name).collect()
    }

    /// Spawns `slug` for `owner` on open ground `distance` units from the player's base.
    fn unit(&mut self, slug: &str, owner: PlayerId, distance: f32) -> EntityId {
        let base = self.harness.local_structure();
        let base = self.harness.simulated_position(base);
        let place = sim_position(self.harness.open_ground(base, distance));
        let unit_type = self.type_of(slug);
        let world = self.harness.world_mut();
        world
            .spawn_unit(unit_type, owner, place)
            .expect("open ground")
    }

    /// Raises `slug` for `owner` at the first free site near `place`.
    fn building_at(&mut self, slug: &str, owner: PlayerId, place: Vec2) -> EntityId {
        let structure = self.type_of(slug);
        let world = self.harness.world_mut();
        let (x, y) = world.map.world_to_cell(sim_position(place)).unwrap();
        let mut sites = (0..14_u32).flat_map(|dy| (0..14_u32).map(move |dx| (dx, dy)));
        let built = sites.find_map(|(dx, dy)| {
            let site = ((x + dx).checked_sub(7)?, (y + dy).checked_sub(7)?);
            world.spawn_structure(structure, owner, site.0, site.1).ok()
        });
        built.unwrap_or_else(|| panic!("a site for {slug}"))
    }

    fn building(&mut self, slug: &str, owner: PlayerId) -> EntityId {
        let base = self.harness.local_structure();
        let base = self.harness.simulated_position(base);
        self.building_at(slug, owner, base)
    }

    /// Gives `owner` the upgrade `slug` and the building it is made at.
    fn research(&mut self, slug: &str, owner: PlayerId) {
        let upgrades = &self.harness.world().upgrade_catalog;
        let lab = upgrades.get_by_slug(slug).unwrap().researched_at.clone();
        self.building(&lab, owner);
        let world = self.harness.world_mut();
        world.research_upgrade(owner, slug).unwrap();
    }

    fn entity(&mut self, id: EntityId) -> &mut sim_core::entity::Entity {
        self.harness.world_mut().entities.get_mut(&id).unwrap()
    }

    /// Leaves `part` of its life to `id`.
    fn hurt(&mut self, id: EntityId, part: f64) {
        let unit = self.entity(id);
        unit.hp = unit.max_hp * SimScalar::from_num(part);
    }

    fn order(&mut self, unit: EntityId, order: UnitOrder) {
        let mut session = self.harness.app.world_mut().resource_mut::<BattleSession>();
        let (world, queue) = session.world_and_commands();
        queue
            .submit_selection(world.unwrap(), LOCAL_PLAYER, &[unit], order, false)
            .expect("the order is admitted");
    }

    /// The index of the ability of `unit` called `name`.
    fn ability(&self, unit: EntityId, name: &str) -> u8 {
        let world = self.harness.world();
        let archetype = world.catalog.get(world.entities[&unit].unit_type_id);
        let mut abilities = archetype.unwrap().abilities.iter();
        let index = abilities.position(|ability| ability.name == name);
        u8::try_from(index.unwrap()).unwrap()
    }

    /// Orders `unit` to cast its ability called `name` at `target`.
    fn cast(&mut self, unit: EntityId, name: &str, target: EntityId) {
        let order = UnitOrder::CastAbility {
            ability_index: self.ability(unit, name),
            target_pos: None,
            target_entity: Some(target),
        };
        self.order(unit, order);
    }
}

#[test]
fn a_building_is_heard_when_it_is_begun_while_it_is_raised_and_when_it_falls() {
    let mut battle = World::skirmish();
    battle.hear(5);
    let worker = worker_of(battle.harness.world());
    let structure_type = battle.type_of(BUILDING);
    let world = battle.harness.world_mut();
    world
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .unwrap()
        .minerals = 10_000;
    let (cell_x, cell_y) = SITE;
    let build = UnitOrder::Build {
        structure_type,
        cell_x,
        cell_y,
    };
    let place = UVec2::from(SITE).as_vec2();
    battle.harness.look_at(place);
    battle.order(worker, build);
    battle.until("build_start_automaton_directorate");
    battle.until("engineer_repair");
    assert_eq!(battle.loops(60), ["engineer_repair"], "it goes on");
    battle.order(worker, UnitOrder::Stop);
    let more = battle.hear(60);
    assert!(
        !more.contains(&"build_start_automaton_directorate"),
        "{more:?}"
    );
    assert_eq!(battle.loops(1), NOTHING, "its builder left it");

    let mut foundations = battle.harness.world().entities.values();
    let laid = foundations.find(|unit| unit.construction.is_some());
    let laid = laid.expect("the foundation").id;
    battle.hurt(laid, 0.0);
    let fallen = battle.until("building_destroyed_automaton_directorate");
    assert!(!fallen.contains(&"glass_shatter"), "one death, one sound");
    // Whose clip is missing breaks as a unit does.
    let other = battle.building("psi_pylon_dome", ENEMY);
    battle.hear(5);
    battle.hurt(other, 0.0);
    battle.until("glass_shatter");
}

const NOTHING: [&str; 0] = [];

#[test]
fn a_building_burns_until_it_is_mended_lost_from_sight_or_destroyed() {
    let mut battle = World::skirmish();
    let base = battle.harness.local_structure();
    let at = battle.harness.simulated_position(base);
    assert_eq!(battle.loops(5), NOTHING);
    battle.hurt(base, 0.2);
    assert_eq!(battle.loops(10), ["building_burns"]);
    battle.harness.look_at(at + Vec2::splat(60.0));
    assert_eq!(battle.loops(1), NOTHING, "the player looks away");
    battle.harness.look_at(at);
    assert_eq!(battle.loops(1), ["building_burns"]);
    battle.hurt(base, 0.9);
    assert_eq!(battle.loops(10), NOTHING, "it is mended");
    let shed = battle.building(BUILDING, LOCAL_PLAYER);
    battle.hurt(shed, 0.2);
    assert_eq!(battle.loops(10), ["building_burns"]);
    battle.harness.pause();
    battle.harness.step(60);
    battle.playing.listen(&battle.commands, WORLD);
    assert!(battle.playing.loops.is_empty(), "the battle stands still");
    assert_eq!(battle.loops(10), ["building_burns"]);
    battle.hurt(shed, 0.0);
    assert_eq!(battle.loops(10), NOTHING, "it is destroyed");
}

#[test]
fn nothing_of_the_world_is_heard_out_of_the_fog() {
    let mut battle = World::skirmish();
    let enemies = battle.harness.enemy_units();
    let place = battle.harness.simulated_position(enemies[0]);
    battle.harness.look_at(place);
    battle.hear(5);
    let burning = battle.building_at(BUILDING, ENEMY, place);
    battle.hurt(burning, 0.2);
    let falling = battle.building_at(BUILDING, ENEMY, place);
    battle.hear(10);
    battle.hurt(falling, 0.0);
    // Their workers mine all the while.
    assert_eq!(battle.hear(300), NOTHING, "the player may not know of it");
    // A scout sees it burn, and what it sees ends with the scout.
    let scout = battle.type_of(SOLDIER);
    let at = battle.harness.simulated_position(burning);
    let at = sim_position(battle.harness.open_ground(at, 4.0));
    let world = battle.harness.world_mut();
    let scout = world.spawn_unit(scout, LOCAL_PLAYER, at).unwrap();
    battle.entity(scout).max_hp = SimScalar::from_i32(100_000);
    battle.hurt(scout, 1.0);
    assert!(battle.loops(10).contains(&"building_burns"));
    battle.hurt(scout, 0.0);
    assert_eq!(battle.loops(40), NOTHING, "it is in the fog again");
}

#[test]
fn a_loop_ends_with_the_match() {
    let mut battle = World::skirmish();
    let base = battle.harness.local_structure();
    battle.hurt(base, 0.2);
    assert_eq!(battle.loops(10), ["building_burns"]);
    let world = battle.harness.world_mut();
    for unit in world.entities.values_mut() {
        if unit.owner == ENEMY {
            unit.hp = SimScalar::ZERO;
        }
    }
    battle.hear(20);
    assert!(battle.harness.world().match_state.result.is_over());
    assert_eq!(battle.loops(20), NOTHING);
}

#[test]
fn a_worker_is_heard_when_it_takes_minerals_and_when_it_delivers() {
    let mut battle = World::skirmish();
    battle.hear(5);
    let worker = worker_of(battle.harness.world());
    let target = ResourceNodeId(0);
    battle.order(worker, UnitOrder::Harvest { target });
    battle.until("gather_minerals");
    battle.until("deliver_cargo");
}

#[test]
fn a_buildings_answer_is_that_of_its_faction() {
    let mut battle = World::skirmish();
    battle.hear(5);
    battle.harness.pause();
    let base = battle.harness.local_structure();
    battle.harness.select(base);
    battle.harness.step(2);
    battle.playing.listen(&battle.commands, WORLD);
    let answers = ["select_building_automaton_directorate"];
    assert_eq!(battle.playing.started, answers);
}

#[test]
fn a_healer_is_heard_until_its_patient_is_whole() {
    let mut battle = World::skirmish();
    let patient = battle.unit(SOLDIER, LOCAL_PLAYER, 6.0);
    let healer = battle.unit("repair_shuttle", LOCAL_PLAYER, 6.0);
    battle.hear(10);
    battle.hurt(patient, 0.3);
    battle.cast(healer, "Heal", patient);
    battle.until("heal_beam");
    assert_eq!(battle.loops(10), ["heal_beam"]);
    battle.hurt(patient, 1.0);
    assert_eq!(battle.loops(30), NOTHING);
}

/// The other player is told of an enemy's cast, and hears it from its beginning too.
#[test]
fn a_great_gun_is_heard_from_the_moment_it_charges() {
    for owner in [LOCAL_PLAYER, ENEMY] {
        let mut battle = World::skirmish();
        battle.research("dreadnought_refit", owner);
        let ship = battle.unit("star_dreadnought", owner, 7.0);
        let target = match owner {
            LOCAL_PLAYER => battle.unit("bone_juggernaut", ENEMY, 9.0),
            _ => battle.harness.local_structure(),
        };
        battle.hear(10);
        if owner == LOCAL_PLAYER {
            battle.cast(ship, "Singularity Cannon", target);
        } else {
            let order = UnitOrder::CastAbility {
                ability_index: 0,
                target_pos: None,
                target_entity: Some(target),
            };
            battle.entity(ship).issue_order(order, false).unwrap();
        }
        battle.until("singularity_cannon");
        let session = battle.harness.app.world().resource::<BattleSession>();
        let missiles = &session.frames.current().spell_missiles;
        assert!(missiles.is_empty(), "it is still charging: {missiles:?}");
        assert!(!battle.hear(80).contains(&"singularity_cannon"), "once");
    }
}

#[test]
fn what_a_carrier_lets_go_and_what_a_matriarch_throws_has_a_sound_of_its_own() {
    for (slug, sound) in [
        ("mothership_carrier", "interceptor_launch"),
        ("spore_matriarch", "brood_launch"),
        ("dread_nosferatu", "brood_launch"),
    ] {
        let mut battle = World::skirmish();
        battle.unit(slug, LOCAL_PLAYER, 6.0);
        let target = battle.unit("bone_juggernaut", ENEMY, 11.0);
        battle.entity(target).max_hp = SimScalar::from_i32(100_000);
        battle.hurt(target, 1.0);
        let heard = battle.until(sound);
        assert!(!heard.contains(&"acid_spit"), "{slug}: {heard:?}");
    }
}

#[test]
fn a_swarm_is_heard_when_larvae_are_given_and_when_an_egg_opens() {
    let mut battle = World::boot(SWARM_SCENARIO);
    let base = battle.harness.local_structure();
    let queen = battle.unit("hive_matron", LOCAL_PLAYER, 5.0);
    battle.hear(5);
    battle.entity(queen).energy = SimScalar::from_i32(100);
    battle.cast(queen, "Inject Larva", base);
    battle.until("inject_larva");

    let purse = battle.harness.world_mut();
    let purse = purse.player_resources.get_mut(LOCAL_PLAYER).unwrap();
    purse.minerals = 10_000;
    let into = battle.type_of("nectar_worker");
    for _ in 0..2 {
        let larva = battle.harness.world_mut().spawn_larva(base);
        larva.expect("a hall").expect("a place for a larva");
    }
    // One egg is killed, which is no birth.
    for kill in [true, false] {
        battle.order(base, UnitOrder::Produce { unit_type: into });
        let egg = |battle: &World| {
            let mut units = battle.harness.world().entities.values();
            units.find(|unit| unit.is_morphing()).map(|unit| unit.id)
        };
        let laid = (0..200).find_map(|_| {
            battle.hear(1);
            egg(&battle)
        });
        let egg = laid.expect("an egg");
        if kill {
            battle.hurt(egg, 0.0);
            assert!(!battle.hear(30).contains(&"egg_hatch"), "it was killed");
        } else {
            battle.until("egg_hatch");
        }
    }
}

/// The trail of a buried unit is a chain of short effects, whose marks outlast the way.
#[test]
fn a_buried_unit_is_one_loop_for_as_long_as_it_moves() {
    let mut battle = World::boot(SWARM_SCENARIO);
    battle.research("burrow", LOCAL_PLAYER);
    let digger = battle.unit("mycelium_shaman", LOCAL_PLAYER, 5.0);
    let burrow = battle.ability(digger, "Burrow");
    let world = battle.harness.world_mut();
    assert!(world.switch_mode(digger, burrow, ModeDirection::Enter, None));
    assert_eq!(battle.loops(200), NOTHING, "it digs itself in");
    let from = battle.harness.simulated_position(digger);
    let to = battle.harness.open_ground(from, 9.0);
    let target = sim_position(to);
    battle.order(digger, UnitOrder::Move { target });
    battle.until("burrow_trail");
    let more = battle.hear(40);
    assert!(!more.contains(&"burrow_trail"), "one loop: {more:?}");
    assert_eq!(battle.loops(1), ["burrow_trail"]);
    battle.order(digger, UnitOrder::Stop);
    assert_eq!(battle.loops(40), NOTHING, "it stands");
}

/// While the past of a match is run again after a comeback, there is no world.
#[test]
fn a_loop_ends_when_the_world_is_taken_away() {
    let mut battle = World::skirmish();
    let base = battle.harness.local_structure();
    battle.hurt(base, 0.2);
    assert_eq!(battle.loops(10), ["building_burns"]);
    let app = battle.harness.app.world_mut();
    app.resource_mut::<BattleSession>().release_world();
    battle.harness.step(2);
    battle.playing.listen(&battle.commands, WORLD);
    assert!(battle.playing.loops.is_empty(), "nothing of it is shown");
}
