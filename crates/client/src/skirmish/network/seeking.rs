//! The search for a lost host at an address beside the one it had.
//!
//! # Responsibility
//! [`Seeking`] finds out what the address stands for, says which places the session is to ask at
//! ([`UdpLink::look_at`](lockstep::UdpLink::look_at)), and how the search stands ([`Search`]).
//! `link` owns it for as long as the host is lost, and begins one by itself for a guest who knows its host
//! by a name.
//!
//! # Invariants
//! - An address says nothing of where the host is. Only a host that is heard at one of the places is
//!   found there.
//! - A name is looked up again and again, because it may lag behind the host, but never before the last
//!   answer has come. A number is not.
//! - A name server that falls silent takes nothing back: the places of before are still asked.

use std::net::SocketAddr;
use std::time::Duration;

use super::entry::JoinAddress;
use super::view::Search;
use crate::net_match::look_up::{Found, LookUp, NameServer};

/// Time from what a name server says to the next question.
const LOOK_AGAIN: Duration = Duration::from_secs(15);

/// A search at one address.
#[derive(Debug)]
pub(super) struct Seeking {
    address: JoinAddress,
    /// Where the host was when it was lost, once that is known.
    known: Option<SocketAddr>,
    looking: Option<LookUp>,
    /// How long ago the last answer came.
    since: Duration,
    /// What the address stands for, as last found.
    places: Vec<SocketAddr>,
}

impl Seeking {
    /// Begins to look for the host at `address`, which `names` knows.
    pub(super) fn new(address: JoinAddress, names: &NameServer) -> Self {
        Self {
            known: None,
            since: Duration::ZERO,
            looking: Some(address.look_up(names)),
            places: Vec::new(),
            address,
        }
    }

    /// Where the host is looked for.
    pub(super) const fn address(&self) -> &JoinAddress {
        &self.address
    }

    /// Has the address looked up again now, unless that is being done.
    pub(super) fn look_again(&mut self, names: &NameServer) {
        if self.looking.is_none() {
            self.looking = Some(self.address.look_up(names));
        }
    }

    /// Goes on for `elapsed` time with the search for a host that was last heard at `known`. Returns
    /// the places to ask at when they have just been found.
    pub(super) fn follow(
        &mut self,
        elapsed: Duration,
        known: Option<SocketAddr>,
        names: &NameServer,
    ) -> Option<&[SocketAddr]> {
        self.known = self.known.or(known);
        let Some(looking) = &self.looking else {
            self.since += elapsed;
            if self.address.is_name() && self.since >= LOOK_AGAIN {
                self.look_again(names);
            }
            return None;
        };
        let found = looking.found();
        if found != Found::Pending {
            self.looking = None;
            self.since = Duration::ZERO;
        }
        let Found::At(places) = found else {
            return None;
        };
        self.places = places;
        Some(&self.places)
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
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{sync_channel, SyncSender};
    use std::sync::{Arc, Mutex, PoisonError};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const FRAME: Duration = Duration::from_millis(40);

    /// Goes on with `seeking` until its look-up is done, for a host that was at `known`.
    fn once_known(seeking: &mut Seeking, known: SocketAddr, names: &NameServer) {
        while seeking.looking.is_some() {
            seeking.follow(Duration::ZERO, Some(known), names);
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
            once_known(&mut seeking, old, &names);
            assert_eq!(seeking.stage(), stage, "{typed}");
        }
        Ok(())
    }
    /// A name server that counts its questions, answers each with the first of `answers` that is left,
    /// and not before it is told to.
    fn slow_server(
        answers: Vec<Vec<SocketAddr>>,
    ) -> (NameServer, Arc<AtomicUsize>, SyncSender<()>) {
        let (go, wait) = sync_channel(answers.len());
        let state = Mutex::new((answers.into_iter(), wait));
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let names = NameServer::of(move |_, _| {
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            count.fetch_add(1, Ordering::SeqCst);
            state.1.recv().ok();
            Ok(state.0.next().unwrap_or_default())
        });
        (names, asked, go)
    }

    /// The name server takes 30 seconds, and later says nothing any more.
    #[test]
    fn a_name_is_looked_up_again_after_each_answer_and_never_beside_another_time() -> TestResult {
        let old: SocketAddr = "203.0.113.7:7250".parse()?;
        let new: SocketAddr = "198.51.100.4:7250".parse()?;
        let (names, asked, go) = slow_server(vec![vec![old], vec![new], vec![]]);
        let mut seeking = Seeking::new(JoinAddress::parse("ada.example")?, &names);
        let frames = |seconds: u32| 0..seconds * 25;
        for (round, stage) in [Search::SamePlace, Search::Asked, Search::Asked]
            .into_iter()
            .enumerate()
        {
            for frame in frames(30) {
                assert_eq!(seeking.follow(FRAME, Some(old), &names), None);
                if frame % 100 == 0 {
                    seeking.look_again(&names);
                }
            }
            assert!(asked.load(Ordering::SeqCst) <= round + 1);
            go.send(())?;
            once_known(&mut seeking, old, &names);
            assert_eq!(asked.load(Ordering::SeqCst), round + 1);
            assert_eq!(seeking.stage(), stage, "after answer {round}");
            for _ in frames(15) {
                assert!(seeking.looking.is_none());
                seeking.follow(FRAME, Some(old), &names);
            }
            assert!(seeking.looking.is_some(), "asked anew after 15 s");
        }
        assert!(seeking.leads_to(Some(new)), "silence takes nothing back");
        go.send(())?;

        let mut number = Seeking::new(JoinAddress::parse("198.51.100.4")?, &names);
        for _ in frames(60) {
            number.follow(FRAME, Some(old), &names);
        }
        assert!(number.looking.is_none(), "a number is not looked up again");
        Ok(())
    }
}
