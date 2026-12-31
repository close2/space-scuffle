//! Two whole clients find each other over real UDP sockets of this machine and play, from the
//! setup screen on (plan `2026-12-22-lockstep-multiplayer` §6).
//!
//! # Responsibility
//! What only the wiring between the screens, the session and its socket can get wrong: who is
//! turned away and what each side reads then, what is loaded and started, and that every way out
//! closes the socket and tells the other side. The driver under delay and loss is tested in
//! `net_match_tests.rs`, the words of each case in `src/skirmish/network/`.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer. Every socket is
//! bound to the loopback address, on a port the operating system chooses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::{SocketAddr, UdpSocket};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::input::keyboard::Key;
use bevy::input::ButtonState;
use bevy::prelude::*;
use client::battle_hud::feed::BattleFeed;
use client::battle_hud::match_notices::MatchNotices;
use client::battle_hud::model::HudModel;
use client::battle_hud::result::{ResultScreen, ViewerResult};
use client::battle_hud::HudGeometry;
use client::battle_pipeline::session::BattleSession;
use client::battle_selection::BattleSelection;
use client::bubble_look::BubbleLook;
use client::camera::RtsCamera;
use client::command_log::MatchRecord;
use client::command_replay::{replay, Outcome};
use client::content_identity::{build_label, identity};
use client::net_match::farewells::Farewells;
use client::net_match::look_up::NameServer;
use client::net_match::trial::NetTrial;
use client::net_match::{NetMatch, RanTick};
use client::runtime_battle::loading::MatchLoad;
use client::runtime_battle::BattleDefinition;
use client::skirmish::loading_screen::LoadingGeometry;
use client::skirmish::network::draw::NetGeometry;
use client::skirmish::network::link::SessionLink;
use client::skirmish::network::parting::Parting;
use client::skirmish::network::ticket::TicketFolder;
use client::skirmish::network::view::Stand;
use client::skirmish::network::view::{
    NetButton, NetView, SAME_VERSION_NOTE, SURRENDER_WAITS_NOTE,
};
use client::skirmish::network::{NetScreens, Pane};
use client::skirmish::screen::SetupGeometry;
use client::skirmish::{Notice, SetupPhase, SkirmishSetup, Tone};
use lockstep::{
    EndReason, GuestConfig, HostConfig, Identity, Label, LastGuest, Lockstep, Phase, Refusal,
    RulesDigest, Seat, Slug, Step, UdpLink,
};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, UnitOrder,
};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, root_with_catalog_files, Harness};

/// The simulated time of one frame of the harness.
const FRAME: Duration = Duration::from_millis(40);

/// How long anything may take by the clock, loading included.
const LIMIT: Duration = Duration::from_secs(240);

/// Ticks a whole match runs before it is left.
const TICKS: usize = 500;

const LOCAL: &str = "127.0.0.1:0";

/// A client on its setup screen, whose host socket is a free port of the loopback address.
fn boot(root: &Path) -> Harness {
    let mut harness = Harness::boot_setup(root);
    harness.app.insert_resource(NetTrial {
        host_address: Some(LOCAL.parse().unwrap()),
        ..default()
    });
    harness
}

fn net(harness: &Harness) -> &NetScreens {
    harness.app.world().resource::<NetScreens>()
}

fn session(harness: &Harness) -> Option<&NetMatch> {
    harness.app.world().get_resource::<NetMatch>()
}

fn setup(harness: &Harness) -> &SkirmishSetup {
    harness.app.world().resource::<SkirmishSetup>()
}

fn failure(harness: &Harness) -> &str {
    setup(harness).notice.as_deref().unwrap_or_default()
}

fn address(harness: &Harness) -> Option<SocketAddr> {
    harness.app.world().resource::<SessionLink>().address()
}

/// Presses the button of the setup screen that hosts or joins as `name`.
fn ask(harness: &mut Harness, pane: Pane, name: &str, target: &str) {
    let mut screens = harness.app.world_mut().resource_mut::<NetScreens>();
    screens.pane = pane;
    screens.entry.name = name.into();
    screens.entry.address = target.into();
    harness.step(2);
    let start = harness.app.world().resource::<SetupGeometry>().start;
    let center = start.expect("the button must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
    assert_eq!(failure(harness), "");
    assert!(net(harness).is_on());
}

/// Presses `button` once it takes a press.
fn press(harness: &mut Harness, button: NetButton) {
    // The screen that is drawn already may be the one before.
    harness.step(1);
    until(&mut [harness], "a button to press", |all| {
        let geometry = all[0].app.world().resource::<NetGeometry>();
        geometry.ready && geometry.buttons[button as usize].is_some()
    });
    let place = harness.app.world().resource::<NetGeometry>().buttons[button as usize];
    let center = place.expect("the button must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
}

/// Runs both clients at the pace of the clock, because threads open, load and answer meanwhile,
/// until `done`.
fn until(clients: &mut [&mut Harness], what: &str, done: impl Fn(&[&mut Harness]) -> bool) {
    let begun = Instant::now();
    while !done(clients) {
        if begun.elapsed() >= LIMIT {
            let states = clients
                .iter()
                .map(|client| (net(client).view(), failure(client)));
            panic!("never: {what}: {:?}", states.collect::<Vec<_>>());
        }
        let frame = Instant::now();
        for client in &mut *clients {
            client.step(1);
        }
        std::thread::sleep(FRAME.saturating_sub(frame.elapsed()));
    }
}

/// Lets `host` wait for a guest, and returns where.
fn host(host: &mut Harness) -> SocketAddr {
    ask(host, Pane::Host, "Ada", "");
    until(&mut [host], "a socket", |all| address(all[0]).is_some());
    address(host).unwrap()
}

/// Lets `guest` ask at `target` until both players read of it.
fn question(host: &mut Harness, guest: &mut Harness, target: SocketAddr) {
    ask(guest, Pane::Join, "Ben", &target.to_string());
    until(&mut [host, guest], "a question", |all| {
        net(all[0]).question().is_some() && matches!(net(all[1]).view(), NetView::Asking { .. })
    });
}

/// Lets `guest` ask at `target` and the host accept.
fn agree(host: &mut Harness, guest: &mut Harness, target: SocketAddr) {
    question(host, guest, target);
    press(host, NetButton::Accept);
}

/// Why the last guest of a host that waits for the next one is gone.
fn last_guest(harness: &Harness) -> Option<&str> {
    match net(harness).view() {
        NetView::Hosting { last_match, .. } => last_match.as_deref(),
        _ => None,
    }
}

/// Lets the host's client find that its guest is gone and wait for the next one, and returns where.
fn waits_again(clients: &mut [&mut Harness], why: &str) -> SocketAddr {
    until(clients, "another wait", |all| {
        last_guest(all[0]).is_some() && address(all[0]).is_some()
    });
    let ada = &clients[0];
    let words = last_guest(ada).unwrap();
    assert!(words.starts_with(why), "{words}");
    assert_eq!(setup(ada).phase(), SetupPhase::Open);
    let battle = ada.app.world().resource::<BattleSession>();
    assert!(battle.world().is_none(), "nothing plays behind the screen");
    address(ada).unwrap()
}

/// Whether nothing is left of the session: neither the resource nor a socket on `address`.
fn assert_closed(harness: &Harness, address: SocketAddr) {
    assert!(session(harness).is_none());
    UdpSocket::bind(address).expect("the port must be free again");
}

/// The first tick both sides ran and how many both did, or `None` while a side has run none.
///
/// After an interruption one side goes on before the other and stays ahead for some seconds. It counts
/// from a later tick, and what it runs at the end the other has not run yet.
fn in_common(ran: &[Vec<RanTick>; 2]) -> Option<(u32, usize)> {
    let [ours, theirs] = ran.each_ref().map(|ran| {
        let ends = ran.first().zip(ran.last());
        ends.map(|(first, last)| (first.bundle.tick.0, last.bundle.tick.0 + 1))
    });
    let (ours, theirs) = ours.zip(theirs)?;
    let first = ours.0.max(theirs.0);
    let end = ours.1.min(theirs.1);
    Some((first, end.saturating_sub(first) as usize))
}

/// The ticks each side ran, for the message of a failure: the first, the last and how many.
fn spans(ran: &[Vec<RanTick>; 2]) -> [String; 2] {
    ran.each_ref().map(|ran| {
        let ends = [ran.first(), ran.last()].map(|tick| tick.map(|tick| tick.bundle.tick.0));
        format!("{ends:?}, {} ticks", ran.len())
    })
}

/// Lets both clients play until there are `ticks` that both have run, and returns what they ran.
fn play(clients: &mut [&mut Harness; 2], ticks: usize, march_at: usize) -> [Vec<RanTick>; 2] {
    let mut ran = [Vec::new(), Vec::new()];
    let mut ordered = [false; 2];
    let begun = Instant::now();
    while in_common(&ran).is_none_or(|(_, both)| both < ticks) {
        assert!(begun.elapsed() < LIMIT, "{:?}", spans(&ran));
        let frame = Instant::now();
        for (side, client) in clients.iter_mut().enumerate() {
            client.step(1);
            if let Some(net) = session(client) {
                assert_eq!(net.end_reason(), None);
                ran[side].extend_from_slice(net.ran());
            }
            if !ordered[side] && ran[side].len() > march_at {
                ordered[side] = true;
                march(client);
            }
        }
        if ran.iter().any(Vec::is_empty) {
            std::thread::sleep(FRAME.saturating_sub(frame.elapsed()));
        }
    }
    ran
}

/// Sends the local player's walking units towards the middle of the map.
fn march(harness: &mut Harness) {
    let middle = SimScalar::from_i32(32);
    order(harness, |_| UnitOrder::Move {
        target: SimVec2::new(middle, middle),
    });
}

/// Gives the local player's walking units the order that `choose` makes of them.
fn order(harness: &mut Harness, choose: impl Fn(&[EntityId]) -> UnitOrder) {
    let player = harness
        .app
        .world()
        .resource::<BattleDefinition>()
        .scenario
        .local_player_id()
        .unwrap();
    let units = harness.world().entities.values();
    let mut entities = units
        .filter(|unit| unit.owner == player && !unit.is_immobile && !unit.is_hidden())
        .map(|unit| unit.id)
        .collect::<Vec<_>>();
    assert!(entities.len() > 1, "{entities:?}");
    let order = choose(&entities);
    if let UnitOrder::AttackTarget { target, .. } = order {
        entities.retain(|unit| *unit != target);
    }
    let command = PlayerCommand {
        player_id: player,
        order,
        entities,
        queue: false,
    };
    let mut battle = harness.app.world_mut().resource_mut::<BattleSession>();
    let (world, queue) = battle.world_and_commands();
    queue.submit(world.unwrap(), command).unwrap();
}

#[test]
fn two_clients_play_from_the_setup_to_a_goodbye() {
    let records = tempfile::tempdir().unwrap();
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    for client in [&mut ada, &mut ben] {
        client.app.world_mut().resource_mut::<NetTrial>().record_to = Some(records.path().into());
    }
    let place = host(&mut ada);
    agree(&mut ada, &mut ben, place);

    let ran = play(&mut [&mut ada, &mut ben], TICKS, 50);
    assert_equal_worlds(&ran, TICKS);
    let given = |player| {
        let commands = ran[0].iter().flat_map(|tick| &tick.bundle.commands);
        commands
            .filter(|command| command.player_id == player)
            .count()
    };
    let mut locals = Vec::new();
    for client in [&ada, &ben] {
        let scenario = &client.app.world().resource::<BattleDefinition>().scenario;
        assert!(scenario.opponents.is_empty(), "nobody is a computer");
        assert_eq!(setup(client).phase(), SetupPhase::Closed);
        locals.push(scenario.local_player_id().unwrap());
        assert_eq!(given(locals[locals.len() - 1]), 1);
    }
    assert_ne!(locals[0], locals[1]);

    // Ben goes back to the setup screen as the match menu does.
    let mut screen = ben.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.request_open();
    ben.step(2);
    assert!(session(&ben).is_none());
    assert_eq!(setup(&ben).phase(), SetupPhase::Open);
    until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
    let sign = net(&ada).match_sign().unwrap();
    assert_eq!(sign.title, "Victory");
    let files = std::fs::read_dir(records.path()).unwrap().count();
    assert_eq!(files, 2, "each side writes its record");
    ada.app.world_mut().send_event(AppExit::Success);
    ada.app.update();
    ada.app.update();
    let mut screen = ada.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.request_open();
    ada.step(2);
    assert_closed(&ada, place);
}

/// Makes the world of `harness` differ from the one it should be.
fn shift_a_unit(harness: &mut Harness) {
    let unit = harness.world().entities.keys().next().copied().unwrap();
    let entities = &mut harness.world_mut().entities;
    entities.get_mut(&unit).unwrap().position.x += SimScalar::from_i32(1);
}

#[test]
fn a_match_that_comes_apart_ends_on_both_sides_and_is_written_down() {
    let records = tempfile::tempdir().unwrap();
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    for client in [&mut ada, &mut ben] {
        client.app.world_mut().resource_mut::<NetTrial>().record_to = Some(records.path().into());
    }
    let place = host(&mut ada);
    agree(&mut ada, &mut ben, place);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
    shift_a_unit(&mut ada);
    until(&mut [&mut ada, &mut ben], "the difference", |all| {
        all.iter().all(|client| net(client).is_over())
    });
    let records = [&ada, &ben].map(|client| {
        let sign = net(client).match_sign().unwrap();
        assert_eq!(sign.title, "The two games no longer agree");
        let named = sign.lines.last().unwrap();
        let path = named.strip_prefix("The match is recorded in ").unwrap();
        MatchRecord::read(Path::new(path)).unwrap()
    });
    let [adas, bens] = records.each_ref().map(|record| record.desync.unwrap());
    assert_eq!(
        (adas.tick, adas.ours, adas.theirs),
        (bens.tick, bens.theirs, bens.ours)
    );

    // The two files alone tell whose world went wrong, when, and in which part.
    let [adas_run, bens_run] = records
        .each_ref()
        .map(|record| replay(record, &assets()).unwrap());
    let healthy = u32::try_from(records[1].ticks.len()).unwrap();
    assert_eq!(bens_run.outcome, Outcome::Matches { ticks: healthy });
    assert_eq!(bens_run.parts, Some(Vec::new()));
    let differs = Outcome::Differs {
        tick: adas.tick,
        recorded: adas.ours,
        replayed: adas.theirs,
    };
    assert_eq!(adas_run.outcome, differs);
    let parts = adas_run.parts.unwrap();
    let differs_in = |name| parts.iter().any(|part| part.as_str() == name);
    assert!(differs_in("units and structures"), "{parts:?}");
    assert!(!differs_in("economy"), "{parts:?}");
    assert!(!differs_in("random numbers"), "{parts:?}");
}

fn hud(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

/// Clicks a control of the HUD or of the match menu.
fn click(harness: &mut Harness, control: fn(&HudGeometry) -> Option<bevy_egui::egui::Rect>) {
    let place = control(hud(harness)).expect("the control must be drawn");
    let center = place.center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
    harness.step(1);
}

/// Answers the match menu's question about leaving with yes, once that takes a press.
fn say_yes(harness: &mut Harness) {
    harness.step(1);
    until(&mut [harness], "the question", |all| {
        hud(all[0]).menu_leave_ready
    });
    click(harness, |hud| hud.menu_leave_confirm);
}

/// Surrenders as a player does: the match menu, "Surrender", then yes.
fn surrender(harness: &mut Harness) {
    click(harness, |hud| hud.menu);
    harness.step(1);
    click(harness, |hud| hud.menu_surrender);
    click(harness, |hud| hud.menu_surrender_confirm);
}

fn verdict(harness: &Harness) -> Option<ViewerResult> {
    harness.app.world().resource::<ResultScreen>().verdict()
}

/// Waits for both verdicts, and checks that `winner` won and `loser` lost on the same tick.
fn assert_decided(winner: &mut Harness, loser: &mut Harness) {
    until(&mut [&mut *winner, &mut *loser], "both verdicts", |all| {
        all.iter().all(|client| verdict(client).is_some())
    });
    assert_eq!(verdict(winner), Some(ViewerResult::Victory));
    assert_eq!(verdict(loser), Some(ViewerResult::Defeat));
    let ended = |client: &Harness| client.app.world().resource::<HudModel>().verdict_tick;
    assert!(ended(winner).is_some());
    assert_eq!(ended(winner), ended(loser));
    for client in [winner, loser] {
        assert_eq!(session(client).and_then(NetMatch::end_reason), None);
    }
}

/// Two clients on their way through a match that has run a few ticks.
fn playing() -> (Harness, Harness) {
    playing_from(boot(&assets()), boot(&assets()))
}

fn playing_from(mut ada: Harness, mut ben: Harness) -> (Harness, Harness) {
    let place = host(&mut ada);
    agree(&mut ada, &mut ben, place);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
    (ada, ben)
}

#[test]
fn a_surrender_through_the_menu_decides_the_match_on_both_sides_alike() {
    let (mut ada, mut ben) = playing();
    surrender(&mut ben);
    assert_decided(&mut ada, &mut ben);
    // Both sides name both players over the match, and say by name who won.
    for client in [&mut ada, &mut ben] {
        // The window is drawn on the frame after the verdict.
        client.step(1);
        assert!(hud(client).names.is_some());
        assert!(hud(client).result_names.is_some());
        let players = net(client).players().unwrap();
        let mut names = [players.own.shown(), players.peer.shown()];
        names.sort_unstable();
        assert_eq!(names, ["Ada", "Ben"]);
    }
}

/// The look is one client's own choice: it changes nothing of the match, which runs on behind the
/// menu for both.
#[test]
fn the_menu_changes_the_bubbles_of_a_network_match_without_pausing_it() {
    let (mut ada, mut ben) = playing();
    click(&mut ben, |hud| hud.menu);
    ben.step(1);
    click(&mut ben, |hud| hud.menu_looks[2]);
    let worn = |client: &Harness| *client.app.world().resource::<BubbleLook>();
    assert_eq!(worn(&ben), BubbleLook::ALL[2]);
    assert_eq!(worn(&ada), BubbleLook::Solid, "the look a match starts in");
    assert!(setup(&ben).menu_open);

    let begun = [ada.world().current_tick, ben.world().current_tick];
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
    for (client, begun) in [&ada, &ben].into_iter().zip(begun) {
        assert!(client.world().current_tick > begun);
        // A turn may be late on a busy machine; a pause may not stand.
        let view = net(client).view();
        assert!(
            matches!(view, NetView::Playing(stand) if !matches!(stand, Stand::Paused { .. })),
            "{view:?}"
        );
    }
}

/// Leaving gives the match away, so the menu asks, and only a yes does it.
#[test]
fn a_leave_through_the_menu_is_asked_about_and_the_other_side_wins() {
    let (mut ada, mut ben) = playing();
    click(&mut ben, |hud| hud.menu);
    ben.step(1);
    click(&mut ben, |hud| hud.menu_setup);
    for _ in 0..20 {
        ada.step(1);
        ben.step(1);
    }
    assert!(session(&ben).is_some(), "it only asked");
    assert!(!net(&ada).is_over());

    click(&mut ben, |hud| hud.menu_leave_back);
    click(&mut ben, |hud| hud.menu_setup);
    say_yes(&mut ben);
    ben.step(2);
    assert!(session(&ben).is_none());
    assert_eq!(setup(&ben).phase(), SetupPhase::Open);
    until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
    assert_eq!(net(&ada).match_sign().unwrap().title, "Victory");
}

#[test]
fn a_surrender_ends_the_own_pause_and_waits_out_the_other_one_in_sight() {
    let (mut ada, mut ben) = playing();
    let paused = |client: &Harness, ours: bool, theirs: bool| matches!(net(client).view(), NetView::Playing(Stand::Paused { by_us, by_peer, .. }) if *by_us == ours && *by_peer == theirs);
    click(&mut ada, |hud| hud.pause);
    until(&mut [&mut ada, &mut ben], "one pause", |all| {
        paused(all[0], true, false) && paused(all[1], false, true)
    });
    click(&mut ben, |hud| hud.pause);
    until(&mut [&mut ada, &mut ben], "both pauses", |all| {
        paused(all[0], true, true) && paused(all[1], true, true)
    });
    let ticks = [ada.world().current_tick, ben.world().current_tick];
    let notes = |client: &Harness| {
        let sign = net(client).match_sign().expect("a paused match says so");
        sign.lines.iter().any(|line| line == SURRENDER_WAITS_NOTE)
    };
    assert!(!notes(&ben));

    surrender(&mut ben);
    until(&mut [&mut ada, &mut ben], "one pause again", |all| {
        paused(all[0], true, false) && paused(all[1], false, true)
    });
    assert!(notes(&ben), "the surrender is not lost");
    assert!(!notes(&ada));
    for _ in 0..50 {
        ada.step(1);
        ben.step(1);
    }
    assert_eq!([ada.world().current_tick, ben.world().current_tick], ticks);
    assert_eq!((verdict(&ada), verdict(&ben)), (None, None));

    press(&mut ada, NetButton::Resume);
    assert_decided(&mut ada, &mut ben);
}

fn label(text: &str) -> Label {
    Label::new(text).unwrap()
}

/// What a machine plays with that has these rules, this version and this checksum schema, but was
/// built from other simulation code: only the digest at the end of the label differs.
fn other_version() -> Identity {
    let ours = identity(&assets()).unwrap();
    assert_eq!(ours.build, build_label());
    let (same, digest) = ours.build.as_str().rsplit_once(' ').unwrap();
    let digest: String = digest.chars().rev().collect();
    let build = label(&format!("{same} {digest}"));
    assert_ne!(build, ours.build);
    Identity { build, ..ours }
}

/// Plays the session of a bare program against `client` until it ends, and returns why it did.
fn play_bare(client: &mut Harness, mut session: Lockstep, mut link: UdpLink) -> EndReason {
    let begun = Instant::now();
    loop {
        assert!(begun.elapsed() < LIMIT);
        link.receive(&mut session, FRAME).unwrap();
        link.send(&mut session).unwrap();
        client.step(1);
        // Frames of real length, so that the session's time does not run ahead of the answers.
        std::thread::sleep(FRAME);
        if let Phase::Ended(reason) = session.phase() {
            return reason.clone();
        }
        if !net(client).is_on() {
            return EndReason::PeerLeft;
        }
    }
}

#[test]
fn a_guest_with_another_version_or_other_rules_is_turned_away_and_the_host_waits_on() {
    let mut ada = boot(&assets());
    let place = host(&mut ada);
    let loadout = || Slug::new(setup(&ada).choices.own.as_ref().unwrap()).unwrap();
    let guest = GuestConfig {
        identity: other_version(),
        name: label("Old"),
        loadout: loadout(),
    };
    let seat = Seat {
        slot: PlayerSlot::ALL[0],
        name: label("Old"),
        loadout: loadout(),
    };
    let link = UdpLink::join(place).unwrap();
    let end = play_bare(&mut ada, Lockstep::join(guest, 7), link);
    assert_eq!(end, EndReason::Refused(Refusal::Build(build_label())));
    ada.step(1);
    let turned_away = |client: &Harness, refusal: &Refusal| matches!(net(client).view(), NetView::Hosting { last_guest: Some(LastGuest::TurnedAway(last)), .. } if last == refusal);
    assert!(turned_away(&ada, &Refusal::Build(build_label())));
    let sign = net(&ada).lobby_sign(&setup(&ada).content).unwrap();
    assert!(
        sign.lines.iter().any(|line| line == SAME_VERSION_NOTE),
        "{sign:?}"
    );

    let rules = std::fs::read_to_string(assets().join("catalog/match_rules.ron")).unwrap();
    let other = root_with_catalog_files(&[("match_rules.ron", format!("{rules}\n// changed\n"))]);
    let mut ben = boot(other.path());
    ask(&mut ben, Pane::Join, "Ben", &place.to_string());
    until(&mut [&mut ada, &mut ben], "a refusal", |all| {
        !net(all[1]).is_on()
    });
    assert!(
        failure(&ben).contains("game data differs"),
        "{}",
        failure(&ben)
    );
    assert!(session(&ben).is_none());
    ada.step(1);
    assert!(turned_away(&ada, &Refusal::Rules));
    assert!(net(&ada).is_on(), "the host waits for the next one");

    // The other way round: a client asks a host with another version.
    let config = HostConfig {
        identity: other_version(),
        guest_loadouts: vec![seat.loadout.clone()],
        seat,
        guest_slot: PlayerSlot::ALL[1],
        map: Slug::new("default_arena").unwrap(),
        map_digest: RulesDigest(0),
        seed: 1,
    };
    let link = UdpLink::host(LOCAL).unwrap();
    press(&mut ada, NetButton::Cancel);
    ada.step(2);
    assert_closed(&ada, place);
    let old = link.local_address().unwrap().to_string();
    ask(&mut ada, Pane::Join, "Ada", &old);
    play_bare(&mut ada, Lockstep::host(config, 8).unwrap(), link);
    let theirs = other_version().build;
    for part in [
        "another version",
        theirs.as_str(),
        build_label().as_str(),
        SAME_VERSION_NOTE,
    ] {
        assert!(failure(&ada).contains(part), "{}", failure(&ada));
    }
}

/// The shipped root without the map file of `map`, which every other entry links to.
fn root_without_map(map: &Path) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let link = |from: &Path, to: &Path, skipped: &Path| {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.path() != skipped {
                battle_harness::link(&entry.path(), &to.join(entry.file_name())).unwrap();
            }
        }
    };
    let shipped = std::fs::canonicalize(assets()).unwrap();
    let maps = directory.path().join("maps");
    link(&shipped, directory.path(), &shipped.join("maps"));
    std::fs::create_dir(&maps).unwrap();
    link(&shipped.join("maps"), &maps, &shipped.join(map));
    directory
}

/// Lets `guest` ask at `target` for a match that its client finds it cannot play.
fn asks_in_vain(host: &mut Harness, guest: &mut Harness, target: SocketAddr, why: &str) {
    ask(guest, Pane::Join, "Ben", &target.to_string());
    until(&mut [&mut *host, &mut *guest], "the news", |all| {
        !net(all[1]).is_on()
            && matches!(
                net(all[0]).view(),
                NetView::Hosting {
                    last_guest: Some(LastGuest::Unplayable(_)),
                    guest: None,
                    ..
                }
            )
    });
    assert!(failure(guest).contains(why), "{}", failure(guest));
    guest.step(1);
    assert!(session(guest).is_none());
}

#[test]
fn a_match_is_not_asked_for_without_its_map_and_the_host_waits_on() {
    let mut ada = boot(&assets());
    let place = host(&mut ada);
    let map = setup(&ada).choices.map.clone().unwrap();
    let root = root_without_map(&map);
    let mut ben = boot(root.path());
    asks_in_vain(&mut ada, &mut ben, place, "missing here");

    // The same map name with another content is found out before the match, too.
    let copy = root.path().join(&map);
    let text = std::fs::read_to_string(assets().join(&map)).unwrap();
    std::fs::write(&copy, format!("{text}\n// changed\n")).unwrap();
    let mut screen = ben.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.notice = None;
    screen.content = client::skirmish::content::SkirmishContent::discover(
        root.path(),
        &BattleDefinition::load(
            &assets(),
            client::runtime_battle::SKIRMISH_SCENARIO.as_ref(),
        )
        .unwrap()
        .catalogs
        .units,
    );
    asks_in_vain(&mut ada, &mut ben, place, "not the one the host has");
    assert_eq!(address(&ada), Some(place), "the same socket all the time");
}

#[test]
fn a_guest_that_is_declined_reads_it_and_may_ask_again() {
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    let place = host(&mut ada);
    question(&mut ada, &mut ben, place);
    press(&mut ada, NetButton::Decline);
    until(&mut [&mut ada, &mut ben], "the no", |all| {
        !net(all[1]).is_on()
    });
    assert_eq!(failure(&ben), "Ada declined to play.");
    ben.step(1);
    assert!(session(&ben).is_none());
    assert_eq!(net(&ada).question(), None);
    assert!(net(&ada).is_on());

    ben.app.world_mut().resource_mut::<SkirmishSetup>().notice = None;
    agree(&mut ada, &mut ben, place);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
}

/// A guest's program that is killed says nothing. The harness that is not run plays its part.
#[test]
fn a_guest_that_vanishes_while_the_host_decides_is_missed() {
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    let place = host(&mut ada);
    question(&mut ada, &mut ben, place);
    until(&mut [&mut ada], "the question to go", |all| {
        net(all[0]).question().is_none()
    });
    let sign = net(&ada).lobby_sign(&setup(&ada).content).unwrap();
    let gone = "Ben does not ask any more.";
    assert!(sign.lines.iter().any(|line| line == gone), "{sign:?}");
}

fn loading(harness: &Harness) -> &LoadingGeometry {
    harness.app.world().resource::<LoadingGeometry>()
}

/// Whoever backs out reads nothing, and the other one at once whose doing it was: the guest on its
/// setup screen, the host while it waits for the next one.
#[test]
fn either_player_backs_out_while_the_match_loads() {
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    let mut place = host(&mut ada);
    let back_out = |harness: &mut Harness| {
        // The buttons may stand where `Accept` was.
        until(&mut [harness], "a way back", |all| loading(all[0]).ready);
        let geometry = harness.app.world().resource::<LoadingGeometry>();
        let center = geometry.back.expect("the way back").center();
        harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
        harness.step(1);
        assert_eq!(setup(harness).phase(), SetupPhase::Open);
        assert_eq!(failure(harness), "");
        assert!(session(harness).is_none());
    };
    for guest_goes in [true, false] {
        for client in [&mut ada, &mut ben] {
            let mut load = client.app.world_mut().resource_mut::<MatchLoad>();
            load.hold(true);
        }
        agree(&mut ada, &mut ben, place);
        until(&mut [&mut ada, &mut ben], "both loading screens", |all| {
            let back = |client: &Harness| client.app.world().resource::<LoadingGeometry>().back;
            all.iter().all(|client| back(client).is_some())
        });
        if guest_goes {
            back_out(&mut ben);
            place = waits_again(&mut [&mut ada, &mut ben], "Ben left the match");
            assert!(!ada.is_loading());
        } else {
            back_out(&mut ada);
            until(&mut [&mut ada, &mut ben], "the news", |all| {
                !net(all[1]).is_on()
            });
            assert_eq!(failure(&ben), "Ada left the match.");
            assert!(!ben.is_loading());
        }
    }
}

/// The guest asks while the host still reads how the match ended, and the host's one press puts
/// the question before them.
#[test]
fn a_guest_that_comes_back_waits_for_the_host_to_wait_again() {
    let (mut ada, mut ben) = playing();
    let place = address(&ada).unwrap();
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some(place);
    let mut screen = ben.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.request_open();
    ben.step(2);
    until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
    ask(&mut ben, Pane::Join, "Ben", &place.to_string());
    until(&mut [&mut ada, &mut ben], "the wait", |all| {
        matches!(net(all[1]).view(), NetView::Busy)
            && all[0].app.world().resource::<NetGeometry>().ready
    });
    press(&mut ada, NetButton::WaitAgain);
    until(&mut [&mut ada, &mut ben], "a question", |all| {
        net(all[0]).question().is_some()
    });
    assert_eq!(address(&ada), Some(place), "the same port");
    press(&mut ada, NetButton::Accept);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
}

#[test]
fn a_host_that_leaves_an_interrupted_match_hosts_again_on_its_port_at_once() {
    let (mut ada, mut ben) = (boot(&assets()), boot(&assets()));
    let place = host(&mut ada);
    agree(&mut ada, &mut ben, place);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
    // Ben's computer sleeps.
    until(&mut [&mut ada], "an interruption", |all| {
        session(all[0]).unwrap().outage_left().is_some()
    });
    ada.app
        .world_mut()
        .resource_mut::<SkirmishSetup>()
        .request_open();
    ada.step(2);
    assert!(session(&ada).is_none());
    let waits = |client: &Harness| !client.app.world().resource::<Farewells>().is_empty();
    assert!(waits(&ada), "Ben has not heard of it");
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some(place);
    assert_eq!(host(&mut ada), place);

    until(&mut [&mut ada, &mut ben], "the news", |all| {
        net(all[1]).is_over()
    });
    let sign = net(&ben).match_sign().unwrap();
    assert_eq!(sign.title, "Ada left the match");
    assert!(sign.lines.iter().any(|line| line.contains("no winner")));
    let mut screen = ben.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.request_open();
    ben.step(2);
    question(&mut ada, &mut ben, place);
    assert!(!waits(&ada) && !waits(&ben), "everybody knows");
}

/// A killed game says no goodbye. Its player starts it again and asks, which
/// the host reads over the match that waits for the old one.
#[test]
fn a_guest_that_was_killed_and_asks_again_is_named_and_played_with_after_a_leave() {
    let (mut ada, _killed) = playing();
    let place = address(&ada).unwrap();
    let said = |client: &Harness, part: &str| {
        let sign = net(client).match_sign();
        sign.is_some_and(|sign| sign.lines.iter().any(|line| line.contains(part)))
    };
    until(&mut [&mut ada], "an interruption", |all| {
        said(all[0], "If their game was closed")
    });
    let mut ben = boot(&assets());
    ask(&mut ben, Pane::Join, "Ben", &place.to_string());
    until(&mut [&mut ada, &mut ben], "the news", |all| {
        said(all[0], "Ben asks for a new match")
            && all[0].app.world().resource::<NetGeometry>().ready
    });
    assert!(!net(&ada).is_over(), "a stranger could say the same");

    press(&mut ada, NetButton::Leave);
    ada.step(10);
    assert!(session(&ada).is_some(), "it only asked");
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some(place);
    say_yes(&mut ada);
    ada.step(2);
    assert!(session(&ada).is_none());
    assert_eq!(host(&mut ada), place);
    until(&mut [&mut ada, &mut ben], "a question", |all| {
        net(all[0]).question().is_some()
    });
    press(&mut ada, NetButton::Accept);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
}

#[test]
fn a_host_that_stops_waiting_is_gone_and_a_port_in_use_is_named() {
    let mut ada = boot(&assets());
    let place = host(&mut ada);
    press(&mut ada, NetButton::Cancel);
    ada.step(2);
    assert_closed(&ada, place);
    assert_eq!(setup(&ada).phase(), SetupPhase::Open);

    ask(&mut ada, Pane::Join, "Ada", &place.to_string());
    until(&mut [&mut ada], "giving up", |all| !net(all[0]).is_on());
    assert!(
        failure(&ada).starts_with("Nobody answers"),
        "{}",
        failure(&ada)
    );

    let taken = UdpSocket::bind(LOCAL).unwrap();
    let occupied = taken.local_addr().unwrap();
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some(occupied);
    ada.app.world_mut().resource_mut::<SkirmishSetup>().notice = None;
    ask(&mut ada, Pane::Host, "Ada", "");
    until(&mut [&mut ada], "the reason", |all| !net(all[0]).is_on());
    let words = failure(&ada);
    let port = format!("UDP port {} is already in use", occupied.port());
    assert!(
        words.contains(&port) && !words.contains("os error"),
        "{words}"
    );
}

/// Ada, who hosts, and Ben at the result of a match that Ben gave up, with buttons that take a
/// press, and where Ada hosted it.
fn decided() -> (Harness, Harness, SocketAddr) {
    let (mut ada, mut ben) = playing();
    let place = decide(&mut ada, &mut ben);
    (ada, ben, place)
}

/// Lets Ben give up the running match, until both results take a press, and returns where Ada
/// hosted it.
fn decide(ada: &mut Harness, ben: &mut Harness) -> SocketAddr {
    let place = address(ada).unwrap();
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some(place);
    surrender(ben);
    assert_decided(ada, ben);
    until(&mut [&mut *ada, &mut *ben], "ready buttons", |all| {
        all.iter().all(|client| hud(client).result_ready)
    });
    for client in [&*ada, &*ben] {
        assert_eq!(net(client).result_note(), None);
        assert!(hud(client).play_again.is_some());
    }
    place
}

/// The sign of a client that waits on its setup screen.
fn waiting(client: &Harness) -> (String, Vec<String>) {
    let sign = net(client).lobby_sign(&setup(client).content);
    sign.map_or_else(Default::default, |sign| (sign.title, sign.lines))
}

/// Waits until the sign of client `side` has `line`.
fn reads(clients: &mut [&mut Harness], side: usize, line: &str) {
    until(clients, line, |all| {
        waiting(all[side]).1.iter().any(|shown| shown == line)
    });
}

/// Checks that both are in another match, which begins without a question, of the same two.
fn assert_plays_again(ada: &mut Harness, ben: &mut Harness, place: SocketAddr) {
    let begun = Instant::now();
    while [&*ada, &*ben]
        .iter()
        .any(|client| !matches!(net(client).view(), NetView::Playing(_)))
    {
        // Neither is off any more once both have pressed the button, but for a session that failed.
        let clients = [(&*ada, "Ada, who hosts"), (&*ben, "Ben, who joins")];
        let is_off = clients.iter().any(|(client, _)| !net(client).is_on());
        assert!(
            !is_off && begun.elapsed() < LIMIT,
            "after {:?}: {:?}",
            begun.elapsed(),
            clients.map(|(client, who)| (who, net(client).view(), failure(client)))
        );
        assert_eq!(net(ada).question(), None, "nobody is asked");
        ada.step(1);
        ben.step(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    play(&mut [ada, ben], 20, usize::MAX);
    assert_eq!(address(ada), Some(place), "the same port");
    for (client, name) in [(&*ada, "Ben"), (&*ben, "Ada")] {
        assert_eq!(net(client).players().unwrap().peer.shown(), name);
        assert_eq!(verdict(client), None);
    }
    // The panel of the last match stood still at its end; this one's follows the world.
    for client in [&*ada, &*ben] {
        let model = client.app.world().resource::<HudModel>();
        assert!(!model.settled);
        let slot = model.viewer.and_then(PlayerId::slot).unwrap();
        let bank = client.world().player_resources[slot];
        let shown = model.view.status;
        assert_eq!((shown.minerals, shown.gas), (bank.minerals, bank.gas));
    }
}

#[test]
fn a_guest_plays_again_first_and_the_hosts_one_press_is_enough() {
    let (mut ada, mut ben, place) = decided();
    click(&mut ben, |hud| hud.play_again);
    reads(
        &mut [&mut ada, &mut ben],
        1,
        "Ada still reads the result of the last match.",
    );
    assert_eq!(waiting(&ben).0, "Waiting for Ada");
    let note = |client: &Harness| net(client).result_note().unwrap_or_default();
    until(&mut [&mut ada, &mut ben], "the news", |all| {
        note(all[0]) == "Ben wants to play again."
    });

    // A stranger asks meanwhile. Ada reads nothing of it, and Ben is not kept waiting.
    let stranger = GuestConfig {
        identity: identity(&assets()).unwrap(),
        name: label("Eve"),
        loadout: Slug::new(setup(&ada).choices.own.as_ref().unwrap()).unwrap(),
    };
    let mut stranger = Lockstep::join(stranger, 7);
    let mut link = UdpLink::join(place).unwrap();
    let begun = Instant::now();
    let mut frames = 0;
    // At least 50 frames, and then until the answer is there: the system may deliver it late.
    while frames < 50 || (stranger.phase() != Phase::Busy && begun.elapsed() < LIMIT) {
        link.receive(&mut stranger, FRAME).unwrap();
        link.send(&mut stranger).unwrap();
        ada.step(1);
        ben.step(1);
        assert_eq!(note(&ada), "Ben wants to play again.");
        std::thread::sleep(Duration::from_millis(2));
        frames += 1;
    }
    assert_eq!(stranger.phase(), Phase::Busy);
    drop(link);

    click(&mut ada, |hud| hud.play_again);
    assert_plays_again(&mut ada, &mut ben, place);
}

#[test]
fn a_host_plays_again_first_and_the_guest_follows_from_the_setup_screen() {
    let (mut ada, mut ben, place) = decided();
    click(&mut ada, |hud| hud.play_again);
    let still = "Ben still reads the result of the last match.";
    reads(&mut [&mut ada, &mut ben], 0, still);
    assert_eq!(waiting(&ada).0, "Waiting for Ben");
    let asked = "Ada wants to play again.";
    until(&mut [&mut ada, &mut ben], "the news", |all| {
        net(all[1]).result_note().as_deref() == Some(asked)
    });

    click(&mut ben, |hud| hud.setup);
    reads(&mut [&mut ada, &mut ben], 0, "Ben is on the setup screen.");
    assert_eq!(net(&ben).setup_note().as_deref(), Some(asked));
    let again = ben.app.world().resource::<SetupGeometry>().again;
    let center = again.expect("the button beside the news").center();
    ben.click(MouseButton::Left, Vec2::new(center.x, center.y));
    assert_plays_again(&mut ada, &mut ben, place);
}

#[test]
fn both_play_again_at_once() {
    let (mut ada, mut ben, place) = decided();
    click(&mut ada, |hud| hud.play_again);
    click(&mut ben, |hud| hud.play_again);
    assert_plays_again(&mut ada, &mut ben, place);
}

/// Closes the window of `client`.
fn close(client: &mut Harness) {
    client.app.world_mut().send_event(AppExit::Success);
    client.app.update();
    client.app.update();
}

/// The host goes to its setup screen, where it reads that the guest waits, and then either of the
/// two closes the game. Whoever is left waits for nobody that is gone.
#[test]
fn whoever_waits_for_a_player_who_closes_the_game_reads_it() {
    for host_closes in [true, false] {
        let (mut ada, mut ben, _) = decided();
        if host_closes {
            click(&mut ada, |hud| hud.setup);
            click(&mut ben, |hud| hud.play_again);
            reads(&mut [&mut ada, &mut ben], 1, "Ada is on the setup screen.");
            until(&mut [&mut ada, &mut ben], "the news", |all| {
                net(all[0]).setup_note().as_deref() == Some("Ben wants to play again.")
            });
            close(&mut ada);
            until(&mut [&mut ben], "the news", |all| !net(all[0]).is_on());
            assert_eq!(failure(&ben), "Ada has closed the game.");
        } else {
            click(&mut ada, |hud| hud.play_again);
            let still = "Ben still reads the result of the last match.";
            reads(&mut [&mut ada, &mut ben], 0, still);
            close(&mut ben);
            reads(&mut [&mut ada], 0, "Ben has closed the game.");
            assert_eq!(waiting(&ada).0, "Waiting for a player");
            assert!(net(&ada).is_on(), "anybody else may come");
        }
    }
}

/// A client that keeps the tickets back into its matches in `home`.
fn boot_with_tickets(home: &Path) -> Harness {
    let mut harness = boot(&assets());
    harness.app.insert_resource(TicketFolder::within(home));
    harness
}

/// The files of the tickets in `home` with this ending.
fn kept_files(home: &Path, ending: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(home.join("tickets"));
    let paths = entries.into_iter().flatten().map(|it| it.unwrap().path());
    paths
        .filter(|path| path.extension().is_some_and(|it| it == ending))
        .collect()
}

fn tickets(home: &Path) -> usize {
    kept_files(home, "ticket").len()
}

/// Two clients on one computer. The guest's crashes. What it left leads a new session back into the
/// match, which goes on with equal worlds.
/// What the sign over a standing match says, or nothing while there is none.
fn standing_words(harness: &Harness) -> String {
    let sign = net(harness).match_sign();
    sign.map_or_else(String::new, |sign| {
        format!("{}\n{}", sign.title, sign.lines.join("\n"))
    })
}

#[test]
fn the_ticket_of_a_crashed_game_leads_back_into_its_match() {
    let home = tempfile::tempdir().unwrap();
    let (mut ada, mut ben) = playing_from(
        boot_with_tickets(home.path()),
        boot_with_tickets(home.path()),
    );
    assert_eq!(tickets(home.path()), 2);
    let folder = TicketFolder::within(home.path());
    let own = identity(&assets()).unwrap();
    assert!(folder.take(&own).unwrap().is_none(), "both games run");
    let place = address(&ada).unwrap();
    let own_end = address(&ben).unwrap();
    // A crash says no goodbye, which dropping the match would, and lets go of the files.
    let _silent = ben.app.world_mut().remove_resource::<NetMatch>();
    crash(ben.app.world_mut().remove_resource::<SessionLink>());

    until(&mut [&mut ada], "an interruption", |all| {
        session(all[0]).unwrap().outage_left().is_some()
    });
    let mut read = vec![standing_words(&ada)];

    let held = folder.take(&own).unwrap().expect("Ben's ticket");
    let ticket = held.ticket();
    assert_eq!((ticket.peer, ticket.own), (place, own_end));
    let mut session = ticket.session(77).unwrap();
    let mut link = UdpLink::join(ticket.peer).unwrap();
    let definition = ben.app.world().resource::<BattleDefinition>();
    let mut world = definition.instantiate().unwrap();
    let mut played = 0;
    let begun = Instant::now();
    let mut last_frame = begun;
    let mut told = false;
    while played < 50 {
        assert!(begun.elapsed() < LIMIT, "{:?}", session.phase());
        // Ada's clock is the real one, and both count down.
        let passed = std::mem::replace(&mut last_frame, Instant::now());
        link.receive(&mut session, passed.elapsed()).unwrap();
        if matches!(session.phase(), Phase::Replaying(_)) {
            // One tick a frame, so that Ada sees it.
            if let Some(turn) = session.next_recorded() {
                world.step(&turn.bundle);
            } else {
                let tick = sim_types::Tick(world.current_tick);
                assert!(tick.0 >= 20);
                session.rejoin(tick, world.last_checksum()).unwrap();
            }
        }
        while let Step::Run(turn) = session.next_tick() {
            world.step(&turn.bundle);
            session.finish_tick(world.last_checksum()).unwrap();
            played += 1;
        }
        link.send(&mut session).unwrap();
        ada.step(1);
        assert_eq!(crate::session(&ada).unwrap().end_reason(), None);
        let words = standing_words(&ada);
        if read.last() != Some(&words) {
            read.push(words);
        }
        let notices = ada.app.world().resource::<MatchNotices>();
        told |= notices.lines().any(|line| line.starts_with("Ben is back."));
        std::thread::sleep(FRAME);
    }
    assert!(ada.world().current_tick > 20);
    assert!(read[0].starts_with("Waiting for Ben"), "{read:?}");
    let last = read.pop().unwrap();
    assert_eq!(last, "", "the match runs");
    let catching_up = read.iter().filter(|words| words.contains("catching up"));
    // The returning side tells how far it is every fifth frame.
    assert!(catching_up.count() > 2, "{read:?}");
    let back = |words: &String| words.starts_with("Ben is coming back");
    let first = read.iter().position(back).unwrap();
    let mut rest = read[first..]
        .iter()
        .skip_while(|words| back(words))
        .peekable();
    assert!(rest.peek().is_some(), "{read:?}");
    let mut counts = rest.map(|words| words.starts_with("The match goes on in "));
    assert!(counts.all(|counts| counts), "{read:?}");
    assert!(told, "how long the match stood still");
    held.discard();
    assert_eq!(tickets(home.path()), 1, "Ada's game runs");
}

#[test]
fn a_ticket_goes_with_its_match_and_the_next_match_has_its_own() {
    let home = tempfile::tempdir().unwrap();
    let (mut ada, mut ben) = (
        boot_with_tickets(home.path()),
        boot_with_tickets(home.path()),
    );
    let place = host(&mut ada);
    question(&mut ada, &mut ben, place);
    assert_eq!(tickets(home.path()), 0, "nothing has begun");
    press(&mut ada, NetButton::Accept);
    play(&mut [&mut ada, &mut ben], 20, usize::MAX);
    assert_eq!(tickets(home.path()), 2);
    let place = decide(&mut ada, &mut ben);
    assert_eq!(tickets(home.path()), 0, "it is decided");

    click(&mut ada, |hud| hud.play_again);
    click(&mut ben, |hud| hud.play_again);
    assert_plays_again(&mut ada, &mut ben, place);
    assert_eq!(tickets(home.path()), 2);
    close(&mut ben);
    assert_eq!(tickets(home.path()), 1, "Ben said goodbye");
    until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
    assert_eq!(tickets(home.path()), 0);
}

#[test]
fn a_window_closed_while_the_match_is_interrupted_leaves_the_ticket_and_a_leave_does_not() {
    for leaves in [true, false] {
        let home = tempfile::tempdir().unwrap();
        // Ben's computer sleeps, and keeps no ticket.
        let (mut ada, _ben) = playing_from(boot_with_tickets(home.path()), boot(&assets()));
        until(&mut [&mut ada], "an interruption", |all| {
            session(all[0]).unwrap().outage_left().is_some()
        });
        assert_eq!(tickets(home.path()), 1);
        if leaves {
            let mut screen = ada.app.world_mut().resource_mut::<SkirmishSetup>();
            screen.request_open();
            ada.step(2);
        } else {
            close(&mut ada);
        }
        assert_eq!(tickets(home.path()), usize::from(!leaves));
    }
}

/// macOS ends a game on Cmd+Q without an `AppExit`: winit only says that its loop ends, and Bevy then
/// clears the world.
#[test]
fn a_game_that_ends_without_an_exit_has_left_its_match_and_keeps_no_ticket() {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let (mut ada, mut ben) = playing_from(ada, ben);
    assert_eq!(tickets(homes[1].path()), 1);
    ben.app.world_mut().clear_all();
    assert_eq!(tickets(homes[1].path()), 0);
    until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
    assert_eq!(net(&ada).match_sign().unwrap().title, "Victory");
}

/// Ends `gone`, a client or a part of one, as a crash does: nobody is told, and its socket and files are
/// let go of.
fn crash<T>(gone: T) {
    let crashed = catch_unwind(AssertUnwindSafe(move || {
        let _gone = gone;
        resume_unwind(Box::new("a crash"));
    }));
    assert!(crashed.is_err());
}

/// Starts the game again for a player whose game has crashed, and waits for the offer to go back.
fn restart(partner: &mut Harness, home: &Path) -> Harness {
    let mut back = boot_with_tickets(home);
    until(&mut [partner, &mut back], "an offer", |all| {
        net(all[1]).offers_way_back() && all[1].app.world().resource::<NetGeometry>().ready
    });
    back
}

/// Takes `back` into its match again.
fn go_back(partner: &mut Harness, back: &mut Harness) {
    press(back, NetButton::GoBack);
    until(&mut [partner, back], "the match again", |all| {
        matches!(net(all[1]).view(), NetView::Playing(_))
    });
}

fn feed_lines(harness: &Harness) -> usize {
    let feed = harness.app.world().resource::<BattleFeed>();
    feed.lines().count()
}

/// Checks that neither side left a tick out, and that both had the same world after each of the ticks
/// that both `ran`, `at_least` so many.
fn assert_equal_worlds(ran: &[Vec<RanTick>; 2], at_least: usize) {
    for side in ran {
        let follows = |pair: &[RanTick]| pair[1].bundle.tick.0 == pair[0].bundle.tick.0 + 1;
        assert!(side.windows(2).all(follows), "a gap: {:?}", spans(ran));
    }
    let (first, both) = in_common(ran).expect("both sides ran");
    assert!(both >= at_least, "{both} ticks: {:?}", spans(ran));
    let [ours, theirs] = ran.each_ref().map(|ran| {
        let ticks = ran.iter();
        ticks.skip_while(|tick| tick.bundle.tick.0 < first)
    });
    let mut pairs = ours.zip(theirs);
    assert!(pairs.all(|(ours, theirs)| ours == theirs));
}

/// The guest's game crashes twice, then, in another match, the host's. Each time its player goes back into the match from the setup
/// screen and plays on, and then the match ends and is followed by another like any other.
#[test]
fn a_player_whose_game_crashed_goes_back_into_the_match_from_the_setup_screen() {
    for host_crashes in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let boots = [(); 2].map(|()| boot_with_tickets(home.path()));
        let [ada, ben] = boots;
        let (ada, ben) = playing_from(ada, ben);
        let place = address(&ada).unwrap();
        let (mut partner, mut lost) = if host_crashes { (ben, ada) } else { (ada, ben) };
        // News that is old when the player is back.
        order(&mut lost, |units| UnitOrder::AttackTarget {
            target: units[0],
            origin: AttackOrigin::Explicit,
        });
        play(&mut [&mut partner, &mut lost], 150, usize::MAX);
        assert_ne!(feed_lines(&lost), 0);

        for _ in 0..if host_crashes { 1 } else { 2 } {
            crash(lost);
            // A return that is quicker than this is no interruption, and nothing is told of it.
            until(&mut [&mut partner], "an interruption", |all| {
                session(all[0]).unwrap().outage_left().is_some()
            });
            lost = restart(&mut partner, home.path());
            assert!(lost.app.world().resource::<SetupGeometry>().start.is_none());
            go_back(&mut partner, &mut lost);
            // Both read when it goes on. The session counts a second a frame at most, so a slow
            // machine sees it too.
            until(&mut [&mut partner, &mut lost], "a countdown", |all| {
                all.iter().all(|client| {
                    let sign = net(client).match_sign();
                    sign.is_some_and(|sign| sign.title.starts_with("The match goes on in "))
                })
            });
            assert_eq!(feed_lines(&lost), 0, "the past is no news");
            let gone = if host_crashes { "Ada" } else { "Ben" };
            let told = format!("{gone} is back. The match stood still for ");
            until(&mut [&mut partner, &mut lost], "the notice", |all| {
                let notices = all[0].app.world().resource::<MatchNotices>();
                let mut lines = notices.lines();
                lines.any(|line| line.starts_with(&told))
            });
            // Orders of the closed game are still on their way when this one is given.
            march(&mut lost);
            let ran = play(&mut [&mut partner, &mut lost], 300, 20);
            assert_equal_worlds(&ran, 300);
            assert_eq!(setup(&lost).phase(), SetupPhase::Closed);
            assert_eq!(tickets(home.path()), 2);
        }

        let (mut ada, mut ben) = if host_crashes {
            (lost, partner)
        } else {
            (partner, lost)
        };
        assert_eq!(decide(&mut ada, &mut ben), place);
        assert_eq!(tickets(home.path()), 0);
        click(&mut ada, |hud| hud.play_again);
        click(&mut ben, |hud| hud.play_again);
        assert_plays_again(&mut ada, &mut ben, place);
    }
}

/// The news of the comeback and the sign of the pause that stands then are both to be read, and whoever
/// comes back into it can leave.
#[test]
fn a_comeback_into_a_pause_is_told_beside_the_sign_of_the_pause() {
    let home = tempfile::tempdir().unwrap();
    let boots = [(); 2].map(|()| boot_with_tickets(home.path()));
    let [ada, ben] = boots;
    let (mut ada, ben) = playing_from(ada, ben);
    crash(ben);
    until(&mut [&mut ada], "an interruption", |all| {
        session(all[0]).unwrap().outage_left().is_some()
    });
    let mut screens = ada.app.world_mut().resource_mut::<NetScreens>();
    screens.set_paused(true);
    let mut ben = restart(&mut ada, home.path());
    go_back(&mut ada, &mut ben);
    let is_paused = |client: &Harness| {
        let sign = net(client).match_sign();
        sign.is_some_and(|sign| sign.title == "Paused")
    };
    until(&mut [&mut ada, &mut ben], "the notice", |all| {
        let notices = all[0].app.world().resource::<MatchNotices>();
        let told = notices.lines().any(|line| line.starts_with("Ben is back."));
        told && is_paused(all[0])
    });
    for (width, height) in [(1280.0, 720.0), (1024.0, 768.0), (640.0, 480.0)] {
        let world = ada.app.world_mut();
        let mut windows = world.query::<&mut Window>();
        windows.single_mut(world).resolution.set(width, height);
        // One frame for the new size, one for the sign to know its own.
        ada.step(3);
        let sign = ada.app.world().resource::<NetGeometry>().sign.unwrap();
        let notices = hud(&ada).match_notices.unwrap();
        assert!(!notices.intersects(sign), "{notices:?} covers {sign:?}");
        let panel = hud(&ada).bottom.unwrap();
        assert!(!notices.intersects(panel), "{notices:?} covers {panel:?}");
    }
    until(&mut [&mut ada, &mut ben], "a button to leave", |all| {
        let geometry = all[1].app.world().resource::<NetGeometry>();
        geometry.ready && geometry.buttons[NetButton::Leave as usize].is_some()
    });
    assert!(is_paused(&ben));
}

/// The host opens both families as in play, and Ben comes over IPv6. After Ada's crash her port is open
/// in that family alone, so the next match has to open the other one again.
#[test]
fn a_host_on_both_families_comes_back_over_ipv6_and_hosts_on_both_again() {
    if let Err(error) = UdpSocket::bind("[::1]:0") {
        println!("left out: this computer has no IPv6 ({error})");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let [mut ada, mut ben] = [(); 2].map(|()| boot_with_tickets(home.path()));
    ada.app.world_mut().resource_mut::<NetTrial>().host_address = Some("[::]:0".parse().unwrap());
    let place = host(&mut ada);
    let [ipv4, ipv6] =
        ["127.0.0.1", "::1"].map(|ip| SocketAddr::new(ip.parse().unwrap(), place.port()));
    agree(&mut ada, &mut ben, ipv6);
    play(&mut [&mut ada, &mut ben], 100, usize::MAX);
    crash(ada);
    let mut ada = restart(&mut ben, home.path());
    go_back(&mut ben, &mut ada);
    let ran = play(&mut [&mut ada, &mut ben], 150, 20);
    assert_equal_worlds(&ran, 150);

    assert_eq!(decide(&mut ada, &mut ben), place);
    click(&mut ada, |hud| hud.play_again);
    click(&mut ben, |hud| hud.play_again);
    assert_plays_again(&mut ada, &mut ben, place);
    UdpSocket::bind(("0.0.0.0", ipv4.port())).expect_err("the port is open in IPv4 as well");
}

/// The control groups are set and recalled with their keys, on either side of a crash.
#[test]
fn a_player_who_comes_back_has_the_control_groups_and_the_camera_of_before() {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let (mut ada, mut ben) = playing_from(ada, ben);
    let home = homes[1].path();
    let player = session(&ben).unwrap().local_slot().unwrap().id();
    let units = ben.world().entities.values();
    let own: Vec<EntityId> = units
        .filter(|unit| unit.owner == player && !unit.is_hidden())
        .map(|unit| unit.id)
        .take(4)
        .collect();
    assert_eq!(own.len(), 4);
    for (key, members) in [(KeyCode::Digit4, &own[..1]), (KeyCode::Digit7, &own[1..])] {
        let mut selection = ben.app.world_mut().resource_mut::<BattleSelection>();
        selection.clear();
        selection.extend(members.iter().copied());
        ben.with_key_held(KeyCode::ControlLeft, |ben| ben.tap_key(key));
    }
    let view = |ben: &mut Harness| {
        let mut cameras = ben.app.world_mut().query::<&RtsCamera>();
        let camera = cameras.single(ben.app.world());
        (camera.target, camera.distance)
    };
    let place = Vec2::new(30.0, 34.0);
    let mut cameras = ben.app.world_mut().query::<&mut RtsCamera>();
    let mut camera = cameras.single_mut(ben.app.world_mut());
    // Nearer than a match opens with, as the wheel does.
    (camera.target, camera.distance) = (place, 14.0);
    ben.step(1);
    let saved = view(&mut ben);
    ben.with_key_held(KeyCode::ControlLeft, |ben| ben.tap_key(KeyCode::F3));
    let mut camera = cameras.single_mut(ben.app.world_mut());
    camera.target = place + Vec2::new(6.0, 4.0);
    ben.step(1);
    let before = view(&mut ben);
    assert!(before.0.distance(saved.0) > 3.0, "{before:?}");
    // A fixed part, a count for each group, the four units and one saved place of four.
    let full = 9 + 12 + 10 * 2 + 4 * 4 + 4 + 12 + 8;
    until(&mut [&mut ada, &mut ben], "the groups' file", |_| {
        let files = kept_files(home, "groups");
        files.iter().any(|it| it.metadata().unwrap().len() == full)
    });
    // Longer than the time between two writes, for the camera.
    play(&mut [&mut ada, &mut ben], 60, usize::MAX);
    until(&mut [&mut ada, &mut ben], "the end of a write", |_| {
        kept_files(home, "part").is_empty()
    });

    crash(ben);
    let mut ben = restart(&mut ada, home);
    go_back(&mut ada, &mut ben);
    play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_eq!(view(&mut ben), before);
    assert_eq!(ben.selection().ids(), []);
    ben.tap_key(KeyCode::Digit4);
    assert_eq!(ben.selection().ids(), &own[..1]);
    ben.tap_key(KeyCode::Digit7);
    assert_eq!(ben.selection().ids(), &own[1..]);
    ben.tap_key(KeyCode::F3);
    assert_eq!(view(&mut ben), saved);
    assert_eq!(kept_files(home, "groups").len(), 1, "for another crash");

    decide(&mut ada, &mut ben);
    until(&mut [&mut ada, &mut ben], "an empty folder", |_| {
        kept_files(home, "groups").is_empty()
    });
    assert_eq!(tickets(home), 0);
}

/// Two clients with a ticket each in a folder of their own, after Ben's game has crashed.
fn crashed_guest() -> (Harness, [tempfile::TempDir; 2]) {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let (ada, ben) = playing_from(ada, ben);
    crash(ben);
    assert_eq!(tickets(homes[1].path()), 1);
    (ada, homes)
}

fn is_on_choices(harness: &Harness) -> bool {
    let start = harness.app.world().resource::<SetupGeometry>().start;
    start.is_some() && !net(harness).is_on()
}

/// What a player reads who looks for the other one to come back into their match.
fn searching_words(harness: &Harness) -> String {
    let sign = net(harness).lobby_sign(&setup(harness).content);
    sign.map_or_else(String::new, |sign| sign.lines.join("\n"))
}

/// Lets `client`, who looks for a partner who does not answer, do so for 40 seconds.
fn look_in_vain(client: &mut Harness) {
    press(client, NetButton::GoBack);
    until(&mut [client], "a socket", |all| session(all[0]).is_some());
    client.step(1_000);
    let words = searching_words(client);
    assert!(words.contains("it waits for you for up to "), "{words}");
    assert!(words.contains("Nobody has answered yet."), "{words}");
}

/// The partner's computer sleeps. Whoever comes back looks for it for 40 seconds, cancels, looks again,
/// and the match goes on where it stood, for either side.
#[test]
fn a_partner_who_does_not_answer_is_looked_for_until_the_player_cancels() {
    for lost in [0, 1] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let (ada, ben) = playing_from(ada, ben);
        let (crashed, mut partner) = if lost == 0 { (ada, ben) } else { (ben, ada) };
        crash(crashed);
        let home = homes[lost].path();
        let mut idle = boot(&assets());
        let mut back = restart(&mut idle, home);
        look_in_vain(&mut back);
        press(&mut back, NetButton::Cancel);
        back.step(3);
        assert!(net(&back).offers_way_back(), "offered again at once");
        assert_eq!((failure(&back), tickets(home)), ("", 1));
        look_in_vain(&mut back);
        until(&mut [&mut partner, &mut back], "the match again", |all| {
            matches!(net(all[1]).view(), NetView::Playing(_))
        });
        let ran = play(&mut [&mut partner, &mut back], 50, usize::MAX);
        assert_equal_worlds(&ran, 50);
    }
}

#[test]
fn a_search_ends_when_the_partner_cannot_wait_any_longer() {
    let (_ada, [_, home]) = crashed_guest();
    let mut idle = boot(&assets());
    let mut ben = restart(&mut idle, home.path());
    look_in_vain(&mut ben);
    let ticket = kept_files(home.path(), "ticket").remove(0);
    let file = std::fs::File::options().write(true).open(ticket).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    file.set_modified(long_ago).unwrap();
    ben.step(3);
    assert!(is_on_choices(&ben));
    let words = "The connection to Ada was lost for too long. The match has no winner.";
    assert_eq!(failure(&ben), words);
    assert_eq!(tickets(home.path()), 0);
}

/// The internet between a guest and the home of a host, which has one of two addresses, or for a while
/// none. A thread passes on what goes over the one it has.
struct MovingHome {
    addresses: [SocketAddr; 2],
    now: Arc<AtomicUsize>,
    is_open: Arc<AtomicBool>,
}

impl MovingHome {
    fn new(host: SocketAddr) -> Self {
        Self::moving_to(LOCAL, host)
    }

    /// A home whose second address is of the family of `second`.
    fn moving_to(second: &str, host: SocketAddr) -> Self {
        let socket = |address| {
            let socket = UdpSocket::bind(address).unwrap();
            socket.set_nonblocking(true).unwrap();
            socket
        };
        let (doors, outside) = ([socket(LOCAL), socket(second)], socket(LOCAL));
        let addresses = doors.each_ref().map(|door| door.local_addr().unwrap());
        let now = Arc::new(AtomicUsize::new(0));
        let is_open = Arc::new(AtomicBool::new(true));
        let (at, runs) = (Arc::clone(&now), Arc::clone(&is_open));
        std::thread::spawn(move || {
            let mut buffer = [0; 2_048];
            // The guest's router lets in only what comes from where the guest has written to.
            let mut guests = [None; 2];
            while runs.load(Ordering::Relaxed) {
                let now = at.load(Ordering::Relaxed);
                for (place, door) in doors.iter().enumerate() {
                    while let Ok((length, guest)) = door.recv_from(&mut buffer) {
                        guests[place] = Some(guest);
                        if place == now {
                            outside.send_to(&buffer[..length], host).ok();
                        }
                    }
                }
                while let Ok((length, _)) = outside.recv_from(&mut buffer) {
                    if let Some(Some(guest)) = guests.get(now) {
                        doors[now].send_to(&buffer[..length], guest).ok();
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Self {
            addresses,
            now,
            is_open,
        }
    }

    /// Cuts the home off until it [moves](Self::move_away).
    fn cut_off(&self) {
        self.now.store(2, Ordering::Relaxed);
    }

    fn move_away(&self) {
        self.now.store(1, Ordering::Relaxed);
    }

    /// Has it again at the address it had at first.
    fn move_back(&self) {
        self.now.store(0, Ordering::Relaxed);
    }
}

impl Drop for MovingHome {
    fn drop(&mut self) {
        self.is_open.store(false, Ordering::Relaxed);
    }
}

/// Presses Enter in the field of a sign once its buttons take a press.
fn enter_address(client: &mut Harness) {
    client.step(1);
    until(&mut [client], "a field to type in", |all| {
        let geometry = all[0].app.world().resource::<NetGeometry>();
        geometry.ready && geometry.address.is_some()
    });
    let field = client.app.world().resource::<NetGeometry>().address;
    let center = field.expect("the sign has a field").center();
    client.click(MouseButton::Left, Vec2::new(center.x, center.y));
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.queue_typed(KeyCode::Enter, Key::Enter, state);
        client.step(1);
    }
}

fn type_host_address(client: &mut Harness, address: &str) {
    let mut screens = client.app.world_mut().resource_mut::<NetScreens>();
    screens.host_address = address.into();
}

/// The host's address changes in the middle of the match. The guest types the new one over the
/// standing match. Then it changes once more while the guest's game is closed, which comes back after a
/// wrong address.
#[test]
fn a_guest_goes_on_with_a_host_whose_address_has_changed() {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let [mut ada, mut ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let target = host(&mut ada);
    let first = MovingHome::new(target);
    agree(&mut ada, &mut ben, first.addresses[0]);
    play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    let at_start = kept_files(homes[1].path(), "ticket");
    assert_eq!(at_start.len(), 1);
    first.move_away();
    let asks = |all: &[&mut Harness]| {
        let sign = net(all[1]).match_sign();
        sign.is_some_and(|sign| sign.buttons.contains(&NetButton::Seek))
    };
    until(&mut [&mut ada, &mut ben], "the field", asks);
    let old = first.addresses[0].to_string();
    assert_eq!(net(&ben).host_address, old);
    let new = first.addresses[1];
    type_host_address(&mut ben, &new.to_string());
    enter_address(&mut ben);
    let goes_on = |all: &[&mut Harness]| all.iter().all(|it| standing_words(it).is_empty());
    until(&mut [&mut ada, &mut ben], "the match again", goes_on);
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);

    // The ticket is written anew with the address of now, as another file. The running game locks it,
    // which on Windows keeps everybody else from reading it: what it says shows after the crash.
    let is_anew = |_: &[&mut Harness]| {
        let now = kept_files(homes[1].path(), "ticket");
        now.len() == 1 && now != at_start
    };
    until(&mut [&mut ada, &mut ben], "another ticket", is_anew);
    crash(ben);
    drop(first);
    let second = MovingHome::new(target);
    let mut ben = restart(&mut ada, homes[1].path());
    assert_eq!(net(&ben).host_address, new.to_string());
    let nobody = UdpSocket::bind(LOCAL).unwrap();
    let wrong = nobody.local_addr().unwrap().to_string();
    type_host_address(&mut ben, &wrong);
    enter_address(&mut ben);
    until(&mut [&mut ada, &mut ben], "a hint", |all| {
        searching_words(all[1]).contains("press \"Cancel\" and type it into the field")
    });
    press(&mut ben, NetButton::Cancel);
    until(&mut [&mut ada, &mut ben], "another offer", |all| {
        net(all[1]).offers_way_back() && all[1].app.world().resource::<NetGeometry>().ready
    });
    assert_eq!(net(&ben).host_address, wrong, "to be corrected");
    type_host_address(&mut ben, &second.addresses[0].to_string());
    go_back(&mut ada, &mut ben);
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
}

/// The name the guest knows the host's home by.
const NAME: &str = "ada.example:7250";

/// Has `client` ask a name server that answers with `numbers` as they are then.
fn name_server(client: &mut Harness, numbers: &Arc<Mutex<Vec<SocketAddr>>>) {
    let numbers = Arc::clone(numbers);
    let names = NameServer::of(move |_, _| Ok(numbers.lock().unwrap().clone()));
    client.app.insert_resource(names);
}

/// Two clients in a match whose guest has joined by [`NAME`], and what that stands for.
fn playing_by_name(
    homes: &[tempfile::TempDir; 2],
) -> ([Harness; 2], MovingHome, Arc<Mutex<Vec<SocketAddr>>>) {
    let [mut ada, mut ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let home = MovingHome::new(host(&mut ada));
    let numbers = Arc::new(Mutex::new(vec![home.addresses[0]]));
    name_server(&mut ben, &numbers);
    ask(&mut ben, Pane::Join, "Ben", NAME);
    until(&mut [&mut ada, &mut ben], "a question", |all| {
        net(all[0]).question().is_some()
    });
    press(&mut ada, NetButton::Accept);
    play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    ([ada, ben], home, numbers)
}

/// The host is cut off, and the name stands for where it was: nobody is found there before it is heard
/// again.
#[test]
fn a_guest_reads_that_a_name_still_leads_to_the_old_address() {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let ([mut ada, mut ben], home, _) = playing_by_name(&homes);
    home.cut_off();
    until(&mut [&mut ada, &mut ben], "the field", |all| {
        let sign = net(all[1]).match_sign();
        sign.is_some_and(|sign| sign.buttons.contains(&NetButton::Seek))
    });
    assert_eq!(net(&ben).host_address, NAME);
    press(&mut ben, NetButton::Seek);
    let line = "The name ada.example still leads to the address where Ada was before.";
    until(&mut [&mut ada, &mut ben], "how it stands", |all| {
        standing_words(all[1]).contains(line)
    });
    ben.step(25);
    assert!(standing_words(&ben).contains(line), "and nobody is found");
    home.move_back();
    until(&mut [&mut ada, &mut ben], "the match again", |all| {
        all.iter().all(|it| standing_words(it).is_empty())
    });
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
    assert_eq!(net(&ben).host_address, NAME);
}

/// The host moves in the middle of a match, and once more while the guest's game is closed. Each time the
/// name lags behind it and nobody types or presses anything over the standing match.
#[test]
fn a_guest_who_joined_by_a_name_finds_a_host_that_moved_by_itself() {
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let ([mut ada, mut ben], home, numbers) = playing_by_name(&homes);
    home.move_away();
    let lags = |all: &[&mut Harness]| standing_words(all[1]).contains("still leads to the address");
    until(&mut [&mut ada, &mut ben], "how it stands", lags);
    *numbers.lock().unwrap() = vec![home.addresses[1]];
    until(&mut [&mut ada, &mut ben], "the match again", |all| {
        all.iter().all(|it| standing_words(it).is_empty())
    });
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
    assert_eq!(net(&ben).host_address, NAME);

    crash(ben);
    home.move_back();
    let mut ben = restart(&mut ada, homes[1].path());
    name_server(&mut ben, &numbers);
    press(&mut ben, NetButton::GoBack);
    until(&mut [&mut ada, &mut ben], "the search", |all| {
        let sign = net(all[1]).lobby_sign(&setup(all[1]).content);
        sign.is_some_and(|sign| sign.lines.join(" ").contains("ada.example"))
    });
    *numbers.lock().unwrap() = vec![home.addresses[0]];
    until(&mut [&mut ada, &mut ben], "the match once more", |all| {
        matches!(net(all[1]).view(), NetView::Playing(_))
    });
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
}

#[test]
fn a_match_that_is_over_or_given_up_is_not_offered_again() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut ben = restart(&mut ada, home.path());
    // Before that a leave would give the match to Ben.
    until(&mut [&mut ada], "an interruption", |all| {
        session(all[0]).unwrap().outage_left().is_some()
    });
    let mut screen = ada.app.world_mut().resource_mut::<SkirmishSetup>();
    screen.request_open();
    ada.step(2);
    press(&mut ben, NetButton::GoBack);
    until(&mut [&mut ada, &mut ben], "the end of the try", |all| {
        is_on_choices(all[1])
    });
    assert_eq!(
        failure(&ben),
        "Ada left the match before you were back. It has no winner."
    );
    assert_eq!(tickets(home.path()), 0);
}

/// The tone of what `harness`'s setup screen says.
fn tone(harness: &Harness) -> Option<Tone> {
    setup(harness).notice.as_ref().map(Notice::tone)
}

/// Has `back`, whose game was closed, ask for its match, and returns what it reads in place of it.
fn reads_on_the_way_back(partner: &mut Harness, back: &mut Harness) -> String {
    press(back, NetButton::GoBack);
    until(&mut [partner, back], "the end of the try", |all| {
        is_on_choices(all[1])
    });
    failure(back).to_owned()
}

/// Ada's world goes wrong in a tick that Ben's game does not live to compare. The world that Ben's next
/// game rebuilds shows it, and both sides read and write down what they would have in a running match.
#[test]
fn a_rebuilt_world_that_differs_is_written_down_on_both_sides() {
    let records = tempfile::tempdir().unwrap();
    let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let [mut ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
    let is_recorded = |client: &mut Harness| {
        client.app.world_mut().resource_mut::<NetTrial>().record_to = Some(records.path().into());
    };
    is_recorded(&mut ada);
    let (mut ada, mut ben) = playing_from(ada, ben);
    // Ada already has the turn for the next tick, and Ben's game has not run it.
    until(&mut [&mut ada, &mut ben], "equal ticks", |all| {
        all[0].world().current_tick == all[1].world().current_tick
    });
    let healthy = ada.world().current_tick;
    shift_a_unit(&mut ada);
    until(&mut [&mut ada], "a tick without Ben", |all| {
        all[0].world().current_tick > healthy
    });
    assert!(!net(&ada).is_over());
    crash(ben);

    let mut ben = restart(&mut ada, homes[1].path());
    is_recorded(&mut ben);
    let bens_words = reads_on_the_way_back(&mut ada, &mut ben);
    until(&mut [&mut ada, &mut ben], "the news", |all| {
        net(all[0]).is_over()
    });
    let adas = net(&ada).match_sign().unwrap();
    let files = std::fs::read_dir(records.path()).unwrap().count();
    assert_eq!(adas.title, "The two games no longer agree");
    assert!(
        bens_words.starts_with("The two games no longer agree. The match with Ada has no winner."),
        "{bens_words}"
    );
    assert_eq!(files, 2);
    for home in &homes {
        assert_eq!(tickets(home.path()), 0);
    }
    let read = |words: &str| {
        let (_, path) = words.split_once("The match is recorded in ").unwrap();
        MatchRecord::read(Path::new(path)).unwrap()
    };
    let records = [read(adas.lines.last().unwrap()), read(&bens_words)];
    let [ours, theirs] = records.each_ref().map(|record| record.desync.unwrap());
    assert_eq!(
        (ours.tick, ours.ours, ours.theirs),
        (theirs.tick, theirs.theirs, theirs.ours)
    );
    assert_eq!(records[1].ticks.len(), theirs.tick.0 as usize);

    // The file of the one who stayed holds the tick in which it began.
    let [adas_run, bens_run] = records
        .each_ref()
        .map(|record| replay(record, &assets()).unwrap());
    let ticks = theirs.tick.0;
    assert_eq!(bens_run.outcome, Outcome::Matches { ticks });
    assert_eq!(bens_run.parts, Some(Vec::new()));
    let first = sim_types::Tick(healthy + 1);
    assert!(matches!(adas_run.outcome, Outcome::Differs { tick, .. } if tick == first));
    let parts = adas_run.parts.unwrap();
    assert!(parts
        .iter()
        .any(|part| part.as_str() == "units and structures"));
}

/// Ben's game crashes when Ada's already has the turn with their surrender, so that the match ends
/// without them. Ben reads so while Ada looks at the result, and as well while Ada waits for another
/// guest.
#[test]
fn a_player_whose_match_ended_without_them_reads_who_won() {
    for goes_on in [false, true] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let (mut ada, mut ben) = playing_from(ada, ben);
        surrender(&mut ben);
        // The next tick sends the surrender, which takes effect some ticks later. By then the game is
        // gone: one that came to the end itself would have put its ticket away.
        let given = ben.world().current_tick;
        until(
            &mut [&mut ada, &mut ben],
            "the surrender under way",
            |all| all[1].world().current_tick > given,
        );
        assert_eq!(verdict(&ben), None);
        assert_eq!(tickets(homes[1].path()), 1);
        crash(ben);
        until(&mut [&mut ada], "the verdict", |all| {
            verdict(all[0]) == Some(ViewerResult::Victory)
        });
        ada.step(2);
        if goes_on {
            let mut screen = ada.app.world_mut().resource_mut::<SkirmishSetup>();
            screen.request_open();
            until(&mut [&mut ada], "the choices", |all| is_on_choices(all[0]));
            host(&mut ada);
        }
        let mut ben = restart(&mut ada, homes[1].path());
        assert_eq!(
            reads_on_the_way_back(&mut ada, &mut ben),
            "Ada's game says that Ada won the match: you surrendered."
        );
        assert_eq!(tone(&ben), Some(Tone::Result));
        assert_eq!(tickets(homes[1].path()), 0);
    }
}

/// One computer stands still for some seconds. The other player closes the window meanwhile, which gives
/// the interrupted match up and leaves the ticket. The first one reads so, goes back to the setup screen, and
/// can still say how the match ended, host or guest, until they turn to another match.
#[test]
fn a_player_who_was_told_that_the_other_gave_up_still_answers_from_the_setup_screen() {
    for (host_closes, hosts_again) in [(false, false), (true, false), (false, true)] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let (ada, ben) = playing_from(ada, ben);
        let (mut stays, mut closes, home, [own, name]) = if host_closes {
            (ben, ada, homes[0].path(), ["Ben", "Ada"])
        } else {
            (ada, ben, homes[1].path(), ["Ada", "Ben"])
        };
        let place = address(&stays).unwrap();
        until(&mut [&mut closes], "an interruption", |all| {
            session(all[0]).unwrap().outage_left().is_some()
        });
        close(&mut closes);
        drop(closes);
        assert_eq!(tickets(home), 1);
        until(&mut [&mut stays], "the news", |all| net(all[0]).is_over());
        let sign = net(&stays).match_sign().unwrap();
        assert_eq!(sign.title, format!("{name} left the match"));
        let mut screen = stays.app.world_mut().resource_mut::<SkirmishSetup>();
        screen.request_open();
        until(&mut [&mut stays], "the choices", |all| {
            is_on_choices(all[0])
        });
        // Long enough for all that is said without being asked.
        stays.step(60);
        let waits = |client: &Harness| !client.app.world().resource::<Farewells>().is_empty();
        assert!(waits(&stays), "it can be asked");
        if hosts_again {
            stays
                .app
                .world_mut()
                .resource_mut::<NetTrial>()
                .host_address = Some(place);
            assert_eq!(host(&mut stays), place);
            assert!(!waits(&stays));
        }
        let mut back = restart(&mut stays, home);
        if hosts_again {
            press(&mut back, NetButton::GoBack);
            until(&mut [&mut stays, &mut back], "no answer", |all| {
                searching_words(all[1]).contains("Nobody has answered yet.")
            });
            assert!(net(&stays).is_on(), "it waits for a guest");
            continue;
        }
        let words = reads_on_the_way_back(&mut stays, &mut back);
        assert_eq!(
            words,
            format!("You left the match with {own} while it was interrupted. It has no winner.")
        );
        assert_eq!(tone(&back), Some(Tone::Result));
        assert_eq!(tickets(home), 0);
    }
}

/// Neither game has the match any more, and each player reads so.
#[test]
fn two_players_who_both_come_back_read_that_the_match_is_lost() {
    let (ada, homes) = crashed_guest();
    crash(ada);
    let mut idle = boot(&assets());
    let mut both = [0, 1].map(|side| restart(&mut idle, homes[side].path()));
    for client in &mut both {
        press(client, NetButton::GoBack);
    }
    let [ada, ben] = &mut both;
    until(&mut [ada, ben], "the end of both tries", |all| {
        all.iter().all(|client| is_on_choices(client))
    });
    for (client, peer) in both.iter().zip(["Ben", "Ada"]) {
        assert_eq!(
            failure(client),
            format!("Your game and {peer}'s were both closed. The match cannot go on and has no winner.")
        );
        assert_eq!(tone(client), Some(Tone::Result));
    }
    for home in homes {
        assert_eq!(tickets(home.path()), 0);
    }
}

/// Clicks in the middle of `place`.
fn click_in(harness: &mut Harness, place: Option<bevy_egui::egui::Rect>) {
    let center = place.expect("it must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
    harness.step(2);
}

#[test]
fn a_match_against_the_computer_leaves_the_offer_until_its_time_is_over() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut ben = restart(&mut ada, home.path());
    let places = |ben: &Harness| {
        let geometry = ben.app.world().resource::<SetupGeometry>();
        (geometry.start, geometry.offer, geometry.own.clone())
    };
    press(&mut ben, NetButton::Setup);
    ben.step(2);
    assert!(is_on_choices(&ben));
    let start = places(&ben).0;
    click_in(&mut ben, start);
    until(&mut [&mut ben], "the match against the computer", |all| {
        setup(all[0]).phase() == SetupPhase::Closed
    });
    ben.step(5);
    assert_eq!(tickets(home.path()), 1);
    ben.app
        .world_mut()
        .resource_mut::<SkirmishSetup>()
        .request_open();
    until(&mut [&mut ben], "the way to the offer", |all| {
        places(all[0]).1.is_some()
    });
    let show = places(&ben).1;
    click_in(&mut ben, show);
    assert!(net(&ben).offers_way_back());

    let ticket = kept_files(home.path(), "ticket").remove(0);
    let file = std::fs::File::options().write(true).open(ticket).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    file.set_modified(long_ago).unwrap();
    ben.step(3);
    assert!(is_on_choices(&ben));
    assert!(failure(&ben).contains("match with Ada has run out"));
    assert_eq!(tone(&ben), Some(Tone::Result));
    assert_eq!(tickets(home.path()), 0);
    // It is said once, and goes when the player picks something.
    let other = places(&ben).2;
    for place in other {
        click_in(&mut ben, Some(place));
    }
    assert_eq!(failure(&ben), "");
}

/// Waits until `partner` reads that `name` gave the match up, while `lost` goes on, and until
/// `lost` knows that it was read.
fn reads_of_giving_up(partner: &mut Harness, lost: &mut Harness, name: &str) {
    until(&mut [partner, lost], "the news", |all| {
        net(all[0]).is_over() && all[1].app.world().resource::<Farewells>().is_empty()
    });
    let sign = net(partner).match_sign().unwrap();
    assert_eq!(sign.title, format!("{name} left the match"));
    assert!(sign.lines.iter().any(|line| line.contains("no winner")));
}

/// Whoever gives the match up can host on the port of the closed game at once, and the other
/// player reads of it meanwhile.
#[test]
fn a_match_given_up_is_over_for_the_other_player_too() {
    for host_crashes in [false, true] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let (ada, ben) = playing_from(ada, ben);
        let (mut partner, lost, home, name) = if host_crashes {
            (ben, ada, homes[0].path(), "Ada")
        } else {
            (ada, ben, homes[1].path(), "Ben")
        };
        let own = address(&lost).unwrap();
        crash(lost);
        let mut lost = restart(&mut partner, home);
        press(&mut lost, NetButton::GiveUp);
        press(&mut lost, NetButton::Keep);
        assert_eq!(tickets(home), 1);
        press(&mut lost, NetButton::GiveUp);
        press(&mut lost, NetButton::YesGiveUp);
        lost.step(2);
        assert!(is_on_choices(&lost));
        assert_eq!(tickets(home), 0);
        lost.app.world_mut().resource_mut::<NetTrial>().host_address = Some(own);
        assert_eq!(host(&mut lost), own);
        // The socket is the next match's, which carries the news.
        assert!(lost.app.world().resource::<Farewells>().is_empty());
        reads_of_giving_up(&mut partner, &mut lost, name);
        assert_eq!(failure(&lost), "");
        assert!(net(&lost).is_on(), "it still waits for a guest");
    }
}

/// The host's address has changed while the guest's game was closed. The guest types the new one, in
/// either family, and gives the match up.
#[test]
fn a_host_that_moved_hears_that_the_match_is_given_up() {
    let mut families = vec![LOCAL];
    match UdpSocket::bind("[::1]:0") {
        Ok(_) => families.push("[::1]:0"),
        Err(error) => println!("IPv6 is left out: this computer has none ({error})"),
    }
    for family in families {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [mut ada, mut ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let home = MovingHome::moving_to(family, host(&mut ada));
        agree(&mut ada, &mut ben, home.addresses[0]);
        play(&mut [&mut ada, &mut ben], 50, usize::MAX);
        crash(ben);
        home.move_away();
        let mut ben = restart(&mut ada, homes[1].path());
        type_host_address(&mut ben, &home.addresses[1].to_string());
        press(&mut ben, NetButton::GiveUp);
        press(&mut ben, NetButton::YesGiveUp);
        until(&mut [&mut ada, &mut ben], "the news", |all| {
            net(all[0]).is_over()
        });
        assert_eq!(net(&ada).match_sign().unwrap().title, "Ben left the match");
    }
}

/// Whoever is at the wrong address gets the word that gives the match up and nothing else.
#[test]
fn a_host_that_did_not_move_hears_of_giving_up_whatever_address_was_typed() {
    let stranger = UdpSocket::bind(LOCAL).unwrap();
    stranger.set_nonblocking(true).unwrap();
    let wrong = stranger.local_addr().unwrap().to_string();
    for typed in [wrong.as_str(), "http://ada", "nobody.invalid"] {
        let (mut ada, [_, home]) = crashed_guest();
        let mut ben = restart(&mut ada, home.path());
        type_host_address(&mut ben, typed);
        press(&mut ben, NetButton::GiveUp);
        press(&mut ben, NetButton::YesGiveUp);
        until(&mut [&mut ada, &mut ben], "the news", |all| {
            net(all[0]).is_over()
        });
        assert_eq!(net(&ada).match_sign().unwrap().title, "Ben left the match");
    }
    let mut buffer = [0; 2_048];
    let heard: Vec<_> = std::iter::from_fn(|| {
        stranger
            .recv(&mut buffer)
            .ok()
            .map(|it| buffer[..it].to_vec())
    })
    .collect();
    let word = heard.first().expect("the word that gives the match up");
    assert!(heard.iter().all(|it| it == word), "{heard:?}");
}

/// The host is cut off when the guest, who looks for it at the new address too, leaves the standing match
/// or the way back into it. The first words are lost, and the host is at that address a moment later.
#[test]
fn a_host_that_moved_hears_that_the_guest_left_while_looking_for_it() {
    for is_closed in [false, true] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [mut ada, mut ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let home = MovingHome::new(host(&mut ada));
        agree(&mut ada, &mut ben, home.addresses[0]);
        play(&mut [&mut ada, &mut ben], 50, usize::MAX);
        home.cut_off();
        let new = home.addresses[1].to_string();
        if is_closed {
            crash(ben);
            ben = restart(&mut ada, homes[1].path());
            type_host_address(&mut ben, &new);
            press(&mut ben, NetButton::GoBack);
            until(&mut [&mut ada, &mut ben], "the way back", |all| {
                address(all[1]).is_some()
            });
        } else {
            until(&mut [&mut ada, &mut ben], "the field", |all| {
                let sign = net(all[1]).match_sign();
                sign.is_some_and(|sign| sign.buttons.contains(&NetButton::Seek))
            });
            type_host_address(&mut ben, &new);
            press(&mut ben, NetButton::Seek);
        }
        ben.step(5);
        assert!(net(&ben).is_on());
        ben.app.world_mut().resource_mut::<NetScreens>().leave();
        ben.step(5);
        assert!(!net(&ben).is_on());
        std::thread::sleep(Duration::from_millis(100));
        home.move_away();
        until(&mut [&mut ada, &mut ben], "the news", |all| {
            net(all[0]).is_over()
        });
        assert_eq!(net(&ada).match_sign().unwrap().title, "Ben left the match");
    }
}

/// Something else has the port of the closed game. A match given up is told from another port once
/// the window closes, and one that is gone back into goes on from another port after a while.
#[test]
fn a_port_that_stays_taken_keeps_nobody_from_going_back_or_giving_up() {
    for gives_up in [true, false] {
        let homes = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [ada, ben] = [0, 1].map(|side| boot_with_tickets(homes[side].path()));
        let (mut ada, ben) = playing_from(ada, ben);
        let own = address(&ben).unwrap();
        crash(ben);
        let _holder = UdpSocket::bind(own).unwrap();
        let mut ben = restart(&mut ada, homes[1].path());
        if gives_up {
            press(&mut ben, NetButton::GiveUp);
            press(&mut ben, NetButton::YesGiveUp);
            ben.step(2);
            assert!(!ben.app.world().resource::<Farewells>().is_empty());
            close(&mut ben);
            until(&mut [&mut ada], "the news", |all| net(all[0]).is_over());
            assert_eq!(net(&ada).match_sign().unwrap().title, "Ben left the match");
        } else {
            go_back(&mut ada, &mut ben);
            assert_ne!(address(&ben).unwrap(), own);
            let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
            assert_equal_worlds(&ran, 50);
        }
    }
}

#[test]
fn a_player_on_the_way_back_can_give_up_before_an_answer_and_while_the_map_loads() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut ben = restart(&mut ada, home.path());
    press(&mut ben, NetButton::GoBack);
    press(&mut ben, NetButton::Cancel);
    assert_eq!(tickets(home.path()), 1);
    press(&mut ben, NetButton::GiveUp);
    press(&mut ben, NetButton::YesGiveUp);
    ben.step(2);
    assert!(is_on_choices(&ben));
    assert_eq!(tickets(home.path()), 0);
    reads_of_giving_up(&mut ada, &mut ben, "Ben");

    let (mut ada, [_, home]) = crashed_guest();
    let mut ben = restart(&mut ada, home.path());
    ben.app.world_mut().resource_mut::<MatchLoad>().hold(true);
    press(&mut ben, NetButton::GoBack);
    until(&mut [&mut ada, &mut ben], "the loading screen", |all| {
        loading(all[1]).back.is_some() && loading(all[1]).ready
    });
    let center = loading(&ben).back.unwrap().center();
    ben.click(MouseButton::Left, Vec2::new(center.x, center.y));
    press(&mut ben, NetButton::YesLeave);
    until(&mut [&mut ada, &mut ben], "the news", |all| {
        net(all[0]).is_over() && is_on_choices(all[1])
    });
    assert_eq!(tickets(home.path()), 0);
    let sign = net(&ada).match_sign().unwrap();
    assert_eq!(sign.title, "Ben left the match");
}

#[test]
fn a_match_on_another_map_is_not_entered() {
    let (mut ada, [_, home]) = crashed_guest();
    let map = &ada.app.world().resource::<BattleDefinition>().scenario.map;
    let root = root_without_map(&map.clone());
    let mut ben = boot(root.path());
    ben.app.insert_resource(TicketFolder::within(home.path()));
    until(&mut [&mut ada, &mut ben], "an offer", |all| {
        all[1].app.world().resource::<NetGeometry>().ready
    });
    press(&mut ben, NetButton::GoBack);
    until(&mut [&mut ada, &mut ben], "the reason", |all| {
        is_on_choices(all[1])
    });
    assert!(
        failure(&ben).contains("is missing here"),
        "{}",
        failure(&ben)
    );
    assert_eq!(tickets(home.path()), 0);
}

/// Another version of the game than the one Ben played with, with his tickets.
fn boot_other_version(home: &Path) -> Harness {
    let rules = std::fs::read_to_string(assets().join("catalog/match_rules.ron")).unwrap();
    let root = root_with_catalog_files(&[("match_rules.ron", format!("{rules}\n// new\n"))]);
    let mut harness = boot(root.path());
    harness.app.insert_resource(TicketFolder::within(home));
    until(&mut [&mut harness], "the sign", |all| {
        net(all[0]).offers_way_back() && all[0].app.world().resource::<NetGeometry>().ready
    });
    let screen = harness.app.world().resource::<SkirmishSetup>();
    let sign = net(&harness).lobby_sign(&screen.content).unwrap();
    assert_eq!(sign.title, "Your match with Ada was interrupted");
    assert!(sign.lines[0].contains("another version"), "{sign:?}");
    assert_eq!(sign.buttons, [NetButton::Setup, NetButton::GiveUp]);
    harness
}

#[test]
fn another_version_of_the_game_leaves_the_way_back_to_the_right_one() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut wrong = boot_other_version(home.path());
    // Both copies stand open.
    let mut ben = restart(&mut ada, home.path());
    press(&mut wrong, NetButton::Setup);
    wrong.step(2);
    assert!(is_on_choices(&wrong));
    go_back(&mut ada, &mut ben);
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
    assert_eq!(tickets(home.path()), 1);
}

#[test]
fn a_match_is_given_up_in_another_version_of_the_game_too() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut wrong = boot_other_version(home.path());
    press(&mut wrong, NetButton::GiveUp);
    assert_eq!(tickets(home.path()), 1, "it only asks");
    press(&mut wrong, NetButton::YesGiveUp);
    wrong.step(2);
    assert!(is_on_choices(&wrong));
    assert_eq!(failure(&wrong), "");
    assert_eq!(tickets(home.path()), 0);
    reads_of_giving_up(&mut ada, &mut wrong, "Ben");
}

/// Clicks at `place` again and again, while both clients go on, until `done` and a few times more.
/// The clicks follow each other faster than a player's, so that a slow computer makes no pause of
/// them after which a button takes a press.
fn click_on(
    partner: &mut Harness,
    back: &mut Harness,
    place: Vec2,
    done: impl Fn(&Harness) -> bool,
) {
    let mut left = 5;
    let begun = Instant::now();
    while left > 0 {
        assert!(begun.elapsed() < LIMIT, "{:?}", net(back).view());
        left -= usize::from(done(back));
        back.click(MouseButton::Left, place);
        partner.step(1);
        std::thread::sleep(FRAME);
    }
}

/// In a window of 1280 × 720 the right half of `Back into the match` lies over the `Leave the match`
/// of the screens after it.
#[test]
fn clicking_on_at_one_place_never_ends_an_interrupted_match() {
    let (mut ada, [_, home]) = crashed_guest();
    let mut ben = boot_with_tickets(home.path());
    let window = ben.window();
    let mut window = ben.app.world_mut().get_mut::<Window>(window).unwrap();
    window.resolution.set(1280.0, 720.0);
    ben.app.world_mut().resource_mut::<MatchLoad>().hold(true);
    let places = |harness: &Harness| harness.app.world().resource::<NetGeometry>().buttons;
    let at = |rect: bevy_egui::egui::Rect| Vec2::new(rect.center().x, rect.center().y);
    let is_ready = |harness: &Harness| harness.app.world().resource::<NetGeometry>().ready;
    until(&mut [&mut ada, &mut ben], "an offer", |all| {
        net(all[1]).offers_way_back() && is_ready(all[1])
    });

    // `Give it up`: the clicks after the first answer nothing, and then one takes it back.
    let give_up = places(&ben)[NetButton::GiveUp as usize].unwrap();
    click_on(&mut ada, &mut ben, at(give_up), |_| true);
    let yes = places(&ben)[NetButton::YesGiveUp as usize].expect("it asks");
    assert!(!yes.intersects(give_up), "{yes:?} {give_up:?}");
    press(&mut ben, NetButton::Keep);
    assert_eq!(tickets(home.path()), 1);

    until(&mut [&mut ada, &mut ben], "the offer again", |all| {
        is_ready(all[1]) && places(all[1])[NetButton::GoBack as usize].is_some()
    });
    let go_back = places(&ben)[NetButton::GoBack as usize].unwrap();
    let right_half = Vec2::new(go_back.right() - 30.0, go_back.center().y);
    click_on(&mut ada, &mut ben, right_half, |ben| {
        loading(ben).back.is_some()
    });
    assert_eq!(net(&ben).parting(), None, "nothing was pressed yet");
    until(&mut [&mut ada, &mut ben], "the loading screen", |all| {
        loading(all[1]).ready
    });
    for (way_out, yes) in [
        (loading(&ben).back.unwrap(), NetButton::YesLeave),
        (loading(&ben).exit.unwrap(), NetButton::YesExit),
    ] {
        until(&mut [&mut ada, &mut ben], "the ways out", |all| {
            loading(all[1]).back.is_some() && loading(all[1]).ready
        });
        click_on(&mut ada, &mut ben, at(way_out), |_| true);
        let yes = places(&ben)[yes as usize].expect("it asks");
        assert!(!yes.intersects(way_out), "{yes:?} {way_out:?}");
        assert!(ben.app.should_exit().is_none());
        if net(&ben).parting() == Some(Parting::Leave) {
            press(&mut ben, NetButton::Keep);
        }
    }

    // The match goes on under the question, which goes.
    assert_eq!(net(&ben).parting(), Some(Parting::Exit));
    ben.app.world_mut().resource_mut::<MatchLoad>().hold(false);
    until(&mut [&mut ada, &mut ben], "the match again", |all| {
        matches!(net(all[1]).view(), NetView::Playing(_))
    });
    assert_eq!(net(&ben).parting(), None);
    assert!(!net(&ada).is_over());
    let ran = play(&mut [&mut ada, &mut ben], 50, usize::MAX);
    assert_equal_worlds(&ran, 50);
}
