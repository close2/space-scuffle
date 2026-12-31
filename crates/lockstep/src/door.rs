//! Who asks for a match, and what the host's player says to it.
//!
//! # Responsibility
//! [`Door`] is the host's list of those who ask, one of whom is put to its player as a
//! [`Question`]. [`Asking`] is what a guest knows while it waits for the answer.
//!
//! # The course of a question
//! ```text
//! guest --Hello--> host       again and again, until the match is offered or refused
//!       <--Pass---            to a hello without the pass of its address
//!       <--Asked--            the match, while the host's player has not answered
//!       <--Offer--            after a yes: the session is `link`'s from here on
//!       <--Refuse-            after a no
//!       <--Busy---            from a host whose match, running or over, is not put away
//!       --Withdraw->          the guest's player has gone, or their game cannot play the match
//! ```
//! The guest's player has said yes by asking, so the host's yes starts the match.
//!
//! # Invariants
//! - The host only answers: at most one datagram for each hello. A sender that has not shown that
//!   it receives at its address, by sending the pass back, gets the shortest answers only and
//!   costs no memory.
//! - An address has at most [`MAX_PER_ADDRESS`] places here, so no stranger fills the list alone. In
//!   IPv6 that is all a customer of a provider can have ([`home_of`]). After each no it waits longer before it can put another question. It is not told so: its
//!   hellos are answered as if its question stood.
//! - Whoever was refused keeps a place only while nobody else needs it: a program that asks on after the
//!   no keeps nobody out.
//! - The question that stands is not replaced by another until it is answered or withdrawn. An
//!   answer names its question, so it never goes to somebody else.

use crate::identity::{Label, MatchSetup, Slug};
use crate::message::Refusal;
use rand_chacha::rand_core::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;

/// How long a guest that asks may be silent before its question goes. It asks five times a second.
pub const QUESTION_SILENCE: Duration = Duration::from_secs(5);

/// Most who ask at a time.
const MAX_ASKERS: usize = 16;

/// Most of them at one address: two computers behind one router look alike.
pub const MAX_PER_ADDRESS: usize = 2;

/// Most addresses whose refusals are remembered; the oldest goes first.
const MAX_REFUSED: usize = 64;

/// How long an address waits after the first no. Each further one doubles it, so that a friend who
/// was refused by mistake is back at once and a program that insists is soon hardly heard.
const FIRST_PAUSE: Duration = Duration::from_secs(2);

/// Most doublings of [`FIRST_PAUSE`]: 17 minutes.
const MAX_DOUBLINGS: u32 = 9;

/// The question a host's player is to answer with `Lockstep::answer`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question<'a> {
    /// Tells it from every other question of the session.
    pub id: u64,
    /// The guest's name.
    pub name: &'a Label,
    /// The start loadout the guest wants to play.
    pub loadout: &'a Slug,
    /// Whether the answer was yes. The match begins when the guest is heard again.
    pub accepted: bool,
    /// How many others ask behind it.
    pub others: usize,
}

/// What became of the last guest that did not get a match, for the host's player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastGuest {
    /// It was turned away without a question.
    TurnedAway(Refusal),
    /// The guest of this name does not ask any more.
    Gone(Label),
    /// The game of the guest of this name cannot play the match.
    Unplayable(Label),
    /// This computer kept back the answer to it, as a firewall does.
    Barred,
}

/// What the host's player said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    None,
    Yes,
    No,
}

#[derive(Debug)]
struct Asker {
    id: u64,
    /// By [`home_of`].
    address: IpAddr,
    token: u64,
    name: Label,
    loadout: Slug,
    silence: Duration,
    /// Kept after a no as well, for as long as the guest has not read it.
    answer: Answer,
}

/// An address whose guests were refused.
#[derive(Debug)]
struct Refused {
    /// By [`home_of`].
    address: IpAddr,
    times: u32,
    /// Time until it may put a question again.
    pause: Duration,
}

/// Those who ask a host for a match.
#[derive(Debug, Default)]
pub(crate) struct Door {
    /// In the order they came.
    askers: Vec<Asker>,
    refused: Vec<Refused>,
    last_id: u64,
    pub(crate) last_guest: Option<LastGuest>,
}

/// The pass of `address` with a host whose secret is `token`: nobody can tell it, or the token,
/// without having received it there.
pub(crate) fn pass_of(token: u64, address: IpAddr) -> u64 {
    let address = match address {
        IpAddr::V4(address) => address.to_ipv6_mapped(),
        IpAddr::V6(address) => address,
    };
    let mut seed = [0; 32];
    seed[..8].copy_from_slice(&token.to_le_bytes());
    seed[8..24].copy_from_slice(&address.octets());
    ChaCha8Rng::from_seed(seed).next_u64()
}

/// What `address` counts as here. A computer changes its IPv6 address within its network of 2^64 now
/// and then, and a customer of a provider has up to the 65,536 networks that share the first 48 bits,
/// so those bits count. An IPv4 address is itself.
fn home_of(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() >> 80 << 80).into(),
        address @ IpAddr::V4(_) => address,
    }
}

impl Door {
    /// Notes that the guest at `address` whose session is `token` asks, and returns its answer.
    pub(crate) fn hear(
        &mut self,
        address: IpAddr,
        token: u64,
        name: &Label,
        loadout: &Slug,
    ) -> Answer {
        let address = home_of(address);
        if let Some(index) = self.find(address, token) {
            let asker = &mut self.askers[index];
            asker.silence = Duration::ZERO;
            return asker.answer;
        }
        if self.makes_place(address) {
            self.last_id += 1;
            self.askers.push(Asker {
                id: self.last_id,
                address,
                token,
                name: name.clone(),
                loadout: loadout.clone(),
                silence: Duration::ZERO,
                answer: Answer::None,
            });
        }
        Answer::None
    }

    fn find(&self, address: IpAddr, token: u64) -> Option<usize> {
        let mut askers = self.askers.iter();
        askers.position(|asker| asker.token == token && asker.address == address)
    }

    /// Whether somebody new at `address` may ask now. If the address has all its places, or all are
    /// taken, the oldest refused one makes way: there, or anywhere.
    fn makes_place(&mut self, address: IpAddr) -> bool {
        let paused = |refused: &Refused| refused.address == address && !refused.pause.is_zero();
        if self.refused.iter().any(paused) {
            return false;
        }
        let here = self.askers.iter().filter(|asker| asker.address == address);
        let is_crowded_here = here.count() >= MAX_PER_ADDRESS;
        if !is_crowded_here && self.askers.len() < MAX_ASKERS {
            return true;
        }
        let makes_way = |asker: &Asker| {
            asker.answer == Answer::No && (!is_crowded_here || asker.address == address)
        };
        let place = self.askers.iter().position(makes_way);
        place.map(|index| self.askers.remove(index)).is_some()
    }

    /// Notes that the guest at `address` whose session is `token` has stopped asking.
    pub(crate) fn withdraw(&mut self, address: IpAddr, token: u64, unplayable: bool) -> bool {
        let address = home_of(address);
        let Some(index) = self.find(address, token) else {
            return false;
        };
        let asker = self.askers.remove(index);
        if asker.answer != Answer::No {
            self.last_guest = Some(if unplayable {
                LastGuest::Unplayable(asker.name)
            } else {
                LastGuest::Gone(asker.name)
            });
        }
        true
    }

    /// The question that stands: the one that was accepted, or else the oldest.
    pub(crate) fn question(&self) -> Option<Question<'_>> {
        let open = || self.askers.iter().filter(|it| it.answer == Answer::None);
        let accepted = self.askers.iter().find(|it| it.answer == Answer::Yes);
        let asker = accepted.or_else(|| open().next())?;
        Some(Question {
            id: asker.id,
            name: &asker.name,
            loadout: &asker.loadout,
            accepted: accepted.is_some(),
            others: open().count() - usize::from(accepted.is_none()),
        })
    }

    /// Answers the question `id`, if it still stands.
    pub(crate) fn answer(&mut self, id: u64, yes: bool) {
        let stands = |question: Question<'_>| question.id == id && !question.accepted;
        if !self.question().is_some_and(stands) {
            return;
        }
        let Some(asker) = self.askers.iter_mut().find(|asker| asker.id == id) else {
            return;
        };
        asker.answer = if yes { Answer::Yes } else { Answer::No };
        if !yes {
            let address = asker.address;
            self.refuse(address);
        }
    }

    fn refuse(&mut self, address: IpAddr) {
        let known = self.refused.iter().position(|it| it.address == address);
        let times = known.map_or(0, |index| self.refused.remove(index).times);
        if self.refused.len() >= MAX_REFUSED {
            self.refused.remove(0);
        }
        self.refused.push(Refused {
            address,
            times: times.saturating_add(1),
            pause: FIRST_PAUSE * (1 << times.min(MAX_DOUBLINGS)),
        });
    }

    /// Notes whether this computer let the last answer out.
    pub(crate) fn note_answer(&mut self, is_sent: bool) {
        if !is_sent {
            self.last_guest = Some(LastGuest::Barred);
        } else if self.last_guest == Some(LastGuest::Barred) {
            self.last_guest = None;
        }
    }

    /// Lets `elapsed` time pass. Whoever was silent for too long is gone.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        for refused in &mut self.refused {
            refused.pause = refused.pause.saturating_sub(elapsed);
        }
        let last_guest = &mut self.last_guest;
        self.askers.retain_mut(|asker| {
            asker.silence += elapsed;
            let stays = asker.silence < QUESTION_SILENCE;
            if !stays && asker.answer != Answer::No {
                *last_guest = Some(LastGuest::Gone(asker.name.clone()));
            }
            stays
        });
    }
}

/// What a guest without an offer has heard from the host.
#[derive(Debug, Default)]
pub(crate) struct Asking {
    /// What the host gave this address, or 0.
    pub(crate) pass: u64,
    /// The match, once the host has named it.
    pub(crate) setup: Option<Box<MatchSetup>>,
    /// Whether the host said last that it has not put its match away.
    pub(crate) busy: bool,
}

impl Asking {
    /// Whether the host was heard.
    pub(crate) const fn is_heard(&self) -> bool {
        self.busy || self.setup.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::LabelError;

    #[derive(Debug, thiserror::Error)]
    enum Failure {
        #[error(transparent)]
        Name(#[from] LabelError),
        #[error(transparent)]
        Address(#[from] std::net::AddrParseError),
    }

    /// A stranger with a new IPv6 address for every question is one stranger, and an IPv4 guest
    /// written as an IPv6 one is itself.
    #[test]
    fn a_no_counts_for_all_of_a_customers_ipv6_and_for_one_ipv4_address() -> Result<(), Failure> {
        let (name, loadout) = (Label::new("Eve")?, Slug::new("blues")?);
        for (refused, same, other) in [
            ("2001:db8::1", "2001:db8::ffff:2", "2001:db8:1::1"),
            ("2001:db8::1", "2001:db8:0:ffff::1", "2001:db8:1::1"),
            ("192.0.2.1", "::ffff:192.0.2.1", "192.0.2.2"),
        ] {
            let mut door = Door::default();
            door.hear(refused.parse()?, 1, &name, &loadout);
            let id = door.question().map(|question| question.id);
            door.answer(id.unwrap_or_default(), false);
            assert!(door.question().is_none());
            door.hear(same.parse()?, 2, &name, &loadout);
            assert!(door.question().is_none(), "{same} has to wait");
            door.hear(other.parse()?, 3, &name, &loadout);
            assert!(door.question().is_some(), "{other} has not been refused");
        }
        Ok(())
    }
}
