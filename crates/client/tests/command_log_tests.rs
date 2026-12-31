//! A logged match runs again to equal checksums, and a log that was changed says so.
//!
//! # Responsibility
//! The proof of [`client::command_log`] and [`client::command_replay`] on the shipped assets: two
//! scripted players play a match in the world the client builds, its record goes through a file
//! and is run again, a tampered command is found at its tick, and damaged files are refused.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use client::command_log::{CommandLog, LogError, MatchHeader, MatchRecord};
use client::command_replay::{replay, Outcome};
use client::content_identity::{build_label, map_digest, map_slug, rules_digest};
use client::runtime_battle::BattleDefinition;
use client::skirmish::content::SkirmishContent;
use client::skirmish::match_up::MatchUp;
use lockstep::{Desync, Label, MatchSetup, RulesDigest, Seat, Slug};
use opponent::OpponentSlot;
use sim_core::catalog::RuntimeCatalogs;
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, PlayerSlot, RenderSnapshot, Tick, TickBundle,
    UnitOrder,
};
use xxhash_rust::xxh64::xxh64;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Ticks of the played match: 40 seconds.
const TICKS: u32 = 1_000;

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// A played match: its header and every tick as the world was given it.
struct Played {
    header: MatchHeader,
    ticks: Vec<(Vec<PlayerCommand>, u64)>,
}

impl Played {
    fn log(&self) -> CommandLog {
        let mut log = CommandLog::new(self.header.clone());
        for (commands, checksum) in &self.ticks {
            log.record(commands, *checksum);
        }
        log
    }
}

/// One match for all tests, both sides commanded by their scripts.
#[allow(clippy::panic, reason = "a failed test is a panic")]
fn played() -> &'static Played {
    static PLAYED: OnceLock<Played> = OnceLock::new();
    PLAYED.get_or_init(|| match play() {
        Ok(played) => played,
        Err(error) => panic!("the match cannot be played: {error}"),
    })
}

fn play() -> TestResult<Played> {
    const SEED: u64 = 0x5EED_0001;
    let root = assets();
    let catalogs = RuntimeCatalogs::load_from_directory(root.join("catalog"))?;
    let content = SkirmishContent::discover(&root, &catalogs.units);
    let map = content.maps.first().ok_or("a map")?;
    let [own, other, ..] = &content.factions[..] else {
        return Err("two factions".into());
    };
    let level = content.first_level.as_ref().ok_or("a level")?;
    let match_up = MatchUp::new(map, &own.loadout_slug, &other.loadout_slug, level)
        .ok_or("two start positions")?;
    let mut scenario = match_up.scenario(SEED);
    // The other side's orders come from a script too.
    scenario.opponents.push(OpponentSlot {
        player_slot: match_up.player.player_slot,
        script: Path::new("opponents").join(format!("{}.ron", match_up.player.loadout_slug)),
        level: Some(level.clone()),
    });
    let definition = BattleDefinition::from_scenario(&root, PathBuf::new(), scenario, catalogs)?;
    let mut world = definition.instantiate()?;
    let mut players = definition.start_opponents();

    let slug = map_slug(&map.path).ok_or("a map's name")?;
    let seat = |setup: &sim_core::scenario::PlayerSetup, name| -> TestResult<Seat> {
        Ok(Seat {
            slot: PlayerSlot::new(setup.player_slot).ok_or("a slot")?,
            name: Label::new(name)?,
            loadout: Slug::new(&setup.loadout_slug)?,
        })
    };
    let header = MatchHeader {
        build: build_label(),
        rules: rules_digest(&root)?,
        local: PlayerSlot::new(match_up.player.player_slot).ok_or("a slot")?,
        setup: MatchSetup {
            map_digest: map_digest(&root, &slug)?,
            map: slug,
            seed: SEED,
            host: seat(&match_up.player, "Ada")?,
            guest: seat(&match_up.opponent, "Ben")?,
        },
        start_checksum: world.last_checksum(),
    };

    let mut ticks = Vec::new();
    let mut snapshot = RenderSnapshot::default();
    for _ in 0..TICKS {
        let mut commands = Vec::new();
        for player in &mut players {
            player.decide(&world, &mut commands);
        }
        let bundle = TickBundle {
            tick: Tick(world.current_tick),
            commands,
            state_checksum: None,
        };
        world.step_into(&bundle, &mut snapshot);
        if let Some(diagnostic) = world.diagnostics().first() {
            return Err(diagnostic.to_string().into());
        }
        ticks.push((bundle.commands, world.last_checksum()));
    }
    Ok(Played { header, ticks })
}

/// `bytes`, a record without its closing digest, with a digest that fits.
fn sealed(mut bytes: Vec<u8>) -> Vec<u8> {
    let digest = xxh64(&bytes, 0);
    bytes.extend_from_slice(&digest.to_le_bytes());
    bytes
}

#[test]
fn a_logged_match_runs_again_to_equal_checksums() -> TestResult {
    let played = played();
    let folder = tempfile::tempdir()?;
    let log = played.log();
    assert_eq!((log.tick_count(), log.is_complete()), (TICKS, true));
    let path = log.write(&folder.path().join("made/for/it"), None)?;
    let record = MatchRecord::read(&path)?;

    assert_eq!(record.header, played.header);
    assert_eq!((record.desync, record.complete), (None, true));
    assert_eq!(record.ticks.len(), played.ticks.len());
    for (read, (commands, checksum)) in record.ticks.iter().zip(&played.ticks) {
        assert_eq!((&read.commands, read.checksum), (commands, *checksum));
    }
    let orders = || played.ticks.iter().flat_map(|(commands, _)| commands);
    for seat in [&record.header.setup.host, &record.header.setup.guest] {
        let given = orders().any(|command| command.player_id == seat.slot.id());
        assert!(given, "{} gave no order", seat.name);
    }
    let commands = orders().count();
    // Ten bytes a quiet tick and little for an order: see the module's figures.
    let size = std::fs::metadata(&path)?.len();
    println!("{TICKS} ticks, {commands} commands, {size} bytes");
    assert!(
        size < u64::from(TICKS) * 10 + commands as u64 * 80 + 500,
        "{size}"
    );

    let run = replay(&record, &assets())?;
    assert_eq!(run.notes, Vec::<String>::new());
    assert_eq!(run.outcome, Outcome::Matches { ticks: TICKS });
    Ok(())
}

#[test]
fn a_tampered_command_is_found_at_its_tick() -> TestResult {
    let played = played();
    let record = MatchRecord::decode(&played.log().encode(None))?;
    // An order to make something, well into the match, taken out of the record.
    let (index, position) = record
        .ticks
        .iter()
        .enumerate()
        .skip(200)
        .find_map(|(index, tick)| {
            let made = |command: &PlayerCommand| matches!(command.order, UnitOrder::Produce { .. });
            tick.commands.iter().position(made).map(|at| (index, at))
        })
        .ok_or("something is made after tick 200")?;
    let mut tampered = record.clone();
    tampered.ticks[index].commands.remove(position);
    let Outcome::Differs {
        tick,
        recorded,
        replayed,
    } = replay(&tampered, &assets())?.outcome
    else {
        return Err("the change went unseen".into());
    };
    assert_eq!(tick, Tick(u32::try_from(index)? + 1));
    assert_eq!(recorded, record.ticks[index].checksum);
    assert_ne!(replayed, recorded);
    Ok(())
}

#[test]
fn a_different_starting_world_is_tick_zero_and_other_content_is_named() -> TestResult {
    let mut record = MatchRecord::decode(&played().log().encode(None))?;
    record.header.setup.seed += 1;
    record.header.rules = RulesDigest(record.header.rules.0 ^ 1);
    record.header.setup.map_digest = RulesDigest(0);
    record.header.build = Label::new("0.0.0 schema 1")?;
    let run = replay(&record, &assets())?;
    assert!(
        matches!(
            run.outcome,
            Outcome::Differs {
                tick: Tick::ZERO,
                ..
            }
        ),
        "{:?}",
        run.outcome
    );
    assert_eq!(run.notes.len(), 3, "{:?}", run.notes);
    Ok(())
}

#[test]
fn a_desync_is_written_once_each_time_with_its_tick_and_checksums() -> TestResult {
    let played = played();
    let folder = tempfile::tempdir()?;
    let desync = Desync {
        tick: Tick(321),
        ours: played.ticks[320].1,
        theirs: 0xDEAD,
    };
    let log = played.log();
    let first = log.write(folder.path(), Some(desync))?;
    let second = log.write(folder.path(), Some(desync))?;
    assert_ne!(first, second);
    for path in [first, second] {
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or("a name")?;
        assert!(
            name.starts_with("desync-000000005eed0001-slot0-tick321"),
            "{name}"
        );
        let record = MatchRecord::read(&path)?;
        assert_eq!(record.desync, Some(desync));
        assert_eq!(record.header.build, build_label());
    }
    // The first package given to players writes format 1, which has no count of the world's parts.
    let mut older = log.encode(Some(desync));
    older.truncate(older.len() - 8);
    let mut setup = Vec::new();
    played.header.setup.encode(&mut setup);
    let build = played.header.build.as_str().len();
    let count_at = 8 + 1 + 1 + build + 8 + 1 + setup.len() + 1 + 20;
    assert_eq!(older.remove(count_at), 0);
    older[8] = 1;
    let record = MatchRecord::decode(&sealed(older))?;
    assert_eq!((record.desync, record.parts.len()), (Some(desync), 0));
    assert_eq!(record.ticks.len(), played.ticks.len());
    // A folder that cannot be made is an error for the screen to show.
    let file = folder.path().join("a_file");
    std::fs::write(&file, "")?;
    assert!(matches!(log.write(&file, None), Err(LogError::Io { .. })));
    Ok(())
}

#[test]
fn a_full_log_stops_says_so_and_still_runs_again() -> TestResult {
    let played = played();
    let mut log = CommandLog::with_limit(played.header.clone(), 2_000);
    for (commands, checksum) in &played.ticks {
        log.record(commands, *checksum);
    }
    let kept = log.tick_count();
    assert!(!log.is_complete() && (1..TICKS).contains(&kept), "{kept}");
    let record = MatchRecord::decode(&log.encode(None))?;
    assert!(!record.complete);
    let run = replay(&record, &assets())?;
    assert_eq!(run.outcome, Outcome::Matches { ticks: kept });
    assert_eq!(run.notes.len(), 1, "{:?}", run.notes);
    Ok(())
}

#[test]
fn a_command_without_an_encoding_ends_the_log() {
    let mut log = CommandLog::new(played().header.clone());
    let acquired = PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![EntityId(1)],
        order: UnitOrder::AttackTarget {
            target: EntityId(2),
            origin: AttackOrigin::Acquired,
        },
        queue: false,
    };
    log.record(&[], 1);
    log.record(&[acquired], 2);
    log.record(&[], 3);
    assert_eq!((log.tick_count(), log.is_complete()), (1, false));
}

#[test]
fn a_damaged_cut_or_foreign_file_is_an_error_and_never_a_panic() -> TestResult {
    let played = played();
    let mut log = CommandLog::new(played.header.clone());
    for (commands, checksum) in &played.ticks[..60] {
        log.record(commands, *checksum);
    }
    let bytes = log.encode(Some(Desync {
        tick: Tick(3),
        ours: 1,
        theirs: 2,
    }));
    MatchRecord::decode(&bytes)?;
    for length in 0..bytes.len() {
        assert!(MatchRecord::decode(&bytes[..length]).is_err(), "{length}");
    }
    for at in 0..bytes.len() {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x41;
        assert!(MatchRecord::decode(&damaged).is_err(), "{at}");
    }
    assert!(matches!(
        MatchRecord::decode(b"(format_version: 1)"),
        Err(LogError::NotALog)
    ));

    // Even behind a fitting digest, no content makes the reader panic or reserve without bound.
    let body = &bytes[..bytes.len() - 8];
    for at in 9..body.len() {
        for value in [0, 1, 0x7F, 0x80, 0xFF] {
            let mut changed = body.to_vec();
            changed[at] = value;
            drop(MatchRecord::decode(&sealed(changed)));
        }
        assert!(
            MatchRecord::decode(&sealed(body[..at].to_vec())).is_err(),
            "{at}"
        );
    }

    let folder = tempfile::tempdir()?;
    assert!(matches!(
        MatchRecord::read(&folder.path().join("none.sslog")),
        Err(LogError::Io { .. })
    ));
    Ok(())
}
