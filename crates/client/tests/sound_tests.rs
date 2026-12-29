//! The game's sounds as a player gets them, up to the commands for the device.
//!
//! Boots the production client on the shipped skirmish with a sound for every effect of the shipped
//! vocabulary, whose clips are written here, and reads what the mixer would be told. What the choice and
//! the mixer do with it is tested in `client::sound`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::path::Path;
use std::sync::mpsc::{sync_channel, Receiver};

use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::HudGeometry;
use client::battle_pipeline::session::BattleSession;
use client::battle_presentation::{BattlePresentation, PlayerPresentation};
use client::effects::catalog::EffectCatalog;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::skirmish::settings::{PlayerStart, SettingsFile};
use client::sound::catalog::Sounds;
use client::sound::mixer::Command;
use client::sound::volume::SoundVolume;
use client::ClientMode;
use sim_types::PlayerId;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, sim_position, Harness, LOCAL_PLAYER};

const ENEMY: PlayerId = PlayerId(1);

/// A slot the skirmish does not seat, for a fight the viewer takes no part in.
const THIRD_PARTY: PlayerId = PlayerId(2);

/// A soldier with a weapon.
const SOLDIER: &str = "pulse_bot";

/// A tenth of a second of a steady level as a mono WAV file of 16 bits.
fn clip() -> Vec<u8> {
    let (rate, data) = (48_000_u32, 9_600_u32);
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(rate.to_le_bytes());
    bytes.extend((2 * rate).to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend(data.to_le_bytes());
    bytes.extend([0, 0x20].repeat(4_800));
    bytes
}

/// Sounds for every effect of the shipped vocabulary.
fn sounds() -> Sounds {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("catalog")).unwrap();
    std::fs::create_dir(root.path().join("audio")).unwrap();
    std::fs::write(root.path().join("audio/a.wav"), clip()).unwrap();
    let effects = EffectCatalog::load(&assets().join("catalog/effects.ron"), &assets()).unwrap();
    let mut entries = String::new();
    for effect in &effects.effects {
        let name = &effect.name;
        let numbers = "gain: 1.0, repeat: 0.0, at_once: 4";
        writeln!(entries, r#"(name: "{name}", files: ["a.wav"], {numbers}),"#).unwrap();
    }
    let catalog = format!("(format_version: 1, voices: 32, sounds: [{entries}])");
    std::fs::write(root.path().join("catalog/sounds.ron"), catalog).unwrap();
    Sounds::load(root.path()).unwrap()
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
