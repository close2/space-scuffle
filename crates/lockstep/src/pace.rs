//! The input delay and the balance between the two clocks.
//!
//! # Responsibility
//! [`Pace`] watches how many of the peer's turns are in hand and decides two things: how many
//! ticks after it was given a local command takes effect (the *delay*), and when this side runs
//! slower for a moment because it is ahead of the other.
//!
//! # How it works
//! A side's *spare* is the number of peer turns it holds that no tick has used yet; it is
//! negative while the side waits. Each side reports its lowest recent spare to the other. With
//! equal clocks both sides have half of what the two delays leave after the way there and back.
//! - A side with less spare than the other is ahead of it. It runs a tenth slower until they are
//!   level, which nobody sees; waiting for a missing turn is what people see.
//! - When the two spares together fall below one turn a side, both raise their delay. The turn a
//!   side then keeps in hand covers one lost datagram.
//! - When they stay high for ten seconds, both lower it again.
//!
//! # Invariants
//! - The delay is this side's own affair. It decides which turn a command is put in, and the
//!   turns alone decide what the worlds do, so the two sides need not agree on it and a wrong
//!   guess costs time, never equality.

use std::time::Duration;

/// Fewest ticks between giving a command and its effect: 80 ms.
pub const MIN_DELAY: u32 = 2;

/// Delay a match starts with, in ticks: 200 ms. *Age of Empires* found that players do not notice
/// 250 ms.
pub const FIRST_DELAY: u32 = 5;

/// Most ticks between giving a command and its effect: one second.
pub const MAX_DELAY: u32 = 25;

/// Beats (tick lengths of time) a low mark is collected over.
const WINDOW: u32 = 12;

/// Beats after a change before the next, so that its effect has come back from the peer.
const SETTLE: u32 = 4 * WINDOW;

/// The two spares together below which the delay rises.
const LOW: i32 = 2;

/// The two spares together from which the delay may fall. Falling costs two, one a side, and must
/// not land below [`LOW`].
const HIGH: i32 = 6;

/// Beats the spares must stay at [`HIGH`] before the delay falls: ten seconds.
const CALM: u32 = 250;

/// Largest single rise. A single hitch of the peer's machine looks like a slow network once.
const MAX_RISE: i32 = 3;

/// How much further ahead than the other a side must be to slow down, in turns of spare.
const LEAD: i32 = 2;

/// See the [module docs](self).
#[derive(Debug)]
pub(crate) struct Pace {
    delay: u32,
    /// Lowest spare of the running window.
    low: i32,
    /// Lowest spare of the window before.
    previous_low: i32,
    /// Beats in the running window.
    beats: u32,
    until_delay_change: u32,
    until_slowing: u32,
    calm: u32,
    /// Time still to be given up to the other side.
    owed: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            delay: FIRST_DELAY,
            low: i32::MAX,
            previous_low: i32::MAX,
            beats: 0,
            until_delay_change: SETTLE,
            until_slowing: SETTLE,
            calm: 0,
            owed: Duration::ZERO,
        }
    }
}

impl Pace {
    /// Ticks between giving a command and its effect, for commands given now.
    pub(crate) const fn delay(&self) -> u32 {
        self.delay
    }

    /// The lowest spare of the last one to two windows, to report to the peer.
    pub(crate) fn spare(&self) -> Option<i8> {
        let low = self.low.min(self.previous_low);
        let bounds = (i32::from(i8::MIN), i32::from(i8::MAX));
        (low != i32::MAX)
            .then(|| i8::try_from(low.clamp(bounds.0, bounds.1)).ok())
            .flatten()
    }

    /// Records this side's `spare` after another tick length of time, and adjusts to the `peer`'s.
    pub(crate) fn beat(&mut self, spare: i32, peer: Option<i8>, tick: Duration) {
        self.low = self.low.min(spare);
        self.beats += 1;
        if self.beats == WINDOW {
            self.beats = 0;
            self.previous_low = std::mem::replace(&mut self.low, i32::MAX);
        }
        self.until_delay_change = self.until_delay_change.saturating_sub(1);
        self.until_slowing = self.until_slowing.saturating_sub(1);
        let (Some(own), Some(peer)) = (self.spare().map(i32::from), peer.map(i32::from)) else {
            return;
        };
        if self.until_slowing == 0 && peer - own >= LEAD {
            self.owed = tick * ((peer - own) / 2).unsigned_abs();
            self.until_slowing = SETTLE;
        }
        let together = own + peer;
        self.calm = if together >= HIGH { self.calm + 1 } else { 0 };
        if self.until_delay_change > 0 {
            return;
        }
        if together < LOW {
            let rise = ((LOW - together + 1) / 2).min(MAX_RISE).unsigned_abs();
            self.change_delay((self.delay + rise).min(MAX_DELAY));
        } else if self.calm >= CALM {
            self.change_delay((self.delay - 1).max(MIN_DELAY));
        }
    }

    fn change_delay(&mut self, delay: u32) {
        self.delay = delay;
        self.until_delay_change = SETTLE;
        self.calm = 0;
    }

    /// The part of `elapsed` this side may play, a tenth less while it owes time.
    pub(crate) fn stretch(&mut self, elapsed: Duration) -> Duration {
        let given_up = self.owed.min(elapsed / 10);
        self.owed -= given_up;
        elapsed.saturating_sub(given_up)
    }

    /// Forgets the marks of a time that says nothing about the network, such as a pause.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            delay: self.delay,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(40);

    fn run(pace: &mut Pace, beats: u32, own: i32, peer: i8) {
        for _ in 0..beats {
            pace.beat(own, Some(peer), TICK);
        }
    }

    #[test]
    fn the_delay_follows_the_spare_up_quickly_and_down_slowly() {
        let mut pace = Pace::default();
        run(&mut pace, SETTLE, 0, 0);
        assert_eq!(pace.delay(), FIRST_DELAY + 1);
        run(&mut pace, SETTLE, 1, 1);
        assert_eq!(pace.delay(), FIRST_DELAY + 1, "one turn in hand is enough");
        run(&mut pace, CALM + 2 * WINDOW, 3, 3);
        assert_eq!(pace.delay(), FIRST_DELAY);
        run(&mut pace, 50 * CALM, 9, 9);
        assert_eq!(pace.delay(), MIN_DELAY);
        run(&mut pace, 50 * CALM, -9, -9);
        assert_eq!(pace.delay(), MAX_DELAY);
    }

    #[test]
    fn only_the_side_ahead_slows_down_and_only_by_a_tenth() {
        let second = Duration::from_secs(1);
        let mut behind = Pace::default();
        run(&mut behind, SETTLE, 7, 1);
        assert_eq!(behind.stretch(second), second);
        let mut ahead = Pace::default();
        run(&mut ahead, SETTLE, 1, 7);
        assert_eq!(ahead.stretch(second), Duration::from_millis(900));
        // Three ticks were owed, of which 20 ms are left.
        assert_eq!(ahead.stretch(second), Duration::from_millis(980));
        assert_eq!(ahead.stretch(second), second);
    }

    #[test]
    fn before_the_first_beat_there_is_nothing_to_report() {
        let mut pace = Pace::default();
        assert_eq!(pace.spare(), None);
        run(&mut pace, 1, -500, 0);
        assert_eq!(pace.spare(), Some(i8::MIN));
        pace.forget();
        assert_eq!(pace.spare(), None);
    }
}
