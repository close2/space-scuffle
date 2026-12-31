//! Tests of the watch over the audio device, on a made-up computer and counted time.

#![allow(clippy::unwrap_used)]

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{sync_channel, SyncSender};

use super::super::clip::Clip;
use super::super::mixer::Command;
use super::*;

const fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A computer whose devices and whose game are functions of the time that has been counted.
struct Fake {
    start: Instant,
    clock: Cell<Duration>,
    /// Whether there is an output.
    there: There,
    /// Whether a stream stops as soon as it is opened.
    flaps: bool,
    /// The default device's name.
    name: fn(Duration) -> &'static str,
    /// The list of sound cards, on a computer that has one.
    cards: fn(Duration) -> Option<&'static str>,
    /// Kept until the game ends.
    game: RefCell<Option<SyncSender<Command>>>,
    ends: Duration,
    /// When an output was asked for.
    attempts: RefCell<Vec<Duration>>,
    /// When a stream was opened.
    opened: RefCell<Vec<Duration>>,
    log: RefCell<Vec<(Duration, &'static str)>>,
}

impl Fake {
    /// Runs the watch of this computer until the game ends at `ends`.
    fn run(mut self, ends: u64) -> Self {
        let (send, receive) = sync_channel(4);
        self.game = RefCell::new(Some(send));
        self.ends = secs(ends);
        watch(&Arc::new(Mutex::new(Mixer::new(receive, 2))), &self);
        self
    }

    fn pass(&self, time: Duration) {
        self.clock.set(self.clock.get() + time);
        if self.clock.get() >= self.ends {
            self.game.borrow_mut().take();
        }
        assert!(
            self.clock.get() < self.ends + secs(600),
            "the watch goes on"
        );
    }

    fn has_output(&self) -> bool {
        self.clock.get() < self.ends && (self.there)(self.clock.get())
    }

    fn news(&self) -> Vec<&'static str> {
        self.log.borrow().iter().map(|&(_, news)| news).collect()
    }
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            clock: Cell::new(Duration::ZERO),
            there: |_| true,
            flaps: false,
            name: |_| "speakers",
            cards: |_| None,
            game: RefCell::new(None),
            ends: Duration::ZERO,
            attempts: RefCell::new(Vec::new()),
            opened: RefCell::new(Vec::new()),
            log: RefCell::new(Vec::new()),
        }
    }
}

impl System for Fake {
    type Stream = ();

    fn open(
        &self,
        _: &Arc<Mutex<Mixer>>,
        _: Sender<cpal::StreamError>,
    ) -> Result<((), Option<String>), DeviceError> {
        self.attempts.borrow_mut().push(self.clock.get());
        if !self.has_output() {
            return Err(DeviceError::None);
        }
        self.opened.borrow_mut().push(self.clock.get());
        Ok(((), self.default_name()))
    }

    fn default_name(&self) -> Option<String> {
        Some((self.name)(self.clock.get()).to_owned())
    }

    fn cards(&self) -> Option<String> {
        (self.cards)(self.clock.get()).map(str::to_owned)
    }

    fn listen(
        &self,
        _: &Receiver<cpal::StreamError>,
        longest: Duration,
    ) -> Option<cpal::StreamError> {
        self.pass(longest);
        (self.flaps || !self.has_output()).then_some(cpal::StreamError::DeviceNotAvailable)
    }

    fn pause(&self, time: Duration) {
        self.pass(time);
    }

    fn now(&self) -> Instant {
        self.start + self.clock.get()
    }

    fn tell(&self, news: News<'_>) {
        let news = match news {
            News::Playing => "playing",
            News::Lost(_) => "lost",
            News::Back => "back",
        };
        self.log.borrow_mut().push((self.clock.get(), news));
    }
}

/// Whether there is an output at a moment.
type There = fn(Duration) -> bool;

#[test]
fn a_device_that_was_away_is_played_on_again_however_long_it_was() {
    let cases: [(There, u64); 3] = [
        (|now| !(secs(100)..secs(138)).contains(&now), 138),
        (|now| !(secs(100)..secs(190)).contains(&now), 190),
        (|now| !(secs(100)..secs(700)).contains(&now), 700),
    ];
    for (there, back) in cases {
        let fake = Fake {
            there,
            ..Fake::default()
        }
        .run(1_000);
        let again = fake.opened.borrow()[1];
        assert!(again >= secs(back), "{again:?}");
        assert!(again <= secs(back) + STEADY, "{again:?} after {back} s");
        assert_eq!(fake.opened.borrow().len(), 2);
        // The last loss is the end of the game, which this computer takes its output away for.
        assert_eq!(fake.news(), ["playing", "lost", "back", "lost"]);
    }
}

#[test]
fn a_computer_without_an_output_gets_sound_when_it_has_one() {
    let fake = Fake {
        there: |now| now >= secs(300),
        ..Fake::default()
    }
    .run(1_000);
    let opened = fake.opened.borrow()[0];
    assert!((secs(300)..=secs(330)).contains(&opened), "{opened:?}");
    assert_eq!(fake.news(), ["lost", "back", "lost"]);
    assert_eq!(fake.log.borrow()[0].0, Duration::ZERO);
}

#[test]
fn attempts_go_on_and_say_nothing_until_the_game_ends_during_a_wait() {
    let fake = Fake {
        there: |_| false,
        ..Fake::default()
    }
    .run(620);
    // Five soon ones after the first, then one every half minute.
    assert_eq!(fake.attempts.borrow().len(), 6 + (620 - 45) / 30);
    assert_eq!(fake.news(), ["lost"]);
    // It did not sleep the wait out.
    assert!(fake.clock.get() < secs(621), "{:?}", fake.clock.get());
}

#[test]
fn where_attempts_are_loud_they_wait_for_another_list_of_cards() {
    let silent = Fake {
        there: |_| false,
        cards: |_| Some("none"),
        ..Fake::default()
    }
    .run(1_300);
    let attempts = silent.attempts.borrow();
    assert_eq!(attempts.len(), 6 + 4, "every five minutes: {attempts:?}");

    let plugged = Fake {
        there: |now| now >= secs(100),
        cards: |now| Some(if now < secs(100) { "none" } else { "a card" }),
        ..Fake::default()
    }
    .run(200);
    let opened = plugged.opened.borrow()[0];
    assert!(opened <= secs(130), "{opened:?}");
}

#[test]
fn another_default_device_is_opened_without_a_word() {
    let fake = Fake {
        name: |now| {
            if now < secs(30) {
                "speakers"
            } else {
                "headphones"
            }
        },
        ..Fake::default()
    }
    .run(100);
    assert_eq!(fake.opened.borrow().len(), 2);
    let moved = fake.opened.borrow()[1];
    assert!(moved <= secs(30) + LOOK, "{moved:?}");
    // The first device, and the loss at the end of the game.
    assert_eq!(fake.news(), ["playing", "lost"]);
}

#[test]
fn a_device_that_never_holds_is_told_of_once() {
    let fake = Fake {
        flaps: true,
        ..Fake::default()
    }
    .run(600);
    assert!(fake.opened.borrow().len() > 5);
    assert_eq!(fake.news(), ["playing", "lost", "back"]);
}

#[test]
fn what_was_asked_for_while_the_device_opened_is_not_played() {
    let (send, receive) = sync_channel(2);
    let mut mixer = Mixer::new(receive, 2);
    let start = |voice| Command::Start {
        voice,
        clip: Arc::new(Clip::new(vec![16_384; 4], 1, 1_000).unwrap()),
        ears: [1.0, 0.0],
        pitch: 1.0,
        looped: false,
    };
    let mut begun = false;
    let mut heard = |mixer: &mut Mixer| {
        let mut data = [0_i16; 2];
        begin(&mut begun, mixer);
        fill(&mut data, 2, 1_000, mixer);
        data[0]
    };
    send.send(start(1)).unwrap();
    assert_eq!(heard(&mut mixer), 0);
    send.send(start(2)).unwrap();
    assert_eq!(heard(&mut mixer), 16_384);
}

#[test]
fn every_layout_of_loudspeakers_gets_its_frames() {
    let filled = |channels: usize| {
        let (send, receive) = sync_channel(1);
        let mut mixer = Mixer::new(receive, 2);
        send.send(Command::Start {
            voice: 1,
            clip: Arc::new(Clip::new(vec![16_384; 2], 1, 1_000).unwrap()),
            ears: [1.0, 0.0],
            pitch: 1.0,
            looped: false,
        })
        .unwrap();
        let mut data = vec![7_i16; channels * 2];
        fill(&mut data, channels, 1_000, &mut mixer);
        data
    };
    assert_eq!(filled(1), [8_192, 8_192]);
    assert_eq!(filled(2), [16_384, 0, 16_384, 0]);
    assert_eq!(filled(4), [16_384, 0, 0, 0, 16_384, 0, 0, 0]);
}
