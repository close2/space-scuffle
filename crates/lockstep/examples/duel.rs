//! A whole match between two processes over UDP, played by the scripted opponents.
//!
//! # Responsibility
//! Shows the crate at work without the game client, and measures it on a real network. Start one
//! side, then the other, on one machine or two:
//! ```text
//! cargo run --release -p lockstep --example duel -- host 0.0.0.0:7250
//! cargo run --release -p lockstep --example duel -- join 192.0.2.1:7250
//! ```
//! A third argument lets time pass that many times faster, the same on both sides.
//!
//! # Invariants
//! - Both processes print the same result, tick and checksum, or the reason the session ended.

#![expect(
    clippy::disallowed_methods,
    reason = "the caller of a session owns the clock, and here that is this program"
)]

#[path = "../tests/support/network.rs"]
mod network;
#[path = "../tests/support/world.rs"]
mod world;

use lockstep::{EndReason, Lockstep, Phase, UdpLink};
use network::{guest_config, host_config, AnyError};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};
use world::{frame, Player, Shipped};

/// A frame of a 100 Hz client.
const FRAME: Duration = Duration::from_millis(10);

/// Time to keep answering after the match, so that the other side hears of its end.
const GOODBYE: Duration = Duration::from_millis(500);

/// A random number: the standard library keys every [`RandomState`] anew.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn main() -> Result<(), AnyError> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: duel host|join <address> [speed]";
    let [role, address, rest @ ..] = &arguments[..] else {
        return Err(usage.into());
    };
    let speed: u32 = rest.first().map_or(Ok(1), |text| text.parse())?;
    let shipped = Shipped::load("showcase_canyon")?;
    let scripted = shipped.scripted_loadouts();
    let [first, .., last] = &scripted[..] else {
        return Err("a duel needs two scripts".into());
    };
    let (slot, mut link, mut session) = match role.as_str() {
        "host" => {
            let session = Lockstep::host(host_config([first, last], random())?, random())?;
            (0, UdpLink::host(address)?, session)
        }
        "join" => {
            let session = Lockstep::join(guest_config(last)?, random());
            (1, UdpLink::join(address)?, session)
        }
        _ => return Err(usage.into()),
    };
    let mut player: Option<Box<Player>> = None;
    let mut last = Instant::now();
    let mut ended: Option<Instant> = None;
    let mut delays = (u32::MAX, 0);
    while ended.is_none_or(|at| at.elapsed() < GOODBYE) {
        std::thread::sleep(FRAME);
        let now = Instant::now();
        link.receive(&mut session, (now - last) * speed)?;
        last = now;
        frame(&shipped, &mut player, slot, &mut session)?;
        if let Some(delay) = session.input_delay() {
            delays = (delays.0.min(delay), delays.1.max(delay));
        }
        let over = player.as_ref();
        if over.is_some_and(|player| player.world.match_state.result.is_over()) {
            session.leave();
        }
        link.send(&mut session)?;
        if let (Phase::Ended(_), None) = (session.phase(), ended) {
            ended = Some(now);
        }
    }
    report(&session, player.as_deref(), delays);
    Ok(())
}

fn report(session: &Lockstep, player: Option<&Player>, delays: (u32, u32)) {
    if let Phase::Ended(reason) = session.phase() {
        // Whoever sees the end first leaves, so the other may still have a few ticks to run.
        let natural = matches!(reason, EndReason::Left | EndReason::PeerLeft);
        println!("ended: {reason:?}{}", if natural { "" } else { " (!)" });
    }
    if let Some(player) = player {
        let world = &player.world;
        println!(
            "tick {}, checksum {:016x}, {} commands, delay {} to {} ticks, {:?}",
            world.current_tick,
            world.last_checksum(),
            player.commands,
            delays.0,
            delays.1,
            world.match_state.result,
        );
        // The last tick both sides are sure to have run.
        let common = player.checksums.len().saturating_sub(100) / 100 * 100;
        if let Some(checksum) = player.checksums.get(common) {
            println!("checksum after tick {common}: {checksum:016x}");
        }
    }
}
