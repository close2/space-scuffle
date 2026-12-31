//! The ticket back into a match over a network, for a game that is closed in the middle of it.
//!
//! # Responsibility
//! [`ReturnTicket`] is what a restarted game must know to come back into its match
//! ([`Lockstep::coming_back`]), [`TicketFolder`] writes and finds the files it is kept in,
//! [`HeldTicket`] is one that belongs to this running game, and [`TicketKeeper`] decides when a
//! match has one.
//!
//! # The life of a file
//! ```text
//! first tick of a match       written; the running game holds its lock and touches it now and then
//! result, end, Leave          removed: nobody waits for this player any more
//! game closed on purpose      removed, because the goodbye tells the other player; kept if the match
//!                             was interrupted, since the goodbye was not heard then
//! crash, kill, a dead socket  kept: the other player waits, and the system lets go of the lock
//! next start of the game      TicketFolder::take gives it, or removes it if it is of no use
//! start of another version    left as it is for the version that wrote it; its player may give it up
//! way back into the match     held and, once the other player is heard, touched. It stays the match's ticket
//!                             when the match runs again, and is left for another try if nobody answered
//! ```
//!
//! The window's button ends the game with an `AppExit`. macOS ends it without one on Cmd+Q, "Quit" in the
//! menu and the end of the user's session, and only has the world dropped first. So the ticket goes when
//! its [`TicketKeeper`] is dropped, unless a panic does that: just as the goodbye goes out when the match
//! is dropped. Windows ends the game with the user's session as a kill does: no goodbye, and the ticket stays.
//!
//! # The file
//! A magic number and a format version, then: the build label, the digest of the rule files, the
//! role, the local address with its UDP port, the other player's address, the match's key, the name a guest
//! knows its host's computer by, the [`MatchSetup`], and a digest of all that. The time of its last change says when the match was last known to run.
//!
//! Whatever the format, a file starts with the magic number and the version and ends with that digest
//! of all before it, so that every version of the game knows a whole ticket of another one from a
//! damaged file, and leaves it.
//!
//! Format 1 has no name. Its tickets are read as those of a guest who typed the address itself, so that a
//! match of an older version can be shown and given up here. An older version knows no format 2: it leaves
//! such a ticket and says that another version can go on.
//!
//! # Invariants
//! - The key lets anybody take the player's place in the match. So the ticket is never logged or
//!   shown, its `Debug` text hides the key, and on Unix only the file's owner can read it.
//! - A ticket is written under a name of its own and appears whole or not at all.
//! - Two games on one computer never take each other's ticket: one that runs has its own locked. A
//!   game of another version keeps no lock, so that the right one can be started beside it.
//! - No content of a file panics, and at most [`FILE_LIMIT`] bytes are read.
//! - No failure here stops a match. The log has one line of it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bevy::prelude::*;
use lockstep::{
    CallError, Farewell, GuestConfig, HostConfig, Identity, Label, Lockstep, MatchKey, MatchSetup,
    RulesDigest, OUTAGE_LIMIT,
};
use xxhash_rust::xxh64::xxh64;

use super::entry::JoinAddress;
use super::kept_view;
use super::view::Role;
use crate::skirmish::match_up::fresh_seed;
use crate::user_folders;

/// What a ticket's file starts with.
const MAGIC: &[u8; 8] = b"SSTICKET";

/// The layout described in the module's documentation.
const FORMAT: u8 = 2;

/// The layout without the host's name.
const NAMELESS_FORMAT: u8 = 1;

/// Most bytes of a file that are read: more than the longest names make.
pub const FILE_LIMIT: u64 = 1 << 10;

/// The ending of a ticket's file name.
pub(super) const EXTENSION: &str = "ticket";

/// The ending of one that is being written.
pub(super) const PART_EXTENSION: &str = "part";

/// Time between two signs in the file that the match still runs.
const BEAT: Duration = Duration::from_secs(20);

/// Age of the last sign after which the other player has stopped waiting.
const USEFUL: Duration = OUTAGE_LIMIT.saturating_add(BEAT);

/// Why a ticket cannot be written.
#[derive(Debug, thiserror::Error)]
#[error("{}: {source}", user_folders::shown(path))]
pub struct TicketError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

/// A ticket whose match cannot be entered by this game, which is of another version than the one it
/// was played with. The file stays where it is, and is not this game's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the match was played with another version of the game")]
pub struct OtherVersion {
    path: PathBuf,
    seen: SystemTime,
    ticket: Option<Box<ReturnTicket>>,
}

impl OtherVersion {
    /// What it says, or `None` if this version does not know its format.
    #[must_use]
    pub fn ticket(&self) -> Option<&ReturnTicket> {
        self.ticket.as_deref()
    }

    /// Whether the other player may still wait.
    #[must_use]
    pub fn is_useful(&self) -> bool {
        is_recent(self.seen, SystemTime::now())
    }

    /// Whether the file is as it was found, so that no other game has gone back into the match.
    #[must_use]
    pub fn is_untouched(&self) -> bool {
        let seen = std::fs::metadata(&self.path).and_then(|metadata| metadata.modified());
        seen.is_ok_and(|seen| seen == self.seen)
    }

    /// Removes the file, because the player gives the match up. Returns whether it was there and no
    /// running game had it.
    #[must_use]
    pub fn discard(&self) -> bool {
        let claimed = claim(self.path.clone(), SystemTime::now());
        // Before the lock goes, so that no other game takes it meanwhile.
        claimed.inspect(|it| remove(&it.path)).is_some()
    }
}

/// What a restarted game must know to come back into its match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnTicket {
    /// What the match is played with. The other player's game does not compare it again.
    pub identity: Identity,
    /// Which side this player is.
    pub role: Role,
    /// The local end of the socket this player's game had, by whose port the other one knows it.
    pub own: SocketAddr,
    /// Where the other player was last heard.
    pub peer: SocketAddr,
    /// The name this guest knows its host's computer by, if it is one: it is looked up again on the way
    /// back, because the address behind it may have changed.
    pub host_name: Option<JoinAddress>,
    /// The agreed match.
    pub setup: MatchSetup,
    /// Proves to the other player who comes back.
    pub key: MatchKey,
}

impl ReturnTicket {
    /// The session that asks the other player for the match, in the role this player had. `token`
    /// must be random and new.
    ///
    /// # Errors
    /// As [`Lockstep::host`]; never for a ticket of a [`TicketFolder`].
    pub fn session(&self, token: u64) -> Result<Lockstep, CallError> {
        let MatchSetup {
            map,
            map_digest,
            seed,
            host,
            guest,
        } = self.setup.clone();
        let identity = self.identity.clone();
        let session = match self.role {
            Role::Host => Lockstep::host(
                HostConfig {
                    identity,
                    seat: host,
                    guest_slot: guest.slot,
                    guest_loadouts: vec![guest.loadout],
                    map,
                    map_digest,
                    seed,
                },
                token,
            )?,
            Role::Guest => Lockstep::join(
                GuestConfig {
                    identity,
                    name: guest.name,
                    loadout: guest.loadout,
                },
                token,
            ),
        };
        Ok(session.coming_back(self.key))
    }

    /// What tells the other player that this one does not come back.
    pub(super) fn giving_up(&self) -> Option<Farewell> {
        let mut session = self.session(fresh_seed()).ok()?;
        session.leave();
        session.take_farewell()
    }

    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(512);
        bytes.extend_from_slice(MAGIC);
        bytes.push(FORMAT);
        let build = self.identity.build.as_str().as_bytes();
        // A label has at most 64 bytes.
        bytes.push(u8::try_from(build.len()).unwrap_or(u8::MAX));
        bytes.extend_from_slice(build);
        bytes.extend_from_slice(&self.identity.rules.0.to_le_bytes());
        bytes.push(match self.role {
            Role::Host => 0,
            Role::Guest => 1,
        });
        put_address(self.own, &mut bytes);
        put_address(self.peer, &mut bytes);
        bytes.extend_from_slice(&self.key.to_bytes());
        put_name(self.host_name.as_ref(), &mut bytes);
        self.setup.encode(&mut bytes);
        let digest = xxh64(&bytes, 0);
        bytes.extend_from_slice(&digest.to_le_bytes());
        bytes
    }

    /// The ticket of a file with this content, or `None` if it is no undamaged one.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut rest = body(bytes)?.strip_prefix(MAGIC)?;
        let [format] = take(&mut rest)?;
        if !matches!(format, FORMAT | NAMELESS_FORMAT) {
            return None;
        }
        let [length] = take(&mut rest)?;
        let (build, after) = rest.split_at_checked(length.into())?;
        rest = after;
        let identity = Identity {
            build: Label::new(std::str::from_utf8(build).ok()?).ok()?,
            rules: RulesDigest(u64::from_le_bytes(take(&mut rest)?)),
        };
        let role = match take(&mut rest)? {
            [0] => Role::Host,
            [1] => Role::Guest,
            _ => return None,
        };
        let own = take_address(&mut rest)?;
        let peer = take_address(&mut rest)?;
        let key = MatchKey::from_bytes(take(&mut rest)?);
        let [name_length] = if format == NAMELESS_FORMAT {
            [0]
        } else {
            take(&mut rest)?
        };
        let host_name = match name_length {
            0 => None,
            length => Some(take_name(length, &mut rest)?),
        };
        let (setup, rest) = MatchSetup::decode(rest).ok()?;
        rest.is_empty().then_some(Self {
            identity,
            role,
            own,
            peer,
            host_name,
            setup,
            key,
        })
    }
}

/// What a file with this content holds before the digest it ends with, or `None` if that does not fit.
fn body(bytes: &[u8]) -> Option<&[u8]> {
    let (body, digest) = bytes.split_last_chunk()?;
    (xxh64(body, 0) == u64::from_le_bytes(*digest)).then_some(body)
}

/// Appends `address` to `bytes`.
fn put_address(address: SocketAddr, bytes: &mut Vec<u8>) {
    match address {
        SocketAddr::V4(address) => {
            bytes.push(4);
            bytes.extend_from_slice(&address.ip().octets());
        }
        SocketAddr::V6(address) => {
            bytes.push(6);
            bytes.extend_from_slice(&address.ip().octets());
            // An address within one home network means nothing without its interface.
            bytes.extend_from_slice(&address.scope_id().to_le_bytes());
        }
    }
    bytes.extend_from_slice(&address.port().to_le_bytes());
}

/// Takes an address off the front of `rest`. No socket has port 0.
fn take_address(rest: &mut &[u8]) -> Option<SocketAddr> {
    let (address, scope) = match take(rest)? {
        [4] => (IpAddr::V4(Ipv4Addr::from(take::<4>(rest)?)), 0),
        [6] => (
            IpAddr::V6(Ipv6Addr::from(take::<16>(rest)?)),
            u32::from_le_bytes(take(rest)?),
        ),
        _ => return None,
    };
    let port = u16::from_le_bytes(take(rest)?);
    let address = match address {
        IpAddr::V4(address) => SocketAddr::from((address, port)),
        IpAddr::V6(address) => SocketAddrV6::new(address, port, 0, scope).into(),
    };
    (port != 0).then_some(address)
}

/// Appends the name of a computer with its port, or a zero without one.
fn put_name(name: Option<&JoinAddress>, bytes: &mut Vec<u8>) {
    let name = name.and_then(|name| Some((u8::try_from(name.host.len()).ok()?, name)));
    let Some((length, name)) = name else {
        bytes.push(0);
        return;
    };
    bytes.push(length);
    bytes.extend_from_slice(name.host.as_bytes());
    bytes.extend_from_slice(&name.port.to_le_bytes());
}

/// Takes a name of `length` bytes and its port, as [`put_name`] has written them, off the front of `rest`.
fn take_name(length: u8, rest: &mut &[u8]) -> Option<JoinAddress> {
    let (host, after) = rest.split_at_checked(length.into())?;
    *rest = after;
    let port = u16::from_le_bytes(take(rest)?);
    JoinAddress::named(std::str::from_utf8(host).ok()?, port)
}

/// Takes `N` bytes off the front of `rest`.
pub(super) fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (taken, after) = rest.split_first_chunk()?;
    *rest = after;
    Some(*taken)
}

/// The folder the tickets are kept in. Only a client that has this resource writes any: the client
/// program gives it to a run a person plays; tests and capture tools give none, or one of their own.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct TicketFolder(PathBuf);

impl TicketFolder {
    /// The folder of the user who runs this program, within their data folder, or `None` when the
    /// environment names none. Only the client program may ask for it.
    #[must_use]
    pub fn of_player() -> Option<Self> {
        Some(Self::within(&user_folders::data()?))
    }

    /// The one in `folder`, which is made when a ticket is first written.
    #[must_use]
    pub fn within(folder: &Path) -> Self {
        Self(folder.join("tickets"))
    }

    /// Writes `ticket` to a new file, which this game holds from then on.
    ///
    /// # Errors
    /// [`TicketError`] when the folder or the file cannot be written or locked. No ticket is left
    /// then.
    pub fn write(&self, ticket: ReturnTicket) -> Result<HeldTicket, TicketError> {
        let failed = |path: &Path, source| TicketError {
            path: path.to_owned(),
            source,
        };
        std::fs::create_dir_all(&self.0).map_err(|source| failed(&self.0, source))?;
        // No other file has this name, so nothing is ever replaced.
        let path = self
            .0
            .join(format!("{:016x}", fresh_seed()))
            .with_extension(EXTENSION);
        let part = path.with_extension(PART_EXTENSION);
        let mut file = create_private(&part).map_err(|source| failed(&part, source))?;
        let written = file
            .try_lock()
            .map_err(io::Error::from)
            .and_then(|()| file.write_all(&ticket.encode()))
            // Else a computer that fails could have the name without the content.
            .and_then(|()| file.sync_all())
            .and_then(|()| std::fs::rename(&part, &path));
        if let Err(source) = written {
            remove(&part);
            return Err(failed(&path, source));
        }
        Ok(HeldTicket { ticket, path, file })
    }

    /// The ticket of the match this player's game was last closed in, if the other player may still
    /// wait there and it was played with `own` build and rules. It is this game's from now on.
    ///
    /// Removes every file that is of no use to any game: damaged, foreign or too old. Leaves the
    /// tickets of games that run, of other builds and other rules, and other usable ones.
    ///
    /// # Errors
    /// [`OtherVersion`] when no ticket is of use here, but one is for another build or other rules.
    pub fn take(&self, own: &Identity) -> Result<Option<HeldTicket>, OtherVersion> {
        let entries = match std::fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    warn!("{} cannot be read: {error}", user_folders::shown(&self.0));
                }
                return Ok(None);
            }
        };
        let now = SystemTime::now();
        let (mut usable, mut others) = (Vec::new(), Vec::new());
        for claimed in entries.filter_map(|entry| claim(entry.ok()?.path(), now)) {
            let Claimed {
                seen,
                path,
                file,
                ticket,
            } = claimed;
            match ticket {
                Some(ticket) if ticket.identity == *own => {
                    usable.push((seen, HeldTicket { ticket, path, file }));
                }
                // Its lock goes at once.
                ticket => others.push(OtherVersion {
                    path,
                    seen,
                    ticket: ticket.map(Box::new),
                }),
            }
        }
        let newest = usable.into_iter().max_by_key(|&(seen, _)| seen);
        let other = others.into_iter().max_by_key(|other| other.seen);
        match (newest, other) {
            (Some((_, held)), _) => Ok(Some(held)),
            (None, Some(other)) => Err(other),
            (None, None) => Ok(None),
        }
    }
}

/// Makes the file at `path`, which on Unix only its owner can read. Elsewhere the user's own folders
/// are closed to others.
pub(super) fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Removes the file at `path`, and with a ticket what is kept beside it ([`kept_view`]).
fn remove(path: &Path) {
    remove_file(path);
    if path.extension().is_some_and(|it| it == EXTENSION) {
        remove_file(&kept_view::beside(path));
    }
}

/// Removes the file at `path`. One that is gone already is no failure.
fn remove_file(path: &Path) {
    if let Err(error) = std::fs::remove_file(path) {
        if error.kind() != ErrorKind::NotFound {
            warn!("{} is left behind: {error}", user_folders::shown(path));
        }
    }
}

/// A file that no running game holds, with its lock.
struct Claimed {
    /// When its match was last known to run.
    seen: SystemTime,
    path: PathBuf,
    file: File,
    /// What it says, or `None` if another version of the game wrote it in a format of its own.
    ticket: Option<ReturnTicket>,
}

/// The ticket at `path`, unless a running game holds it. Removes it if it is of no use to any game
/// at the time `now`.
fn claim(path: PathBuf, now: SystemTime) -> Option<Claimed> {
    let extension = path.extension()?.to_str()?;
    let is_part = extension == PART_EXTENSION;
    // Opening what is no file could block.
    let is_file = std::fs::symlink_metadata(&path).ok()?.is_file();
    if is_file && kept_view::is_left_over(&path) {
        remove(&path);
        return None;
    }
    if !(is_part || extension == EXTENSION) || !is_file {
        return None;
    }
    let file = match OpenOptions::new().read(true).write(true).open(&path) {
        Ok(file) => file,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                warn!("{} cannot be opened: {error}", user_folders::shown(&path));
            }
            return None;
        }
    };
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return None,
        Err(TryLockError::Error(error)) => {
            warn!("{} cannot be locked: {error}", user_folders::shown(&path));
            return None;
        }
    }
    // Its game may have removed it just before it let go of the lock.
    if !path.exists() {
        return None;
    }
    let seen = file.metadata().and_then(|metadata| metadata.modified());
    let seen = seen.ok().filter(|&seen| is_recent(seen, now));
    if is_part {
        // A young one may be on its way to its lock.
        if seen.is_none() {
            remove(&path);
        }
        return None;
    }
    let bytes = seen.and_then(|_| read(&file));
    let Some((seen, bytes)) = seen.zip(bytes) else {
        info!("A ticket back into a match is of no use any more");
        remove(&path);
        return None;
    };
    Some(Claimed {
        seen,
        path,
        file,
        ticket: ReturnTicket::decode(&bytes),
    })
}

/// Whether the other player may still wait at `now` for a game that ran at `seen`.
fn is_recent(seen: SystemTime, now: SystemTime) -> bool {
    apart(seen, now) < USEFUL
}

/// The time between `seen` and `now`. The clock may have been set back a little meanwhile.
fn apart(seen: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(seen)
        .unwrap_or_else(|error| error.duration())
}

/// Reads `file`, if it holds a whole ticket of any format.
fn read(file: &File) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    // One byte more than allowed, so that a longer file is not mistaken for a whole one.
    let length = file.take(FILE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    let is_whole = length as u64 <= FILE_LIMIT && body(&bytes)?.starts_with(MAGIC);
    is_whole.then_some(bytes)
}

/// A ticket that belongs to this running game. Dropping it leaves the file for the next start.
#[derive(Debug)]
pub struct HeldTicket {
    ticket: ReturnTicket,
    path: PathBuf,
    /// Keeps the lock.
    file: File,
}

impl HeldTicket {
    /// What it says.
    #[must_use]
    pub const fn ticket(&self) -> &ReturnTicket {
        &self.ticket
    }

    /// Where it is kept.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Notes that the match runs, or that its player is on the way back: the other player waits
    /// [`OUTAGE_LIMIT`] from the last time this side was heard.
    ///
    /// # Errors
    /// Propagates the system's refusal.
    pub fn touch(&self) -> io::Result<()> {
        self.file.set_modified(SystemTime::now())
    }

    /// Whether the other player may still wait. No failure to find out counts against it.
    #[must_use]
    pub fn is_useful(&self) -> bool {
        self.time_left().is_none_or(|left| !left.is_zero())
    }

    /// The longest time for which the other player's game may still wait, if that can be told.
    pub(super) fn time_left(&self) -> Option<Duration> {
        let seen = self.file.metadata().and_then(|it| it.modified()).ok()?;
        Some(USEFUL.saturating_sub(apart(seen, SystemTime::now())))
    }

    /// Removes the file, because the match is over for this player.
    pub fn discard(self) {
        // Before the lock goes, so that no other game takes it meanwhile.
        remove(&self.path);
    }
}

/// How far a match is with its ticket.
#[derive(Debug, Default)]
enum Keeping {
    /// The first tick has not run.
    #[default]
    Before,
    Held(Box<HeldTicket>),
    /// It is gone, was left for the next start, or could not be written.
    Done,
}

/// How the match of a [`TicketKeeper`] stands after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Course {
    /// It has not begun.
    Ahead,
    /// This player is on the way back into it. `heard`: the other player's game answers, and so
    /// waits.
    Returning { heard: bool },
    /// It runs. `interrupted`: the other player is not heard.
    Runs { interrupted: bool },
    /// It is over, and the other player knows or finds out by itself.
    Over,
    /// This side's socket failed, so the other player waits.
    Lost,
}

/// Has a ticket written, kept up to date and removed for the match of one session.
#[derive(Debug, Default)]
pub(super) struct TicketKeeper {
    keeping: Keeping,
    since_beat: Duration,
    interrupted: bool,
    /// Whether the ticket is of the game before, whose addresses may not be those of this one.
    is_carried: bool,
    /// Whether the log says that a ticket could not be written.
    has_warned: bool,
}

impl TicketKeeper {
    /// Has the ticket `held` for the match this player is on the way back into.
    pub(super) fn carrying(held: HeldTicket) -> Self {
        Self {
            keeping: Keeping::Held(Box::new(held)),
            // Nobody has answered yet.
            interrupted: true,
            is_carried: true,
            ..Self::default()
        }
    }

    /// Follows the match through a frame that took `elapsed`. `ticket` says how to come back now.
    pub(super) fn follow(
        &mut self,
        folder: Option<&TicketFolder>,
        course: Course,
        elapsed: Duration,
        ticket: impl FnOnce() -> Option<ReturnTicket>,
    ) {
        match course {
            Course::Ahead => return,
            Course::Returning { heard } => {
                self.interrupted = !heard;
                self.since_beat += elapsed;
                if heard && self.since_beat >= BEAT {
                    self.beat();
                }
                return;
            }
            Course::Runs { interrupted } => self.interrupted = interrupted,
            Course::Over => return self.discard(),
            Course::Lost => {
                self.keeping = Keeping::Done;
                return;
            }
        }
        self.since_beat += elapsed;
        match &self.keeping {
            Keeping::Before => {
                self.keeping = Keeping::Done;
                if let Some((folder, ticket)) = folder.zip(ticket()) {
                    self.write(folder, ticket);
                }
            }
            Keeping::Held(_) if self.since_beat >= BEAT || self.is_carried => {
                self.is_carried = false;
                self.beat();
                // The other player may have a new address by now.
                if let Some((folder, ticket)) = folder.zip(ticket()) {
                    self.renew(folder, ticket);
                }
            }
            Keeping::Held(_) | Keeping::Done => {}
        }
    }

    /// Notes in the file that the match still runs.
    fn beat(&mut self) {
        self.since_beat = Duration::ZERO;
        if let Keeping::Held(held) = &self.keeping {
            if let Err(error) = held.touch() {
                debug!(
                    "{} cannot be touched: {error}",
                    user_folders::shown(&held.path)
                );
            }
        }
    }

    /// Writes `ticket` if it says something else than the one there is.
    fn renew(&mut self, folder: &TicketFolder, ticket: ReturnTicket) {
        if matches!(&self.keeping, Keeping::Held(held) if *held.ticket() != ticket) {
            self.write(folder, ticket);
        }
    }

    /// Writes `ticket` and then removes the one before, which stays if this fails.
    fn write(&mut self, folder: &TicketFolder, ticket: ReturnTicket) {
        match folder.write(ticket) {
            Ok(held) => {
                self.discard();
                self.keeping = Keeping::Held(Box::new(held));
                self.since_beat = Duration::ZERO;
            }
            Err(error) if !self.has_warned => {
                self.has_warned = true;
                warn!("After a crash there may be no way back into this match: {error}");
            }
            Err(_) => {}
        }
    }

    /// The ticket there is.
    pub(super) fn held(&self) -> Option<&HeldTicket> {
        match &self.keeping {
            Keeping::Held(held) => Some(held),
            Keeping::Before | Keeping::Done => None,
        }
    }

    /// The ticket of the match this player is on the way back into, as long as it is there and the
    /// other player has not been heard.
    pub(super) fn unheard(&self) -> Option<&ReturnTicket> {
        match &self.keeping {
            Keeping::Held(held) if self.is_carried && self.interrupted => Some(held.ticket()),
            _ => None,
        }
    }

    /// Removes the ticket, if there is one: the player has left, or the match is over.
    pub(super) fn discard(&mut self) {
        if let Keeping::Held(held) = std::mem::replace(&mut self.keeping, Keeping::Done) {
            held.discard();
        }
    }

    /// Gives the ticket out of the match's keeping, for another try.
    pub(super) fn give_back(&mut self) -> Option<HeldTicket> {
        match std::mem::replace(&mut self.keeping, Keeping::Done) {
            Keeping::Held(held) => Some(*held),
            Keeping::Before | Keeping::Done => None,
        }
    }

    /// Leaves the ticket for another try, because the other player was not reached.
    pub(super) fn leave_behind(&mut self) {
        self.keeping = Keeping::Done;
    }

    /// The program closes, and has said goodbye. An interrupted match was not there to hear it, so
    /// its ticket stays.
    pub(super) fn close(&mut self) {
        if !self.interrupted {
            self.discard();
        }
        self.keeping = Keeping::Done;
    }
}

impl Drop for TicketKeeper {
    fn drop(&mut self) {
        // The match says goodbye when it is dropped, except in a panic, after which the player may
        // come back.
        if !std::thread::panicking() {
            self.close();
        }
    }
}

#[cfg(test)]
mod tests;
