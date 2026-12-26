//! What an ended session still owes its peer.
//!
//! # Responsibility
//! [`Farewell`] says goodbye until the peer has confirmed it. The peer waits for a silent player
//! for up to [`OUTAGE_LIMIT`], so whoever leaves while the line is cut must still be there when it
//! comes back. A farewell needs no session: `udp` keeps it beside the next one on the same socket.
//!
//! # The end of a session
//! ```text
//! leaver  --Goodbye--> peer     five times at once, then every second, and in answer to
//!                               whatever the peer still sends
//!         <--Heard---- peer     once for each goodbye that arrives; the leaver falls silent
//! ```
//!
//! # Invariants
//! - Only an update with this session's tag, newer than every one before, is believed or
//!   answered. A stranger's datagram and a copy of an old one are not.
//! - It never sends more often than every [`REPEAT`], and unasked repeats beyond the first few go
//!   only to a peer that has answered at its address, so nobody can point it at someone else.

use crate::link::Link;
use crate::message::{Goodbye, Message};
use crate::session::{LONGEST_STEP, OUTAGE_LIMIT, REPEAT};
use std::collections::VecDeque;
use std::time::Duration;

/// Times a goodbye is sent at once without an answer.
const GOODBYES: u8 = 5;

/// Time between two goodbyes after those. It keeps the way through this side's router open, and
/// it is how long the peer may wait for the news once the line is back.
const SLOW_REPEAT: Duration = Duration::from_secs(1);

/// What a datagram was to a [`Farewell`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reception {
    /// Not of this session.
    Foreign,
    /// Of this session, but no news.
    Old,
    /// The peer's newest update, so it was sent from where the peer is now.
    New,
}

/// The goodbye of an ended session to its peer. See `Lockstep::take_farewell`.
#[derive(Debug)]
pub struct Farewell {
    /// The token that keys what the peer sends to this side.
    token: u64,
    link: Box<Link>,
    /// What the peer is told. [`Goodbye::Heard`] once it has ended too.
    says: Goodbye,
    /// Goodbyes to send soon.
    left: u8,
    since_sent: Duration,
    /// Time since the session ended.
    age: Duration,
    outbox: VecDeque<Vec<u8>>,
}

impl Farewell {
    pub(crate) fn new(token: u64, link: Box<Link>, says: Goodbye) -> Self {
        let mut farewell = Self {
            token,
            link,
            says,
            left: if says == Goodbye::Heard { 1 } else { GOODBYES },
            since_sent: Duration::ZERO,
            age: Duration::ZERO,
            outbox: VecDeque::new(),
        };
        farewell.speak();
        farewell
    }

    /// Whether nothing is left to say: the peer knows, or has given up waiting.
    #[must_use]
    pub fn is_over(&self) -> bool {
        let settled = self.says == Goodbye::Heard && self.left == 0 && self.outbox.is_empty();
        settled || self.age >= OUTAGE_LIMIT
    }

    /// Takes one datagram from anywhere, and says whether the peer sent it.
    pub(crate) fn receive(&mut self, datagram: &[u8]) -> Reception {
        let update = match Message::decode(datagram, self.token) {
            Ok(Message::Update(update)) => update,
            // A host repeats its offer until it is answered.
            Ok(_) => return Reception::Old,
            Err(_) => return Reception::Foreign,
        };
        if update.sequence <= self.link.newest {
            return Reception::Old;
        }
        self.link.newest = update.sequence;
        self.link.answered = true;
        match update.goodbye {
            Some(Goodbye::Heard) => {
                self.says = Goodbye::Heard;
                self.left = 0;
                self.outbox.clear();
            }
            // The peer has ended too, and wants to hear that this side knows.
            Some(_) => {
                self.says = Goodbye::Heard;
                self.remind();
            }
            // The peer still plays, so it has missed every goodbye.
            None if self.says != Goodbye::Heard => self.remind(),
            None => {}
        }
        Reception::New
    }

    /// Speaks once more, as soon as it may.
    fn remind(&mut self) {
        self.left = self.left.max(1);
        if self.since_sent >= REPEAT {
            self.speak();
        }
    }

    /// Lets `elapsed` real time pass since the last call.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        let elapsed = elapsed.min(LONGEST_STEP);
        self.since_sent += elapsed;
        self.age += elapsed;
        if self.age >= OUTAGE_LIMIT {
            return;
        }
        let repeats = self.says != Goodbye::Heard && self.link.answered;
        if (self.left > 0 && self.since_sent >= REPEAT)
            || (repeats && self.since_sent >= SLOW_REPEAT)
        {
            self.speak();
        }
    }

    fn speak(&mut self) {
        self.left = self.left.saturating_sub(1);
        self.since_sent = Duration::ZERO;
        // What nobody took yet says the same.
        self.outbox.clear();
        if self.says == Goodbye::Heard {
            self.outbox.push_back(self.link.write_heard());
        } else {
            self.link.write_updates(Some(self.says), &mut self.outbox);
        }
    }

    /// The next datagram for the peer, or nothing until more time has passed.
    pub(crate) fn outgoing(&mut self) -> Option<Vec<u8>> {
        self.outbox.pop_front()
    }
}
