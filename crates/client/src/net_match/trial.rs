//! What a match over a network is tried out with on one machine.
//!
//! # Responsibility
//! [`NetTrial`] holds the settings only a tester gives, on the command line, and [`RoughLink`] is
//! the [`Carrier`] that makes a good connection bad with them, without touching the machine's
//! network settings.
//!
//! # Invariants
//! - The default changes nothing: a player's match never passes through a [`RoughLink`].

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::Resource;
use lockstep::{Farewell, Lockstep, UdpLink};

use super::Carrier;

/// Settings for trying a network match out. Nothing is set in ordinary play.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct NetTrial {
    /// The one address a host opens, instead of the typed port on every address of the machine.
    /// The operating system chooses port 0.
    pub host_address: Option<SocketAddr>,
    /// Time every datagram sent here waits before it leaves.
    pub delay: Duration,
    /// Datagrams sent here that are lost, in a hundred.
    pub loss: u8,
    /// Directory where every match is recorded when it ends, not only one that fell apart.
    pub record_to: Option<PathBuf>,
}

impl NetTrial {
    /// Whether the connection is made worse than it is.
    #[must_use]
    pub const fn is_rough(&self) -> bool {
        !self.delay.is_zero() || self.loss > 0
    }
}

/// A [`UdpLink`] whose own datagrams are late and sometimes lost.
#[derive(Debug)]
pub struct RoughLink {
    /// Gone once it has been given on.
    link: Option<UdpLink>,
    delay: Duration,
    loss: u8,
    random: u64,
    /// Datagrams that wait to leave, with the time they do, in order.
    waiting: VecDeque<(Instant, Vec<u8>)>,
}

impl RoughLink {
    /// Makes `link` as bad as `trial` says. `seed` decides which datagrams are lost.
    #[must_use]
    pub const fn new(link: UdpLink, trial: &NetTrial, seed: u64) -> Self {
        Self {
            link: Some(link),
            delay: trial.delay,
            loss: trial.loss,
            random: seed | 1,
            waiting: VecDeque::new(),
        }
    }

    /// Whether the next datagram is lost (a xorshift generator).
    const fn loses(&mut self) -> bool {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % 100 < self.loss as u64
    }

    /// Lets go of every datagram whose time has come by `now`.
    fn release(&mut self, now: Instant) -> io::Result<()> {
        while self.waiting.front().is_some_and(|(at, _)| *at <= now) {
            if let (Some((_, datagram)), Some(link)) = (self.waiting.pop_front(), &self.link) {
                link.send_datagram(&datagram)?;
            }
        }
        Ok(())
    }

    /// Lets go of everything at once, since no later frame will.
    fn flush(&mut self) {
        while let (Some((_, datagram)), Some(link)) = (self.waiting.pop_front(), &self.link) {
            if link.send_datagram(&datagram).is_err() {
                return;
            }
        }
    }
}

impl Carrier for RoughLink {
    fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        self.link
            .as_mut()
            .map_or(Ok(()), |link| link.receive(session, elapsed))
    }

    fn send(&mut self, session: &mut Lockstep) -> io::Result<()> {
        let now = Instant::now();
        while let Some(datagram) = session.outgoing() {
            if !self.loses() {
                self.waiting.push_back((now + self.delay, datagram));
            }
        }
        self.release(now)
    }

    fn socket(&mut self) -> Option<&mut UdpLink> {
        self.link.as_mut()
    }

    /// The goodbyes that follow go straight out.
    fn part(mut self: Box<Self>, farewell: Option<Farewell>) -> Option<UdpLink> {
        self.flush();
        let mut link = self.link.take()?;
        link.part(farewell);
        Some(link)
    }
}

impl Drop for RoughLink {
    /// The last goodbyes have no later frame to leave in.
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockstep::{GuestConfig, HostConfig, Identity, Label, RulesDigest, Seat, Slug};
    use sim_types::PlayerSlot;

    /// Whether a host on this machine hears a guest whose link is as bad as `trial` says, while
    /// the link is there and after it is gone.
    fn is_heard(trial: &NetTrial) -> Result<[bool; 2], Box<dyn std::error::Error>> {
        let identity = Identity {
            build: Label::new("test")?,
            rules: RulesDigest(1),
        };
        let loadout = Slug::new("any")?;
        let mut host = Lockstep::host(
            HostConfig {
                identity: identity.clone(),
                seat: Seat {
                    slot: PlayerSlot::ALL[0],
                    name: Label::new("Ada")?,
                    loadout: loadout.clone(),
                },
                guest_slot: PlayerSlot::ALL[1],
                guest_loadouts: vec![loadout.clone()],
                map: Slug::new("any")?,
                map_digest: RulesDigest(2),
                seed: 3,
            },
            4,
        )?;
        // The host notes at once that it turns this guest away.
        let guest = GuestConfig {
            identity: Identity {
                build: Label::new("other")?,
                ..identity
            },
            name: Label::new("Ben")?,
            loadout,
        };
        let mut guest = Lockstep::join(guest, 5);
        let mut link = UdpLink::host("127.0.0.1:0")?;
        let mut rough = RoughLink::new(UdpLink::join(link.local_address()?)?, trial, 6);
        rough.send(&mut guest)?;
        let mut heard = || -> io::Result<bool> {
            std::thread::sleep(Duration::from_millis(20));
            link.receive(&mut host, Duration::ZERO)?;
            Ok(host.last_guest().is_some())
        };
        let before = heard()?;
        drop(rough);
        Ok([before, heard()?])
    }

    #[test]
    fn a_datagram_is_held_back_and_leaves_with_the_link_at_the_latest(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let late = NetTrial {
            delay: Duration::from_secs(3600),
            ..NetTrial::default()
        };
        assert_eq!(is_heard(&late)?, [false, true]);
        let lost = NetTrial {
            loss: 100,
            ..NetTrial::default()
        };
        assert_eq!(is_heard(&lost)?, [false, false]);
        assert_eq!(is_heard(&NetTrial::default())?, [true, true]);
        Ok(())
    }
}
