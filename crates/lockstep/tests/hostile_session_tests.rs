//! What a stranger, or a player who breaks the rules on purpose, can do to a session.
//!
//! # Responsibility
//! Throws random, cut, changed, mixed and repeated datagrams of real matches at a session in every
//! stage, with and without its token, and holds that it neither panics, grows nor talks more than it
//! is spoken to. The other tests are single tricks. What a hostile player's orders do to the world is
//! `hostile_tests.rs`'s.
//!
//! # How it fits
//! The datagrams come from a match over the network of `support/network.rs`, whose sessions have
//! other tokens than the ones attacked. `a_long_attack_...` is the same for minutes, run by hand:
//! `cargo test --release -p lockstep --test hostile_session_tests -- --ignored`.

#[path = "support/network.rs"]
mod network;

use lockstep::{
    GuestConfig, LastGuest, Lockstep, MatchKey, Phase, Refusal, MAX_DATAGRAM, OUTAGE_NOTICE,
    PROTOCOL_VERSION,
};
use network::{
    guest_config, host_config, label, machine, play_due, AnyError, Pair, TestResult, Weather,
};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_types::{EntityId, PlayerCommand, PlayerId, UnitOrder};
use std::time::Duration;
use xxhash_rust::xxh64::xxh64;

const SECOND: Duration = Duration::from_secs(1);
const FRAME: Duration = Duration::from_millis(16);

/// The key of what anybody may say.
const OPEN: u64 = 0;

/// The tokens of the sessions under attack: the host's, the guest's and a returning guest's.
const TOKENS: [u64; 3] = [71_001, 71_002, 71_003];

/// Datagrams thrown at one session.
const VOLLEY: usize = 300;

/// Every world here has this checksum at every tick.
const CHECKSUM: u64 = 7;

fn stop(side: usize, units: u32) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(u8::from(side == 1)),
        entities: (0..units).map(EntityId).collect(),
        order: UnitOrder::Stop,
        queue: false,
    }
}

fn pair(tokens: [u64; 2]) -> Result<Pair, AnyError> {
    let (host, guest) = (host_config(["a", "b"], 5)?, guest_config("b")?);
    let mut pair = Pair::new(host.clone(), guest.clone(), Weather::CLEAR)?;
    pair.sides = [
        Lockstep::host(host, tokens[0])?,
        Lockstep::join(guest, tokens[1]),
    ];
    Ok(pair)
}

/// One frame of a side that builds its world at once and runs what is due.
fn frame(side: usize, session: &mut Lockstep) -> TestResult {
    if matches!(session.phase(), Phase::Loading(_)) {
        session.begin(CHECKSUM)?;
    }
    if matches!(session.phase(), Phase::Playing(_)) {
        session.submit(stop(side, 40))?;
    }
    while session.next_recorded().is_some() {}
    play_due(session, |_, _| Ok(CHECKSUM))
}

fn back(key: MatchKey, token: u64) -> Result<Lockstep, AnyError> {
    Ok(Lockstep::join(guest_config("b")?, token).coming_back(key))
}

/// The datagrams of a whole match: the handshake, turns, a pause, a way back and both goodbyes.
fn real_datagrams() -> Result<Vec<Vec<u8>>, AnyError> {
    let mut pair = pair([5, 6])?;
    pair.network.log = Some(Vec::new());
    pair.run(SECOND, frame)?;
    pair.sides[1].set_paused(true)?;
    pair.run(SECOND / 4, frame)?;
    pair.sides[1].set_paused(false)?;
    pair.sides[1] = back(pair.sides[0].match_key().ok_or("a match")?, 8)?;
    pair.address[1] = 101;
    pair.run(SECOND, frame)?;
    pair.sides[0].leave();
    pair.run(SECOND, frame)?;
    let log = pair.network.log.take().unwrap_or_default();
    let mut kinds = [0; 14];
    for (_, _, datagram) in &log {
        kinds[usize::from(datagram[4])] += 1;
    }
    // A hello, an offer, an update, a pass, a return, a part and how far it is.
    for kind in [1, 3, 4, 5, 9, 10, 11] {
        assert!(kinds[kind] > 0, "no message of kind {kind}: {kinds:?}");
    }
    Ok(log.into_iter().map(|(_, _, datagram)| datagram).collect())
}

/// Where the session under attack stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Waiting,
    Joining,
    Loading(usize),
    Playing(usize),
    Interrupted(usize),
    Returning,
    Receiving,
    Ended(usize),
}

const STAGES: [Stage; 12] = [
    Stage::Waiting,
    Stage::Joining,
    Stage::Loading(0),
    Stage::Loading(1),
    Stage::Playing(0),
    Stage::Playing(1),
    Stage::Interrupted(0),
    Stage::Interrupted(1),
    Stage::Returning,
    Stage::Receiving,
    Stage::Ended(0),
    Stage::Ended(1),
];

/// A session in `stage`, and its token.
fn victim(stage: Stage) -> Result<(Lockstep, u64), AnyError> {
    let mut pair = pair([TOKENS[0], TOKENS[1]])?;
    let side = match stage {
        Stage::Waiting => 0,
        Stage::Joining => 1,
        Stage::Loading(side) => {
            pair.run(SECOND, |_, _| Ok(()))?;
            side
        }
        Stage::Playing(side) => {
            pair.run(SECOND, frame)?;
            side
        }
        Stage::Interrupted(side) => {
            pair.run(SECOND, frame)?;
            pair.network.weather.cut = true;
            pair.run(OUTAGE_NOTICE + SECOND, |_, session| {
                play_due(session, |_, _| Ok(CHECKSUM))
            })?;
            side
        }
        Stage::Returning | Stage::Receiving => {
            pair.run(SECOND, frame)?;
            let key = pair.sides[0].match_key().ok_or("a match")?;
            pair.sides[1] = back(key, TOKENS[2])?;
            pair.address[1] = 101;
            if stage == Stage::Receiving {
                // The offer passes, and the parts, which are longer, do not.
                pair.network.weather.longest = 150;
                pair.run(SECOND, |_, _| Ok(()))?;
            }
            let [_, guest] = pair.sides;
            return Ok((guest, TOKENS[2]));
        }
        Stage::Ended(side) => {
            pair.run(SECOND, frame)?;
            pair.network.weather.cut = true;
            pair.sides[side].leave();
            side
        }
    };
    let [host, guest] = pair.sides;
    Ok(if side == 0 {
        (host, TOKENS[0])
    } else {
        (guest, TOKENS[1])
    })
}

/// Which phase it is, without what it holds.
const fn name_of(phase: &Phase<'_>) -> &'static str {
    match phase {
        Phase::Waiting => "waiting",
        Phase::Joining => "joining",
        Phase::Asking(_) => "asking",
        Phase::Busy => "busy",
        Phase::Loading(_) => "loading",
        Phase::Playing(_) => "playing",
        Phase::Returning => "returning",
        Phase::Replaying(_) => "replaying",
        Phase::Ended(_) => "ended",
    }
}

struct Attacker {
    rng: ChaCha8Rng,
    real: Vec<Vec<u8>>,
}

impl Attacker {
    fn below(&mut self, limit: usize) -> usize {
        let limit = u32::try_from(limit.max(1)).unwrap_or(u32::MAX);
        self.rng.gen_range::<u32, _>(0..limit) as usize
    }

    fn real(&mut self) -> Vec<u8> {
        let index = self.below(self.real.len());
        self.real[index].clone()
    }

    /// The bytes of a datagram up to its tag: often nearly a real one.
    fn content(&mut self) -> Vec<u8> {
        let mut bytes = self.real();
        bytes.truncate(bytes.len().saturating_sub(8));
        match self.below(6) {
            // As it was said to somebody.
            0 => {}
            1 => {
                let length = self.below(bytes.len());
                bytes.truncate(length);
            }
            2 | 3 => {
                for _ in 0..=self.below(4) {
                    // Behind the header, where the fields are.
                    let index = 5 + self.below(bytes.len().min(90).saturating_sub(5));
                    let value = [0, 1, 0x7F, 0x80, 0xFF, self.rng.gen::<u8>()][self.below(6)];
                    if let Some(byte) = bytes.get_mut(index) {
                        *byte = value;
                    }
                }
            }
            4 => {
                let other = self.real();
                bytes.truncate(self.below(bytes.len()));
                bytes.extend(&other[self.below(other.len())..]);
            }
            _ => {
                bytes.truncate(4);
                bytes.push(self.rng.gen_range::<u8, _>(0..15));
                let length = [8, 40, MAX_DATAGRAM + 20][self.below(3)];
                bytes.extend((0..self.below(length)).map(|_| self.rng.gen::<u8>()));
            }
        }
        bytes
    }

    /// A datagram for whoever takes those of `keys`.
    fn datagram(&mut self, keys: &[u64]) -> Vec<u8> {
        let mut bytes = self.content();
        let key = keys[self.below(keys.len())];
        let tag = xxh64(&bytes, key);
        bytes.extend(tag.to_le_bytes());
        bytes
    }

    /// Throws a volley at a session in `stage`. With its token it may end, and nothing worse.
    fn attack(&mut self, stage: Stage, has_token: bool) -> TestResult {
        let (mut session, token) = victim(stage)?;
        while session.outgoing().is_some() {}
        let keys = [OPEN, token, token, token];
        let keys = if has_token { &keys[..] } else { &keys[..1] };
        let before = name_of(&session.phase());
        for _ in 0..VOLLEY {
            let datagram = self.datagram(keys);
            let mut answers = 0;
            if self.rng.gen::<bool>() {
                session.receive(machine(1), &datagram);
            } else if !session.receive_from_elsewhere(&datagram) {
                answers += session
                    .answer_elsewhere(machine(7), &datagram)
                    .map_or(0, |it| it.len());
            }
            if !has_token {
                // Before time passes: only what the datagram itself brought about. The rest is what
                // the session tells its peer anyway.
                if matches!(stage, Stage::Waiting) {
                    while let Some(answer) = session.outgoing() {
                        answers += answer.len();
                    }
                }
                assert!(
                    answers <= datagram.len(),
                    "{stage:?}: {answers} bytes for {}",
                    datagram.len()
                );
            }
            session.advance(FRAME / 4);
            play_due(&mut session, |_, _| Ok(CHECKSUM))?;
            let mut said = 0;
            while let Some(datagram) = session.outgoing() {
                assert!(datagram.len() <= MAX_DATAGRAM);
                said += 1;
            }
            assert!(said <= 16, "{stage:?}: {said} datagrams at once");
        }
        // Another version's notice needs no token as long as a guest knows no host.
        if !has_token && stage != Stage::Joining {
            let after = name_of(&session.phase());
            assert_eq!(before, after, "{stage:?}: {:?}", session.phase());
        }
        // Everything a session keeps is in its debug text, at some letters a byte.
        let kept = format!("{session:?}").len();
        assert!(kept < 6 * VOLLEY * MAX_DATAGRAM, "{stage:?}: {kept}");
        Ok(())
    }
}

fn attack_all(seed: u64, rounds: usize) -> TestResult {
    let mut attacker = Attacker {
        rng: ChaCha8Rng::seed_from_u64(seed),
        real: real_datagrams()?,
    };
    for _ in 0..rounds {
        for stage in STAGES {
            attacker.attack(stage, false)?;
            attacker.attack(stage, true)?;
        }
    }
    Ok(())
}

#[test]
fn nonsense_in_any_stage_neither_panics_nor_grows_nor_is_answered_at_length() -> TestResult {
    attack_all(1, 6)
}

/// Some millions of datagrams.
#[test]
#[ignore = "for a change of the wire format, in a release build"]
fn a_long_attack_does_no_more_than_a_short_one() -> TestResult {
    (2..10).try_for_each(|seed| attack_all(seed, 100))
}

/// A forged sender address could otherwise have two hosts of different versions tell each other so for
/// ever.
#[test]
fn a_host_does_not_answer_another_hosts_version_notice() -> TestResult {
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1)?;
    let mut hello = Lockstep::join(guest_config("b")?, 2)
        .outgoing()
        .ok_or("a guest asks at once")?;
    hello[2] ^= 0x40;
    assert!(host.receive(machine(1), &hello));
    let mut notice = host.outgoing().ok_or("another version is told")?;
    assert_eq!(notice[2..4], PROTOCOL_VERSION.to_le_bytes());
    notice[2] ^= 0x40;
    assert!(!host.receive(machine(1), &notice));
    assert_eq!(host.outgoing(), None);
    Ok(())
}

/// The longest refusal names the host's version, and goes only to who receives at their address.
#[test]
fn a_guest_that_does_not_fit_shows_first_that_it_is_there() -> TestResult {
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1)?;
    let mut config: GuestConfig = guest_config("b")?;
    config.identity.build = label("x")?;
    let mut guest = Lockstep::join(config, 2);
    let hello = guest.outgoing().ok_or("a hello")?;
    host.receive(machine(1), &hello);
    assert_eq!(host.last_guest(), None);
    let pass = host.outgoing().ok_or("a pass")?;
    guest.receive(machine(0), &pass);
    host.receive(machine(1), &guest.outgoing().ok_or("at once again")?);
    let turned_away = LastGuest::TurnedAway(Refusal::Build(label("test")?));
    assert_eq!(host.last_guest(), Some(&turned_away));
    Ok(())
}

/// Each way back has the whole record written, which may be megabytes.
#[test]
fn a_player_who_comes_back_again_and_again_gets_one_record_a_second() -> TestResult {
    let mut pair = pair([TOKENS[0], TOKENS[1]])?;
    pair.run(SECOND, frame)?;
    let [host, _] = &mut pair.sides;
    let key = host.match_key().ok_or("a match")?;
    let comes_back = |host: &mut Lockstep, token| -> Result<bool, AnyError> {
        let mut guest = back(key, token)?;
        let question = guest.outgoing().ok_or("a question")?;
        assert!(!host.receive_from_elsewhere(&question));
        let offer = host
            .answer_elsewhere(machine(7), &question)
            .ok_or("an offer")?;
        guest.receive(machine(0), &offer);
        let request = guest.outgoing().ok_or("a request")?;
        Ok(host.receive_from_elsewhere(&request))
    };
    assert!(comes_back(host, 100)?);
    for token in 101..140 {
        assert!(!comes_back(host, token)?);
    }
    host.advance(SECOND);
    assert!(comes_back(host, 140)?, "a second crash is no worse");
    Ok(())
}
