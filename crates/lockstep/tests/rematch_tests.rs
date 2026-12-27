//! Two players who have played a match to its end find together for the next one.
//!
//! # Responsibility
//! What each side hears of the other between the two matches, whom a host takes without asking its
//! player, and that nobody else learns or gets anything. Real sockets of this machine carry the
//! datagrams, since the goodbyes of one match and the questions for the next meet in [`UdpLink`];
//! the time is simulated, and what must arrive is waited for in real time.

#[path = "support/network.rs"]
mod network;
#[path = "support/sockets.rs"]
mod sockets;

use lockstep::{EndReason, Lockstep, MatchKey, Phase, UdpLink, Whereabouts, MAX_DATAGRAM};
use network::{guest_config, host_config, offered, play_due, welcome, AnyError, TestResult};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(40);

/// Frames within which news arrive on this network.
const A_MOMENT: usize = 100;

/// Frames of more than ten seconds, after which a silent player counts as not heard any more.
const LONG: usize = 300;

/// One program: its session, if it has one, and the socket it goes on with afterwards.
struct Side {
    link: UdpLink,
    session: Option<Lockstep>,
}

impl Side {
    /// One frame. The player says yes to a question only if `welcoming`.
    fn frame(&mut self, welcoming: bool) -> TestResult {
        let Some(session) = &mut self.session else {
            return Ok(self.link.linger(FRAME)?);
        };
        self.link.receive(session, FRAME)?;
        if welcoming {
            welcome(session);
        }
        if offered(session).is_some() {
            session.begin(0)?;
        }
        play_due(session, |_, turn| Ok(u64::from(turn.bundle.tick.0)))?;
        Ok(self.link.send(session)?)
    }

    /// Leaves the session, whose goodbye goes on over the socket, and says where the player is.
    fn part(&mut self, key: MatchKey, place: Whereabouts) {
        if let Some(mut session) = self.session.take() {
            session.leave();
            self.link.part(session.take_farewell());
        }
        self.link.tell_whereabouts(key, place);
    }

    fn peer(&self, key: MatchKey) -> Option<Whereabouts> {
        let session = self.session.as_ref();
        session
            .filter(|session| session.match_key() == Some(key))
            .map_or_else(
                || self.link.peer_whereabouts(key),
                Lockstep::peer_whereabouts,
            )
    }

    fn is_playing(&self) -> bool {
        let phase = self.session.as_ref().map(Lockstep::phase);
        matches!(phase, Some(Phase::Playing(_)))
    }
}

/// A host and a guest at the result of a match, its key and the host's address.
fn decided() -> Result<([Side; 2], MatchKey, SocketAddr), AnyError> {
    let link = UdpLink::host("127.0.0.1:0")?;
    let address = link.local_address()?;
    let host = Side {
        link,
        session: Some(Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?),
    };
    let guest = Side {
        link: UdpLink::join(address)?,
        session: Some(Lockstep::join(guest_config("b")?, 2_222)),
    };
    let mut sides = [host, guest];
    run_until(&mut sides, A_MOMENT, true, |sides| {
        sides.iter().all(Side::is_playing)
    })?;
    let mut keys = Vec::new();
    for side in &mut sides {
        let phase = side.session.as_ref().map(Lockstep::phase);
        assert!(side.is_playing(), "not playing: {phase:?}");
        let session = side.session.as_mut().ok_or("a session")?;
        session.set_whereabouts(Whereabouts::Result);
        keys.extend(session.match_key());
    }
    assert_eq!(keys[0], keys[1]);
    run_until(&mut sides, A_MOMENT, false, |sides| {
        sides
            .iter()
            .all(|side| side.peer(keys[0]) == Some(Whereabouts::Result))
    })?;
    let places = sides.each_ref().map(|side| side.peer(keys[0]));
    assert_eq!(places, [Some(Whereabouts::Result); 2]);
    Ok((sides, keys[0], address))
}

/// Lets `frames` frames of session time pass.
fn run(sides: &mut [Side], frames: usize, welcoming: bool) -> TestResult {
    run_until(sides, frames, welcoming, |_| true)
}

/// Lets at least `frames` frames of session time pass, and more until `is_there`, which only what
/// the other side sends can bring about.
fn run_until(
    sides: &mut [Side],
    frames: usize,
    welcoming: bool,
    is_there: impl Fn(&[Side]) -> bool,
) -> TestResult {
    sockets::run_until(frames, FRAME, || {
        for side in &mut *sides {
            side.frame(welcoming)?;
        }
        Ok(is_there(sides))
    })
}

fn next_guest(address: SocketAddr, token: u64, key: MatchKey) -> Result<Side, AnyError> {
    Ok(Side {
        link: UdpLink::join(address)?,
        session: Some(Lockstep::join(guest_config("b")?, token).again_after(key)),
    })
}

fn next_host(key: MatchKey) -> Result<Lockstep, AnyError> {
    Ok(Lockstep::host(host_config(["a", "b"], 6)?, 3_333)?.again_after(key))
}

#[test]
fn a_guest_waits_for_its_last_host_and_is_taken_without_a_question() -> TestResult {
    let ([host, mut old], key, address) = decided()?;
    old.part(key, Whereabouts::Again);
    let new = next_guest(address, 4_444, key)?;
    let mut sides = [host, old, new];
    let phase = |side: &Side| side.session.as_ref().map(|it| format!("{:?}", it.phase()));
    let waits = |side: &Side| phase(side).as_deref() == Some("Busy");
    run_until(&mut sides, LONG, false, |sides| {
        sides[0].peer(key) == Some(Whereabouts::Again)
            && sides[1].peer(key) == Some(Whereabouts::Result)
            && waits(&sides[2])
    })?;
    assert_eq!(sides[0].peer(key), Some(Whereabouts::Again));
    assert_eq!(sides[1].peer(key), Some(Whereabouts::Result));
    assert_eq!(phase(&sides[2]).as_deref(), Some("Busy"));

    // On the host's setup screen there is no session, and the guest still hears that it waits.
    sides[0].part(key, Whereabouts::Setup);
    run_until(&mut sides, LONG, false, |sides| {
        sides[1].peer(key) == Some(Whereabouts::Setup) && waits(&sides[2])
    })?;
    assert_eq!(sides[1].peer(key), Some(Whereabouts::Setup));
    assert_eq!(phase(&sides[2]).as_deref(), Some("Busy"));

    sides[0].session = Some(next_host(key)?);
    sides[0].link.tell_whereabouts(key, Whereabouts::Again);
    let both_play = |sides: &[Side]| sides[0].is_playing() && sides[2].is_playing();
    run_until(&mut sides, A_MOMENT, false, both_play)?;
    assert!(both_play(&sides));

    // In the next match both have parted from the last one, and its sockets fall silent.
    for side in &mut sides {
        side.link.tell_whereabouts(key, Whereabouts::Elsewhere);
    }
    run_until(&mut sides, A_MOMENT, false, |sides| {
        !sides[0].link.has_farewells() && !sides[1].link.has_farewells()
    })?;
    assert!(!sides[0].link.has_farewells() && !sides[1].link.has_farewells());
    assert!(both_play(&sides));
    Ok(())
}

#[test]
fn a_player_who_closes_the_game_is_told_from_one_who_is_silent() -> TestResult {
    for closes in [true, false] {
        let ([mut host, mut guest], key, _) = decided()?;
        host.part(key, Whereabouts::Setup);
        if closes {
            guest.part(key, Whereabouts::Again);
            guest.link.tell_closed();
            run(std::slice::from_mut(&mut guest), 5, false)?;
        }
        drop(guest);
        let last_word = if closes {
            Whereabouts::Closed
        } else {
            Whereabouts::Result
        };
        run_until(std::slice::from_mut(&mut host), A_MOMENT, false, |sides| {
            sides[0].peer(key) == Some(last_word)
        })?;
        assert_eq!(host.peer(key), Some(last_word));
        // A late datagram of the guest would start the silence anew.
        run_until(std::slice::from_mut(&mut host), LONG, false, |sides| {
            sides[0].peer(key).is_none()
        })?;
        assert_eq!(host.peer(key), None);
        // The silent one may come back when its line does.
        assert_eq!(host.link.has_farewells(), !closes);
    }
    Ok(())
}

/// Someone who asks the port of a host between two matches, with a key of their own making or with
/// none, is not answered. A waiting host asks its player about them.
#[test]
fn a_stranger_learns_nothing_and_has_to_ask() -> TestResult {
    let ([mut host, mut guest], key, address) = decided()?;
    host.part(key, Whereabouts::Setup);
    let forged = MatchKey::of(1_111, 2_223);
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    stranger.set_nonblocking(true)?;
    let mut hellos = Vec::new();
    for mut session in [
        Lockstep::join(guest_config("b")?, 5).again_after(forged),
        Lockstep::join(guest_config("b")?, 6),
    ] {
        hellos.extend(session.outgoing());
    }
    assert_eq!(hellos.len(), 2);
    sockets::run_until(A_MOMENT, FRAME, || {
        for hello in &hellos {
            stranger.send_to(hello, address)?;
        }
        host.frame(false)?;
        guest.frame(false)?;
        Ok(true)
    })?;
    assert!(stranger.recv_from(&mut [0; MAX_DATAGRAM]).is_err());
    assert_eq!(host.peer(key), Some(Whereabouts::Result), "not Again");

    host.session = Some(next_host(key)?);
    let mut sides = [host, next_guest(address, 7, forged)?];
    let asks = |side: &Side| {
        side.session
            .as_ref()
            .is_some_and(|it| it.question().is_some())
    };
    run_until(&mut sides, A_MOMENT, false, |sides| asks(&sides[0]))?;
    assert!(asks(&sides[0]), "like anybody else");
    // The one who is waited for need not queue behind them.
    let [host, stranger] = sides;
    let mut sides = [host, stranger, next_guest(address, 8, key)?];
    let is_busy = |side: &Side| side.session.as_ref().map(Lockstep::phase) == Some(Phase::Busy);
    run_until(&mut sides, A_MOMENT, false, |sides| {
        sides[0].is_playing() && sides[2].is_playing() && is_busy(&sides[1])
    })?;
    assert!(sides[0].is_playing() && sides[2].is_playing());
    let phase = sides[1].session.as_ref().map(Lockstep::phase);
    assert_eq!(phase, Some(Phase::Busy));
    Ok(())
}

/// Before a match is played to its end nobody says where they are, and a goodbye is all there is.
#[test]
fn a_match_that_is_left_ends_in_silence() -> TestResult {
    let ([_, _], key, _) = decided()?;
    let link = UdpLink::host("127.0.0.1:0")?;
    let address = link.local_address()?;
    let mut sides = [
        Side {
            link,
            session: Some(Lockstep::host(host_config(["a", "b"], 5)?, 11)?.again_after(key)),
        },
        Side {
            link: UdpLink::join(address)?,
            session: Some(Lockstep::join(guest_config("b")?, 22)),
        },
    ];
    run_until(&mut sides, A_MOMENT, true, |sides| {
        sides.iter().all(Side::is_playing)
    })?;
    if let Some(mut session) = sides[1].session.take() {
        session.leave();
        sides[1].link.part(session.take_farewell());
    }
    let left = Some(Phase::Ended(&EndReason::PeerLeft));
    run_until(&mut sides, A_MOMENT, true, |sides| {
        sides[0].session.as_ref().map(Lockstep::phase) == left && !sides[1].link.has_farewells()
    })?;
    let end = sides[0].session.as_ref().map(Lockstep::phase);
    assert_eq!(end, left);
    assert!(!sides[1].link.has_farewells());
    Ok(())
}
