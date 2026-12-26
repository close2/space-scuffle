//! The connection of a session to its accepted peer.
//!
//! # Responsibility
//! [`Link`]: the peer's token, the agreed match, and the numbered updates that go both ways. The
//! session uses it while the match is on, and `farewell` after the end.
//!
//! # Invariants
//! - Updates are numbered from 1 on without a gap, over the end of the session too, so the newest
//!   one is known whatever order they arrive in.

use crate::identity::MatchSetup;
use crate::message::{Goodbye, Message, Update};
use crate::play::{Fault, Play, Violation};
use std::collections::VecDeque;
use std::time::Duration;

/// Who plays the agreed match. A host does from the start, since it is its player's offer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Consent {
    /// Whether this side's player does.
    pub(crate) ours: bool,
    /// Whether the peer's player does.
    pub(crate) theirs: bool,
}

/// The connection to an accepted peer.
#[derive(Debug)]
pub(crate) struct Link {
    /// The token that keys what is sent to the peer.
    pub(crate) peer_token: u64,
    pub(crate) setup: MatchSetup,
    pub(crate) play: Play,
    /// Whether the peer has shown that it knows this side's token.
    pub(crate) answered: bool,
    pub(crate) consent: Consent,
    /// How long the offer has waited for the guest's yes or, after it, for the first tick.
    pub(crate) arranging: Duration,
    /// Number of the last update sent.
    sent: u64,
    /// Number of the newest update received.
    pub(crate) newest: u64,
    /// Whether the other player has left. The turns they sealed before are still run.
    pub(crate) peer_left: bool,
}

impl Link {
    pub(crate) fn new(peer_token: u64, setup: MatchSetup, hosting: bool) -> Self {
        let (own, peer) = if hosting {
            (setup.host.slot, setup.guest.slot)
        } else {
            (setup.guest.slot, setup.host.slot)
        };
        Self {
            peer_token,
            setup,
            play: Play::new(own, peer),
            // An offer is itself an answer.
            answered: !hosting,
            consent: Consent {
                ours: hosting,
                theirs: !hosting,
            },
            arranging: Duration::ZERO,
            sent: 0,
            newest: 0,
            peer_left: false,
        }
    }

    /// Notes that this side's player plays the match.
    pub(crate) const fn accept(&mut self) {
        if !self.consent.ours {
            self.consent.ours = true;
            self.arranging = Duration::ZERO;
        }
    }

    /// Takes the peer's `update`, whatever order it arrives in.
    pub(crate) fn take(&mut self, update: &Update) -> Result<(), Fault> {
        if update.sequence > self.newest {
            self.newest = update.sequence;
            self.play.observe(update.paused, update.way);
        }
        if update.accepted && !self.consent.theirs {
            self.consent.theirs = true;
            self.arranging = Duration::ZERO;
        }
        if !self.play.outgoing.confirm(update.received) {
            return Err(Violation::Confirmation.into());
        }
        self.play.accept(update.offset, &update.chunk)
    }

    /// Writes one update for each piece of the stream that is not confirmed, at least one.
    pub(crate) fn write_updates(
        &mut self,
        goodbye: Option<Goodbye>,
        outbox: &mut VecDeque<Vec<u8>>,
    ) {
        for (offset, chunk) in self.play.outgoing.chunks() {
            self.sent += 1;
            let update = Update {
                sequence: self.sent,
                received: self.play.received(),
                accepted: self.consent.ours,
                paused: self.play.is_paused_here(),
                way: self.play.way(),
                goodbye,
                offset,
                chunk: chunk.to_vec(),
            };
            outbox.push_back(Message::Update(update).encode(self.peer_token));
        }
    }

    /// The confirmation of the peer's goodbye. It carries nothing of the stream, so it is no
    /// longer than what it answers.
    pub(crate) fn write_heard(&mut self) -> Vec<u8> {
        self.sent += 1;
        let update = Update {
            sequence: self.sent,
            received: self.play.received(),
            accepted: self.consent.ours,
            paused: false,
            way: None,
            goodbye: Some(Goodbye::Heard),
            offset: 0,
            chunk: Vec::new(),
        };
        Message::Update(update).encode(self.peer_token)
    }
}
