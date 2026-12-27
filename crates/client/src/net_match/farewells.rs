//! Sockets whose match is over but whose other player may not know.
//!
//! # Responsibility
//! [`Farewells`] keeps the [`UdpLink`] of a match this player has left until the other player has
//! confirmed the goodbye, or cannot be waiting any more. Whoever leaves while the line is cut can
//! tell the other player only when it is back. After a decided match it also keeps the two players
//! in touch until one parts, so that they can play again.
//!
//! # Invariants
//! - It never stands in the way of the next match: a host that wants a port kept here gets the
//!   socket itself ([`Farewells::host`]), over which the goodbyes go on.
//! - It holds a bounded number of sockets, and none once everybody knows and nobody may
//!   come back.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use bevy::prelude::*;
use lockstep::{MatchKey, UdpLink, Whereabouts, TICK_PERIOD};

use super::{NetMatch, PARTING_GOODBYES};

/// Most sockets kept; the oldest goes first.
const MAX_LINKS: usize = 8;

/// The sockets that still say goodbye. See the [module docs](self).
#[derive(Resource, Default)]
pub struct Farewells {
    links: Vec<UdpLink>,
}

impl Farewells {
    /// Whether every other player knows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// Keeps the socket of a match this player is done with as long as it is needed.
    fn keep(&mut self, link: UdpLink) {
        if link.has_farewells() {
            self.links.push(link);
        }
        if self.links.len() > MAX_LINKS {
            self.links.remove(0);
        }
    }

    /// Opens `address` for a guest to join, over the socket kept here if it has that address.
    ///
    /// # Errors
    /// As [`UdpLink::host`].
    pub fn host(&mut self, address: SocketAddr) -> io::Result<UdpLink> {
        let has_it = |link: &UdpLink| link.local_address().is_ok_and(|own| own == address);
        match self.links.iter().position(has_it) {
            Some(index) => Ok(self.links.remove(index)),
            None => UdpLink::host(address),
        }
    }

    /// Closes the socket kept here that has `address`, if one does: its port is wanted for a session
    /// that has a peer already.
    pub(crate) fn let_go(&mut self, address: SocketAddr) {
        self.links
            .retain(|link| link.local_address().map_or(true, |own| own != address));
    }

    /// Lets `elapsed` real time pass. A socket that can never work again goes.
    fn linger(&mut self, elapsed: Duration) {
        self.links
            .retain_mut(|link| link.linger(elapsed).is_ok() && link.has_farewells());
    }

    /// Tells the other player of the decided match of `key` where this side's player is
    /// ([`UdpLink::tell_whereabouts`]).
    pub(crate) fn tell_whereabouts(&mut self, key: MatchKey, place: Whereabouts) {
        for link in &mut self.links {
            link.tell_whereabouts(key, place);
        }
    }

    /// Where the other player of the decided match of `key` is, if a socket here hears of them.
    pub(crate) fn peer_whereabouts(&self, key: MatchKey) -> Option<Whereabouts> {
        let mut links = self.links.iter();
        links.find_map(|link| link.peer_whereabouts(key))
    }

    /// Says goodbye several times at once, for a program with no frames left.
    pub(super) fn hang_up(&mut self) {
        for link in &mut self.links {
            link.tell_closed();
        }
        for _ in 0..PARTING_GOODBYES {
            self.linger(TICK_PERIOD);
        }
    }
}

/// Ends the match for this player, if there is one, and lets its socket say goodbye.
pub fn part_from_match(world: &mut World) {
    let link = world
        .remove_resource::<NetMatch>()
        .and_then(NetMatch::into_farewell);
    if let Some(link) = link {
        world.get_resource_or_init::<Farewells>().keep(link);
    }
}

/// Goes on saying goodbye, whatever the screens show.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn tend_farewells(time: Res<'_, Time<Real>>, mut farewells: ResMut<'_, Farewells>) {
    if !farewells.is_empty() {
        farewells.linger(time.delta());
    }
}
