//! Every case a player of a network match can meet, without a network: what the session reports in,
//! words and buttons out (plan `2026-12-22-lockstep-multiplayer` §4).

use std::time::Duration;

use lockstep::{
    Desync, EndReason, Label, MatchSetup, Phase, Refusal, RulesDigest, Seat, Slug, Violation, Wait,
};
use sim_types::{PlayerSlot, Tick};

use super::draw::ROUTER_NOTE;
use super::view::{shown_name, NetButton, SessionReport, SAME_VERSION_NOTE};
use super::{NetRequest, NetScreens};
use crate::skirmish::content::{FactionChoice, MapChoice, SkirmishContent};
use crate::skirmish::Choices;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn content() -> SkirmishContent {
    let faction = |slug: &str, label: &str| FactionChoice {
        loadout_slug: slug.into(),
        label: label.into(),
    };
    SkirmishContent {
        factions: vec![faction("reds", "The Reds"), faction("blues", "The Blues")],
        maps: vec![MapChoice {
            path: "maps/pit.scmap.ron".into(),
            title: "The Pit".into(),
            description: "Deep.".into(),
            theme: "theme".into(),
            size: (64, 32),
            start_slots: vec![1, 4],
        }],
        ..SkirmishContent::default()
    }
}

fn choices() -> Choices {
    Choices {
        own: Some("reds".into()),
        map: Some("maps/pit.scmap.ron".into()),
        ..Choices::default()
    }
}

fn setup(map: &str) -> Result<MatchSetup, Box<dyn std::error::Error>> {
    let seat = |slot, name, loadout| -> Result<Seat, Box<dyn std::error::Error>> {
        Ok(Seat {
            slot: PlayerSlot::new(slot).ok_or("a slot")?,
            name: Label::new(name)?,
            loadout: Slug::new(loadout)?,
        })
    };
    Ok(MatchSetup {
        map: Slug::new(map)?,
        map_digest: RulesDigest(1),
        seed: 9,
        host: seat(1, "Ada", "reds")?,
        guest: seat(4, "Ben", "blues")?,
    })
}

const fn report(phase: Phase<'_>, wait: Option<Wait>) -> SessionReport<'_> {
    SessionReport {
        phase,
        wait,
        outage_left: None,
        pause_left: Duration::from_secs(100),
        peer_pause_left: Duration::from_millis(60_500),
        last_refusal: None,
        map_differs: false,
        detail: None,
    }
}

fn hosting() -> Result<NetScreens, Box<dyn std::error::Error>> {
    let mut net = NetScreens::default();
    net.entry.name = "Ada".into();
    net.host(&choices(), &content())?;
    Ok(net)
}

fn joining() -> Result<NetScreens, Box<dyn std::error::Error>> {
    let mut net = NetScreens::default();
    net.entry.name = "Ben".into();
    net.entry.address = "10.0.0.7".into();
    net.join(&Choices {
        own: Some("blues".into()),
        ..Choices::default()
    })?;
    Ok(net)
}

/// The host's screens in a match against Ben that stands because of `wait`.
fn playing(wait: Option<Wait>) -> Result<NetScreens, Box<dyn std::error::Error>> {
    let mut net = hosting()?;
    net.observe(&report(Phase::Playing(&setup("pit")?), wait));
    Ok(net)
}

#[test]
fn a_host_passes_on_an_address_and_reads_why_a_guest_was_turned_away() -> TestResult {
    let mut net = hosting()?;
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for a player");
    assert_eq!(sign.buttons, [NetButton::Cancel]);
    assert!(sign.lines.iter().any(|line| line == ROUTER_NOTE));
    let known = sign.lines.len();
    for (refusal, word) in [
        (Refusal::Build(Label::new("0.0.9")?), "version"),
        (Refusal::Rules, "data"),
        (Refusal::Loadout, "faction"),
    ] {
        net.observe(&SessionReport {
            last_refusal: Some(&refusal),
            ..report(Phase::Waiting, None)
        });
        let sign = net.lobby_sign(&content()).ok_or("a sign")?;
        let advised = matches!(refusal, Refusal::Build(_));
        assert_eq!(sign.lines.len(), known + 1 + usize::from(advised));
        assert_eq!(
            sign.lines.iter().any(|line| line == SAME_VERSION_NOTE),
            advised
        );
        let line = &sign.lines[known];
        assert!(
            line.contains("turned away") && line.contains(word),
            "{line}"
        );
        assert!(net.is_on(), "a refused guest does not end the wait");
    }
    Ok(())
}

#[test]
fn a_guest_sees_what_is_offered_before_accepting() -> TestResult {
    let mut net = joining()?;
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert!(sign.lines[0].contains("10.0.0.7:7250"), "{sign:?}");
    assert_eq!(sign.buttons, [NetButton::Cancel]);

    net.observe(&report(Phase::Loading(&setup("pit")?), None));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Ada offers a match");
    let text = sign.lines.join("\n");
    for part in [
        "The Pit, 64 × 32",
        "Ada plays The Reds",
        "You play The Blues",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert_eq!(sign.buttons, [NetButton::Decline, NetButton::Accept]);
    Ok(())
}

#[test]
fn a_match_that_cannot_be_played_here_can_only_be_declined() -> TestResult {
    let mut other_faction = setup("pit")?;
    other_faction.host.loadout = Slug::new("greens")?;
    for (offer, map_differs, word) in [
        (setup("moon")?, false, "\"moon\" is missing"),
        (setup("pit")?, true, "\"The Pit\" here is not the one"),
        (other_faction, false, "\"greens\" is missing"),
    ] {
        let mut net = joining()?;
        net.observe(&SessionReport {
            map_differs,
            ..report(Phase::Loading(&offer), None)
        });
        let sign = net.lobby_sign(&content()).ok_or("a sign")?;
        assert!(sign.lines[0].contains(word), "{sign:?}");
        assert_eq!(sign.buttons, [NetButton::Decline]);
    }
    Ok(())
}

#[test]
fn a_standing_match_says_whom_it_waits_for_and_can_be_left() -> TestResult {
    let late = |millis| Some(Wait::Peer(Duration::from_millis(millis)));
    let paused = |by_us, by_peer| Some(Wait::Paused { by_us, by_peer });
    let leave: &[NetButton] = &[NetButton::Leave];
    let resume: &[NetButton] = &[NetButton::Resume, NetButton::Leave];
    for (wait, expected) in [
        (None, None),
        (Some(Wait::NotDue), None),
        (late(499), None),
        (late(500), Some(("Waiting for Ben", "", leave))),
        (late(2_999), Some(("Waiting for Ben", "", leave))),
        (
            Some(Wait::Loading),
            Some(("Waiting for Ben", "not accepted yet", leave)),
        ),
        (
            paused(true, false),
            Some((
                "Paused",
                "You paused the match.\nIt goes on by itself in 1:40",
                resume,
            )),
        ),
        (
            paused(false, true),
            Some((
                "Paused",
                "Ben paused the match.\nIt goes on by itself in 1:01",
                leave,
            )),
        ),
        (
            paused(true, true),
            Some(("Paused", "You and Ben paused", resume)),
        ),
    ] {
        let sign = playing(wait)?.match_sign();
        let Some((title, part, buttons)) = expected else {
            assert_eq!(sign, None, "{wait:?}");
            continue;
        };
        let sign = sign.ok_or("a sign")?;
        let text = sign.lines.join("\n");
        assert_eq!((sign.title.as_str(), sign.buttons), (title, buttons));
        assert!(text.contains(part), "{wait:?}: {text}");
        assert_eq!(part.is_empty(), text.is_empty(), "{wait:?}: {text}");
    }
    Ok(())
}

#[test]
fn an_interrupted_match_says_how_long_it_waits_and_is_left_without_a_loss() -> TestResult {
    let agreed = setup("pit")?;
    let late = Wait::Peer(Duration::from_secs(5));
    let paused = Wait::Paused {
        by_us: false,
        by_peer: true,
    };
    for (wait, title) in [(late, "Waiting for Ben"), (paused, "Paused")] {
        let mut net = playing(Some(wait))?;
        assert!(net.leaving_loses(), "{wait:?}");
        net.observe(&SessionReport {
            outage_left: Some(Duration::from_millis(594_100)),
            ..report(Phase::Playing(&agreed), Some(wait))
        });
        assert!(!net.leaving_loses(), "{wait:?}");
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!(sign.title, title);
        assert_eq!(sign.buttons, [NetButton::Leave]);
        let text = sign.lines.join("\n");
        for part in [
            "Ben is interrupted",
            "goes on by itself",
            "9:55",
            "no winner",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
    Ok(())
}

/// The host's sign stands from its offer on, the guest's only from its acceptance on.
#[test]
fn a_guest_that_waits_for_the_hosts_world_is_told_it_loads() -> TestResult {
    let mut net = joining()?;
    net.observe(&report(Phase::Playing(&setup("pit")?), Some(Wait::Loading)));
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!(sign.lines, ["Their game is still loading."]);
    Ok(())
}

/// The other side of the pause: what the resource bar's button does.
#[test]
fn a_pause_is_asked_of_the_session_and_only_while_time_is_left() -> TestResult {
    let mut net = playing(None)?;
    assert!(net.can_pause() && !net.paused_by_us());
    while net.take_request().is_some() {}
    net.set_paused(true);
    assert_eq!(net.take_request(), Some(NetRequest::SetPaused(true)));
    assert!(!net.paused_by_us(), "the session decides");
    let agreed = setup("pit")?;
    let wait = Some(Wait::Paused {
        by_us: true,
        by_peer: false,
    });
    net.observe(&report(Phase::Playing(&agreed), wait));
    assert!(net.paused_by_us());
    net.observe(&SessionReport {
        pause_left: Duration::ZERO,
        ..report(Phase::Playing(&agreed), None)
    });
    assert!(!net.can_pause());
    Ok(())
}

/// A reason, the title it shows and a part of the lines below.
type End = (EndReason, &'static str, &'static str);

fn every_end() -> Result<Vec<End>, Box<dyn std::error::Error>> {
    let desync = Desync {
        tick: Tick(77),
        ours: 1,
        theirs: 2,
    };
    Ok(vec![
        (EndReason::PeerLeft, "Ben left the match", ""),
        (
            EndReason::PeerUnplayable,
            "Ben does not play this match",
            "map",
        ),
        (EndReason::TimedOut, "Connection lost", ""),
        (
            EndReason::NoAnswer,
            "Nobody answers at this address",
            "waiting",
        ),
        (
            EndReason::Refused(Refusal::Build(Label::new("0.0.9")?)),
            "The host has another version of the game",
            "version 0.0.9",
        ),
        (
            EndReason::Refused(Refusal::Rules),
            "The host's game data differs from yours",
            "",
        ),
        (
            EndReason::Refused(Refusal::Loadout),
            "The host does not offer your faction",
            "",
        ),
        (
            EndReason::Version(9),
            "The host has another version of the game",
            "version 9",
        ),
        (
            EndReason::Desync(desync),
            "The two games no longer agree",
            "tick 77",
        ),
        (
            EndReason::Violation(Violation::Flood),
            "The other game sent something this one does not understand",
            "",
        ),
        (
            EndReason::Rejected,
            "This game sent something the other one does not understand",
            "",
        ),
        (EndReason::Left, "The connection failed", ""),
        (
            EndReason::Unplayable,
            "This match cannot be played here",
            "",
        ),
    ])
}

#[test]
fn a_session_that_ends_before_its_match_leads_back_with_the_reason() -> TestResult {
    let agreed = setup("pit")?;
    for (reason, title, part) in every_end()? {
        let mut net = hosting()?;
        net.observe(&report(Phase::Loading(&agreed), None));
        net.observe(&SessionReport {
            detail: Some("More."),
            ..report(Phase::Ended(&reason), None)
        });
        let failure = net.failure().ok_or("a failure")?;
        assert!(failure.starts_with(title), "{failure}");
        assert!(failure.contains(part), "{failure}");
        assert!(!failure.contains("winner"), "{failure}");
        assert_eq!(net.match_sign(), None);
        assert_eq!(net.lobby_sign(&content()), None);
    }
    Ok(())
}

#[test]
fn a_match_the_other_side_never_came_to_has_no_winner() -> TestResult {
    let mut net = playing(Some(Wait::Loading))?;
    net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
    assert_eq!(net.match_sign(), None);
    assert_eq!(net.failure().as_deref(), Some("Ben left the match."));
    Ok(())
}

#[test]
fn a_session_that_ends_in_its_match_says_so_over_it() -> TestResult {
    for (reason, title, part) in every_end()? {
        let mut net = playing(None)?;
        net.observe(&SessionReport {
            detail: Some("Written to a file."),
            ..report(Phase::Ended(&reason), None)
        });
        assert_eq!(net.failure(), None);
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!(sign.buttons, [NetButton::Setup, NetButton::Exit]);
        let text = sign.lines.join("\n");
        if reason == EndReason::PeerLeft {
            assert_eq!(sign.title, "Victory");
            assert!(text.contains("Ben left the match"), "{text}");
        } else {
            assert_eq!(sign.title, title);
            assert!(text.contains(part), "{text}");
        }
        if matches!(
            reason,
            EndReason::TimedOut | EndReason::Desync(_) | EndReason::Violation(_)
        ) {
            assert!(text.contains("no winner"), "{text}");
            assert!(text.ends_with("Written to a file."), "{text}");
        }
    }
    Ok(())
}

#[test]
fn a_session_the_player_left_brings_no_screen_back() -> TestResult {
    let mut net = playing(None)?;
    while net.take_request().is_some() {}
    net.leave();
    net.leave();
    assert_eq!(net.take_request(), Some(NetRequest::Leave));
    assert_eq!(net.take_request(), None, "leaving is asked once");
    net.observe(&report(Phase::Ended(&EndReason::Left), None));
    assert!(!net.is_on());
    assert_eq!(net.match_sign(), None);
    assert_eq!(net.failure(), None);
    Ok(())
}

#[test]
fn a_name_from_the_network_is_one_bounded_line() -> TestResult {
    for (name, shown) in [
        ("Ben", "Ben"),
        ("  a \u{3000} b ", "a b"),
        (" \u{A0} ", "Nameless"),
        ("abcdefghijklmnopqrstuvwxyz", "abcdefghijklmnopqrstuvw…"),
    ] {
        assert_eq!(shown_name(&Label::new(name)?), shown);
    }
    Ok(())
}
