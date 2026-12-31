//! A network in memory that joins two [`NetMatch`](client::net_match::NetMatch)es.
//!
//! # Responsibility
//! [`memory_links`] gives the two ends, each a [`Carrier`], and a [`Weather`] control that delays,
//! loses and cuts what passes between them.
//!
//! # Invariants
//! - Time is what the ends are told passed, and losses come from a seeded generator, so a failing
//!   run fails again. Both ends must be driven through equal times.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use client::net_match::Carrier;
use lockstep::Lockstep;

/// What the network does to datagrams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weather {
    /// Time under way, one way.
    pub delay: Duration,
    /// Datagrams lost, in a hundred.
    pub loss: u64,
    /// Whether nothing passes at all.
    pub cut: bool,
}

/// What both ends and the control share.
struct Wire {
    weather: Weather,
    random: u64,
    /// The time at the end that is furthest on.
    now: Duration,
    /// Datagrams under way to each end, with their time of arrival, in order.
    under_way: [VecDeque<(Duration, Vec<u8>)>; 2],
}

/// Changes the weather between two frames.
#[derive(Clone)]
pub struct WeatherControl(Arc<Mutex<Wire>>);

impl WeatherControl {
    pub fn set(&self, weather: Weather) {
        lock(&self.0).weather = weather;
    }

    /// The end of a client that is started again in place of the one at `end`. What was under way to
    /// that one is lost.
    pub fn end_again(&self, end: usize) -> MemoryLink {
        let mut wire = lock(&self.0);
        wire.under_way[end].clear();
        MemoryLink {
            wire: Arc::clone(&self.0),
            end,
            now: wire.now,
        }
    }
}

/// One end of the network.
pub struct MemoryLink {
    wire: Arc<Mutex<Wire>>,
    end: usize,
    now: Duration,
}

/// Joins two ends under `weather`.
pub fn memory_links(weather: Weather, seed: u64) -> ([MemoryLink; 2], WeatherControl) {
    let wire = Arc::new(Mutex::new(Wire {
        weather,
        random: seed | 1,
        now: Duration::ZERO,
        under_way: Default::default(),
    }));
    let ends = [0, 1].map(|end| MemoryLink {
        wire: Arc::clone(&wire),
        end,
        now: Duration::ZERO,
    });
    (ends, WeatherControl(wire))
}

fn lock(wire: &Mutex<Wire>) -> MutexGuard<'_, Wire> {
    wire.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Wire {
    /// Whether the next datagram is lost (a xorshift generator).
    fn loses(&mut self) -> bool {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.weather.cut || self.random % 100 < self.weather.loss
    }
}

impl Carrier for MemoryLink {
    fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        self.now += elapsed;
        let mut wire = lock(&self.wire);
        wire.now = wire.now.max(self.now);
        let arriving = &mut wire.under_way[self.end];
        while arriving.front().is_some_and(|(at, _)| *at <= self.now) {
            if let Some((_, datagram)) = arriving.pop_front() {
                session.receive(std::net::Ipv4Addr::LOCALHOST.into(), &datagram);
            }
        }
        session.advance(elapsed);
        Ok(())
    }

    fn send(&mut self, session: &mut Lockstep) -> io::Result<()> {
        let mut wire = lock(&self.wire);
        while let Some(datagram) = session.outgoing() {
            if !wire.loses() {
                let arrival = self.now + wire.weather.delay;
                wire.under_way[1 - self.end].push_back((arrival, datagram));
            }
        }
        Ok(())
    }
}
