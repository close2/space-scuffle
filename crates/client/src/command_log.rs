//! The record of one network match: its setup, and every tick's commands and checksum.
//!
//! # Responsibility
//! [`CommandLog`] collects the record while the match runs and writes it to one file when the two
//! games no longer agree; [`MatchRecord`] reads such a file back, and [`crate::command_replay`]
//! runs it again. [`log_directory`] is where the files go.
//!
//! # The file
//! A magic number and a format version, then: the build label, the digest of the rule files, the
//! local slot, the [`MatchSetup`], the desync if there was one, a digest of each part of the world
//! after the last tick if the games parted (since format 2), whether the record is whole, the
//! starting world's checksum, the number of ticks and the ticks, each a count of commands, the
//! commands (slot and [`lockstep::encode_command`]) and the checksum after the tick. A digest of
//! all of it closes the file, so damage is told from a difference between two games. It holds the
//! players' names and orders, and no address.
//!
//! # Cost
//! A tick without commands takes 10 bytes, a command about a byte for each of its units and ten
//! more: an hour is 0.9 MB plus the orders, about 3 MB when two players give five orders a second
//! to fifty units each. [`CommandLog::record`] allocates only to grow its one buffer.
//!
//! # Invariants
//! - The commands are those the world was stepped with, in that order: after the recipients that
//!   died were dropped, and with a computer opponent's orders if one played.
//! - The record is bounded by [`LOG_LIMIT`]. When it is full it stops, says so, and keeps what it
//!   has, which still replays from the start.
//! - Reading a damaged, cut or foreign file is an error, never a panic.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use lockstep::{decode_command, encode_command, Desync, Label, MatchSetup, RulesDigest, WireError};
use sim_core::checksum::part_checksums;
use sim_core::SimWorld;
use sim_types::{PlayerCommand, PlayerSlot, Tick};
use xxhash_rust::xxh64::xxh64;

use crate::user_folders;

/// Most bytes of ticks one record holds. No match between honest players comes near it.
pub const LOG_LIMIT: usize = 64 << 20;

/// The ending of a record's file name.
pub const LOG_EXTENSION: &str = "sslog";

/// What a record's file starts with.
const MAGIC: &[u8; 8] = b"SSMATCH\0";

/// The layout described in the module's documentation.
const FORMAT: u8 = 2;

/// The oldest layout that is still read. It has no digests of the world's parts.
const OLDEST_FORMAT: u8 = 1;

/// Room for a few minutes of a match, reserved at the start.
const FIRST_CAPACITY: usize = 64 << 10;

/// Largest file that is read: a full record and its head.
const FILE_LIMIT: u64 = LOG_LIMIT as u64 + (64 << 10);

/// Most files of one name before writing gives up.
const NAME_ATTEMPTS: u32 = 100;

/// Why a record cannot be written or read.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    /// A file or directory cannot be read or written.
    #[error("{}: {source}", user_folders::shown(path))]
    Io {
        /// What was touched.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// The system names no folder for the user's data.
    #[error("this system names no folder for the user's data")]
    NoDataFolder,
    /// The file does not start like a record.
    #[error("this is no record of a match")]
    NotALog,
    /// The record was written in a layout this program does not know.
    #[error(
        "the record has format {0}, and this program reads formats {OLDEST_FORMAT} to {FORMAT}"
    )]
    Format(u8),
    /// The file is larger than any record.
    #[error("the file has {0} bytes, more than a record can have")]
    TooLarge(u64),
    /// The file was cut short or changed since it was written.
    #[error("the record is damaged or cut short")]
    Damaged,
    /// A field holds what no record holds.
    #[error("the record holds {0} that cannot be")]
    Field(&'static str),
    /// A command or the setup cannot be read.
    #[error("the record cannot be read: {0}")]
    Wire(#[from] WireError),
}

/// What a record says about its match before the first tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchHeader {
    /// The build that played ([`crate::content_identity::build_label`]).
    pub build: Label,
    /// The digest of its rule files ([`crate::content_identity::rules_digest`]).
    pub rules: RulesDigest,
    /// The slot of the player on the machine that wrote the record.
    pub local: PlayerSlot,
    /// The agreed match: map, seed and the two seats.
    pub setup: MatchSetup,
    /// Checksum of the starting world.
    pub start_checksum: u64,
}

/// One part of a world and the digest of its state ([`sim_core::checksum::part_checksums`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldPart {
    /// What the part is called.
    pub name: Label,
    /// The digest, comparable between equal builds.
    pub digest: u64,
}

/// The parts of `world` as a record holds them.
#[must_use]
pub fn world_parts(world: &SimWorld) -> Vec<WorldPart> {
    let part = |(name, digest)| {
        Some(WorldPart {
            name: Label::new(name).ok()?,
            digest,
        })
    };
    part_checksums(world).into_iter().filter_map(part).collect()
}

/// The record of a running match.
#[derive(Debug)]
pub struct CommandLog {
    header: MatchHeader,
    /// The encoded ticks.
    ticks: Vec<u8>,
    count: u32,
    /// Whether every tick given to [`Self::record`] is in `ticks`.
    complete: bool,
    /// The parts of the world after the last tick, once [`Self::note_world`] was told of it.
    parts: Vec<WorldPart>,
    limit: usize,
}

impl CommandLog {
    /// Starts the record of the match `header` describes, before its first tick.
    #[must_use]
    pub fn new(header: MatchHeader) -> Self {
        Self::with_limit(header, LOG_LIMIT)
    }

    /// [`Self::new`] with room for `limit` bytes of ticks, at most [`LOG_LIMIT`].
    #[must_use]
    pub fn with_limit(header: MatchHeader, limit: usize) -> Self {
        let limit = limit.min(LOG_LIMIT);
        Self {
            header,
            ticks: Vec::with_capacity(FIRST_CAPACITY.min(limit)),
            count: 0,
            complete: true,
            parts: Vec::new(),
            limit,
        }
    }

    /// Appends one tick: the commands the world was stepped with and its checksum afterwards.
    ///
    /// Once a tick does not fit, or holds a command without an encoding, the record ends there:
    /// a tick left out would make every later one meaningless.
    pub fn record(&mut self, commands: &[PlayerCommand], checksum: u64) {
        if !self.complete {
            return;
        }
        let start = self.ticks.len();
        if self.append(commands, checksum) && self.ticks.len() <= self.limit {
            self.count += 1;
        } else {
            self.ticks.truncate(start);
            self.complete = false;
        }
    }

    /// Notes the parts of `world`, for a match whose two worlds have parted. Does nothing unless
    /// `world` stands where the record ends: a run of the record could not be compared with it.
    pub fn note_world(&mut self, world: &SimWorld) {
        if self.complete && world.current_tick == self.count {
            self.parts = world_parts(world);
        }
    }

    /// Encodes one tick, or returns `false` when it has no encoding.
    fn append(&mut self, commands: &[PlayerCommand], checksum: u64) -> bool {
        let Ok(count) = u16::try_from(commands.len()) else {
            return false;
        };
        self.ticks.extend_from_slice(&count.to_le_bytes());
        for command in commands {
            self.ticks.push(command.player_id.0);
            if encode_command(command, &mut self.ticks).is_err() {
                return false;
            }
        }
        self.ticks.extend_from_slice(&checksum.to_le_bytes());
        true
    }

    /// What the record says about its match.
    #[must_use]
    pub const fn header(&self) -> &MatchHeader {
        &self.header
    }

    /// Ticks recorded.
    #[must_use]
    pub const fn tick_count(&self) -> u32 {
        self.count
    }

    /// Whether every tick of the match so far is in the record.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// The record as the content of a file, with `desync` if the two games parted.
    #[must_use]
    pub fn encode(&self, desync: Option<Desync>) -> Vec<u8> {
        let header = &self.header;
        let mut bytes = Vec::with_capacity(self.ticks.len() + 512);
        bytes.extend_from_slice(MAGIC);
        bytes.push(FORMAT);
        write_label(&mut bytes, &header.build);
        bytes.extend_from_slice(&header.rules.0.to_le_bytes());
        bytes.push(header.local.id().0);
        header.setup.encode(&mut bytes);
        bytes.push(u8::from(desync.is_some()));
        if let Some(Desync { tick, ours, theirs }) = desync {
            bytes.extend_from_slice(&tick.0.to_le_bytes());
            bytes.extend_from_slice(&ours.to_le_bytes());
            bytes.extend_from_slice(&theirs.to_le_bytes());
        }
        // There are fewer than twenty parts.
        bytes.push(u8::try_from(self.parts.len()).unwrap_or(u8::MAX));
        for part in &self.parts {
            write_label(&mut bytes, &part.name);
            bytes.extend_from_slice(&part.digest.to_le_bytes());
        }
        bytes.push(u8::from(self.complete));
        bytes.extend_from_slice(&header.start_checksum.to_le_bytes());
        bytes.extend_from_slice(&self.count.to_le_bytes());
        bytes.extend_from_slice(&self.ticks);
        let digest = xxh64(&bytes, 0);
        bytes.extend_from_slice(&digest.to_le_bytes());
        bytes
    }

    /// Writes the record to a new file in `directory`, which is made if need be, and returns the
    /// file's path for the screen to show. No file is overwritten.
    ///
    /// # Errors
    /// [`LogError::Io`] when the directory or the file cannot be written.
    pub fn write(&self, directory: &Path, desync: Option<Desync>) -> Result<PathBuf, LogError> {
        let io = |path: &Path, source| LogError::Io {
            path: path.to_owned(),
            source,
        };
        std::fs::create_dir_all(directory).map_err(|source| io(directory, source))?;
        let tick = desync.map_or(Tick(self.count), |desync| desync.tick);
        let kind = if desync.is_some() { "desync" } else { "match" };
        let stem = format!(
            "{kind}-{:016x}-slot{}-tick{}",
            self.header.setup.seed,
            self.header.local.id().0,
            tick.0
        );
        let content = self.encode(desync);
        let mut attempt = 1;
        loop {
            let name = match attempt {
                1 => format!("{stem}.{LOG_EXTENSION}"),
                _ => format!("{stem}-{attempt}.{LOG_EXTENSION}"),
            };
            let path = directory.join(name);
            match std::fs::File::create_new(&path) {
                Ok(mut file) => {
                    file.write_all(&content)
                        .map_err(|source| io(&path, source))?;
                    return Ok(path);
                }
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && attempt < NAME_ATTEMPTS =>
                {
                    attempt += 1;
                }
                Err(error) => return Err(io(&path, error)),
            }
        }
    }
}

fn write_label(bytes: &mut Vec<u8>, label: &Label) {
    let text = label.as_str().as_bytes();
    // A label has at most 64 bytes.
    bytes.push(u8::try_from(text.len()).unwrap_or(u8::MAX));
    bytes.extend_from_slice(text);
}

/// One tick of a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedTick {
    /// The commands the world was stepped with, in that order.
    pub commands: Vec<PlayerCommand>,
    /// The world's checksum after the tick.
    pub checksum: u64,
}

/// A record read from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchRecord {
    /// What it says about its match.
    pub header: MatchHeader,
    /// Where the two games parted, if the record was written for that.
    pub desync: Option<Desync>,
    /// The parts of the recording machine's world after the last tick. Empty unless the games
    /// parted, and in a record of format 1.
    pub parts: Vec<WorldPart>,
    /// Whether it holds every tick the match ran.
    pub complete: bool,
    /// The ticks from the first on. The world after `ticks[n]` is at tick `n + 1`.
    pub ticks: Vec<RecordedTick>,
}

impl MatchRecord {
    /// Reads the record in the file at `path`.
    ///
    /// # Errors
    /// [`LogError`] when the file cannot be read or is no undamaged record.
    pub fn read(path: &Path) -> Result<Self, LogError> {
        let io = |source| LogError::Io {
            path: path.to_owned(),
            source,
        };
        let size = std::fs::metadata(path).map_err(io)?.len();
        if size > FILE_LIMIT {
            return Err(LogError::TooLarge(size));
        }
        Self::decode(&std::fs::read(path).map_err(io)?)
    }

    /// Reads a record from the content of its file.
    ///
    /// # Errors
    /// [`LogError`] when `bytes` are no undamaged record.
    pub fn decode(bytes: &[u8]) -> Result<Self, LogError> {
        let mut fields = Fields(bytes);
        if fields.take(MAGIC.len()).ok() != Some(&MAGIC[..]) {
            return Err(LogError::NotALog);
        }
        let format = fields.byte()?;
        if !(OLDEST_FORMAT..=FORMAT).contains(&format) {
            return Err(LogError::Format(format));
        }
        let (body, digest) = bytes.split_last_chunk().ok_or(LogError::Damaged)?;
        if xxh64(body, 0) != u64::from_le_bytes(*digest) {
            return Err(LogError::Damaged);
        }
        // The digest is no field.
        let rest = fields.0.len().checked_sub(digest.len());
        fields.0 = &fields.0[..rest.ok_or(LogError::Damaged)?];
        Self::decode_body(fields, format)
    }

    /// Reads what follows the format version.
    fn decode_body(mut fields: Fields<'_>, format: u8) -> Result<Self, LogError> {
        let build = fields.label("a build label")?;
        let rules = RulesDigest(fields.word()?);
        let local = PlayerSlot::new(fields.byte()?).ok_or(LogError::Field("a slot"))?;
        let (setup, rest) = MatchSetup::decode(fields.0)?;
        fields.0 = rest;
        let desync = if fields.flag()? {
            Some(Desync {
                tick: Tick(fields.short_word()?),
                ours: fields.word()?,
                theirs: fields.word()?,
            })
        } else {
            None
        };
        let mut parts = Vec::new();
        if format > OLDEST_FORMAT {
            for _ in 0..fields.byte()? {
                parts.push(WorldPart {
                    name: fields.label("a part of the world")?,
                    digest: fields.word()?,
                });
            }
        }
        let complete = fields.flag()?;
        let start_checksum = fields.word()?;
        let count = fields.short_word()?;
        // Each tick takes at least ten bytes, so a short file cannot reserve for a long match.
        let most = fields.0.len() / 10;
        let mut ticks = Vec::with_capacity(usize::try_from(count).map_or(most, |n| n.min(most)));
        for _ in 0..count {
            ticks.push(fields.tick()?);
        }
        if !fields.0.is_empty() {
            return Err(LogError::Field("bytes after its last tick"));
        }
        Ok(Self {
            header: MatchHeader {
                build,
                rules,
                local,
                setup,
                start_checksum,
            },
            desync,
            parts,
            complete,
            ticks,
        })
    }
}

/// What is left to read of a record.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], LogError> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or(LogError::Damaged)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], LogError> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(LogError::Damaged)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> Result<u8, LogError> {
        self.array().map(|[byte]| byte)
    }

    /// A text behind its length; `what` it is, for the error.
    fn label(&mut self, what: &'static str) -> Result<Label, LogError> {
        let length = usize::from(self.byte()?);
        std::str::from_utf8(self.take(length)?)
            .ok()
            .and_then(|text| Label::new(text).ok())
            .ok_or(LogError::Field(what))
    }

    fn flag(&mut self) -> Result<bool, LogError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(LogError::Field("a flag")),
        }
    }

    fn short_word(&mut self) -> Result<u32, LogError> {
        self.array().map(u32::from_le_bytes)
    }

    fn word(&mut self) -> Result<u64, LogError> {
        self.array().map(u64::from_le_bytes)
    }

    fn tick(&mut self) -> Result<RecordedTick, LogError> {
        let count = u16::from_le_bytes(self.array()?);
        let mut commands = Vec::new();
        for _ in 0..count {
            let player = PlayerSlot::new(self.byte()?).ok_or(LogError::Field("a slot"))?;
            let (command, rest) = decode_command(self.0, player.id())?;
            self.0 = rest;
            commands.push(command);
        }
        Ok(RecordedTick {
            commands,
            checksum: self.word()?,
        })
    }
}

/// The folder records of desynced matches are written to, within the user's data folder.
///
/// # Errors
/// [`LogError::NoDataFolder`] when the environment names none.
pub fn log_directory() -> Result<PathBuf, LogError> {
    let data = user_folders::data().ok_or(LogError::NoDataFolder)?;
    Ok(data.join("desyncs"))
}
