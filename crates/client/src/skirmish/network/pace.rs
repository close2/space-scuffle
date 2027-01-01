//! How long a player who comes back into a match still needs to catch up with it.
//!
//! # Responsibility
//! Owns [`CatchUpPace`], which watches how many ticks of the past have run again, and [`TimeLeft`],
//! what both players read of it. Each side works it out for itself from what it sees: the one who
//! comes back from its own ticks, the one who waits from those it is told of.
//!
//! # The estimate
//! A tick costs about as much as there are units. How many there are at which minute hardly differs from
//! match to match: few at first, more with the square of the time, and from about the sixteenth minute the
//! armies are as large as they get ([`cost_until`]). So the cost of a past is known up to the speed of the
//! computer, and that is measured: by the time the ticks so far took.
//!
//! The shape is that of nine long matches between armies, taken on 2026-12-31: at 230 comebacks into them,
//! at any minute and on faster and slower computers, what is said is never less than two thirds of the truth
//! and at most three times as much. How fast the cost grows cannot be measured in time: the first minutes of a
//! match with armies cost as much as those of one in which nobody builds. The latter is told too long at first
//! if it was a long one; the number then goes down fast.

use std::time::Duration;

use sim_types::{Tick, TICKS_PER_SECOND};

/// The ticks before the pace is measured: a returning game runs only a few at a time at first.
const WARM_UP: Tick = Tick(500);

/// How long the pace is measured before anything is said.
const FIRST_WORD: Duration = Duration::from_secs(10);

/// How long no tick may be heard of before nothing is said: the end is then nobody's guess.
const STANDS_STILL: Duration = Duration::from_secs(5);

/// The minute of a match from which its armies grow no more.
const GROWN: f64 = 16.0;

/// How many times as much as the rest of a tick those armies cost.
const ARMIES: f64 = 11.0;

/// How much longer than what is shown it takes before a greater number replaces it, in seconds.
const LONGER: u64 = 90;

/// How long it still takes, in whole minutes; zero is less than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeLeft(u64);

impl TimeLeft {
    /// `seconds` in minutes, rounded up: to wait longer than one was told is worse than to wait less.
    const fn of_seconds(seconds: u64) -> Self {
        Self(if seconds < 60 {
            0
        } else {
            seconds.div_ceil(60)
        })
    }

    /// What a player reads.
    #[must_use]
    pub fn words(self) -> String {
        match self.0 {
            0 => "Less than a minute left.".into(),
            1 => "About a minute left.".into(),
            minutes => format!("About {minutes} minutes left."),
        }
    }
}

/// The pace of one comeback (module docs).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CatchUpPace {
    /// The ticks run when the measuring began, after [`WARM_UP`], and those run now.
    run: Option<(Tick, Tick)>,
    /// The time those between the two took, without what it stood still.
    took: Duration,
    /// The time since the last of them.
    still: Duration,
    /// What is shown, unless it stands still.
    shown: Option<TimeLeft>,
}

impl CatchUpPace {
    /// Takes in that `progress`, the ticks run and all of them, is what is known `since` the last
    /// call. `None` if nobody catches up.
    pub(super) fn follow(&mut self, progress: Option<(Tick, Tick)>, since: Duration) {
        let Some((done, of)) = progress else {
            *self = Self::default();
            return;
        };
        let Some((first, last)) = self.run.filter(|(_, last)| *last <= done) else {
            *self = Self {
                run: (done >= WARM_UP).then_some((done, done)),
                ..Self::default()
            };
            return;
        };
        self.still += since;
        if done > last {
            self.run = Some((first, done));
            self.took += self.still.min(STANDS_STILL);
            self.still = Duration::ZERO;
        }
        if self.took < FIRST_WORD {
            return;
        }
        let left = self
            .seconds_left(first, done, of)
            .saturating_sub(self.still.as_secs());
        let new = TimeLeft::of_seconds(left);
        // A number that has gone down stays there unless it was clearly wrong.
        if self
            .shown
            .is_none_or(|shown| new.0 < shown.0 || left >= shown.0 * 60 + LONGER)
        {
            self.shown = Some(new);
        }
    }

    /// The seconds from tick `done` to `of`, by those it took from `first` to `done`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds that is not negative"
    )]
    fn seconds_left(&self, first: Tick, done: Tick, of: Tick) -> u64 {
        let behind = (cost_until(done) - cost_until(first)).max(f64::EPSILON);
        let ahead = (cost_until(of) - cost_until(done)).max(0.0);
        (self.took.as_secs_f64() * ahead / behind) as u64
    }

    /// How long it still takes, if that can be told.
    pub(super) fn left(&self) -> Option<TimeLeft> {
        self.shown.filter(|_| self.still < STANDS_STILL)
    }
}

/// What the ticks of a match up to `tick` cost to run, where a minute without armies costs one (module docs).
fn cost_until(tick: Tick) -> f64 {
    let minutes = f64::from(tick.0) / (60.0 * f64::from(TICKS_PER_SECOND));
    let growing = minutes.min(GROWN);
    let armies = growing.powi(3) / (3.0 * GROWN * GROWN) + (minutes - growing);
    minutes + ARMIES * armies
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds and thousandths of the past run by then, read off the bar in the film of a comeback at
    /// 16:07 (2026-12-29).
    const AT_16_07: [(u64, u32); 19] = [
        (0, 0),
        (3, 127),
        (7, 232),
        (11, 305),
        (19, 405),
        (27, 480),
        (35, 534),
        (43, 580),
        (51, 611),
        (59, 643),
        (67, 675),
        (75, 702),
        (83, 725),
        (91, 782),
        (99, 836),
        (107, 880),
        (115, 911),
        (127, 945),
        (138, 1000),
    ];

    /// The same of one at 13:40.
    const AT_13_40: [(u64, u32); 12] = [
        (0, 0),
        (3, 243),
        (7, 393),
        (11, 480),
        (15, 555),
        (23, 666),
        (31, 743),
        (39, 807),
        (47, 843),
        (51, 882),
        (55, 941),
        (60, 1000),
    ];

    /// What is read each tenth of a second of the comeback of `film` into a match of `of` ticks, of which
    /// the other side hears `every` so many tenths.
    fn read(film: &[(u64, u32)], of: u32, every: u64) -> Vec<Option<TimeLeft>> {
        let mut pace = CatchUpPace::default();
        let mut heard = Tick(0);
        let mut all = Vec::new();
        for pair in film.windows(2) {
            let ((from, low), (to, high)) = (pair[0], pair[1]);
            let tenths = (to - from) * 10;
            for tenth in 0..tenths {
                if (from * 10 + tenth) % every == 0 {
                    let run = u64::from(high - low) * tenth / tenths + u64::from(low);
                    heard = Tick(u32::try_from(run * u64::from(of) / 1000).unwrap_or(of));
                }
                pace.follow(Some((heard, Tick(of))), Duration::from_millis(100));
                all.push(pace.left());
            }
        }
        all
    }

    /// The same of one at 20:01, a computer without a graphics card (2026-12-31, as those below).
    const AT_20: [(u64, u32); 14] = [
        (0, 0),
        (7, 34),
        (10, 136),
        (12, 272),
        (14, 350),
        (17, 352),
        (19, 386),
        (27, 461),
        (32, 480),
        (38, 547),
        (43, 547),
        (49, 595),
        (84, 734),
        (168, 1000),
    ];

    /// At 24:01.
    const AT_24: [(u64, u32); 14] = [
        (0, 0),
        (1, 6),
        (2, 40),
        (3, 57),
        (5, 128),
        (8, 200),
        (15, 308),
        (24, 413),
        (35, 495),
        (50, 577),
        (82, 708),
        (139, 919),
        (156, 961),
        (162, 1000),
    ];

    /// At 37:01.
    const AT_37: [(u64, u32); 14] = [
        (0, 0),
        (1, 4),
        (2, 23),
        (4, 84),
        (6, 135),
        (10, 197),
        (17, 265),
        (23, 299),
        (137, 679),
        (157, 739),
        (203, 894),
        (214, 923),
        (224, 978),
        (230, 1000),
    ];

    /// At 37:00 of a match whose armies grew slowly, from its record.
    const SLOW_AT_37: [(u64, u32); 13] = [
        (0, 0),
        (1, 54),
        (2, 121),
        (5, 231),
        (10, 321),
        (15, 386),
        (38, 573),
        (56, 640),
        (62, 692),
        (86, 836),
        (96, 865),
        (103, 917),
        (107, 1000),
    ];

    /// One of 3:17 in which nobody built anything, on a computer that was slowed down.
    const IDLE: [(u64, u32); 5] = [(0, 0), (23, 80), (63, 340), (112, 670), (154, 1000)];

    /// On both sides of each comeback something is said within twenty seconds, and from then on as long
    /// as it goes on; the number only goes down; it is never too short by more than a third, nor much too long.
    #[test]
    fn a_player_is_never_told_much_less_than_the_way_back_takes() {
        for (film, of) in [
            (&AT_13_40[..], 20_500),
            (&AT_16_07[..], 24_175),
            (&AT_20[..], 30_033),
            (&AT_24[..], 36_021),
            (&AT_37[..], 55_534),
            (&SLOW_AT_37[..], 55_500),
        ] {
            for every in [1, 10] {
                let all = read(film, of, every);
                assert!(all[..60].iter().all(Option::is_none), "too early");
                let told: Vec<TimeLeft> = all[200..].iter().flatten().copied().collect();
                // At 20:01 it stood still for over five seconds.
                assert!(told.len() + 10 >= all.len() - 200, "told all the time");
                assert!(told.is_sorted_by_key(|left| std::cmp::Reverse(left.0)));
                for (index, left) in all.iter().enumerate() {
                    let truth = (all.len() - index) as u64 / 10;
                    let Some(said) = left.map(|left| left.0.max(1) * 60) else {
                        continue;
                    };
                    assert!(said * 3 >= truth * 2, "{of}: {said} s for {truth} s");
                    assert!(said <= truth * 2 + 60, "{of}: {said} s for {truth} s");
                }
                assert_eq!(told.last(), Some(&TimeLeft(0)));
            }
        }
    }

    #[test]
    fn a_past_in_which_nobody_built_is_not_told_much_too_long() {
        for film in [&IDLE[..], &[(0, 0), (154, 1000)]] {
            for every in [1, 10] {
                let all = read(film, 4_925, every);
                for (index, left) in all.iter().enumerate().skip(400) {
                    let truth = (all.len() - index) as u64 / 10;
                    let said = left.map_or(u64::MAX, |left| left.0 * 60);
                    assert!(said.abs_diff(truth) <= 90, "{said} s for {truth} s");
                }
            }
        }
    }

    #[test]
    fn nothing_is_told_of_a_past_that_stands_still_and_the_pause_does_not_count() {
        let of = Tick(20_000);
        let second = Duration::from_secs(1);
        let mut pace = CatchUpPace::default();
        // Twenty seconds in which the world is built are no part of it.
        for _ in 0..20 {
            pace.follow(Some((Tick(0), of)), second);
        }
        for step in 1..=11 {
            pace.follow(Some((Tick(step * 1_000), of)), second);
        }
        let told = pace.left();
        assert!(told.is_some());
        for _ in 0..4 {
            pace.follow(Some((Tick(11_000), of)), second);
        }
        assert_eq!(pace.left(), told);
        for _ in 0..600 {
            pace.follow(Some((Tick(11_000), of)), second);
        }
        assert_eq!(pace.left(), None);
        pace.follow(Some((Tick(11_100), of)), second);
        assert_eq!(pace.left(), told);
        // Another comeback begins anew.
        pace.follow(None, second);
        pace.follow(Some((Tick(11_100), of)), second);
        assert_eq!(pace.left(), None);
    }

    #[test]
    fn a_number_that_was_clearly_too_small_is_put_right() {
        let of = Tick(100_000);
        let second = Duration::from_secs(1);
        let mut pace = CatchUpPace::default();
        pace.follow(Some((Tick(0), of)), second);
        for step in 1..=11 {
            pace.follow(Some((Tick(step * 5_000), of)), second);
        }
        assert_eq!(pace.left(), Some(TimeLeft(0)));
        let mut told = Vec::new();
        for step in 1..=400 {
            pace.follow(Some((Tick(55_000 + step * 50), of)), second);
            told.extend(pace.left());
        }
        told.dedup();
        // From one second for 5,000 ticks to one for 50.
        assert_eq!(told, [TimeLeft(0), TimeLeft(2)]);
    }

    #[test]
    fn the_words_are_coarse() {
        for (seconds, words) in [
            (0, "Less than a minute left."),
            (59, "Less than a minute left."),
            (60, "About a minute left."),
            (61, "About 2 minutes left."),
            (120, "About 2 minutes left."),
            (400, "About 7 minutes left."),
        ] {
            assert_eq!(TimeLeft::of_seconds(seconds).words(), words);
        }
    }
}
