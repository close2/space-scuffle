//! What an ended session still owes its peer.
//!
//! # Responsibility
//! [`Farewell`] says goodbye until the peer has confirmed it. The peer waits for a silent player
//! for up to [`OUTAGE_LIMIT`], so whoever leaves while the line is cut must still be there when it
//! comes back. After a match that was played to its end it goes on telling where its player is
//! (`again`), so that the two can find together once more. A farewell needs no session: `udp` keeps it beside the next one on the same socket.
//!
//! # The end of a session
//! ```text
//! leaver  --Goodbye--> peer     five times at once, then every second, and in answer to
//!                               whatever the peer still sends
//!         <--Heard---- peer     once for each goodbye that arrives; the leaver falls silent
//! both    <--Heard---> both     every second with their whereabouts, while both have said where
//!                               they are and neither has parted
//! ```
//!
//! # Invariants
//! - Only an update with this session's tag, newer than every one before, is believed or
//!   answered. A stranger's datagram and a copy of an old one are not.
//! - It never sends more often than every [`REPEAT`], and unasked repeats beyond the first few go
//!   only to a peer that has answered at its address, so nobody can point it at someone else.

use crate::again::Whereabouts;
use crate::link::Link;
use crate::message::{Goodbye, Message, OPEN_KEY};
use crate::session::{LONGEST_STEP, OUTAGE_LIMIT, REPEAT};
use std::collections::VecDeque;
use std::time::Duration;

/// Times a goodbye is sent at once without an answer.
const GOODBYES: u8 = 5;

/// Time between two goodbyes after those. It keeps the way through this side's router open, and
/// it is how long the peer may wait for the news once the line is back.
const SLOW_REPEAT: Duration = Duration::from_secs(1);

/// How long the peer may be silent before its last word of where it is counts no more, and before
/// one that never said where it is, or has parted, is waited for no longer.
const NEWS_SILENCE: Duration = Duration::from_secs(10);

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
    pub(crate) link: Box<Link>,
    /// What the peer is told. [`Goodbye::Heard`] once it has ended too.
    says: Goodbye,
    /// Goodbyes to send soon.
    left: u8,
    /// Times the newest whereabouts are still to be sent soon.
    news: u8,
    since_sent: Duration,
    /// Time since the peer was heard, or since the session ended.
    silence: Duration,
    outbox: VecDeque<Vec<u8>>,
}

impl Farewell {
    pub(crate) fn new(token: u64, link: Box<Link>, says: Goodbye) -> Self {
        let mut farewell = Self {
            token,
            link,
            says,
            left: if says == Goodbye::Heard { 1 } else { GOODBYES },
            news: 0,
            since_sent: Duration::ZERO,
            silence: Duration::ZERO,
            outbox: VecDeque::new(),
        };
        farewell.speak();
        farewell
    }

    /// Whether nothing is left to say: the peer knows, or has given up waiting.
    #[must_use]
    pub fn is_over(&self) -> bool {
        let is_said = self.left == 0 && self.news == 0 && self.outbox.is_empty();
        let settled = self.says == Goodbye::Heard && is_said && !self.keeps_in_touch();
        settled || self.silence >= OUTAGE_LIMIT
    }

    /// Whether the two players may still find together: this one has said where it is and has not
    /// parted. The peer is waited for as long as it may come back, and one that has said nothing or
    /// has parted long enough for its word to be read.
    fn keeps_in_touch(&self) -> bool {
        let is_open = |place: Option<Whereabouts>| place.is_some_and(|place| !place.is_final());
        is_open(self.link.place) && (is_open(self.link.peer_place) || self.silence < NEWS_SILENCE)
    }

    /// Tells the peer where this side's player is from now on.
    pub(crate) fn set_place(&mut self, place: Whereabouts) {
        if self.link.place != Some(place) {
            self.link.place = Some(place);
            self.news = GOODBYES;
        }
    }

    /// Where the other player is, or `None` if they never said so or are not heard any more.
    pub(crate) fn peer_place(&self) -> Option<Whereabouts> {
        let place = self.link.peer_place?;
        (place.is_final() || self.silence < NEWS_SILENCE).then_some(place)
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
        self.link.peer_place = update.place;
        self.silence = Duration::ZERO;
        match update.goodbye {
            Some(Goodbye::Heard) if self.says == Goodbye::Heard => {}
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

    /// The answer to a player of this match who wants to come back into it: it is over. Nobody else
    /// gets one.
    pub(crate) fn answer_return(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        let Ok(Message::Return { token, proof, .. }) = Message::decode(datagram, OPEN_KEY) else {
            return None;
        };
        (self.link.key.proof(token) == proof).then(|| Message::Over.encode(token))
    }

    /// Takes a datagram of the peer's address that is not of this session. One that wants to come
    /// back is answered.
    pub(crate) fn receive_foreign(&mut self, datagram: &[u8]) -> bool {
        let answer = self.answer_return(datagram);
        let is_answered = answer.is_some();
        // What nobody took yet is repeated anyway.
        if let Some(answer) = answer {
            self.outbox.clear();
            self.outbox.push_back(answer);
        }
        is_answered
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
        self.silence += elapsed;
        if self.silence >= OUTAGE_LIMIT {
            return;
        }
        let repeats = self.link.answered && (self.says != Goodbye::Heard || self.keeps_in_touch());
        if ((self.left > 0 || self.news > 0) && self.since_sent >= REPEAT)
            || (repeats && self.since_sent >= SLOW_REPEAT)
        {
            self.speak();
        }
    }

    fn speak(&mut self) {
        self.left = self.left.saturating_sub(1);
        self.news = self.news.saturating_sub(1);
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
