//! The datagrams of a session.
//!
//! # Responsibility
//! [`Message`] and its encoding, with the version and the integrity tag around it.
//!
//! # Layout
//! ```text
//! 'S' 'L'  version (2 bytes, little-endian)  kind (1 byte)  body  tag (8 bytes)
//! ```
//! The tag is xxHash64 over everything before it, keyed with the token the receiver chose for
//! this session. It drops damaged datagrams, those of an earlier match and those of a stranger
//! who has not seen the token. It is no cryptography: someone who can read the traffic can forge.
//!
//! # Invariants
//! - The first five bytes keep their layout in every version, and so does the answer to another
//!   version, which is nothing else, so two versions can tell each other apart.
//! - No datagram is longer than [`MAX_DATAGRAM`], which passes every common link unfragmented.

use crate::again::Whereabouts;
use crate::identity::{Identity, Label, MatchSetup, RulesDigest, Slug};
use crate::outcome::Outcome;
use crate::play::Desync;
use crate::wire::{Reader, WireError, Writer};
use sim_types::Tick;
use xxhash_rust::xxh64::xxh64;

/// Version of the wire format and of the rules of this crate that both sides must share.
pub const PROTOCOL_VERSION: u16 = 8;

/// Longest datagram, in bytes. IPv6 promises 1,280 bytes on every link, headers included.
pub const MAX_DATAGRAM: usize = 1_200;

/// Most stream bytes one [`Update`] carries; the rest of [`MAX_DATAGRAM`] is headers.
pub(crate) const MAX_CHUNK: usize = 1_100;

/// Most parts of one package (`transfer`): 4.5 MiB.
pub(crate) const MAX_PIECES: usize = (9 << 19) / MAX_CHUNK;

const MAGIC: [u8; 2] = *b"SL";

/// Bytes before the body.
const HEADER: usize = 5;

/// Bytes after the body.
const TAG: usize = 8;

/// The key of a guest's first message, sent before it knows the host's token.
pub(crate) const OPEN_KEY: u64 = 0;

/// Why a host turns a guest away.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The two programs simulate differently.
    #[error("the host plays version {0}")]
    Build(Label),
    /// The rule catalogs differ.
    #[error("the host's game data differs")]
    Rules,
    /// The host does not offer the guest's start loadout.
    #[error("the host does not offer this faction")]
    Loadout,
    /// The host's player said no.
    #[error("the host does not want to play")]
    Declined,
}

/// Why a side ended the session, as it tells the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goodbye {
    /// The player left.
    Left,
    /// The offered match cannot be built here: the map is missing or differs.
    Unplayable,
    /// The worlds differ. `ours` is the sender's checksum.
    Desync(Desync),
    /// The receiver broke the protocol.
    Violation,
    /// The receiver was silent or stalled for too long.
    TimedOut,
    /// The player left while the match was interrupted.
    GaveUp,
    /// The match did not start in time.
    NotLoaded,
    /// The match was decided before the sender went. This is how, from the sender's point of view.
    Decided(Outcome),
    /// The receiver's goodbye has arrived.
    Heard,
}

/// The recurring message of a session: news of the stream and the state of the sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Update {
    /// Counts the sender's updates, so that a late one cannot undo a newer one's state.
    pub(crate) sequence: u64,
    /// How many bytes of the receiver's stream have arrived.
    pub(crate) received: u64,
    /// Whether the sender has paused the match.
    pub(crate) paused: bool,
    /// How many countdowns the sender has started (`countdown`); it wraps.
    pub(crate) countdowns: u8,
    /// How long the peer's turns were recently under way at most, in quarters of a tick
    /// by the sender's clock (`pace`); absent before the first tick and while none arrive.
    pub(crate) way: Option<i8>,
    /// Present when the sender has ended the session.
    pub(crate) goodbye: Option<Goodbye>,
    /// Where the sender's player is, once the match was played to its end.
    pub(crate) place: Option<Whereabouts>,
    /// Position of `chunk` in the sender's stream.
    pub(crate) offset: u64,
    /// Bytes of the sender's stream.
    pub(crate) chunk: Vec<u8>,
}

/// One datagram's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    /// Guest to host: may I play?
    Hello {
        /// The token the host is to key its messages with.
        token: u64,
        /// What the host gave the guest's address ([`Message::Pass`]), or 0.
        pass: u64,
        /// Shows that the guest played the host's last match (`MatchKey::proof`).
        again: Option<u64>,
        /// What the guest plays with.
        identity: Identity,
        /// The guest's name.
        name: Label,
        /// The guest's start loadout.
        loadout: Slug,
    },
    /// Host to guest: no.
    Refuse(Refusal),
    /// Host to guest: yes, this match. Also the first answer to a [`Message::Return`], either way.
    Offer {
        /// The token the receiver is to key its messages with.
        token: u64,
        /// The match.
        setup: MatchSetup,
    },
    /// Either way, from the offer to the end.
    Update(Update),
    /// Host to guest: say this with the next hello, to show that you receive at your address.
    Pass(u64),
    /// Host to guest: my player is asked whether you may play this match.
    Asked(MatchSetup),
    /// Host to guest: my match, running or over, is not put away yet. Ask again.
    Busy,
    /// Guest to host: I do not ask any more.
    Withdraw {
        /// The token of the guest's hellos.
        token: u64,
        /// Whether the match cannot be played there.
        unplayable: bool,
    },
    /// Either way: my game was closed in the middle of our match, let me back in (`rejoin`).
    Return {
        /// The token of the new session.
        token: u64,
        /// Shows that the sender played the match (`MatchKey::proof`).
        proof: u64,
        /// The token of the offer that answered this, which asks for the record of the match, or 0.
        pass: u64,
    },
    /// Either way: my game was closed in the middle of our match, and I do not come back
    /// (`giving_up`).
    GiveUp {
        /// The token that keys the answer.
        token: u64,
        /// Shows that the sender played the match.
        proof: u64,
    },
    /// To whoever comes back or gives up: the match is over, or cannot be entered again. With how it
    /// ended, from the sender's point of view, if the sender knows.
    Over(Option<Outcome>),
    /// To the returning side: a part of the record.
    Piece(Piece),
    /// From the returning side, until it plays again: how far it is.
    Coming(Coming),
}

/// One part of a package that is longer than a datagram (`transfer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// Parts of the package, 1 to [`MAX_PIECES`].
    pub(crate) count: usize,
    /// Which one this is, from 0.
    pub(crate) index: usize,
    /// [`MAX_CHUNK`] bytes; the last part may have fewer, but not none.
    pub(crate) bytes: Vec<u8>,
}

/// What the returning side has done so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Coming {
    /// The first part that is missing: the number of parts once all are there.
    pub(crate) first: usize,
    /// Which of the 64 parts behind that one are there, the lowest bit for the next.
    pub(crate) later: u64,
    /// Recorded ticks run again.
    pub(crate) replayed: u32,
}

const HELLO: u8 = 1;
const REFUSE: u8 = 2;
const OFFER: u8 = 3;
const UPDATE: u8 = 4;
const PASS: u8 = 5;
const ASKED: u8 = 6;
const BUSY: u8 = 7;
const WITHDRAW: u8 = 8;
const RETURN: u8 = 9;
const PIECE: u8 = 10;
const COMING: u8 = 11;
const OVER: u8 = 12;
const GIVE_UP: u8 = 13;

/// The protocol version a datagram claims, or `None` when it is no datagram of this game.
pub(crate) fn version_of(datagram: &[u8]) -> Option<u16> {
    let (header, _) = datagram.split_first_chunk::<HEADER>()?;
    (header[..2] == MAGIC).then(|| u16::from_le_bytes([header[2], header[3]]))
}

/// The answer to a guest of another version: a bare header, whose version says it all.
pub(crate) fn version_notice() -> Vec<u8> {
    start(REFUSE).into_bytes()
}

fn start(kind: u8) -> Writer {
    let mut writer = Writer::default();
    writer.raw(&MAGIC);
    writer.raw(&PROTOCOL_VERSION.to_le_bytes());
    writer.byte(kind);
    writer
}

impl Message {
    /// The datagram for a receiver whose token is `key`.
    pub(crate) fn encode(&self, key: u64) -> Vec<u8> {
        let mut writer = match self {
            Self::Hello {
                token,
                pass,
                again,
                identity,
                name,
                loadout,
            } => {
                let mut writer = start(HELLO);
                writer.digest(*token);
                writer.digest(*pass);
                writer.flag(again.is_some());
                if let Some(again) = again {
                    writer.digest(*again);
                }
                identity.build.write(&mut writer);
                writer.digest(identity.rules.0);
                name.write(&mut writer);
                loadout.write(&mut writer);
                writer
            }
            Self::Refuse(refusal) => {
                let mut writer = start(REFUSE);
                write_refusal(&mut writer, refusal);
                writer
            }
            Self::Offer { token, setup } => {
                let mut writer = start(OFFER);
                writer.digest(*token);
                setup.write(&mut writer);
                writer
            }
            Self::Update(update) => {
                let mut writer = start(UPDATE);
                update.write(&mut writer);
                writer
            }
            Self::Pass(pass) => {
                let mut writer = start(PASS);
                writer.digest(*pass);
                writer
            }
            Self::Asked(setup) => {
                let mut writer = start(ASKED);
                setup.write(&mut writer);
                writer
            }
            Self::Busy => start(BUSY),
            Self::Over(outcome) => {
                let mut writer = start(OVER);
                Outcome::write(*outcome, &mut writer);
                writer
            }
            Self::Withdraw { token, unplayable } => {
                let mut writer = start(WITHDRAW);
                writer.digest(*token);
                writer.flag(*unplayable);
                writer
            }
            Self::Return { token, proof, pass } => {
                let mut writer = start(RETURN);
                writer.digest(*token);
                writer.digest(*proof);
                writer.digest(*pass);
                writer
            }
            Self::GiveUp { token, proof } => {
                let mut writer = start(GIVE_UP);
                writer.digest(*token);
                writer.digest(*proof);
                writer
            }
            Self::Piece(piece) => {
                let mut writer = start(PIECE);
                writer.unsigned(piece.count as u64);
                writer.unsigned(piece.index as u64);
                writer.raw(&piece.bytes);
                writer
            }
            Self::Coming(coming) => {
                let mut writer = start(COMING);
                writer.unsigned(coming.first as u64);
                writer.digest(coming.later);
                writer.unsigned(u64::from(coming.replayed));
                writer
            }
        };
        let tag = xxh64(writer.as_bytes(), key);
        writer.digest(tag);
        writer.into_bytes()
    }

    /// Reads a datagram of this version addressed to the token `key`.
    pub(crate) fn decode(datagram: &[u8], key: u64) -> Result<Self, WireError> {
        if datagram.len() > MAX_DATAGRAM {
            return Err(WireError::OutOfRange("a datagram's length"));
        }
        let (content, tag) = datagram
            .split_last_chunk::<TAG>()
            .ok_or(WireError::Truncated)?;
        if xxh64(content, key) != u64::from_le_bytes(*tag) {
            return Err(WireError::Tag);
        }
        if version_of(content) != Some(PROTOCOL_VERSION) {
            return Err(WireError::OutOfRange("the header"));
        }
        let mut reader = Reader::new(&content[HEADER..]);
        let message = match content[HEADER - 1] {
            HELLO => Self::Hello {
                token: reader.digest()?,
                pass: reader.digest()?,
                again: if reader.flag()? {
                    Some(reader.digest()?)
                } else {
                    None
                },
                identity: Identity {
                    build: Label::read(&mut reader)?,
                    rules: RulesDigest(reader.digest()?),
                },
                name: Label::read(&mut reader)?,
                loadout: Slug::read(&mut reader)?,
            },
            REFUSE => Self::Refuse(read_refusal(&mut reader)?),
            OFFER => Self::Offer {
                token: reader.digest()?,
                setup: MatchSetup::read(&mut reader)?,
            },
            // The chunk is the rest of the datagram.
            UPDATE => return Update::read(reader).map(Self::Update),
            PASS => Self::Pass(reader.digest()?),
            ASKED => Self::Asked(MatchSetup::read(&mut reader)?),
            BUSY => Self::Busy,
            OVER => Self::Over(Outcome::read(&mut reader)?),
            WITHDRAW => Self::Withdraw {
                token: reader.digest()?,
                unplayable: reader.flag()?,
            },
            RETURN => Self::Return {
                token: reader.digest()?,
                proof: reader.digest()?,
                pass: reader.digest()?,
            },
            GIVE_UP => Self::GiveUp {
                token: reader.digest()?,
                proof: reader.digest()?,
            },
            // The part is the rest of the datagram.
            PIECE => return Piece::read(reader).map(Self::Piece),
            COMING => Self::Coming(Coming {
                first: reader.count(MAX_PIECES, "a part's number")?,
                later: reader.digest()?,
                replayed: reader.narrow("a tick")?,
            }),
            tag => {
                let what = "message";
                return Err(WireError::Unknown { what, tag });
            }
        };
        reader.finish()?;
        Ok(message)
    }
}

fn write_refusal(writer: &mut Writer, refusal: &Refusal) {
    match refusal {
        Refusal::Build(build) => {
            writer.byte(0);
            build.write(writer);
        }
        Refusal::Rules => writer.byte(1),
        Refusal::Loadout => writer.byte(2),
        Refusal::Declined => writer.byte(3),
    }
}

fn read_refusal(reader: &mut Reader<'_>) -> Result<Refusal, WireError> {
    Ok(match reader.byte()? {
        0 => Refusal::Build(Label::read(reader)?),
        1 => Refusal::Rules,
        2 => Refusal::Loadout,
        3 => Refusal::Declined,
        tag => {
            let what = "refusal";
            return Err(WireError::Unknown { what, tag });
        }
    })
}

impl Piece {
    fn read(mut reader: Reader<'_>) -> Result<Self, WireError> {
        let count = reader.count(MAX_PIECES, "a package's length")?;
        let index: usize = reader.narrow("a part's number")?;
        let bytes = reader.rest();
        let is_last = index.checked_add(1) == Some(count);
        if index >= count {
            return Err(WireError::OutOfRange("a part's number"));
        }
        if bytes.len() > MAX_CHUNK || bytes.is_empty() || (!is_last && bytes.len() < MAX_CHUNK) {
            return Err(WireError::OutOfRange("a part's length"));
        }
        Ok(Self {
            count,
            index,
            bytes: bytes.to_vec(),
        })
    }
}

impl Update {
    fn write(&self, writer: &mut Writer) {
        writer.unsigned(self.sequence);
        writer.unsigned(self.received);
        writer.flag(self.paused);
        writer.byte(self.countdowns);
        writer.flag(self.way.is_some());
        if let Some(way) = self.way {
            writer.signed(i64::from(way));
        }
        match self.goodbye {
            None => writer.byte(0),
            Some(Goodbye::Left) => writer.byte(1),
            Some(Goodbye::Unplayable) => writer.byte(2),
            Some(Goodbye::Desync(desync)) => {
                writer.byte(3);
                writer.unsigned(u64::from(desync.tick.0));
                writer.digest(desync.ours);
                writer.digest(desync.theirs);
            }
            Some(Goodbye::Violation) => writer.byte(4),
            Some(Goodbye::TimedOut) => writer.byte(5),
            Some(Goodbye::GaveUp) => writer.byte(6),
            Some(Goodbye::NotLoaded) => writer.byte(7),
            Some(Goodbye::Heard) => writer.byte(8),
            Some(Goodbye::Decided(outcome)) => {
                writer.byte(9);
                Outcome::write(Some(outcome), writer);
            }
        }
        writer.byte(match self.place {
            None => 0,
            Some(Whereabouts::Result) => 1,
            Some(Whereabouts::Setup) => 2,
            Some(Whereabouts::Again) => 3,
            Some(Whereabouts::Elsewhere) => 4,
            Some(Whereabouts::Closed) => 5,
        });
        writer.unsigned(self.offset);
        writer.raw(&self.chunk);
    }

    fn read(mut reader: Reader<'_>) -> Result<Self, WireError> {
        let sequence = reader.unsigned()?;
        let received = reader.unsigned()?;
        let paused = reader.flag()?;
        let countdowns = reader.byte()?;
        let way = if reader.flag()? {
            let way = i8::try_from(reader.signed()?);
            Some(way.map_err(|_| WireError::OutOfRange("a turn's way"))?)
        } else {
            None
        };
        let goodbye = match reader.byte()? {
            0 => None,
            1 => Some(Goodbye::Left),
            2 => Some(Goodbye::Unplayable),
            3 => Some(Goodbye::Desync(Desync {
                tick: Tick(reader.narrow("a tick")?),
                ours: reader.digest()?,
                theirs: reader.digest()?,
            })),
            4 => Some(Goodbye::Violation),
            5 => Some(Goodbye::TimedOut),
            6 => Some(Goodbye::GaveUp),
            7 => Some(Goodbye::NotLoaded),
            8 => Some(Goodbye::Heard),
            9 => {
                let outcome = Outcome::read(&mut reader)?;
                let outcome = outcome.ok_or(WireError::OutOfRange("a decided match's outcome"))?;
                Some(Goodbye::Decided(outcome))
            }
            tag => {
                let what = "goodbye";
                return Err(WireError::Unknown { what, tag });
            }
        };
        let place = match reader.byte()? {
            0 => None,
            1 => Some(Whereabouts::Result),
            2 => Some(Whereabouts::Setup),
            3 => Some(Whereabouts::Again),
            4 => Some(Whereabouts::Elsewhere),
            5 => Some(Whereabouts::Closed),
            tag => {
                let what = "place";
                return Err(WireError::Unknown { what, tag });
            }
        };
        let offset = reader.unsigned()?;
        let chunk = reader.rest();
        // The sum of position and length must stay a position.
        if chunk.len() > MAX_CHUNK || offset.checked_add(MAX_CHUNK as u64).is_none() {
            return Err(WireError::OutOfRange("a chunk"));
        }
        Ok(Self {
            sequence,
            received,
            paused,
            countdowns,
            way,
            goodbye,
            place,
            offset,
            chunk: chunk.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Seat;
    use crate::outcome::NoWinner;
    use proptest::prelude::*;
    use sim_types::PlayerSlot;

    const KEY: u64 = 77;

    fn label(text: &str) -> Result<Label, WireError> {
        Label::new(text).map_err(|_| WireError::OutOfRange("the test's label"))
    }

    fn slug(text: &str) -> Result<Slug, WireError> {
        Slug::new(text).map_err(|_| WireError::OutOfRange("the test's slug"))
    }

    fn update() -> Update {
        Update {
            sequence: u64::MAX,
            received: u64::MAX,
            paused: true,
            countdowns: u8::MAX,
            way: Some(-128),
            goodbye: Some(Goodbye::Desync(Desync {
                tick: Tick(u32::MAX),
                ours: 1,
                theirs: u64::MAX,
            })),
            place: Some(Whereabouts::Closed),
            offset: u64::MAX - MAX_CHUNK as u64,
            chunk: vec![7; MAX_CHUNK],
        }
    }

    /// One message of every kind, each as long as its kind gets.
    fn samples() -> Result<Vec<Message>, WireError> {
        let seat = |slot: usize| {
            Ok::<_, WireError>(Seat {
                slot: PlayerSlot::ALL[slot],
                name: label(&"n".repeat(64))?,
                loadout: slug(&"l".repeat(64))?,
            })
        };
        let identity = Identity {
            build: label("0.1.0+100")?,
            rules: RulesDigest(5),
        };
        let setup = MatchSetup {
            map: slug("canyon")?,
            map_digest: RulesDigest(1),
            seed: u64::MAX,
            host: seat(0)?,
            guest: seat(7)?,
        };
        Ok(vec![
            Message::Hello {
                token: 9,
                pass: u64::MAX,
                again: Some(u64::MAX),
                identity,
                name: label("Ann")?,
                loadout: slug("start")?,
            },
            Message::Refuse(Refusal::Build(label("0.2.0")?)),
            Message::Refuse(Refusal::Rules),
            Message::Refuse(Refusal::Loadout),
            Message::Refuse(Refusal::Declined),
            Message::Over(None),
            Message::Over(Some(Outcome::Nobody(NoWinner::Outage))),
            Message::Update(Update {
                goodbye: Some(Goodbye::Decided(Outcome::Nobody(NoWinner::Stalemate))),
                ..update()
            }),
            Message::Offer {
                token: 3,
                setup: setup.clone(),
            },
            Message::Update(update()),
            Message::Pass(8),
            Message::Asked(setup),
            Message::Busy,
            Message::Withdraw {
                token: 9,
                unplayable: true,
            },
            Message::Return {
                token: 9,
                proof: u64::MAX,
                pass: 0,
            },
            Message::GiveUp {
                token: 9,
                proof: u64::MAX,
            },
            Message::Piece(Piece {
                count: MAX_PIECES,
                index: MAX_PIECES - 2,
                bytes: vec![7; MAX_CHUNK],
            }),
            Message::Coming(Coming {
                first: MAX_PIECES,
                later: u64::MAX,
                replayed: u32::MAX,
            }),
        ])
    }

    #[test]
    fn every_message_survives_the_round_trip_and_fits() -> Result<(), WireError> {
        for message in samples()? {
            let datagram = message.encode(KEY);
            assert!(datagram.len() <= MAX_DATAGRAM, "{}", datagram.len());
            assert_eq!(Message::decode(&datagram, KEY)?, message);
        }
        Ok(())
    }

    #[test]
    fn another_sessions_and_damaged_datagrams_are_dropped() -> Result<(), WireError> {
        for message in samples()? {
            let datagram = message.encode(KEY);
            assert_eq!(Message::decode(&datagram, KEY + 1), Err(WireError::Tag));
            for index in 0..datagram.len() {
                let mut damaged = datagram.clone();
                damaged[index] ^= 0x10;
                assert_eq!(Message::decode(&damaged, KEY), Err(WireError::Tag));
            }
        }
        Ok(())
    }

    #[test]
    fn a_part_outside_its_package_is_refused() {
        for (count, index, length) in [
            (0, 0, 1),
            (2, 2, 1),
            (2, 0, MAX_CHUNK - 1),
            (2, 1, 0),
            (1, 0, MAX_CHUNK + 1),
            (MAX_PIECES + 1, 0, MAX_CHUNK),
        ] {
            let bytes = vec![7; length];
            let piece = Message::Piece(Piece {
                count,
                index,
                bytes,
            });
            let read = Message::decode(&piece.encode(KEY), KEY);
            assert!(
                matches!(read, Err(WireError::OutOfRange(_))),
                "{index} of {count}, {length} bytes: {read:?}"
            );
        }
    }

    #[test]
    fn both_players_cannot_sit_on_one_slot() -> Result<(), WireError> {
        for message in samples()? {
            if let Message::Offer { token, mut setup } = message {
                setup.guest.slot = setup.host.slot;
                let datagram = Message::Offer { token, setup }.encode(KEY);
                let refused = Err(WireError::OutOfRange("the guest's slot"));
                assert_eq!(Message::decode(&datagram, KEY), refused);
            }
        }
        Ok(())
    }

    proptest! {
        /// A peer who knows the token and writes nonsense: a valid tag around any body.
        #[test]
        fn a_tagged_body_of_any_bytes_never_panics(
            kind in 0_u8..15,
            body in proptest::collection::vec(any::<u8>(), 0..300),
        ) {
            let mut writer = start(kind);
            writer.raw(&body);
            let tag = xxh64(writer.as_bytes(), KEY);
            writer.digest(tag);
            let datagram = writer.into_bytes();
            if let Ok(message) = Message::decode(&datagram, KEY) {
                prop_assert_eq!(message.encode(KEY), datagram);
            }
        }
    }
}
