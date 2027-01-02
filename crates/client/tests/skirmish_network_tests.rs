//! From the setup screen into a match with another player and out of it, through the real client
//! plugin and real input. The session is played by the test, so nothing is sent anywhere.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer. What each case of
//! a session says is covered by the unit tests of `src/skirmish/network/`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::time::Duration;

use bevy::input::keyboard::Key;
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy_egui::egui;
use client::battle_hud::HudGeometry;
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::input_policy::InputOwnership;
use client::runtime_battle::loading::MatchLoad;
use client::runtime_battle::BattleDefinition;
use client::skirmish::loading_screen::LoadingGeometry;
use client::skirmish::network::draw::NetGeometry;
use client::skirmish::network::view::{Leaving, NetButton, NetView, SessionReport};
use client::skirmish::network::{NetRequest, NetScreens, Pane};
use client::skirmish::screen::SetupGeometry;
use client::skirmish::{SetupPhase, SkirmishSetup};
use lockstep::{
    EndReason, Label, MatchSetup, Phase, Question, RulesDigest, Seat, Slug, Wait, OUTAGE_LIMIT,
};
use sim_types::{MatchResult, Tick};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness};

/// Frames of the harness's 40 ms after which a click is no second one of a double click.
const PAST_DOUBLE_CLICK: usize = 10;

/// Frames of the harness's 40 ms after which a sign's buttons take input, with a margin for the
/// real time they wait by.
const ARM_LIMIT: usize = 2_000;

fn net(harness: &Harness) -> &NetScreens {
    harness.app.world().resource::<NetScreens>()
}

fn net_mut(harness: &mut Harness) -> Mut<'_, NetScreens> {
    harness.app.world_mut().resource_mut::<NetScreens>()
}

fn drawn(harness: &Harness) -> &NetGeometry {
    harness.app.world().resource::<NetGeometry>()
}

fn setup(harness: &Harness) -> &SkirmishSetup {
    harness.app.world().resource::<SkirmishSetup>()
}

fn controls(harness: &Harness) -> &SetupGeometry {
    harness.app.world().resource::<SetupGeometry>()
}

fn press(harness: &mut Harness, control: Option<egui::Rect>) {
    let center = control.expect("the control must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
    harness.step(1);
}

fn pick(harness: &mut Harness, pane: Pane) {
    let row = Pane::ALL.iter().position(|&other| other == pane).unwrap();
    let tab = drawn(harness).panes[row];
    press(harness, tab);
    assert_eq!(net(harness).pane, pane);
}

fn button(harness: &mut Harness, button: NetButton) {
    let place = drawn(harness).buttons[button as usize];
    press(harness, place);
}

fn hud(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

/// Waits until the buttons of a sign take a press.
fn arm(harness: &mut Harness) {
    wait_for(harness, |harness| drawn(harness).ready);
}

fn wait_for(harness: &mut Harness, is_ready: impl Fn(&Harness) -> bool) {
    // What is drawn may be the screen before.
    harness.step(1);
    for _ in 0..ARM_LIMIT {
        if is_ready(harness) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
        harness.step(1);
    }
    panic!("the sign never took a press");
}

/// Puts the text cursor at the end of the short text in `field`.
fn focus(harness: &mut Harness, field: Option<egui::Rect>) {
    // A click soon after another is a double click, which selects what is there.
    harness.step(10);
    press(harness, field);
}

/// Types `text` at the end of `field`.
fn type_into(harness: &mut Harness, field: Option<egui::Rect>, text: &str) {
    focus(harness, field);
    type_on(harness, text);
}

/// Types `text` where the text cursor is.
fn type_on(harness: &mut Harness, text: &str) {
    for letter in text.chars() {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            harness.queue_typed(
                KeyCode::F24,
                Key::Character(letter.to_string().into()),
                state,
            );
            harness.step(1);
        }
    }
}

fn ask(harness: &mut Harness) {
    let start = controls(harness).start;
    press(harness, start);
}

/// Reports `phase` and `wait` as the session of this frame.
fn observe(harness: &mut Harness, phase: Phase<'_>, wait: Option<Wait>) {
    observe_outage(harness, phase, wait, None);
}

/// Reports a session whose match still waits `outage_left` for the other player.
fn observe_outage(
    harness: &mut Harness,
    phase: Phase<'_>,
    wait: Option<Wait>,
    outage_left: Option<Duration>,
) {
    net_mut(harness).observe(&SessionReport {
        phase,
        wait,
        has_ticked: true,
        outage_left,
        gone_hint: None,
        coming_back: None,
        since: Duration::ZERO,
        pause_left: Duration::from_secs(180),
        peer_pause_left: Duration::from_secs(180),
        countdown_left: Duration::ZERO,
        waited: Duration::ZERO,
        question: None,
        last_guest: None,
        search: None,
        waits_left: None,
        peer_is_near: false,
        map_differs: false,
        detail: None,
    });
    harness.step(2);
}

/// What the player asked for, taken before the client itself would open a session for it.
#[derive(Resource, Default)]
struct Asked(VecDeque<NetRequest>);

/// The client on its setup screen, with the test in the place of the session's owner.
fn boot() -> Harness {
    let mut harness = Harness::boot_setup(&assets());
    let intercept = |mut screens: ResMut<'_, NetScreens>, mut asked: ResMut<'_, Asked>| {
        while let Some(request) = screens.take_request() {
            asked.0.push_back(request);
        }
    };
    harness.app.init_resource::<Asked>().add_systems(
        Update,
        intercept
            .after(BattleSet::CollectIntent)
            .before(BattleSet::CommitSession),
    );
    harness
}

fn take(harness: &mut Harness) -> Option<NetRequest> {
    let asked = |harness: &mut Harness| {
        let mut asked = harness.app.world_mut().resource_mut::<Asked>();
        asked.0.pop_front()
    };
    // What the last frame asked after its interception is still with the screens.
    asked(harness).or_else(|| net_mut(harness).take_request())
}

/// Presses `Join` as Ben, takes the request and answers it with a match against Ada on the first
/// map, with the first faction for both.
fn joined(harness: &mut Harness) -> MatchSetup {
    pick(harness, Pane::Join);
    let field = drawn(harness).name;
    type_into(harness, field, "Ben");
    let field = drawn(harness).address;
    type_into(harness, field, "10.0.0.7");
    ask(harness);
    let Some(NetRequest::Join(request)) = take(harness) else {
        panic!(
            "the press must ask for a match: {:?}",
            setup(harness).notice
        );
    };
    assert_eq!(request.address.to_string(), "10.0.0.7:7250");
    let map = &setup(harness).content.maps[0];
    let seat = |name: Label, slot: usize| Seat {
        slot: sim_types::PlayerSlot::new(map.start_slots[slot]).unwrap(),
        name,
        loadout: request.loadout.clone(),
    };
    let file = map.path.file_name().unwrap().to_str().unwrap();
    MatchSetup {
        map: Slug::new(file.split('.').next().unwrap()).unwrap(),
        map_digest: RulesDigest(0),
        seed: 41,
        host: seat(Label::new("Ada").unwrap(), 0),
        guest: seat(request.name.clone(), 1),
    }
}

/// Gives the world the next tick, with `result`. Without a session no tick runs by itself.
fn conclude(harness: &mut Harness, result: MatchResult) {
    let world = harness.world_mut();
    world.current_tick += 1;
    world.match_state.result = result;
    harness.step(2);
}

#[test]
fn hosting_takes_a_name_and_a_port_and_what_was_typed_is_kept() {
    let mut harness = boot();
    assert_eq!(net(&harness).pane, Pane::Computer);
    pick(&mut harness, Pane::Host);
    assert!(
        controls(&harness).opponent.is_empty(),
        "no computer to pick"
    );
    ask(&mut harness);
    assert!(setup(&harness).notice.is_some(), "a name is missing");
    assert!(
        controls(&harness).notice.is_some(),
        "and the screen says so"
    );
    assert_eq!(take(&mut harness), None);
    assert!(!net(&harness).is_on());

    let field = drawn(&harness).name;
    type_into(&mut harness, field, "Ada");
    let field = drawn(&harness).port;
    type_into(&mut harness, field, "0");
    assert_eq!(net(&harness).entry.port, "72500", "typed after the default");
    ask(&mut harness);
    assert!(setup(&harness).notice.is_some(), "no such port");
    assert_eq!(take(&mut harness), None);
    focus(&mut harness, field);
    harness.queue_typed(KeyCode::Backspace, Key::Backspace, ButtonState::Pressed);
    harness.step(1);

    let row = controls(&harness).own[1];
    press(&mut harness, Some(row));
    ask(&mut harness);
    let Some(NetRequest::Host(request)) = take(&mut harness) else {
        panic!("the press must host: {:?}", setup(&harness).notice);
    };
    assert_eq!((request.name.as_str(), request.port), ("Ada", 7250));
    let content = &setup(&harness).content;
    assert_eq!(request.loadout.as_str(), content.factions[1].loadout_slug);
    assert_eq!(request.guest_loadouts.len(), content.factions.len());
    assert_eq!(Some(&request.map_path), content.default_map.as_ref());
    assert_eq!(setup(&harness).notice, None);
    assert!(controls(&harness).own.is_empty(), "nothing to change now");
    assert!(controls(&harness).start.is_none());

    arm(&mut harness);
    button(&mut harness, NetButton::Cancel);
    assert_eq!(take(&mut harness), Some(NetRequest::Leave));
    harness.step(1);
    assert_eq!(net(&harness).entry.name, "Ada");
    assert!(controls(&harness).start.is_some(), "it can be hosted again");
    pick(&mut harness, Pane::Join);
    assert!(controls(&harness).maps.is_empty(), "the host picks the map");
    pick(&mut harness, Pane::Computer);
    let factions = setup(&harness).content.factions.len();
    assert_eq!(controls(&harness).opponent.len(), factions);
}

#[test]
fn a_wrong_address_is_refused_and_a_silent_one_leads_back() {
    let mut harness = boot();
    pick(&mut harness, Pane::Join);
    let field = drawn(&harness).name;
    type_into(&mut harness, field, "Ben");
    let field = drawn(&harness).address;
    type_into(&mut harness, field, "10.0.0");
    ask(&mut harness);
    assert!(controls(&harness).notice.is_some());
    assert_eq!(take(&mut harness), None);
    type_into(&mut harness, field, ".7");
    ask(&mut harness);
    assert!(matches!(take(&mut harness), Some(NetRequest::Join(_))));
    observe(&mut harness, Phase::Joining, None);
    assert!(net(&harness).is_on());
    // What the host answers is not left behind the list of controls.
    let list = controls(&harness).controls;
    press(&mut harness, list);
    assert!(controls(&harness).control_list.is_some());
    observe(&mut harness, Phase::Ended(&EndReason::NoAnswer), None);
    assert!(controls(&harness).control_list.is_none());
    assert!(!net(&harness).is_on());
    let failure = setup(&harness).notice.as_deref().unwrap();
    assert!(failure.starts_with("Nobody answers"), "{failure}");
    assert!(controls(&harness).notice.is_some());
    assert_eq!(net(&harness).entry.address, "10.0.0.7", "to be corrected");
}

/// Presses the Enter key of `key`, and lets it go.
fn enter(harness: &mut Harness, key: KeyCode) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        harness.queue_typed(key, Key::Enter, state);
        harness.step(1);
        let ownership = harness.app.world().resource::<InputOwnership>();
        assert!(!ownership.keyboard, "the field keeps the keyboard");
    }
}

#[test]
fn enter_in_the_address_to_join_is_as_good_as_the_button() {
    let mut harness = boot();
    pick(&mut harness, Pane::Join);
    let field = drawn(&harness).name;
    type_into(&mut harness, field, "Ben");
    let field = drawn(&harness).address;
    focus(&mut harness, field);
    for (rest, key) in [("", KeyCode::Enter), ("10.0.0", KeyCode::NumpadEnter)] {
        type_on(&mut harness, rest);
        let world = harness.app.world_mut();
        world.resource_mut::<SkirmishSetup>().notice = None;
        enter(&mut harness, key);
        assert!(setup(&harness).notice.is_some(), "what is wrong with it");
        assert_eq!(take(&mut harness), None);
    }
    // The text cursor is still there.
    type_on(&mut harness, ".7");
    enter(&mut harness, KeyCode::NumpadEnter);
    let Some(NetRequest::Join(request)) = take(&mut harness) else {
        panic!("it must ask for a match: {:?}", setup(&harness).notice);
    };
    assert_eq!(request.address.to_string(), "10.0.0.7:7250");
}

#[test]
fn enter_in_the_address_over_a_match_asks_once_for_what_the_button_asks_for() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    let silence = Duration::from_secs(40);
    let (phase, wait) = (Phase::Playing(&agreed), Some(Wait::Peer(silence)));
    let left = OUTAGE_LIMIT.checked_sub(silence);
    observe_outage(&mut harness, phase, wait, left);
    let field = drawn(&harness).address;
    assert!(field.is_some(), "a host may have moved after that time");
    focus(&mut harness, field);
    // Not before the buttons take a press, as they do not at first.
    arm(&mut harness);
    net_mut(&mut harness).host_address = "10.0.0".into();
    enter(&mut harness, KeyCode::Enter);
    assert_eq!(take(&mut harness), None);
    let sign = net(&harness).match_sign().unwrap();
    let fault = |line: &String| line.contains("not an address");
    assert!(sign.lines.iter().any(fault), "{:?}", sign.lines);

    net_mut(&mut harness).host_address = "10.0.0.8".into();
    button(&mut harness, NetButton::Seek);
    let asked = take(&mut harness);
    assert!(matches!(asked, Some(NetRequest::Seek(_))), "{asked:?}");
    let field = drawn(&harness).address;
    focus(&mut harness, field);
    // A key that is held comes again and again.
    for _ in 0..3 {
        harness.queue_typed(KeyCode::Enter, Key::Enter, ButtonState::Pressed);
        harness.step(1);
    }
    assert_eq!(take(&mut harness), asked);
    assert_eq!(take(&mut harness), None);
}

#[test]
fn an_accepted_match_is_the_one_asked_for_and_a_standing_one_can_be_left() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Asking(&agreed), None);
    assert_eq!(
        setup(&harness).phase(),
        SetupPhase::Open,
        "not before a yes"
    );
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    harness.step(2);
    assert_eq!(setup(&harness).phase(), SetupPhase::Closed);
    let scenario = &harness.app.world().resource::<BattleDefinition>().scenario;
    assert_eq!(scenario.seed, 41);
    assert!(scenario.opponents.is_empty(), "nobody is a computer");
    assert_eq!(scenario.players.len(), 2);
    let own = Some(agreed.guest.slot.id());
    assert_eq!(scenario.local_player_id(), own, "the guest plays the guest");

    observe(&mut harness, Phase::Playing(&agreed), None);
    assert!(hud(&harness).speed_up.is_none() && hud(&harness).speed_down.is_none());
    let pause = hud(&harness).pause;
    assert!(
        drawn(&harness).sign.is_none(),
        "a running match has no sign"
    );
    press(&mut harness, pause);
    assert_eq!(take(&mut harness), Some(NetRequest::SetPaused(true)));
    // Behind the result window the button stands, but takes no press.
    conclude(&mut harness, MatchResult::Draw { tick: Tick(1) });
    press(&mut harness, pause);
    assert_eq!(take(&mut harness), None);
    conclude(&mut harness, MatchResult::InProgress);

    let late = Some(Wait::Peer(Duration::from_secs(2)));
    observe(&mut harness, Phase::Playing(&agreed), late);
    assert!(drawn(&harness).sign.is_some());
    assert!(!drawn(&harness).ready, "a press meant for the battle");
    arm(&mut harness);

    // The sign's `Leave` only asks, in the match menu.
    button(&mut harness, NetButton::Leave);
    harness.step(1);
    assert!(hud(&harness).menu_leave_confirm.is_some(), "it asks");
    assert!(net(&harness).is_on());
    let back = hud(&harness).menu_leave_back;
    press(&mut harness, back);
    harness.step(1);
    assert!(hud(&harness).menu_leave_confirm.is_none(), "taken back");

    // The menu's way to the setup screen asks the same, where `Back` then stands.
    let to_setup = hud(&harness).menu_setup;
    press(&mut harness, to_setup);
    harness.step(1);
    let back = hud(&harness).menu_leave_back;
    assert!(back.unwrap().contains(to_setup.unwrap().center()));
    let confirm = hud(&harness).menu_leave_confirm;
    wait_for(&mut harness, |harness| hud(harness).menu_leave_ready);
    press(&mut harness, confirm);
    harness.step(2);
    // The way back to the setup screen asks for the leave itself, which the client then serves.
    assert_eq!(setup(&harness).phase(), SetupPhase::Open);
    assert_eq!(*net(&harness).view(), NetView::Off);
    let session = harness.app.world().resource::<BattleSession>();
    assert!(session.world().is_none());
}

/// In a window of 1280 × 720 the menu's yes stands over the sign's `Leave`.
#[test]
fn clicking_on_at_the_pause_signs_leave_does_not_leave() {
    let mut harness = boot();
    let window = harness.window();
    let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
    window.resolution.set(1280.0, 720.0);
    harness.step(3);
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    harness.step(2);
    let paused = Some(Wait::Paused {
        by_us: false,
        by_peer: true,
    });
    observe(&mut harness, Phase::Playing(&agreed), paused);
    arm(&mut harness);

    let leave = drawn(&harness).buttons[NetButton::Leave as usize];
    press(&mut harness, leave);
    harness.step(1);
    let yes = hud(&harness).menu_leave_confirm.expect("it asks");
    // The second press of a double click where the sign's `Leave` and the yes overlap.
    let both = leave.map(|leave| yes.intersect(leave));
    assert!(
        both.is_some_and(|both| both.is_positive()),
        "{yes:?} {leave:?}"
    );
    for _ in 0..3 {
        press(&mut harness, both);
        assert_eq!(setup(&harness).phase(), SetupPhase::Closed);
        assert!(net(&harness).is_on());
    }

    wait_for(&mut harness, |harness| hud(harness).menu_leave_ready);
    press(&mut harness, both);
    harness.step(2);
    assert_eq!(setup(&harness).phase(), SetupPhase::Open);
}

/// The buttons of the menu and of both its questions are whole in a laptop's window at twice the scale,
/// with its title and task bars and without, and no question moves one under the pointer.
#[test]
fn the_menu_of_a_network_match_fits_a_small_window() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    harness.step(2);
    observe(&mut harness, Phase::Playing(&agreed), None);
    let button = hud(&harness).menu;
    press(&mut harness, button);
    for height in [540.0, 480.0] {
        let window = harness.window();
        let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
        window.resolution.set(960.0, height);
        harness.step(4);
        let whole = |harness: &Harness, buttons: &[Option<egui::Rect>]| {
            let geometry = hud(harness);
            let (top, bottom) = (geometry.top.unwrap(), geometry.bottom.unwrap());
            for button in buttons {
                let button = button.expect("in sight");
                assert!(
                    button.top() > top.bottom() && button.bottom() < bottom.top(),
                    "{button:?} between {top:?} and {bottom:?}"
                );
                assert!(
                    button.width() >= 194.9 && button.height() >= 23.9,
                    "none cut off: {button:?}"
                );
            }
        };
        let shown = hud(&harness);
        let (to_setup, surrender) = (shown.menu_setup, shown.menu_surrender);
        let close = shown.menu_close;
        whole(&harness, &[to_setup, surrender, close]);

        press(&mut harness, surrender);
        harness.step(1);
        let shown = hud(&harness);
        let (back, confirm) = (shown.menu_surrender_back, shown.menu_surrender_confirm);
        whole(&harness, &[back, confirm]);
        assert_eq!((back, confirm), (surrender, close));
        press(&mut harness, back);
        harness.step(1);

        press(&mut harness, to_setup);
        harness.step(1);
        let shown = hud(&harness);
        let (back, confirm) = (shown.menu_leave_back, shown.menu_leave_confirm);
        whole(&harness, &[back, confirm]);
        assert_eq!((back, confirm), (to_setup, close));
        press(&mut harness, back);
        harness.step(1);
        assert!(net(&harness).is_on());
    }
}

#[test]
fn a_match_that_has_not_begun_is_left_without_a_question() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    harness.step(2);
    observe(&mut harness, Phase::Playing(&agreed), Some(Wait::Loading));
    arm(&mut harness);
    button(&mut harness, NetButton::Leave);
    harness.step(2);
    assert_eq!(setup(&harness).phase(), SetupPhase::Open);
    assert_eq!(*net(&harness).view(), NetView::Off);
}

/// Nobody wins an interrupted match, and the question says so. If the line is back before the
/// answer, the match goes on, and a yes on its way does not give it away.
#[test]
fn leaving_an_interrupted_match_is_asked_about_and_the_line_takes_the_question_back() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Loading(&agreed), None);
    harness.finish_loading();
    harness.step(2);
    let late = Some(Wait::Peer(Duration::from_secs(5)));
    let left = Some(Duration::from_secs(595));
    let playing = Phase::Playing(&agreed);
    let ask = |harness: &mut Harness| {
        observe_outage(harness, playing, late, left);
        arm(harness);
        button(harness, NetButton::Leave);
        harness.step(PAST_DOUBLE_CLICK);
        assert_eq!(setup(harness).phase(), SetupPhase::Closed);
        assert_eq!(net(harness).leaving(), Some(Leaving::NoWinner));
        hud(harness).menu_leave_confirm.expect("it asks")
    };

    ask(&mut harness);
    let back = hud(&harness).menu_leave_back;
    press(&mut harness, back);
    harness.step(1);
    assert!(hud(&harness).menu_leave_confirm.is_none(), "cancelled");
    assert!(net(&harness).is_on());
    let close = hud(&harness).menu_close;
    press(&mut harness, close);
    harness.step(PAST_DOUBLE_CLICK);

    let yes = ask(&mut harness);
    observe(&mut harness, playing, None);
    assert!(!setup(&harness).menu_open, "the match goes on");
    press(&mut harness, Some(yes));
    harness.step(2);
    assert_eq!(setup(&harness).phase(), SetupPhase::Closed);
    assert!(net(&harness).is_on());

    harness.step(PAST_DOUBLE_CLICK);
    let yes = ask(&mut harness);
    wait_for(&mut harness, |harness| hud(harness).menu_leave_ready);
    press(&mut harness, Some(yes));
    harness.step(2);
    assert_eq!(setup(&harness).phase(), SetupPhase::Open);
    assert_eq!(*net(&harness).view(), NetView::Off);
}

fn loading(harness: &Harness) -> &LoadingGeometry {
    harness.app.world().resource::<LoadingGeometry>()
}

/// While the match is prepared, and when it is committed and only its picture is missing.
#[test]
fn a_loading_match_is_left_by_a_button_and_by_the_other_side() {
    let mut harness = boot();
    let agreed = joined(&mut harness);
    observe(&mut harness, Phase::Asking(&agreed), None);
    arm(&mut harness);
    button(&mut harness, NetButton::Cancel);
    assert_eq!(take(&mut harness), Some(NetRequest::Leave));
    assert!(!harness.is_loading());

    for (committed, by_us) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut load = harness.app.world_mut().resource_mut::<MatchLoad>();
        load.hold(!committed);
        load.hold_picture(committed);
        harness.step(PAST_DOUBLE_CLICK);
        ask(&mut harness);
        assert!(matches!(take(&mut harness), Some(NetRequest::Join(_))));
        observe(&mut harness, Phase::Loading(&agreed), None);
        assert!(harness.is_loading());
        while committed && !harness.app.world().resource::<MatchLoad>().is_presenting() {
            assert!(harness.is_loading());
            std::thread::sleep(Duration::from_millis(1));
            harness.step(1);
        }
        if by_us {
            wait_for(&mut harness, |harness| loading(harness).ready);
            let back = loading(&harness).back;
            press(&mut harness, back);
            assert_eq!(take(&mut harness), Some(NetRequest::Leave));
        } else {
            observe(&mut harness, Phase::Ended(&EndReason::PeerLeft), None);
        }
        harness.step(2);
        assert!(!harness.is_loading(), "it is not loaded to its end");
        assert_eq!(setup(&harness).phase(), SetupPhase::Open);
        assert_eq!(*net(&harness).view(), NetView::Off);
        let failure = setup(&harness).notice.as_deref();
        assert_eq!(failure, (!by_us).then_some("Ada left the match."));
        let session = harness.app.world().resource::<BattleSession>();
        assert!(session.world().is_none());
    }
}

#[test]
fn a_match_that_cannot_be_played_here_is_not_asked_for_any_longer() {
    let mut harness = boot();
    let mut offer = joined(&mut harness);
    offer.map = Slug::new("moon").unwrap();
    observe(&mut harness, Phase::Asking(&offer), None);
    assert_eq!(*net(&harness).view(), NetView::Off);
    let failure = setup(&harness).notice.as_deref().unwrap();
    for part in ["with Ada", "\"moon\" is missing here"] {
        assert!(failure.contains(part), "{failure}");
    }
    assert!(!net(&harness).is_on());
}

/// The question comes up under a pointer that may be on its way to `Cancel`.
#[test]
fn a_hosts_answer_takes_a_press_only_after_a_moment() {
    let mut harness = boot();
    pick(&mut harness, Pane::Host);
    let field = drawn(&harness).name;
    type_into(&mut harness, field, "Ada");
    ask(&mut harness);
    assert!(matches!(take(&mut harness), Some(NetRequest::Host(_))));
    let loadout = Slug::new(setup(&harness).choices.own.as_ref().unwrap()).unwrap();
    let name = Label::new("Ben").unwrap();
    net_mut(&mut harness).observe(&SessionReport {
        phase: Phase::Waiting,
        wait: None,
        has_ticked: true,
        outage_left: None,
        gone_hint: None,
        coming_back: None,
        since: Duration::ZERO,
        pause_left: Duration::ZERO,
        peer_pause_left: Duration::ZERO,
        countdown_left: Duration::ZERO,
        waited: Duration::ZERO,
        question: Some(Question {
            id: 3,
            name: &name,
            loadout: &loadout,
            accepted: false,
            others: 0,
        }),
        last_guest: None,
        search: None,
        waits_left: None,
        peer_is_near: false,
        map_differs: false,
        detail: None,
    });
    harness.step(2);
    button(&mut harness, NetButton::Accept);
    assert_eq!(take(&mut harness), None);
    arm(&mut harness);
    button(&mut harness, NetButton::Accept);
    let yes = NetRequest::Answer {
        question: 3,
        yes: true,
    };
    assert_eq!(take(&mut harness), Some(yes));
}

/// Chinese, Japanese and Korean letters are composed in the system's input method, which is on only
/// while a field has the keyboard: it would swallow the keys of a match.
#[test]
fn a_name_is_composed_with_the_input_method_while_its_field_has_the_keyboard() {
    let mut harness = boot();
    let window = harness.window();
    let is_on = |harness: &Harness| {
        harness
            .app
            .world()
            .get::<Window>(window)
            .unwrap()
            .ime_enabled
    };
    pick(&mut harness, Pane::Join);
    assert!(!is_on(&harness));
    let field = drawn(&harness).name;
    focus(&mut harness, field);
    assert!(is_on(&harness));
    let (value, cursor) = ("李小龍".to_owned(), None);
    for event in [
        Ime::Enabled { window },
        Ime::Preedit {
            window,
            value: "li".into(),
            cursor,
        },
        Ime::Commit { window, value },
    ] {
        harness.app.world_mut().send_event(event);
        harness.step(1);
    }
    assert_eq!(net(&harness).entry.name, "李小龍");
    pick(&mut harness, Pane::Computer);
    harness.step(1);
    assert!(!is_on(&harness));
}
