//! Two sessions over real UDP sockets on this machine.
//!
//! # Responsibility
//! [`UdpLink`] carries a match, refuses strangers once a guest is in, and never blocks. The
//! sockets are real and the time of the sessions is the test's. The delivery is the system's, so
//! what must arrive is waited for in real time, and so are the word that a port is closed, which
//! the system rations, and the way back into a match, which has more steps than a frame count
//! should guess at.

#[path = "support/network.rs"]
mod network;
#[path = "support/sockets.rs"]
mod sockets;

#[cfg(target_os = "linux")]
use lockstep::LastGuest;
use lockstep::{
    EndReason, GoneHint, Lockstep, MatchKey, NoWinner, Outcome, Phase, ReopenError, Side, UdpLink,
    MAX_DATAGRAM, MAX_PLACES, PROTOCOL_VERSION,
};
use network::{guest_config, host_config, offered, play_due, welcome, TestResult};
use sim_types::{EntityId, PlayerCommand, PlayerId, Tick, UnitOrder};
use sockets::run_until;
use std::net::{SocketAddr, UdpSocket};
use std::thread::sleep;
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(20);

/// Whether this computer speaks IPv6 with itself, which GitHub's may not. Says so if a test has to
/// leave that part out.
fn has_ipv6() -> bool {
    match UdpSocket::bind("[::1]:0") {
        Ok(_) => true,
        Err(error) => {
            println!("left out: this computer has no IPv6 ({error})");
            false
        }
    }
}

#[test]
fn a_match_runs_over_local_sockets_and_strangers_are_ignored() -> TestResult {
    let host_link = UdpLink::host("127.0.0.1:0")?;
    let address = host_link.local_address()?;
    let mut links = [host_link, UdpLink::join(address)?];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    let frame = |links: &mut [UdpLink; 2], sides: &mut [Lockstep; 2]| -> TestResult {
        stranger.send_to(b"SL\x01\x00\x01 let me in", address)?;
        // Windows reports a datagram longer than the buffer as an error of the socket.
        stranger.send_to(&[0; MAX_DATAGRAM + 100], address)?;
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            link.receive(session, FRAME)?;
            welcome(session);
            if offered(session).is_some() {
                session.begin(0)?;
            }
            play_due(session, |_, turn| Ok(u64::from(turn.bundle.tick.0)))?;
            link.send(session)?;
        }
        Ok(())
    };
    let runs = |side: &Lockstep| side.tick().is_some_and(|tick| tick.0 > 100);
    run_until(1_000, FRAME, || {
        frame(&mut links, &mut sides)?;
        Ok(runs(&sides[0]))
    })?;
    assert!(matches!(sides[0].phase(), Phase::Playing(_)));
    assert!(runs(&sides[0]));
    sides[0].leave();
    let left = Phase::Ended(&EndReason::PeerLeft);
    run_until(50, FRAME, || {
        frame(&mut links, &mut sides)?;
        Ok(sides[1].phase() == left)
    })?;
    assert_eq!(sides[1].phase(), left);
    Ok(())
}

/// The host leaves while the line is cut and hosts again on its port. The old guest comes back to
/// that port, and a new one, too.
#[test]
fn a_host_that_hosts_again_on_its_port_still_says_goodbye_to_the_last_guest() -> TestResult {
    let mut host_link = UdpLink::host("127.0.0.1:0")?;
    let address = host_link.local_address()?;
    let mut old_link = UdpLink::join(address)?;
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?;
    let mut old = Lockstep::join(guest_config("b")?, 2_222);
    let frame = |link: &mut UdpLink, session: &mut Lockstep| -> TestResult {
        link.receive(session, FRAME)?;
        welcome(session);
        if offered(session).is_some() {
            session.begin(0)?;
        }
        play_due(session, |_, turn| Ok(u64::from(turn.bundle.tick.0)))?;
        Ok(link.send(session)?)
    };
    run_until(500, FRAME, || {
        frame(&mut host_link, &mut host)?;
        frame(&mut old_link, &mut old)?;
        Ok(old.tick().is_some_and(|tick| tick.0 > 0))
    })?;
    assert!(old.tick().is_some_and(|tick| tick.0 > 0));
    // The guest hears nothing, and what it says is lost. What it said before may still be on its
    // way, so the silence is waited for.
    run_until(300, FRAME, || {
        frame(&mut host_link, &mut host)?;
        Ok(host.outage_left().is_some())
    })?;
    assert!(host.outage_left().is_some());
    host.leave();
    while host.outgoing().is_some() {}
    host_link.part(host.take_farewell());
    assert!(host_link.has_farewells());

    let mut host = Lockstep::host(host_config(["a", "b"], 6)?, 3_333)?;
    let mut new_link = UdpLink::join(address)?;
    let mut new = Lockstep::join(guest_config("b")?, 4_444);
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    stranger.set_nonblocking(true)?;
    let mut goodbye = b"SL\x00\x00\x04 goodbye".to_vec();
    goodbye[2..4].copy_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    let runs = |side: &Lockstep| side.tick().is_some_and(|tick| tick.0 > 50);
    let gave_up = Phase::Ended(&EndReason::PeerGaveUp);
    run_until(500, FRAME, || {
        stranger.send_to(&goodbye, address)?;
        frame(&mut host_link, &mut host)?;
        frame(&mut old_link, &mut old)?;
        frame(&mut new_link, &mut new)?;
        Ok(old.phase() == gave_up && !host_link.has_farewells() && runs(&new))
    })?;
    assert_eq!(old.phase(), gave_up);
    assert!(!host_link.has_farewells(), "the old guest confirmed it");
    assert!(runs(&new));
    assert!(matches!(host.phase(), Phase::Playing(_)));
    let answer = stranger.recv_from(&mut [0; MAX_DATAGRAM]);
    assert!(answer.is_err(), "a stranger is not answered");

    // Without a next session the farewell goes on alone.
    new.leave();
    while new.outgoing().is_some() {}
    new_link.part(new.take_farewell());
    run_until(500, FRAME, || {
        new_link.linger(FRAME)?;
        frame(&mut host_link, &mut host)?;
        Ok(host.phase() == Phase::Ended(&EndReason::PeerLeft) && !new_link.has_farewells())
    })?;
    assert_eq!(host.phase(), Phase::Ended(&EndReason::PeerLeft));
    assert!(!new_link.has_farewells());
    Ok(())
}

/// Most frames of real length, 10 s, until the system must have said that a port is closed.
const REFUSAL_FRAMES: usize = 500;

/// Frames of real length, 1 s, in which an open port is watched for a false refusal: longer than
/// Windows held a true one back.
const OPEN_FRAMES: usize = 50;

/// A killed program says no goodbye, but its computer says that its port is closed. One that only
/// stands still keeps its port.
///
/// The frames that look for the refusal last as long as in the game. Windows gives out only a
/// hundred or two at once, for the whole computer, and then none for up to half a second. Frames
/// without a pause use them up in a millisecond or two, and the next pair of sessions hears nothing.
#[test]
fn a_program_that_is_gone_is_told_from_one_that_stands_still() -> TestResult {
    for gone in 0..2 {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let address = host_link.local_address()?;
        let mut links = [Some(host_link), Some(UdpLink::join(address)?)];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        let frame = |links: &mut [Option<UdpLink>; 2], sides: &mut [Lockstep; 2]| -> TestResult {
            for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
                let Some(link) = link else {
                    continue;
                };
                link.receive(session, FRAME)?;
                welcome(session);
                if offered(session).is_some() {
                    session.begin(0)?;
                }
                play_due(session, |_, turn| Ok(u64::from(turn.bundle.tick.0)))?;
                link.send(session)?;
            }
            Ok(())
        };
        run_until(500, FRAME, || {
            frame(&mut links, &mut sides)?;
            Ok(sides.iter().all(|side| side.tick().is_some()))
        })?;
        let left = 1 - gone;
        let still = links[gone].take();
        run_until(500, FRAME, || {
            frame(&mut links, &mut sides)?;
            Ok(sides[left].outage_left().is_some())
        })?;
        assert!(sides[left].outage_left().is_some());
        for _ in 0..OPEN_FRAMES {
            frame(&mut links, &mut sides)?;
            assert_eq!(sides[left].gone_hint(), None, "its port is open");
            sleep(FRAME);
        }
        drop(still);
        for _ in 0..REFUSAL_FRAMES {
            if sides[left].gone_hint().is_some() {
                break;
            }
            frame(&mut links, &mut sides)?;
            sleep(FRAME);
        }
        assert!(sides[left].outage_left().is_some(), "it ends nothing");
        assert_eq!(sides[left].gone_hint(), Some(GoneHint::PortClosed));
    }
    Ok(())
}

/// How long a computer may stand still in these tests, in session time: longer than the first load of
/// a match on a slow one took (52 s).
const STANDSTILL: Duration = Duration::from_secs(60);

/// Gives ten orders to a large army, which take more than one datagram.
fn order_army(side: &mut Lockstep, player_id: PlayerId) -> TestResult {
    for _ in 0..10 {
        side.submit(PlayerCommand {
            player_id,
            entities: (0..200).map(|unit| EntityId(900_000 + unit)).collect(),
            order: UnitOrder::Stop,
            queue: false,
        })?;
    }
    Ok(())
}

/// Runs `side` for [`STANDSTILL`] while its peer reads nothing. The system has taken every datagram
/// before the call that sends it returns, so nothing is waited for.
fn wait_alone(
    link: &mut UdpLink,
    side: &mut Lockstep,
    mut each_frame: impl FnMut() -> TestResult,
) -> TestResult {
    for _ in 0..STANDSTILL.as_millis() / FRAME.as_millis() {
        client_frame(link, side)?;
        each_frame()?;
    }
    Ok(())
}

/// The one who stands still finds the goodbye although the other program is gone by then: what that
/// one said while it waited has left room for it in the socket.
#[test]
fn a_goodbye_is_heard_after_a_standstill_of_a_minute() -> TestResult {
    for (still, leaver) in [(0, PlayerId(1)), (1, PlayerId(0))] {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let guest_link = UdpLink::join(host_link.local_address()?)?;
        let mut links = [host_link, guest_link];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        play_beyond(20, &mut links, &mut sides, || Ok(()))?;
        let [host_link, guest_link] = links;
        let [host, guest] = sides;
        let (mut link, mut side, mut gone_link, mut gone) = if still == 0 {
            (host_link, host, guest_link, guest)
        } else {
            (guest_link, guest, host_link, host)
        };
        order_army(&mut gone, leaver)?;
        wait_alone(&mut gone_link, &mut gone, || Ok(()))?;
        gone.close();
        for _ in 0..5 {
            gone_link.receive(&mut gone, FRAME * 2)?;
            gone_link.send(&mut gone)?;
        }
        drop((gone_link, gone));
        let gave_up = Phase::Ended(&EndReason::PeerGaveUp);
        run_until(0, FRAME, || {
            client_frame(&mut link, &mut side)?;
            Ok(side.phase() == gave_up)
        })?;
        assert_eq!(side.phase(), gave_up, "side {still}");
    }
    Ok(())
}

/// Everything a side sends to a silent peer in a minute, orders for a large army under way and the
/// knocks included, fits into a socket that nobody reads. Linux keeps 222
/// datagrams of up to some 300 bytes, or 93 longer ones (measured on 6.12); Windows gives 65,536 bytes.
#[test]
fn what_a_silent_peer_is_sent_in_a_minute_fits_into_its_socket() -> TestResult {
    const MOST_DATAGRAMS: usize = 185;
    const MOST_BYTES: usize = 30_000;
    for (waiting, player_id) in [(0, PlayerId(0)), (1, PlayerId(1))] {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let address = host_link.local_address()?;
        // The line between the two, which can hold back and count what the waiting side says.
        let line = UdpSocket::bind("127.0.0.1:0")?;
        line.set_nonblocking(true)?;
        let guest_link = UdpLink::join(line.local_addr()?)?;
        let guest_address = guest_link.local_address()?;
        let mut links = [host_link, guest_link];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        let mut buffer = [0; MAX_DATAGRAM + 1];
        play_beyond(20, &mut links, &mut sides, || {
            while let Ok((length, from)) = line.recv_from(&mut buffer) {
                let to = if from == address {
                    guest_address
                } else {
                    address
                };
                line.send_to(&buffer[..length], to)?;
            }
            Ok(())
        })?;
        while line.recv_from(&mut buffer).is_ok() {}
        order_army(&mut sides[waiting], player_id)?;
        let (mut knocks, mut datagrams, mut bytes) = (0, 0, 0);
        wait_alone(&mut links[waiting], &mut sides[waiting], || {
            while let Ok((length, _)) = line.recv_from(&mut buffer) {
                knocks += usize::from(length == 1);
                datagrams += 1;
                bytes += length;
            }
            Ok(())
        })?;
        println!("side {waiting}: {datagrams} datagrams, {knocks} of them knocks, {bytes} bytes");
        assert!(knocks > 0 && datagrams <= MOST_DATAGRAMS, "{datagrams}");
        assert!(bytes <= MOST_BYTES, "{bytes}");
    }
    Ok(())
}

/// A router between the two that gives the guest a new port, while a stranger sends copies of
/// what it passes on.
#[test]
fn a_guest_behind_a_restarted_router_is_answered_at_its_new_port() -> TestResult {
    let host_link = UdpLink::host("127.0.0.1:0")?;
    let address = host_link.local_address()?;
    let socket = || -> std::io::Result<UdpSocket> {
        let socket = UdpSocket::bind("127.0.0.1:0")?;
        socket.set_nonblocking(true)?;
        Ok(socket)
    };
    let (inside, mut outside, stranger) = (socket()?, socket()?, socket()?);
    let guest_link = UdpLink::join(inside.local_addr()?)?;
    let guest_address = guest_link.local_address()?;
    let mut links = [host_link, guest_link];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    let mut buffer = [0; MAX_DATAGRAM];
    let mut ticks = [0; 2];
    for port in 0..3 {
        let reached = ticks;
        run_until(500, FRAME, || {
            while let Ok((length, _)) = inside.recv_from(&mut buffer) {
                outside.send_to(&buffer[..length], address)?;
                if port > 0 {
                    stranger.send_to(&buffer[..length], address)?;
                }
            }
            while let Ok((length, _)) = outside.recv_from(&mut buffer) {
                inside.send_to(&buffer[..length], guest_address)?;
            }
            for (side, (link, session)) in links.iter_mut().zip(sides.iter_mut()).enumerate() {
                link.receive(session, FRAME)?;
                welcome(session);
                if offered(session).is_some() {
                    session.begin(0)?;
                }
                play_due(session, |_, turn| {
                    ticks[side] = turn.bundle.tick.0;
                    Ok(u64::from(ticks[side]))
                })?;
                link.send(session)?;
            }
            Ok(ticks
                .iter()
                .zip(reached)
                .all(|(now, then)| *now > then + 50))
        })?;
        assert!(
            ticks
                .iter()
                .zip(reached)
                .all(|(now, then)| *now > then + 50),
            "{ticks:?} after {reached:?}"
        );
        outside = socket()?;
    }
    let heard = stranger
        .recv_from(&mut buffer)
        .map_err(|error| error.kind());
    assert_eq!(heard, Err(std::io::ErrorKind::WouldBlock));
    Ok(())
}

/// Most frames of real length, 30 s, that a match may take to start or to go on.
const MEETING_FRAMES: usize = 1_500;

/// One frame of a client whose world's checksum is its last tick.
fn client_frame(link: &mut UdpLink, session: &mut Lockstep) -> TestResult {
    link.receive(session, FRAME)?;
    welcome(session);
    if offered(session).is_some() {
        session.begin(0)?;
    }
    if matches!(session.phase(), Phase::Replaying(_)) {
        let mut last = 0;
        while let Some(turn) = session.next_recorded() {
            last = turn.bundle.tick.0;
        }
        session.rejoin(Tick(last + 1), u64::from(last))?;
    }
    play_due(session, |_, turn| Ok(u64::from(turn.bundle.tick.0)))?;
    Ok(link.send(session)?)
}

/// Runs frames of real length until both sides have run ticks beyond `tick` and neither waits.
fn play_beyond(
    tick: u32,
    links: &mut [UdpLink; 2],
    sides: &mut [Lockstep; 2],
    mut between: impl FnMut() -> TestResult,
) -> TestResult {
    for _ in 0..MEETING_FRAMES {
        between()?;
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            client_frame(link, session)?;
        }
        let plays = |side: &Lockstep| {
            side.tick().is_some_and(|now| now.0 > tick)
                && side.outage_left().is_none()
                && side.coming_back_stage().is_none()
        };
        if sides.iter().all(plays) {
            return Ok(());
        }
        sleep(FRAME);
    }
    Err(format!(
        "not beyond {tick}: {:?}",
        sides.each_ref().map(Lockstep::phase)
    )
    .into())
}

/// The session of a restarted game on `side`, on the way back into the match of `key`.
fn returning(side: usize, key: MatchKey, token: u64) -> Result<Lockstep, network::AnyError> {
    let session = if side == 0 {
        Lockstep::host(host_config(["a", "b"], 5)?, token)?
    } else {
        Lockstep::join(guest_config("b")?, token)
    };
    Ok(session.coming_back(key))
}

/// A closed game comes back at its old port, and a guest's from a new one, too. All the while a
/// stranger wants the place with a key of its own making, and is there first.
#[test]
fn either_side_comes_back_into_the_match_and_a_stranger_does_not() -> TestResult {
    let ways = [(0, true), (1, true), (1, false)];
    let homes = if has_ipv6() {
        &["127.0.0.1:0", "[::1]:0"][..]
    } else {
        &["127.0.0.1:0"]
    };
    for (home, (lost, keeps_port)) in homes.iter().flat_map(|home| ways.map(|way| (*home, way))) {
        let host_link = UdpLink::host(home)?;
        let guest_link = UdpLink::join(host_link.local_address()?)?;
        let addresses = [host_link.local_address()?, guest_link.local_address()?];
        let mut links = [host_link, guest_link];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        play_beyond(20, &mut links, &mut sides, || Ok(()))?;
        let key = sides[lost].match_key().ok_or("a match")?;
        let tick = sides[lost].tick().ok_or("a tick")?.0;
        let partner = addresses[1 - lost];
        assert_eq!(links[lost].peer_address(), Some(partner));

        // Lets go of the port.
        links[lost] = UdpLink::host(home)?;
        links[lost] = if keeps_port {
            UdpLink::reopen(addresses[lost], partner, Duration::ZERO)?
        } else {
            UdpLink::join(partner)?
        };
        sides[lost] = returning(lost, key, 3_333)?;
        let stranger = UdpSocket::bind(home)?;
        stranger.set_nonblocking(true)?;
        let question = returning(1, MatchKey::of(1, 2), 4_444)?
            .outgoing()
            .ok_or("it asks")?;
        play_beyond(tick + 20, &mut links, &mut sides, || {
            for address in addresses {
                // Windows may report with either that the port the guest has left is closed.
                stranger.send_to(&question, address).ok();
                stranger.send_to(b"SL let me in", address).ok();
            }
            Ok(())
        })?;
        let now = [links[0].local_address()?, links[1].local_address()?];
        assert_eq!(now[lost] == addresses[lost], keeps_port);
        assert_eq!(links[0].peer_address(), Some(now[1]));
        assert_eq!(links[1].peer_address(), Some(now[0]));
        assert_eq!(sides[lost].match_key(), Some(key));
        let mut buffer = [0; MAX_DATAGRAM];
        let is_answered = (0..100).any(|_| stranger.recv_from(&mut buffer).is_ok());
        assert!(!is_answered, "a stranger is not answered");
    }
    Ok(())
}

/// The guest's router gives it a new port while the host's game is closed. The host knows the old
/// one, or none, and a stranger sends copies of all that the guest says.
#[test]
fn a_host_that_comes_back_finds_its_guest_at_a_new_port() -> TestResult {
    for knows_guest in [true, false] {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let address = host_link.local_address()?;
        let socket = || -> std::io::Result<UdpSocket> {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            socket.set_nonblocking(true)?;
            Ok(socket)
        };
        let (inside, mut outside, stranger) = (socket()?, socket()?, socket()?);
        let guest_link = UdpLink::join(inside.local_addr()?)?;
        let guest_address = guest_link.local_address()?;
        let mut links = [host_link, guest_link];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        let pass_on = |outside: &UdpSocket| -> TestResult {
            let mut buffer = [0; MAX_DATAGRAM];
            while let Ok((length, _)) = inside.recv_from(&mut buffer) {
                outside.send_to(&buffer[..length], address)?;
                stranger.send_to(&buffer[..length], address)?;
            }
            while let Ok((length, _)) = outside.recv_from(&mut buffer) {
                inside.send_to(&buffer[..length], guest_address)?;
            }
            Ok(())
        };
        play_beyond(20, &mut links, &mut sides, || pass_on(&outside))?;
        let key = sides[0].match_key().ok_or("a match")?;
        let tick = sides[0].tick().ok_or("a tick")?.0;
        let old = links[0].peer_address().ok_or("a guest")?;

        links[0] = UdpLink::host("127.0.0.1:0")?;
        links[0] = if knows_guest {
            UdpLink::reopen(address, old, Duration::ZERO)?
        } else {
            UdpLink::host(address)?
        };
        sides[0] = returning(0, key, 3_333)?;
        outside = socket()?;
        play_beyond(tick + 20, &mut links, &mut sides, || pass_on(&outside))?;
        assert_eq!(links[0].peer_address(), Some(outside.local_addr()?));
    }
    Ok(())
}

/// Whether every computer with this system can answer from further addresses that need no setting up.
/// Says so if a test is left out.
fn has_more_addresses() -> bool {
    if cfg!(target_os = "linux") {
        return true;
    }
    println!(
        "left out: Windows takes what is sent to 127.0.0.2 and refuses to send from there, and macOS \
         has 127.0.0.1 alone"
    );
    false
}

/// The guest writes to an address that the host's system would not choose, and a stranger to a third.
#[test]
fn a_host_answers_everybody_from_the_address_they_wrote_to() -> TestResult {
    if !has_more_addresses() {
        return Ok(());
    }
    let host_link = UdpLink::host("0.0.0.0:0")?;
    let port = host_link.local_address()?.port();
    let written_to = SocketAddr::from(([127, 0, 0, 2], port));
    let of_stranger = SocketAddr::from(([127, 0, 0, 3], port));
    let mut links = [host_link, UdpLink::join(written_to)?];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    stranger.set_nonblocking(true)?;
    let question = Lockstep::join(guest_config("b")?, 4_444)
        .outgoing()
        .ok_or("it asks")?;
    play_beyond(1, &mut links, &mut sides, || Ok(()))?;
    let mut answers = 0;
    play_beyond(100, &mut links, &mut sides, || {
        stranger.send_to(&question, of_stranger)?;
        while let Ok((_, sender)) = stranger.recv_from(&mut [0; MAX_DATAGRAM]) {
            assert_eq!(sender, of_stranger);
            answers += 1;
        }
        Ok(())
    })?;
    assert!(answers > 0, "a stranger hears that the host is busy");
    // The guest would have followed the host to any other address.
    assert_eq!(links[1].peer_address(), Some(written_to));
    Ok(())
}

/// The guest's router lets in only what comes from the address that the guest writes to. That changes,
/// the host's game is closed and comes back, and at last the host's old address leads nowhere, though its
/// computer still has it.
#[test]
fn a_host_answers_from_the_address_its_guest_writes_to_now() -> TestResult {
    if !has_more_addresses() {
        return Ok(());
    }
    let socket = || -> std::io::Result<UdpSocket> {
        let socket = UdpSocket::bind("127.0.0.1:0")?;
        socket.set_nonblocking(true)?;
        Ok(socket)
    };
    let host_link = UdpLink::host("0.0.0.0:0")?;
    let port = host_link.local_address()?.port();
    let home = |last| SocketAddr::from(([127, 0, 0, last], port));
    let (inside, outside) = (socket()?, socket()?);
    let guest_link = UdpLink::join(inside.local_addr()?)?;
    let guest_address = guest_link.local_address()?;
    let mut links = [host_link, guest_link];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    // `only` is the address the router lets in, and the guest writes to whichever it hears.
    let mut written_to = home(2);
    let mut tick = 0;
    for (step, only) in [2, 3, 3, 1].map(home).into_iter().enumerate() {
        match step {
            0 | 1 => written_to = only,
            2 => {
                let key = sides[0].match_key().ok_or("a match")?;
                links[0] = UdpLink::host("127.0.0.1:0")?;
                let own = SocketAddr::from(([0, 0, 0, 0], port));
                links[0] = UdpLink::reopen(own, outside.local_addr()?, Duration::ZERO)?;
                sides[0] = returning(0, key, 3_333)?;
            }
            _ => {}
        }
        let mut refused = 0;
        play_beyond(tick + 50, &mut links, &mut sides, || {
            let mut buffer = [0; MAX_DATAGRAM];
            while let Ok((length, _)) = inside.recv_from(&mut buffer) {
                outside.send_to(&buffer[..length], written_to)?;
            }
            while let Ok((length, sender)) = outside.recv_from(&mut buffer) {
                if sender == only {
                    written_to = only;
                    inside.send_to(&buffer[..length], guest_address)?;
                } else {
                    refused += 1;
                }
            }
            Ok(())
        })?;
        assert_eq!(written_to, only);
        // At most what was on its way when the address changed.
        assert!(step > 1 || refused < 10, "{refused} refused at {only}");
        tick = sides[0].tick().ok_or("a tick")?.0;
    }
    Ok(())
}

/// The internet between a guest and a host whose home gets a new address. The guest's router lets in
/// only what comes from an address the guest has written to.
struct Homes {
    host: SocketAddr,
    /// The host's home at its old address and at its new one, as the guest sees it.
    addresses: [UdpSocket; 2],
    /// Where the guest was heard at each of them.
    guests: [Option<SocketAddr>; 2],
    /// The router's side towards the host.
    outside: UdpSocket,
    has_moved: bool,
}

impl Homes {
    fn new(host: SocketAddr) -> Result<Self, network::AnyError> {
        let socket = || -> std::io::Result<UdpSocket> {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            socket.set_nonblocking(true)?;
            Ok(socket)
        };
        Ok(Self {
            host,
            addresses: [socket()?, socket()?],
            guests: [None; 2],
            outside: socket()?,
            has_moved: false,
        })
    }

    fn address(&self, has_moved: bool) -> std::io::Result<SocketAddr> {
        self.addresses[usize::from(has_moved)].local_addr()
    }

    fn pass_on(&mut self) -> TestResult {
        let mut buffer = [0; MAX_DATAGRAM];
        let now = usize::from(self.has_moved);
        for (place, address) in self.addresses.iter().enumerate() {
            while let Ok((length, guest)) = address.recv_from(&mut buffer) {
                self.guests[place] = Some(guest);
                if place == now {
                    self.outside.send_to(&buffer[..length], self.host)?;
                }
            }
        }
        while let Ok((length, _)) = self.outside.recv_from(&mut buffer) {
            if let Some(guest) = self.guests[now] {
                self.addresses[now].send_to(&buffer[..length], guest)?;
            }
        }
        Ok(())
    }
}

/// A match over [`Homes`] that has run for a while, and them.
fn match_between_homes() -> Result<([UdpLink; 2], [Lockstep; 2], Homes), network::AnyError> {
    let host_link = UdpLink::host("127.0.0.1:0")?;
    let mut homes = Homes::new(host_link.local_address()?)?;
    let mut links = [host_link, UdpLink::join(homes.address(false)?)?];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    play_beyond(20, &mut links, &mut sides, || homes.pass_on())?;
    Ok((links, sides, homes))
}

/// Runs frames of real length until `done`, while whoever listens at the wrong address throws what it
/// hears and nonsense back. Returns all it has heard.
fn run_with_a_stranger(
    links: &mut [UdpLink; 2],
    sides: &mut [Lockstep; 2],
    homes: &mut Homes,
    stranger: &UdpSocket,
    done: impl Fn(&[Lockstep; 2], usize) -> bool,
) -> Result<Vec<Vec<u8>>, network::AnyError> {
    let mut heard = Vec::new();
    let mut buffer = [0; MAX_DATAGRAM];
    run_until(0, FRAME, || {
        homes.pass_on()?;
        while let Ok((length, guest)) = stranger.recv_from(&mut buffer) {
            stranger.send_to(&buffer[..length], guest)?;
            stranger.send_to(b"SL let me in", guest)?;
            heard.push(buffer[..length].to_vec());
        }
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            client_frame(link, session)?;
        }
        Ok(done(sides, heard.len()))
    })?;
    assert!(done(sides, heard.len()), "{:?}", sides[1].phase());
    Ok(heard)
}

/// The host's home gets a new address in the middle of a match. The guest's player types a wrong one
/// and then the right one, with the game still open or closed meanwhile.
#[test]
fn a_guest_finds_its_host_at_a_new_address_after_a_wrong_one() -> TestResult {
    for is_closed in [false, true] {
        let (mut links, mut sides, mut homes) = match_between_homes()?;
        let key = sides[1].match_key().ok_or("a match")?;
        let tick = sides[1].tick().ok_or("a tick")?.0;
        let stranger = UdpSocket::bind("127.0.0.1:0")?;
        stranger.set_nonblocking(true)?;
        let wrong = [stranger.local_addr()?];
        homes.has_moved = true;
        let are_apart =
            |sides: &[Lockstep; 2], _| sides.iter().all(|it| it.outage_left().is_some());
        run_with_a_stranger(&mut links, &mut sides, &mut homes, &stranger, are_apart)?;
        let old = homes.address(false)?;
        if is_closed {
            links[1] = UdpLink::join(old)?;
            sides[1] = returning(1, key, 3_333)?;
        }
        let left = sides[0].outage_left();

        links[1].look_at(&wrong);
        let is_heard = |_: &[Lockstep; 2], heard| heard >= 5;
        let heard = run_with_a_stranger(&mut links, &mut sides, &mut homes, &stranger, is_heard)?;
        assert_eq!(
            links[1].peer_address(),
            Some(old),
            "nobody else is believed"
        );
        assert!(sides[0].outage_left() < left, "the host waits as before");
        let shows_key = |it: &Vec<u8>| it.windows(8).any(|bytes| bytes == key.to_bytes());
        assert!(!heard.iter().any(shows_key));

        let right = homes.address(true)?;
        links[1].look_at(&[right]);
        play_beyond(tick + 20, &mut links, &mut sides, || homes.pass_on())?;
        assert_eq!(links[1].peer_address(), Some(right));
        assert_eq!(sides[1].match_key(), Some(key));
        // The place that did not have it is left alone from then on.
        let mut buffer = [0; MAX_DATAGRAM];
        while stranger.recv_from(&mut buffer).is_ok() {}
        let now = sides[1].tick().ok_or("a tick")?.0;
        play_beyond(now + 20, &mut links, &mut sides, || homes.pass_on())?;
        assert!(stranger.recv_from(&mut buffer).is_err());
    }
    Ok(())
}

/// The host's home has lost its IPv4 address and is reached over IPv6 from then on, with the guest's
/// game still open or closed meanwhile.
#[test]
fn a_guest_finds_its_host_at_an_address_of_the_other_family() -> TestResult {
    if !has_ipv6() {
        return Ok(());
    }
    for is_closed in [false, true] {
        let (mut links, mut sides, mut homes) = match_between_homes()?;
        let key = sides[1].match_key().ok_or("a match")?;
        let tick = sides[1].tick().ok_or("a tick")?.0;
        homes.addresses[1] = UdpSocket::bind("[::1]:0")?;
        homes.addresses[1].set_nonblocking(true)?;
        homes.has_moved = true;
        let stranger = UdpSocket::bind("127.0.0.1:0")?;
        stranger.set_nonblocking(true)?;
        let are_apart =
            |sides: &[Lockstep; 2], _| sides.iter().all(|it| it.outage_left().is_some());
        run_with_a_stranger(&mut links, &mut sides, &mut homes, &stranger, are_apart)?;
        if is_closed {
            links[1] = UdpLink::join(homes.address(false)?)?;
            sides[1] = returning(1, key, 3_333)?;
        }
        let right = homes.address(true)?;
        links[1].look_at(&[right]);
        play_beyond(tick + 20, &mut links, &mut sides, || homes.pass_on())?;
        assert_eq!(links[1].peer_address(), Some(right));
        assert_eq!(sides[1].match_key(), Some(key));
    }
    Ok(())
}

/// The peer comes back at its known address while its player has given another one, which is then
/// written to no longer.
#[test]
fn a_host_that_is_back_at_its_old_address_is_not_looked_for_any_more() -> TestResult {
    let (mut links, mut sides, mut homes) = match_between_homes()?;
    let tick = sides[1].tick().ok_or("a tick")?.0;
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    stranger.set_nonblocking(true)?;
    homes.has_moved = true;
    let are_apart = |sides: &[Lockstep; 2], _| sides.iter().all(|it| it.outage_left().is_some());
    run_with_a_stranger(&mut links, &mut sides, &mut homes, &stranger, are_apart)?;
    links[1].look_at(&[stranger.local_addr()?]);
    homes.has_moved = false;
    play_beyond(tick + 20, &mut links, &mut sides, || homes.pass_on())?;
    let mut buffer = [0; MAX_DATAGRAM];
    while stranger.recv_from(&mut buffer).is_ok() {}
    play_beyond(tick + 60, &mut links, &mut sides, || homes.pass_on())?;
    assert!(stranger.recv_from(&mut buffer).is_err());
    assert_eq!(links[1].peer_address(), Some(homes.address(false)?));
    Ok(())
}

/// The host has left the match before the guest, whose game was closed, asks at the new address.
#[test]
fn a_guest_reads_at_the_new_address_that_the_match_is_over() -> TestResult {
    let (mut links, mut sides, mut homes) = match_between_homes()?;
    let key = sides[1].match_key().ok_or("a match")?;
    links[1] = UdpLink::join(homes.address(false)?)?;
    sides[1] = returning(1, key, 3_333)?;
    homes.has_moved = true;
    for _ in 0..200 {
        sides[0].advance(FRAME);
    }
    assert!(sides[0].outage_left().is_some());
    sides[0].leave();
    links[1].look_at(&[homes.address(true)?]);
    let is_over = |sides: &[Lockstep; 2]| matches!(sides[1].phase(), Phase::Ended(_));
    run_until(0, FRAME, || {
        homes.pass_on()?;
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            client_frame(link, session)?;
        }
        Ok(is_over(&sides))
    })?;
    let gave_up = Outcome::Nobody(NoWinner::GaveUp(Side::Peer));
    let over = EndReason::NoMatch(Some(gave_up));
    assert_eq!(sides[1].phase(), Phase::Ended(&over));
    Ok(())
}

/// The host's game was closed. Its player gives the match up and hosts the next one on the same port
/// at once, which another guest joins.
#[test]
fn a_match_is_given_up_beside_the_next_one_on_the_same_port() -> TestResult {
    let host_link = UdpLink::host("127.0.0.1:0")?;
    let address = host_link.local_address()?;
    let old_link = UdpLink::join(address)?;
    let old_address = old_link.local_address()?;
    let mut links = [host_link, old_link];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    play_beyond(20, &mut links, &mut sides, || Ok(()))?;
    let key = sides[0].match_key().ok_or("a match")?;
    let [closed, mut waiting_link] = links;
    let [_, mut waiting] = sides;
    drop(closed);

    let mut given_up = returning(0, key, 3_333)?;
    given_up.leave();
    let mut host_link = UdpLink::host(address)?;
    host_link.carry(old_address, given_up.take_farewell().ok_or("a word")?);
    let mut links = [host_link, UdpLink::join(address)?];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 6)?, 4_444)?,
        Lockstep::join(guest_config("b")?, 5_555),
    ];
    play_beyond(20, &mut links, &mut sides, || {
        client_frame(&mut waiting_link, &mut waiting)
    })?;
    // The word to the old guest and its answer may be later than the next match.
    let gave_up = Phase::Ended(&EndReason::PeerGaveUp);
    run_until(0, FRAME, || {
        client_frame(&mut waiting_link, &mut waiting)?;
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            client_frame(link, session)?;
        }
        Ok(waiting.phase() == gave_up && !links[0].has_farewells())
    })?;
    assert_eq!(waiting.phase(), gave_up);
    assert!(!links[0].has_farewells(), "the old guest answered");
    Ok(())
}

/// What a returning side says would give its token and its proof away.
#[test]
fn a_host_that_comes_back_without_an_address_says_nothing_to_a_stranger() -> TestResult {
    let mut link = UdpLink::host("127.0.0.1:0")?;
    let address = link.local_address()?;
    let mut session = returning(0, MatchKey::of(1, 2), 3_333)?;
    let stranger = UdpSocket::bind("127.0.0.1:0")?;
    stranger.set_nonblocking(true)?;
    for _ in 0..MEETING_FRAMES {
        stranger.send_to(b"SL let me in", address)?;
        link.receive(&mut session, Duration::from_millis(1))?;
        link.send(&mut session)?;
        if session.dropped() > 3 {
            break;
        }
        sleep(FRAME);
    }
    assert!(session.dropped() > 3, "the stranger was heard");
    assert_eq!(link.peer_address(), None);
    assert!(stranger.recv_from(&mut [0; MAX_DATAGRAM]).is_err());
    Ok(())
}

/// Opens a port that this test has just let go of. A program that another test starts holds the
/// sockets of all tests for the moment until it runs, so the first tries may find the port in use.
fn once_free<T, E>(mut open: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..100 {
        if let Ok(opened) = open() {
            return Ok(opened);
        }
        sleep(FRAME);
    }
    open()
}

#[test]
fn a_port_in_use_is_told_and_not_shared() -> TestResult {
    let peer: SocketAddr = "127.0.0.1:7250".parse()?;
    let holder = UdpLink::host("127.0.0.1:0")?;
    let own = holder.local_address()?;
    let soon = UdpLink::reopen(own, peer, Duration::from_secs(1));
    assert!(matches!(soon, Err(ReopenError::Held(held)) if held == own));
    let late = UdpLink::reopen(own, peer, Duration::from_secs(60));
    assert!(matches!(late, Err(ReopenError::Taken(taken)) if taken == own));
    drop(holder);
    let link = once_free(|| UdpLink::reopen(own, peer, Duration::from_secs(60)))?;
    assert_eq!(link.local_address()?, own);
    assert_eq!(link.peer_address(), Some(peer));
    // Kept for documentation, so no computer has it.
    let foreign = UdpLink::reopen("192.0.2.1:7250".parse()?, peer, Duration::ZERO);
    assert!(matches!(foreign, Err(ReopenError::Moved(_))));
    Ok(())
}

#[test]
fn a_guest_of_an_absent_host_waits_without_an_error() -> TestResult {
    // A port that was free a moment ago: the system may answer that nobody listens there.
    let address = UdpSocket::bind("127.0.0.1:0")?.local_addr()?;
    let mut link = UdpLink::join(address)?;
    let mut session = Lockstep::join(guest_config("b")?, 1);
    for _ in 0..100 {
        link.receive(&mut session, FRAME)?;
        link.send(&mut session)?;
    }
    assert_eq!(session.phase(), Phase::Joining);
    Ok(())
}

/// A name with both kinds of address, whose host is at one of them only.
#[test]
fn a_name_with_both_kinds_of_address_is_joined_over_the_one_that_answers() -> TestResult {
    if !has_ipv6() {
        return Ok(());
    }
    for home in ["127.0.0.1:0", "[::1]:0"] {
        let mut host_link = UdpLink::host(home)?;
        let place = host_link.local_address()?;
        let port = place.port();
        let both: [SocketAddr; 2] = [
            ([0, 0, 0, 0, 0, 0, 0, 1], port).into(),
            ([127, 0, 0, 1], port).into(),
        ];
        let mut link = UdpLink::join(&both[..])?;
        let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?;
        let mut guest = Lockstep::join(guest_config("b")?, 2_222);
        run_until(0, FRAME, || {
            client_frame(&mut host_link, &mut host)?;
            client_frame(&mut link, &mut guest)?;
            Ok(guest.tick().is_some())
        })?;
        assert!(guest.tick().is_some(), "{home}: {:?}", guest.phase());
        assert_eq!(link.peer_address(), Some(place));
        // The ticket back into the match names an address that can be opened again.
        let own = link.local_address()?;
        assert!(link.speaks_from(own, place));
        drop(link);
        UdpLink::reopen(own, place, Duration::ZERO)?;
    }
    Ok(())
}

/// The numbers of a computer whose name stands for several.
struct Numbers {
    /// Whoever has the ones that lead nowhere: they read all and throw it back, with nonsense.
    strangers: Vec<UdpSocket>,
    /// How many datagrams each of them has got.
    heard: Vec<usize>,
}

impl Numbers {
    fn new(strangers: usize) -> Result<Self, network::AnyError> {
        let socket = |_| -> std::io::Result<UdpSocket> {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            socket.set_nonblocking(true)?;
            Ok(socket)
        };
        Ok(Self {
            strangers: (0..strangers).map(socket).collect::<Result<_, _>>()?,
            heard: vec![0; strangers],
        })
    }

    fn addresses(&self) -> std::io::Result<Vec<SocketAddr>> {
        self.strangers.iter().map(UdpSocket::local_addr).collect()
    }

    fn answer(&mut self) -> TestResult {
        let mut buffer = [0; MAX_DATAGRAM];
        for (stranger, heard) in self.strangers.iter().zip(&mut self.heard) {
            while let Ok((length, guest)) = stranger.recv_from(&mut buffer) {
                stranger.send_to(&buffer[..length], guest)?;
                stranger.send_to(b"SL let me in", guest)?;
                *heard += 1;
            }
        }
        Ok(())
    }
}

/// A port where nobody listens, so that a system that tells of it refuses what is sent there.
fn closed_port() -> std::io::Result<SocketAddr> {
    UdpSocket::bind("127.0.0.1:0")?.local_addr()
}

/// The host is at one of the numbers. The others belong to somebody else, or refuse what they get.
#[test]
fn a_name_with_several_numbers_is_joined_at_the_one_that_answers() -> TestResult {
    for (before, after, is_one_refused) in
        [(1, 0, false), (0, 1, false), (0, 1, true), (3, 2, false)]
    {
        let case = format!("{before} before, {after} after, one refused: {is_one_refused}");
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let home = host_link.local_address()?;
        let mut numbers = Numbers::new(before + after)?;
        let mut places = numbers.addresses()?;
        places.insert(before, home);
        if is_one_refused {
            places.insert(0, closed_port()?);
        }
        let mut links = [host_link, UdpLink::join(&places[..])?];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        play_beyond(5, &mut links, &mut sides, || numbers.answer())?;
        assert_eq!(links[1].peer_address(), Some(home), "{case}");
        // From here on the host alone is written to.
        let heard = numbers.heard.clone();
        play_beyond(50, &mut links, &mut sides, || numbers.answer())?;
        assert_eq!(numbers.heard, heard, "{case}");
        // The first four are asked, and no more.
        let asked = numbers.heard.iter().filter(|heard| **heard > 0).count();
        assert_eq!(asked, (before + after).min(3), "{case}");
    }
    Ok(())
}

#[test]
fn a_name_whose_numbers_are_all_dead_is_asked_until_the_time_is_up() -> TestResult {
    let mut numbers = Numbers::new(2)?;
    let mut places = numbers.addresses()?;
    places.insert(0, closed_port()?);
    let mut link = UdpLink::join(&places[..])?;
    let mut guest = Lockstep::join(guest_config("b")?, 1);
    run_until(1_000, FRAME, || {
        numbers.answer()?;
        client_frame(&mut link, &mut guest)?;
        Ok(guest.phase() == Phase::Ended(&EndReason::NoAnswer))
    })?;
    assert_eq!(guest.phase(), Phase::Ended(&EndReason::NoAnswer));
    assert!(numbers.heard.iter().all(|heard| *heard > 10));
    Ok(())
}

/// Two numbers lead to the host, and what the guest sends to each arrives from another address, as from a
/// computer with a VPN.
#[test]
fn a_guest_who_reaches_the_host_at_two_numbers_asks_once() -> TestResult {
    if !has_more_addresses() {
        return Ok(());
    }
    let host_link = UdpLink::host("0.0.0.0:0")?;
    let home = SocketAddr::from(([127, 0, 0, 1], host_link.local_address()?.port()));
    let mut ways = Vec::new();
    for own in ["127.0.0.2:0", "127.0.0.3:0"] {
        let way = UdpSocket::bind(own)?;
        way.set_nonblocking(true)?;
        ways.push(way);
    }
    let places = [ways[0].local_addr()?, ways[1].local_addr()?];
    let guest_link = UdpLink::join(&places[..])?;
    let guest_address = guest_link.local_address()?;
    let mut passed = [0; 2];
    let mut pass_on = || -> TestResult {
        let mut buffer = [0; MAX_DATAGRAM];
        for (way, passed) in ways.iter().zip(&mut passed) {
            while let Ok((length, sender)) = way.recv_from(&mut buffer) {
                let is_guest = sender == guest_address;
                *passed += usize::from(is_guest);
                let to = if is_guest { home } else { guest_address };
                way.send_to(&buffer[..length], to)?;
            }
        }
        Ok(())
    };
    let mut links = [host_link, guest_link];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    // The host's player takes their time.
    let mut asked = 0;
    run_until(0, FRAME, || {
        pass_on()?;
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            link.receive(session, FRAME)?;
            link.send(session)?;
        }
        if let Some(question) = sides[0].question() {
            assert_eq!(question.others, 0);
            asked += 1;
        }
        Ok(asked > 50)
    })?;
    assert!(asked > 50, "{:?}", sides[1].phase());
    play_beyond(20, &mut links, &mut sides, &mut pass_on)?;
    assert_eq!(sides[0].last_guest(), None);
    let kept = links[1].peer_address().ok_or("a host")?;
    let other = usize::from(kept == places[0]);
    assert!((1..5).contains(&passed[other]), "{passed:?}");
    Ok(())
}

#[test]
fn a_name_stands_for_at_most_four_numbers_of_each_kind_in_the_order_of_the_system() -> TestResult {
    let v4 = |last| SocketAddr::from(([192, 0, 2, last], 7250));
    let v6 = |last| SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, last], 7250));
    let given = [
        v6(9),
        v4(6),
        v4(1),
        v4(6),
        v6(2),
        v4(5),
        v4(2),
        v4(4),
        v4(3),
        v6(1),
        v6(9),
        v6(3),
        v6(4),
    ];
    let known = [v4(6), v4(1), v4(5), v4(2), v6(9), v6(2), v6(1), v6(3)];
    assert_eq!(UdpLink::look_up(&given[..])?, known);
    assert_eq!(known.len(), MAX_PLACES);
    Ok(())
}

/// Two guests ask at one port, each over its family. After a no only that one has to wait, and the
/// next match on the port is with a guest of the other family.
#[test]
fn a_host_hears_guests_of_both_families_at_one_port() -> TestResult {
    if !has_ipv6() {
        return Ok(());
    }
    let mut link = UdpLink::host("[::]:0")?;
    let own = link.local_address()?;
    let port = own.port();
    assert_eq!(own.to_string(), format!("[::]:{port}"));
    let homes: [SocketAddr; 2] = [
        ([127, 0, 0, 1], port).into(),
        ([0, 0, 0, 0, 0, 0, 0, 1], port).into(),
    ];
    for refused in 0..2 {
        let [no, yes] = [homes[refused], homes[1 - refused]];
        let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?;
        let mut guests = Vec::new();
        let first = Lockstep::join(guest_config("b")?, 2_222);
        guests.push((UdpLink::join(no)?, first));
        let frame = |link: &mut UdpLink,
                     host: &mut Lockstep,
                     guests: &mut Vec<(UdpLink, Lockstep)>|
         -> TestResult {
            link.receive(host, FRAME)?;
            link.send(host)?;
            for (link, session) in guests {
                client_frame(link, session)?;
            }
            Ok(())
        };
        run_until(0, FRAME, || {
            frame(&mut link, &mut host, &mut guests)?;
            Ok(host.question().is_some())
        })?;
        guests.push((
            UdpLink::join(yes)?,
            Lockstep::join(guest_config("b")?, 3_333),
        ));
        run_until(0, FRAME, || {
            frame(&mut link, &mut host, &mut guests)?;
            Ok(host.question().is_some_and(|question| question.others == 1))
        })?;
        let question = host.question().ok_or("a question")?;
        assert_eq!(question.others, 1, "the other one waits beside it");
        let first = question.id;
        host.answer(first, false);
        // The one that was refused insists, with a new program.
        guests[0] = (
            UdpLink::join(no)?,
            Lockstep::join(guest_config("b")?, 4_444),
        );
        // Less than the two seconds that an address waits after a no.
        for _ in 0..50 {
            frame(&mut link, &mut host, &mut guests)?;
            sleep(Duration::from_millis(2));
        }
        let question = host.question().ok_or("the other one's question")?;
        assert_eq!(question.others, 0, "{no} was refused");
        assert_ne!(question.id, first);
        let id = question.id;
        host.answer(id, true);
        run_until(0, FRAME, || {
            frame(&mut link, &mut host, &mut guests)?;
            Ok(matches!(host.phase(), Phase::Loading(_)))
        })?;
        assert!(
            matches!(host.phase(), Phase::Loading(_)),
            "{:?}",
            host.phase()
        );
        assert_eq!(
            link.peer_address().map(|peer| peer.is_ipv6()),
            Some(yes.is_ipv6())
        );
        host.leave();
        link.send(&mut host)?;
        link.part(host.take_farewell());
    }
    Ok(())
}

/// A program that has the port in one family only keeps a host from it, which holds nothing then. A
/// player who came back into a match over one family opens the other for the next guest.
#[test]
fn a_port_in_use_in_one_family_is_not_half_open() -> TestResult {
    if !has_ipv6() {
        return Ok(());
    }
    let peers: [SocketAddr; 2] = ["127.0.0.1:7250".parse()?, "[::1]:7250".parse()?];
    for (peer, other) in [(peers[0], peers[1]), (peers[1], peers[0])] {
        let both = UdpLink::host("[::]:0")?;
        let own = both.local_address()?;
        assert!(both.speaks_from(own, peer) && both.speaks_from(own, other));
        drop(both);
        let holder = once_free(|| UdpLink::reopen(own, peer, Duration::ZERO))?;
        assert!(holder.speaks_from(own, peer) && !holder.speaks_from(own, other));
        let refused = UdpLink::host(own).map(|_| ()).map_err(|error| error.kind());
        assert_eq!(refused, Err(std::io::ErrorKind::AddrInUse));
        let mut back = once_free(|| UdpLink::reopen(own, other, Duration::ZERO))?;
        assert!(back.is_at(own) && holder.is_at(own));
        assert!(back.open_rest(own).is_err());
        drop(holder);
        once_free(|| back.open_rest(own))?;
        assert!(back.speaks_from(own, peer) && back.speaks_from(own, other));
        assert_eq!(back.local_address()?, own);
    }
    Ok(())
}

/// Runs the test `name` of this file again in a network of its own, in which it may change the rules,
/// and returns whether this is that second run. Says so if this computer does not allow it.
#[cfg(target_os = "linux")]
fn is_in_own_network(name: &str) -> Result<bool, network::AnyError> {
    const MARK: &str = "LOCKSTEP_OWN_NETWORK";
    if std::env::var_os(MARK).is_some() {
        return Ok(true);
    }
    // A rule stands before the one that leads to this machine's own addresses only if that one is moved.
    let prepared = "ip link set lo up && ip rule add pref 100 lookup local && ip rule del pref 0";
    let run = |command: &str| {
        std::process::Command::new("unshare")
            .args(["--user", "--map-root-user", "--net", "sh", "-c", command])
            .arg(std::env::current_exe()?)
            .env(MARK, "1")
            .output()
    };
    if !run(prepared).is_ok_and(|output| output.status.success()) {
        println!("left out: this computer gives no test a network of its own");
        return Ok(false);
    }
    let output = run(&format!("{prepared} && exec \"$0\" --exact {name}"))?;
    let words = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{words}");
    assert!(words.contains("1 passed"), "{words}");
    Ok(false)
}

/// Has this network keep back what is sent to `address`, as a firewall does, or no longer.
#[cfg(target_os = "linux")]
fn bar(address: &str, is_barred: bool) -> TestResult {
    let change = if is_barred { "add" } else { "del" };
    let rule = ["rule", change, "pref", "50", "to", address, "prohibit"];
    let status = std::process::Command::new("ip").args(rule).status()?;
    assert!(status.success());
    Ok(())
}

/// A firewall that loads its rules anew, or a VPN that connects again, keeps everything back for a
/// second. A match is interrupted by that and a goodbye still arrives.
#[cfg(target_os = "linux")]
#[test]
fn a_block_of_a_second_ends_neither_a_match_nor_a_goodbye() -> TestResult {
    if !is_in_own_network("a_block_of_a_second_ends_neither_a_match_nor_a_goodbye")? {
        return Ok(());
    }
    let host_link = UdpLink::host("127.0.0.1:0")?;
    let guest_link = UdpLink::join(host_link.local_address()?)?;
    let mut links = [host_link, guest_link];
    let mut sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
        Lockstep::join(guest_config("b")?, 2_222),
    ];
    play_beyond(20, &mut links, &mut sides, || Ok(()))?;
    bar("127.0.0.1", true)?;
    for _ in 0..50 {
        for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
            client_frame(link, session)?;
        }
    }
    let barred = sides[0].tick().ok_or("a match")?;
    bar("127.0.0.1", false)?;
    play_beyond(barred.0 + 20, &mut links, &mut sides, || Ok(()))?;

    bar("127.0.0.1", true)?;
    sides[1].leave();
    let farewell = sides[1].take_farewell();
    links[1].part(farewell);
    for _ in 0..10 {
        links[1].linger(FRAME)?;
    }
    bar("127.0.0.1", false)?;
    let has_left = |side: &Lockstep| side.phase() == Phase::Ended(&EndReason::PeerLeft);
    run_until(0, FRAME, || {
        links[1].linger(FRAME)?;
        client_frame(&mut links[0], &mut sides[0])?;
        Ok(has_left(&sides[0]))
    })?;
    assert!(has_left(&sides[0]), "{:?}", sides[0].phase());
    Ok(())
}

/// The rule bars one address. Whoever asks from there gets no answer, which the host's player reads,
/// and a friend at another one gets theirs.
#[cfg(target_os = "linux")]
#[test]
fn a_guest_who_cannot_be_answered_does_not_end_the_wait_for_a_friend() -> TestResult {
    if !is_in_own_network("a_guest_who_cannot_be_answered_does_not_end_the_wait_for_a_friend")? {
        return Ok(());
    }
    bar("127.0.0.2", true)?;
    let mut link = UdpLink::host("127.0.0.1:0")?;
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?;
    for (address, last) in [
        ("127.0.0.2:0", Some(&LastGuest::Barred)),
        ("127.0.0.3:0", None),
    ] {
        let hello = Lockstep::join(guest_config("b")?, 9).outgoing();
        let guest = UdpSocket::bind(address)?;
        guest.send_to(&hello.ok_or("a hello")?, link.local_address()?)?;
        run_until(1, FRAME, || {
            link.receive(&mut host, FRAME)?;
            Ok(host.last_guest() == last)
        })?;
        assert_eq!(host.last_guest(), last);
        assert_eq!(host.phase(), Phase::Waiting);
    }
    Ok(())
}

/// Linux refuses a broadcast to a socket that did not ask for the right to it.
#[cfg(target_os = "linux")]
#[test]
fn a_missing_permission_is_told_at_once() -> TestResult {
    let mut session = Lockstep::join(guest_config("b")?, 1);
    let mut link = UdpLink::join("127.255.255.255:7250")?;
    link.receive(&mut session, FRAME * 20)?;
    let refused = link.send(&mut session).map_err(|error| error.kind());
    assert_eq!(refused, Err(std::io::ErrorKind::PermissionDenied));
    Ok(())
}
