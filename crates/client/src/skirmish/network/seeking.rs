//! The search for a lost host at an address beside the one it had.
//!
//! # Responsibility
//! [`Seeking`] finds out what the address stands for, says which places the session is to ask at
//! ([`UdpLink::look_at`](lockstep::UdpLink::look_at)), and how the search stands ([`Search`]).
//! `link` owns it for as long as the host is lost.
//!
//! # Invariants
//! - An address says nothing of where the host is. Only a host that is heard at one of the places is
//!   found there.

use std::net::SocketAddr;

use super::entry::JoinAddress;
use super::view::Search;
use crate::net_match::look_up::{Found, LookUp, NameServer};

/// A search at one address.
#[derive(Debug)]
pub(super) struct Seeking {
    address: JoinAddress,
    /// Where the host was when it was lost, once that is known.
    known: Option<SocketAddr>,
    looking: Option<LookUp>,
    /// What the address stands for, as last found.
    places: Vec<SocketAddr>,
}

impl Seeking {
    /// Begins to look for the host at `address`, which `names` knows.
    pub(super) fn new(address: JoinAddress, names: &NameServer) -> Self {
        Self {
            known: None,
            looking: Some(address.look_up(names)),
            places: Vec::new(),
            address,
        }
    }

    /// Where the host is looked for.
    pub(super) const fn address(&self) -> &JoinAddress {
        &self.address
    }

    /// Goes on with the search for a host that was last heard at `known`. Returns the places to ask
    /// at when they have just been found.
    pub(super) fn follow(&mut self, known: Option<SocketAddr>) -> Option<&[SocketAddr]> {
        self.known = self.known.or(known);
        match self.looking.as_ref()?.found() {
            Found::Pending => None,
            Found::Nowhere => {
                self.looking = None;
                None
            }
            Found::At(places) => {
                self.looking = None;
                self.places = places;
                Some(&self.places)
            }
        }
    }

    /// Whether the address stands for `place`.
    pub(super) fn leads_to(&self, place: Option<SocketAddr>) -> bool {
        place.is_some_and(|place| self.places.contains(&place))
    }

    /// How the search stands as long as the host is not heard.
    pub(super) fn stage(&self) -> Search {
        match (&self.places[..], &self.looking) {
            ([], None) => Search::Unknown,
            ([], Some(_)) => Search::Asked,
            (places, _) if places.iter().all(|place| Some(*place) == self.known) => {
                Search::SamePlace
            }
            _ => Search::Asked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Goes on with `seeking` until its look-up is done, for a host that was at `known`.
    fn once_known(seeking: &mut Seeking, known: SocketAddr) {
        while seeking.looking.is_some() {
            seeking.follow(Some(known));
            std::thread::yield_now();
        }
    }

    /// Of a name's numbers one may be the known one.
    #[test]
    fn an_address_that_leads_to_the_known_place_is_no_place_where_the_host_is_found() -> TestResult
    {
        let old: SocketAddr = "203.0.113.7:7250".parse()?;
        let new: SocketAddr = "198.51.100.4:7250".parse()?;
        for (typed, listed, stage) in [
            ("ada.example", vec![old], Search::SamePlace),
            ("ada.example", vec![old, new], Search::Asked),
            ("ada.example", vec![new], Search::Asked),
            ("ada.example", vec![], Search::Unknown),
            ("203.0.113.7", vec![], Search::SamePlace),
            ("198.51.100.4", vec![], Search::Asked),
        ] {
            let names = NameServer::of(move |_, _| Ok(listed.clone()));
            let mut seeking = Seeking::new(JoinAddress::parse(typed)?, &names);
            once_known(&mut seeking, old);
            assert_eq!(seeking.stage(), stage, "{typed}");
        }
        Ok(())
    }
}
