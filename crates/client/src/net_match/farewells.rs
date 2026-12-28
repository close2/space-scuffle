//! Sockets whose match is over but whose other player may not know.
//!
//! # Responsibility
//! [`Farewells`] keeps the [`UdpLink`] of a match this player has left until the other player has
//! confirmed the goodbye, or cannot be waiting any more. Whoever leaves while the line is cut can
//! tell the other player only when it is back. A player who gives up a match their game was closed in
//! tells the other one from here as well ([`Farewells::give_up`]), also where that one may have moved to
//! ([`Farewells::give_up_at`]). After a decided match it also keeps the two players
//! in touch until one parts, so that they can play again. A player who gave a match up by closing the window
//! may come back and ask how it ended: they are answered from here until this one turns to another match.
//!
//! # Invariants
//! - It never stands in the way of the next match: a host that wants a port kept here gets the
//!   socket itself ([`Farewells::host`]), over which the goodbyes go on. One that waits for the port
//!   of a closed game is said over the socket of whoever gets that port here.
//! - A name that is still looked up, or stands for nothing, holds up no other farewell.
//! - It holds a bounded number of sockets, and none once everybody knows and nobody may
//!   come back.

use std::io;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use lockstep::{Farewell, MatchKey, ReopenError, UdpLink, Whereabouts, TICK_PERIOD};

use super::look_up::{Found, LookUp};
use super::{NetMatch, PARTING_GOODBYES};

/// Most sockets kept; the oldest goes first.
const MAX_LINKS: usize = 8;

/// The sockets that still say goodbye. See the [module docs](self).
#[derive(Resource, Default)]
pub struct Farewells {
    links: Vec<UdpLink>,
    /// What is still to be said from ports that closed games may have for a moment longer.
    held_up: Vec<HeldUp>,
    /// What is still to be said where another player may have moved to.
    sought: Vec<Sought>,
}

/// Farewells that wait until it is known where they go.
#[derive(Debug)]
struct Sought {
    /// As in [`HeldUp`].
    own: SocketAddr,
    /// Where the other player was last heard, and is told already.
    known: SocketAddr,
    looking: LookUp,
    /// One for each place there may be.
    farewells: [Farewell; 2],
}

/// A farewell that waits for its socket.
#[derive(Debug)]
struct HeldUp {
    /// The address the closed game had, by whose port the other player knows it.
    own: SocketAddr,
    peer: SocketAddr,
    /// When the address was first to be opened.
    since: Instant,
    farewell: Farewell,
}

impl Farewells {
    /// Whether every other player knows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.held_up.is_empty() && self.sought.is_empty()
    }

    /// Tells the player at `peer`, from the address `own` this player's closed game had, that this one
    /// does not come back into their match, which `farewell` says. Nobody waits for it here.
    pub(crate) fn give_up(&mut self, [own, peer]: [SocketAddr; 2], farewell: Farewell) {
        self.held_up.push(HeldUp {
            own,
            peer,
            since: Instant::now(),
            farewell,
        });
        self.open_held_up(false);
    }

    /// As [`Self::give_up`], for a player who may have moved from `known` to what `looking` finds: at most
    /// one address of each family, and each is told by one of `farewells`. Finding none changes nothing.
    pub(crate) fn give_up_at(
        &mut self,
        [own, known]: [SocketAddr; 2],
        looking: LookUp,
        farewells: [Farewell; 2],
    ) {
        self.sought.push(Sought {
            own,
            known,
            looking,
            farewells,
        });
        self.follow_sought();
    }

    /// Has the players told whose new addresses are known by now.
    fn follow_sought(&mut self) {
        for mut sought in std::mem::take(&mut self.sought) {
            match sought.looking.found() {
                Found::Pending => self.sought.push(sought),
                Found::Nowhere => {}
                Found::At(places) => {
                    let (own, known) = (sought.own, sought.known);
                    let new = places.into_iter().filter(|place| *place != known);
                    for (place, farewell) in new.zip(sought.farewells) {
                        self.give_up([own, place], farewell);
                    }
                }
            }
        }
    }

    /// Opens the sockets of the farewells that wait for theirs. With `at_once` one whose port is still
    /// held goes out from any other, which reaches every host and a guest in the same network.
    fn open_held_up(&mut self, at_once: bool) {
        for held_up in std::mem::take(&mut self.held_up) {
            let HeldUp {
                own, peer, since, ..
            } = held_up;
            let has_it = |link: &&mut UdpLink| link.speaks_from(own, peer);
            if let Some(link) = self.links.iter_mut().find(has_it) {
                link.carry(peer, held_up.farewell);
                continue;
            }
            let waited = if at_once {
                Duration::MAX
            } else {
                since.elapsed()
            };
            let opened = match UdpLink::reopen(own, peer, waited) {
                Err(ReopenError::Held(_)) => {
                    self.held_up.push(held_up);
                    continue;
                }
                Err(_) => UdpLink::join(peer),
                Ok(link) => Ok(link),
            };
            match opened {
                Ok(mut link) => {
                    link.part(Some(held_up.farewell));
                    self.keep(link);
                }
                Err(error) => warn!("The other player is not told that the match is over: {error}"),
            }
        }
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

    /// Opens `address` for a guest to join, over what is kept here of that address, in whichever
    /// family: a match played over one of them leaves its port open in that one.
    ///
    /// # Errors
    /// As [`UdpLink::host`]. The farewells kept here go on.
    pub fn host(&mut self, address: SocketAddr) -> io::Result<UdpLink> {
        let kept = self.links.extract_if(.., |link| link.is_at(address));
        let mut link = match kept.reduce(UdpLink::joined_with) {
            Some(link) => link,
            None => UdpLink::host(address)?,
        };
        if let Err(error) = link.open_rest(address) {
            self.keep(link);
            return Err(error);
        }
        let held_up = self
            .held_up
            .extract_if(.., |held_up| held_up.own == address);
        for HeldUp { peer, farewell, .. } in held_up {
            link.carry(peer, farewell);
        }
        Ok(link)
    }

    /// Waits no longer for players who gave a match up and may come back to ask how it ended: this
    /// player turns to another match. A socket kept for that alone is closed.
    pub(crate) fn forget_returning(&mut self) {
        self.links.retain_mut(|link| {
            link.forget_returning();
            link.has_farewells()
        });
    }

    /// Closes the socket kept here that has `address`, if one does: its port is wanted for a session
    /// that has a peer already.
    pub(crate) fn let_go(&mut self, address: SocketAddr) {
        self.links.retain(|link| !link.is_at(address));
    }

    /// Lets `elapsed` real time pass. A socket that can never work again goes.
    fn linger(&mut self, elapsed: Duration) {
        self.follow_sought();
        self.open_held_up(false);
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
        self.follow_sought();
        self.open_held_up(true);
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
