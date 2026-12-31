//! How long a match was interrupted, for the player who comes back to it.
//!
//! # Responsibility
//! [`Interruptions`] measures the time in which the other player was not heard and keeps the latest
//! one that is over. A cut line and a computer that slept both count: whoever wakes a computer has
//! seen nothing of the time that is gone. So does a game that was closed and came back.
//!
//! A computer that stalls while the match counts down, or soon after, is no news of its own: what is
//! still being told, that the other player is back above all, stays and its length grows.
//!
//! # Invariants
//! - The time for which an interruption is told passes only in pictures that can show it: not during
//!   the countdown, and at most [`LONGEST_PICTURE`] with one frame, so a stall does not use it up.
//! - The length is the longer of what the frames and the computer's calendar clock say, because the
//!   clock that measures frames stands still on some systems while the computer sleeps. Setting the calendar clock forward by
//!   seconds in the middle of a match looks like an interruption; that costs one wrong line.
//! - Both clocks measure the same stretch, so a freeze counts once. The clock of the frames is read
//!   when the renderer is done with one, a picture or two before the program is told of it, so the
//!   calendar clock is taken back to that instant. Read as it is, it tells of a freeze on one
//!   picture and the clock of the frames on a later one, which made two interruptions of one.

use std::time::{Duration, SystemTime};

use lockstep::OUTAGE_NOTICE;

/// How long an interruption is told once the match goes on. Whoever wakes a computer may have to
/// unlock it first.
pub const INTERRUPTION_TOLD: Duration = Duration::from_secs(20);

/// The most that one frame counts of [`INTERRUPTION_TOLD`].
const LONGEST_PICTURE: Duration = Duration::from_millis(250);

/// An interruption that is over, with those that followed while it was still told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interruption {
    /// How long the other player was not heard, in all.
    pub length: Duration,
    /// Time that players have had to read of it since the match went on, of which a slow frame
    /// counts little.
    pub ago: Duration,
    /// Whether the other player's game was closed and has come back into the match.
    pub returned: bool,
}

/// What the two clocks say on one frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct Clocks {
    /// The computer's calendar clock, read now.
    pub(super) calendar: SystemTime,
    /// How long ago the frame clock was read for this frame.
    pub(super) age: Duration,
    /// Time on the frame clock from the last frame's reading to this one's.
    pub(super) elapsed: Duration,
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
    /// Number of the other player's newest update when the match last ran, and what the calendar
    /// clock showed when that frame's clock was read.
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

    /// Takes in a frame. `heard` is the number of the other player's newest update, or `None` when
    /// no match runs. `counts_down` says that the match stands for the countdown, whose sign is in
    /// the place of the news.
    pub(super) fn follow(
        &mut self,
        heard: Option<u64>,
        state: LineState,
        clocks: Clocks,
        counts_down: bool,
    ) {
        let elapsed = clocks.elapsed;
        if let Some(latest) = self.latest.as_mut().filter(|_| !counts_down) {
            latest.ago += elapsed.min(LONGEST_PICTURE);
        }
        let Some(heard) = heard else {
            *self = Self::default();
            return;
        };
        self.frames += elapsed;
        // What the calendar clock showed when the frame clock was read.
        let now = clocks
            .calendar
            .checked_sub(clocks.age)
            .unwrap_or(clocks.calendar);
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
            let told = self.latest.filter(|told| told.ago < INTERRUPTION_TOLD);
            self.latest = Some(Interruption {
                length: length + told.map_or(Duration::ZERO, |told| told.length),
                ago: Duration::ZERO,
                returned: returned || told.is_some_and(|told| told.returned),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);

    /// A frame whose clock was read just now, `at` after the start.
    fn read_now(at: Duration, elapsed: Duration) -> Clocks {
        Clocks {
            calendar: SystemTime::UNIX_EPOCH + at,
            age: Duration::ZERO,
            elapsed,
        }
    }

    /// Follows one frame `at` milliseconds after the start and returns the length told, in
    /// milliseconds, with the time since.
    fn frame(all: &mut Interruptions, heard: u64, interrupted: bool, at: u64) -> Option<[u128; 2]> {
        let state = if interrupted {
            LineState::Interrupted
        } else {
            LineState::Up
        };
        let clocks = read_now(Duration::from_millis(at), FRAME);
        all.follow(Some(heard), state, clocks, false);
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
        for _ in 0..1_000 {
            assert!(frame(&mut all, 6, true, 60_920).is_some());
        }
        assert_eq!(frame(&mut all, 7, false, 60_920), Some([20_020, 0]));
        // The end of the match ends the news.
        all.follow(None, LineState::Up, read_now(Duration::ZERO, FRAME), false);
        assert_eq!(all.latest(), None);
    }

    #[test]
    fn a_player_who_comes_back_is_told_once_though_the_updates_are_numbered_anew() {
        let mut all = Interruptions::default();
        assert_eq!(frame(&mut all, 900, false, 0), None);
        assert_eq!(frame(&mut all, 900, true, 40_000), None);
        for (heard, at) in [(900, 60_000), (0, 61_000), (0, 89_000)] {
            let clocks = read_now(Duration::from_millis(at), FRAME);
            all.follow(Some(heard), LineState::Returning, clocks, false);
            assert_eq!(all.latest(), None);
        }
        assert_eq!(frame(&mut all, 1, false, 90_000), Some([90_000, 0]));
        assert!(all.latest().is_some_and(|latest| latest.returned));
        // The numbers pass the one from before the crash, which is no news.
        for heard in 2..1_002 {
            let at = 90_000 + 20 * (heard - 1);
            let told = [90_000, 20 * u128::from(heard - 1)];
            assert_eq!(frame(&mut all, heard, false, at), Some(told));
        }
        // The next cut line is only that.
        assert_eq!(frame(&mut all, 1_002, false, 200_000), Some([90_000, 0]));
        assert!(all.latest().is_some_and(|latest| !latest.returned));
    }

    /// A busy computer stalls when the match is built again, and the comeback was then told as a cut
    /// line or not at all.
    #[test]
    fn a_stall_hides_no_comeback_that_is_still_to_be_read() {
        let mut all = Interruptions::default();
        let mut pass = |heard, state, seconds, elapsed, counts_down| {
            let clocks = read_now(Duration::from_secs(seconds), elapsed);
            all.follow(Some(heard), state, clocks, counts_down);
            let latest = all.latest()?;
            Some((latest.length.as_secs(), latest.ago, latest.returned))
        };
        let second = Duration::from_secs(1);
        assert_eq!(pass(80, LineState::Up, 0, FRAME, false), None);
        assert_eq!(pass(80, LineState::Returning, 11, FRAME, false), None);
        let told = Some((11, Duration::ZERO, true));
        assert_eq!(pass(1, LineState::Up, 11, FRAME, true), told);
        // The countdown uses up none of the time, however long its frames take.
        for heard in 2..40 {
            assert_eq!(pass(heard, LineState::Up, 12, second, true), told);
        }
        // Neither does a stall, in the countdown or after it, and it does not replace the news.
        let told = Some((17, Duration::ZERO, true));
        assert_eq!(pass(40, LineState::Up, 18, second * 6, true), told);
        let read = Some((17, LONGEST_PICTURE, true));
        assert_eq!(pass(41, LineState::Up, 19, second * 2, false), read);
        let told = Some((21, Duration::ZERO, true));
        assert_eq!(pass(42, LineState::Up, 23, second * 4, false), told);
    }

    /// A computer that was frozen after its frame clock was read for a picture: the calendar clock
    /// sees the freeze on that picture and the clock of the frames on a later one.
    #[test]
    fn a_freeze_that_both_clocks_see_is_told_once_with_its_length() {
        let freeze = Duration::from_secs(20);
        // The instant is one or two pictures old, as the renderer runs beside the program.
        for late in [1, 2] {
            let mut all = Interruptions::default();
            let mut heard = 0;
            let mut pass = |all: &mut Interruptions, calendar, age, elapsed| {
                heard += 1;
                let clocks = Clocks {
                    calendar: SystemTime::UNIX_EPOCH + calendar,
                    age,
                    elapsed,
                };
                all.follow(Some(heard), LineState::Up, clocks, false);
                all.latest().map(|latest| latest.length)
            };
            for picture in 1..10 {
                let calendar = FRAME * picture;
                assert_eq!(pass(&mut all, calendar, FRAME, FRAME), None);
            }
            // Frozen between the reading of the frame clock and this picture, and on the next
            // too if the instant is two pictures old.
            let woke = FRAME * 10 + freeze;
            for picture in 0..late {
                let age = freeze + FRAME * (picture + 1);
                let calendar = woke + FRAME * picture;
                assert_eq!(pass(&mut all, calendar, age, FRAME), None);
            }
            let calendar = woke + FRAME * late;
            let told = pass(&mut all, calendar, FRAME, freeze);
            let near = |it: Duration| it.abs_diff(freeze) <= FRAME * 3;
            assert!(told.is_some_and(near), "{told:?}");
            for picture in 1..10 {
                let calendar = calendar + FRAME * picture;
                assert_eq!(pass(&mut all, calendar, FRAME, FRAME), told);
            }
            // A second freeze soon after it adds to it.
            let calendar = calendar + FRAME * 10 + freeze;
            assert_eq!(pass(&mut all, calendar, freeze + FRAME, FRAME), told);
            let both = pass(&mut all, calendar + FRAME, FRAME, freeze);
            let near = |it: Duration| it.abs_diff(freeze * 2) <= FRAME * 6;
            assert!(both.is_some_and(near), "{both:?}");
        }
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
