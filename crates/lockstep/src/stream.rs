//! A reliable stream of turns and checksums over unreliable datagrams.
//!
//! # Responsibility
//! [`Outgoing`] keeps every byte the peer has not confirmed and offers it again and again;
//! [`Incoming`] joins the pieces and cuts them into [`Record`]s.
//!
//! # Why not a datagram per turn
//! A lost datagram must not cost a round trip, so each datagram repeats everything unconfirmed. At
//! 25 turns a second of a few bytes each that is cheap. A stream of bytes instead of turns lets
//! one order for a whole army cross several datagrams without a second mechanism.
//!
//! # Invariants
//! - Records come out exactly as they went in, whatever the network drops, doubles or reorders.
//! - The turns are implicitly numbered from 0 and the checksums from tick 0, so neither can be
//!   skipped, repeated or sent for another tick.
//! - A record is at most [`MAX_RECORD`] bytes, so a peer cannot make the buffer grow.

use crate::message::MAX_CHUNK;
use crate::order::{read_command, write_command, MAX_ENTITIES_PER_COMMAND};
use crate::play::MAX_COMMANDS_PER_TURN;
use crate::wire::{Reader, WireError, Writer};
use sim_types::{PlayerCommand, PlayerId};

/// Most units all commands of one turn may name together.
pub(crate) const MAX_ENTITIES_PER_TURN: usize = 2 * MAX_ENTITIES_PER_COMMAND;

/// More than the longest valid record: five bytes a unit, and 64 for the rest of each command.
const MAX_RECORD: usize = 5 * MAX_ENTITIES_PER_TURN + 64 * MAX_COMMANDS_PER_TURN;

/// Most datagrams' worth of the stream offered at once.
const MAX_CHUNKS: usize = 4;

/// Tag of a checksum record. Smaller first bytes are a turn's number of commands.
const CHECKSUM: u8 = 0xFF;

/// One entry of the stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Record {
    /// The sender's commands for its next turn.
    Turn(Vec<PlayerCommand>),
    /// The checksum of the sender's world after its next tick, the starting world's first.
    Checksum(u64),
}

/// The bytes sent and not yet confirmed.
#[derive(Debug, Default)]
pub(crate) struct Outgoing {
    /// Stream position of the first unconfirmed byte.
    confirmed: u64,
    bytes: Vec<u8>,
}

impl Outgoing {
    /// Appends a turn whose commands all passed `check_command`.
    pub(crate) fn push_turn(&mut self, commands: &[PlayerCommand]) {
        let mut writer = Writer::appending(std::mem::take(&mut self.bytes));
        write_turn(&mut writer, commands);
        self.bytes = writer.into_bytes();
    }

    pub(crate) fn push_checksum(&mut self, checksum: u64) {
        self.bytes.push(CHECKSUM);
        self.bytes.extend_from_slice(&checksum.to_le_bytes());
    }

    /// Forgets everything before `position`. An old confirmation changes nothing; one of bytes
    /// never sent returns `false`.
    pub(crate) fn confirm(&mut self, position: u64) -> bool {
        let Some(fresh) = position.checked_sub(self.confirmed) else {
            return true;
        };
        let Ok(fresh) = usize::try_from(fresh) else {
            return false;
        };
        if fresh > self.bytes.len() {
            return false;
        }
        self.bytes.drain(..fresh);
        self.confirmed = position;
        true
    }

    /// What to send now: pieces of the unconfirmed bytes with their positions, oldest first.
    /// There is always one, empty when everything is confirmed.
    pub(crate) fn chunks(&self) -> impl Iterator<Item = (u64, &[u8])> {
        let count = self.bytes.len().div_ceil(MAX_CHUNK).clamp(1, MAX_CHUNKS);
        (0..count).map(|index| {
            let start = index * MAX_CHUNK;
            let end = self.bytes.len().min(start + MAX_CHUNK);
            (self.confirmed + start as u64, &self.bytes[start..end])
        })
    }
}

/// The peer's stream as far as it has arrived without a gap.
#[derive(Debug)]
pub(crate) struct Incoming {
    /// The player every arriving command belongs to.
    player: PlayerId,
    received: u64,
    /// Received bytes that do not yet make a record.
    partial: Vec<u8>,
}

impl Incoming {
    pub(crate) const fn new(player: PlayerId) -> Self {
        Self {
            player,
            received: 0,
            partial: Vec::new(),
        }
    }

    /// The position to confirm: how many bytes have arrived without a gap.
    pub(crate) const fn received(&self) -> u64 {
        self.received
    }

    /// Takes the part of `chunk` that continues the stream. A chunk after a gap is dropped, since
    /// the sender repeats from the last confirmed byte.
    pub(crate) fn accept(&mut self, offset: u64, chunk: &[u8]) {
        let Some(known) = self.received.checked_sub(offset) else {
            return;
        };
        let fresh = usize::try_from(known).ok().and_then(|n| chunk.get(n..));
        if let Some(fresh) = fresh {
            self.partial.extend_from_slice(fresh);
            self.received += fresh.len() as u64;
        }
    }

    /// The next complete record, if there is one.
    ///
    /// # Errors
    /// The peer's stream is malformed; nothing after this point can be read.
    pub(crate) fn next_record(&mut self) -> Result<Option<Record>, WireError> {
        let mut reader = Reader::new(&self.partial);
        match read_record(&mut reader, self.player) {
            Ok(record) => {
                let used = self.partial.len() - reader.rest().len();
                self.partial.drain(..used);
                Ok(Some(record))
            }
            Err(WireError::Truncated) if self.partial.len() <= MAX_RECORD => Ok(None),
            Err(WireError::Truncated) => Err(WireError::OutOfRange("a turn's length")),
            Err(error) => Err(error),
        }
    }
}

/// Writes a turn whose commands all passed `check_command`.
pub(crate) fn write_turn(writer: &mut Writer, commands: &[PlayerCommand]) {
    writer.unsigned(commands.len() as u64);
    for command in commands {
        write_command(writer, command);
    }
}

/// Reads one turn of `player`, within the limits of a sent one.
pub(crate) fn read_turn(
    reader: &mut Reader<'_>,
    player: PlayerId,
) -> Result<Vec<PlayerCommand>, WireError> {
    match read_record(reader, player)? {
        Record::Turn(commands) => Ok(commands),
        Record::Checksum(_) => Err(WireError::OutOfRange("a turn's command count")),
    }
}

fn read_record(reader: &mut Reader<'_>, player: PlayerId) -> Result<Record, WireError> {
    if reader.rest().first() == Some(&CHECKSUM) {
        reader.byte()?;
        return reader.digest().map(Record::Checksum);
    }
    let count = reader.count(MAX_COMMANDS_PER_TURN, "a turn's command count")?;
    let mut commands = Vec::with_capacity(count);
    let mut entities = 0;
    for _ in 0..count {
        let command = read_command(reader, player)?;
        entities += command.entities.len();
        if entities > MAX_ENTITIES_PER_TURN {
            return Err(WireError::OutOfRange("a turn's unit count"));
        }
        commands.push(command);
    }
    Ok(Record::Turn(commands))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::{EntityId, UnitOrder};

    const PLAYER: PlayerId = PlayerId(3);

    fn stop(units: usize) -> PlayerCommand {
        PlayerCommand {
            player_id: PLAYER,
            entities: vec![EntityId(u32::MAX); units],
            order: UnitOrder::Stop,
            queue: false,
        }
    }

    fn drain(incoming: &mut Incoming) -> Result<Vec<Record>, WireError> {
        std::iter::from_fn(|| incoming.next_record().transpose()).collect()
    }

    #[test]
    fn records_longer_than_a_datagram_arrive_whole_despite_gaps_and_repeats(
    ) -> Result<(), WireError> {
        let turn = vec![stop(512), stop(500), stop(0)];
        let mut outgoing = Outgoing::default();
        outgoing.push_checksum(u64::MAX);
        // Units with descending differences take five bytes each.
        let mut wide = turn.clone();
        for command in &mut wide {
            for id in command.entities.iter_mut().step_by(2) {
                id.0 = 0;
            }
        }
        outgoing.push_turn(&wide);
        outgoing.push_turn(&[]);
        let mut incoming = Incoming::new(PLAYER);
        let mut records = Vec::new();
        for round in 0.. {
            assert!(round < 20, "the stream stands still");
            let chunks: Vec<_> = outgoing.chunks().map(|(at, c)| (at, c.to_vec())).collect();
            assert!(chunks.len() <= MAX_CHUNKS);
            // Newest first, each twice: all but the oldest leave a gap and are dropped.
            for (offset, chunk) in chunks.iter().rev().chain(&chunks[..1]) {
                incoming.accept(*offset, chunk);
                records.extend(drain(&mut incoming)?);
            }
            assert!(outgoing.confirm(incoming.received()));
            assert!(outgoing.confirm(0), "an old confirmation is harmless");
            if outgoing.bytes.is_empty() {
                break;
            }
        }
        let expected = [
            Record::Checksum(u64::MAX),
            Record::Turn(wide),
            Record::Turn(Vec::new()),
        ];
        assert_eq!(records, expected);
        assert!(!outgoing.confirm(incoming.received() + 1), "never sent");
        Ok(())
    }

    #[test]
    fn a_turn_beyond_its_bounds_is_malformed() {
        let mut outgoing = Outgoing::default();
        outgoing.push_turn(&[stop(512), stop(512), stop(1)]);
        let mut incoming = Incoming::new(PLAYER);
        incoming.accept(0, &outgoing.bytes);
        let refused = Err(WireError::OutOfRange("a turn's unit count"));
        assert_eq!(incoming.next_record(), refused);

        let mut incoming = Incoming::new(PLAYER);
        incoming.accept(0, &[33]);
        let refused = Err(WireError::OutOfRange("a turn's command count"));
        assert_eq!(incoming.next_record(), refused);
    }
}
