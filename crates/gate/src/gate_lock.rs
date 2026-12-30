//! The gate lock: which `cargo gate` runs, for the whole user, across all worktrees.
//!
//! # Responsibility
//! Owns [`GateLock`], an exclusive `flock(2)` on one file (by default
//! `$HOME/scratch/gate.lock`, overridden by [`LOCK_PATH_VAR`]) that a gate tier takes before its
//! first build or test step and releases when it ends, and the side lock `<lock>.side`
//! ([`side_path`]) that every `quick` and `merge` gate also holds. Waiters do not race for the
//! lock: they wait in the priority queue of `gate_queue.rs` and are served merge, then quick,
//! then package (owner decision Q0252, item 2). While it waits a gate prints one line naming the
//! holder; once it holds the lock it records itself as the holder ([`Holder`]).
//!
//! # Why
//! Four concurrent gates in separate target directories once pushed the user's cgroup over its
//! `memory.high` limit (44 GiB, no swap): the kernel throttled the whole slice and the server
//! froze (owner's incident report, 2026-11-05; blueprint
//! `docs/plans/2026-11-04-tiered-test-gates.md`, Amendment 2). Each gate is sized for the whole
//! machine, so gates run one after another, with one exception the owner allowed once the slice
//! limit grew (Q0252, item 5; 70 GiB since 2026-12-30): one `quick` gate may run beside a `package` gate while
//! the slice's anonymous memory stays below a threshold ([`crate::BesideRule`]).
//!
//! # How it fits
//! `src/main.rs` takes the lock for `quick`, `package`, `full`, `merge` and `lock`, and never
//! for `explain`, `timings` or `suspects`, which build and run nothing. After taking it,
//! `main.rs` sets [`HELD_VAR`] to the lock's path in its own environment, so every process the
//! gate starts inherits it. A `cargo gate` started inside a gate (a test that runs the tool, say)
//! sees that marker for the same path and runs without locking instead of waiting forever for
//! its own parent. `flock(1)` takes part in the same exclusion, so
//! `flock ~/scratch/gate.lock cargo test --workspace` still serializes with gates, though it
//! bypasses the queue (use `cargo gate lock` instead); a gate started under such a `flock` finds
//! its ancestor in `/proc/locks` and runs inside that hold.
//!
//! # Invariants
//! - The lock is held from [`GateLock::acquire_with`] until the [`GateLock`] is dropped; the
//!   kernel releases it if the process dies, so a crashed gate never leaves a stale lock, and
//!   the queue drops a crashed waiter's ticket (`gate_queue.rs`).
//! - A waiter that has the locks looks at the queue again and gives them back when another is
//!   now ahead: it may have been stopped between its look and its take for as long as the
//!   scheduler likes. So a lock freed after a ticket entered never goes to a later one.
//! - Only the waiter first in service order tries the locks, and it takes all it needs or
//!   nothing: a `merge` gate the side lock and the gate lock, a `quick` gate the side lock and
//!   either the gate lock or the admission beside a `package` holder, any other the gate lock.
//!   So two `package` gates never run together, nothing runs beside a `merge` gate, and at most
//!   one `quick` gate runs.
//! - A holder record names the process that holds that lock or is empty: it is written only
//!   after the lock is taken and cleared before it is released.
//! - A gate that takes the gate lock deletes any stop request beside it (`<lock>.stop`): a
//!   request names the holder it was written for, which has ended. It warns, without killing
//!   anything, when processes of the previous holder's process group are still alive (plan
//!   2026-11-11-faster-gates §3.4).
//! - A nested call skips the lock only when the marker names the very file it would lock, or
//!   when `/proc/locks` names one of its ancestors as the holder (a gate started under
//!   `flock ~/scratch/gate.lock`); it never skips a lock another process tree holds.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::gate_queue::{position, read_liveness, BesideRule, Liveness, Priority, Queue};
use crate::GateError;

/// Variable that overrides the lock file's path.
pub const LOCK_PATH_VAR: &str = "SPACE_SCUFFLE_GATE_LOCK";

/// Variable a gate that holds the lock sets to the lock's path, for the processes it starts.
pub const HELD_VAR: &str = "SPACE_SCUFFLE_GATE_LOCK_HELD";

/// The lock file's path below `$HOME` when [`LOCK_PATH_VAR`] is unset.
const DEFAULT_RELATIVE_PATH: &str = "scratch/gate.lock";

/// Who holds the lock: written into the lock file, read back by a waiting gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// Process ID of the gate.
    pub pid: u32,
    /// What it runs: a tier name, or `merge <branch>`.
    pub tier: String,
    /// The directory it was started in (its worktree).
    pub worktree: PathBuf,
    /// When it took the lock, in seconds since the Unix epoch.
    pub started_unix_s: u64,
    /// Its process group, which its test executables share; `None` in records written before
    /// the field existed or where `/proc` is missing.
    pub pgid: Option<u32>,
}

impl Holder {
    /// The holder record of this process, running `tier` in `worktree`, as of now.
    #[must_use]
    pub fn this_process(tier: &str, worktree: &Path) -> Self {
        Self {
            pid: std::process::id(),
            tier: tier.to_string(),
            worktree: worktree.to_path_buf(),
            started_unix_s: unix_now(),
            pgid: crate::memory::own_process_group(),
        }
    }

    /// The record as one tab-separated line: `pid=…\ttier=…\tworktree=…\tstarted=…`, then
    /// `\tpgid=…` when the process group is known.
    #[must_use]
    pub fn to_record(&self) -> String {
        let pgid = self
            .pgid
            .map_or_else(String::new, |pgid| format!("\tpgid={pgid}"));
        format!(
            "pid={}\ttier={}\tworktree={}\tstarted={}{pgid}\n",
            self.pid,
            self.tier,
            self.worktree.display(),
            self.started_unix_s
        )
    }

    /// Parses a record written by [`Self::to_record`]; `None` for an empty or foreign file.
    #[must_use]
    pub fn parse(record: &str) -> Option<Self> {
        let line = record.lines().next()?;
        let mut pid = None;
        let mut tier = None;
        let mut worktree = None;
        let mut started = None;
        let mut pgid = None;
        for field in line.split('\t') {
            let (key, value) = field.split_once('=')?;
            match key {
                "pid" => pid = value.parse().ok(),
                "tier" => tier = Some(value.to_string()),
                "worktree" => worktree = Some(PathBuf::from(value)),
                "started" => started = value.parse().ok(),
                "pgid" => pgid = value.parse().ok(),
                _ => return None,
            }
        }
        Some(Self {
            pid: pid?,
            tier: tier?,
            worktree: worktree?,
            started_unix_s: started?,
            pgid,
        })
    }
}

/// Seconds since the Unix epoch; zero on a clock before 1970.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The process `/proc/locks` names as holding a lock, with its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockOwner {
    /// Its process ID.
    pub pid: u32,
    /// Its command line, arguments separated by spaces; empty if unreadable.
    pub command_line: String,
}

/// The one-line message a gate prints while it waits for the lock at `path`.
///
/// `holder` is the record read from the file, if any; `now_unix_s` dates its age. A lock taken
/// by `flock(1)` carries no record; then `owner`, the process `/proc/locks` names, is shown.
/// `ahead` is the number of waiters served before this one (Q0252: merge, quick, package).
#[must_use]
pub fn waiting_message(
    path: &Path,
    holder: Option<&Holder>,
    owner: Option<&LockOwner>,
    now_unix_s: u64,
    ahead: usize,
) -> String {
    let unrecorded = || match owner {
        Some(owner) => format!("pid {} (`{}`)", owner.pid, owner.command_line),
        None => "a process that left no holder record".to_string(),
    };
    let who = holder.map_or_else(unrecorded, |holder| {
        format!(
            "pid {} (cargo gate {} in {}, for {} s)",
            holder.pid,
            holder.tier,
            holder.worktree.display(),
            now_unix_s.saturating_sub(holder.started_unix_s)
        )
    });
    format!(
        "cargo gate: waiting for the gate lock {} held by {who}; {ahead} waiter(s) ahead, \
         served merge, quick, package (charter §7, Q0252)",
        path.display()
    )
}

/// The lock file's path: [`LOCK_PATH_VAR`] if set, else `$HOME/scratch/gate.lock`.
///
/// # Errors
/// [`GateError::Usage`] when neither the variable nor `HOME` is set.
pub fn lock_path() -> Result<PathBuf, GateError> {
    if let Some(path) = std::env::var_os(LOCK_PATH_VAR) {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| {
        GateError::Usage(format!(
            "HOME is not set; set {LOCK_PATH_VAR} to the gate lock"
        ))
    })?;
    Ok(PathBuf::from(home).join(DEFAULT_RELATIVE_PATH))
}

/// The side lock beside the gate lock at `path`: `<lock>.side`. Every `quick` and `merge` gate
/// holds it, so at most one `quick` gate runs, and a landing excludes every other gate.
#[must_use]
pub fn side_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".side");
    PathBuf::from(name)
}

/// How a waiting gate polls the queue and decides on running beside another gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// How long the waiter sleeps between two looks at the queue and the locks.
    pub poll: Duration,
    /// When a `quick` gate may run beside a `package` gate.
    pub beside: BesideRule,
}

impl Default for Waiting {
    /// One look per second; never beside another gate.
    fn default() -> Self {
        Self {
            poll: DEFAULT_POLL,
            beside: BesideRule::disabled(),
        }
    }
}

/// The poll period of [`Waiting::default`]: a waiter notices a released lock within a second,
/// negligible against any gate's length.
const DEFAULT_POLL: Duration = Duration::from_secs(1);

/// How a [`GateLock`] came to be held.
#[derive(Debug)]
enum Hold {
    /// This process took the gate lock through `main`, and the side lock through `side` when its
    /// priority needs it (`quick`, `merge`).
    Owned {
        /// The gate lock file.
        main: File,
        /// The side lock file, if held.
        side: Option<File>,
    },
    /// A `quick` gate running beside the `package` gate that holds the gate lock: it holds only
    /// the side lock.
    Beside(File),
    /// A parent gate holds it; this nested call takes nothing (see [`HELD_VAR`]).
    Inherited,
}

/// The held gate lock. Dropping it clears the holder record and releases the lock.
#[derive(Debug)]
pub struct GateLock {
    /// The lock file.
    path: PathBuf,
    /// Whether this process owns the lock or inherits it from a parent gate.
    hold: Hold,
}

/// Opens (creating it and its directory) a lock file without truncating it: until the lock is
/// ours, the file is the current holder's record.
fn open_lock_file(path: &Path) -> Result<File, GateError> {
    let io = |source| GateError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(io)
}

/// Takes an exclusive `flock` on `file` without waiting: `Ok(false)` when another holds it.
fn try_exclusive(file: &File, path: &Path) -> Result<bool, GateError> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(source)) => Err(GateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Releases the `flock` on `file` and on every handle cloned from it.
fn release(file: &File, path: &Path) -> Result<(), GateError> {
    file.unlock().map_err(|source| GateError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Reads a lock file's holder record from its start; an unreadable record reads as none, which
/// only weakens a message or counts the holder as a plain test run.
fn read_record(mut file: &File) -> Option<Holder> {
    let mut record = String::new();
    if file.seek(SeekFrom::Start(0)).is_err() || file.read_to_string(&mut record).is_err() {
        return None;
    }
    Holder::parse(&record)
}

/// Replaces a held lock file's content with `holder`'s record.
fn write_record(mut file: &File, path: &Path, holder: &Holder) -> Result<(), GateError> {
    let io = |source| GateError::Io {
        path: path.to_path_buf(),
        source,
    };
    file.set_len(0).map_err(io)?;
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    file.write_all(holder.to_record().as_bytes()).map_err(io)?;
    file.flush().map_err(io)
}

impl GateLock {
    /// Takes the lock at `path` for `holder` as [`Self::acquire_with`] does, polling once a
    /// second and never running beside another gate.
    ///
    /// # Errors
    /// As [`Self::acquire_with`].
    pub fn acquire(
        path: &Path,
        held_marker: Option<&OsStr>,
        holder: &Holder,
        on_wait: impl FnOnce(&str),
    ) -> Result<Self, GateError> {
        Self::acquire_with(path, held_marker, holder, &Waiting::default(), on_wait)
    }

    /// Takes the lock at `path` for `holder`, waiting in the priority queue as long as needed.
    ///
    /// `holder.tier` sets the priority ([`Priority::of_holder`]): the waiter enters the queue
    /// beside the lock and tries the locks only while it is first in service order (merge, then
    /// quick, then package; earliest arrival first). A `merge` gate takes the side lock and the
    /// gate lock; a `package` gate (`full`, plain runs) the gate lock; a `quick` gate the side
    /// lock and then the gate lock, or, when a `package` gate holds that and `waiting.beside`
    /// admits it, runs beside it on the side lock alone.
    ///
    /// `held_marker` is the value of [`HELD_VAR`] in this process: when it names `path`, a
    /// parent gate holds the lock and this call returns at once without locking; so it does
    /// when an ancestor process holds the gate lock (`flock ~/scratch/gate.lock cargo gate …`).
    /// The first time the waiter cannot proceed, `on_wait` receives the [`waiting_message`].
    ///
    /// # Errors
    /// [`GateError::Io`] when a lock file, the queue or a record cannot be created, locked or
    /// written.
    pub fn acquire_with(
        path: &Path,
        held_marker: Option<&OsStr>,
        holder: &Holder,
        waiting: &Waiting,
        on_wait: impl FnOnce(&str),
    ) -> Result<Self, GateError> {
        Self::acquire_reading(path, held_marker, holder, waiting, &read_liveness, on_wait)
    }

    /// [`Self::acquire_with`] with the queue's reading of a pid as a parameter: a test acts
    /// through `liveness` between this waiter's look at the queue and its take.
    fn acquire_reading(
        path: &Path,
        held_marker: Option<&OsStr>,
        holder: &Holder,
        waiting: &Waiting,
        liveness: &dyn Fn(u32) -> Liveness,
        on_wait: impl FnOnce(&str),
    ) -> Result<Self, GateError> {
        let inherited = || Self {
            path: path.to_path_buf(),
            hold: Hold::Inherited,
        };
        if held_marker.is_some_and(|marker| Path::new(marker) == path) {
            return Ok(inherited());
        }
        let main = open_lock_file(path)?;
        if held_by_ancestor(&main, path)? {
            return Ok(inherited());
        }
        let side_file = side_path(path);
        let side = open_lock_file(&side_file)?;
        let priority = Priority::of_holder(Some(&holder.tier));
        let queue = Queue::for_lock(path);
        let ticket = queue.enter(priority, &holder.tier)?;
        let waiters_ahead = || {
            let live = queue.live_tickets(liveness)?;
            Ok::<usize, GateError>(position(&live, ticket.ticket()))
        };
        let mut on_wait = Some(on_wait);
        let hold = loop {
            let mut ahead = waiters_ahead()?;
            if ahead == 0 {
                if let Some(hold) = try_take(priority, &main, path, &side, &side_file, waiting)? {
                    // The first look may be old by now: a waiter that entered since goes first.
                    ahead = waiters_ahead()?;
                    if ahead == 0 {
                        break hold;
                    }
                    // `hold` shares its locks with `main` and `side`, so closing it frees
                    // nothing; unlocking a file that is not locked does nothing.
                    release(&main, path)?;
                    release(&side, &side_file)?;
                }
            }
            if let Some(report) = on_wait.take() {
                let main_holder = read_record(&main);
                let shown = main_holder.or_else(|| read_record(&side));
                report(&waiting_message(
                    path,
                    shown.as_ref(),
                    lock_owner(&main).as_ref(),
                    unix_now(),
                    ahead,
                ));
            }
            std::thread::sleep(waiting.poll);
        };
        drop(ticket);
        Self::record_hold(path, &side_file, hold, holder)
    }

    /// Writes `holder`'s record into every file `hold` holds; for the gate lock, first warns
    /// about the previous holder's processes and removes its stale stop request.
    fn record_hold(
        path: &Path,
        side_file: &Path,
        hold: Hold,
        holder: &Holder,
    ) -> Result<Self, GateError> {
        match &hold {
            Hold::Owned { main, side } => {
                warn_about_previous_group(read_record(main).as_ref(), holder);
                // A stop request beside the lock was written for an earlier holder: stale.
                match std::fs::remove_file(crate::execute::stop_path(path)) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(source) => {
                        return Err(GateError::Io {
                            path: path.to_path_buf(),
                            source,
                        })
                    }
                }
                write_record(main, path, holder)?;
                if let Some(side) = side {
                    write_record(side, side_file, holder)?;
                }
            }
            Hold::Beside(side) => write_record(side, side_file, holder)?,
            Hold::Inherited => {}
        }
        Ok(Self {
            path: path.to_path_buf(),
            hold,
        })
    }

    /// The lock file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether a parent gate holds the lock and this one took nothing.
    #[must_use]
    pub fn is_inherited(&self) -> bool {
        matches!(self.hold, Hold::Inherited)
    }

    /// Whether this gate runs beside a `package` gate that holds the gate lock.
    #[must_use]
    pub fn is_beside(&self) -> bool {
        matches!(self.hold, Hold::Beside(_))
    }
}

/// Whether the gate lock in `main` is held by an ancestor of this process (`flock(1)` around
/// the gate): then the gate runs inside that hold.
fn held_by_ancestor(main: &File, path: &Path) -> Result<bool, GateError> {
    match main.try_lock_shared() {
        Ok(()) => {
            release(main, path)?;
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => {
            Ok(lock_owner(main).is_some_and(|owner| is_ancestor(owner.pid)))
        }
        Err(TryLockError::Error(source)) => Err(GateError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// One attempt, without waiting, to take what `priority` needs; `None` leaves nothing held.
fn try_take(
    priority: Priority,
    main: &File,
    path: &Path,
    side: &File,
    side_file: &Path,
    waiting: &Waiting,
) -> Result<Option<Hold>, GateError> {
    let clone = |file: &File, path: &Path| {
        file.try_clone().map_err(|source| GateError::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    if priority == Priority::Package {
        return Ok(try_exclusive(main, path)?
            .then(|| clone(main, path))
            .transpose()?
            .map(|main| Hold::Owned { main, side: None }));
    }
    if !try_exclusive(side, side_file)? {
        return Ok(None);
    }
    if try_exclusive(main, path)? {
        return Ok(Some(Hold::Owned {
            main: clone(main, path)?,
            side: Some(clone(side, side_file)?),
        }));
    }
    let main_priority = Priority::of_holder(read_record(main).as_ref().map(|h| h.tier.as_str()));
    if priority == Priority::Quick && waiting.beside.admits(main_priority) {
        return Ok(Some(Hold::Beside(clone(side, side_file)?)));
    }
    release(side, side_file)?;
    Ok(None)
}

/// Prints a warning when processes of `previous`'s process group are still alive: a gate killed
/// by its PID alone leaves its test executables running (plan §3.4). Nothing is killed.
fn warn_about_previous_group(previous: Option<&Holder>, current: &Holder) {
    let Some((pid, pgid)) = previous.and_then(|p| p.pgid.map(|pgid| (p.pid, pgid))) else {
        return;
    };
    if Some(pgid) == current.pgid {
        return;
    }
    let table = crate::memory::read_process_table();
    let alive = crate::memory::group_members(&table, pgid);
    if let Some(message) = stale_group_warning(pid, pgid, &alive) {
        eprintln!("{message}");
    }
}

/// The warning about the live processes `alive` of the previous holder `pid`'s group `pgid`,
/// or `None` when none is alive.
#[must_use]
pub fn stale_group_warning(pid: u32, pgid: u32, alive: &[u32]) -> Option<String> {
    if alive.is_empty() {
        return None;
    }
    let pids: Vec<String> = alive.iter().map(ToString::to_string).collect();
    Some(format!(
        "cargo gate: the previous gate (pid {pid}) left processes of its group {pgid} running: \
         {}. They no longer hold the lock but still use memory and the GPU; end them with \
         `kill -TERM -- -{pgid}`",
        pids.join(" ")
    ))
}

/// The gate holding the lock at `path`, without waiting: `None` when no process holds it.
///
/// # Errors
/// [`GateError::Io`] when the file exists but cannot be opened or read.
pub fn current_holder(path: &Path) -> Result<Option<Holder>, GateError> {
    let io = |source| GateError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(io(source)),
    };
    match file.try_lock_shared() {
        // Free: nobody holds it. The shared lock ends when `file` closes.
        Ok(()) => Ok(None),
        Err(TryLockError::WouldBlock) => {
            let mut record = String::new();
            file.read_to_string(&mut record).map_err(io)?;
            Ok(Holder::parse(&record))
        }
        Err(TryLockError::Error(source)) => Err(io(source)),
    }
}

/// The process holding `file`'s `flock`, from `/proc/locks`, or `None` where it cannot be named.
#[cfg(unix)]
fn lock_owner(file: &File) -> Option<LockOwner> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = file.metadata().ok()?;
    let (major, minor) = split_device(metadata.dev());
    let locks = std::fs::read_to_string("/proc/locks").ok()?;
    let pid = flock_holder_pid(&locks, major, minor, metadata.ino())?;
    let command_line = std::fs::read(format!("/proc/{pid}/cmdline")).map_or_default(|raw| {
        raw.split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    });
    Some(LockOwner { pid, command_line })
}

/// Without Unix metadata the holder cannot be named.
#[cfg(not(unix))]
fn lock_owner(_file: &File) -> Option<LockOwner> {
    None
}

/// Splits a Linux `st_dev` into `(major, minor)`, as glibc's `major` and `minor` macros do.
#[must_use]
pub fn split_device(device: u64) -> (u64, u64) {
    let major = ((device & 0x0000_0000_000f_ff00) >> 8) | ((device & 0xffff_f000_0000_0000) >> 32);
    let minor = (device & 0x0000_0000_0000_00ff) | ((device & 0x0000_0fff_fff0_0000) >> 12);
    (major, minor)
}

/// The PID holding a `FLOCK` on the file `major:minor:inode` in `/proc/locks` text.
///
/// Lines look like `3: FLOCK  ADVISORY  WRITE 2533986 08:10:87952619 0 EOF`, with the device in
/// hexadecimal and the inode in decimal. Waiters (`3: -> FLOCK ...`) and other lock kinds are
/// skipped.
#[must_use]
pub fn flock_holder_pid(locks: &str, major: u64, minor: u64, inode: u64) -> Option<u32> {
    locks.lines().find_map(|line| {
        let mut fields = line.split_whitespace().skip(1);
        if fields.next()? != "FLOCK" {
            return None;
        }
        let pid: u32 = fields.nth(2)?.parse().ok()?;
        let mut file = fields.next()?.split(':');
        let line_major = u64::from_str_radix(file.next()?, 16).ok()?;
        let line_minor = u64::from_str_radix(file.next()?, 16).ok()?;
        let line_inode: u64 = file.next()?.parse().ok()?;
        (line_major == major && line_minor == minor && line_inode == inode).then_some(pid)
    })
}

/// The parent PID in the text of `/proc/<pid>/stat`, read after the last `)` because the
/// command name may itself contain spaces and parentheses.
#[must_use]
pub fn stat_parent_pid(stat: &str) -> Option<u32> {
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(1)?.parse().ok()
}

/// Whether `pid` is a strict ancestor of this process. This process itself is not: another
/// thread of it may hold the lock, and that one is worth waiting for.
#[cfg(unix)]
fn is_ancestor(pid: u32) -> bool {
    let mut current = std::os::unix::process::parent_id();
    // More steps than any real process tree, so broken input cannot loop forever.
    for _ in 0..4_096 {
        if current == 0 {
            return false;
        }
        if current == pid {
            return true;
        }
        match std::fs::read_to_string(format!("/proc/{current}/stat"))
            .ok()
            .as_deref()
            .and_then(stat_parent_pid)
        {
            Some(parent) => current = parent,
            None => return false,
        }
    }
    false
}

/// Without `/proc` no ancestor can be named.
#[cfg(not(unix))]
fn is_ancestor(_pid: u32) -> bool {
    false
}

impl Drop for GateLock {
    fn drop(&mut self) {
        // Clear each record while its lock is still held, so the next holder never reads a
        // stale one; a failure only leaves a stale record, which the next holder overwrites.
        // Closing the files, right after this, releases the `flock`s.
        let held: Vec<&File> = match &self.hold {
            Hold::Owned { main, side } => std::iter::once(main).chain(side).collect(),
            Hold::Beside(side) => vec![side],
            Hold::Inherited => Vec::new(),
        };
        for file in held {
            if file.set_len(0).is_err() {
                eprintln!(
                    "cargo gate: could not clear a holder record of {}",
                    self.path.display()
                );
            }
        }
    }
}

impl fmt::Display for GateLock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.hold {
            Hold::Owned { .. } => write!(f, "gate lock {}", self.path.display()),
            Hold::Beside(_) => write!(
                f,
                "gate lock {} (beside the package gate that holds it)",
                self.path.display()
            ),
            Hold::Inherited => write!(
                f,
                "gate lock {} (held by the parent gate)",
                self.path.display()
            ),
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc;
    use std::time::Duration;

    fn holder(tier: &str) -> Holder {
        Holder {
            pid: 4242,
            tier: tier.to_string(),
            worktree: PathBuf::from("/home/u/repo/.claude/worktrees/agent-x"),
            started_unix_s: 1_000,
            pgid: None,
        }
    }

    #[test]
    fn the_holder_record_round_trips() {
        let record = holder("merge feature").to_record();
        assert_eq!(Holder::parse(&record), Some(holder("merge feature")));
        assert_eq!(Holder::parse(""), None);
        assert_eq!(Holder::parse("something else\n"), None);
    }

    #[test]
    fn the_waiting_message_names_the_holder_or_says_there_is_no_record() {
        let path = Path::new("/home/u/scratch/gate.lock");
        assert_eq!(
            waiting_message(path, Some(&holder("package")), None, 1_042, 2),
            "cargo gate: waiting for the gate lock /home/u/scratch/gate.lock held by pid 4242 \
             (cargo gate package in /home/u/repo/.claude/worktrees/agent-x, for 42 s); 2 \
             waiter(s) ahead, served merge, quick, package (charter §7, Q0252)"
        );
        assert!(waiting_message(path, None, None, 0, 0).contains("left no holder record"));
        let owner = LockOwner {
            pid: 7,
            command_line: "flock /home/u/scratch/gate.lock cargo test".to_string(),
        };
        assert!(waiting_message(path, None, Some(&owner), 0, 0)
            .contains("held by pid 7 (`flock /home/u/scratch/gate.lock cargo test`)"));
    }

    #[test]
    fn proc_locks_and_stat_lines_name_the_holder_and_the_parent() {
        let locks = "1: FLOCK  ADVISORY  WRITE 2299716 08:10:87983988 0 EOF\n\
                     16: FLOCK  ADVISORY  WRITE 2338785 08:10:91510516 0 EOF\n\
                     16: -> FLOCK  ADVISORY  WRITE 2339012 08:10:91510516 0 EOF\n";
        assert_eq!(
            flock_holder_pid(locks, 8, 0x10, 91_510_516),
            Some(2_338_785)
        );
        assert_eq!(flock_holder_pid(locks, 8, 0x10, 1), None);
        assert_eq!(split_device(0x0810), (8, 0x10));
        assert_eq!(stat_parent_pid("42 (a (b) c) S 17 42 42 0"), Some(17));
        assert_eq!(stat_parent_pid("garbage"), None);
    }

    #[test]
    fn a_free_lock_is_taken_at_once_and_records_its_holder() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let path = dir.path().join("nested/gate.lock");
        let lock = GateLock::acquire(&path, None, &holder("package"), |message| {
            panic!("a free lock must not wait: {message}")
        })?;
        assert!(!lock.is_inherited());
        let record = std::fs::read_to_string(&path).map_err(|source| GateError::Io {
            path: path.clone(),
            source,
        })?;
        assert_eq!(Holder::parse(&record), Some(holder("package")));
        drop(lock);
        let record = std::fs::read_to_string(&path).map_err(|source| GateError::Io {
            path: path.clone(),
            source,
        })?;
        assert!(
            record.is_empty(),
            "released lock left the record {record:?}"
        );
        Ok(())
    }

    #[test]
    fn two_gates_serialize_and_the_second_names_the_first() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let path = dir.path().join("gate.lock");
        let first = GateLock::acquire(&path, None, &holder("full"), |_| {})?;
        let (sender, receiver) = mpsc::channel();
        let second = std::thread::spawn({
            let path = path.clone();
            move || {
                let waited = sender.clone();
                let lock = GateLock::acquire(&path, None, &holder("package"), move |message| {
                    waited
                        .send(format!("waiting: {message}"))
                        .expect("invariant: the test thread keeps the receiver alive");
                });
                sender
                    .send("acquired".to_string())
                    .expect("invariant: the test thread keeps the receiver alive");
                lock.map(|lock| lock.is_inherited())
            }
        });
        let message = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("invariant: the second gate reports its wait within 10 s");
        assert!(
            message.starts_with("waiting: ") && message.contains("pid 4242 (cargo gate full"),
            "{message}"
        );
        assert!(
            receiver.recv_timeout(Duration::from_millis(300)).is_err(),
            "the second gate took the lock while the first held it"
        );
        drop(first);
        let acquired = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("invariant: the second gate takes the lock once it is released");
        assert_eq!(acquired, "acquired");
        let inherited = second
            .join()
            .expect("invariant: the second gate's thread does not panic")?;
        assert!(!inherited);
        Ok(())
    }

    #[test]
    fn a_nested_gate_under_the_marker_does_not_wait_for_its_parent() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let path = dir.path().join("gate.lock");
        let parent = GateLock::acquire(&path, None, &holder("full"), |_| {})?;
        let nested = GateLock::acquire(&path, Some(path.as_os_str()), &holder("quick"), |m| {
            panic!("a nested gate must not wait for its parent: {m}")
        })?;
        assert!(nested.is_inherited());
        drop(nested);
        let record = std::fs::read_to_string(&path).map_err(|source| GateError::Io {
            path: path.clone(),
            source,
        })?;
        assert_eq!(
            Holder::parse(&record),
            Some(holder("full")),
            "a nested gate must leave the parent's record"
        );
        drop(parent);
        Ok(())
    }

    #[test]
    fn a_marker_for_another_file_does_not_skip_the_lock() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let path = dir.path().join("gate.lock");
        let other = dir.path().join("other.lock");
        let lock = GateLock::acquire(&path, Some(other.as_os_str()), &holder("quick"), |_| {})?;
        assert!(!lock.is_inherited());
        Ok(())
    }

    /// A test's wait: polls quickly and admits a quick gate beside a package gate while the
    /// fake `memory.stat` at `stat` is below 70 GiB.
    fn fast(stat: Option<&Path>) -> Waiting {
        Waiting {
            poll: Duration::from_millis(20),
            beside: BesideRule {
                anon_stat: stat.map(Path::to_path_buf),
                threshold_mib: 70 * 1024,
            },
        }
    }

    fn temp() -> tempfile::TempDir {
        tempfile::tempdir().expect("invariant: the temporary directory is writable")
    }

    fn write_anon(stat: &Path, gib: u64) {
        std::fs::write(stat, format!("anon {}\n", gib << 30)).expect("invariant: writable");
    }

    /// Starts a thread that takes the lock as `tier` and reports `tier` once it holds it; it
    /// keeps the lock until `release` sends or is dropped.
    fn waiter(
        path: &Path,
        tier: &'static str,
        waiting: Waiting,
        report: mpsc::Sender<&'static str>,
    ) -> (mpsc::Sender<()>, std::thread::JoinHandle<bool>) {
        let (release, released) = mpsc::channel::<()>();
        let path = path.to_path_buf();
        let handle = std::thread::spawn(move || {
            let lock = GateLock::acquire_with(&path, None, &holder(tier), &waiting, |_| {})
                .expect("invariant: the private lock can be taken");
            report
                .send(tier)
                .expect("invariant: the test keeps the receiver alive");
            released.recv().ok();
            lock.is_beside()
        });
        (release, handle)
    }

    /// Waits until the queue beside `path` holds `count` live tickets.
    fn wait_for_tickets(path: &Path, count: usize) {
        let queue = Queue::for_lock(path);
        for _ in 0..500 {
            let live = queue
                .live_tickets(&read_liveness)
                .expect("invariant: the queue is readable");
            if live.len() == count {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the queue never held {count} ticket(s)");
    }

    #[test]
    fn a_later_merge_is_served_before_an_earlier_package_and_quick() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        let first = GateLock::acquire_with(&path, None, &holder("full"), &fast(None), |_| {})
            .expect("invariant: a free lock is taken");
        let (sender, order) = mpsc::channel();
        let package = waiter(&path, "package", fast(None), sender.clone());
        wait_for_tickets(&path, 1);
        let quick = waiter(&path, "quick", fast(None), sender.clone());
        wait_for_tickets(&path, 2);
        let merge = waiter(&path, "merge feature", fast(None), sender);
        wait_for_tickets(&path, 3);
        drop(first);
        let mut served = Vec::new();
        let mut waiting = vec![
            ("merge feature", merge),
            ("quick", quick),
            ("package", package),
        ];
        while !waiting.is_empty() {
            let tier = order
                .recv_timeout(Duration::from_secs(10))
                .expect("invariant: the next waiter is served within 10 s");
            served.push(tier);
            // End the waiter that was served, not the one that should have been: joining a
            // waiter behind an unreleased holder never returns.
            let index = waiting
                .iter()
                .position(|(name, _)| *name == tier)
                .expect("invariant: each waiter is served once");
            let (_, (release, handle)) = waiting.swap_remove(index);
            assert!(
                order.recv_timeout(Duration::from_millis(200)).is_err(),
                "two gates held the lock at once"
            );
            release.send(()).ok();
            assert!(!handle.join().expect("invariant: the waiter does not panic"));
        }
        assert_eq!(served, ["merge feature", "quick", "package"]);
    }

    #[test]
    fn a_waiter_gives_the_lock_back_to_a_merge_that_entered_after_its_look() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        let queue = Queue::for_lock(&path);
        let merge = RefCell::new(None);
        let looks = Cell::new(0_u32);
        // The quick gate has listed the queue, itself alone, when it reads its own liveness:
        // the merge enters then, before the quick gate tries the free lock.
        let liveness = |pid| {
            looks.set(looks.get() + 1);
            if looks.get() == 1 {
                let ticket = queue.enter(Priority::Merge, "merge feature");
                *merge.borrow_mut() = Some(ticket.expect("invariant: the queue is writable"));
            }
            read_liveness(pid)
        };
        let waited = Cell::new(false);
        let lock = GateLock::acquire_reading(
            &path,
            None,
            &holder("quick"),
            &fast(None),
            &liveness,
            |message| {
                waited.set(true);
                assert!(message.contains("; 1 waiter(s) ahead"), "{message}");
                for file in [path.clone(), side_path(&path)] {
                    let lock_file = open_lock_file(&file).expect("invariant: it exists");
                    // A child another test starts may hold a copy of the lock until its exec.
                    let free = (0..500).any(|_| {
                        std::thread::sleep(Duration::from_millis(10));
                        try_exclusive(&lock_file, &file).expect("invariant: it can be tried")
                    });
                    assert!(free, "the merge cannot take {}", file.display());
                }
                merge.borrow_mut().take();
            },
        )
        .expect("invariant: the lock is free once the merge has left");
        assert!(waited.get(), "the quick gate went before the merge");
        assert!(!lock.is_beside());
    }

    #[test]
    fn a_quick_gate_runs_beside_a_package_gate_while_anon_is_below_the_threshold() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        let stat = dir.path().join("memory.stat");
        write_anon(&stat, 30);
        let package = GateLock::acquire_with(&path, None, &holder("package"), &fast(None), |_| {})
            .expect("invariant: a free lock is taken");
        let beside =
            GateLock::acquire_with(&path, None, &holder("quick"), &fast(Some(&stat)), |m| {
                panic!("a quick gate below the threshold must not wait: {m}")
            })
            .expect("invariant: the side lock is free");
        assert!(beside.is_beside());
        let record = std::fs::read_to_string(side_path(&path)).expect("invariant: readable");
        assert_eq!(Holder::parse(&record), Some(holder("quick")));
        // A second quick gate waits: at most one quick gate runs.
        let (sender, served) = mpsc::channel();
        let second = waiter(&path, "quick", fast(Some(&stat)), sender);
        assert!(served.recv_timeout(Duration::from_millis(300)).is_err());
        drop(beside);
        assert_eq!(
            served.recv_timeout(Duration::from_secs(10)).ok(),
            Some("quick")
        );
        second.0.send(()).ok();
        assert!(
            second.1.join().expect("invariant: no panic"),
            "it ran beside"
        );
        drop(package);
    }

    #[test]
    fn a_quick_gate_waits_above_the_threshold_and_beside_a_landing() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        let stat = dir.path().join("memory.stat");
        write_anon(&stat, 75);
        for tier in ["package", "merge feature", "quick"] {
            let held = GateLock::acquire_with(&path, None, &holder(tier), &fast(None), |_| {})
                .expect("invariant: a free lock is taken");
            if tier != "package" {
                write_anon(&stat, 1);
            }
            let (sender, served) = mpsc::channel();
            let quick = waiter(&path, "quick", fast(Some(&stat)), sender);
            assert!(
                served.recv_timeout(Duration::from_millis(300)).is_err(),
                "a quick gate started beside {tier}"
            );
            // Above the threshold again before the release: a child that another test starts
            // can hold a copy of the lock until its exec, and beside such a hold, which has no
            // record, a quick gate may run while anon is low.
            write_anon(&stat, 75);
            drop(held);
            assert_eq!(
                served.recv_timeout(Duration::from_secs(10)).ok(),
                Some("quick")
            );
            quick.0.send(()).ok();
            assert!(
                !quick.1.join().expect("invariant: no panic"),
                "it took the lock"
            );
        }
    }

    #[test]
    fn a_landing_waits_for_the_quick_gate_beside_the_package_gate() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        let stat = dir.path().join("memory.stat");
        write_anon(&stat, 10);
        let package = GateLock::acquire_with(&path, None, &holder("package"), &fast(None), |_| {})
            .expect("invariant: a free lock is taken");
        let beside =
            GateLock::acquire_with(&path, None, &holder("quick"), &fast(Some(&stat)), |_| {})
                .expect("invariant: admitted beside");
        let (sender, served) = mpsc::channel();
        let merge = waiter(&path, "merge feature", fast(None), sender);
        drop(package);
        assert!(
            served.recv_timeout(Duration::from_millis(300)).is_err(),
            "the landing started beside a quick gate"
        );
        drop(beside);
        assert_eq!(
            served.recv_timeout(Duration::from_secs(10)).ok(),
            Some("merge feature")
        );
        merge.0.send(()).ok();
        merge.1.join().expect("invariant: no panic");
    }

    #[test]
    fn a_crashed_waiters_ticket_does_not_block_the_queue() {
        let dir = temp();
        let path = dir.path().join("gate.lock");
        // A process that has ended: its pid names no live process (or a later one, with
        // another start time, which counts as stale too).
        let mut ended = std::process::Command::new("true")
            .spawn()
            .expect("invariant: true(1) exists");
        let pid = ended.id();
        ended.wait().expect("invariant: the child is ours");
        let queue = Queue::for_lock(&path);
        std::fs::create_dir_all(queue.dir()).expect("invariant: writable");
        let crashed = crate::Ticket {
            priority: Priority::Merge,
            arrived_ns: 1,
            pid,
            start_ticks: Some(1),
            what: "merge crashed".to_string(),
        };
        std::fs::write(queue.dir().join(crashed.file_name()), crashed.to_record())
            .expect("invariant: writable");
        let lock = GateLock::acquire_with(&path, None, &holder("package"), &fast(None), |m| {
            panic!("a dead merge ticket must not block: {m}")
        })
        .expect("invariant: the lock is free");
        assert!(
            !queue.dir().join(crashed.file_name()).exists(),
            "cleaned up"
        );
        drop(lock);
    }
}
