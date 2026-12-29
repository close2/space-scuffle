//! How long a player who comes back into a match still needs to catch up with it.
//!
//! # Responsibility
//! Owns [`CatchUpPace`], which watches how many ticks of the past have run again, and [`TimeLeft`],
//! what both players read of it. Each side works it out for itself from what it sees: the one who
//! comes back from its own ticks, the one who waits from those it is told of.
//!
//! # The estimate
//! A tick costs about as much as there are units, and armies grow with the match, so the time a past
//! takes grows with a power of its length: the square of it in the matches filmed on 2026-12-29. Of a past
//! of 16:07 that took 138 s, the first half took 31 s. After eleven seconds a guess in proportion to the
//! ticks says 25 s, this one 1:47, and 2:07 were left. It stays within a third of the truth until the last
//! minute.
//!
//! In a match in which little was built every minute costs the same, and the square says five times too much.
//! So the power is measured: by how much longer the past so far took than its first half. Its growth has
//! only begun then, so it is taken to go on ([`GROWTH`]), up to the square.

use std::time::Duration;

use sim_types::Tick;

/// How long nothing is said: until then a start that is slower or faster than the rest misleads.
const FIRST_WORD: Duration = Duration::from_secs(6);

/// The part of the past, as one in so many ticks, before which nothing is said for the same reason.
const FIRST_PART: u32 = 10;

/// How long no tick may be heard of before nothing is said: the end is then nobody's guess.
const STANDS_STILL: Duration = Duration::from_secs(5);

/// The parts of the past for whose ends the time is kept.
const PARTS: usize = 31;

/// How many times as far above proportion the cost of the whole past is taken to be as that of the
/// past so far: the first minutes of a match cost nearly the same, also of one that grows.
const GROWTH: f64 = 3.0;

/// How much longer than what is shown it takes before a greater number replaces it, in seconds.
const LONGER: u64 = 90;

/// How long it still takes, in whole minutes; zero is less than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeLeft(u64);

impl TimeLeft {
    /// `seconds` to the nearest minute.
    const fn of_seconds(seconds: u64) -> Self {
        Self(if seconds < 60 { 0 } else { (seconds + 30) / 60 })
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
    /// The ticks run when it was first heard of, and those run now.
    run: Option<(Tick, Tick)>,
    /// The time those between the two took, without what it stood still.
    took: Duration,
    /// What [`Self::took`] was at the end of each of the [`PARTS`], in seconds, as far as it has come.
    marks: [f64; PARTS + 1],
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
                run: Some((done, done)),
                ..Self::default()
            };
            return;
        };
        if last == first && done == last {
            // The world is still being built.
            return;
        }
        self.run = Some((first, done));
        self.still += since;
        if done > last {
            let before = self.took;
            self.took += self.still.min(STANDS_STILL);
            self.mark((last, done, of), before);
            self.still = Duration::ZERO;
        }
        if self.took < FIRST_WORD || done.0 < of.0 / FIRST_PART {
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

    /// Notes the time at the end of each part that ended between the ticks `last` and `done`, before which
    /// it had taken `before`.
    fn mark(&mut self, (last, done, of): (Tick, Tick, Tick), before: Duration) {
        let (low, high) = (part(last, of), part(done, of));
        let (from, to) = (before.as_secs_f64(), self.took.as_secs_f64());
        for (index, mark) in (0_u32..).zip(&mut self.marks) {
            let end = f64::from(index);
            if low < end && end <= high {
                *mark = from + (to - from) * (end - low) / (high - low);
            }
        }
    }

    /// The seconds from tick `done` to `of`, by those it took from `first` to `done`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number of seconds that is not negative"
    )]
    fn seconds_left(&self, first: Tick, done: Tick, of: Tick) -> u64 {
        let power = self.power(first, done, of);
        let share = |tick: Tick| (part(tick, of) / part(of, of)).powf(power);
        let behind = (share(done) - share(first)).max(f64::EPSILON);
        (self.took.as_secs_f64() * (1.0 - share(done)).max(0.0) / behind) as u64
    }

    /// The power of the length with which the time of the past grows (module docs).
    fn power(&self, first: Tick, done: Tick, of: Tick) -> f64 {
        const MOST: f64 = 2.0;
        if part(first, of) >= 1.0 {
            // Its beginning was not seen.
            return MOST;
        }
        let half = part(done, of) / 2.0;
        let mut ends = (0_u32..).map(f64::from).zip(&self.marks);
        let mut below = (0.0, 0.0);
        let above = ends.find_map(|(end, &mark)| {
            if end >= half {
                return Some((end, mark));
            }
            below = (end, mark);
            None
        });
        let Some((end, mark)) = above.filter(|(end, _)| *end > below.0) else {
            return MOST;
        };
        let halfway = below.1 + (mark - below.1) * (half - below.0) / (end - below.0);
        let seen = (self.took.as_secs_f64() / halfway.max(f64::EPSILON)).log2();
        (1.0 + GROWTH * (seen - 1.0)).clamp(1.0, MOST)
    }

    /// How long it still takes, if that can be told.
    pub(super) fn left(&self) -> Option<TimeLeft> {
        self.shown.filter(|_| self.still < STANDS_STILL)
    }
}

/// How many of the [`PARTS`] of `of` ticks have ended at `tick`, with the part of the next.
#[expect(clippy::cast_precision_loss, reason = "PARTS is a small number")]
fn part(tick: Tick, of: Tick) -> f64 {
    f64::from(tick.0) * PARTS as f64 / f64::from(of.0.max(1))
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

    /// Of each comeback that was filmed, on both sides: nothing at first, then a number near the truth
    /// that only goes down.
    #[test]
    fn a_past_whose_later_minutes_cost_more_is_told_nearly_right_and_never_jumps() {
        for (film, of, first) in [(&AT_16_07[..], 24_175, 2), (&AT_13_40[..], 20_500, 1)] {
            for every in [1, 10] {
                let all = read(film, of, every);
                assert!(all[..60].iter().all(Option::is_none), "too early");
                let told: Vec<TimeLeft> = all[75..].iter().flatten().copied().collect();
                assert_eq!(told.len(), all.len() - 75, "told all the time");
                assert!(told[0].0.abs_diff(first) <= 1, "{:?}", told[0]);
                assert!(told.is_sorted_by_key(|left| std::cmp::Reverse(left.0)));
                for (index, left) in told.iter().enumerate() {
                    let truth = (all.len() - 75 - index) as u64 / 10;
                    let said = left.0 * 60;
                    assert!(said.abs_diff(truth) <= 60, "{said} s for {truth} s");
                }
                assert_eq!(told.last(), Some(&TimeLeft(0)));
            }
        }
    }

    /// One of 3:17 in which nobody built anything, on a computer that was slowed down.
    const IDLE: [(u64, u32); 5] = [(0, 0), (23, 80), (63, 340), (112, 670), (154, 1000)];

    #[test]
    fn a_past_that_costs_the_same_all_along_is_not_taken_for_one_that_grows() {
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
        for step in 1..=10 {
            pace.follow(Some((Tick(step * 1_000), of)), second);
        }
        // Half of it at one pace in ten seconds leaves ten.
        assert_eq!(pace.left(), Some(TimeLeft(0)));
        for _ in 0..4 {
            pace.follow(Some((Tick(10_000), of)), second);
        }
        assert_eq!(pace.left(), Some(TimeLeft(0)));
        for _ in 0..600 {
            pace.follow(Some((Tick(10_000), of)), second);
        }
        assert_eq!(pace.left(), None);
        pace.follow(Some((Tick(10_100), of)), second);
        assert_eq!(pace.left(), Some(TimeLeft(0)));
        // Another comeback begins anew.
        pace.follow(None, second);
        pace.follow(Some((Tick(10_100), of)), second);
        assert_eq!(pace.left(), None);
    }

    #[test]
    fn a_number_that_was_clearly_too_small_is_put_right_in_large_steps() {
        let of = Tick(100_000);
        let second = Duration::from_secs(1);
        let mut pace = CatchUpPace::default();
        pace.follow(Some((Tick(0), of)), second);
        for step in 1..=10 {
            pace.follow(Some((Tick(step * 5_000), of)), second);
        }
        assert_eq!(pace.left(), Some(TimeLeft(0)));
        let mut told = Vec::new();
        for step in 1..=200 {
            pace.follow(Some((Tick(50_000 + step * 100), of)), second);
            told.extend(pace.left());
        }
        told.dedup();
        // From one second for 5,000 ticks to one for 100.
        assert_eq!(told, [TimeLeft(0), TimeLeft(2), TimeLeft(4)]);
    }

    #[test]
    fn the_words_are_coarse() {
        for (seconds, words) in [
            (0, "Less than a minute left."),
            (59, "Less than a minute left."),
            (60, "About a minute left."),
            (89, "About a minute left."),
            (90, "About 2 minutes left."),
            (400, "About 7 minutes left."),
        ] {
            assert_eq!(TimeLeft::of_seconds(seconds).words(), words);
        }
    }
}
