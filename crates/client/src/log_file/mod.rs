//! The log of a game a person plays, kept in a file they can send.
//!
//! # Responsibility
//! [`LogFile`] is that file: `log-<date>-<time>.txt` (UTC) beside the settings
//! ([`user_folders::config`]). It takes every line of the log ([`layer`]), what the program says before
//! there is a log ([`LogFile::say`]) and every panic ([`LogFile::note_panics`]). The files of the last
//! [`KEPT`] starts are kept. [`journal`] writes how the match goes, and [`discretion`] takes out of every line
//! what is nobody's business.
//!
//! # How it works
//! ```text
//! any thread   formats a line and puts it into a queue, or counts it as missing when the queue is full
//! log thread   tidies the line and writes it at once, without a buffer of its own
//! ```
//! So a disk that is slow or full holds no picture up, and what is written survives a crash of the
//! game. Whoever ends the program waits a moment for the queue ([`LogFile::flush`]).
//!
//! # Invariants
//! - Only the client program opens a file, for a run a person plays. Tests, captures and tools have none.
//! - No failure of the file ends or stops the game. The window beside the game says so, once.

pub mod discretion;
pub mod journal;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::log::tracing_subscriber::fmt::{self, MakeWriter};
use bevy::log::BoxedLayer;
use bevy::prelude::*;

use crate::content_identity::build_label;
use crate::user_folders;
use discretion::Discretion;

/// Files that are there at most: that of this start and those before it.
pub const KEPT: usize = 5;

/// Bytes after which a file takes no more lines.
const LIMIT: u64 = 5_000_000;

/// Bytes a file may have beyond [`LIMIT`] for panics, which matter more than what filled it.
const PANIC_ROOM: u64 = 64 << 10;

/// Lines that may wait for the disk.
const QUEUE: usize = 4096;

/// Longest time the end of the program waits for the disk, for each of two steps.
const PATIENCE: Duration = Duration::from_secs(1);

/// Names tried when another start has the one of this second.
const NAME_ATTEMPTS: u64 = 100;

/// What a file's name begins and ends with, around the time of the start.
const NAME: [&str; 2] = ["log-", ".txt"];

/// The commit this program was built from. `tools/package/package.py` sets it.
const COMMIT: Option<&str> = option_env!("SPACE_SCUFFLE_COMMIT");

/// Why there is no log file.
#[derive(Debug, thiserror::Error)]
pub enum LogFileError {
    /// The system names no folder for settings.
    #[error("this system names no folder for the user's settings")]
    NoFolder,
    /// The folder or the file cannot be made.
    #[error("{}: {source}", crate::user_folders::shown(path))]
    Io {
        /// What was to be made.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
}

/// What the log thread is given.
#[derive(Debug)]
enum Entry {
    Line(String),
    Panic(String),
    /// Everything before it is written once this is answered.
    Flush(SyncSender<()>),
}

/// Lines the queue had no room for.
#[derive(Debug, Default)]
struct Missing {
    /// Lines since the file last said so.
    lines: AtomicU64,
    /// Whether the window has been told.
    is_told: AtomicBool,
}

/// The file the log of this start goes into. Its clones are the same file. See the
/// [module docs](self).
#[derive(Resource, Clone, Debug)]
pub struct LogFile {
    path: PathBuf,
    entries: SyncSender<Entry>,
    missing: Arc<Missing>,
}

impl PartialEq for LogFile {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl Eq for LogFile {}

impl LogFile {
    /// Makes the file of this start for the user who runs this program. Only the client program may
    /// ask for it.
    ///
    /// # Errors
    /// [`LogFileError`] when the environment names no folder, or the file cannot be made.
    pub fn of_player() -> Result<Self, LogFileError> {
        let folder = user_folders::config().ok_or(LogFileError::NoFolder)?;
        Self::within(&folder, SystemTime::now())
    }

    /// Makes the file of a start at `now` in `folder`, which is made too, removes the files of all but the
    /// last starts before it, and writes the first lines.
    ///
    /// # Errors
    /// [`LogFileError::Io`] when the folder, the file or the thread that writes cannot be made.
    pub fn within(folder: &Path, now: SystemTime) -> Result<Self, LogFileError> {
        let failed = |path: &Path, source| LogFileError::Io {
            path: path.to_owned(),
            source,
        };
        std::fs::create_dir_all(folder).map_err(|source| failed(folder, source))?;
        remove_old(folder).map_err(|source| failed(folder, source))?;
        let (path, file) = create(folder, now)?;
        let (entries, queue) = sync_channel(QUEUE);
        let log = Self {
            path,
            entries,
            missing: Arc::default(),
        };
        let missing = Arc::clone(&log.missing);
        std::thread::Builder::new()
            .name("log file".into())
            .spawn(move || {
                let discretion = Discretion::of_this_user();
                if let Err(error) = keep(file, &queue, &missing.lines, &discretion) {
                    tell_window(&format!(
                        "The log file ends here, and the game goes on: {error}"
                    ));
                }
            })
            .map_err(|source| failed(&log.path, source))?;
        log.say(&format!(
            "Space Scuffle, commit {}, build {}",
            COMMIT.unwrap_or("unknown (not built by tools/package)"),
            build_label()
        ));
        log.say(&format!(
            "System: {} on {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        Ok(log)
    }

    /// Where the file is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `text`, for what is said while there is no log to say it in.
    pub fn say(&self, text: &str) {
        self.offer(format!("{}  INFO {text}\n", stamp(SystemTime::now())));
    }

    /// Has the text and the place of every panic from now on written, before what is done about a
    /// panic otherwise.
    pub fn note_panics(&self) {
        let log = self.clone();
        let otherwise = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("without a name").to_owned();
            let time = stamp(SystemTime::now());
            log.insist(Entry::Panic(format!(
                "{time} ERROR thread '{name}' {panic}\n"
            )));
            log.flush();
            otherwise(panic);
        }));
    }

    /// Waits until everything said so far is written, but not long if the disk does not answer.
    pub fn flush(&self) {
        let (done, wait) = sync_channel(1);
        if self.insist(Entry::Flush(done)) {
            // Too late or no thread any more: nothing is left to be done about it.
            let _ = wait.recv_timeout(PATIENCE);
        }
    }

    /// Puts `line` into the queue if there is room. Never waits.
    fn offer(&self, line: String) {
        if let Err(TrySendError::Full(_)) = self.entries.try_send(Entry::Line(line)) {
            self.missing.lines.fetch_add(1, Ordering::Relaxed);
            if !self.missing.is_told.swap(true, Ordering::Relaxed) {
                tell_window("The disk is slow: lines will be missing in the log file");
            }
        }
    }

    /// Puts `entry` into the queue as soon as there is room. Returns whether it got there in time.
    fn insist(&self, mut entry: Entry) -> bool {
        let until = Instant::now() + PATIENCE;
        loop {
            match self.entries.try_send(entry) {
                Ok(()) => return true,
                Err(TrySendError::Full(back)) if Instant::now() < until => entry = back,
                Err(_) => return false,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// One line of the log on its way into the file.
#[derive(Debug)]
pub struct LineWriter<'a>(&'a LogFile);

impl Write for LineWriter<'_> {
    /// Takes `bytes` as one line: the log gives each of its lines whole.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.offer(String::from_utf8_lossy(bytes).into_owned());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogFile {
    type Writer = LineWriter<'a>;

    fn make_writer(&'a self) -> LineWriter<'a> {
        LineWriter(self)
    }
}

/// The part of the log that writes into the [`LogFile`] of `app`, if it has one: the lines of the
/// window, without colours. For [`bevy::log::LogPlugin::custom_layer`].
pub fn layer(app: &mut App) -> Option<BoxedLayer> {
    let log = app.world().get_resource::<LogFile>()?.clone();
    Some(Box::new(
        fmt::Layer::default().with_ansi(false).with_writer(log),
    ))
}

/// Writes `text` into the window beside the game, and not into the log, which leads back here. A window
/// that is gone needs no line.
fn tell_window(text: &str) {
    drop(writeln!(io::stderr(), "{text}"));
}

/// Writes what comes out of `queue` into `file` until nobody can say anything any more. `missing`
/// counts the lines that did not get into the queue.
///
/// # Errors
/// The first failure to write. The queue should be given up then.
fn keep(
    mut file: impl Write,
    queue: &Receiver<Entry>,
    missing: &AtomicU64,
    discretion: &Discretion,
) -> io::Result<()> {
    let mut written = 0;
    let mut is_full = false;
    for entry in queue {
        let (text, limit) = match entry {
            Entry::Flush(done) => {
                // Whoever asked may have stopped waiting.
                let _ = done.send(());
                continue;
            }
            Entry::Line(_) if is_full => continue,
            Entry::Line(text) => (text, LIMIT),
            Entry::Panic(text) => (text, LIMIT + PANIC_ROOM),
        };
        let mut text = discretion.tidy(&text);
        let gone = missing.swap(0, Ordering::Relaxed);
        if gone > 0 {
            text = format!("({gone} lines are missing here: the disk was too slow.)\n{text}");
        }
        let length = u64::try_from(text.len()).unwrap_or(u64::MAX);
        if written + length <= limit {
            file.write_all(text.as_bytes())?;
            written += length;
        } else if !is_full {
            is_full = true;
            let megabytes = LIMIT / 1_000_000;
            writeln!(
                file,
                "The log ends here, because this file has reached {megabytes} MB. The game went on."
            )?;
        }
    }
    Ok(())
}

/// Whether `name` is one [`create`] gives.
fn is_log(name: &str) -> bool {
    let [start, end] = NAME;
    let time = name
        .strip_prefix(start)
        .and_then(|rest| rest.strip_suffix(end));
    time.is_some_and(|time| {
        time.len() == "2026-12-30-235959".len()
            && time.bytes().all(|it| it == b'-' || it.is_ascii_digit())
    })
}

/// Removes the oldest logs in `folder` until there is room for another one. One that cannot be removed,
/// perhaps because it is open, stays.
fn remove_old(folder: &Path) -> io::Result<()> {
    let mut names: Vec<_> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| is_log(name))
        .collect();
    // The names sort by time.
    names.sort_unstable();
    let old = (names.len() + 1).saturating_sub(KEPT);
    for name in names.iter().take(old) {
        if let Err(error) = std::fs::remove_file(folder.join(name)) {
            tell_window(&format!("The old log {name} is left behind: {error}"));
        }
    }
    Ok(())
}

/// Makes a file in `folder` named after `now`, or after the next second no other start has.
fn create(folder: &Path, now: SystemTime) -> Result<(PathBuf, std::fs::File), LogFileError> {
    let mut attempt = 0;
    loop {
        let [year, month, day, hour, minute, second] = calendar(now + Duration::from_secs(attempt));
        let [start, end] = NAME;
        let path = folder.join(format!(
            "{start}{year:04}-{month:02}-{day:02}-{hour:02}{minute:02}{second:02}{end}"
        ));
        match std::fs::File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists && attempt < NAME_ATTEMPTS =>
            {
                attempt += 1;
            }
            Err(source) => return Err(LogFileError::Io { path, source }),
        }
    }
}

/// `time` as the lines of the log give it: UTC, to the microsecond.
fn stamp(time: SystemTime) -> String {
    let [year, month, day, hour, minute, second] = calendar(time);
    let part = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_micros();
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{part:06}Z")
}

/// Year, month, day, hour, minute and second of `time` in UTC. A time before 1970 counts as its start.
fn calendar(time: SystemTime) -> [u64; 6] {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Years that begin in March have the leap day at their end, and 400 of them always have the same
    // number of days. 719,468 days lie between the first of March of the year 0 and 1970.
    let days = seconds / 86_400 + 719_468;
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    [
        year,
        month,
        day,
        seconds / 3_600 % 24,
        seconds / 60 % 60,
        seconds % 60,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// What [`keep`] writes of `entries`, with `missing` lines before the first.
    fn kept(entries: Vec<Entry>, missing: u64) -> io::Result<String> {
        let (send, queue) = sync_channel(entries.len());
        for entry in entries {
            assert!(send.try_send(entry).is_ok());
        }
        drop(send);
        let mut file = Vec::new();
        keep(
            &mut file,
            &queue,
            &AtomicU64::new(missing),
            &Discretion::of(&[]),
        )?;
        Ok(String::from_utf8_lossy(&file).into_owned())
    }

    #[test]
    fn the_calendar_knows_leap_years_and_the_ends_of_years() {
        assert_eq!(stamp(at(0)), "1970-01-01T00:00:00.000000Z");
        assert_eq!(stamp(at(951_868_799)), "2000-02-29T23:59:59.000000Z");
        assert_eq!(stamp(at(951_868_800)), "2000-03-01T00:00:00.000000Z");
        assert_eq!(stamp(at(1_798_761_599)), "2026-12-31T23:59:59.000000Z");
        assert_eq!(stamp(at(1_798_761_600)), "2027-01-01T00:00:00.000000Z");
        assert_eq!(stamp(at(4_107_542_400)), "2100-03-01T00:00:00.000000Z");
    }

    #[test]
    fn the_last_five_starts_are_kept_and_nothing_else_is_touched() -> TestResult {
        let folder = tempfile::tempdir()?;
        let others = ["settings.ron", "log-mine.txt", "log-2026-12-30-1200.txt"];
        for name in others {
            std::fs::write(folder.path().join(name), "")?;
        }
        // Two starts in the same second, and five more.
        let starts = [0, 0, 60, 3_600, 7_200, 86_400, 90_000];
        for seconds in starts {
            LogFile::within(folder.path(), at(1_798_761_590 + seconds))?.flush();
        }
        let mut names: Vec<_> = std::fs::read_dir(folder.path())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| !others.contains(&name.as_str()))
            .collect();
        names.sort_unstable();
        let expected = [
            "log-2027-01-01-000050.txt",
            "log-2027-01-01-005950.txt",
            "log-2027-01-01-015950.txt",
            "log-2027-01-01-235950.txt",
            "log-2027-01-02-005950.txt",
        ];
        assert_eq!(names, expected);
        for name in others {
            assert!(folder.path().join(name).exists(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_full_file_says_so_once_and_still_takes_a_panic() -> TestResult {
        let line = || Entry::Line(format!("{}\n", "x".repeat(999_999)));
        let mut entries: Vec<_> = (0..8).map(|_| line()).collect();
        entries.push(Entry::Panic("it broke\n".into()));
        let text = kept(entries, 0)?;
        assert_eq!(text.matches("xx\n").count(), 5);
        assert_eq!(text.matches("The log ends here").count(), 1);
        assert!(text.ends_with("The game went on.\nit broke\n"));
        Ok(())
    }

    #[test]
    fn lines_that_found_no_room_are_counted() -> TestResult {
        let text = kept(vec![Entry::Line("next\n".into())], 3)?;
        assert_eq!(
            text,
            "(3 lines are missing here: the disk was too slow.)\nnext\n"
        );
        Ok(())
    }

    #[test]
    fn a_disk_that_hangs_holds_nobody_up() {
        // Nothing is ever taken out of the queue.
        let (entries, _queue) = sync_channel(2);
        let log = LogFile {
            path: PathBuf::new(),
            entries,
            missing: Arc::default(),
        };
        let start = Instant::now();
        for _ in 0..1_000 {
            log.say("a line");
        }
        assert!(start.elapsed() < Duration::from_millis(500));
        assert_eq!(log.missing.lines.load(Ordering::Relaxed), 998);
    }

    #[test]
    fn a_full_disk_ends_the_file_and_not_the_game() {
        /// A disk without room.
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (entries, queue) = sync_channel(2);
        let log = LogFile {
            path: PathBuf::new(),
            entries,
            missing: Arc::default(),
        };
        log.say("a line");
        let ended = keep(Full, &queue, &AtomicU64::new(0), &Discretion::of(&[]));
        assert!(ended.is_err());
        drop(queue);
        for _ in 0..10 {
            log.say("another");
        }
        log.flush();
        assert_eq!(log.missing.lines.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_an_error_with_its_name() -> TestResult {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("a file");
        std::fs::write(&file, "")?;
        let error = LogFile::within(&file.join("space-scuffle"), at(0))
            .err()
            .ok_or("a log in a file")?;
        assert!(error.to_string().contains("a file"), "{error}");
        Ok(())
    }
}
