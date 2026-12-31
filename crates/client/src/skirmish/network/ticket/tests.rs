//! What a ticket's file survives, who gets it, and when it goes. The wiring to a real match is
//! tested in `tests/net_session_tests.rs`.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use lockstep::{Seat, Slug};
use sim_types::PlayerSlot;
use tempfile::TempDir;

use super::*;

type AnyError = Box<dyn std::error::Error>;
type TestResult = Result<(), AnyError>;

/// A key whose number is easy to find in a text.
const KEY: u64 = 0x1234_5678_9ABC_DEF1;

fn ticket(role: Role) -> Result<ReturnTicket, AnyError> {
    let seat = |slot, name: &str| -> Result<Seat, AnyError> {
        Ok(Seat {
            slot: PlayerSlot::new(slot).ok_or("a slot")?,
            name: Label::new(name)?,
            loadout: Slug::new("any")?,
        })
    };
    Ok(ReturnTicket {
        identity: Identity {
            build: Label::new("1.0 test")?,
            rules: RulesDigest(7),
        },
        role,
        own: "0.0.0.0:7250".parse()?,
        peer: "192.168.0.7:40000".parse()?,
        host_name: None,
        setup: MatchSetup {
            map: Slug::new("canyon")?,
            map_digest: RulesDigest(8),
            seed: 9,
            host: seat(0, "Ada")?,
            guest: seat(1, "Zoë")?,
        },
        key: MatchKey::from_bytes(KEY.to_le_bytes()),
    })
}

fn folder() -> Result<(TempDir, TicketFolder), AnyError> {
    let home = tempfile::tempdir()?;
    let folder = TicketFolder::within(home.path());
    Ok((home, folder))
}

fn count(folder: &TicketFolder) -> usize {
    std::fs::read_dir(&folder.0).map_or(0, Iterator::count)
}

/// Puts a file with `content` in the folder, as a game that is gone would have left it.
fn leave(folder: &TicketFolder, name: &str, content: &[u8]) -> Result<PathBuf, AnyError> {
    std::fs::create_dir_all(&folder.0)?;
    let path = folder.0.join(name);
    std::fs::write(&path, content)?;
    Ok(path)
}

#[test]
fn a_ticket_comes_back_as_it_was_and_then_belongs_to_whoever_took_it() -> TestResult {
    let (_home, folder) = folder()?;
    let mut host = ticket(Role::Host)?;
    host.peer = SocketAddrV6::new("fe80::1".parse()?, 40_000, 0, 3).into();
    let own = host.identity.clone();
    assert!(folder.take(&own)?.is_none(), "there is no folder yet");
    let running = folder.write(host.clone())?;
    let guest = folder.write(ticket(Role::Guest)?)?;
    drop(guest);
    // Two games on one computer: the host runs, and the guest was closed.
    let taken = folder.take(&own)?.ok_or("the guest's")?;
    assert_eq!(*taken.ticket(), ticket(Role::Guest)?);
    assert!(folder.take(&own)?.is_none(), "both belong to a game");
    drop(running);
    assert_eq!(*folder.take(&own)?.ok_or("the host's")?.ticket(), host);
    taken.discard();
    assert_eq!(count(&folder), 1, "only its own goes");
    Ok(())
}

#[test]
fn the_longest_names_fit_the_limit_on_a_file() -> TestResult {
    let (_home, folder) = folder()?;
    let mut long = ticket(Role::Host)?;
    let (label, slug) = (Label::new(&"a".repeat(64))?, Slug::new(&"b".repeat(64))?);
    long.identity.build = label.clone();
    long.setup.map = slug.clone();
    for seat in [&mut long.setup.host, &mut long.setup.guest] {
        (seat.name, seat.loadout) = (label.clone(), slug.clone());
    }
    long.own = "[::]:1".parse()?;
    long.peer = "[2001:db8::1]:1".parse()?;
    let name = [
        &*"c".repeat(63),
        &"d".repeat(63),
        &"e".repeat(63),
        &"f".repeat(61),
    ]
    .join(".");
    long.host_name = Some(JoinAddress::named(&name, 7250).ok_or("a name")?);
    drop(folder.write(long.clone())?);
    let taken = folder.take(&long.identity)?.ok_or("a ticket")?;
    assert_eq!(*taken.ticket(), long);
    Ok(())
}

#[test]
fn a_damaged_file_is_no_ticket_and_goes() -> TestResult {
    let (_home, folder) = folder()?;
    let good = ticket(Role::Guest)?;
    let whole = good.encode();
    for length in 0..whole.len() {
        assert_eq!(ReturnTicket::decode(&whole[..length]), None, "{length}");
    }
    for index in 0..whole.len() {
        let mut bent = whole.clone();
        bent[index] ^= 0x81;
        assert_eq!(ReturnTicket::decode(&bent), None, "{index}");
        // Whoever wrote it may also have made its digest fit: then it need only not panic.
        let body = bent.len() - 8;
        let digest = xxh64(&bent[..body], 0);
        bent[body..].copy_from_slice(&digest.to_le_bytes());
        let _ = ReturnTicket::decode(&bent);
    }
    let mut long = whole.clone();
    long.resize(1 << 20, 0);
    for content in [&whole[..40], b"", b"something else", &long] {
        let path = leave(&folder, "left.ticket", content)?;
        assert!(folder.take(&good.identity)?.is_none());
        assert!(!path.exists());
    }
    // What is no ticket by its name is not touched.
    let other = leave(&folder, "notes.txt", b"mine")?;
    std::fs::create_dir(folder.0.join("folder.ticket"))?;
    assert!(folder.take(&good.identity)?.is_none());
    assert!(other.exists());
    Ok(())
}

#[test]
fn a_ticket_of_another_build_or_rules_waits_for_its_own_version() -> TestResult {
    let (_home, folder) = folder()?;
    let good = ticket(Role::Guest)?;
    let build = Identity {
        build: Label::new("1.1 test")?,
        ..good.identity.clone()
    };
    let rules = Identity {
        rules: RulesDigest(1),
        ..good.identity.clone()
    };
    for other in [build, rules] {
        let held = folder.write(good.clone())?;
        let seen = SystemTime::now() - Duration::from_secs(100);
        held.file.set_modified(seen)?;
        drop(held);
        let shown = folder.take(&other).err().ok_or("another version")?;
        assert_eq!(shown.ticket(), Some(&good));
        assert!(shown.is_useful());
        // While the wrong version still shows it, its own one takes it, and no more time is left.
        let held = folder.take(&good.identity)?.ok_or("its own version")?;
        assert_eq!(*held.ticket(), good);
        assert_eq!(held.file.metadata()?.modified()?, seen);
        assert!(folder.take(&good.identity)?.is_none(), "only one has it");
        assert!(!shown.discard(), "it is not given up behind that one");
        assert_eq!(count(&folder), 1);
        drop(held);
        assert!(shown.discard());
        assert_eq!(count(&folder), 0);
    }
    Ok(())
}

/// What a version before the host's name was kept has written.
#[test]
fn a_ticket_without_the_name_of_the_host_still_leads_back() -> TestResult {
    let (_home, folder) = folder()?;
    let good = ticket(Role::Guest)?;
    let mut content = good.encode();
    content.truncate(content.len() - 8);
    content[MAGIC.len()] = NAMELESS_FORMAT;
    let key = KEY.to_le_bytes();
    let at = content.windows(8).position(|it| it == key).ok_or("a key")?;
    assert_eq!(content.remove(at + key.len()), 0, "no name");
    content.extend_from_slice(&xxh64(&content, 0).to_le_bytes());
    leave(&folder, "older.ticket", &content)?;
    let held = folder.take(&good.identity)?.ok_or("a ticket")?;
    assert_eq!(*held.ticket(), good);
    Ok(())
}

#[test]
fn the_name_of_a_host_is_kept_and_an_address_is_none() -> TestResult {
    let (_home, folder) = folder()?;
    let mut named = ticket(Role::Guest)?;
    named.host_name = Some(JoinAddress::parse("ada.example.org:7300")?);
    drop(folder.write(named.clone())?);
    let held = folder.take(&named.identity)?.ok_or("a ticket")?;
    assert_eq!(*held.ticket(), named);
    for text in ["192.168.0.7", "2001:db8::1", ""] {
        assert_eq!(JoinAddress::named(text, 7250), None, "{text}");
    }
    Ok(())
}

/// A later version may write another format, and this one must not take its ticket for damage.
#[test]
fn a_ticket_in_an_unknown_format_is_left_until_nobody_waits() -> TestResult {
    let (_home, folder) = folder()?;
    let own = ticket(Role::Guest)?.identity;
    let mut content = [&MAGIC[..], &[FORMAT + 1], b"whatever it holds"].concat();
    content.extend_from_slice(&xxh64(&content, 0).to_le_bytes());
    let path = leave(&folder, "later.ticket", &content)?;
    let shown = folder.take(&own).err().ok_or("another version")?;
    assert_eq!(shown.ticket(), None);
    assert!(path.exists());
    let old = SystemTime::now() - USEFUL - Duration::from_secs(1);
    let file = File::options().write(true).open(&path)?;
    file.set_modified(old)?;
    assert!(folder.take(&own)?.is_none());
    assert!(!path.exists());
    Ok(())
}

#[test]
fn a_ticket_counts_from_the_last_sign_of_its_match() -> TestResult {
    let (_home, folder) = folder()?;
    let good = ticket(Role::Guest)?;
    let old = SystemTime::now() - USEFUL - Duration::from_secs(1);

    let held = folder.write(good.clone())?;
    held.file.set_modified(old)?;
    held.touch()?;
    drop(held);
    let held = folder.take(&good.identity)?.ok_or("it ran just now")?;

    held.file.set_modified(old)?;
    let part = leave(&folder, "cut.part", b"SSTI")?;
    File::options().write(true).open(&part)?.set_modified(old)?;
    let young = leave(&folder, "young.part", b"SSTI")?;
    drop(held);
    assert!(folder.take(&good.identity)?.is_none(), "nobody waits");
    assert!(!part.exists() && young.exists());
    assert_eq!(count(&folder), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_a_ticket() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let (_home, folder) = folder()?;
    let held = folder.write(ticket(Role::Host)?)?;
    let mode = std::fs::metadata(&held.path)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    Ok(())
}

#[test]
fn no_text_of_a_ticket_tells_the_key() -> TestResult {
    let (_home, folder) = folder()?;
    let held = folder.write(ticket(Role::Host)?)?;
    let shown = format!("{held:?} {held:#?}").to_lowercase();
    let bytes = format!("{:?}", KEY.to_le_bytes());
    for secret in [KEY.to_string(), format!("{KEY:x}"), bytes] {
        assert!(!shown.contains(&secret), "{shown}");
    }
    assert!(shown.contains("hidden"));
    Ok(())
}

const RUNS: Course = Course::Runs { interrupted: false };
const INTERRUPTED: Course = Course::Runs { interrupted: true };

/// How a program ends.
#[derive(Debug, Clone, Copy)]
enum End {
    /// With an `AppExit`, as the window's button does it.
    Exit,
    /// Its world is dropped and nothing else, as after Cmd+Q on a Mac.
    Drop,
    Panic,
}

/// Has a panic drop `keeper`.
fn crash(keeper: TicketKeeper) {
    let crashed = catch_unwind(AssertUnwindSafe(move || {
        let _gone = keeper;
        resume_unwind(Box::new("a crash"));
    }));
    assert!(crashed.is_err());
}

/// The files left after a match went through `courses`, one a frame, and the program then ended by
/// `end`.
fn left_after(courses: &[Course], end: End) -> Result<usize, AnyError> {
    let (_home, folder) = folder()?;
    let mut keeper = TicketKeeper::default();
    for &course in courses {
        keeper.follow(Some(&folder), course, Duration::ZERO, || {
            ticket(Role::Host).ok()
        });
        assert_eq!(
            count(&folder),
            usize::from(matches!(course, Course::Runs { .. } | Course::Lost))
        );
    }
    match end {
        End::Exit => {
            keeper.close();
            drop(keeper);
        }
        End::Drop => drop(keeper),
        End::Panic => crash(keeper),
    }
    Ok(count(&folder))
}

#[test]
fn a_ticket_stays_only_while_the_other_player_waits() -> TestResult {
    let crash = &[End::Panic][..];
    let closed = &[End::Exit, End::Drop][..];
    for (courses, ends, left) in [
        (&[Course::Ahead][..], crash, 0),
        (&[Course::Ahead, RUNS], crash, 1),
        (&[RUNS], closed, 0),
        (&[RUNS, INTERRUPTED], closed, 1),
        (&[RUNS, INTERRUPTED, RUNS], closed, 0),
        (&[RUNS, Course::Lost], closed, 1),
        (&[RUNS, INTERRUPTED, Course::Over], closed, 0),
        (&[RUNS, Course::Over, Course::Over], crash, 0),
    ] {
        for &end in ends {
            let found = left_after(courses, end)?;
            assert_eq!(found, left, "{courses:?}, {end:?}");
        }
    }
    Ok(())
}

#[test]
fn the_ticket_of_a_way_back_stays_until_the_partner_has_heard_of_its_end() -> TestResult {
    let silent = Course::Returning { heard: false };
    let heard = Course::Returning { heard: true };
    for (courses, left) in [
        (&[silent][..], 1),
        (&[silent, heard], 0),
        (&[heard, RUNS], 0),
        (&[heard, RUNS, INTERRUPTED], 1),
        (&[heard, Course::Over], 0),
    ] {
        let (_home, folder) = folder()?;
        let mut keeper = TicketKeeper::carrying(folder.write(ticket(Role::Guest)?)?);
        for &course in courses {
            keeper.follow(Some(&folder), course, Duration::ZERO, || {
                ticket(Role::Guest).ok()
            });
        }
        keeper.close();
        assert_eq!(count(&folder), left, "{courses:?}");
    }
    Ok(())
}

#[test]
fn a_match_entered_again_has_the_ticket_of_its_new_addresses() -> TestResult {
    let (_home, folder) = folder()?;
    let old = ticket(Role::Guest)?;
    let new = ReturnTicket {
        own: "10.0.0.7:4000".parse()?,
        ..old.clone()
    };
    let mut keeper = TicketKeeper::carrying(folder.write(old.clone())?);
    keeper.follow(Some(&folder), RUNS, Duration::ZERO, || Some(new.clone()));
    assert_eq!(count(&folder), 1);
    crash(keeper);
    let held = folder.take(&old.identity)?.ok_or("a ticket")?;
    assert_eq!(*held.ticket(), new);
    Ok(())
}

#[test]
fn a_player_with_a_new_address_is_found_there() -> TestResult {
    let (_home, folder) = folder()?;
    let mut keeper = TicketKeeper::default();
    let mut moved = ticket(Role::Host)?;
    moved.peer = "192.168.0.8:40001".parse()?;
    let first = ticket(Role::Host)?;
    let own = first.identity.clone();
    keeper.follow(Some(&folder), RUNS, Duration::ZERO, || Some(first));
    keeper.follow(Some(&folder), RUNS, BEAT, || Some(moved.clone()));
    assert_eq!(count(&folder), 1);
    crash(keeper);
    assert_eq!(*folder.take(&own)?.ok_or("a ticket")?.ticket(), moved);
    Ok(())
}

#[test]
fn a_folder_that_cannot_be_written_stops_nothing() -> TestResult {
    let home = tempfile::tempdir()?;
    let file = home.path().join("file");
    std::fs::write(&file, b"")?;
    let folder = TicketFolder::within(&file);
    let words = match folder.write(ticket(Role::Host)?) {
        Ok(_) => return Err("a file is no folder".into()),
        Err(error) => error.to_string(),
    };
    assert!(!words.contains(&KEY.to_string()), "{words}");
    let mut keeper = TicketKeeper::default();
    for _ in 0..3 {
        keeper.follow(Some(&folder), RUNS, BEAT, || ticket(Role::Host).ok());
    }
    keeper.follow(Some(&folder), Course::Over, BEAT, || None);
    assert!(folder.take(&ticket(Role::Host)?.identity)?.is_none());
    Ok(())
}

#[test]
fn what_is_kept_beside_a_ticket_goes_with_it() -> TestResult {
    let (_home, folder) = folder()?;
    let held = folder.write(ticket(Role::Guest)?)?;
    let kept = kept_view::beside(held.path());
    std::fs::write(&kept, b"groups")?;
    let own = held.ticket().identity.clone();
    drop(held);
    let held = folder.take(&own)?.ok_or("a ticket")?;
    assert!(kept.exists(), "it is wanted after the way back");
    // One whose ticket is gone, as a crash between the two removals leaves it.
    let left = leave(&folder, "left.groups", b"groups")?;
    assert!(folder.take(&own)?.is_none());
    assert!(!left.exists());
    assert!(kept.exists());
    held.discard();
    assert_eq!(count(&folder), 0);

    // A ticket of no use any more takes it along too.
    leave(&folder, "bad.ticket", b"bad")?;
    leave(&folder, "bad.groups", b"groups")?;
    assert!(folder.take(&own)?.is_none());
    assert_eq!(count(&folder), 0);
    Ok(())
}
