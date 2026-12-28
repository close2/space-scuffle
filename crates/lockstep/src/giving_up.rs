//! The word of a player whose game was closed that they do not come back into the match.
//!
//! # Responsibility
//! [`GivingUp`] tells the partner so, who else waits for the full time of an outage. It is all that is
//! left of a session that was [on the way back](crate::Lockstep::coming_back) when its player
//! [left](crate::Lockstep::leave) before the partner had let it in. `farewell` carries it like the
//! goodbye of any other session.
//!
//! # How it fits
//! ```text
//! giving up --GiveUp--> partner   with a proof that its sender played the match (`giving_up_proof`)
//!           <--Over---            the match has ended there, now or before; this side falls silent
//! ```
//!
//! # Invariants
//! - Without the proof of the match nobody is believed ([`gives_up`]) or answered.
//! - It answers how the match ended for as long as it is there: also to a partner whose game was closed
//!   too, of whom it is left as well when both find that out (`session/returning.rs`).
//! - It ends by itself after [`PATIENCE`]: a partner that is not reached finds out by the clock.

use crate::again::{renewed, MatchKey};
use crate::farewell::{Reception, GOODBYES};
use crate::message::{Message, OPEN_KEY};
use crate::outcome::Outcome;
use crate::rejoin::comes_back;
use crate::session::{waiting_proof, HANDSHAKE_REPEAT, REPEAT};
use std::time::Duration;

/// How long the partner is told without an answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// What a player of the match of `key` shows, with the `token` of their session, to end it. It
/// differs from what lets them in, so that nobody can make the one of the other.
fn giving_up_proof(key: MatchKey, token: u64) -> u64 {
    renewed(key.proof(token), 1)
}

/// The token of the player who gives the match of `key` up with `datagram`, if one does.
pub(crate) fn gives_up(key: MatchKey, datagram: &[u8]) -> Option<u64> {
    match Message::decode(datagram, OPEN_KEY) {
        Ok(Message::GiveUp { token, proof }) if giving_up_proof(key, token) == proof => Some(token),
        _ => None,
    }
}

/// Tells the partner until it has heard it.
#[derive(Debug)]
pub(crate) struct GivingUp {
    /// The token that keys the partner's answer.
    token: u64,
    key: MatchKey,
    /// How the match ended.
    outcome: Outcome,
    /// Times it is still said at the quick pace.
    left: u8,
    since_sent: Duration,
    /// Time since it was first said.
    passed: Duration,
    is_due: bool,
    is_heard: bool,
}

impl GivingUp {
    pub(crate) const fn new(token: u64, key: MatchKey, outcome: Outcome) -> Self {
        Self {
            token,
            key,
            outcome,
            left: GOODBYES,
            since_sent: Duration::ZERO,
            passed: Duration::ZERO,
            is_due: true,
            is_heard: false,
        }
    }

    pub(crate) fn is_over(&self) -> bool {
        self.is_heard || self.passed >= PATIENCE
    }

    pub(crate) fn receive(&mut self, datagram: &[u8]) -> Reception {
        match Message::decode(datagram, self.token) {
            Ok(Message::Over(_)) => {
                self.is_heard = true;
                Reception::New
            }
            // The answer to a question this session asked before.
            Ok(_) => Reception::Old,
            Err(_) => Reception::Foreign,
        }
    }

    /// The answer to a partner that is not where it was, but waits, and to one whose game was closed
    /// as well, who asks for the match or gives it up too. Nobody else gets one.
    pub(crate) fn answer(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        match Message::decode(datagram, OPEN_KEY) {
            Ok(Message::Hello { token, again, .. })
                if again == Some(waiting_proof(self.key, token)) =>
            {
                Some(self.words())
            }
            _ => {
                let token = match comes_back(self.key, datagram) {
                    Some((token, _)) => token,
                    None => gives_up(self.key, datagram)?,
                };
                Some(Message::Over(Some(self.outcome)).encode(token))
            }
        }
    }

    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.since_sent += elapsed;
        self.passed += elapsed;
        let pace = if self.left > 0 {
            REPEAT
        } else {
            HANDSHAKE_REPEAT
        };
        self.is_due |= self.since_sent >= pace;
    }

    pub(crate) fn outgoing(&mut self) -> Option<Vec<u8>> {
        if !self.is_due || self.is_over() {
            return None;
        }
        self.is_due = false;
        self.since_sent = Duration::ZERO;
        self.left = self.left.saturating_sub(1);
        Some(self.words())
    }

    fn words(&self) -> Vec<u8> {
        let message = Message::GiveUp {
            token: self.token,
            proof: giving_up_proof(self.key, self.token),
        };
        message.encode(OPEN_KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome::{NoWinner, Side};

    #[test]
    fn only_the_proof_of_the_match_and_the_token_gives_up() {
        let key = MatchKey::of(1, 2);
        let of = |token, proof| gives_up(key, &Message::GiveUp { token, proof }.encode(OPEN_KEY));
        assert_eq!(of(7, giving_up_proof(key, 7)), Some(7));
        assert_eq!(of(8, giving_up_proof(key, 7)), None);
        assert_eq!(of(7, giving_up_proof(MatchKey::of(2, 1), 7)), None);
        // What a player who comes back, or waits, has shown somebody.
        assert_eq!(of(7, key.proof(7)), None);
        assert_eq!(of(7, waiting_proof(key, 7)), None);
    }

    #[test]
    fn it_falls_silent_when_it_is_heard_and_when_nobody_answers() {
        let key = MatchKey::of(1, 2);
        let gave_up = Outcome::Nobody(NoWinner::GaveUp(Side::Own));
        let over = Message::Over(None);
        let mut giving_up = GivingUp::new(7, key, gave_up);
        assert!(giving_up.outgoing().is_some() && giving_up.outgoing().is_none());
        assert_eq!(giving_up.receive(&over.encode(8)), Reception::Foreign);
        assert_eq!(giving_up.receive(&Message::Busy.encode(7)), Reception::Old);
        assert!(!giving_up.is_over());
        assert_eq!(giving_up.receive(&over.encode(7)), Reception::New);
        assert!(giving_up.is_over());

        let mut unheard = GivingUp::new(7, key, gave_up);
        let mut said = 0;
        while !unheard.is_over() {
            said += usize::from(unheard.outgoing().is_some());
            unheard.advance(REPEAT);
        }
        assert_eq!(unheard.passed, PATIENCE);
        assert!((40..70).contains(&said), "{said}");
        assert_eq!(unheard.outgoing(), None);
    }
}
