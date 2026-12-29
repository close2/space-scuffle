//! What a player typed and chose, from one client to the next, through the real client plugin.
//!
//! # Responsibility
//! Proves that values that were used are the next client's defaults, that a look or haze named for one run
//! is not kept, that settings of another build leave the setup screen as on a fresh installation,
//! and that a client which is given no file touches none, not even the player's own.
//!
//! The file itself, and what is wrong with it, has unit tests in `src/skirmish/settings.rs`.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::Command;

use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::HudGeometry;
use client::bubble_look::BubbleLook;
use client::net_match::trial::NetTrial;
use client::skirmish::network::entry::Entry;
use client::skirmish::network::{NetScreens, Pane};
use client::skirmish::screen::SetupGeometry;
use client::skirmish::settings::{PlayerStart, Remembered, SettingsFile};
use client::skirmish::{Choices, SetupPhase, SkirmishSetup};
use client::unit_haze::UnitHaze;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness};

/// The variables that lead to the player's settings, on any system.
const FOLDER_VARIABLES: [&str; 3] = ["XDG_CONFIG_HOME", "APPDATA", "HOME"];

/// Boots the client as `--play` does, with the settings in `folder`.
fn boot(folder: &Path, look: Option<BubbleLook>, haze: Option<UnitHaze>) -> Harness {
    let start = PlayerStart {
        look,
        haze,
        file: Some(SettingsFile::within(folder)),
        tickets: None,
        sound: false,
    };
    Harness::boot_setup_with(&assets(), |app| start.apply(app))
}

fn choices(harness: &Harness) -> &Choices {
    &harness.app.world().resource::<SkirmishSetup>().choices
}

fn entry(harness: &Harness) -> &Entry {
    &harness.app.world().resource::<NetScreens>().entry
}

fn look(harness: &Harness) -> BubbleLook {
    *harness.app.world().resource::<BubbleLook>()
}

fn haze(harness: &Harness) -> UnitHaze {
    *harness.app.world().resource::<UnitHaze>()
}

fn press(harness: &mut Harness, control: Option<egui::Rect>) {
    let center = control.expect("the control must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
}

fn last(rows: &[egui::Rect]) -> Option<egui::Rect> {
    assert!(rows.len() > 1, "there must be a choice");
    rows.last().copied()
}

/// Picks the last of everything and starts the match.
fn start_with_the_last_of_everything(harness: &mut Harness) {
    let rows: [fn(&SetupGeometry) -> &Vec<egui::Rect>; 4] =
        [|g| &g.own, |g| &g.opponent, |g| &g.levels, |g| &g.maps];
    for rows in rows {
        let row = last(rows(harness.app.world().resource::<SetupGeometry>()));
        press(harness, row);
    }
    let button = harness.app.world().resource::<SetupGeometry>().start;
    press(harness, button);
    harness.step(1);
    harness.finish_loading();
    harness.step(2);
    let setup = harness.app.world().resource::<SkirmishSetup>();
    assert_eq!(setup.phase(), SetupPhase::Closed, "{:?}", setup.notice);
}

/// Chooses a bubble look in the match menu.
fn wear(harness: &mut Harness, look: BubbleLook) {
    let button = harness.app.world().resource::<HudGeometry>().menu;
    press(harness, button);
    harness.step(2);
    let index = BubbleLook::ALL.iter().position(|&other| other == look);
    let looks = harness.app.world().resource::<HudGeometry>().menu_looks;
    press(harness, looks[index.unwrap()]);
    harness.step(2);
}

/// Chooses a haze in the match menu, which is open.
fn trail(harness: &mut Harness, haze: UnitHaze) {
    let index = UnitHaze::ALL.iter().position(|&other| other == haze);
    let choices = harness.app.world().resource::<HudGeometry>().menu_haze;
    press(harness, choices[index.unwrap()]);
    harness.step(2);
}

#[test]
fn what_was_used_is_there_at_the_next_start_and_a_look_for_one_run_is_not() {
    let folder = tempfile::tempdir().unwrap();
    let file = SettingsFile::within(folder.path());

    let mut first = boot(folder.path(), Some(BubbleLook::Clear), Some(UnitHaze::Dust));
    assert_eq!(look(&first), BubbleLook::Clear);
    assert_eq!(haze(&first), UnitHaze::Dust);
    assert!(!file.path().exists(), "nothing was used yet");
    let fresh = choices(&first).clone();
    start_with_the_last_of_everything(&mut first);
    let picked = choices(&first).clone();
    assert_ne!(picked, fresh);
    assert_eq!(file.load().bubble_look, None, "the look was not chosen");
    assert_eq!(file.load().unit_haze, None, "nor was the haze");
    assert_eq!(file.load().name, None);
    assert_eq!(file.load().page.as_deref(), Some("computer"));
    wear(&mut first, BubbleLook::Tinted);
    assert_eq!(file.load().bubble_look.as_deref(), Some("tinted"));
    assert_eq!(file.load().unit_haze, None);
    trail(&mut first, UnitHaze::Coloured);
    assert_eq!(file.load().unit_haze.as_deref(), Some("coloured"));
    assert_eq!(file.load().bubble_look.as_deref(), Some("tinted"));
    drop(first);

    let mut second = boot(folder.path(), None, None);
    assert_eq!(haze(&second), UnitHaze::Coloured);
    assert_eq!(choices(&second), &picked);
    assert_eq!(look(&second), BubbleLook::Tinted);
    assert_eq!(entry(&second), &Entry::default());
    // Hosted and joined on this machine alone, whatever is typed.
    second.app.insert_resource(NetTrial {
        host_address: Some("127.0.0.1:0".parse().unwrap()),
        ..NetTrial::default()
    });
    let typed = |second: &mut Harness, name: &str, port: &str, address: &str| {
        let world = second.app.world_mut();
        let entry = &mut world.resource_mut::<NetScreens>().into_inner().entry;
        entry.name = name.into();
        entry.port = port.into();
        entry.address = address.into();
        second.step(2);
    };
    typed(&mut second, "Ann ", "7301", "127.0.0.1:9");
    assert_eq!(file.load().name, None, "typing alone writes nothing");
    second
        .app
        .world_mut()
        .resource_scope(|world: &mut World, mut net: Mut<'_, NetScreens>| {
            let setup = world.resource::<SkirmishSetup>();
            net.host(&setup.choices, &setup.content).unwrap();
        });
    second.step(1);
    let hosted = file.load();
    assert_eq!(hosted.name.as_deref(), Some("Ann"));
    assert_eq!(hosted.port.as_deref(), Some("7301"));
    assert_eq!(hosted.page.as_deref(), Some("host"));
    assert_eq!(hosted.address, None, "nobody was joined");
    second.app.world_mut().resource_mut::<NetScreens>().leave();
    second.step(2);
    let own = choices(&second).clone();
    let mut net = second.app.world_mut().resource_mut::<NetScreens>();
    net.join(&own).unwrap();
    second.step(1);
    drop(second);

    // A look and a haze for this run win, and are gone in the next.
    let third = boot(folder.path(), Some(BubbleLook::Video), Some(UnitHaze::Off));
    assert_eq!(haze(&third), UnitHaze::Off);
    assert_eq!(look(&third), BubbleLook::Video);
    let pane = third.app.world().resource::<NetScreens>().pane;
    assert_eq!(pane, Pane::Join, "the page used last");
    let typed = entry(&third);
    let typed = [&typed.name, &typed.port, &typed.address];
    assert_eq!(typed, ["Ann", "7301", "127.0.0.1:9"]);
    assert_eq!(choices(&third), &picked);
    drop(third);
    assert_eq!(file.load().unit_haze.as_deref(), Some("coloured"));
    assert_eq!(file.load().bubble_look.as_deref(), Some("tinted"));
}

#[test]
fn settings_of_another_build_leave_the_screen_as_on_a_fresh_installation() {
    let fresh = Harness::boot_setup(&assets());
    let folder = tempfile::tempdir().unwrap();
    let gone = || Some("gone".to_owned());
    let settings = Remembered {
        faction: gone(),
        opponent: gone(),
        strength: gone(),
        map: Some("../gone.ron".into()),
        unit_haze: gone(),
        ..Remembered::default()
    };
    let file = SettingsFile::within(folder.path());
    file.remember(settings.clone()).unwrap();
    let harness = boot(folder.path(), None, None);
    assert_eq!(haze(&harness), UnitHaze::Off);
    let setup = harness.app.world().resource::<SkirmishSetup>();
    assert_eq!(setup.phase(), SetupPhase::Open);
    assert_eq!(setup.notice, None);
    assert_eq!(choices(&harness), choices(&fresh));
    let kept = Remembered {
        unit_haze: None,
        ..settings
    };
    assert_eq!(file.load(), kept, "nothing was used, so nothing written");
}

/// Plays in a process whose environment leads to a settings file of a player, and finds the file
/// as it was: neither the tests nor the tools built on the same plugin are given one.
#[test]
fn a_client_without_a_file_leaves_the_players_alone() {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--ignored", "--exact", "plays_beside_the_players_file"]);
    for variable in FOLDER_VARIABLES {
        child.env(variable, home.path());
    }
    let status = child.status().unwrap();
    assert!(status.success(), "{status}");
}

#[test]
#[ignore = "launched by the test above with a player's folder of its own"]
fn plays_beside_the_players_file() {
    let home = std::env::var_os("XDG_CONFIG_HOME").expect("the folder of the test above");
    let file = SettingsFile::of_player().unwrap();
    assert!(file.path().starts_with(&home), "{file:?}");
    let settings = Remembered {
        name: Some("Ann".into()),
        bubble_look: Some("video".into()),
        ..Remembered::default()
    };
    file.remember(settings.clone()).unwrap();
    let before = std::fs::metadata(file.path()).unwrap().modified().unwrap();

    let mut harness = Harness::boot_setup(&assets());
    assert_eq!(entry(&harness), &Entry::default());
    assert_eq!(look(&harness), BubbleLook::default());
    start_with_the_last_of_everything(&mut harness);
    wear(&mut harness, BubbleLook::Clear);
    drop(harness);

    assert_eq!(file.load(), settings);
    let after = std::fs::metadata(file.path()).unwrap().modified().unwrap();
    assert_eq!(after, before);
}
