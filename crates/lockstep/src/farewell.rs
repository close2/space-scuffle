//! What an ended session still owes its peer.
//!
//! # Responsibility
//! [`Farewell`] is a [`Parting`] or a [`GivingUp`]. A parting says goodbye until the peer has
//! confirmed it. The peer waits for a silent player
//! for up to [`OUTAGE_LIMIT`], so whoever leaves while the line is cut must still be there when it
//! comes back. After a match that was played to its end it goes on telling where its player is
//! (`again`), so that the two can find together once more. A farewell needs no session: `udp` keeps it beside the next one on the same socket.
//!
//! # The end of a session
//! ```text
//! leaver  --Goodbye--> peer     five times at once, then every second, and in answer to
//!                               whatever the peer still sends
//!         <--Heard---- peer     once for each goodbye that arrives; the leaver falls silent
//!         <--Heard---- peer     and every second to a leaver who gave an interrupted match up, for
//!                               they may have closed the window and can come back to ask
//! both    <--Heard---> both     every second with their whereabouts, while both have said where
//!                               they are and neither has parted
//! ```
//!
//! # Invariants
//! - Only an update with this session's tag, newer than every one before, is believed or
//!   answered. A stranger's datagram and a copy of an old one are not.
//! - The time a player who gave the match up is awaited runs from their first word of it, whatever is
//!   heard later, so two sides that both wait fall silent.
//! - It never sends more often than every [`REPEAT`], and unasked repeats beyond the first few go
//!   only to a peer that has answered at its address, so nobody can point it at someone else.

use crate::again::{MatchKey, Whereabouts};
use crate::giving_up::{gives_up, GivingUp};
use crate::link::Link;
use crate::message::{Goodbye, Message};
use crate::outcome::Outcome;
use crate::rejoin::comes_back;
use crate::session::{EndReason, LONGEST_STEP, OUTAGE_LIMIT, REPEAT};
use std::collections::VecDeque;
use std::time::Duration;

/// Times a goodbye is sent at once without an answer.
pub(crate) const GOODBYES: u8 = 5;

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

/// What an ended session still has to say to its peer. See `Lockstep::take_farewell`.
#[derive(Debug)]
pub struct Farewell {
    words: Words,
    /// The answer to the peer's last question.
    answer: Option<Vec<u8>>,
}

#[derive(Debug)]
enum Words {
    Parting(Parting),
    GivingUp(GivingUp),
}

impl Farewell {
    /// The goodbye of the session with `token` over `link`, which ended for `reason`.
    pub(crate) fn parting(token: u64, link: Box<Link>, says: Goodbye, reason: &EndReason) -> Self {
        let mut parting = Parting::new(token, link, says);
        if *reason == EndReason::PeerGaveUp {
            parting.awaited = OUTAGE_LIMIT;
        }
        Self {
            words: Words::Parting(parting),
            answer: None,
        }
    }

    /// The word of the session with `token` that its player does not come back into the match of
    /// `key`, whose end from its point of view is `outcome`.
    pub(crate) const fn giving_up(token: u64, key: MatchKey, outcome: Outcome) -> Self {
        Self {
            words: Words::GivingUp(GivingUp::new(token, key, outcome)),
            answer: None,
        }
    }

    /// Whether nothing is left to say: the peer knows, or has given up waiting.
    #[must_use]
    pub fn is_over(&self) -> bool {
        match &self.words {
            Words::Parting(parting) => parting.is_over() && self.answer.is_none(),
            Words::GivingUp(giving_up) => giving_up.is_over(),
        }
    }

    /// Waits no longer for a peer that gave the match up and may come back to ask how it ended.
    pub(crate) fn forget_returning(&mut self) {
        if let Words::Parting(parting) = &mut self.words {
            parting.awaited = Duration::ZERO;
        }
    }

    /// The connection of the ended session, if it had one.
    pub(crate) const fn link(&self) -> Option<&Link> {
        match &self.words {
            Words::Parting(parting) => Some(&parting.link),
            Words::GivingUp(_) => None,
        }
    }

    /// Tells the peer where this side's player is from now on, if the two played to the end.
    pub(crate) fn set_place(&mut self, place: Whereabouts) {
        if let Words::Parting(parting) = &mut self.words {
            parting.set_place(place);
        }
    }

    /// Notes how the match ended, for a peer that asks.
    pub(crate) fn set_outcome(&mut self, outcome: Outcome) {
        if let Words::Parting(parting) = &mut self.words {
            parting.link.outcome = Some(outcome);
        }
    }

    /// Where the other player is, or `None` if they never said so or are not heard any more.
    pub(crate) fn peer_place(&self) -> Option<Whereabouts> {
        match &self.words {
            Words::Parting(parting) => parting.peer_place(),
            Words::GivingUp(_) => None,
        }
    }

    /// Takes one datagram from anywhere, and says whether the peer sent it.
    pub(crate) fn receive(&mut self, datagram: &[u8]) -> Reception {
        match &mut self.words {
            Words::Parting(parting) => parting.receive(datagram),
            Words::GivingUp(giving_up) => giving_up.receive(datagram),
        }
    }

    /// The answer to the other player of the match, whose own game was closed or who waits for this
    /// one. Nobody else gets one.
    pub(crate) fn answer_return(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        match &self.words {
            Words::Parting(parting) => parting.answer_return(datagram),
            Words::GivingUp(giving_up) => giving_up.answer(datagram),
        }
    }

    /// Takes a datagram of the peer's address that is not of this session. One of the other player
    /// of the match is answered.
    pub(crate) fn receive_foreign(&mut self, datagram: &[u8]) -> bool {
        let answer = self.answer_return(datagram);
        let is_answered = answer.is_some();
        self.answer = answer.or_else(|| self.answer.take());
        is_answered
    }

    /// Lets `elapsed` real time pass since the last call.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        let elapsed = elapsed.min(LONGEST_STEP);
        match &mut self.words {
            Words::Parting(parting) => parting.advance(elapsed),
            Words::GivingUp(giving_up) => giving_up.advance(elapsed),
        }
    }

    /// The next datagram for the peer, or nothing until more time has passed.
    pub(crate) fn outgoing(&mut self) -> Option<Vec<u8>> {
        if self.answer.is_some() {
            return self.answer.take();
        }
        match &mut self.words {
            Words::Parting(parting) => parting.outbox.pop_front(),
            Words::GivingUp(giving_up) => giving_up.outgoing(),
        }
    }
}

/// The goodbye of an ended session to the peer it was connected to.
#[derive(Debug)]
pub(crate) struct Parting {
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
    /// How much longer a peer that gave the interrupted match up may come back to ask how it ended:
    /// one whose window was closed still has what leads back.
    awaited: Duration,
    outbox: VecDeque<Vec<u8>>,
}

impl Parting {
    fn new(token: u64, link: Box<Link>, says: Goodbye) -> Self {
        let mut farewell = Self {
            token,
            link,
            says,
            left: if says == Goodbye::Heard { 1 } else { GOODBYES },
            news: 0,
            since_sent: Duration::ZERO,
            silence: Duration::ZERO,
            awaited: Duration::ZERO,
            outbox: VecDeque::new(),
        };
        farewell.speak();
        farewell
    }

    fn is_over(&self) -> bool {
        let is_said = self.left == 0 && self.news == 0 && self.outbox.is_empty();
        let settled = self.says == Goodbye::Heard && is_said && !self.is_open();
        settled || self.silence >= OUTAGE_LIMIT
    }

    /// Whether the peer may still want something of this side once both know that the match is over.
    fn is_open(&self) -> bool {
        self.keeps_in_touch() || !self.awaited.is_zero()
    }

    /// Whether the two players may still find together: this one has said where it is and has not
    /// parted. The peer is waited for as long as it may come back, and one that has said nothing or
    /// has parted long enough for its word to be read.
    fn keeps_in_touch(&self) -> bool {
        let is_open = |place: Option<Whereabouts>| place.is_some_and(|place| !place.is_final());
        is_open(self.link.place) && (is_open(self.link.peer_place) || self.silence < NEWS_SILENCE)
    }

    fn set_place(&mut self, place: Whereabouts) {
        if self.link.place != Some(place) {
            self.link.place = Some(place);
            self.news = GOODBYES;
        }
    }

    fn peer_place(&self) -> Option<Whereabouts> {
        let place = self.link.peer_place?;
        (place.is_final() || self.silence < NEWS_SILENCE).then_some(place)
    }

    fn receive(&mut self, datagram: &[u8]) -> Reception {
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
            Some(goodbye) => {
                if goodbye == Goodbye::GaveUp && self.says != Goodbye::Heard {
                    self.awaited = OUTAGE_LIMIT;
                }
                self.says = Goodbye::Heard;
                self.remind();
            }
            // The peer still plays, so it has missed every goodbye.
            None if self.says != Goodbye::Heard => self.remind(),
            None => {}
        }
        Reception::New
    }

    /// The answer to a player of this match who wants to come back into it, or gives it up: it is
    /// over, and how it ended.
    fn answer_return(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        let key = self.link.key;
        let token = match comes_back(key, datagram) {
            Some((token, _)) => token,
            None => gives_up(key, datagram)?,
        };
        Some(Message::Over(self.link.outcome).encode(token))
    }

    /// Speaks once more, as soon as it may.
    fn remind(&mut self) {
        self.left = self.left.max(1);
        if self.since_sent >= REPEAT {
            self.speak();
        }
    }

    fn advance(&mut self, elapsed: Duration) {
        self.since_sent += elapsed;
        self.silence += elapsed;
        self.awaited = self.awaited.saturating_sub(elapsed);
        if self.silence >= OUTAGE_LIMIT {
            return;
        }
        // Also to one that is awaited: a guest's router lets the question in only while it speaks.
        let repeats = self.link.answered && (self.says != Goodbye::Heard || self.is_open());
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
}
