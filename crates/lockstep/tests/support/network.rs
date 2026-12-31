//! Two sessions joined by a simulated network, in simulated time.
//!
//! # Responsibility
//! [`Network`] delays, drops, doubles, reorders and damages datagrams by a seeded generator, and
//! [`Pair`] drives two [`Lockstep`]s through it, frame by frame, as two clients would.
//!
//! # How it fits
//! Shared by the crate's integration tests through `#[path]`; each uses a part of it, hence the
//! allowance for dead code. What a side does with its ticks is the test's: a real world in
//! `match_tests.rs`, a counter in `session_tests.rs`.
//!
//! # Invariants
//! - Nothing here reads a clock, so a failing run fails again.

#![allow(dead_code)]

use lockstep::{
    GuestConfig, HostConfig, Identity, Label, Lockstep, MatchSetup, Phase, RulesDigest, Seat, Slug,
    Step, Turn,
};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_types::PlayerSlot;
use std::error::Error;
use std::net::IpAddr;
use std::time::Duration;

pub type AnyError = Box<dyn Error + Send + Sync>;
pub type TestResult = Result<(), AnyError>;

/// Length of one simulated step.
const STEP: Duration = Duration::from_millis(5);

/// What the network does to datagrams.
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    /// Shortest time under way, in milliseconds.
    pub delay: u64,
    /// Most time added to it at random. More than the time between two datagrams reorders them.
    pub jitter: u64,
    /// Datagrams lost, doubled and damaged, in a hundred each.
    pub loss: u32,
    pub doubled: u32,
    pub damaged: u32,
    /// Whether nothing passes at all.
    pub cut: bool,
    /// The longest datagram that passes, in bytes.
    pub longest: usize,
}

impl Weather {
    pub const CLEAR: Self = Self {
        delay: 0,
        jitter: 0,
        loss: 0,
        doubled: 0,
        damaged: 0,
        cut: false,
        longest: usize::MAX,
    };

    /// A poor connection: 80 to 140 ms each way, one datagram in ten lost.
    pub const ROUGH: Self = Self {
        delay: 80,
        jitter: 60,
        loss: 10,
        doubled: 5,
        damaged: 2,
        cut: false,
        longest: usize::MAX,
    };
}

/// Where datagrams come from and go to.
pub type Address = u32;

/// The machine at `address`: the last two digits. The rest is its port.
pub fn machine(address: Address) -> IpAddr {
    [10, 0, 0, u8::try_from(address % 100).unwrap_or(0)].into()
}

pub struct Network {
    pub weather: Weather,
    rng: ChaCha8Rng,
    /// Datagrams under way: when they arrive, from which address, at which, and their bytes.
    under_way: Vec<(u64, Address, Address, Vec<u8>)>,
    /// Bytes and datagrams sent by both sides.
    pub sent: (usize, usize),
    /// Every datagram given out, while somebody wants to know: from where, to where, and its bytes.
    pub log: Option<Vec<(Address, Address, Vec<u8>)>>,
}

impl Network {
    pub fn new(weather: Weather, seed: u64) -> Self {
        Self {
            weather,
            rng: ChaCha8Rng::seed_from_u64(seed),
            under_way: Vec::new(),
            sent: (0, 0),
            log: None,
        }
    }

    pub fn send(&mut self, now: u64, from: Address, to: Address, datagram: &[u8]) {
        self.sent.0 += datagram.len();
        self.sent.1 += 1;
        if let Some(log) = &mut self.log {
            log.push((from, to, datagram.to_vec()));
        }
        let weather = self.weather;
        let copies = 1 + u32::from(self.rng.gen_range::<u32, _>(0..100) < weather.doubled);
        for _ in 0..copies {
            let is_barred = weather.cut || datagram.len() > weather.longest;
            if is_barred || self.rng.gen_range::<u32, _>(0..100) < weather.loss {
                continue;
            }
            let mut copy = datagram.to_vec();
            if self.rng.gen_range::<u32, _>(0..100) < weather.damaged {
                let index = self
                    .rng
                    .gen_range::<u32, _>(0..u32::try_from(copy.len()).unwrap_or(1));
                copy[index as usize] ^= 1 << self.rng.gen_range::<u32, _>(0..8);
            }
            let arrival = now + weather.delay + self.rng.gen_range::<u64, _>(0..=weather.jitter);
            self.under_way.push((arrival, from, to, copy));
        }
    }

    /// Takes what has arrived at `at` by `now`, with its senders.
    pub fn arrivals(&mut self, now: u64, at: Address) -> Vec<(Address, Vec<u8>)> {
        let (mut here, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.under_way)
            .into_iter()
            .partition(|(arrival, _, to, _)| *arrival <= now && *to == at);
        self.under_way = rest;
        here.sort_by_key(|(arrival, _, _, _)| *arrival);
        here.into_iter()
            .map(|(_, from, _, datagram)| (from, datagram))
            .collect()
    }
}

/// The host (0) and the guest (1).
pub struct Pair {
    pub sides: [Lockstep; 2],
    pub network: Network,
    /// Simulated milliseconds since the start.
    pub now: u64,
    /// Milliseconds between two frames of each side.
    pub frame: [u64; 2],
    /// Where each side is. What is under way to an address it has left is lost.
    pub address: [Address; 2],
    /// Where each side last heard the other, and so writes to, as `UdpLink` does.
    pub peer: [Address; 2],
    /// Sides whose machine sleeps: no frame runs and what arrives is lost. The first frame after
    /// it is as long as the sleep.
    pub asleep: [bool; 2],
    /// Whether the host's player says yes to whoever asks, at once.
    pub welcoming: bool,
    /// Time of each side's last frame.
    last: [u64; 2],
}

pub fn label(text: &str) -> Result<Label, AnyError> {
    Ok(Label::new(text)?)
}

pub fn slug(text: &str) -> Result<Slug, AnyError> {
    Ok(Slug::new(text)?)
}

pub fn identity() -> Result<Identity, AnyError> {
    Ok(Identity {
        build: label("test")?,
        rules: RulesDigest(1),
    })
}

pub fn host_config(loadouts: [&str; 2], seed: u64) -> Result<HostConfig, AnyError> {
    Ok(HostConfig {
        identity: identity()?,
        seat: Seat {
            slot: PlayerSlot::ALL[0],
            name: label("Ann")?,
            loadout: slug(loadouts[0])?,
        },
        guest_slot: PlayerSlot::ALL[1],
        guest_loadouts: vec![slug(loadouts[1])?],
        map: slug("showcase_canyon")?,
        map_digest: RulesDigest(2),
        seed,
    })
}

pub fn guest_config(loadout: &str) -> Result<GuestConfig, AnyError> {
    Ok(GuestConfig {
        identity: identity()?,
        name: label("Ben")?,
        loadout: slug(loadout)?,
    })
}

impl Pair {
    pub fn new(host: HostConfig, guest: GuestConfig, weather: Weather) -> Result<Self, AnyError> {
        let seed = host.seed;
        Ok(Self {
            sides: [Lockstep::host(host, 1_111)?, Lockstep::join(guest, 2_222)],
            network: Network::new(weather, seed),
            now: 0,
            // A 60 Hz and a 30 Hz client, as nearly as whole steps allow.
            frame: [15, 35],
            address: [0, 1],
            peer: [1, 0],
            asleep: [false; 2],
            welcoming: true,
            last: [0; 2],
        })
    }

    /// Lets `duration` pass. Each frame of a side, `frame` gets its number and its session after
    /// the arrivals and before the departures.
    pub fn run(
        &mut self,
        duration: Duration,
        mut frame: impl FnMut(usize, &mut Lockstep) -> TestResult,
    ) -> TestResult {
        let step = u64::try_from(STEP.as_millis())?;
        let end = self.now + u64::try_from(duration.as_millis())?;
        while self.now < end {
            self.now += step;
            for side in 0..2 {
                if !self.now.is_multiple_of(self.frame[side]) {
                    continue;
                }
                let arrivals = self.network.arrivals(self.now, self.address[side]);
                if self.asleep[side] {
                    continue;
                }
                for (from, datagram) in arrivals {
                    if from == self.peer[side] {
                        self.sides[side].receive(machine(from), &datagram);
                    } else if self.sides[side].receive_from_elsewhere(&datagram) {
                        self.peer[side] = from;
                    } else if let Some(answer) =
                        self.sides[side].answer_elsewhere(machine(from), &datagram)
                    {
                        self.network
                            .send(self.now, self.address[side], from, &answer);
                    }
                }
                let passed = self.now - self.last[side];
                self.last[side] = self.now;
                self.sides[side].advance(Duration::from_millis(passed));
                if self.welcoming {
                    welcome(&mut self.sides[side]);
                }
                frame(side, &mut self.sides[side])?;
                while let Some(datagram) = self.sides[side].outgoing() {
                    self.network
                        .send(self.now, self.address[side], self.peer[side], &datagram);
                }
            }
        }
        Ok(())
    }
}

/// Says yes to whoever asks to play with `session`.
pub fn welcome(session: &mut Lockstep) {
    if let Some(id) = session.question().map(|question| question.id) {
        session.answer(id, true);
    }
}

/// The match offered to a side that has not built its world yet.
pub fn offered(session: &Lockstep) -> Option<MatchSetup> {
    match session.phase() {
        Phase::Loading(setup) => Some(setup.clone()),
        _ => None,
    }
}

/// Every turn that is due, given to `play`, which returns the checksum after it.
pub fn play_due(
    session: &mut Lockstep,
    mut play: impl FnMut(&mut Lockstep, Turn) -> Result<u64, AnyError>,
) -> TestResult {
    while let Step::Run(turn) = session.next_tick() {
        let checksum = play(session, turn)?;
        // The session may have ended while the tick ran.
        if matches!(session.phase(), Phase::Playing(_)) {
            session.finish_tick(checksum)?;
        }
    }
    Ok(())
}
