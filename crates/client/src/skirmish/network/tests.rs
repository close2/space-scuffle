//! Every case a player of a network match can meet, without a network: what the session reports in,
//! words and buttons out (plan `2026-12-22-lockstep-multiplayer` §4).

use std::time::Duration;

use lockstep::{
    Desync, EndReason, GoneHint, Identity, Label, LastGuest, MatchKey, MatchSetup, NoWinner,
    Outcome, Phase, Question, Refusal, ReturnStage, RulesDigest, Seat, Side, Slug, Violation, Wait,
    WonBy, OUTAGE_LIMIT,
};
use sim_types::{PlayerSlot, Tick};

use super::addresses::{HostAddress, Reach};
use super::back::Offer;
use super::entry::JoinAddress;
use super::parting::Parting;
use super::shown_addresses::ShownAddresses;
use super::ticket::ReturnTicket;
use super::view::{
    end_words, hosting_sign, shown_name, Leaving, NetButton, NetView, Role, Search, SessionReport,
    QUIET_NOTICE, SAME_VERSION_NOTE,
};
use super::{view, NetRequest, NetScreens};
use crate::skirmish::content::{FactionChoice, MapChoice, SkirmishContent};
use crate::skirmish::{Choices, Tone};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn content() -> SkirmishContent {
    let faction = |slug: &str, label: &str| FactionChoice {
        loadout_slug: slug.into(),
        label: label.into(),
        hall: None,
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
        has_ticked: true,
        outage_left: None,
        gone_hint: None,
        coming_back: None,
        since: Duration::ZERO,
        pause_left: Duration::from_secs(100),
        peer_pause_left: Duration::from_millis(60_500),
        countdown_left: Duration::ZERO,
        waited: Duration::ZERO,
        question: None,
        last_guest: None,
        search: None,
        waits_left: None,
        peer_is_near: false,
        map_differs: false,
        detail: None,
    }
}

fn hosting() -> Result<NetScreens, Box<dyn std::error::Error>> {
    let mut net = NetScreens::default();
    net.entry.name = "Ada".into();
    net.host(&choices(), &content())?;
    // The machine that runs the tests may have no network.
    if let NetView::Hosting { addresses, .. } = &mut net.view {
        *addresses = ShownAddresses::new(vec![HostAddress {
            address: ([192, 168, 1, 20], 7250).into(),
            reach: Reach::Home,
        }]);
    }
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
fn a_host_passes_on_an_address_and_reads_what_became_of_the_last_guest() -> TestResult {
    let mut net = hosting()?;
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for a player");
    assert_eq!(sign.buttons, [NetButton::Cancel]);
    assert!(sign
        .lines
        .iter()
        .any(|line| line.contains("forward UDP port 7250")));
    let known = sign.lines.len();
    let ben = Label::new("Ben")?;
    for (last, word) in [
        (
            LastGuest::TurnedAway(Refusal::Build(Label::new("0.0.9")?)),
            "turned away: they have another version",
        ),
        (LastGuest::TurnedAway(Refusal::Rules), "game data differs"),
        (LastGuest::TurnedAway(Refusal::Loadout), "faction"),
        (LastGuest::Gone(ben.clone()), "Ben does not ask"),
        (LastGuest::Unplayable(ben), "Ben cannot play this match"),
        (LastGuest::Barred, "did not let the game answer"),
    ] {
        net.observe(&SessionReport {
            last_guest: Some(&last),
            ..report(Phase::Waiting, None)
        });
        let sign = net.lobby_sign(&content()).ok_or("a sign")?;
        let advised = matches!(last, LastGuest::TurnedAway(Refusal::Build(_)));
        assert_eq!(sign.lines.len(), known + 1 + usize::from(advised));
        assert_eq!(
            sign.lines.iter().any(|line| line == SAME_VERSION_NOTE),
            advised
        );
        let line = &sign.lines[known];
        assert!(line.contains(word), "{line}");
        assert!(net.is_on(), "a refused guest does not end the wait");
    }
    Ok(())
}

/// Four computers: at home with a VPN on, at home, with nothing but a VPN, without any network.
#[test]
fn a_host_reads_the_home_addresses_first_and_a_vpn_marked_as_such() -> TestResult {
    let known = |ip: [u8; 4], reach| HostAddress {
        address: (ip, 8000).into(),
        reach,
    };
    let home = known([192, 168, 1, 20], Reach::Home);
    let wifi = known([192, 168, 1, 21], Reach::Home);
    let vpn = known([10, 8, 0, 2], Reach::PrivateNetwork);
    let at_home = "In your home network, the other player joins 192.168.1.20:8000";
    let in_vpn = "Only inside the same VPN or virtual network: 10.8.0.2:8000";
    for (addresses, expected) in [
        (
            vec![home, wifi, vpn],
            vec![format!("{at_home} or 192.168.1.21:8000"), in_vpn.into()],
        ),
        (vec![home], vec![at_home.into()]),
        (
            vec![vpn],
            vec![
                "This computer has no address in a home network.".into(),
                in_vpn.into(),
            ],
        ),
    ] {
        let sign = hosting_sign(8000, &ShownAddresses::new(addresses.clone()), None, false);
        let (first, internet) = sign.lines.split_at_checked(expected.len()).ok_or("lines")?;
        assert_eq!(first, expected);
        assert_eq!(sign.aloud.len(), addresses.len(), "drawn largest");
        assert!(sign.aloud.iter().all(|it| first.concat().contains(it)));
        assert_eq!(internet.len(), 2, "{internet:?}");
        assert!(internet.iter().all(|line| line.contains("8000")));
    }
    let alone = hosting_sign(8000, &ShownAddresses::default(), None, true).lines;
    assert_eq!(alone.len(), 1, "{alone:?}");
    assert!(alone[0].starts_with("This computer has no address in a network"));
    Ok(())
}

/// With a public IPv6 address the host reads both ways in, and can copy the long one.
#[test]
fn a_host_copies_the_ipv6_address_for_a_friend_elsewhere() -> TestResult {
    let mut net = hosting()?;
    assert_eq!(net.copy_address(), None, "a home address is short");
    let public = "[2001:db8:1:2:3:4:5:6]:7250";
    let known = |public: &str| -> Result<_, std::net::AddrParseError> {
        let address = |text: &str, reach| {
            Ok(HostAddress {
                address: text.parse()?,
                reach,
            })
        };
        Ok(vec![
            address("192.168.1.20:7250", Reach::Home)?,
            address(public, Reach::Everywhere)?,
        ])
    };
    if let NetView::Hosting { addresses, .. } = &mut net.view {
        *addresses = ShownAddresses::new(known(public)?);
    }
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.buttons, [NetButton::Cancel, NetButton::Copy]);
    assert!(sign.aloud.iter().any(|it| it == public));
    let firewall = &sign.lines[1];
    assert!(firewall.contains("IPv6 firewall") && firewall.contains(public));
    assert!(sign.lines[2].contains("forward UDP port 7250 over IPv4"));
    assert_eq!(net.copy_address().as_deref(), Some(public));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.buttons, [NetButton::Cancel, NetButton::Copied]);

    // The computer gets another one while the host waits.
    let later = "[2001:db8:1:2:9:9:9:9]:7250";
    if let NetView::Hosting { addresses, .. } = &mut net.view {
        for _ in 0..9 {
            addresses.take(&known(later)?);
        }
    }
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert!(sign.lines[0].starts_with("Your IPv6 address has changed"));
    assert!(sign.lines[2].contains(later));
    assert!(!sign.lines.concat().contains(public));
    assert_eq!(sign.buttons, [NetButton::Cancel, NetButton::Copy]);
    assert_eq!(net.copy_address().as_deref(), Some(later));
    assert!(net.is_on(), "the host still waits");
    Ok(())
}

/// The three causes, in the same order on both screens.
#[test]
fn a_host_nobody_reaches_and_its_guest_read_the_same_causes() -> TestResult {
    let mut net = hosting()?;
    let quiet = |waited| SessionReport {
        waited,
        ..report(Phase::Waiting, None)
    };
    net.observe(&quiet(
        QUIET_NOTICE.saturating_sub(Duration::from_millis(1)),
    ));
    let before = net.lobby_sign(&content()).ok_or("a sign")?.lines;
    net.observe(&quiet(QUIET_NOTICE));
    let after = net.lobby_sign(&content()).ok_or("a sign")?.lines;
    assert_eq!(after.len(), before.len() + 1);
    assert!(
        after[before.len()].contains("if both pressed Host"),
        "{after:?}"
    );
    let address = JoinAddress::parse("192.168.1.20")?;
    let (_, guest) = end_words(&EndReason::NoAnswer, (None, None), "", &address, None);
    for line in [&after[before.len()], &guest[0]] {
        let places: Vec<_> = [
            "1. the address",
            "2. the firewall",
            "3. outside",
            "UDP port 7250",
        ]
        .iter()
        .map(|cause| line.find(cause))
        .collect();
        assert!(places.iter().all(Option::is_some), "{line}");
        assert!(places.is_sorted(), "{line}");
        assert!(!line.contains("home address instead"), "{line}");
    }
    // A guest in the host's home may have been given the address for one elsewhere.
    for elsewhere in ["198.51.100.10", "ada.example.org", "[2001:db8::20]"] {
        let address = JoinAddress::parse(elsewhere)?;
        let (_, guest) = end_words(&EndReason::NoAnswer, (None, None), "", &address, None);
        assert!(guest[0].ends_with("join the home address instead."));
    }
    // Whoever was turned away got through, so nothing is in the way.
    net.observe(&SessionReport {
        last_guest: Some(&LastGuest::TurnedAway(Refusal::Rules)),
        ..quiet(QUIET_NOTICE)
    });
    let refused = net.lobby_sign(&content()).ok_or("a sign")?.lines;
    assert!(!refused.iter().any(|line| line.contains("firewall")));
    Ok(())
}

/// What a session reports while `name` wants to play with the host.
fn asked<'a>(id: u64, name: &'a Label, loadout: &'a Slug, others: usize) -> SessionReport<'a> {
    SessionReport {
        question: Some(Question {
            id,
            name,
            loadout,
            accepted: false,
            others,
        }),
        ..report(Phase::Waiting, None)
    }
}

#[test]
fn a_host_reads_who_wants_to_play_and_answers_that_one() -> TestResult {
    let (ben, cid) = (Label::new(" Ben  Li")?, Label::new("Cid")?);
    let blues = Slug::new("blues")?;
    let mut net = hosting()?;
    while net.take_request().is_some() {}
    net.answer(true);
    assert_eq!(net.take_request(), None, "nobody asks");

    net.observe(&asked(7, &ben, &blues, 1));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Ben Li wants to play");
    assert_eq!(sign.buttons, [NetButton::Decline, NetButton::Accept]);
    assert_eq!(
        sign.lines,
        [
            "You play The Reds",
            "Ben Li plays The Blues",
            "Another player asks as well."
        ]
    );
    assert_eq!(sign.sides.len(), 2);
    net.answer(false);
    let answer = |question, yes| Some(NetRequest::Answer { question, yes });
    assert_eq!(net.take_request(), answer(7, false));

    net.observe(&asked(8, &cid, &blues, 0));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Cid wants to play");
    net.answer(true);
    assert_eq!(net.take_request(), answer(8, true));
    let mut accepted = asked(8, &cid, &blues, 0);
    if let Some(question) = &mut accepted.question {
        question.accepted = true;
    }
    net.observe(&accepted);
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!((sign.title.as_str(), sign.buttons.len()), ("Cid joins", 0));
    net.answer(false);
    assert_eq!(net.take_request(), None, "it is answered");

    // The guest has gone, and the host waits on. Whoever asked got through to this computer.
    net.observe(&SessionReport {
        last_guest: Some(&LastGuest::Gone(cid)),
        waited: QUIET_NOTICE,
        ..report(Phase::Waiting, None)
    });
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for a player");
    let text = sign.lines.join("\n");
    assert!(text.contains("Cid does not ask any more."), "{text}");
    assert!(!text.contains("Nobody has asked"), "{text}");
    Ok(())
}

#[test]
fn a_guest_reads_whom_it_waits_for_and_what_they_would_play() -> TestResult {
    let mut net = joining()?;
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert!(sign.lines[0].contains("10.0.0.7:7250"), "{sign:?}");
    assert_eq!(sign.buttons, [NetButton::Cancel]);
    net.observe(&report(Phase::Busy, None));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "The host is still in a match");

    let mut offer = setup("pit")?;
    net.observe(&report(Phase::Asking(&offer), None));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for Ada to accept");
    let text = sign.lines.join("\n");
    for part in [
        "The Pit, 64 × 32",
        "Ada plays The Reds",
        "You play The Blues",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    let sides: Vec<_> = sign
        .sides
        .iter()
        .map(|(line, _)| &sign.lines[*line])
        .collect();
    assert_eq!(sides, ["You play The Blues", "Ada plays The Reds"]);
    assert_eq!(sign.buttons, [NetButton::Cancel]);

    net.observe(&report(Phase::Busy, None));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Ada is still in a match");
    // Somebody else hosts another match there now.
    offer.host.name = Label::new("Dee")?;
    offer.host.loadout = Slug::new("blues")?;
    net.observe(&report(Phase::Asking(&offer), None));
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for Dee to accept");
    assert!(sign.lines.join("\n").contains("Dee plays The Blues"));
    Ok(())
}

#[test]
fn a_host_waits_again_after_a_match_with_one_press() -> TestResult {
    let mut net = hosting()?;
    let asked = net.take_request();
    net.observe(&report(Phase::Playing(&setup("pit")?), None));
    net.wait_again();
    assert!(net.is_on(), "the guest is still there");
    net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
    net.wait_again();
    assert_eq!(net.take_request(), Some(NetRequest::Leave));
    net.resume_hosting();
    assert_eq!(net.take_request(), asked, "the same match on the same port");
    let sign = net.lobby_sign(&content()).ok_or("a sign")?;
    assert_eq!(sign.lines[0], "Ben left the match.");
    Ok(())
}

#[test]
fn a_standing_match_says_whom_it_waits_for_and_can_be_left() -> TestResult {
    let late = |millis| Some(Wait::Peer(Duration::from_millis(millis)));
    let paused = |by_us, by_peer| Some(Wait::Paused { by_us, by_peer });
    let leave: &[NetButton] = &[NetButton::Leave];
    let resume: &[NetButton] = &[NetButton::Resume, NetButton::Leave];
    let soon = "longer than 3 seconds, you can leave without losing";
    for (wait, expected) in [
        (None, None),
        (Some(Wait::NotDue), None),
        (late(499), None),
        (late(500), Some(("Waiting for Ben", soon, leave))),
        (late(2_999), Some(("Waiting for Ben", soon, leave))),
        (
            Some(Wait::Loading),
            Some(("Waiting for Ben", "still loading", leave)),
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
        assert_eq!(net.leaving(), Some(Leaving::Loses), "{wait:?}");
        net.observe(&SessionReport {
            outage_left: Some(Duration::from_millis(594_100)),
            ..report(Phase::Playing(&agreed), Some(wait))
        });
        assert_eq!(net.leaving(), Some(Leaving::NoWinner), "{wait:?}");
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!(sign.title, title);
        assert_eq!(sign.buttons, [NetButton::Leave]);
        let text = sign.lines.join("\n");
        // A pause outlasts the way back.
        let (part, untrue) = if title == "Paused" {
            (
                "Once Ben is back, the pause can last 1:01 more",
                "by itself",
            )
        } else {
            ("goes on by itself when they are back", "pause")
        };
        assert!(text.contains(part) && !text.contains(untrue), "{text}");
        for part in [
            "Ben is interrupted",
            "If their game was closed, they can start it again and come back",
            "for 9:55 more",
            "ends for good and has no winner: you do not lose it",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        for (hint, part) in [
            (
                GoneHint::PortClosed,
                "their game seems to be closed.\nThey can start it again and come back",
            ),
            (GoneHint::AsksAgain, "Ben asks for a new match"),
            (GoneHint::Forgotten, "does not know this match any more"),
        ] {
            net.observe(&SessionReport {
                outage_left: Some(Duration::from_secs(500)),
                gone_hint: Some(hint),
                ..report(Phase::Playing(&agreed), Some(wait))
            });
            let sign = net.match_sign().ok_or("a sign")?;
            assert_eq!(sign.title, title, "a hint proves nothing");
            let text = sign.lines.join("\n");
            for part in [
                part,
                "come back into this",
                "8:20",
                "ends for good and has no winner: you do not lose it",
            ] {
                assert!(text.contains(part), "{part} in {text}");
            }
        }
    }
    Ok(())
}

/// The countdown under a pause goes before it.
#[test]
fn a_pause_that_does_not_count_yet_says_when_it_ends() -> TestResult {
    let agreed = setup("pit")?;
    let paused = Wait::Paused {
        by_us: true,
        by_peer: false,
    };
    let mut net = playing(Some(paused))?;
    net.observe(&SessionReport {
        countdown_left: Duration::from_secs(5),
        ..report(Phase::Playing(&agreed), Some(paused))
    });
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!(sign.lines[1], "It goes on by itself in 1:45");
    Ok(())
}

/// While the other player comes back no time runs out, so none is told. One who falls silent on the
/// way is waited for as before.
#[test]
fn a_player_who_comes_back_is_followed_until_the_match_goes_on() -> TestResult {
    let agreed = setup("pit")?;
    let replays = ReturnStage::Replays {
        done: Tick(429),
        of: Tick(1_000),
    };
    let late = Some(Wait::Peer(Duration::from_millis(20)));
    let paused = Some(Wait::Paused {
        by_us: true,
        by_peer: false,
    });
    let mut net = playing(late)?;
    let mut signs = |stage, wait, left| {
        net.observe(&SessionReport {
            outage_left: Some(Duration::from_secs(left)),
            coming_back: Some(stage),
            ..report(Phase::Playing(&agreed), wait)
        });
        assert_eq!(net.leaving(), Some(Leaving::NoWinner), "{stage:?}");
        let sign = net.match_sign().ok_or("a sign")?;
        assert!(sign.buttons.contains(&NetButton::Leave));
        Ok::<_, &str>((sign.title, sign.lines.join("\n")))
    };
    for (stage, left, part) in [
        (ReturnStage::Asks, 500, "is looking for this match."),
        (ReturnStage::Receives, 600, "is loading this match."),
        (replays, 596, "is catching up: 42 %"),
    ] {
        // The turns that are left may still run.
        for wait in [late, None, Some(Wait::NotDue)] {
            let (title, text) = signs(stage, wait, left)?;
            assert_eq!(title, "Ben is coming back");
            assert!(text.contains(part), "{text}");
            assert!(text.contains("goes on by itself when they are ready"));
            assert!(text.contains("ends for good"), "{text}");
            assert!(!text.contains("waits for"), "{text}");
        }
        let (title, text) = signs(stage, paused, left)?;
        assert_eq!(title, "Paused");
        assert!(text.contains(part), "{text}");
        assert!(text.contains("the pause can last 1:40 more"), "{text}");
        assert!(!text.contains("by itself"), "{text}");
    }
    let late = Some(Wait::Peer(Duration::from_secs(40)));
    let (title, text) = signs(replays, late, 590)?;
    assert_eq!(title, "Waiting for Ben");
    assert!(text.contains("waits for 9:50 more"), "{text}");
    net.observe(&report(Phase::Playing(&agreed), None));
    assert_eq!(net.match_sign(), None);
    Ok(())
}

/// The words of the waiting side, and what the other one reads on its loading screen.
#[test]
fn both_players_read_how_long_the_way_back_still_takes() -> TestResult {
    let agreed = setup("pit")?;
    let mut waits = playing(Some(Wait::Peer(Duration::ZERO)))?;
    let mut returns = joining()?;
    let mut words = String::new();
    for step in 0..=10 {
        let behind = SessionReport {
            coming_back: Some(ReturnStage::Replays {
                done: Tick(step * 500),
                of: Tick(20_000),
            }),
            since: Duration::from_secs(4),
            ..report(Phase::Replaying(&agreed), None)
        };
        returns.observe(&behind);
        waits.observe(&SessionReport {
            phase: Phase::Playing(&agreed),
            outage_left: Some(OUTAGE_LIMIT),
            ..behind
        });
        words = waits.match_sign().ok_or("a sign")?.lines.join("\n");
        assert_eq!(words.contains("left."), step >= 4, "{step}: {words}");
    }
    // A quarter in forty seconds, and the armies are still to come.
    assert!(
        words.contains("catching up: 25 %. About 8 minutes left."),
        "{words}"
    );
    let left = returns.catch_up_left().ok_or("an estimate")?;
    assert_eq!(left.words(), "About 8 minutes left.");
    waits.observe(&report(Phase::Playing(&agreed), None));
    assert_eq!(waits.catch_up_left(), None);
    Ok(())
}

/// Both players read the same words, whoever of them was away.
#[test]
fn a_match_that_goes_on_counts_down_and_is_left_without_a_loss_until_it_runs() -> TestResult {
    let agreed = setup("pit")?;
    let mut net = playing(Some(Wait::Resuming(Duration::from_secs(5))))?;
    for (left, title) in [
        (5_000, "The match goes on in 5"),
        (4_001, "The match goes on in 5"),
        (4_000, "The match goes on in 4"),
        (1, "The match goes on in 1"),
    ] {
        let wait = Some(Wait::Resuming(Duration::from_millis(left)));
        net.observe(&report(Phase::Playing(&agreed), wait));
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!((sign.title.as_str(), sign.buttons), (title, &[][..]));
        assert_eq!(sign.lines[0], "You and Ben are both here again.");
        assert_eq!(net.leaving(), Some(Leaving::NoWinner));
    }
    // Ben falls silent before it goes on.
    net.observe(&SessionReport {
        outage_left: Some(Duration::from_secs(597)),
        ..report(
            Phase::Playing(&agreed),
            Some(Wait::Resuming(Duration::from_secs(1))),
        )
    });
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!(sign.title, "Waiting for Ben");
    assert_eq!(sign.buttons, [NetButton::Leave]);
    net.observe(&report(Phase::Playing(&agreed), Some(Wait::NotDue)));
    assert_eq!(net.match_sign(), None);
    assert_eq!(net.leaving(), Some(Leaving::Loses));
    Ok(())
}

/// Only the host goes on waiting, only for a guest that went away, and only while its player does
/// nothing else.
#[test]
fn a_host_whose_guest_is_gone_waits_for_the_next_one_and_reads_why() -> TestResult {
    let agreed = setup("pit")?;
    for (reason, why) in [
        (
            EndReason::PeerUnplayable,
            "Ben does not play this match. Their game does not have the same map.",
        ),
        (EndReason::PeerLeft, "Ben left the match."),
        (EndReason::TimedOut, "The connection to Ben was lost."),
    ] {
        let mut net = hosting()?;
        let asked = net.take_request();
        net.observe(&report(Phase::Playing(&agreed), Some(Wait::Loading)));
        net.observe(&report(Phase::Ended(&reason), None));
        assert!(net.lost_its_guest());
        net.host_again = net.failure().map(|failure| failure.to_string());
        net.leave();
        assert_eq!(net.take_request(), Some(NetRequest::Leave));
        net.resume_hosting();
        assert_eq!(net.take_request(), asked, "the same match on the same port");
        let sign = net.lobby_sign(&content()).ok_or("a sign")?;
        assert_eq!(sign.title, "Waiting for a player");
        assert_eq!(sign.lines[0], why);
        net.leave();
        net.resume_hosting();
        assert!(!net.is_on(), "the player has stopped it");
    }
    for reason in [EndReason::Left, EndReason::Rejected] {
        let mut net = hosting()?;
        net.observe(&report(Phase::Loading(&agreed), None));
        net.observe(&report(Phase::Ended(&reason), None));
        assert!(!net.lost_its_guest());
    }
    let mut net = joining()?;
    net.observe(&report(Phase::Loading(&agreed), None));
    net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
    assert!(!net.lost_its_guest());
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
    let won = |winner, by| Outcome::Won { winner, by };
    Ok(vec![
        (EndReason::PeerLeft, "Ben left the match", ""),
        (
            EndReason::PeerUnplayable,
            "Ben does not play this match",
            "map",
        ),
        (
            EndReason::PeerGaveUp,
            "Ben left the match",
            "match was interrupted when they did",
        ),
        (
            EndReason::Unanswered,
            "Ben does not answer any more",
            "stopped waiting",
        ),
        (
            EndReason::Refused(Refusal::Declined),
            "Ben declined to play",
            "",
        ),
        (EndReason::NoMatch(None), "The match is over", ""),
        (
            EndReason::NoMatch(Some(won(Side::Own, WonBy::Surrender))),
            "Victory",
            "You won the match with Ben. They surrendered.",
        ),
        (
            EndReason::NoMatch(Some(won(Side::Peer, WonBy::Destruction))),
            "Defeat",
            "Ben's game says that Ben won the match: all your buildings",
        ),
        (
            EndReason::Disputed(won(Side::Peer, WonBy::Destruction)),
            "The two games do not agree on the end",
            "in this game it was not",
        ),
        (
            EndReason::NoMatch(Some(Outcome::Nobody(NoWinner::Stalemate))),
            "The match is over",
            "no winner",
        ),
        (EndReason::NotLoaded, "The match did not start", "loading"),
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
        let title = if reason == EndReason::TimedOut {
            "The connection to Ben was lost"
        } else {
            title
        };
        assert!(failure.starts_with(title), "{failure}");
        assert!(failure.contains(part), "{failure}");
        // What the other side tells of the match is its word; this one knows of no match to be won.
        let is_told = matches!(reason, EndReason::NoMatch(Some(_)));
        assert!(is_told || !failure.contains("winner"), "{failure}");
        assert_eq!(net.match_sign(), None);
        assert_eq!(net.lobby_sign(&content()), None);
    }
    Ok(())
}

/// The screens of Ada, the host, whose closed game has left a ticket.
fn offered() -> Result<NetScreens, Box<dyn std::error::Error>> {
    let ticket = ReturnTicket {
        identity: Identity {
            build: Label::new("test")?,
            rules: RulesDigest(1),
        },
        role: Role::Host,
        own: "0.0.0.0:7250".parse()?,
        peer: "10.0.0.7:4000".parse()?,
        host_name: None,
        setup: setup("pit")?,
        key: MatchKey::from_bytes([1; 8]),
    };
    Ok(NetScreens {
        offer: Some(Box::new(Offer::of(&ticket))),
        ..NetScreens::default()
    })
}

#[test]
fn a_host_that_goes_back_into_its_match_can_wait_for_a_guest_after_it() -> TestResult {
    let mut net = offered()?;
    let sign = net.lobby_sign(&content()).ok_or("an offer")?;
    assert_eq!(sign.title, "Your match with Ben was interrupted");
    assert_eq!(
        sign.buttons,
        [NetButton::GoBack, NetButton::Setup, NetButton::GiveUp]
    );
    net.go_back(&content())?;
    assert_eq!(net.take_request(), Some(NetRequest::Return(None)));
    let agreed = setup("pit")?;
    for (stage, title, button) in [
        (ReturnStage::Asks, "Looking for Ben", NetButton::Cancel),
        (
            ReturnStage::Receives,
            "Fetching the match",
            NetButton::Leave,
        ),
    ] {
        net.observe(&SessionReport {
            coming_back: Some(stage),
            ..report(Phase::Returning, None)
        });
        let sign = net.lobby_sign(&content()).ok_or("a sign")?;
        assert_eq!(sign.title, title);
        assert_eq!(sign.buttons, [button]);
    }
    net.observe(&report(Phase::Replaying(&agreed), None));
    assert!(matches!(net.view(), NetView::Agreed { .. }));
    net.ask_about(Parting::Leave);
    let sign = net.lobby_sign(&content()).ok_or("a question")?;
    assert_eq!(sign.title, "Leave the match with Ben?");
    assert_eq!(sign.lines, [view::LEAVE_NOTE]);
    net.observe(&report(Phase::Playing(&agreed), None));
    assert!(!net.is_coming_back());
    assert_eq!(net.parting(), None, "the match goes on");
    net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
    net.wait_again();
    assert_eq!(net.take_request(), Some(NetRequest::Leave));
    net.resume_hosting();
    assert!(matches!(net.take_request(), Some(NetRequest::Host(it)) if it.port == 7250));
    Ok(())
}

#[test]
fn a_player_who_looks_for_the_other_one_reads_how_long_that_makes_sense() -> TestResult {
    let mut sides = [offered()?, offered_to_guest(None)?];
    for (net, moved) in sides
        .iter_mut()
        .zip(["what is my IP", "press \"Cancel\" and type it"])
    {
        net.go_back(&content())?;
        let asks = SessionReport {
            coming_back: Some(ReturnStage::Asks),
            ..report(Phase::Returning, None)
        };
        let mut words = |waits_left, since, detail| {
            net.observe(&SessionReport {
                waits_left,
                since: Duration::from_secs(since),
                detail,
                ..asks
            });
            let sign = net.lobby_sign(&content()).ok_or("a sign")?;
            Ok::<_, &str>(sign.lines.join("\n"))
        };
        let early = words(Some(Duration::from_millis(492_300)), 14, None)?;
        assert!(early.contains("for up to 8:13 more"), "{early}");
        assert!(!early.contains("Nobody has answered yet"), "{early}");
        let late = words(None, 1, Some("The port is taken."))?;
        assert!(!late.contains("for up to"), "it is not known: {late}");
        for part in ["Nobody has answered yet", moved, "The port is taken."] {
            assert!(late.contains(part), "{late}");
        }
        net.stop_looking();
        assert!(matches!(net.take_request(), Some(NetRequest::Return(None))));
        assert_eq!(net.take_request(), Some(NetRequest::StopLooking));
        assert!(!net.is_on());
    }
    Ok(())
}

/// The screens of Ben, the guest of a host he knows by `name`, or by an address.
fn offered_to_guest(name: Option<&str>) -> Result<NetScreens, Box<dyn std::error::Error>> {
    let ticket = ReturnTicket {
        identity: Identity {
            build: Label::new("test")?,
            rules: RulesDigest(1),
        },
        role: Role::Guest,
        own: "0.0.0.0:4000".parse()?,
        peer: "203.0.113.7:7300".parse()?,
        host_name: name.map(JoinAddress::parse).transpose()?,
        setup: setup("pit")?,
        key: MatchKey::from_bytes([1; 8]),
    };
    let mut net = NetScreens::default();
    net.offer(&ticket);
    // The try before, whose text is there to be corrected, does not change what the ticket says.
    let typed = std::mem::replace(&mut net.host_address, "typed.before".into());
    net.offer(&ticket);
    assert_eq!(net.host_address, "typed.before");
    net.host_address = typed;
    Ok(net)
}

#[test]
fn a_guest_goes_back_to_the_address_that_is_typed_and_a_name_is_looked_up_again() -> TestResult {
    let mut net = offered_to_guest(None)?;
    let sign = net.lobby_sign(&content()).ok_or("an offer")?;
    assert_eq!(sign.field.as_deref(), Some("Address of Ada's game"));
    assert_eq!(net.host_address, "203.0.113.7:7300");
    for wrong in ["", "http://ada", "1.2.3"] {
        net.host_address = wrong.into();
        assert!(net.go_back(&content()).is_err(), "{wrong}");
        assert!(net.offers_way_back() && net.take_request().is_none());
    }
    // Without a port it is the one the host had.
    net.host_address = " 198.51.100.4 ".into();
    net.go_back(&content())?;
    let moved = JoinAddress::parse("198.51.100.4:7300")?;
    let request = net.take_request();
    assert_eq!(request, Some(NetRequest::Return(Some(moved.clone()))));
    let last = "203.0.113.7:7300".to_owned();
    let asked = |net: &NetScreens| net.joined.as_ref().map(|it| it.address.to_string());
    assert_eq!(asked(&net), Some(last), "nobody has answered there");
    let agreed = setup("pit")?;
    net.observe(&SessionReport {
        search: Some((Search::Found, &moved)),
        ..report(Phase::Replaying(&agreed), None)
    });
    assert_eq!(asked(&net), Some(moved.to_string()), "to play again there");
    assert_eq!(net.entry.address, moved.to_string());

    let mut net = offered_to_guest(None)?;
    net.go_back(&content())?;
    assert_eq!(net.take_request(), Some(NetRequest::Return(None)));
    let mut net = offered_to_guest(Some("ada.example.org"))?;
    assert_eq!(net.host_address, "ada.example.org:7250");
    net.go_back(&content())?;
    let name = JoinAddress::parse("ada.example.org")?;
    let request = net.take_request();
    assert_eq!(request, Some(NetRequest::Return(Some(name))));
    Ok(())
}

/// What cannot be an address keeps nobody from giving the match up.
#[test]
fn a_guest_who_gives_up_has_the_host_told_at_the_typed_address_too() -> TestResult {
    let moved = Some(JoinAddress::parse("198.51.100.4:7300")?);
    let name = Some(JoinAddress::parse("ada.example.org")?);
    for (known, typed, told) in [
        (None, Some("198.51.100.4"), moved),
        (None, Some("http://ada"), None),
        (None, None, None),
        (Some("ada.example.org"), None, name),
    ] {
        let mut net = offered_to_guest(known)?;
        if let Some(typed) = typed {
            net.host_address = typed.into();
        }
        net.give_up();
        assert_eq!(net.take_request(), Some(NetRequest::GiveUp(told)));
        assert!(!net.offers_way_back());
    }
    Ok(())
}

/// The report of a match against somebody who has been silent for `seconds`.
fn silent_for(agreed: &MatchSetup, seconds: u64) -> SessionReport<'_> {
    let silence = Duration::from_secs(seconds);
    SessionReport {
        outage_left: Some(OUTAGE_LIMIT.saturating_sub(silence)),
        ..report(Phase::Playing(agreed), Some(Wait::Peer(silence)))
    }
}

#[test]
fn a_guest_looks_for_a_silent_host_at_a_new_address_without_leaving_the_match() -> TestResult {
    let agreed = setup("pit")?;
    let mut net = joining()?;
    net.observe(&report(Phase::Playing(&agreed), None));
    while net.take_request().is_some() {}
    net.observe(&silent_for(&agreed, 29));
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!((sign.field, sign.buttons), (None, &[NetButton::Leave][..]));
    net.observe(&silent_for(&agreed, 30));
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!(sign.field.as_deref(), Some("Address of Ada's game"));
    assert_eq!(sign.buttons, [NetButton::Seek, NetButton::Leave]);
    assert_eq!(net.host_address, "10.0.0.7:7250");
    let last = sign.lines.last().ok_or("lines")?;
    assert!(last.ends_with("type it here:"), "{last}");

    let words = |net: &NetScreens| {
        let sign = net.match_sign().ok_or("a sign")?;
        Ok::<_, &str>(sign.lines.join("\n"))
    };
    net.host_address = "10.0.0".into();
    net.seek();
    assert_eq!(net.take_request(), None);
    assert!(words(&net)?.contains("This is not an address"));
    net.host_address = "ada.example.org".into();
    net.seek();
    let name = JoinAddress::parse("ada.example.org")?;
    assert_eq!(net.take_request(), Some(NetRequest::Seek(name.clone())));
    for (search, part) in [
        (Search::Asked, "Looking for Ada at ada.example.org too"),
        (
            Search::Unknown,
            "No computer was found by the name ada.example.org.",
        ),
        (
            Search::SamePlace,
            "The name ada.example.org still leads to the address where Ada was before. Nobody answers",
        ),
    ] {
        net.observe(&SessionReport {
            search: Some((search, &name)),
            ..silent_for(&agreed, 40)
        });
        let words = words(&net)?;
        assert!(words.contains(part), "{words}");
        assert!(words.ends_with("type it here:"), "{words}");
        assert!(!words.contains("not an address"), "{words}");
    }
    net.observe(&SessionReport {
        search: Some((Search::Found, &name)),
        ..report(Phase::Playing(&agreed), None)
    });
    assert_eq!(net.address.to_string(), "ada.example.org:7250");
    // While the other one comes back they are there already.
    net.observe(&SessionReport {
        coming_back: Some(ReturnStage::Asks),
        ..silent_for(&agreed, 40)
    });
    assert_eq!(net.match_sign().ok_or("a sign")?.field, None);
    Ok(())
}

#[test]
fn a_host_reads_after_a_while_that_its_own_address_may_have_changed() -> TestResult {
    let agreed = setup("pit")?;
    let mut net = playing(None)?;
    for (seconds, peer_is_near, tells) in [(29, false, false), (30, false, true), (30, true, false)]
    {
        net.observe(&SessionReport {
            peer_is_near,
            ..silent_for(&agreed, seconds)
        });
        let sign = net.match_sign().ok_or("a sign")?;
        let words = sign.lines.join("\n");
        assert_eq!(
            words.contains("If Ben joined by a number, tell Ben the new one"),
            tells,
            "{words}"
        );
        assert_eq!((sign.field, sign.buttons), (None, &[NetButton::Leave][..]));
    }
    Ok(())
}

#[test]
fn an_offered_match_is_not_said_to_go_on_before_the_other_game_has_answered() -> TestResult {
    let mut net = offered()?;
    let sign = net.lobby_sign(&content()).ok_or("an offer")?;
    assert!(
        sign.lines[0].contains("It can go on if Ben's game is still open"),
        "{sign:?}"
    );
    net.go_back(&content())?;
    net.observe(&report(Phase::Returning, None));
    net.observe(&report(Phase::Ended(&EndReason::NoAnswer), None));
    let failure = net.failure().ok_or("a failure")?;
    assert_eq!(failure.tone(), Tone::Fault, "{failure}");
    assert!(
        failure.contains("if Ben's was closed too, it cannot go on and nobody knows how it ended."),
        "{failure}"
    );
    Ok(())
}

#[test]
fn another_network_match_begins_only_after_the_offered_one_is_given_up() -> TestResult {
    let mut net = offered()?;
    net.entry.name = "Ada".into();
    net.entry.address = "10.0.0.9:7250".into();
    net.put_offer_aside();
    assert_eq!(net.lobby_sign(&content()), None, "the choices are there");
    assert!(net.aside_note().is_some_and(|note| note.contains("Ben")));
    let choices = Choices {
        own: Some("reds".into()),
        ..Choices::default()
    };
    net.join(&choices)?;
    let sign = net.lobby_sign(&content()).ok_or("a question")?;
    assert_eq!(sign.title, "Give up the match with Ben?");
    assert!(net.offers_way_back());
    net.keep_match();
    assert!(!net.offers_way_back(), "the choices are there again");
    // What was to come after the first question does not come after another one.
    net.show_offer();
    net.ask_about(Parting::GiveUp);
    net.keep_match();
    assert_eq!(net.take_request(), None);
    net.join(&choices)?;
    net.give_up();
    assert_eq!(net.take_request(), Some(NetRequest::GiveUp(None)));
    assert!(matches!(net.take_request(), Some(NetRequest::Join(_))));
    assert_eq!(net.aside_note(), None);
    Ok(())
}

#[test]
fn a_way_back_that_ends_early_says_why_and_waits_for_nobody_else() -> TestResult {
    for (reason, _, _) in every_end()? {
        let mut net = offered()?;
        net.go_back(&content())?;
        net.observe(&SessionReport {
            detail: Some("More."),
            ..report(Phase::Ended(&reason), None)
        });
        let failure = net.failure().ok_or("a failure")?;
        assert!(failure.contains("Ben"), "{failure}");
        assert!(failure.ends_with(". More."), "{failure}");
        assert!(!net.lost_its_guest());
    }
    Ok(())
}

/// Whoever comes back too late reads who won and why, each case in its own words.
#[test]
fn a_way_back_into_an_ended_match_says_how_it_ended() -> TestResult {
    let won = |winner, by| Outcome::Won { winner, by };
    let cases = [
        (won(Side::Own, WonBy::Destruction), "You won", "buildings"),
        (
            won(Side::Own, WonBy::Surrender),
            "You won",
            "They surrendered",
        ),
        (won(Side::Own, WonBy::Leaving), "You won", "They left"),
        (
            won(Side::Peer, WonBy::Destruction),
            "Ben won",
            "your buildings",
        ),
        (
            won(Side::Peer, WonBy::Surrender),
            "Ben won",
            "you surrendered",
        ),
        (won(Side::Peer, WonBy::Leaving), "Ben won", "you left"),
        (
            Outcome::Nobody(NoWinner::Stalemate),
            "no winner",
            "nobody mined",
        ),
        (
            Outcome::Nobody(NoWinner::BothFell),
            "no winner",
            "same moment",
        ),
        (
            Outcome::Nobody(NoWinner::GaveUp(Side::Peer)),
            "no winner",
            "Ben left",
        ),
        (
            Outcome::Nobody(NoWinner::GaveUp(Side::Own)),
            "no winner",
            "You left",
        ),
        (Outcome::Nobody(NoWinner::Outage), "no winner", "too long"),
        (
            Outcome::Nobody(NoWinner::Apart),
            "no winner",
            "no longer agreed",
        ),
        (
            Outcome::Nobody(NoWinner::BothClosed),
            "no winner",
            "both closed",
        ),
    ];
    for (outcome, who, why) in cases {
        let mut net = offered()?;
        net.go_back(&content())?;
        let reason = EndReason::NoMatch(Some(outcome));
        net.observe(&report(Phase::Ended(&reason), None));
        let failure = net.failure().ok_or("a failure")?;
        assert_eq!(failure.tone(), Tone::Result, "{failure}");
        for part in [who, why, "Ben"] {
            assert!(failure.contains(part), "{failure}");
        }
        // Nobody here can check a defeat.
        let is_defeat = matches!(
            outcome,
            Outcome::Won {
                winner: Side::Peer,
                ..
            }
        );
        assert_eq!(failure.contains("Ben's game says"), is_defeat, "{failure}");
    }
    Ok(())
}

#[test]
fn a_match_the_other_side_never_came_to_has_no_winner() -> TestResult {
    let mut net = playing(Some(Wait::Loading))?;
    net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
    assert_eq!(net.match_sign(), None);
    let failure = net.failure().ok_or("a failure")?;
    assert_eq!(
        (&*failure, failure.tone()),
        ("Ben left the match.", Tone::Fault)
    );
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
        let is_guest_gone = matches!(
            reason,
            EndReason::PeerLeft
                | EndReason::PeerGaveUp
                | EndReason::PeerUnplayable
                | EndReason::NotLoaded
                | EndReason::TimedOut
        );
        let to_setup = [NetButton::Setup, NetButton::Exit];
        if is_guest_gone {
            assert_eq!(sign.buttons[0], NetButton::WaitAgain);
        }
        assert_eq!(sign.buttons[usize::from(is_guest_gone)..], to_setup);
        let text = sign.lines.join("\n");
        if reason == EndReason::PeerLeft {
            assert_eq!(sign.title, "Victory");
            assert!(text.starts_with("Ben left the match.\nAda won."), "{text}");
        } else {
            assert_eq!(sign.title, title);
            assert!(text.contains(part), "{text}");
        }
        if reason == EndReason::TimedOut {
            assert!(text.contains("stopped waiting"), "{text}");
        }
        if matches!(
            reason,
            EndReason::TimedOut
                | EndReason::PeerGaveUp
                | EndReason::Desync(_)
                | EndReason::Violation(_)
                | EndReason::Disputed(_)
        ) {
            assert!(text.contains("no winner"), "{text}");
            assert!(text.ends_with("Written to a file."), "{text}");
        }
    }
    Ok(())
}

/// This game saw the interruption that the countdown ends, so what the other one says of it is
/// not in doubt.
#[test]
fn a_player_who_leaves_in_the_countdown_left_an_interrupted_match() -> TestResult {
    let agreed = setup("pit")?;
    let left = Duration::from_secs(3);
    let resuming = Some(Wait::Resuming(left));
    let mut net = playing(None)?;
    net.observe(&SessionReport {
        countdown_left: left,
        ..report(Phase::Playing(&agreed), resuming)
    });
    net.observe(&report(Phase::Ended(&EndReason::PeerGaveUp), None));
    let sign = net.match_sign().ok_or("a sign")?;
    assert_eq!(sign.lines[0], "The match was interrupted when they did.");
    Ok(())
}

/// The words name ten minutes only to a player who has waited for so long, and no winner of a match that
/// never began: one that is paused before its first tick ends sooner.
#[test]
fn a_lost_player_was_waited_for_as_long_as_the_words_say() -> TestResult {
    let agreed = setup("pit")?;
    let paused = Some(Wait::Paused {
        by_us: true,
        by_peer: false,
    });
    let late = Some(Wait::Peer(Duration::from_secs(80)));
    let cases = [
        (
            (false, paused, None),
            "The match did not start",
            "The connection to Ben was lost before it began.",
        ),
        (
            (true, late, Some(Duration::from_millis(16))),
            "Connection lost",
            "The match waited 10 minutes for Ben, but they did not come back.\n\
             The match has no winner.",
        ),
        (
            (
                true,
                late,
                Some(OUTAGE_LIMIT.saturating_sub(Duration::from_secs(80))),
            ),
            "Connection lost",
            "Ben's game says that it heard nothing from this one and stopped waiting.\nThe match has no winner.",
        ),
    ];
    for ((has_ticked, wait, outage_left), title, words) in cases {
        let mut net = hosting()?;
        net.observe(&SessionReport {
            has_ticked,
            outage_left,
            ..report(Phase::Playing(&agreed), wait)
        });
        net.observe(&report(Phase::Ended(&EndReason::TimedOut), None));
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!((&*sign.title, &*sign.lines.join("\n")), (title, words));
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

#[test]
fn both_players_are_named_from_the_agreement_until_the_session_is_left() -> TestResult {
    let agreed = setup("pit")?;
    for (mut net, own, slot) in [(hosting()?, "Ada", 1), (joining()?, "Ben", 4)] {
        assert_eq!(net.players(), None, "nobody has agreed on anything");
        for phase in [Phase::Loading(&agreed), Phase::Playing(&agreed)] {
            net.observe(&report(phase, None));
            let players = net.players().ok_or("the players")?;
            assert_eq!(players.own.shown(), own);
            assert_eq!(players.own.player.0, slot);
            assert_ne!(players.peer.player, players.own.player);
        }
        net.observe(&report(Phase::Ended(&EndReason::PeerLeft), None));
        assert!(net.players().is_some(), "the result names them");
        net.leave();
        assert_eq!(net.players(), None);
    }
    Ok(())
}

/// The name is the other machine's data. Line breaks and marks that turn the writing round are
/// refused with the datagram ([`Label`]); everything else is drawn as it is.
#[test]
fn a_hostile_name_stays_one_bounded_line_of_plain_text() -> TestResult {
    for breaks in ["a\nb", "a\r\nb", "a\u{2028}b", "a\u{85}b", "a\u{202E}b"] {
        assert!(Label::new(breaks).is_err(), "{breaks:?}");
    }
    for (name, shown) in [
        ("<b>Ben</b> {0} **x** &lt;", "<b>Ben</b> {0} **x** &l…"),
        ("WWWWWWWWWWWWWWWWWWWWWWWW", "WWWWWWWWWWWWWWWWWWWWWWWW"),
    ] {
        let mut agreed = setup("pit")?;
        agreed.guest.name = Label::new(name)?;
        let mut net = hosting()?;
        net.observe(&report(
            Phase::Playing(&agreed),
            Some(Wait::Peer(Duration::from_secs(1))),
        ));
        let sign = net.match_sign().ok_or("a sign")?;
        assert_eq!(sign.title, format!("Waiting for {shown}"));
        assert_eq!(net.players().ok_or("the players")?.peer.shown(), shown);
    }
    Ok(())
}

#[test]
fn letters_that_cannot_be_drawn_leave_the_rest_of_a_name_or_the_players_part() -> TestResult {
    let mut agreed = setup("pit")?;
    agreed.host.name = Label::new("\u{674E} Ada \u{9F8D}")?;
    agreed.guest.name = Label::new("\u{674E}\u{9F8D}")?;
    let mut net = joining()?;
    net.observe(&report(Phase::Loading(&agreed), None));
    let shown = |net: &NetScreens| {
        let players = net.players()?;
        Some([players.own.shown(), players.peer.shown()].map(str::to_owned))
    };
    let whole = Some(["\u{674E}\u{9F8D}", "\u{674E} Ada \u{9F8D}"].map(str::to_owned));
    assert_eq!(shown(&net), whole);
    let mut fit = |draws: fn(char) -> bool| {
        if let Some(players) = &mut net.players {
            players.fit(draws);
        }
        shown(&net)
    };
    assert_eq!(
        fit(|letter| letter.is_ascii()),
        Some(["Guest", "Ada"].map(str::to_owned))
    );
    // A font that has them was found.
    assert_eq!(fit(|_| true), whole);
    Ok(())
}
