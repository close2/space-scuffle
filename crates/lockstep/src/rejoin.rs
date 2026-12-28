//! What a player needs to come back into a running match after their game was closed.
//!
//! # Responsibility
//! [`Log`] is the record of the match each side keeps. [`write_package`] puts it together with
//! where the match stands, and [`read_package`] takes that apart into the partner's [`Standing`]
//! and the [`History`] to run again. `transfer` carries the package, and `session/returning.rs`
//! speaks with the other side.
//!
//! # The way back
//! ```text
//! returning --Return-->  partner   shows that it played the match (`MatchKey::proof`)
//!           <--Offer---            the match, and the partner's new token
//!           --Return-->            with that token: it receives at its address
//!           <--Piece---            the package, part by part
//!           --Coming-->            which parts are there, and the ticks run again: a sign of life
//!           --Return-->            beside it while no part comes: it may have a new address
//!           <-Update-->            both count down (`countdown`), and the match goes on
//! ```
//! 1. The returning side opens a session in the role it had and calls
//!    [`Lockstep::coming_back`](crate::Lockstep::coming_back).
//! 2. In [`Phase::Replaying`](crate::Phase::Replaying) it builds the starting world and runs what
//!    [`Lockstep::next_recorded`](crate::Lockstep::next_recorded) gives, some ticks a frame.
//! 3. It calls [`Lockstep::rejoin`](crate::Lockstep::rejoin) with that world's tick and checksum.
//!
//! A match that is decided or over cannot be entered again. The partner then answers how it ended
//! (`outcome`), for as long as it keeps the farewell. Two players who both ask have both lost the
//! match, and tell each other so.
//!
//! A player who does not want to come back does step 1 and [leaves](crate::Lockstep::leave) at once.
//! The partner then hears so (`giving_up`) and waits no longer.
//!
//! The partner's caller does nothing. [`Lockstep::coming_back_stage`] tells both how far it is.
//!
//! [`Lockstep::coming_back_stage`]: crate::Lockstep::coming_back_stage
//!
//! # Invariants
//! - The record holds the turns as they were handed out. A caller that drops recipients
//!   ([`Turn::retain_recipients`]) does so again when it runs them again.
//! - A turn the partner has received whole is never sealed again: the partner may have run it. One
//!   that reached it in part, or not at all, was run by nobody who is left, so it is sealed anew.
//! - Both connections get new tokens, and both streams start again. So nothing the closed game
//!   sent, and nothing sent to it, is taken for a part of the new streams.
//! - The partner may go on running the turns it has between the package and the return.
//! - A package is untrusted: it is read once from end to end before any of it is used.
//!
//! # What it does not prove
//! The returning side has no memory of its own to hold against the partner's word. The checksum
//! shows that the world was rebuilt as the partner has it, not that the match went that way.

use crate::again::MatchKey;
use crate::message::{Message, OPEN_KEY};
use crate::pace::MAX_DELAY;
use crate::play::{merge, Standing, Turn, COMMAND_WINDOW, MAX_COMMANDS_PER_TURN, PAUSE_ALLOWANCE};
use crate::stream::{read_turn, write_turn};
use crate::wire::{Reader, WireError, Writer};
use sim_types::{PlayerCommand, PlayerSlot, Tick};
use std::collections::VecDeque;
use std::time::Duration;

/// Most bytes of a record. Two players who give five orders a second to fifty units each reach it
/// after more than an hour; without orders a tick takes two bytes.
const MAX_LOG: usize = 4 << 20;

/// Most turns of the returning player beyond the partner's tick: it may have been ahead by the
/// partner's sealed turns, and have sealed its own delay on top.
const MAX_SEALED: usize = 2 * (MAX_DELAY as usize + 1);

/// How far a player has come whose game was closed in the middle of the match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnStage {
    /// The player asks the other side.
    Asks,
    /// The record of the match is under way to them.
    Receives,
    /// Their game runs the match again.
    Replays {
        /// Ticks run so far.
        done: Tick,
        /// All of them.
        of: Tick,
    },
}

/// Why a player cannot come back into a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RejoinError {
    /// The session is not in [`Phase::Replaying`](crate::Phase::Replaying).
    #[error("the session has no recorded match")]
    NotReplaying,
    /// The rebuilt world is not at the partner's tick, so not every recorded tick was run.
    #[error("the world was run to tick {}, but the match stands at {}", .rebuilt.0, .partner.0)]
    WrongTick {
        /// The rebuilt world's tick.
        rebuilt: Tick,
        /// The partner's.
        partner: Tick,
    },
    /// The rebuilt world differs from the partner's, so the record or the game's files are wrong.
    #[error("the rebuilt world is {rebuilt:016x}, the partner's {partner:016x}")]
    WrongWorld {
        /// The rebuilt world's checksum.
        rebuilt: u64,
        /// The partner's.
        partner: u64,
    },
}

/// The token and the pass of a player of the match of `key` who asks with `datagram` to come back into
/// it, if one does.
pub(crate) fn comes_back(key: MatchKey, datagram: &[u8]) -> Option<(u64, u64)> {
    match Message::decode(datagram, OPEN_KEY) {
        Ok(Message::Return { token, proof, pass }) if key.proof(token) == proof => {
            Some((token, pass))
        }
        _ => None,
    }
}

/// Every turn run so far: for each tick the lower slot's, then the other's.
#[derive(Debug, Default)]
pub(crate) struct Log {
    bytes: Vec<u8>,
    /// Whether a turn did not fit. The record is then of no use and is dropped.
    overflowed: bool,
}

impl Log {
    /// Appends the turns of the next tick.
    pub(crate) fn push(&mut self, lower: &[PlayerCommand], higher: &[PlayerCommand]) {
        if self.overflowed {
            return;
        }
        let mut writer = Writer::appending(std::mem::take(&mut self.bytes));
        write_turn(&mut writer, lower);
        write_turn(&mut writer, higher);
        if writer.as_bytes().len() > MAX_LOG {
            self.overflowed = true;
        } else {
            self.bytes = writer.into_bytes();
        }
    }

    /// The record, unless the match has outgrown it.
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        (!self.overflowed).then_some(&self.bytes)
    }
}

/// The recorded match on the returning side.
#[derive(Debug)]
pub(crate) struct History {
    own: PlayerSlot,
    peer: PlayerSlot,
    /// A [`Log`]'s bytes.
    bytes: Vec<u8>,
    /// How many of them were read.
    read: usize,
    next: u32,
    end: u32,
}

impl History {
    /// The next recorded tick. An error cannot come up after [`read_package`] and ends the record.
    pub(crate) fn next_tick(&mut self) -> Option<Turn> {
        self.read_tick().ok().flatten()
    }

    fn read_tick(&mut self) -> Result<Option<Turn>, WireError> {
        if self.next == self.end {
            return Ok(None);
        }
        let mut reader = Reader::new(&self.bytes[self.read..]);
        let lower = read_turn(&mut reader, self.own.min(self.peer).id())?;
        let higher = read_turn(&mut reader, self.own.max(self.peer).id())?;
        self.read = self.bytes.len() - reader.rest().len();
        let (ours, theirs) = if self.own < self.peer {
            (lower, higher)
        } else {
            (higher, lower)
        };
        let turn = Turn {
            // This session was given none of them.
            local: 0..0,
            ..merge(self.next, self.own < self.peer, ours, theirs)
        };
        self.next += 1;
        Ok(Some(turn))
    }

    /// Ticks handed out and to be handed out.
    pub(crate) const fn progress(&self) -> (Tick, Tick) {
        (Tick(self.next), Tick(self.end))
    }

    /// The record this side goes on with, so that the partner can come back as well.
    pub(crate) fn into_log(self) -> Log {
        Log {
            bytes: self.bytes,
            overflowed: false,
        }
    }
}

/// Everything the returning player needs besides the match's setup.
pub(crate) fn write_package(standing: &Standing, log: &[u8]) -> Vec<u8> {
    let mut writer = Writer::default();
    writer.unsigned(u64::from(standing.tick));
    writer.digest(standing.checksum);
    writer.unsigned(standing.sealed.len() as u64);
    for turn in &standing.sealed {
        write_turn(&mut writer, turn);
    }
    writer.unsigned(standing.spent.len() as u64);
    for &commands in &standing.spent {
        writer.unsigned(commands as u64);
    }
    for left in standing.pause_left {
        writer.unsigned(u64::try_from(left.as_nanos()).unwrap_or(u64::MAX));
    }
    writer.raw(log);
    writer.into_bytes()
}

/// Reads a package for the returning player on slot `own`, and the whole record in it.
pub(crate) fn read_package(
    package: &[u8],
    own: PlayerSlot,
    peer: PlayerSlot,
) -> Result<(Standing, History), WireError> {
    let mut reader = Reader::new(package);
    let tick = reader.narrow("a tick")?;
    let checksum = reader.digest()?;
    let mut sealed = VecDeque::new();
    for _ in 0..reader.count(MAX_SEALED, "the number of sealed turns")? {
        sealed.push_back(read_turn(&mut reader, own.id())?);
    }
    let mut spent = VecDeque::new();
    for _ in 0..reader.count(COMMAND_WINDOW - 1, "the length of the command window")? {
        spent.push_back(reader.count(MAX_COMMANDS_PER_TURN, "a turn's command count")?);
    }
    let mut pause_left = [Duration::ZERO; 2];
    for left in &mut pause_left {
        *left = Duration::from_nanos(reader.unsigned()?);
        if *left > PAUSE_ALLOWANCE {
            return Err(WireError::OutOfRange("the time left to pause"));
        }
    }
    let mut history = History {
        own,
        peer,
        bytes: reader.rest().to_vec(),
        read: 0,
        next: 0,
        end: tick,
    };
    while history.read_tick()?.is_some() {}
    if history.read != history.bytes.len() {
        return Err(WireError::Trailing);
    }
    (history.read, history.next) = (0, 0);
    let standing = Standing {
        tick,
        checksum,
        sealed,
        spent,
        pause_left,
    };
    Ok((standing, history))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use sim_types::{EntityId, UnitOrder};

    const OWN: PlayerSlot = PlayerSlot::ALL[4];
    const PEER: PlayerSlot = PlayerSlot::ALL[1];

    fn stop(player: PlayerSlot, unit: u32) -> PlayerCommand {
        PlayerCommand {
            player_id: player.id(),
            entities: vec![EntityId(unit)],
            order: UnitOrder::Stop,
            queue: false,
        }
    }

    fn standing(ticks: u32) -> Standing {
        Standing {
            tick: ticks,
            checksum: 7,
            sealed: VecDeque::from([vec![stop(OWN, 5)], vec![]]),
            spent: VecDeque::from([1, 0]),
            pause_left: [PAUSE_ALLOWANCE, Duration::from_nanos(1)],
        }
    }

    fn package() -> Vec<u8> {
        let mut log = Log::default();
        for unit in 0..3 {
            log.push(&[stop(PEER, unit)], &[stop(OWN, 10 + unit)]);
        }
        write_package(&standing(3), &log.bytes)
    }

    #[test]
    fn a_package_gives_the_same_turns_in_the_order_they_were_run() -> Result<(), WireError> {
        let (read, mut history) = read_package(&package(), OWN, PEER)?;
        assert_eq!(read, standing(3));
        let turns = std::iter::from_fn(|| history.next_tick());
        let units: Vec<_> = turns
            .map(|turn| {
                let units = turn.bundle.commands.iter().map(|it| it.entities[0].0);
                (turn.bundle.tick.0, units.collect::<Vec<_>>(), turn.local)
            })
            .collect();
        let expected = [
            (0, vec![0, 10], 0..0),
            (1, vec![11, 1], 0..0),
            (2, vec![2, 12], 0..0),
        ];
        assert_eq!(units, expected);
        assert_eq!(history.progress(), (Tick(3), Tick(3)));
        assert_eq!(write_package(&read, &history.into_log().bytes), package());
        Ok(())
    }

    #[test]
    fn a_false_package_is_refused() {
        let whole = package();
        for length in 0..whole.len() {
            let read = read_package(&whole[..length], OWN, PEER).map(|_| ());
            assert_eq!(read, Err(WireError::Truncated), "{length} bytes");
        }
        let refusal = |change: &dyn Fn(&mut Standing), log: &[u8]| {
            let mut standing = standing(0);
            change(&mut standing);
            read_package(&write_package(&standing, log), OWN, PEER).err()
        };
        assert_eq!(refusal(&|_| {}, &[]), None);
        assert_eq!(refusal(&|_| {}, &[0]), Some(WireError::Trailing));
        // A claimed length reserves nothing.
        let long = refusal(&|it| it.tick = u32::MAX, &[0; 64]);
        assert_eq!(long, Some(WireError::Truncated));
        let checksum = refusal(&|it| it.tick = 1, &[0xFF; 9]);
        assert!(matches!(checksum, Some(WireError::OutOfRange(_))));
        let changes: [&dyn Fn(&mut Standing); 5] = [
            &|it| it.sealed = VecDeque::from(vec![vec![]; MAX_SEALED + 1]),
            &|it| it.sealed = VecDeque::from([vec![stop(OWN, 1); MAX_COMMANDS_PER_TURN + 1]]),
            &|it| it.spent = VecDeque::from(vec![0; COMMAND_WINDOW]),
            &|it| it.spent = VecDeque::from([MAX_COMMANDS_PER_TURN + 1]),
            &|it| it.pause_left[1] = PAUSE_ALLOWANCE + Duration::from_nanos(1),
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let refused = refusal(change, &[]);
            assert!(matches!(refused, Some(WireError::OutOfRange(_))), "{index}");
        }
    }

    #[test]
    fn a_match_that_outgrows_its_record_has_none() {
        let mut crowd = stop(PEER, 0);
        crowd.entities = vec![EntityId(u32::MAX); 512];
        let mut log = Log::default();
        while log.bytes().is_some() {
            assert!(log.bytes.len() <= MAX_LOG);
            log.push(&[crowd.clone(), crowd.clone()], &[]);
        }
        log.push(&[], &[]);
        assert_eq!(log.bytes(), None);
    }

    proptest! {
        #[test]
        fn a_package_of_any_bytes_never_panics(
            at in 0_usize..60,
            bytes in proptest::collection::vec(any::<u8>(), 0..60),
        ) {
            let mut changed = package();
            changed.truncate(at);
            changed.extend(&bytes);
            for package in [bytes, changed] {
                if let Ok((standing, mut history)) = read_package(&package, OWN, PEER) {
                    prop_assert!(standing.tick as usize <= package.len());
                    let turns = std::iter::from_fn(|| history.next_tick()).count();
                    prop_assert_eq!(turns, standing.tick as usize);
                }
            }
        }
    }
}
