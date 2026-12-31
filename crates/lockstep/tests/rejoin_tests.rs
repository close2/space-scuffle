//! A player whose game was closed in the middle of a match comes back into it.
//!
//! # Responsibility
//! One side is thrown away at a random moment. A new session with the match's key asks the partner
//! for the record over the same poor network, runs it again and plays on to equal checksums. Two
//! tests use real worlds. The others need many crashes and long records, so there a world is a
//! number that tells every history from every other.
//!
//! # How it fits
//! `support/world.rs` is the client's part and `support/network.rs` the network's, which goes on
//! delivering what the closed game had sent. `crates/gate/suites.ron` classes this target as slow.

#[path = "support/network.rs"]
mod network;
#[path = "support/world.rs"]
mod world;

use lockstep::{
    Desync, EndReason, HostConfig, Lockstep, MatchKey, NoWinner, Outcome, Phase, RejoinError,
    ReturnStage, Side, Slug, Step, Turn, UdpLink, Wait, WonBy, OUTAGE_LIMIT, OUTAGE_NOTICE,
    PAUSE_ALLOWANCE, RESUME_COUNTDOWN,
};
use network::{
    guest_config, host_config, machine, offered, play_due, AnyError, Pair, TestResult, Weather,
};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_types::{EntityId, PlayerCommand, PlayerId, Tick, TickBundle, UnitOrder};
use std::ops::Range;
use std::time::Duration;
use world::{frame, Player, Shipped};

const SECOND: Duration = Duration::from_secs(1);
const MAP: &str = "showcase_canyon";
const LOADOUTS: [&str; 2] = ["standard_automaton", "standard_swarm"];

/// The other side.
const fn other(side: usize) -> usize {
    1 - side
}

fn slot(side: usize) -> PlayerId {
    PlayerId(u8::from(side == 1))
}

/// The session of a restarted game on `side`, on the way back into the match of `key`.
fn returning(
    side: usize,
    host: &HostConfig,
    key: MatchKey,
    token: u64,
) -> Result<Lockstep, AnyError> {
    let session = if side == 0 {
        Lockstep::host(host.clone(), token)?
    } else {
        Lockstep::join(guest_config(LOADOUTS[1])?, token)
    };
    Ok(session.coming_back(key))
}

/// Orders to a crowd that is not there: a turn of several datagrams, which may arrive in part.
fn order_crowds(session: &mut Lockstep, side: usize) -> TestResult {
    for _ in 0..8 {
        session.submit(PlayerCommand {
            player_id: slot(side),
            entities: (0..240).map(|unit| EntityId(900_000 + unit)).collect(),
            order: UnitOrder::Stop,
            queue: false,
        })?;
    }
    Ok(())
}

/// Commands of the player of `side` in `record`.
fn commands_of(record: &[TickBundle], side: usize) -> usize {
    let commands = record.iter().flat_map(|run| &run.commands);
    commands.filter(|it| it.player_id == slot(side)).count()
}

/// Two clients with real worlds in a match over a poor network.
struct Match {
    shipped: Shipped,
    host: HostConfig,
    pair: Pair,
    players: [Option<Box<Player>>; 2],
}

impl Match {
    fn new(seed: u64) -> Result<Self, AnyError> {
        let shipped = Shipped::load(MAP)?;
        let mut host = host_config(LOADOUTS, seed)?;
        host.map = Slug::new(MAP)?;
        host.map_digest = shipped.digest(&format!("maps/{MAP}.scmap.ron"))?;
        Ok(Self {
            shipped,
            pair: Pair::new(host.clone(), guest_config(LOADOUTS[1])?, Weather::ROUGH)?,
            host,
            players: [None, None],
        })
    }

    fn run(&mut self, milliseconds: u64) -> TestResult {
        let (shipped, players) = (&self.shipped, &mut self.players);
        self.pair
            .run(Duration::from_millis(milliseconds), |side, session| {
                frame(shipped, &mut players[side], slot(side).0, session)
            })
    }

    fn player(&self, side: usize) -> Result<&Player, AnyError> {
        Ok(self.players[side].as_deref().ok_or("no world")?)
    }

    /// Ticks both sides have run, after which both worlds were equal.
    fn common(&self) -> Result<usize, AnyError> {
        for side in &self.pair.sides {
            assert!(matches!(side.phase(), Phase::Playing(_)), "{side:?}");
        }
        let [host, guest] = [self.player(0)?, self.player(1)?];
        let common = host.record.len().min(guest.record.len());
        assert_eq!(host.checksums[..=common], guest.checksums[..=common]);
        assert_eq!(host.record[..common], guest.record[..common]);
        Ok(common)
    }
}

#[test]
fn a_real_match_goes_on_after_either_side_was_closed() -> TestResult {
    for (seed, first) in [(51, 1), (52, 0), (53, 1)] {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut game = Match::new(seed)?;
        // Each side once: the second time the record is that of the side that came back.
        for (token, lost) in [(10, first), (11, other(first))] {
            game.run(rng.gen_range::<u64, _>(3_000..20_000))?;
            order_crowds(&mut game.pair.sides[lost], lost)?;
            game.run(rng.gen_range::<u64, _>(30..300))?;
            let key = game.pair.sides[lost].match_key().ok_or("a match")?;
            let tick = game.player(lost)?.record.len();
            game.pair.sides[lost] = returning(lost, &game.host, key, token)?;
            game.pair.address[lost] += 100;
            game.players[lost] = None;

            game.run(32_000)?;
            let common = game.common()?;
            assert!(common >= tick + 500, "seed {seed}: {tick} to {common}");
            for side in 0..2 {
                let record = &game.player(other(lost))?.record[tick + 60..];
                let commands = commands_of(record, side);
                assert!(commands > 0, "seed {seed}: side {side} gave no command");
            }
        }
    }
    Ok(())
}

#[test]
fn a_world_that_is_not_the_partners_ends_the_match_on_both_sides() -> TestResult {
    let mut game = Match::new(55)?;
    let refused = game.pair.sides[0].rejoin(Tick(0), 0);
    assert_eq!(refused, Err(RejoinError::NotReplaying));
    game.run(8_000)?;
    let key = game.pair.sides[1].match_key().ok_or("a match")?;
    game.pair.sides[1] = returning(1, &game.host, key, 20)?;
    game.players[1] = None;
    let (shipped, partner) = (&game.shipped, &mut game.players[0]);
    game.pair.run(Duration::from_secs(5), |side, session| {
        if side == 0 {
            return frame(shipped, partner, 0, session);
        }
        Ok(())
    })?;
    let session = &mut game.pair.sides[1];
    let Phase::Replaying(setup) = session.phase() else {
        return Err(format!("{session:?}").into());
    };
    let mut world = game.shipped.world(setup)?;
    let mut snapshot = sim_types::RenderSnapshot::default();
    let start = (Tick(world.current_tick), world.last_checksum());
    let is_wrong_tick = matches!(
        session.rejoin(start.0, start.1),
        Err(RejoinError::WrongTick { .. })
    );
    assert!(is_wrong_tick);
    // The world without anybody's orders.
    while let Some(mut turn) = session.next_recorded() {
        turn.bundle.commands.clear();
        world.step_into(&turn.bundle, &mut snapshot);
    }
    let (tick, checksum) = (Tick(world.current_tick), world.last_checksum());
    assert_eq!(session.rejoin(tick, checksum), Ok(()));
    let again = session.rejoin(tick, checksum);
    assert_eq!(again, Err(RejoinError::NotReplaying));

    let theirs = game.player(0)?.checksums[tick.0 as usize];
    game.pair.run(Duration::from_secs(5), |_, _| Ok(()))?;
    let found = |ours, theirs| EndReason::Desync(Desync { tick, ours, theirs });
    let ends = [found(theirs, checksum), found(checksum, theirs)];
    for (side, end) in game.pair.sides.iter().zip(&ends) {
        assert_eq!(side.phase(), Phase::Ended(end));
    }
    Ok(())
}

/// A client whose world is a digest of all it has run.
#[derive(Default)]
struct Toy {
    is_built: bool,
    digest: u64,
    record: Vec<TickBundle>,
}

impl Toy {
    fn step(&mut self, turn: Turn) -> u64 {
        assert_eq!(turn.bundle.tick.0 as usize, self.record.len());
        for command in &turn.bundle.commands {
            for unit in &command.entities {
                self.mix(u64::from(command.player_id.0) << 32 | u64::from(unit.0));
            }
        }
        self.mix(u64::MAX);
        self.record.push(turn.bundle);
        self.digest
    }

    fn mix(&mut self, value: u64) {
        let mixed = (self.digest ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.digest = mixed.rotate_left(29);
    }

    /// One frame, in which `replayed` recorded ticks are run at most. Every tenth tick the player
    /// gives an order to up to 300 units, so that a record of minutes takes many datagrams.
    fn frame(&mut self, side: usize, session: &mut Lockstep, replayed: usize) -> TestResult {
        if offered(session).is_some() {
            session.begin(self.digest)?;
            self.is_built = true;
        }
        if matches!(session.phase(), Phase::Replaying(_)) {
            for _ in 0..replayed {
                let Some(turn) = session.next_recorded() else {
                    session.rejoin(Tick(u32::try_from(self.record.len())?), self.digest)?;
                    self.is_built = true;
                    break;
                };
                self.step(turn);
            }
        }
        if !self.is_built {
            return Ok(());
        }
        play_due(session, |session, turn| {
            let tick = turn.bundle.tick.0;
            let checksum = self.step(turn);
            if tick.is_multiple_of(10) {
                session.submit(PlayerCommand {
                    player_id: slot(side),
                    entities: (0..=tick % 300).map(|unit| EntityId(unit * 977)).collect(),
                    order: UnitOrder::Stop,
                    queue: false,
                })?;
            }
            Ok(checksum)
        })
    }
}

/// Two [`Toy`]s in a match.
struct ToyMatch {
    host: HostConfig,
    key: MatchKey,
    pair: Pair,
    toys: [Toy; 2],
    /// Recorded ticks run again in a frame.
    replayed: usize,
    /// The token of the last session that came back.
    token: u64,
}

impl ToyMatch {
    /// A match that has run for a little more than `milliseconds`.
    fn running(seed: u64, weather: Weather, milliseconds: u64) -> Result<Self, AnyError> {
        let host = host_config(LOADOUTS, seed)?;
        let mut pair = Pair::new(host.clone(), guest_config(LOADOUTS[1])?, weather)?;
        let mut toys = <[Toy; 2]>::default();
        for _ in 0..5 {
            pair.run(3 * SECOND, |side, session| {
                toys[side].frame(side, session, 0)
            })?;
            if pair.sides.iter().all(|side| side.match_key().is_some()) {
                break;
            }
        }
        let mut game = Self {
            host,
            key: pair.sides[0].match_key().ok_or("a match")?,
            pair,
            toys,
            replayed: 20,
            token: 100,
        };
        game.run(milliseconds)?;
        assert_eq!(game.pair.sides[1].match_key(), Some(game.key));
        Ok(game)
    }

    fn run(&mut self, milliseconds: u64) -> TestResult {
        let (toys, replayed) = (&mut self.toys, self.replayed);
        self.pair
            .run(Duration::from_millis(milliseconds), |side, session| {
                toys[side].frame(side, session, replayed)
            })
    }

    /// Runs until `side` says that the way back is where `is_there` wants it.
    fn run_until(&mut self, side: usize, is_there: impl Fn(ReturnStage) -> bool) -> TestResult {
        for _ in 0..2_000 {
            if self.pair.sides[side]
                .coming_back_stage()
                .is_some_and(&is_there)
            {
                return Ok(());
            }
            self.run(35)?;
        }
        Err(format!("never there: {:?}", self.pair.sides[side].phase()).into())
    }

    /// Runs frame by frame until the partner of `side` sends the record, and stops before any of it
    /// can have come.
    fn run_until_let_in(&mut self, side: usize) -> TestResult {
        while self.pair.sides[other(side)].coming_back_stage() != Some(ReturnStage::Receives) {
            assert!(!matches!(self.pair.sides[side].phase(), Phase::Ended(_)));
            self.run(5)?;
        }
        let stage = self.pair.sides[side].coming_back_stage();
        assert_eq!(stage, Some(ReturnStage::Asks));
        Ok(())
    }

    /// Closes the game of `side` and starts it again at `address`.
    fn restart(&mut self, side: usize, address: u32) -> TestResult {
        self.token += 1;
        self.pair.sides[side] = returning(side, &self.host, self.key, self.token)?;
        self.pair.address[side] = address;
        self.toys[side] = Toy::default();
        Ok(())
    }

    /// Both play, agree, and nobody waits for anybody. Returns the ticks both have run.
    fn common(&self) -> usize {
        for side in &self.pair.sides {
            assert!(matches!(side.phase(), Phase::Playing(_)), "{side:?}");
            assert_eq!(side.coming_back_stage(), None);
            assert_eq!(side.outage_left(), None);
            assert_eq!(side.match_key(), Some(self.key));
        }
        let [host, guest] = [&self.toys[0].record, &self.toys[1].record];
        let common = host.len().min(guest.len());
        assert_eq!(host[..common], guest[..common]);
        common
    }

    fn plays(&self, side: usize) -> bool {
        matches!(self.pair.sides[side].phase(), Phase::Playing(_))
    }

    fn end(&self, side: usize) -> Option<&EndReason> {
        match self.pair.sides[side].phase() {
            Phase::Ended(reason) => Some(reason),
            _ => None,
        }
    }
}

#[test]
fn crashes_at_any_moment_of_the_way_back_are_survived() -> TestResult {
    let mut ran_on = 0;
    for seed in 0..24 {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let start = rng.gen_range::<u64, _>(500..30_000);
        let mut game = ToyMatch::running(seed, Weather::ROUGH, start)?;
        let lost = usize::from(seed % 2 == 0);
        for round in 0..2 {
            let lost = if round == 0 { lost } else { other(lost) };
            order_crowds(&mut game.pair.sides[lost], lost)?;
            game.run(rng.gen_range::<u64, _>(30..300))?;
            let tick = game.toys[lost].record.len();
            // At the old address or at a new one, and up to three times before it succeeds.
            let old = game.pair.address[lost];
            for crash in 0..rng.gen_range::<u32, _>(1..4) {
                let moved = rng.gen_range::<u32, _>(0..2) * 100 * (crash + 1);
                game.restart(lost, old + moved)?;
                game.replayed = usize::try_from(rng.gen_range::<u32, _>(1..20))?;
                game.run(rng.gen_range::<u64, _>(10..3_000))?;
            }
            game.replayed = 20;
            game.run(30_000)?;
            let common = game.common();
            assert!(common >= tick + 500, "seed {seed}: {tick} to {common}");
            let record = &game.toys[lost].record[common - 300..common];
            for side in 0..2 {
                assert!(commands_of(record, side) > 20, "seed {seed}, side {side}");
            }
            ran_on += usize::from(game.toys[other(lost)].record.len() > tick);
        }
    }
    assert!(ran_on > 0, "the partner never had a turn left");
    Ok(())
}

/// The partner's long frames are not the silence of the player who comes back, who would get no part of
/// the record then, and the other way round.
#[test]
fn a_player_comes_back_however_slowly_a_side_draws() -> TestResult {
    for frame in [
        [300, 300],
        [500, 500],
        [1_000, 1_000],
        [3_000, 3_000],
        [15, 1_000],
        [1_000, 15],
        [15, 3_000],
        [3_000, 15],
    ] {
        for lost in 0..2 {
            let mut game = ToyMatch::running(3, Weather::CLEAR, 30_000)?;
            game.replayed = 200;
            game.pair.frame = frame;
            game.run(12_000)?;
            let tick = game.toys[lost].record.len();
            game.restart(lost, game.pair.address[lost])?;
            let mut waited = 0;
            while game.toys.iter().any(|toy| toy.record.len() < tick + 20) {
                assert!(
                    waited < 240,
                    "{frame:?}, side {lost}: {:?}",
                    game.pair.sides
                );
                game.run(3_000)?;
                waited += 3;
            }
            game.common();
        }
    }
    Ok(())
}

/// The seeds of [`everything_at_once_is_survived`]: a few, or those of `LOCKSTEP_MIX=first..end`.
fn mixed_seeds() -> Result<Range<u64>, AnyError> {
    let Ok(range) = std::env::var("LOCKSTEP_MIX") else {
        return Ok(0..24);
    };
    let (first, end) = range.split_once("..").ok_or("two seeds")?;
    Ok(first.parse()?..end.parse()?)
}

/// Lets something happen to `game`: a crash, a pause, a cut, a move, or late copies of what was sent.
/// Returns whose game was closed.
fn disturb(game: &mut ToyMatch, rng: &mut ChaCha8Rng) -> Result<Option<usize>, AnyError> {
    let side = usize::from(rng.gen_range::<u32, _>(0..2) == 1);
    let port = rng.gen_range::<u32, _>(0..5) * 100;
    match rng.gen_range::<u32, _>(0..7) {
        // The other side must have the match, or nobody has.
        0 | 1 if game.plays(other(side)) => {
            // A host opens its port again, for its guest knows no other.
            game.restart(side, u32::try_from(side)? * (1 + port))?;
            game.replayed = usize::try_from(rng.gen_range::<u32, _>(1..20))?;
            return Ok(Some(side));
        }
        2 => {
            // Refused outside a match, which is fine.
            let paused = rng.gen_range::<u32, _>(0..2) == 0;
            game.pair.sides[side].set_paused(paused).ok();
        }
        3 => game.pair.network.weather.cut = true,
        4 => game.pair.network.weather.cut = false,
        5 => game.pair.address[1] = 1 + port,
        _ => {
            for _ in 0..200 {
                let log = game.pair.network.log.as_deref().unwrap_or_default();
                if log.is_empty() {
                    break;
                }
                let (from, to, copy) = log
                    [usize::try_from(rng.gen_range::<u32, _>(0..u32::try_from(log.len())?))?]
                .clone();
                let to = game.pair.address[usize::try_from(to % 100)?];
                game.pair.network.send(game.pair.now, from, to, &copy);
            }
        }
    }
    Ok(None)
}

/// Crashes, second crashes, moves, pauses, cuts and late copies of old datagrams, at random moments and
/// on top of each other. One side has the match all the time, so in the end both play it on.
#[test]
fn everything_at_once_is_survived() -> TestResult {
    let mut crashes = [0; 2];
    for seed in mixed_seeds()? {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let start = rng.gen_range::<u64, _>(500..6_000);
        let mut game = ToyMatch::running(seed, Weather::ROUGH, start)?;
        game.pair.network.log = Some(Vec::new());
        for _ in 0..rng.gen_range::<u32, _>(3..16) {
            if let Some(side) = disturb(&mut game, &mut rng)? {
                crashes[side] += 1;
            }
            game.run(rng.gen_range::<u64, _>(10..9_000))?;
        }
        game.pair.network.weather.cut = false;
        game.replayed = 50;
        for _ in 0..15 {
            for side in 0..2 {
                game.pair.sides[side].set_paused(false).ok();
                // Nobody answered while the line was cut: the player asks again.
                if game.end(side) == Some(&EndReason::NoAnswer) {
                    game.restart(side, game.pair.address[side])?;
                }
            }
            game.run(4_000)?;
        }
        println!("seed {seed}");
        let before = game.common();
        game.run(4_000)?;
        assert!(game.common() > before + 50, "seed {seed} stands");
    }
    assert!(crashes.iter().all(|&it| it > 10), "{crashes:?}");
    Ok(())
}

/// The guest's router gives it a new address while the host's game is closed, and again at any moment
/// of the host's way back. The host still speaks to the first one.
#[test]
fn a_host_that_comes_back_finds_a_guest_that_has_moved() -> TestResult {
    for seed in 0..16 {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
        let tick = game.toys[0].record.len();
        game.pair.asleep[0] = true;
        game.pair.address[1] = 101;
        game.run(rng.gen_range::<u64, _>(100..5_000))?;
        game.pair.asleep[0] = false;
        game.restart(0, 0)?;
        game.replayed = usize::try_from(rng.gen_range::<u32, _>(1..20))?;
        game.run(rng.gen_range::<u64, _>(10..6_000))?;
        game.pair.address[1] = 201;
        game.run(30_000)?;
        let common = game.common();
        assert!(common >= tick + 300, "seed {seed}: {tick} to {common}");
        assert_eq!(game.pair.peer[0], 201);
    }
    Ok(())
}

/// The line carries the short datagrams and not the parts of the record. The player who comes back looks
/// on for 40 seconds, or stops and tries again, so the partner has to wait on.
#[test]
fn a_way_back_that_nobody_answered_does_not_end_the_match() -> TestResult {
    for stops in [false, true] {
        let mut game = ToyMatch::running(3, Weather::ROUGH, 30_000)?;
        let tick = game.toys[0].record.len();
        game.pair.network.weather.longest = 200;
        game.restart(1, 101)?;
        game.run_until_let_in(1)?;
        game.run(40_000)?;
        assert_eq!([game.end(0), game.end(1)], [None; 2]);
        if stops {
            game.pair.sides[1].stop_looking();
            assert_eq!(game.end(1), Some(&EndReason::TimedOut));
            game.run(5_000)?;
            assert_eq!(game.end(0), None, "it was told nothing");
            game.restart(1, 201)?;
        }
        game.pair.network.weather.longest = usize::MAX;
        game.run(20_000)?;
        assert!(game.common() > tick + 100, "stops: {stops}");
    }
    Ok(())
}

/// The router of the player who comes back starts again at any moment of the way back: before the first
/// part arrives, between two parts, while their game runs the match again.
#[test]
fn a_player_who_moves_on_the_way_back_is_found() -> TestResult {
    for seed in 0..16 {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let side = usize::from(seed % 2 == 0);
        let old = u32::try_from(side)?;
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 60_000)?;
        let tick = game.toys[other(side)].record.len();
        game.restart(side, old + 100)?;
        game.replayed = 2;
        game.run_until_let_in(side)?;
        for moved in 2..5 {
            game.run(rng.gen_range::<u64, _>(0..1_500))?;
            game.pair.address[side] = old + 100 * moved;
        }
        game.run(8_000)?;
        let left = game.pair.sides[other(side)].outage_left();
        let is_heard = left.is_none_or(|left| left + OUTAGE_NOTICE > OUTAGE_LIMIT);
        assert!(is_heard, "seed {seed}: {left:?}");
        game.replayed = 20;
        game.run(30_000)?;
        assert!(game.common() > tick + 300, "seed {seed}");
        assert_eq!(game.pair.peer[other(side)], old + 400);
    }
    Ok(())
}

/// The host crashes again while it gets the record, and then its guest's router starts again. The
/// guest's hello, by which a host finds it, goes out beside the record at any frame rate.
#[test]
fn a_host_that_crashed_twice_finds_a_guest_that_has_moved() -> TestResult {
    for frame in [15, 35, 50] {
        let mut game = ToyMatch::running(3, Weather::CLEAR, 240_000)?;
        let tick = game.toys[1].record.len();
        game.pair.frame[1] = frame;
        game.restart(0, 0)?;
        game.run_until_let_in(0)?;
        game.restart(0, 0)?;
        game.pair.address[1] = 101;
        game.run(40_000)?;
        assert!(game.common() > tick + 300, "{frame} ms a frame");
        assert_eq!(game.pair.peer[0], 101);
    }
    Ok(())
}

/// A datagram of a player who is heard, said again from elsewhere, does not lead the record away.
#[test]
fn a_late_copy_of_the_request_does_not_move_a_player_who_is_heard() -> TestResult {
    let mut game = ToyMatch::running(3, Weather::CLEAR, 60_000)?;
    game.replayed = 0;
    game.restart(1, 101)?;
    game.pair.network.log = Some(Vec::new());
    game.run_until(0, |stage| matches!(stage, ReturnStage::Replays { .. }))?;
    let log = game.pair.network.log.take().unwrap_or_default();
    let requests: Vec<_> = log.iter().filter(|(from, _, _)| *from == 101).collect();
    assert!(requests.len() > 2);
    for (_, _, copy) in requests {
        assert!(!game.pair.sides[0].receive_from_elsewhere(copy));
    }
    Ok(())
}

/// A game that crashes while its player has paused the match does not use their pause up.
#[test]
fn a_crash_in_a_pause_does_not_spend_the_pause() -> TestResult {
    let mut game = ToyMatch::running(1, Weather::CLEAR, 5_000)?;
    game.pair.sides[1].set_paused(true)?;
    game.run(1_000)?;
    game.pair.asleep[1] = true;
    game.run(120_000)?;
    game.pair.asleep[1] = false;
    game.restart(1, 1)?;
    game.run(15_000)?;
    game.common();
    let left = game.pair.sides[1].pause_left().ok_or("a match")?;
    assert!(left + 5 * SECOND > PAUSE_ALLOWANCE, "{left:?}");
    Ok(())
}

/// What `[own, peer]` may still pause by the count of `session`.
fn allowances(session: &Lockstep) -> Result<[Duration; 2], AnyError> {
    let own = session.pause_left().ok_or("a match")?;
    Ok([own, session.peer_pause_left().ok_or("a match")?])
}

/// Runs until both sides play and nothing counts down. Asserts that no pause got shorter meanwhile.
fn run_past_the_countdown(game: &mut ToyMatch, stayed: usize) -> TestResult {
    let before = allowances(&game.pair.sides[stayed])?;
    let mut has_counted = [false; 2];
    for _ in 0..2_000 {
        let left = game.pair.sides.each_ref().map(Lockstep::countdown_left);
        for side in 0..2 {
            has_counted[side] |= left[side].is_some();
        }
        if has_counted == [true; 2] && left == [None; 2] {
            let after = allowances(&game.pair.sides[stayed])?;
            for (before, after) in before.into_iter().zip(after) {
                assert!(
                    before.abs_diff(after) < SECOND,
                    "{before:?}, then {after:?}"
                );
            }
            return Ok(());
        }
        game.run(35)?;
    }
    Err("the match does not go on".into())
}

/// Asserts that both sides count the pauses alike but for `margin`.
fn assert_count_alike(game: &ToyMatch, margin: Duration) -> TestResult {
    let [host, [own, peer]] = [
        allowances(&game.pair.sides[0])?,
        allowances(&game.pair.sides[1])?,
    ];
    for (host, guest) in host.into_iter().zip([peer, own]) {
        assert!(host.abs_diff(guest) < margin, "{host:?} and {guest:?}");
    }
    Ok(())
}

/// Asserts that the pause of `side` stands and counts on both sides, and that the match goes on once
/// it is ended.
fn assert_pause_counts_and_ends(game: &mut ToyMatch, side: usize) -> TestResult {
    let ticks = game.common();
    let before = allowances(&game.pair.sides[side])?;
    game.run(10_000)?;
    assert_eq!(game.common(), ticks, "it stands");
    let step = game.pair.sides[other(side)].next_tick();
    let (by_us, by_peer) = (false, true);
    assert_eq!(step, Step::Wait(Wait::Paused { by_us, by_peer }));
    let after = allowances(&game.pair.sides[side])?;
    assert!(before[0].abs_diff(after[0]).abs_diff(10 * SECOND) < SECOND);
    assert_eq!(before[1], after[1]);
    game.pair.sides[side].set_paused(false)?;
    game.run(5_000)?;
    assert!(game.common() > ticks + 80);
    Ok(())
}

/// The player who stayed pauses while nobody answers, while the other one runs the past again, or in
/// the countdown.
#[test]
fn a_pause_costs_nothing_while_the_other_player_is_not_back() -> TestResult {
    for (stayed, moment) in (0..2).flat_map(|side| (0..3).map(move |moment| (side, moment))) {
        let lost = other(stayed);
        let mut game = ToyMatch::running(5, Weather::ROUGH, 5_000)?;
        game.pair.asleep[lost] = true;
        game.run(10_000)?;
        if moment == 0 {
            game.pair.sides[stayed].set_paused(true)?;
        }
        game.run(200_000)?;
        game.pair.asleep[lost] = false;
        game.replayed = 0;
        game.restart(lost, 101)?;
        game.run_until(stayed, |stage| matches!(stage, ReturnStage::Replays { .. }))?;
        if moment == 1 {
            game.pair.sides[stayed].set_paused(true)?;
        }
        game.run(200_000)?;
        game.replayed = 20;
        if moment == 2 {
            while game.pair.sides[stayed].countdown_left().is_none() {
                game.run(5)?;
            }
            game.pair.sides[stayed].set_paused(true)?;
        }
        run_past_the_countdown(&mut game, stayed)?;
        let [own, _] = allowances(&game.pair.sides[stayed])?;
        assert!(own + SECOND > PAUSE_ALLOWANCE, "{own:?} at {moment}");
        assert_count_alike(&game, SECOND)?;
        assert_pause_counts_and_ends(&mut game, stayed)?;
    }
    Ok(())
}

#[test]
fn a_pause_from_before_an_interruption_goes_on_with_what_it_had_left() -> TestResult {
    for stayed in 0..2 {
        let lost = other(stayed);
        let mut game = ToyMatch::running(6, Weather::ROUGH, 5_000)?;
        game.pair.sides[stayed].set_paused(true)?;
        game.run(60_000)?;
        game.pair.asleep[lost] = true;
        game.run(200_000)?;
        game.pair.asleep[lost] = false;
        game.restart(lost, 101)?;
        run_past_the_countdown(&mut game, stayed)?;
        let [own, _] = allowances(&game.pair.sides[stayed])?;
        // The silence is an interruption only after a while.
        let spent = PAUSE_ALLOWANCE.abs_diff(own);
        assert!(spent > 59 * SECOND && spent < 65 * SECOND, "{spent:?}");
        assert_count_alike(&game, SECOND)?;
        assert_pause_counts_and_ends(&mut game, stayed)?;
    }
    Ok(())
}

/// The line breaks just before the other side can hear of the pause, so only one side counts the time
/// until it is noticed.
#[test]
fn a_pause_that_the_line_swallows_stands_once_it_is_back() -> TestResult {
    for side in 0..2 {
        let mut game = ToyMatch::running(8, Weather::CLEAR, 5_000)?;
        game.pair.sides[side].set_paused(true)?;
        game.pair.network.weather.cut = true;
        game.run(200_000)?;
        game.pair.network.weather.cut = false;
        run_past_the_countdown(&mut game, side)?;
        assert_count_alike(&game, OUTAGE_NOTICE + SECOND)?;
        assert_pause_counts_and_ends(&mut game, side)?;
        // Spent on one side first, it ends on both.
        let ticks = game.common();
        game.pair.sides[side].set_paused(true)?;
        game.run(u64::try_from(PAUSE_ALLOWANCE.as_millis())?)?;
        assert!(game.common() > ticks + 100);
        assert_eq!([game.end(0), game.end(1)], [None, None]);
    }
    Ok(())
}

#[test]
fn a_slow_replay_is_waited_for_and_both_sides_see_how_far_it_is() -> TestResult {
    let mut game = ToyMatch::running(3, Weather::ROUGH, 120_000)?;
    game.replayed = 1;
    // The second frame of the guest every 35 ms: about 110 s for 3,000 ticks.
    game.restart(1, 101)?;
    game.run_until(0, |stage| stage == ReturnStage::Asks)?;
    game.run_until(0, |stage| stage == ReturnStage::Receives)?;
    assert_eq!(game.pair.sides[0].gone_hint(), None);
    let mut last = Tick(0);
    for part in 1..=4 {
        game.run_until(
            0,
            |stage| matches!(stage, ReturnStage::Replays { done, of } if done.0 >= of.0 * part / 5),
        )?;
        let left = game.pair.sides[0].outage_left().ok_or("it stands")?;
        assert!(left + OUTAGE_NOTICE > OUTAGE_LIMIT, "{left:?} at {last:?}");
        let own = game.pair.sides[1].coming_back_stage();
        let Some(ReturnStage::Replays { done, of }) = own else {
            return Err(format!("the returning side is at {own:?}").into());
        };
        assert!(done > last && done < of, "{done:?} of {of:?}");
        last = done;
        game.run(15_000)?;
    }
    game.run(40_000)?;
    assert!(game.common() > last.0 as usize + 500);
    Ok(())
}

#[test]
fn a_replay_may_take_longer_than_an_outage() -> TestResult {
    let mut game = ToyMatch::running(7, Weather::CLEAR, 10_000)?;
    let tick = game.common();
    game.replayed = 0;
    game.restart(1, 101)?;
    game.run(u64::try_from(OUTAGE_LIMIT.as_millis())? + 30_000)?;
    assert_eq!(game.end(0), None);
    game.replayed = 20;
    game.run(10_000)?;
    assert!(game.common() > tick + 50);
    assert_eq!(game.pair.sides[0].outage_left(), None);
    Ok(())
}

/// A match whose player of `side` has just come back, so that both sides count down.
fn counting(seed: u64, side: usize) -> Result<ToyMatch, AnyError> {
    let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
    game.pair.asleep[side] = true;
    game.run(4_000)?;
    game.pair.asleep[side] = false;
    game.restart(side, 101)?;
    for _ in 0..2_000 {
        if game
            .pair
            .sides
            .iter()
            .all(|side| side.resumes_in().is_some())
        {
            return Ok(game);
        }
        game.run(5)?;
    }
    Err("nobody counts down".into())
}

#[test]
fn both_sides_stand_for_the_countdown_and_go_on_together() -> TestResult {
    for seed in 0..12 {
        let lost = usize::from(seed % 2 == 0);
        let mut game = counting(seed, lost)?;
        let stood = game.toys.each_ref().map(|toy| toy.record.len());
        // An order given meanwhile counts, once.
        game.pair.sides[lost].submit(PlayerCommand {
            player_id: slot(lost),
            entities: vec![EntityId(777_777)],
            order: UnitOrder::Stop,
            queue: false,
        })?;
        let mut ended = [0_u64; 2];
        let begun = game.pair.now;
        while ended.contains(&0) {
            game.run(5)?;
            let ran = game.toys.each_ref().map(|toy| toy.record.len());
            for side in 0..2 {
                let session = &mut game.pair.sides[side];
                if session.resumes_in().is_some() {
                    assert_eq!(ran[side], stood[side], "seed {seed}");
                    let step = session.next_tick();
                    assert!(matches!(step, Step::Wait(Wait::Resuming(_))), "{step:?}");
                } else if ended[side] == 0 {
                    ended[side] = game.pair.now - begun;
                }
            }
            assert!(ended.iter().all(|&at| at < 7_000), "seed {seed}: {ended:?}");
        }
        let length = u64::try_from(RESUME_COUNTDOWN.as_millis())?;
        assert!(ended.iter().all(|&at| at + 700 > length), "{ended:?}");
        assert!(
            ended[0].abs_diff(ended[1]) < 700,
            "seed {seed}: one way of the poor line at most, but {ended:?}"
        );
        game.run(5_000)?;
        let common = game.common();
        assert!(common > stood[0] + 80, "seed {seed}: {common}");
        for toy in &game.toys {
            let commands = toy.record.iter().flat_map(|run| &run.commands);
            let given = commands.filter(|it| it.entities[0] == EntityId(777_777));
            assert_eq!(given.count(), 1, "seed {seed}");
        }
    }
    Ok(())
}

#[test]
fn what_ends_a_wait_ends_a_countdown_too() -> TestResult {
    for seed in 0..12 {
        let lost = usize::from(seed % 2 == 0);
        for leaver in 0..2 {
            for closes in [false, true] {
                let mut game = counting(seed, lost)?;
                if closes {
                    game.pair.sides[leaver].close();
                } else {
                    game.pair.sides[leaver].leave();
                }
                game.run(2_000)?;
                assert_eq!(game.end(leaver), Some(&EndReason::Left));
                let told = game.end(other(leaver));
                assert_eq!(told, Some(&EndReason::PeerGaveUp), "seed {seed}");
            }
        }
        // Either side's game is closed again before the match goes on.
        for crashes in 0..2 {
            let mut game = counting(seed, lost)?;
            game.run(1_000)?;
            let stood = game.toys[other(crashes)].record.len();
            game.pair.asleep[crashes] = true;
            game.run(9_000)?;
            assert_eq!(game.pair.sides[other(crashes)].resumes_in(), None);
            assert!(game.pair.sides[other(crashes)].outage_left().is_some());
            let alone = game.toys[other(crashes)].record.len() - stood;
            assert!(alone <= 25, "seed {seed}: {alone} ticks alone");
            game.pair.asleep[crashes] = false;
            game.restart(crashes, 201)?;
            game.run(20_000)?;
            assert!(game.common() > stood + 150, "seed {seed}");
        }
    }
    Ok(())
}

#[test]
fn a_returning_player_who_falls_silent_is_not_waited_for_forever() -> TestResult {
    let mut game = ToyMatch::running(4, Weather::CLEAR, 10_000)?;
    game.replayed = 0;
    game.restart(1, 101)?;
    game.run_until(0, |stage| matches!(stage, ReturnStage::Replays { .. }))?;
    game.pair.asleep[1] = true;
    let limit = u64::try_from(OUTAGE_LIMIT.as_millis())?;
    game.run(limit - 5_000)?;
    assert_eq!(game.end(0), None);
    game.run(10_000)?;
    assert_eq!(game.end(0), Some(&EndReason::TimedOut));
    Ok(())
}

#[test]
fn a_record_of_a_megabyte_comes_across_a_poor_line() -> TestResult {
    let mut game = ToyMatch::running(5, Weather::CLEAR, 100)?;
    let mut rng = ChaCha8Rng::seed_from_u64(5);
    let mut bytes = 0;
    while bytes < 1_000_000 {
        for (side, session) in game.pair.sides.iter_mut().enumerate() {
            let command = PlayerCommand {
                player_id: slot(side),
                entities: (0..500).map(|_| EntityId(rng.gen::<u32>())).collect(),
                order: UnitOrder::Stop,
                queue: false,
            };
            let mut encoded = Vec::new();
            lockstep::encode_command(&command, &mut encoded)?;
            bytes += encoded.len();
            session.submit(command)?;
        }
        game.run(70)?;
    }
    game.run(2_000)?;
    let tick = game.common();
    game.pair.network.weather = Weather::ROUGH;
    game.restart(0, 0)?;
    game.run_until(1, |stage| matches!(stage, ReturnStage::Replays { .. }))?;
    game.run(30_000)?;
    assert!(game.common() >= tick + 500);
    Ok(())
}

#[test]
fn a_stranger_without_the_proof_learns_and_changes_nothing() -> TestResult {
    let mut game = ToyMatch::running(6, Weather::CLEAR, 5_000)?;
    for side in 0..2 {
        let mut stranger = returning(other(side), &game.host, MatchKey::of(1, 2), 77)?;
        let question = stranger.outgoing().ok_or("it asks")?;
        let partner = &mut game.pair.sides[side];
        assert!(!partner.receive_from_elsewhere(&question));
        assert_eq!(partner.answer_elsewhere(machine(7), &question), None);
        assert_eq!(partner.coming_back_stage(), None);
        stranger.advance(Duration::from_secs(1));
        // From the peer's own address, as from a program behind the same router.
        let sender = network::machine(game.pair.address[other(side)]);
        let repeat = stranger.outgoing().ok_or("it asks again")?;
        game.pair.sides[side].receive(sender, &repeat);
        assert_eq!(game.pair.sides[side].coming_back_stage(), None);
    }
    let tick = game.common();
    game.run(2_000)?;
    assert!(game.common() > tick + 40);

    // The stranger gives up without having heard that there is a match.
    game.key = MatchKey::of(1, 2);
    game.restart(1, 105)?;
    game.run(10_000)?;
    assert_eq!(game.pair.sides[0].coming_back_stage(), None);
    assert!(matches!(game.pair.sides[1].phase(), Phase::Returning));
    game.run(30_000)?;
    assert!(matches!(game.pair.sides[1].phase(), Phase::Returning));
    assert!(matches!(game.pair.sides[0].phase(), Phase::Playing(_)));
    game.run(570_000)?;
    assert_eq!(game.end(1), Some(&EndReason::NoAnswer));
    Ok(())
}

#[test]
fn a_partner_who_leaves_is_missed_at_every_stage() -> TestResult {
    for seed in 0..6 {
        let lost = usize::from(seed % 2 == 0);
        let partner = other(lost);
        // While nobody asked yet.
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
        game.pair.asleep[lost] = true;
        game.run(4_000)?;
        game.pair.sides[partner].leave();
        game.pair.asleep[lost] = false;
        game.restart(lost, 101)?;
        game.run(5_000)?;
        assert_eq!(game.end(lost), Some(&PARTNER_GAVE_UP), "seed {seed}");

        // While the record is run again.
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
        game.replayed = 0;
        game.restart(lost, 101)?;
        game.run_until(partner, |stage| {
            matches!(stage, ReturnStage::Replays { .. })
        })?;
        game.pair.sides[partner].leave();
        game.run(5_000)?;
        assert_eq!(game.end(lost), Some(&EndReason::PeerGaveUp), "seed {seed}");

        // And the other way round: the returning player thinks better of it.
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
        game.replayed = 0;
        game.restart(lost, 101)?;
        game.run_until(partner, |stage| {
            matches!(stage, ReturnStage::Replays { .. })
        })?;
        game.pair.sides[lost].leave();
        game.run(5_000)?;
        assert_eq!(
            game.end(partner),
            Some(&EndReason::PeerGaveUp),
            "seed {seed}"
        );
    }
    Ok(())
}

/// The player of the closed game does not want back: at once, or while their game still asks. The
/// partner may have moved, or this player's new game speaks from another address.
#[test]
fn a_player_who_gives_the_match_up_ends_it_for_the_partner() -> TestResult {
    let mut unheard = 0;
    for seed in 0..32 {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let lost = usize::from(seed % 2 == 0);
        let partner = other(lost);
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 5_000)?;
        game.pair.asleep[lost] = true;
        game.run(rng.gen_range::<u64, _>(10..5_000))?;
        game.pair.asleep[lost] = false;
        // A host at its old address hears a guest that has moved ask for it. Two that have both moved
        // cannot find each other.
        let moved = if lost == 0 && seed % 4 == 1 {
            game.pair.address[1] = 101;
            0
        } else {
            rng.gen_range::<u32, _>(0..2) * 100
        };
        game.restart(lost, game.pair.address[lost] + moved)?;
        if seed % 8 > 1 {
            game.run(rng.gen_range::<u64, _>(1..400))?;
        }
        unheard += usize::from(game.pair.sides[partner].coming_back_stage().is_none());
        game.pair.sides[lost].leave();
        assert_eq!(game.end(lost), Some(&EndReason::Left));
        game.run(5_000)?;
        assert_eq!(
            game.end(partner),
            Some(&EndReason::PeerGaveUp),
            "seed {seed}"
        );
        assert_eq!(game.end(lost), Some(&EndReason::Left));
        if lost == 0 && game.pair.address[1] == 101 {
            // This side does not know where the guest is and only answers it, and the guest asks no
            // more. If its one confirmation is lost, this side falls silent by the clock.
            game.run(6_000)?;
        }
        let rest = game.pair.sides[lost].take_farewell();
        assert!(rest.is_none(), "seed {seed}: the partner answered");
    }
    assert!((8..32).contains(&unheard), "{unheard}");
    Ok(())
}

#[test]
fn a_match_is_given_up_with_its_proof_only_and_in_vain_once_the_partner_has_gone() -> TestResult {
    let mut game = ToyMatch::running(8, Weather::CLEAR, 5_000)?;
    for side in 0..2 {
        let mut stranger = returning(other(side), &game.host, MatchKey::of(1, 2), 77)?;
        stranger.leave();
        let word = stranger.outgoing().ok_or("it gives up")?;
        let partner = &mut game.pair.sides[side];
        assert!(!partner.receive_from_elsewhere(&word));
        assert_eq!(partner.answer_elsewhere(machine(7), &word), None);
        let sender = network::machine(game.pair.address[other(side)]);
        game.pair.sides[side].receive(sender, &word);
    }
    let tick = game.common();
    game.run(2_000)?;
    assert!(game.common() > tick + 40);

    // The partner has left, or sleeps.
    for leaves in [true, false] {
        let mut game = ToyMatch::running(9, Weather::ROUGH, 5_000)?;
        game.pair.asleep[1] = true;
        game.run(4_000)?;
        if leaves {
            game.pair.sides[0].leave();
        }
        game.pair.asleep = [!leaves, false];
        game.restart(1, 101)?;
        game.pair.sides[1].leave();
        game.run(if leaves { 5_000 } else { 11_000 })?;
        assert!(game.pair.sides[1].take_farewell().is_none(), "{leaves}");
        let expected = leaves.then_some(&EndReason::Left);
        assert_eq!(game.end(0), expected);
    }
    Ok(())
}

/// The ticket of a player who closes the window before the partner has answered stays, so the
/// partner is told nothing.
#[test]
fn a_program_closed_on_the_way_back_does_not_give_the_match_up() -> TestResult {
    let mut game = ToyMatch::running(10, Weather::CLEAR, 5_000)?;
    let tick = game.common();
    game.restart(1, 101)?;
    game.pair.sides[1].close();
    assert_eq!(game.end(1), Some(&EndReason::Left));
    game.run(3_000)?;
    assert_eq!(game.end(0), None);
    game.restart(1, 201)?;
    game.run(10_000)?;
    assert!(game.common() > tick + 50);
    Ok(())
}

#[test]
fn a_farewell_without_its_session_says_that_the_match_is_over() -> TestResult {
    let mut game = ToyMatch::running(7, Weather::CLEAR, 5_000)?;
    let mut old = UdpLink::host("127.0.0.1:0")?;
    // The partner's socket has a peer once somebody was heard there.
    let mut peer = UdpLink::join(old.local_address()?)?;
    let mut back = returning(1, &game.host, game.key, 500)?;
    let partner = &mut game.pair.sides[0];
    let wait = |is_done: &mut dyn FnMut() -> Result<bool, AnyError>| -> TestResult {
        for _ in 0..3_000 {
            if is_done()? {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("nothing arrived in half a minute".into())
    };
    // No session time passes, so only what arrives can end anything.
    wait(&mut || {
        peer.send(&mut back)?;
        old.receive(partner, Duration::ZERO)?;
        peer.receive(&mut back, Duration::from_millis(1))?;
        Ok(partner.coming_back_stage() == Some(ReturnStage::Receives))
    })?;
    partner.leave();
    old.part(partner.take_farewell());
    assert!(old.has_farewells());
    let mut late = returning(1, &game.host, game.key, 501)?;
    wait(&mut || {
        peer.send(&mut late)?;
        old.linger(Duration::ZERO)?;
        peer.receive(&mut late, Duration::from_millis(1))?;
        Ok(late.phase() == Phase::Ended(&PARTNER_GAVE_UP))
    })
}

const fn won(winner: Side, by: WonBy) -> Outcome {
    Outcome::Won { winner, by }
}

/// What the player who comes back is told of a partner who has left the interrupted match.
const PARTNER_GAVE_UP: EndReason =
    EndReason::NoMatch(Some(Outcome::Nobody(NoWinner::GaveUp(Side::Peer))));

/// A decided match is not entered again, whether the partner still reads the result or has gone on.
#[test]
fn a_returning_player_learns_how_the_decided_match_ended() -> TestResult {
    let outcomes = [
        won(Side::Own, WonBy::Destruction),
        won(Side::Peer, WonBy::Destruction),
        won(Side::Own, WonBy::Surrender),
        won(Side::Peer, WonBy::Surrender),
        Outcome::Nobody(NoWinner::Stalemate),
        Outcome::Nobody(NoWinner::BothFell),
    ];
    for (seed, outcome) in (0..).zip(outcomes) {
        for leaves in [false, true] {
            let lost = usize::from(seed % 2 == 0);
            let partner = other(lost);
            let mut game = ToyMatch::running(seed, Weather::ROUGH, 3_000)?;
            game.pair.asleep[lost] = true;
            game.run(4_000)?;
            game.pair.sides[partner].set_outcome(outcome);
            if leaves {
                // On the result window, or for good; the interruption gives nothing up.
                game.pair.sides[partner].leave();
                game.run(60_000)?;
            }
            game.pair.asleep[lost] = false;
            game.restart(lost, 101)?;
            game.run(5_000)?;
            let told = EndReason::NoMatch(Some(outcome.from_peer()));
            assert_eq!(game.end(lost), Some(&told), "seed {seed}, {leaves}");
        }
    }
    Ok(())
}

#[test]
fn a_returning_player_learns_why_a_match_ended_undecided() -> TestResult {
    let lost = 1;
    // The partner leaves before the match counts as interrupted, and so gives it away.
    let mut game = ToyMatch::running(1, Weather::ROUGH, 3_000)?;
    game.pair.asleep[lost] = true;
    game.run(500)?;
    game.pair.sides[0].leave();
    game.pair.asleep[lost] = false;
    game.restart(lost, 101)?;
    game.run(5_000)?;
    let told = EndReason::NoMatch(Some(won(Side::Own, WonBy::Leaving)));
    assert_eq!(game.end(lost), Some(&told));

    // The partner has waited in vain, and still says so.
    let mut game = ToyMatch::running(2, Weather::ROUGH, 3_000)?;
    game.pair.asleep[lost] = true;
    game.run(u64::try_from(OUTAGE_LIMIT.as_millis())? + 5_000)?;
    assert_eq!(game.end(0), Some(&EndReason::TimedOut));
    game.pair.asleep[lost] = false;
    game.restart(lost, 101)?;
    game.run(5_000)?;
    let told = EndReason::NoMatch(Some(Outcome::Nobody(NoWinner::Outage)));
    assert_eq!(game.end(lost), Some(&told));

    // The two worlds parted, and one of the games was closed before its player had read so.
    for lost in 0..2 {
        let mut game = ToyMatch::running(3, Weather::ROUGH, 3_000)?;
        game.toys[lost].mix(1);
        game.run(2_000)?;
        for side in 0..2 {
            let end = game.end(side);
            assert!(matches!(end, Some(EndReason::Desync(_))), "{end:?}");
        }
        game.restart(lost, 101)?;
        game.run(5_000)?;
        let told = EndReason::NoMatch(Some(Outcome::Nobody(NoWinner::Apart)));
        assert_eq!(game.end(lost), Some(&told), "side {lost}");
    }
    Ok(())
}

/// The partner's world comes to the end on turns it had already, while the record is under way. A
/// player who is let in runs them too, unless the partner leaves first.
#[test]
fn a_partner_who_leaves_a_decided_match_does_not_give_it_up() -> TestResult {
    let mut game = ToyMatch::running(3, Weather::ROUGH, 3_000)?;
    game.replayed = 0;
    game.restart(1, 101)?;
    game.run_until(1, |stage| matches!(stage, ReturnStage::Replays { .. }))?;
    game.pair.sides[0].set_outcome(won(Side::Own, WonBy::Destruction));
    game.pair.sides[0].leave();
    game.run(5_000)?;
    let told = EndReason::NoMatch(Some(won(Side::Peer, WonBy::Destruction)));
    assert_eq!(game.end(1), Some(&told));

    Ok(())
}

/// Each side leaves with a word of how the match was decided, which the other one's world does not show.
#[test]
fn a_word_of_the_end_that_this_sides_match_does_not_show_makes_no_winner() -> TestResult {
    let words = [
        won(Side::Own, WonBy::Destruction),
        won(Side::Own, WonBy::Surrender),
        won(Side::Own, WonBy::Leaving),
        Outcome::Nobody(NoWinner::Stalemate),
        Outcome::Nobody(NoWinner::BothFell),
    ];
    for (seed, word) in (0..).zip(words) {
        for liar in 0..2 {
            let mut game = ToyMatch::running(seed, Weather::ROUGH, 3_000)?;
            game.pair.sides[liar].set_outcome(word);
            game.pair.sides[liar].leave();
            game.run(5_000)?;
            let disputed = EndReason::Disputed(word.from_peer());
            assert_eq!(game.end(other(liar)), Some(&disputed), "seed {seed}");
        }
    }
    // Whoever says that they lost has left a running match all the same.
    for loser in 0..2 {
        let mut game = ToyMatch::running(9, Weather::ROUGH, 3_000)?;
        game.pair.sides[loser].set_outcome(won(Side::Peer, WonBy::Destruction));
        game.pair.sides[loser].leave();
        game.run(5_000)?;
        assert_eq!(game.end(other(loser)), Some(&EndReason::PeerLeft));
    }
    Ok(())
}

/// The winner sees the end some ticks before the other side and leaves at once. The other side may have
/// paused meanwhile: its last turns run all the same, and its own world has the word.
#[test]
fn a_side_that_is_behind_still_comes_to_the_end_by_itself() -> TestResult {
    let defeat = won(Side::Peer, WonBy::Destruction);
    let mut led = [0; 2];
    for seed in 0..24 {
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 3_000)?;
        // Whoever is ahead sees the end first.
        while game.toys[0].record.len() == game.toys[1].record.len() {
            game.run(5)?;
        }
        let winner = usize::from(game.toys[1].record.len() > game.toys[0].record.len());
        let late = other(winner);
        led[winner] += 1;
        let end = game.toys[winner].record.len();
        if seed % 4 > 1 {
            game.pair.sides[late].set_paused(true)?;
        }
        game.pair.sides[winner].set_outcome(defeat.from_peer());
        game.pair.sides[winner].leave();
        for _ in 0..1_000 {
            game.run(5)?;
            // A window draws the verdict a little after the tick.
            if game.toys[late].record.len() >= end && game.end(late).is_none() {
                game.run(100)?;
                game.pair.sides[late].set_outcome(defeat);
            }
        }
        let ran = game.toys[late].record.len();
        assert!(
            ran >= end,
            "seed {seed}: {ran} of {end}, {:?}",
            game.end(late)
        );
        assert_eq!(game.end(late), Some(&EndReason::PeerLeft), "seed {seed}");
        // It tells what its own world shows to one who asks.
        let mut asks = returning(winner, &game.host, game.key, 78)?;
        let question = asks.outgoing().ok_or("it asks")?;
        let answer = game.pair.sides[late].answer_elsewhere(machine(7), &question);
        asks.receive(network::machine(0), &answer.ok_or("an answer")?);
        let told = EndReason::NoMatch(Some(defeat.from_peer()));
        assert_eq!(asks.phase(), Phase::Ended(&told), "seed {seed}");
    }
    assert!(led.iter().all(|&count| count > 3), "{led:?}");
    Ok(())
}

#[test]
fn a_stranger_does_not_learn_who_won() -> TestResult {
    for leaves in [false, true] {
        let mut game = ToyMatch::running(5, Weather::CLEAR, 3_000)?;
        for side in 0..2 {
            let partner = &mut game.pair.sides[side];
            partner.set_outcome(won(Side::Own, WonBy::Destruction));
            if leaves {
                partner.leave();
            }
            let mut stranger = returning(other(side), &game.host, MatchKey::of(1, 2), 77)?;
            let question = stranger.outgoing().ok_or("it asks")?;
            assert!(!partner.receive_from_elsewhere(&question));
            assert_eq!(partner.answer_elsewhere(machine(7), &question), None);
            let mut known = returning(other(side), &game.host, game.key, 78)?;
            let question = known.outgoing().ok_or("it asks")?;
            let answer = partner
                .answer_elsewhere(machine(7), &question)
                .ok_or("an answer")?;
            // The answer is of no use to another session, and says the same a second time.
            stranger.receive(network::machine(0), &answer);
            assert_eq!(stranger.phase(), Phase::Returning);
            known.receive(network::machine(0), &answer);
            known.receive(network::machine(0), &answer);
            let told = EndReason::NoMatch(Some(won(Side::Peer, WonBy::Destruction)));
            assert_eq!(known.phase(), Phase::Ended(&told));
        }
    }
    Ok(())
}

/// The partner's computer stands still. The other player closes the window meanwhile, which says that the
/// match is given up and leaves them the way back. The partner reads it and leaves its screen.
#[test]
fn a_partner_who_was_told_of_giving_up_still_answers_for_as_long_as_one_may_ask() -> TestResult {
    let won = won(Side::Own, WonBy::Destruction);
    for (seed, side, decided) in [(1, 0, None), (2, 1, None), (3, 0, Some(won))] {
        let mut game = ToyMatch::running(seed, Weather::CLEAR, 3_000)?;
        game.pair.asleep[side] = true;
        game.run(4_000)?;
        assert!(game.pair.sides[other(side)].outage_left().is_some());
        game.pair.sides[other(side)].close();
        game.pair.asleep[side] = false;
        if let Some(outcome) = decided {
            // The last turns that the partner had already decide the match.
            game.pair.sides[side].set_outcome(outcome);
        }
        game.run(1_000)?;
        assert_eq!(game.end(side), Some(&EndReason::PeerGaveUp));
        game.pair.asleep[other(side)] = true;
        game.run(60_000)?;
        let farewell = game.pair.sides[side].take_farewell().ok_or("an answer")?;

        let mut kept = UdpLink::host("127.0.0.1:0")?;
        let place = kept.local_address()?;
        let mut links = [UdpLink::join(place)?, UdpLink::join(place)?];
        kept.carry(links[1].local_address()?, farewell);
        let mut asking = [
            returning(other(side), &game.host, MatchKey::of(1, 2), 77)?,
            returning(other(side), &game.host, game.key, 78)?,
        ];
        let gave_up = Outcome::Nobody(NoWinner::GaveUp(Side::Own));
        let outcome = decided.map_or(gave_up, Outcome::from_peer);
        let told = EndReason::NoMatch(Some(outcome));
        // The stranger always asks first.
        for _ in 0..3_000 {
            for (link, session) in links.iter_mut().zip(&mut asking) {
                link.send(session)?;
            }
            kept.linger(Duration::ZERO)?;
            for (link, session) in links.iter_mut().zip(&mut asking) {
                link.receive(session, Duration::from_millis(1))?;
            }
            if asking[1].phase() == Phase::Ended(&told) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(asking[1].phase(), Phase::Ended(&told));
        assert_eq!(asking[0].phase(), Phase::Returning, "a stranger");
        assert_eq!(asking[0].dropped(), 0, "a stranger is not answered");

        assert!(kept.has_farewells(), "it can be asked again");
        kept.forget_returning();
        assert!(!kept.has_farewells(), "another match is next");
    }
    Ok(())
}

/// Both leave while neither hears the other, and both wait then for a question. That ends by the clock,
/// although each still hears the other.
#[test]
fn two_players_who_both_gave_up_fall_silent() -> TestResult {
    let mut game = ToyMatch::running(3, Weather::CLEAR, 3_000)?;
    game.pair.network.weather.cut = true;
    game.run(4_000)?;
    for side in &mut game.pair.sides {
        side.leave();
    }
    game.pair.network.weather.cut = false;
    game.run(u64::try_from(OUTAGE_LIMIT.as_millis())? + 5_000)?;
    for side in &mut game.pair.sides {
        assert!(side.take_farewell().is_none());
    }
    Ok(())
}

/// Neither has the match any more. Whoever learns it first still tells the other.
#[test]
fn two_players_whose_games_were_both_closed_tell_each_other() -> TestResult {
    let told = EndReason::NoMatch(Some(Outcome::Nobody(NoWinner::BothClosed)));
    for seed in 0..16 {
        let mut game = ToyMatch::running(seed, Weather::ROUGH, 3_000)?;
        // Each at its old address: neither could tell the other of a new one.
        game.restart(1, game.pair.address[1])?;
        if seed % 2 == 0 {
            // Before the host's game is closed too, its guest has asked nobody.
            game.pair.asleep[0] = true;
            game.run(2_000)?;
            game.pair.asleep[0] = false;
        }
        game.restart(0, game.pair.address[0])?;
        game.run(5_000)?;
        for side in 0..2 {
            assert_eq!(game.end(side), Some(&told), "seed {seed}, side {side}");
        }
        game.run(10_000)?;
        for side in &mut game.pair.sides {
            assert!(
                side.take_farewell().is_none(),
                "seed {seed}: it falls silent"
            );
        }
    }
    Ok(())
}
