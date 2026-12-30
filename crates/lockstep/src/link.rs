//! The connection of a session to its accepted peer.
//!
//! # Responsibility
//! [`Link`]: the peer's token, the agreed match, and the numbered updates that go both ways. The
//! session uses it while the match is on, and `farewell` after the end.
//!
//! # Invariants
//! - Updates are numbered from 1 on without a gap, over the end of the session too, so the newest
//!   one is known whatever order they arrive in.

use crate::again::{MatchKey, Whereabouts};
use crate::gone::Suspicion;
use crate::identity::MatchSetup;
use crate::message::{Goodbye, Message, Update};
use crate::outcome::{Outcome, Side};
use crate::play::{Fault, Play, Violation};
use crate::session::EndReason;
use crate::transfer::Shipment;
use std::collections::VecDeque;
use std::time::Duration;

/// How long the last turns and the verdict of this side's own world are waited for once a peer has left
/// that says how the match was decided. It repeats the turns that got lost until it is confirmed.
const VERDICT_PATIENCE: Duration = Duration::from_secs(3);

/// The connection to an accepted peer.
#[derive(Debug)]
pub(crate) struct Link {
    /// The token that keys what is sent to the peer.
    pub(crate) peer_token: u64,
    /// Tells this match from others, to both sides alike.
    pub(crate) key: MatchKey,
    pub(crate) setup: MatchSetup,
    pub(crate) play: Play,
    /// Whether the peer has shown that it knows this side's token.
    pub(crate) answered: bool,
    /// How long the agreed match has waited for its first tick.
    pub(crate) arranging: Duration,
    /// Number of the last update sent.
    sent: u64,
    /// Number of the newest update received.
    pub(crate) newest: u64,
    /// Whether the other player has left. The turns they sealed before are still run.
    pub(crate) peer_left: bool,
    /// How the match ended, once it is decided or the session is over.
    pub(crate) outcome: Option<Outcome>,
    /// How the peer says it was decided, if it left after that. This side may not have run it to there.
    pub(crate) told: Option<Outcome>,
    /// Time since the last tick, or since the peer has left if that was later.
    pub(crate) left_for: Duration,
    /// Whether the silent peer's game seems to be closed.
    pub(crate) suspicion: Suspicion,
    /// Where this side's player is, once the caller says so.
    pub(crate) place: Option<Whereabouts>,
    /// Where the other player is, by their newest word.
    pub(crate) peer_place: Option<Whereabouts>,
    /// How long the peer had been silent when it last asked to come back (`rejoin`).
    pub(crate) asked_at: Option<Duration>,
    /// The record for the peer that comes back, until it plays again.
    pub(crate) shipment: Option<Shipment>,
}

impl Link {
    /// The connection of the side that drew `token` to the one that drew `peer_token`.
    pub(crate) fn new(token: u64, peer_token: u64, setup: MatchSetup, hosting: bool) -> Self {
        let (own, peer) = if hosting {
            (setup.host.slot, setup.guest.slot)
        } else {
            (setup.guest.slot, setup.host.slot)
        };
        let key = if hosting {
            MatchKey::of(token, peer_token)
        } else {
            MatchKey::of(peer_token, token)
        };
        Self {
            peer_token,
            key,
            setup,
            play: Play::new(own, peer),
            // An offer is itself an answer.
            answered: !hosting,
            arranging: Duration::ZERO,
            sent: 0,
            newest: 0,
            peer_left: false,
            outcome: None,
            told: None,
            left_for: Duration::ZERO,
            suspicion: Suspicion::default(),
            place: None,
            peer_place: None,
            asked_at: None,
            shipment: None,
        }
    }

    /// Notes that the peer has left the match, and `told` how it was decided, if it says so.
    pub(crate) fn note_left(&mut self, told: Option<Outcome>) {
        if !self.peer_left {
            self.left_for = Duration::ZERO;
        }
        self.peer_left = true;
        self.told = told.or(self.told);
        // Nobody is left to wait for, and their last turns still count.
        self.play.run_out();
    }

    /// Why the session ends whose peer has left and has no turn left to run, or `None` while the verdict
    /// of this side's own world may still come. Leaving is the peer's own loss. That somebody won before
    /// is only its word, and counts for nothing without that verdict.
    pub(crate) fn ending_after_peer(&self) -> Option<EndReason> {
        let unproved = self.told.filter(|_| self.outcome.is_none());
        if unproved.is_some() && self.left_for < VERDICT_PATIENCE {
            return None;
        }
        Some(match unproved {
            Some(
                told @ (Outcome::Nobody(_)
                | Outcome::Won {
                    winner: Side::Peer, ..
                }),
            ) => EndReason::Disputed(told),
            _ => EndReason::PeerLeft,
        })
    }

    /// Takes the peer's `update`, whatever order it arrives in.
    pub(crate) fn take(&mut self, update: &Update) -> Result<(), Fault> {
        if update.sequence > self.newest {
            self.newest = update.sequence;
            self.peer_place = update.place;
            self.play.observe(update.paused, update.way);
            self.play.countdown.hear(update.countdowns);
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
                paused: self.play.is_paused_here(),
                countdowns: self.play.countdown.started(),
                way: self.play.way(),
                goodbye,
                place: self.place,
                offset,
                chunk: chunk.to_vec(),
            };
            outbox.push_back(Message::Update(update).encode(self.peer_token));
        }
    }

    /// Writes the parts of the record that are due for a peer that comes back, and returns whether
    /// there were any.
    pub(crate) fn write_pieces(&mut self, outbox: &mut VecDeque<Vec<u8>>) -> bool {
        let pieces = self.shipment.as_mut().map(Shipment::due);
        let pieces = pieces.unwrap_or_default();
        let are_due = !pieces.is_empty();
        let encoded = pieces.into_iter().map(Message::Piece);
        outbox.extend(encoded.map(|piece| piece.encode(self.peer_token)));
        are_due
    }

    /// The confirmation of the peer's goodbye, and the news of a side that has ended. It is no longer
    /// than what it answers.
    pub(crate) fn write_heard(&mut self) -> Vec<u8> {
        self.write_sign(Some(Goodbye::Heard))
    }

    /// An update that carries nothing of the stream: a sign of life of a few bytes.
    pub(crate) fn write_sign(&mut self, goodbye: Option<Goodbye>) -> Vec<u8> {
        self.sent += 1;
        let is_on = goodbye.is_none();
        let update = Update {
            sequence: self.sent,
            received: self.play.received(),
            paused: is_on && self.play.is_paused_here(),
            countdowns: self.play.countdown.started(),
            way: self.play.way().filter(|_| is_on),
            goodbye,
            place: self.place,
            offset: 0,
            chunk: Vec::new(),
        };
        Message::Update(update).encode(self.peer_token)
    }
}
