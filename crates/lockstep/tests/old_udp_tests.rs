//! Two sessions over real UDP sockets on this machine.
//!
//! # Responsibility
//! [`UdpLink`] carries a match, refuses strangers once a guest is in, and never blocks. The
//! sockets are real; the time is the test's, so nothing depends on the machine's speed.

#[path = "support/network.rs"]
mod network;

use lockstep::{EndReason, GoneHint, Lockstep, Phase, UdpLink, MAX_DATAGRAM, PROTOCOL_VERSION};
use network::{guest_config, host_config, offered, play_due, welcome, TestResult};
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(20);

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
    let mut ticks = [0_u64; 2];
    let mut run = |links: &mut [UdpLink; 2], sides: &mut [Lockstep; 2], frames| -> TestResult {
        for _ in 0..frames {
            stranger.send_to(b"SL\x01\x00\x01 let me in", address)?;
            // Windows reports a datagram longer than the buffer as an error of the socket.
            stranger.send_to(&[0; MAX_DATAGRAM + 100], address)?;
            for (side, (link, session)) in links.iter_mut().zip(sides.iter_mut()).enumerate() {
                link.receive(session, FRAME)?;
                welcome(session);
                if offered(session).is_some() {
                    session.begin(0)?;
                }
                play_due(session, |_, turn| {
                    ticks[side] = u64::from(turn.bundle.tick.0);
                    Ok(ticks[side])
                })?;
                link.send(session)?;
            }
        }
        Ok(())
    };
    // The local network may deliver after the frame, so the count is generous.
    run(&mut links, &mut sides, 1_000)?;
    assert!(matches!(sides[0].phase(), Phase::Playing(_)));
    assert!(sides[0].tick().is_some_and(|tick| tick.0 > 100));
    sides[0].leave();
    run(&mut links, &mut sides, 50)?;
    assert_eq!(sides[1].phase(), Phase::Ended(&EndReason::PeerLeft));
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
    for _ in 0..500 {
        frame(&mut host_link, &mut host)?;
        frame(&mut old_link, &mut old)?;
    }
    assert!(old.tick().is_some_and(|tick| tick.0 > 0));
    // The guest hears nothing, and what it says is lost.
    for _ in 0..300 {
        frame(&mut host_link, &mut host)?;
    }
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
    for _ in 0..500 {
        stranger.send_to(&goodbye, address)?;
        frame(&mut host_link, &mut host)?;
        frame(&mut old_link, &mut old)?;
        frame(&mut new_link, &mut new)?;
    }
    assert_eq!(old.phase(), Phase::Ended(&EndReason::PeerGaveUp));
    assert!(!host_link.has_farewells(), "the old guest confirmed it");
    assert!(new.tick().is_some_and(|tick| tick.0 > 50));
    assert!(matches!(host.phase(), Phase::Playing(_)));
    let answer = stranger.recv_from(&mut [0; MAX_DATAGRAM]);
    assert!(answer.is_err(), "a stranger is not answered");

    // Without a next session the farewell goes on alone.
    new.leave();
    while new.outgoing().is_some() {}
    new_link.part(new.take_farewell());
    for _ in 0..500 {
        new_link.linger(FRAME)?;
        frame(&mut host_link, &mut host)?;
    }
    assert_eq!(host.phase(), Phase::Ended(&EndReason::PeerLeft));
    assert!(!new_link.has_farewells());
    Ok(())
}

/// A killed program says no goodbye, but its computer says that its port is closed. One that only
/// stands still keeps its port.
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
        let run = |links: &mut [Option<UdpLink>; 2], sides: &mut [Lockstep; 2]| -> TestResult {
            for _ in 0..500 {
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
            }
            Ok(())
        };
        run(&mut links, &mut sides)?;
        let left = 1 - gone;
        let still = links[gone].take();
        run(&mut links, &mut sides)?;
        assert!(sides[left].outage_left().is_some());
        assert_eq!(sides[left].gone_hint(), None, "its port is open");
        drop(still);
        let start = std::time::Instant::now();
        run(&mut links, &mut sides)?;
        println!("PROBE old gone {gone}: 500 frames in {:?}, hint {:?}", start.elapsed(), sides[left].gone_hint());
        assert!(sides[left].outage_left().is_some(), "it ends nothing");
        assert_eq!(sides[left].gone_hint(), Some(GoneHint::PortClosed));
    }
    Ok(())
}

/// A killed program says no goodbye, but its computer says that its port is closed. One that only
/// stands still keeps its port.
#[test]
fn probe_delay() -> TestResult {
    for (gone, settle, pause) in [(0, 0, 0), (1, 0, 0), (0, 0, 1), (1, 0, 1), (0, 100, 0), (1, 100, 0)] {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let address = host_link.local_address()?;
        let mut links = [Some(host_link), Some(UdpLink::join(address)?)];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        let run = |links: &mut [Option<UdpLink>; 2], sides: &mut [Lockstep; 2]| -> TestResult {
            for _ in 0..500 {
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
            }
            Ok(())
        };
        run(&mut links, &mut sides)?;
        let left = 1 - gone;
        let still = links[gone].take();
        run(&mut links, &mut sides)?;
        assert!(sides[left].outage_left().is_some());
        assert_eq!(sides[left].gone_hint(), None, "its port is open");
        std::thread::sleep(Duration::from_millis(settle));
        // A second knocker, new at the moment of the closing, tells the socket from the port.
        let place = still.as_ref().ok_or("gone")?.local_address()?;
        let other = UdpSocket::bind("0.0.0.0:0")?;
        other.set_nonblocking(true)?;
        other.connect(("127.0.0.1", place.port()))?;
        let start = std::time::Instant::now();
        drop(still);
        let dropped = start.elapsed();
        let (mut frames, mut second) = (0, None);
        while sides[left].gone_hint().is_none() && start.elapsed() < Duration::from_secs(5) {
            frames += 1;
            for (link, session) in links.iter_mut().zip(sides.iter_mut()) {
                let Some(link) = link else { continue };
                link.receive(session, FRAME)?;
                link.send(session)?;
            }
            let heard = other.recv(&mut [0; 1]);
            if second.is_none() && heard.is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock) {
                second = Some((frames, start.elapsed()));
            }
            other.send(&[0]).ok();
            if pause > 0 { std::thread::sleep(Duration::from_millis(pause)); }
        }
        println!("PROBE delay gone {gone} settle {settle} pause {pause}: drop took {dropped:?}, hint {:?} after {frames} frames {:?}, second knocker {second:?}", sides[left].gone_hint(), start.elapsed());
    }
    Ok(())
}

/// A killed program says no goodbye, but its computer says that its port is closed. One that only
/// stands still keeps its port.
#[test]
fn probe_trace() -> TestResult {
    use lockstep::trace;
    use std::time::Instant;
    for (variant, gone) in ["exact", "spin200us", "socket", "paced", "spin200us", "exact"].into_iter().flat_map(|v| [(v, 0), (v, 1)]) {
        let host_link = UdpLink::host("127.0.0.1:0")?;
        let address = host_link.local_address()?;
        let mut links = [Some(host_link), Some(UdpLink::join(address)?)];
        let mut sides = [
            Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            Lockstep::join(guest_config("b")?, 2_222),
        ];
        let run = |links: &mut [Option<UdpLink>; 2], sides: &mut [Lockstep; 2]| -> TestResult {
            for _ in 0..500 {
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
            }
            Ok(())
        };
        run(&mut links, &mut sides)?;
        let left = 1 - gone;
        let still = links[gone].take();
        run(&mut links, &mut sides)?;
        assert!(sides[left].outage_left().is_some());
        assert_eq!(sides[left].gone_hint(), None, "its port is open");
        let _other = if variant == "socket" { Some(UdpSocket::bind("0.0.0.0:0")?) } else { None };
        if variant == "spin200us" {
            let spin = Instant::now();
            while spin.elapsed() < Duration::from_micros(200) {}
        }
        trace::take(Instant::now());
        let start = Instant::now();
        drop(still);
        if variant != "paced" {
            run(&mut links, &mut sides)?;
        }
        let fast = (sides[left].gone_hint(), start.elapsed());
        println!("PROBE trace {variant} gone {gone}: fast {fast:?} | {}", trace::take(start));
        if fast.0.is_none() {
            let start = Instant::now();
            let mut frames = 0;
            while sides[left].gone_hint().is_none() && frames < 200 {
                std::thread::sleep(FRAME);
                frames += 1;
                let link = links[left].as_mut().ok_or("gone")?;
                link.receive(&mut sides[left], FRAME)?;
                link.send(&mut sides[left])?;
            }
            println!("PROBE trace {variant} gone {gone}:   then paced {:?} after {frames} frames {:?} | {}", sides[left].gone_hint(), start.elapsed(), trace::take(start));
        }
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
        for _ in 0..500 {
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
        }
        // The local network may deliver after the frame, so the count is generous.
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

#[test]
fn a_name_with_both_kinds_of_address_is_joined_over_ipv4() -> TestResult {
    let both: [SocketAddr; 2] = ["[::1]:7250".parse()?, "127.0.0.1:7250".parse()?];
    let link = UdpLink::join(&both[..])?;
    assert!(link.local_address()?.is_ipv4());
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
