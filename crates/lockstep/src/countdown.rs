//! The seconds in which both players look at the battlefield again before an interrupted match
//! goes on.
//!
//! # Responsibility
//! [`Countdown`] is one side's: how long its match still stands, and which countdowns the other
//! side has heard of. `play` lets no tick run meanwhile, and `session` says when one starts.
//!
//! # How the two sides keep together
//! Each side that notices the end of an interruption counts its own countdown up by one, and every
//! update tells that number. Whoever hears a new number counts from the start too, but does not
//! raise its own, so the news goes no further. The later start therefore holds for both, which
//! end within one way of a datagram of each other. That difference costs nothing: a tick needs
//! both sides' turns.
//!
//! # Invariants
//! - The other side's word starts at most [`MOST_HEARD`] of them, so it cannot hold the match up for
//!   ever. Beyond that a tick still waits for its turn, as after any silence.
//! - No tick passes and no turn is sealed, so orders given meanwhile count from the first tick on,
//!   as those given in a pause do.

use std::time::Duration;

/// How long a match that was interrupted still stands once both players are there again. One of
/// them has waited and may look elsewhere, the other has a new picture, without a selection.
pub const RESUME_COUNTDOWN: Duration = Duration::from_secs(5);

/// How long the peer must have been silent for a countdown to follow. After less than the
/// countdown itself takes nobody has turned away yet.
pub(crate) const COUNTED_SILENCE: Duration = RESUME_COUNTDOWN;

/// Most countdowns that the peer's word starts here on one connection: three minutes of them, as long
/// as it may pause. A line that fails that often for [`COUNTED_SILENCE`] each time is no line to play on.
const MOST_HEARD: u8 = 36;

/// See the [module docs](self).
#[derive(Debug, Default)]
pub(crate) struct Countdown {
    left: Duration,
    /// How many this side has started on its own on this connection; it wraps.
    started: u8,
    /// How many the peer has, as far as this side has heard.
    heard: u8,
    /// How often its word has started one here.
    granted: u8,
}

impl Countdown {
    /// Starts from the top, because this side has seen an interruption end.
    pub(crate) const fn start(&mut self) {
        self.started = self.started.wrapping_add(1);
        self.left = RESUME_COUNTDOWN;
    }

    /// How many this side has started, for the peer.
    pub(crate) const fn started(&self) -> u8 {
        self.started
    }

    /// Takes the peer's number in its newest update.
    pub(crate) const fn hear(&mut self, started: u8) {
        if started != self.heard {
            self.heard = started;
            if self.granted < MOST_HEARD {
                self.granted += 1;
                self.left = RESUME_COUNTDOWN;
            }
        }
    }

    /// Ends it at once.
    pub(crate) const fn stop(&mut self) {
        self.left = Duration::ZERO;
    }

    pub(crate) const fn pass(&mut self, elapsed: Duration) {
        self.left = self.left.saturating_sub(elapsed);
    }

    /// Time until the match goes on, or `None` if nothing counts down.
    pub(crate) const fn left(&self) -> Option<Duration> {
        if self.left.is_zero() {
            None
        } else {
            Some(self.left)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_that_counts_down_again_and_again_holds_the_match_up_for_minutes_only() {
        let mut countdown = Countdown::default();
        let mut stood = Duration::ZERO;
        for number in (1..=u8::MAX).cycle().take(1_000) {
            countdown.hear(number);
            stood += countdown.left().unwrap_or_default();
            countdown.pass(RESUME_COUNTDOWN);
        }
        assert_eq!(stood, RESUME_COUNTDOWN * u32::from(MOST_HEARD));
        // What this side sees itself counts as before.
        countdown.start();
        assert_eq!(countdown.left(), Some(RESUME_COUNTDOWN));
    }
}
