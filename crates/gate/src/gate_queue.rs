//! The gate lock's waiting room: priority tickets, their order, and the rule for a second gate.
//!
//! # Responsibility
//! Owns the queue that decides which waiter for the gate lock goes next (owner decision Q0252,
//! items 2 and 5): landings (`merge`) before `quick` gates before `package` gates, and among
//! waiters of one priority the earliest arrival first. A waiter writes a [`Ticket`] into the
//! directory `<lock>.queue/` beside the lock, and only the waiter at the head of the live order
//! may try to take the lock. This module also holds the pure admission rule
//! ([`may_run_beside`]) that lets one `quick` gate run beside a `package` gate while the slice's
//! anonymous memory stays below a threshold, and the configuration of that rule
//! ([`BesideRule`]).
//!
//! # How it fits
//! `gate_lock.rs` enters the queue in [`crate::GateLock::acquire`], polls [`Queue::live_tickets`]
//! until [`position`] is zero, then tries the locks its [`Priority`] needs. `main.rs` maps each
//! command to a priority ([`Priority::of_holder`] reads one back from a holder record). Ordering,
//! staleness and admission are pure functions over plain data, so the unit tests cover them
//! without processes; the file operations are tested against temporary directories.
//!
//! # Invariants
//! - The order is total and the same in every process: `(priority, arrival, pid)`; arrival is
//!   the ticket's creation time in nanoseconds, and the pid breaks ties.
//! - A ticket appears whole or not at all: it is written to a hidden temporary file and renamed
//!   into place, and readers skip names that are not tickets.
//! - A ticket whose process has ended, or whose pid now belongs to a process with another start
//!   time (pid reuse), is stale; every reader removes stale tickets and stale temporary files,
//!   so a crashed waiter can never block the queue. A process whose liveness cannot be read
//!   (no `/proc`) counts as alive: the safe side is to wait, never to jump the queue.
//! - A `quick` gate runs beside another gate only when that gate is a `package` gate (or a plain
//!   test run, which counts as one) and a reading of the slice's anon exists and is below the
//!   threshold; a missing reading never admits.

use std::cmp::Ordering;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::GateError;

/// Variable that names the cgroup `memory.stat` file whose `anon` gates a `quick` gate beside a
/// `package` gate; unset, the gate's own limited cgroup (`memory.rs`) is read.
pub const ANON_STAT_VAR: &str = "SPACE_SCUFFLE_GATE_ANON_STAT";

/// Variable that sets the anon threshold for a gate beside another, in GiB; `0` disables it.
pub const BESIDE_GIB_VAR: &str = "SPACE_SCUFFLE_GATE_BESIDE_ANON_GIB";

/// The threshold when [`BESIDE_GIB_VAR`] is unset, in GiB: 50 GiB of the 70 GiB slice
/// limit the owner set on 2026-12-30 (before: 70 of 90, Q0252 item 5; gates peak at 9 to 46 GiB).
pub const DEFAULT_BESIDE_GIB: u64 = 50;

/// File extension of a ticket in the queue directory.
const TICKET_EXTENSION: &str = "ticket";

/// Who is served first. The declaration order is the service order: [`Priority::Merge`] first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// A landing: `cargo gate merge <branch>`. It runs alone.
    Merge,
    /// `cargo gate quick`. It may run beside a [`Priority::Package`] holder.
    Quick,
    /// `cargo gate package`, `cargo gate full`, and plain test runs under `cargo gate lock`.
    Package,
}

impl Priority {
    /// The name used in tickets, holder records and on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Quick => "quick",
            Self::Package => "package",
        }
    }

    /// Parses [`Self::name`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "merge" => Some(Self::Merge),
            "quick" => Some(Self::Quick),
            "package" => Some(Self::Package),
            _ => None,
        }
    }

    /// The priority of the holder whose record names `what` (a tier, `merge <branch>`, or
    /// `lock <priority>: <command>`): a lock held with no readable record (`flock(1)`, a record
    /// of another format) counts as [`Self::Package`], the plain test runs it stands for.
    #[must_use]
    pub fn of_holder(what: Option<&str>) -> Self {
        let Some(what) = what else {
            return Self::Package;
        };
        if what == "merge" || what.starts_with("merge ") {
            return Self::Merge;
        }
        if what == "quick" {
            return Self::Quick;
        }
        what.strip_prefix("lock ")
            .and_then(|rest| rest.split(':').next())
            .and_then(Self::parse)
            .unwrap_or(Self::Package)
    }
}

/// A waiter's place in the queue: one file `<arrival>-<pid>.ticket` in the queue directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    /// How urgent the waiter is.
    pub priority: Priority,
    /// When it entered the queue, in nanoseconds since the Unix epoch.
    pub arrived_ns: u64,
    /// Its process ID.
    pub pid: u32,
    /// Its start time in clock ticks since boot (`/proc/<pid>/stat` field 22), which tells a
    /// reused pid from the waiter; `None` where `/proc` cannot be read.
    pub start_ticks: Option<u64>,
    /// What it will run, for the waiting message: a tier, `merge <branch>`, or a command.
    pub what: String,
}

impl Ticket {
    /// The ticket's file name: arrival first, zero-padded, so a directory listing sorts by it.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{:020}-{}.{TICKET_EXTENSION}", self.arrived_ns, self.pid)
    }

    /// The ticket as one tab-separated line.
    #[must_use]
    pub fn to_record(&self) -> String {
        let start = self
            .start_ticks
            .map_or_else(String::new, |ticks| format!("\tstart={ticks}"));
        format!(
            "priority={}\tarrived={}\tpid={}{start}\twhat={}\n",
            self.priority.name(),
            self.arrived_ns,
            self.pid,
            self.what.replace(['\t', '\n'], " ")
        )
    }

    /// Parses [`Self::to_record`]; `None` for anything else. Unknown keys are ignored, so a
    /// later version may add fields without breaking older readers.
    #[must_use]
    pub fn parse(record: &str) -> Option<Self> {
        let line = record.lines().next()?;
        let mut priority = None;
        let mut arrived = None;
        let mut pid = None;
        let mut start_ticks = None;
        let mut what = String::new();
        for field in line.split('\t') {
            let (key, value) = field.split_once('=')?;
            match key {
                "priority" => priority = Priority::parse(value),
                "arrived" => arrived = value.parse().ok(),
                "pid" => pid = value.parse().ok(),
                "start" => start_ticks = value.parse().ok(),
                "what" => what = value.to_string(),
                _ => {}
            }
        }
        Some(Self {
            priority: priority?,
            arrived_ns: arrived?,
            pid: pid?,
            start_ticks,
            what,
        })
    }

    /// The service order: priority, then arrival, then pid.
    #[must_use]
    pub fn service_order(&self, other: &Self) -> Ordering {
        (self.priority, self.arrived_ns, self.pid).cmp(&(
            other.priority,
            other.arrived_ns,
            other.pid,
        ))
    }
}

/// What `/proc` says about a pid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liveness {
    /// No such process, or a zombie: it will never take the lock.
    Gone,
    /// A running process, with its start time when readable.
    Alive {
        /// Its start time in clock ticks since boot.
        start_ticks: Option<u64>,
    },
    /// Nothing is known: there is no `/proc`, or the read failed for another reason than the
    /// process being gone. Treated as alive.
    Unknown,
}

/// Whether `ticket` is stale given what `/proc` says about its pid: the process is gone, or the
/// pid now belongs to a process that started at another time.
#[must_use]
pub fn is_stale(ticket: &Ticket, liveness: Liveness) -> bool {
    match liveness {
        Liveness::Gone => true,
        Liveness::Alive { start_ticks } => matches!(
            (ticket.start_ticks, start_ticks),
            (Some(recorded), Some(now)) if recorded != now
        ),
        Liveness::Unknown => false,
    }
}

/// How many live tickets of `tickets` are served before `mine`; zero means `mine` is first.
#[must_use]
pub fn position(tickets: &[Ticket], mine: &Ticket) -> usize {
    tickets
        .iter()
        .filter(|ticket| ticket.service_order(mine) == Ordering::Less)
        .count()
}

/// Whether a `quick` gate may start beside the gate that holds the lock.
///
/// `holder` is that gate's priority, `anon_mib` the slice's live anonymous memory in MiB (if a
/// reading exists) and `threshold_mib` the most it may be. Only a [`Priority::Package`] holder
/// admits a second gate: never two `package` gates (the second waits for the lock itself) and
/// never anything beside a landing.
#[must_use]
pub fn may_run_beside(holder: Priority, anon_mib: Option<u64>, threshold_mib: u64) -> bool {
    holder == Priority::Package && anon_mib.is_some_and(|anon| anon < threshold_mib)
}

/// Where the reading for [`may_run_beside`] comes from, and its threshold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BesideRule {
    /// The cgroup `memory.stat` file whose `anon` is read; `None` disables gates beside others.
    pub anon_stat: Option<PathBuf>,
    /// The threshold in MiB; zero disables gates beside others.
    pub threshold_mib: u64,
}

impl BesideRule {
    /// The rule for this process: [`ANON_STAT_VAR`] or the gate's limited cgroup, and
    /// [`BESIDE_GIB_VAR`] or [`DEFAULT_BESIDE_GIB`].
    ///
    /// # Errors
    /// [`GateError::Usage`] when [`BESIDE_GIB_VAR`] is not a whole number of GiB.
    pub fn from_env() -> Result<Self, GateError> {
        let anon_stat = std::env::var_os(ANON_STAT_VAR)
            .map(PathBuf::from)
            .or_else(|| {
                crate::memory::MemorySource::discover()
                    .cgroup
                    .map(|dir| dir.join("memory.stat"))
            });
        let threshold_mib = threshold_from_var(std::env::var(BESIDE_GIB_VAR).ok().as_deref())?;
        Ok(Self {
            anon_stat,
            threshold_mib,
        })
    }

    /// A rule that never admits a gate beside another.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            anon_stat: None,
            threshold_mib: 0,
        }
    }

    /// The live anon of [`Self::anon_stat`] in MiB, if readable.
    #[must_use]
    pub fn live_anon_mib(&self) -> Option<u64> {
        let text = fs::read_to_string(self.anon_stat.as_ref()?).ok()?;
        crate::memory::parse_memory_stat_anon(&text).map(crate::memory::mib)
    }

    /// Whether a `quick` gate may start beside a holder of priority `holder` now.
    #[must_use]
    pub fn admits(&self, holder: Priority) -> bool {
        self.threshold_mib > 0 && may_run_beside(holder, self.live_anon_mib(), self.threshold_mib)
    }
}

/// The threshold in MiB from the value of [`BESIDE_GIB_VAR`], [`DEFAULT_BESIDE_GIB`] if unset.
///
/// # Errors
/// [`GateError::Usage`] when the value is not a whole number.
pub fn threshold_from_var(value: Option<&str>) -> Result<u64, GateError> {
    let gib = match value {
        None => DEFAULT_BESIDE_GIB,
        Some(text) => text.trim().parse::<u64>().map_err(|_| {
            GateError::Usage(format!(
                "{BESIDE_GIB_VAR}={text} is not a whole number of GiB"
            ))
        })?,
    };
    Ok(gib.saturating_mul(1024))
}

/// Reads the liveness of `pid` from `/proc/<pid>/stat`.
#[must_use]
pub fn read_liveness(pid: u32) -> Liveness {
    if !Path::new("/proc/self/stat").exists() {
        return Liveness::Unknown;
    }
    liveness_of_read(fs::read_to_string(format!("/proc/{pid}/stat")))
}

/// Linux's `ESRCH`, "no such process": how reading a `stat` file fails when its process ends
/// between the open and the read.
const NO_SUCH_PROCESS: i32 = 3;

/// The liveness one read of a `/proc/<pid>/stat` shows. Only "no such file" and "no such
/// process" say that the process is gone. Any other failure (no file handle or memory left, not
/// permitted) is the reader's trouble and says nothing about the process.
fn liveness_of_read(read: std::io::Result<String>) -> Liveness {
    match read {
        Ok(stat) => liveness_of_stat(&stat),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                || error.raw_os_error() == Some(NO_SUCH_PROCESS) =>
        {
            Liveness::Gone
        }
        Err(_) => Liveness::Unknown,
    }
}

/// The liveness a `/proc/<pid>/stat` text shows: a zombie is gone; else alive, with the start
/// time (field 22, the 20th after the command name) when present.
#[must_use]
pub fn liveness_of_stat(stat: &str) -> Liveness {
    let Some((_, after_name)) = stat.rsplit_once(')') else {
        return Liveness::Alive { start_ticks: None };
    };
    let mut fields = after_name.split_whitespace();
    if fields.next() == Some("Z") {
        return Liveness::Gone;
    }
    Liveness::Alive {
        start_ticks: fields.nth(18).and_then(|ticks| ticks.parse().ok()),
    }
}

/// Nanoseconds since the Unix epoch; zero on a clock before 1970.
fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
}

/// The queue directory beside a lock file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queue {
    /// `<lock>.queue`.
    dir: PathBuf,
}

impl Queue {
    /// The queue of the lock at `lock`: the directory `<lock>.queue` beside it.
    #[must_use]
    pub fn for_lock(lock: &Path) -> Self {
        let mut name = lock.as_os_str().to_os_string();
        name.push(".queue");
        Self {
            dir: PathBuf::from(name),
        }
    }

    /// The queue directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Enters the queue as this process with `priority`, waiting to run `what`.
    ///
    /// # Errors
    /// [`GateError::Io`] when the directory or the ticket cannot be written.
    pub fn enter(&self, priority: Priority, what: &str) -> Result<TicketGuard, GateError> {
        let pid = std::process::id();
        let start_ticks = match read_liveness(pid) {
            Liveness::Alive { start_ticks } => start_ticks,
            Liveness::Gone | Liveness::Unknown => None,
        };
        let ticket = Ticket {
            priority,
            arrived_ns: now_ns(),
            pid,
            start_ticks,
            what: what.to_string(),
        };
        self.write(&ticket)?;
        Ok(TicketGuard {
            path: self.dir.join(ticket.file_name()),
            ticket,
        })
    }

    /// Writes `ticket` whole: a hidden temporary file, renamed into place.
    fn write(&self, ticket: &Ticket) -> Result<(), GateError> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| GateError::Io { path, source }
        };
        fs::create_dir_all(&self.dir).map_err(io(&self.dir))?;
        let name = ticket.file_name();
        let temporary = self.dir.join(format!(".{name}.tmp"));
        let mut file = fs::File::create(&temporary).map_err(io(&temporary))?;
        file.write_all(ticket.to_record().as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(io(&temporary))?;
        let path = self.dir.join(name);
        fs::rename(&temporary, &path).map_err(io(&path))
    }

    /// The live tickets in service order, after removing every stale ticket and stale temporary
    /// file; `liveness` reports on a pid ([`read_liveness`] in production).
    ///
    /// # Errors
    /// [`GateError::Io`] when the directory cannot be listed; a vanished entry (another waiter
    /// left or cleaned it) is skipped.
    pub fn live_tickets(
        &self,
        liveness: &dyn Fn(u32) -> Liveness,
    ) -> Result<Vec<Ticket>, GateError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(GateError::Io {
                    path: self.dir.clone(),
                    source,
                })
            }
        };
        let mut live = Vec::new();
        for entry in entries.map_while(Result::ok) {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(pid) = temporary_pid(&name) {
                if liveness(pid) == Liveness::Gone {
                    remove_quietly(&path);
                }
                continue;
            }
            if path.extension().is_none_or(|ext| ext != TICKET_EXTENSION) {
                continue;
            }
            // A ticket removed between the listing and this read has left the queue.
            let Some(ticket) = fs::read_to_string(&path)
                .ok()
                .as_deref()
                .and_then(Ticket::parse)
            else {
                continue;
            };
            if is_stale(&ticket, liveness(ticket.pid)) {
                remove_quietly(&path);
            } else {
                live.push(ticket);
            }
        }
        live.sort_by(Ticket::service_order);
        Ok(live)
    }
}

/// The pid in a temporary ticket name `.<arrival>-<pid>.ticket.tmp`, or `None` for any other name.
fn temporary_pid(name: &str) -> Option<u32> {
    let stem = name.strip_prefix('.')?.strip_suffix(".ticket.tmp")?;
    stem.rsplit_once('-')?.1.parse().ok()
}

/// Removes `path`, ignoring an entry already gone or another reader's concurrent removal: the
/// outcome sought, no ticket, holds either way.
fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "cargo gate: could not remove the stale queue entry {}: {error}",
                path.display()
            );
        }
    }
}

/// This process's ticket; dropping it leaves the queue.
#[derive(Debug)]
pub struct TicketGuard {
    /// The ticket file.
    path: PathBuf,
    /// The ticket.
    ticket: Ticket,
}

impl TicketGuard {
    /// The ticket.
    #[must_use]
    pub fn ticket(&self) -> &Ticket {
        &self.ticket
    }
}

impl Drop for TicketGuard {
    fn drop(&mut self) {
        remove_quietly(&self.path);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn ticket(priority: Priority, arrived_ns: u64, pid: u32) -> Ticket {
        Ticket {
            priority,
            arrived_ns,
            pid,
            start_ticks: Some(100),
            what: priority.name().to_string(),
        }
    }

    #[test]
    fn merge_is_served_before_quick_before_package_whatever_the_arrival() {
        let package = ticket(Priority::Package, 1, 10);
        let quick = ticket(Priority::Quick, 2, 11);
        let merge = ticket(Priority::Merge, 3, 12);
        let all = [package.clone(), quick.clone(), merge.clone()];
        assert_eq!(position(&all, &merge), 0);
        assert_eq!(position(&all, &quick), 1);
        assert_eq!(position(&all, &package), 2);
    }

    #[test]
    fn within_a_priority_the_earliest_arrival_then_the_lowest_pid_goes_first() {
        let early = ticket(Priority::Package, 5, 99);
        let late = ticket(Priority::Package, 9, 1);
        let tie = ticket(Priority::Package, 5, 100);
        let all = [late.clone(), tie.clone(), early.clone()];
        assert_eq!(position(&all, &early), 0);
        assert_eq!(position(&all, &tie), 1);
        assert_eq!(position(&all, &late), 2);
        let mut sorted = all.to_vec();
        sorted.sort_by(Ticket::service_order);
        assert_eq!(sorted, [early, tie, late]);
    }

    #[test]
    fn a_ticket_is_stale_when_its_process_is_gone_or_its_pid_was_reused() {
        let mine = ticket(Priority::Quick, 1, 7);
        assert!(is_stale(&mine, Liveness::Gone));
        assert!(!is_stale(
            &mine,
            Liveness::Alive {
                start_ticks: Some(100)
            }
        ));
        assert!(is_stale(
            &mine,
            Liveness::Alive {
                start_ticks: Some(101)
            }
        ));
        assert!(!is_stale(&mine, Liveness::Alive { start_ticks: None }));
        assert!(!is_stale(&mine, Liveness::Unknown), "unknown waits");
    }

    #[test]
    fn stat_text_gives_zombies_as_gone_and_the_start_time_of_the_living() {
        let alive = "42 (a (b) c) S 1 42 42 0 -1 4194560 1 0 0 0 3 4 0 0 20 0 1 0 987654 1000 10";
        assert_eq!(
            liveness_of_stat(alive),
            Liveness::Alive {
                start_ticks: Some(987_654)
            }
        );
        let zombie = "43 (gate) Z 1 43 43 0 -1 4194560 1 0 0 0 3 4 0 0 20 0 1 0 5 0 0";
        assert_eq!(liveness_of_stat(zombie), Liveness::Gone);
        assert_eq!(
            liveness_of_stat("short"),
            Liveness::Alive { start_ticks: None }
        );
    }

    #[test]
    fn only_a_missing_process_reads_as_gone() {
        let failed = |code| liveness_of_read(Err(std::io::Error::from_raw_os_error(code)));
        // ENOENT and ESRCH.
        for code in [2, NO_SUCH_PROCESS] {
            assert_eq!(failed(code), Liveness::Gone, "errno {code}");
        }
        // EPERM, EINTR, EIO, ENOMEM, EACCES, ENFILE, EMFILE.
        for code in [1, 4, 5, 12, 13, 23, 24] {
            assert_eq!(failed(code), Liveness::Unknown, "errno {code}");
        }
        assert_eq!(
            liveness_of_read(Err(std::io::ErrorKind::InvalidData.into())),
            Liveness::Unknown
        );
    }

    #[test]
    fn the_own_process_reads_as_alive_with_a_start_time() {
        match read_liveness(std::process::id()) {
            Liveness::Alive { start_ticks } => assert!(start_ticks.is_some()),
            other => panic!("this process must read as alive: {other:?}"),
        }
    }

    #[test]
    fn a_quick_gate_runs_beside_a_package_gate_only_below_the_threshold() {
        let limit = 70 * 1024;
        assert!(may_run_beside(Priority::Package, Some(limit - 1), limit));
        assert!(!may_run_beside(Priority::Package, Some(limit), limit));
        assert!(
            !may_run_beside(Priority::Package, None, limit),
            "no reading, no admission"
        );
        assert!(
            !may_run_beside(Priority::Merge, Some(0), limit),
            "never beside a landing"
        );
        assert!(
            !may_run_beside(Priority::Quick, Some(0), limit),
            "never two quick gates"
        );
    }

    #[test]
    fn holder_records_map_to_priorities_and_an_unrecorded_holder_is_a_package() {
        assert_eq!(Priority::of_holder(Some("merge feature")), Priority::Merge);
        assert_eq!(Priority::of_holder(Some("quick")), Priority::Quick);
        assert_eq!(Priority::of_holder(Some("package")), Priority::Package);
        assert_eq!(Priority::of_holder(Some("full")), Priority::Package);
        assert_eq!(
            Priority::of_holder(Some("lock quick: cargo test -p gate")),
            Priority::Quick
        );
        assert_eq!(Priority::of_holder(Some("lock merge: x")), Priority::Merge);
        assert_eq!(Priority::of_holder(None), Priority::Package);
        assert_eq!(Priority::of_holder(Some("mergex")), Priority::Package);
    }

    #[test]
    fn the_threshold_comes_from_the_variable_or_the_default() -> Result<(), GateError> {
        assert_eq!(threshold_from_var(None)?, 50 * 1024);
        assert_eq!(threshold_from_var(Some("40"))?, 40 * 1024);
        assert_eq!(threshold_from_var(Some("0"))?, 0);
        assert!(threshold_from_var(Some("lots")).is_err());
        Ok(())
    }

    #[test]
    fn the_rule_reads_anon_from_the_configured_stat_file() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let stat = dir.path().join("memory.stat");
        let write = |gib: u64| {
            fs::write(&stat, format!("file 1\nanon {}\nkernel 0\n", gib << 30))
                .expect("invariant: the temporary directory is writable");
        };
        let rule = BesideRule {
            anon_stat: Some(stat.clone()),
            threshold_mib: 70 * 1024,
        };
        write(30);
        assert_eq!(rule.live_anon_mib(), Some(30 * 1024));
        assert!(rule.admits(Priority::Package));
        write(75);
        assert!(!rule.admits(Priority::Package));
        assert!(!BesideRule::disabled().admits(Priority::Package));
        let missing = BesideRule {
            anon_stat: Some(dir.path().join("absent")),
            threshold_mib: 70 * 1024,
        };
        assert!(!missing.admits(Priority::Package));
        Ok(())
    }

    #[test]
    fn records_round_trip_and_foreign_text_is_no_ticket() {
        let mine = Ticket {
            what: "lock package: cargo\ttest".to_string(),
            ..ticket(Priority::Package, 12, 34)
        };
        let parsed = Ticket::parse(&mine.to_record()).expect("invariant: a record parses");
        assert_eq!(parsed.what, "lock package: cargo test");
        assert_eq!(parsed.priority, Priority::Package);
        assert_eq!(parsed.start_ticks, Some(100));
        assert_eq!(Ticket::parse("nothing"), None);
        assert_eq!(Ticket::parse("priority=urgent\tarrived=1\tpid=2"), None);
        assert!(Ticket::parse("priority=quick\tarrived=1\tpid=2\tfuture=yes").is_some());
        assert_eq!(
            temporary_pid(".00000000000000000012-34.ticket.tmp"),
            Some(34)
        );
        assert_eq!(temporary_pid("00000000000000000012-34.ticket"), None);
    }

    #[test]
    fn the_queue_lists_live_tickets_in_order_and_removes_stale_ones() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let queue = Queue::for_lock(&dir.path().join("gate.lock"));
        assert!(queue.dir().ends_with("gate.lock.queue"));
        assert_eq!(queue.live_tickets(&|_| Liveness::Gone)?, Vec::new());
        let alive_pids = [1_u32, 2, 3];
        for (priority, arrived, pid) in [
            (Priority::Package, 1, 1),
            (Priority::Merge, 3, 2),
            (Priority::Quick, 2, 3),
            (Priority::Merge, 0, 4),
        ] {
            queue.write(&ticket(priority, arrived, pid))?;
        }
        // A crash between create and rename leaves a temporary file; a foreign file stays.
        fs::write(
            queue.dir().join(".00000000000000000009-5.ticket.tmp"),
            "half",
        )
        .expect("invariant: writable");
        fs::write(queue.dir().join("README"), "not a ticket").expect("invariant: writable");
        let liveness = |pid: u32| {
            if alive_pids.contains(&pid) {
                Liveness::Alive {
                    start_ticks: Some(100),
                }
            } else {
                Liveness::Gone
            }
        };
        let live = queue.live_tickets(&liveness)?;
        let pids: Vec<u32> = live.iter().map(|t| t.pid).collect();
        assert_eq!(
            pids,
            [2, 3, 1],
            "merge, quick, package; the dead merge is gone"
        );
        let left: Vec<String> = fs::read_dir(queue.dir())
            .expect("invariant: the queue exists")
            .map_while(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            left.len(),
            4,
            "three live tickets and the foreign file: {left:?}"
        );
        assert!(left.iter().any(|name| name == "README"));
        Ok(())
    }

    #[test]
    fn a_ticket_guard_enters_as_this_process_and_leaves_on_drop() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: PathBuf::from("tempdir"),
            source,
        })?;
        let queue = Queue::for_lock(&dir.path().join("gate.lock"));
        let guard = queue.enter(Priority::Quick, "quick")?;
        assert_eq!(guard.ticket().pid, std::process::id());
        let live = queue.live_tickets(&read_liveness)?;
        assert_eq!(live, [guard.ticket().clone()]);
        assert_eq!(position(&live, guard.ticket()), 0);
        drop(guard);
        assert_eq!(queue.live_tickets(&read_liveness)?, Vec::new());
        Ok(())
    }
}
