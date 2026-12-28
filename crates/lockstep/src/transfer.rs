//! A package of many datagrams, sent once over a network that loses some.
//!
//! # Responsibility
//! [`Shipment`] offers the parts of a package until all are confirmed, and [`Arrivals`] collects
//! them in any order. `rejoin` says what is in the package.
//!
//! # Why not the stream
//! `stream` repeats everything unconfirmed in every datagram and drops what follows a gap. That is
//! right for a few bytes that must not be late, and far too slow for a megabyte. Here each part is
//! confirmed on its own, and only a part that was lost is sent again.
//!
//! # Invariants
//! - At most [`BURST`] parts go out at a time and [`WINDOW`] are under way, so a line of 2 Mbit/s
//!   carries it beside the few bytes of a sign of life.
//! - The receiver keeps only bytes that have arrived, and at most
//!   [`MAX_PIECES`](crate::message::MAX_PIECES) parts. A claimed length reserves nothing.

use crate::message::{Coming, Piece, MAX_CHUNK, MAX_PIECES};
use sim_types::Tick;
use std::collections::BTreeMap;
use std::time::Duration;

/// Most parts sent at a time, which is once a tick or a little more often.
const BURST: usize = 8;

/// Parts that may be under way: the first missing one and those a [`Coming`] tells of.
const WINDOW: usize = 1 + u64::BITS as usize;

/// Time after which a part that is not confirmed is sent again: longer than a poor line's way there
/// and back.
const RESEND: Duration = Duration::from_millis(500);

/// A part under way.
#[derive(Clone, Copy, Debug, Default)]
struct Part {
    arrived: bool,
    /// When it was sent last.
    sent: Option<Duration>,
}

/// The sending side.
#[derive(Debug)]
pub(crate) struct Shipment {
    package: Vec<u8>,
    parts: Vec<Part>,
    /// The first part that is not confirmed.
    first: usize,
    /// Time since the start.
    clock: Duration,
    /// Ticks the receiver is to run again.
    of: Tick,
    /// Those it has run.
    done: Tick,
}

impl Shipment {
    /// Sends `package`, which holds the record of `of` ticks. `None` if it is empty or too long.
    pub(crate) fn new(package: Vec<u8>, of: Tick) -> Option<Self> {
        let count = package.len().div_ceil(MAX_CHUNK);
        (1..=MAX_PIECES).contains(&count).then(|| Self {
            package,
            parts: vec![Part::default(); count],
            first: 0,
            clock: Duration::ZERO,
            of,
            done: Tick(0),
        })
    }

    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.clock += elapsed;
    }

    /// Ticks run again and to be run, once the whole package has arrived.
    pub(crate) fn replay(&self) -> Option<(Tick, Tick)> {
        (self.first == self.parts.len()).then_some((self.done, self.of))
    }

    /// Takes the receiver's word. An old one changes nothing, nor does what cannot be true.
    pub(crate) fn confirm(&mut self, coming: Coming) {
        if coming.first > self.parts.len() {
            return;
        }
        self.first = self.first.max(coming.first);
        let behind = self.parts.iter_mut().skip(coming.first + 1);
        for (bit, part) in (0..u64::BITS).zip(behind) {
            part.arrived |= coming.later >> bit & 1 == 1;
        }
        self.done = self.done.max(Tick(coming.replayed)).min(self.of);
    }

    /// The parts to send now, perhaps none.
    pub(crate) fn due(&mut self) -> Vec<Piece> {
        let (clock, count) = (self.clock, self.parts.len());
        let is_due = |part: &Part| {
            !part.arrived
                && part
                    .sent
                    .is_none_or(|sent| clock.saturating_sub(sent) >= RESEND)
        };
        let window = self.parts.iter_mut().enumerate().skip(self.first);
        window
            .take(WINDOW)
            .filter(|(_, part)| is_due(part))
            .take(BURST)
            .map(|(index, part)| {
                part.sent = Some(clock);
                let start = index * MAX_CHUNK;
                let end = self.package.len().min(start + MAX_CHUNK);
                Piece {
                    count,
                    index,
                    bytes: self.package[start..end].to_vec(),
                }
            })
            .collect()
    }
}

/// The receiving side.
#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    /// Parts of the package, once one has arrived.
    count: Option<usize>,
    parts: BTreeMap<usize, Vec<u8>>,
    first: usize,
}

impl Arrivals {
    /// Takes a part and returns whether it is new. One of a package of another length is not.
    pub(crate) fn take(&mut self, piece: Piece) -> bool {
        if *self.count.get_or_insert(piece.count) != piece.count
            || self.parts.contains_key(&piece.index)
        {
            return false;
        }
        self.parts.insert(piece.index, piece.bytes);
        while self.parts.contains_key(&self.first) {
            self.first += 1;
        }
        true
    }

    /// The package, once it is whole.
    pub(crate) fn whole(&self) -> Option<Vec<u8>> {
        (self.count == Some(self.first)).then(|| self.parts.values().flatten().copied().collect())
    }

    /// Forgets the parts, but not that they have arrived.
    pub(crate) fn clear(&mut self) {
        self.parts.clear();
    }

    /// What to confirm, with the ticks `replayed` so far.
    pub(crate) fn coming(&self, replayed: Tick) -> Coming {
        let behind = self.parts.range(self.first + 1..self.first + WINDOW);
        Coming {
            first: self.first,
            later: behind.fold(0, |later, (index, _)| later | 1 << (index - self.first - 1)),
            replayed: replayed.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    /// Sends `package` over a line that takes 120 ms each way, loses one datagram in ten, doubles
    /// some and mixes their order. Returns what arrived and the milliseconds it took.
    fn carry(package: &[u8], seed: u64) -> Option<(Vec<u8>, u64)> {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut shipment = Shipment::new(package.to_vec(), Tick(9))?;
        let mut arrivals = Arrivals::default();
        let mut there: Vec<(u64, Piece)> = Vec::new();
        let mut back: Vec<(u64, Coming)> = Vec::new();
        for now in (0..120_000_u64).step_by(40) {
            let due = shipment.due();
            assert!(due.len() <= BURST);
            for piece in due {
                for _ in 0..rng.gen_range::<u32, _>(1..=2) {
                    if rng.gen_range::<u32, _>(0..100) >= 10 {
                        there.push((now + rng.gen_range::<u64, _>(80..160), piece.clone()));
                    }
                }
            }
            for (_, piece) in there.extract_if(.., |(at, _)| *at <= now) {
                arrivals.take(piece);
            }
            if let Some(whole) = arrivals.whole() {
                return Some((whole, now));
            }
            if rng.gen_range::<u32, _>(0..100) >= 10 {
                let arrival = now + rng.gen_range::<u64, _>(80..160);
                back.push((arrival, arrivals.coming(Tick(0))));
            }
            for (_, coming) in back.extract_if(.., |(at, _)| *at <= now) {
                shipment.confirm(coming);
            }
            shipment.advance(Duration::from_millis(40));
        }
        None
    }

    #[test]
    fn a_megabyte_arrives_whole_over_a_poor_line_in_seconds() {
        for (seed, length) in [(1, 1), (2, MAX_CHUNK), (3, 40_000), (4, 1 << 20)] {
            let package: Vec<u8> = (0..=250).cycle().take(length).collect();
            let arrived = carry(&package, seed);
            let time = arrived.as_ref().map(|(_, time)| *time);
            assert!(
                arrived.is_some_and(|(whole, _)| whole == package),
                "{length}"
            );
            assert!(time.is_some_and(|time| time < 30_000), "{length}: {time:?}");
        }
    }

    #[test]
    fn a_package_that_is_empty_or_too_long_is_not_sent() {
        assert!(Shipment::new(Vec::new(), Tick(1)).is_none());
        assert!(Shipment::new(vec![0; MAX_CHUNK * MAX_PIECES], Tick(1)).is_some());
        assert!(Shipment::new(vec![0; MAX_CHUNK * MAX_PIECES + 1], Tick(1)).is_none());
    }

    #[test]
    fn a_false_word_or_part_changes_nothing() {
        let shipment = Shipment::new(vec![1; 3 * MAX_CHUNK], Tick(5));
        let sent = shipment.map(|mut shipment| {
            let word = |first, later, replayed| Coming {
                first,
                later,
                replayed,
            };
            shipment.confirm(word(4, u64::MAX, 5));
            assert_eq!(shipment.replay(), None);
            let sent = shipment.due();
            shipment.confirm(word(3, u64::MAX, u32::MAX));
            assert_eq!(shipment.replay(), Some((Tick(5), Tick(5))));
            shipment.confirm(word(0, 0, 0));
            assert_eq!(shipment.replay(), Some((Tick(5), Tick(5))), "an old word");
            sent
        });
        let mut arrivals = Arrivals::default();
        for piece in sent.unwrap_or_default() {
            let other = Piece {
                count: 4,
                ..piece.clone()
            };
            assert!(arrivals.take(piece.clone()));
            assert!(!arrivals.take(piece), "a repeat");
            assert!(!arrivals.take(other), "of another package");
        }
        assert_eq!(arrivals.whole(), Some(vec![1; 3 * MAX_CHUNK]));
    }
}
