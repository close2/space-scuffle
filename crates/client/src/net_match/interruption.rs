//! How long a match was interrupted, for the player who comes back to it.
//!
//! # Responsibility
//! [`Interruptions`] measures the time in which the other player was not heard and keeps the latest
//! one that is over. A cut line and a computer that slept both count: whoever wakes a computer has
//! seen nothing of the time that is gone. So does a game that was closed and came back.
//!
//! # Invariants
//! - The length is the longer of what the frames and the computer's calendar clock say, because the
//!   clock that measures frames stands still on some systems while the computer sleeps. Setting the calendar clock forward by
//!   seconds in the middle of a match looks like an interruption; that costs one wrong line.

use std::time::{Duration, SystemTime};

use lockstep::OUTAGE_NOTICE;

/// An interruption that is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interruption {
    /// How long the other player was not heard.
    pub length: Duration,
    /// Time that has passed since the match went on.
    pub ago: Duration,
    /// Whether the other player's game was closed and has come back into the match.
    pub returned: bool,
}

/// How the line to the other player stands on one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineState {
    /// The match runs, or waits too briefly to count.
    Up,
    /// The match counts as interrupted.
    Interrupted,
    /// It does, and the other player gets it anew or runs it again.
    Returning,
}

/// What is measured of a running match.
#[derive(Debug, Default)]
pub(super) struct Interruptions {
    /// Number of the other player's newest update when the match last ran, and the time then.
    ran: Option<(u64, SystemTime)>,
    /// Time of the frames since then.
    frames: Duration,
    /// Whether the other player has begun to come back since then. Their new game numbers its
    /// updates from the start again.
    returned: bool,
    latest: Option<Interruption>,
}

impl Interruptions {
    pub(super) const fn latest(&self) -> Option<Interruption> {
        self.latest
    }

    /// Takes in a frame at `now`, `elapsed` after the last one. `heard` is the number of the other
    /// player's newest update, or `None` when no match runs.
    pub(super) fn follow(
        &mut self,
        heard: Option<u64>,
        state: LineState,
        now: SystemTime,
        elapsed: Duration,
    ) {
        if let Some(latest) = &mut self.latest {
            latest.ago += elapsed;
        }
        let Some(heard) = heard else {
            *self = Self::default();
            return;
        };
        self.frames += elapsed;
        let (before, at) = *self.ran.get_or_insert((heard, now));
        self.returned |= state == LineState::Returning;
        if state != LineState::Up || (heard <= before && !self.returned) {
            return;
        }
        let returned = std::mem::take(&mut self.returned);
        self.ran = Some((heard, now));
        // A calendar clock that was set back measures nothing.
        let length = now.duration_since(at).unwrap_or_default().max(self.frames);
        self.frames = Duration::ZERO;
        if length >= OUTAGE_NOTICE {
            self.latest = Some(Interruption {
                length,
                ago: Duration::ZERO,
                returned,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);

    /// Follows one frame `at` milliseconds after the start and returns the length told, in
    /// milliseconds, with the time since.
    fn frame(all: &mut Interruptions, heard: u64, interrupted: bool, at: u64) -> Option<[u128; 2]> {
        let now = SystemTime::UNIX_EPOCH + Duration::from_millis(at);
        let state = if interrupted {
            LineState::Interrupted
        } else {
            LineState::Up
        };
        all.follow(Some(heard), state, now, FRAME);
        all.latest()
            .map(|latest| [latest.length.as_millis(), latest.ago.as_millis()])
    }

    #[test]
    fn a_cut_line_is_measured_from_the_last_update_to_the_next() {
        let mut all = Interruptions::default();
        assert_eq!(frame(&mut all, 1, false, 0), None);
        assert_eq!(frame(&mut all, 2, false, 20), None);
        assert_eq!(frame(&mut all, 2, false, 2_000), None);
        assert_eq!(frame(&mut all, 3, false, 2_900), None, "too short to tell");
        assert_eq!(frame(&mut all, 3, true, 30_000), None);
        assert_eq!(frame(&mut all, 4, true, 60_000), None, "heard, but late");
        assert_eq!(frame(&mut all, 5, false, 60_900), Some([58_000, 0]));
        assert_eq!(frame(&mut all, 6, false, 60_920), Some([58_000, 20]));
        // Frames that took longer than the calendar clock says.
        for _ in 0..200 {
            assert!(frame(&mut all, 6, true, 60_920).is_some());
        }
        assert_eq!(frame(&mut all, 7, false, 60_920), Some([4_020, 0]));
        // The end of the match ends the news.
        all.follow(None, LineState::Up, SystemTime::UNIX_EPOCH, FRAME);
        assert_eq!(all.latest(), None);
    }

    #[test]
    fn a_player_who_comes_back_is_told_once_though_the_updates_are_numbered_anew() {
        let mut all = Interruptions::default();
        assert_eq!(frame(&mut all, 900, false, 0), None);
        assert_eq!(frame(&mut all, 900, true, 40_000), None);
        for (heard, at) in [(900, 60_000), (0, 61_000), (0, 89_000)] {
            let now = SystemTime::UNIX_EPOCH + Duration::from_millis(at);
            all.follow(Some(heard), LineState::Returning, now, FRAME);
            assert_eq!(all.latest(), None);
        }
        assert_eq!(frame(&mut all, 1, false, 90_000), Some([90_000, 0]));
        assert!(all.latest().is_some_and(|latest| latest.returned));
        // The numbers pass the one from before the crash, which is no news.
        for heard in 2..1_000 {
            let at = 90_000 + 20 * (heard - 1);
            let told = [90_000, 20 * u128::from(heard - 1)];
            assert_eq!(frame(&mut all, heard, false, at), Some(told));
        }
        // The next cut line is only that.
        assert_eq!(frame(&mut all, 1_000, false, 199_960), Some([90_000, 0]));
        assert!(all.latest().is_some_and(|latest| !latest.returned));
    }

    #[test]
    fn a_computer_that_slept_tells_it_when_the_other_player_is_heard() {
        let mut all = Interruptions::default();
        assert_eq!(frame(&mut all, 7, false, 0), None);
        // The frame clock has seen nothing, and the network is not there yet.
        assert_eq!(frame(&mut all, 7, false, 58_000), None);
        assert_eq!(frame(&mut all, 8, false, 59_000), Some([59_000, 0]));
        // A clock that is set back is no interruption.
        assert_eq!(frame(&mut all, 9, false, 1_000), Some([59_000, 20]));
        assert_eq!(frame(&mut all, 10, false, 1_020), Some([59_000, 40]));
    }
}
