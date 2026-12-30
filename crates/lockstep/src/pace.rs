//! The input delay and the balance between the two clocks.
//!
//! # Responsibility
//! [`Pace`] measures how long the peer's turns are under way and decides two things: how many
//! ticks after it was given a local command takes effect (the *delay*), and when this side runs
//! slower for a moment because it is ahead of the other.
//!
//! # How it works
//! A turn's *way* is the time from this side's own tick `n` to the arrival of the turn the peer
//! sealed at its tick `n`, in ticks. It is the time under way plus how far this side's clock is
//! ahead. It is counted in quarters of a tick. Neither side's delay is in it, so it says what the line needs, not what is left over.
//! Each side reports its longest recent way to the other.
//! - In the sum of both ways the clocks cancel out: it is the way there and back, and the two
//!   delays together must cover it. Each side takes half. Both work it out from the same two
//!   numbers, so they arrive at the same delay from wherever they were.
//! - The sum is noted twice a second, and the delay covers all but the few highest notes of the
//!   last ten seconds. A single stop leaves so few notes, however long it was, because a turn is
//!   measured when it arrives and nothing arrives during a stop. No delay would have hidden it.
//! - The side with the longer way is ahead. It runs a tenth slower until they are level, which
//!   nobody sees; waiting for a missing turn is what people see.
//!
//! # Invariants
//! - The delay is this side's own affair. It decides which turn a command is put in, and the
//!   turns alone decide what the worlds do, so the two sides need not agree on it and a wrong
//!   guess costs time, never equality.

use std::collections::VecDeque;
use std::time::Duration;

/// Fewest ticks between giving a command and its effect: 80 ms.
pub const MIN_DELAY: u32 = 2;

/// Delay a match starts with, in ticks: 200 ms. *Age of Empires* found that players do not notice
/// 250 ms.
pub const FIRST_DELAY: u32 = 5;

/// Most ticks between giving a command and its effect: one second.
pub const MAX_DELAY: u32 = 25;

/// Parts of a tick a way is counted in. A whole tick would hide how close to waiting a side is.
pub(crate) const PARTS: u32 = 4;

/// Beats (tick lengths of time) the longest way is collected over: half a second.
const WINDOW: u32 = 12;

/// Notes of both ways together that are kept: ten seconds.
const NOTES: usize = 20;

/// Highest notes the delay need not cover. One late turn is in up to three: a way is reported for
/// two windows, and the two sides' windows do not begin together.
const EXEMPT: usize = 3;

/// Parts of a tick the two delays together have beyond both ways.
const MARGIN: i32 = 8;

/// Parts of a tick more that a lower delay must leave, so that the delay does not go up and down
/// all the time on a line that needs a little more than a whole number of ticks.
const SLACK: i32 = 2;

/// How much longer than the other's a side's way must be for it to slow down, in parts of a tick.
const LEAD: i32 = 4;

/// Windows in a row a side must be ahead before it slows down: one more than a late turn is in.
const PATIENCE: usize = EXEMPT + 1;

/// See the [module docs](self).
#[derive(Debug)]
pub(crate) struct Pace {
    delay: u32,
    /// Longest way of the running window, if a turn arrived in it.
    longest: Option<i32>,
    /// Longest way of the window before.
    previous: Option<i32>,
    /// Beats in the running window.
    beats: u32,
    /// Both ways together at the end of each of the last windows, the newest last.
    notes: VecDeque<i32>,
    /// Windows in a row in which this side was ahead, and the least it was ahead by in them.
    ahead: (usize, i32),
    /// Time still to be given up to the other side.
    owed: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            delay: FIRST_DELAY,
            longest: None,
            previous: None,
            beats: 0,
            notes: VecDeque::with_capacity(NOTES),
            ahead: (0, i32::MAX),
            owed: Duration::ZERO,
        }
    }
}

impl Pace {
    /// Ticks between giving a command and its effect, for commands given now.
    pub(crate) const fn delay(&self) -> u32 {
        self.delay
    }

    /// The longest way of the last one to two windows in [`PARTS`], to report to the peer.
    pub(crate) fn way(&self) -> Option<i8> {
        let way = self.longest.max(self.previous)?;
        i8::try_from(way.clamp(i32::from(i8::MIN), i32::from(i8::MAX))).ok()
    }

    /// Both ways together when they were noted last: how long a turn and its answer are under way, with
    /// the wait for the next picture on either side.
    pub(crate) fn round_trip(&self, tick: Duration) -> Option<Duration> {
        let parts = u32::try_from(*self.notes.back()?).unwrap_or(0);
        Some(tick * parts / PARTS)
    }

    /// Records the `way` of a turn that has just arrived, in [`PARTS`].
    pub(crate) fn arrive(&mut self, way: i32) {
        self.longest = self.longest.max(Some(way));
    }

    /// Lets another tick length of time pass, and adjusts to the way the `peer` reported last.
    pub(crate) fn beat(&mut self, peer: Option<i8>, tick: Duration) {
        self.beats += 1;
        if self.beats < WINDOW {
            return;
        }
        self.beats = 0;
        let own = self.way();
        self.previous = self.longest.take();
        if let (Some(own), Some(peer)) = (own, peer) {
            let (own, peer) = (i32::from(own), i32::from(peer));
            self.note(own + peer);
            self.balance(own - peer, tick);
        }
    }

    /// Sets the delay by both ways `together`, now and lately.
    fn note(&mut self, together: i32) {
        if self.notes.len() == NOTES {
            self.notes.pop_front();
        }
        self.notes.push_back(together);
        let mut falling: Vec<i32> = self.notes.iter().copied().collect();
        falling.sort_unstable_by(|a, b| b.cmp(a));
        let Some(&covered) = falling.get(EXEMPT) else {
            return;
        };
        let cover = |parts: i32| {
            let parts = u32::try_from(parts).unwrap_or(0);
            parts.div_ceil(2 * PARTS).clamp(MIN_DELAY, MAX_DELAY)
        };
        self.delay = self.delay.max(cover(covered + MARGIN));
        // A few good notes do not yet make a good line.
        if self.notes.len() == NOTES {
            self.delay = self.delay.min(cover(covered + MARGIN + SLACK));
        }
    }

    /// Slows this side down if its way has been longer than the peer's, now by `lead`, for a while.
    fn balance(&mut self, lead: i32, tick: Duration) {
        if lead < LEAD || !self.owed.is_zero() {
            self.ahead = (0, i32::MAX);
            return;
        }
        self.ahead = (self.ahead.0 + 1, self.ahead.1.min(lead));
        if self.ahead.0 == PATIENCE {
            self.owed = tick * self.ahead.1.unsigned_abs() / (2 * PARTS);
            self.ahead = (0, i32::MAX);
        }
    }

    /// The part of `elapsed` this side may play, a tenth less while it owes time.
    pub(crate) fn stretch(&mut self, elapsed: Duration) -> Duration {
        let given_up = self.owed.min(elapsed / 10);
        self.owed -= given_up;
        elapsed.saturating_sub(given_up)
    }

    /// Forgets how the clocks stood, after a time in which they did not run, such as a pause.
    /// What the line needs is still true.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            delay: self.delay,
            notes: std::mem::take(&mut self.notes),
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(40);

    /// Lets `windows` pass in which the longest ways of the two sides are `own` and `peer`.
    fn run(pace: &mut Pace, windows: usize, own: i32, peer: i8) {
        for _ in 0..windows {
            pace.arrive(own);
            for _ in 0..WINDOW {
                pace.beat(Some(peer), TICK);
            }
        }
    }

    #[test]
    fn the_delay_goes_to_what_the_line_needs_from_either_side() {
        // Four ticks there and back, and one more a side.
        for (own, peer) in [(8, 8), (30, -14), (-14, 30)] {
            let mut pace = Pace::default();
            run(&mut pace, NOTES, 90, 90);
            assert_eq!(pace.delay(), 24);
            assert_eq!(pace.round_trip(TICK), Some(TICK * 180 / PARTS));
            run(&mut pace, NOTES / 2, own, peer);
            assert_eq!(pace.delay(), 24, "one good moment is not a good line");
            run(&mut pace, NOTES / 2, own, peer);
            assert_eq!(pace.delay(), 4);
        }
        let mut pace = Pace::default();
        run(&mut pace, NOTES, 127, 127);
        assert_eq!(pace.delay(), MAX_DELAY);
        run(&mut pace, NOTES, -128, -128);
        assert_eq!(pace.delay(), MIN_DELAY);
    }

    #[test]
    fn a_single_stop_changes_nothing_however_long_it_was() {
        let mut pace = Pace::default();
        run(&mut pace, NOTES, 10, 10);
        let before = pace.delay();
        // Nothing arrives, then everything at once, which the peer saw a window later.
        for _ in 0..50 * WINDOW {
            pace.beat(Some(10), TICK);
        }
        run(&mut pace, 1, 1_000, 10);
        run(&mut pace, 1, 10, 127);
        run(&mut pace, 1, 10, 127);
        run(&mut pace, NOTES, 10, 10);
        assert_eq!(pace.delay(), before);
        let second = Duration::from_secs(1);
        assert_eq!(pace.stretch(second), second, "and nobody slows down for it");
    }

    #[test]
    fn only_the_side_ahead_slows_down_and_only_by_a_tenth() {
        let second = Duration::from_secs(1);
        let windows = PATIENCE;
        let mut behind = Pace::default();
        run(&mut behind, windows, 4, 28);
        assert_eq!(behind.stretch(second), second);
        let mut ahead = Pace::default();
        run(&mut ahead, windows, 28, 4);
        assert_eq!(ahead.stretch(second), Duration::from_millis(900));
        // Three ticks were owed, of which 20 ms are left.
        assert_eq!(ahead.stretch(second), Duration::from_millis(980));
        assert_eq!(ahead.stretch(second), second);
        // Still ahead, it slows down again.
        run(&mut ahead, windows, 28, 4);
        assert_eq!(ahead.stretch(second), Duration::from_millis(900));
    }

    #[test]
    fn before_the_first_turn_there_is_nothing_to_report() {
        let mut pace = Pace::default();
        assert_eq!(pace.way(), None);
        pace.arrive(500);
        assert_eq!(pace.way(), Some(i8::MAX));
        pace.forget();
        assert_eq!(pace.way(), None);
    }
}
