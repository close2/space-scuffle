//! How the input delay follows the network, measured over simulated minutes.
//!
//! # Responsibility
//! Runs matches without worlds over steady lines, outages and slow frames, and holds the delay of
//! both sides, second by second, against what a player should feel: little of it, the same on
//! both sides, and no longer than the line's trouble lasts.

#[path = "support/network.rs"]
mod network;

use lockstep::{Lockstep, Step, Wait};
use network::{guest_config, host_config, offered, AnyError, Pair, TestResult, Weather};
use std::time::Duration;

/// One match and what its two sides went through.
struct Course {
    pair: Pair,
    /// The delays of both sides at the end of every second, in ticks.
    delays: Vec<[u32; 2]>,
    /// Times a side had to wait for the other's turn.
    stops: u32,
    waiting: [bool; 2],
    longest: Duration,
}

impl Course {
    fn new(weather: Weather, seed: u64) -> Result<Self, AnyError> {
        let mut pair = Pair::new(host_config(["a", "b"], seed)?, guest_config("b")?, weather)?;
        // The course begins with the match, which takes a few journeys to agree on.
        while !pair.sides.iter().all(|side| offered(side).is_some()) {
            pair.run(Duration::from_millis(100), |_, _| Ok(()))?;
        }
        Ok(Self {
            pair,
            delays: Vec::new(),
            stops: 0,
            waiting: [false; 2],
            longest: Duration::ZERO,
        })
    }

    fn run(&mut self, seconds: u32) -> TestResult {
        for _ in 0..seconds {
            let (stops, waiting) = (&mut self.stops, &mut self.waiting);
            let longest = &mut self.longest;
            self.pair.run(Duration::from_secs(1), |side, session| {
                if offered(session).is_some() {
                    session.begin(0)?;
                }
                loop {
                    match session.next_tick() {
                        Step::Run(_) => session.finish_tick(0)?,
                        Step::Wait(Wait::Peer(waited)) => {
                            *stops += u32::from(!waiting[side]);
                            waiting[side] = true;
                            *longest = waited.max(*longest);
                            return Ok(());
                        }
                        Step::Wait(_) => break,
                    }
                }
                waiting[side] = false;
                Ok(())
            })?;
            let delays = self.pair.sides.each_ref().map(Lockstep::input_delay);
            let [Some(host), Some(guest)] = delays else {
                return Err(format!("no match after {} s", self.delays.len()).into());
            };
            self.delays.push([host, guest]);
        }
        Ok(())
    }

    /// Forgets the stops so far.
    fn count_anew(&mut self) {
        (self.stops, self.longest) = (0, Duration::ZERO);
    }

    fn cut(&mut self, seconds: u32) -> TestResult {
        self.pair.network.weather.cut = true;
        self.run(seconds)?;
        self.pair.network.weather.cut = false;
        Ok(())
    }

    /// Lets the host take `milliseconds` for each frame until one has been drawn.
    fn hitch(&mut self, milliseconds: u64) -> TestResult {
        let usual = std::mem::replace(&mut self.pair.frame[0], milliseconds);
        self.run(u32::try_from(milliseconds.div_ceil(1_000))?)?;
        self.pair.frame[0] = usual;
        Ok(())
    }
}

/// `delay` ms one way with 20 ms jitter and `loss` percent lost.
const fn line(delay: u64, loss: u32) -> Weather {
    Weather {
        delay,
        jitter: 20,
        loss,
        ..Weather::CLEAR
    }
}

/// Asserts that from second `from` on neither side's delay is more than a tick above `usual`, and
/// that the two are at most a tick apart.
fn assert_settled(course: &Course, from: usize, usual: u32, what: &str) {
    for (second, delays) in course.delays.iter().enumerate().skip(from) {
        let [host, guest] = *delays;
        assert!(
            host.max(guest) <= usual + 1 && host.abs_diff(guest) <= 1,
            "{what}: {host} and {guest} ticks after {second} s, usually {usual}"
        );
    }
}

const LINES: [Weather; 4] = [line(10, 0), line(40, 1), line(80, 2), line(150, 3)];

#[test]
fn after_an_outage_the_delay_is_soon_what_it_was() -> TestResult {
    for weather in LINES {
        for (seed, outage) in [(1, 1), (2, 3), (3, 10), (4, 25)] {
            let mut course = Course::new(weather, seed)?;
            course.run(60)?;
            let [host, guest] = course.delays[59];
            course.cut(outage)?;
            let back = course.delays.len();
            course.run(60)?;
            let what = format!("{outage} s cut of {weather:?}");
            assert_settled(&course, back + 15, host.max(guest), &what);
        }
    }
    Ok(())
}

#[test]
fn a_side_that_stutters_at_the_start_is_not_slower_for_long() -> TestResult {
    for weather in LINES {
        for (seed, frame) in [(1, 500), (2, 1_500), (3, 3_000)] {
            let mut smooth = Course::new(weather, seed)?;
            smooth.run(60)?;
            let [host, guest] = smooth.delays[59];
            let mut course = Course::new(weather, seed)?;
            course.run(2)?;
            for _ in 0..3 {
                course.hitch(frame)?;
            }
            let back = course.delays.len();
            course.run(15)?;
            course.count_anew();
            course.run(60)?;
            let what = format!("frames of {frame} ms and {weather:?}");
            assert_settled(&course, back + 15, host.max(guest), &what);
            assert!(course.stops <= 3, "{what}: {} stops", course.stops);
        }
    }
    Ok(())
}

#[test]
fn a_steady_line_hardly_ever_stops_a_match_and_costs_little_delay() -> TestResult {
    // Most ticks of delay: the way in ticks, the frames of both sides and a tick in hand.
    for (weather, most) in LINES.into_iter().zip([4, 5, 6, 8]) {
        for seed in 0..4 {
            let mut course = Course::new(weather, seed)?;
            course.run(15)?;
            course.count_anew();
            course.run(120)?;
            assert_settled(&course, 15, most - 1, &format!("{weather:?}"));
            assert!(course.stops <= 2, "{weather:?}: {} stops", course.stops);
        }
    }
    Ok(())
}
