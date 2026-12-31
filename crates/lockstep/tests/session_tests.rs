//! The session's rules without a simulation: handshake, pace, pauses, goodbyes and a bad peer.
//!
//! # Responsibility
//! Drives two sessions over the simulated network with a digest of the commands in place of a
//! world, so equal digests mean equal bundles, and long matches cost nothing.

#[path = "support/network.rs"]
mod network;

use lockstep::{
    CallError, EndReason, GoneHint, GuestConfig, LastGuest, Lockstep, Outcome, Phase, Refusal,
    RulesDigest, Side, Step, SubmitError, Turn, Wait, WonBy, LOADING_LIMIT, LOADING_SILENCE,
    MAX_COMMANDS_PER_TURN, MAX_COMMANDS_PER_WINDOW, MIN_DELAY, OUTAGE_LIMIT, OUTAGE_NOTICE,
    PAUSE_ALLOWANCE, PROTOCOL_VERSION, RESUME_COUNTDOWN,
};
use network::{
    guest_config, host_config, identity, label, machine, offered, play_due, Pair, TestResult,
    Weather,
};
use proptest::prelude::*;
use sim_types::{EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2, UnitOrder};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

const SECOND: Duration = Duration::from_secs(1);

/// A stand-in for a world: a running digest of its input.
#[derive(Default)]
struct Ledger {
    ticks: u32,
    digest: u64,
    commands: usize,
    /// Tick at which each local command took effect.
    local: Vec<u32>,
}

impl Ledger {
    fn take(&mut self, turn: &Turn) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.digest.hash(&mut hasher);
        turn.bundle.tick.hash(&mut hasher);
        turn.bundle.commands.hash(&mut hasher);
        self.digest = hasher.finish();
        self.ticks += 1;
        self.commands += turn.bundle.commands.len();
        self.local
            .extend(turn.local.clone().map(|_| turn.bundle.tick.0));
        self.digest
    }
}

fn walk(side: usize, unit: u32) -> PlayerCommand {
    let target = SimVec2::new(SimScalar::from_i32(3), SimScalar::from_i32(-4));
    PlayerCommand {
        player_id: PlayerId(u8::from(side == 1)),
        entities: vec![EntityId(unit), EntityId(unit + 1)],
        order: UnitOrder::Move { target },
        queue: false,
    }
}

fn pair(weather: Weather) -> Result<Pair, network::AnyError> {
    Pair::new(host_config(["a", "b"], 5)?, guest_config("b")?, weather)
}

/// Plays `duration` with one command of each side every third tick.
fn play(pair: &mut Pair, ledgers: &mut [Ledger; 2], duration: Duration) -> TestResult {
    pair.run(duration, |side, session| {
        if offered(session).is_some() {
            session.begin(0)?;
        }
        play_due(session, |session, turn| {
            if turn.bundle.tick.0.is_multiple_of(3) {
                session.submit(walk(side, turn.bundle.tick.0))?;
            }
            Ok(ledgers[side].take(&turn))
        })
    })
}

fn end(session: &Lockstep) -> Option<&EndReason> {
    match session.phase() {
        Phase::Ended(reason) => Some(reason),
        _ => None,
    }
}

#[test]
fn a_match_over_a_poor_network_runs_at_full_speed() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    // The first seconds find the delay.
    play(&mut pair, &mut ledgers, 10 * SECOND)?;
    let found = ledgers[0].ticks;
    play(&mut pair, &mut ledgers, 60 * SECOND)?;
    let ran = ledgers[0].ticks - found;
    assert!((1_440..=1_510).contains(&ran), "{ran} ticks in a minute");
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    assert!(ledgers[1].commands > 1_000);
    assert!(
        pair.sides[0].dropped() > 0,
        "damaged datagrams were counted"
    );
    // Both directions together, headers of the network not counted.
    let rate = pair.network.sent.0 / 70;
    assert!(rate < 12_000, "{rate} bytes a second");
    Ok(())
}

/// Milliseconds between two frames of the host and of the guest: programs that draw one to three
/// pictures a second, or fewer, against one of the same kind and against a quick one.
const SLOW_FRAMES: [[u64; 2]; 14] = [
    [300, 300],
    [500, 500],
    [1_000, 1_000],
    [3_000, 3_000],
    [300, 1_000],
    [3_000, 500],
    [15, 300],
    [300, 15],
    [15, 500],
    [500, 15],
    [15, 1_000],
    [1_000, 15],
    [15, 3_000],
    [3_000, 15],
];

/// Ticks the slower side of `frame` can run in a minute: it catches up with at most a quarter of a
/// second in each of its frames.
fn most_ticks_a_minute(frame: [u64; 2]) -> u64 {
    60_000 / frame[0].max(frame[1]) * (250 / 40)
}

/// A side that reads what arrived once in a long frame does not take the frame for the silence of the
/// peer, or both would only say that they are there and wait for each other's turns.
#[test]
fn a_match_starts_and_goes_on_however_slowly_a_side_draws() -> TestResult {
    for weather in [Weather::CLEAR, Weather::ROUGH] {
        for frame in SLOW_FRAMES {
            let is_poor = weather.loss > 0;
            // A side that speaks every 3 s is silent for 6 s when one datagram is lost, which is an
            // interruption.
            if is_poor && frame.contains(&3_000) {
                continue;
            }
            let mut pair = pair(weather)?;
            pair.frame = frame;
            let mut ledgers = <[Ledger; 2]>::default();
            play(&mut pair, &mut ledgers, 60 * SECOND)?;
            let before = ledgers.each_ref().map(|ledger| ledger.ticks);
            play(&mut pair, &mut ledgers, 60 * SECOND)?;
            let share = if is_poor { 70 } else { 95 };
            let least = most_ticks_a_minute(frame) * share / 100;
            for (ledger, before) in ledgers.iter().zip(before) {
                let ran = ledger.ticks - before;
                let is_enough = before > 0 && u64::from(ran) >= least;
                assert!(is_enough, "{frame:?}: {before}, then {ran} of {least}");
            }
            assert_eq!(pair.sides.each_ref().map(end), [None, None]);
        }
    }
    Ok(())
}

/// Long frames of this side do not hide a peer that is gone: it is noticed a frame or two after the
/// time that a quick side takes.
#[test]
fn a_side_that_draws_slowly_still_misses_a_silent_peer_in_time() -> TestResult {
    // A frame counts as a second at most, so the slowest ones here are of that length.
    for frame in SLOW_FRAMES.into_iter().filter(|it| !it.contains(&3_000)) {
        let mut pair = pair(Weather::CLEAR)?;
        pair.frame = frame;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut pair, &mut ledgers, 30 * SECOND)?;
        pair.network.weather.cut = true;
        let heard = pair.network.sent.0;
        let slack = Duration::from_millis(2 * frame[0].max(frame[1]));
        play(&mut pair, &mut ledgers, OUTAGE_NOTICE + slack)?;
        let is_missed = |side: &Lockstep| side.outage_left().is_some();
        assert!(pair.sides.iter().all(is_missed), "{frame:?}");
        // Little is said to it meanwhile: its socket may have to keep that.
        play(&mut pair, &mut ledgers, 60 * SECOND)?;
        let said = pair.network.sent.0 - heard;
        assert!(said < 20_000, "{frame:?}: {said} bytes");
        play(
            &mut pair,
            &mut ledgers,
            OUTAGE_LIMIT.saturating_sub(60 * SECOND),
        )?;
        let lost = Some(&EndReason::TimedOut);
        assert_eq!(pair.sides.each_ref().map(end), [lost, lost], "{frame:?}");
    }
    Ok(())
}

#[test]
fn on_a_good_network_the_delay_shrinks_to_its_least() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 90 * SECOND)?;
    let delays = pair.sides.each_ref().map(Lockstep::input_delay);
    assert!(
        delays.iter().flatten().all(|&delay| delay <= MIN_DELAY + 1),
        "{delays:?}"
    );
    Ok(())
}

#[test]
fn a_burst_of_commands_is_spread_and_none_is_lost() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    let mut given = false;
    pair.run(10 * SECOND, |side, session| {
        if offered(session).is_some() {
            session.begin(0)?;
        }
        if side == 0 && !given && matches!(session.phase(), Phase::Playing(_)) {
            for unit in 0..250 {
                session.submit(walk(side, unit))?;
            }
            given = true;
        }
        play_due(session, |_, turn| Ok(ledgers[side].take(&turn)))
    })?;
    let ticks = &ledgers[0].local;
    assert_eq!(ticks.len(), 250);
    assert!(ticks.is_sorted());
    let most = ticks.chunk_by(|a, b| a == b).map(<[u32]>::len).max();
    assert_eq!(most, Some(MAX_COMMANDS_PER_TURN));
    let window = ticks.iter().filter(|&&tick| tick < ticks[0] + 25).count();
    assert_eq!(window, MAX_COMMANDS_PER_WINDOW);
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    Ok(())
}

/// Both sides run on, after a countdown if one is due. The session itself compares their digests and
/// would end if they differed.
fn assert_goes_on(pair: &mut Pair, ledgers: &mut [Ledger; 2]) -> TestResult {
    let before = ledgers.each_ref().map(|ledger| ledger.ticks);
    play(pair, ledgers, RESUME_COUNTDOWN + 10 * SECOND)?;
    for (ledger, before) in ledgers.iter().zip(before) {
        assert!(
            ledger.ticks > before + 200,
            "{} after {before}",
            ledger.ticks
        );
    }
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    assert_eq!(
        pair.sides.each_ref().map(Lockstep::outage_left),
        [None, None]
    );
    Ok(())
}

#[test]
fn an_outage_of_minutes_is_waited_out_and_an_endless_one_ends_the_match() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    assert_eq!(pair.sides[0].outage_left(), None);
    pair.network.weather.cut = true;
    let cut = OUTAGE_LIMIT.saturating_sub(10 * SECOND);
    play(&mut pair, &mut ledgers, cut)?;
    let step = pair.sides[0].next_tick();
    assert!(
        matches!(step, Step::Wait(Wait::Peer(waited)) if waited > cut / 2),
        "{step:?}"
    );
    for side in &pair.sides {
        let left = side.outage_left().ok_or("the match is interrupted")?;
        assert!((9 * SECOND..12 * SECOND).contains(&left), "{left:?}");
    }
    pair.network.weather.cut = false;
    assert_goes_on(&mut pair, &mut ledgers)?;

    pair.network.weather.cut = true;
    play(&mut pair, &mut ledgers, OUTAGE_LIMIT + 2 * SECOND)?;
    let lost = Some(&EndReason::TimedOut);
    assert_eq!(pair.sides.each_ref().map(end), [lost, lost]);
    Ok(())
}

/// A side says little to a silent peer, but often enough that nobody waits for it once the line is
/// back.
#[test]
fn a_match_goes_on_half_a_second_after_a_short_cut() -> TestResult {
    for cut in (1..=20).map(|quarters| quarters * SECOND / 4) {
        let mut pair = pair(Weather::CLEAR)?;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut pair, &mut ledgers, 5 * SECOND)?;
        pair.network.weather.cut = true;
        play(&mut pair, &mut ledgers, cut)?;
        let stood = ledgers.each_ref().map(|ledger| ledger.ticks);
        pair.network.weather.cut = false;
        play(&mut pair, &mut ledgers, SECOND * 6 / 10)?;
        let is_heard = |side: &Lockstep| side.outage_left().is_none();
        assert!(pair.sides.iter().all(is_heard), "{cut:?}");
        // One that seemed as long as the countdown is followed by it.
        if cut + SECOND / 2 < RESUME_COUNTDOWN {
            let goes_on = |side: usize| ledgers[side].ticks > stood[side];
            assert!(goes_on(0) && goes_on(1), "{cut:?}");
        }
    }
    Ok(())
}

/// Both sides stand once more after a long interruption and not after a hiccup, whichever ways of
/// the line had failed, and whether or not one side was away without noticing it.
#[test]
fn a_long_outage_is_followed_by_a_countdown_on_both_sides_and_a_hiccup_by_none() -> TestResult {
    let length = RESUME_COUNTDOWN;
    for (cut, sleeper, counts) in [
        (length.saturating_sub(2 * SECOND), None, false),
        (3 * length, None, true),
        (3 * length, Some(0), true),
        (3 * length, Some(1), true),
    ] {
        let mut pair = pair(Weather::ROUGH)?;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut pair, &mut ledgers, 5 * SECOND)?;
        match sleeper {
            Some(side) => pair.asleep[side] = true,
            None => pair.network.weather.cut = true,
        }
        play(&mut pair, &mut ledgers, cut)?;
        assert_eq!(
            pair.sides.each_ref().map(Lockstep::resumes_in),
            [None, None]
        );
        pair.asleep = [false; 2];
        pair.network.weather.cut = false;
        play(&mut pair, &mut ledgers, SECOND)?;
        let left = pair.sides.each_ref().map(Lockstep::resumes_in);
        assert_eq!(left.map(|left| left.is_some()), [counts; 2], "{cut:?}");
        if counts {
            let stood = ledgers.each_ref().map(|ledger| ledger.ticks);
            play(&mut pair, &mut ledgers, 3 * SECOND)?;
            assert_eq!(ledgers.each_ref().map(|ledger| ledger.ticks), stood);
            play(&mut pair, &mut ledgers, 3 * SECOND)?;
        }
        assert_goes_on(&mut pair, &mut ledgers)?;
        let left = pair.sides.each_ref().map(Lockstep::resumes_in);
        assert_eq!(left, [None, None], "one countdown is enough");
    }
    Ok(())
}

#[test]
fn a_peer_that_returns_from_another_address_is_followed() -> TestResult {
    for side in 0..2 {
        let mut pair = pair(Weather::ROUGH)?;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut pair, &mut ledgers, 5 * SECOND)?;
        pair.network.weather.cut = true;
        play(&mut pair, &mut ledgers, 120 * SECOND)?;
        pair.network.weather.cut = false;
        pair.address[side] = 7;
        assert_goes_on(&mut pair, &mut ledgers)?;
        assert_eq!(pair.peer[1 - side], 7);
        // Without an outage too, and with late datagrams of the old address behind it.
        pair.address[side] = 8;
        assert_goes_on(&mut pair, &mut ledgers)?;
        assert_eq!(pair.peer[1 - side], 8);
    }
    Ok(())
}

#[test]
fn a_stranger_cannot_take_the_peers_place() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    // What the guest sends now is read on its way and lost; what it sends later arrives.
    let mut attempts = Vec::new();
    while attempts.len() < 20 {
        pair.sides[1].advance(Duration::from_millis(40));
        attempts.extend(std::iter::from_fn(|| pair.sides[1].outgoing()));
    }
    play(&mut pair, &mut ledgers, SECOND)?;
    // The line fails, and the stranger offers copies, a changed copy, and a hello of its own.
    pair.network.weather.cut = true;
    play(&mut pair, &mut ledgers, 60 * SECOND)?;
    let left = pair.sides[0].outage_left();
    let mut guest = guest_config("b")?;
    guest.name = label("Eve")?;
    let mut changed = attempts[0].clone();
    // The number of the update, which follows five bytes of header.
    changed[5] ^= 0x7F;
    attempts.push(changed);
    attempts.extend(Lockstep::join(guest, 3).outgoing());
    for datagram in &attempts {
        assert!(!pair.sides[0].receive_from_elsewhere(datagram));
    }
    assert_eq!(pair.sides[0].dropped(), attempts.len() as u64);
    assert_eq!(pair.sides[0].outage_left(), left, "it is no sign of life");
    // Eve is answered like anybody, and says nothing about Ben.
    let hello = attempts.last().ok_or("a hello")?;
    assert!(pair.sides[0].answer_elsewhere(machine(7), hello).is_some());
    assert_eq!(pair.sides[0].gone_hint(), None);
    // As Ben she changes what the host reads, and nothing else.
    let hello = Lockstep::join(guest_config("b")?, 3).outgoing();
    let answer = pair.sides[0].answer_elsewhere(machine(7), &hello.ok_or("a hello")?);
    assert!(answer.is_some());
    assert_eq!(pair.sides[0].gone_hint(), Some(GoneHint::AsksAgain));
    assert_eq!(pair.sides[0].outage_left(), left);
    pair.network.weather.cut = false;
    assert_goes_on(&mut pair, &mut ledgers)
}

/// A killed game says no goodbye. The new one knows nothing of the match, and asks from the old
/// address, whose port it may get again, or from another one.
#[test]
fn a_guest_that_was_killed_and_asks_again_is_told_from_one_that_is_cut_off() -> TestResult {
    for address in [1, 7] {
        let mut pair = pair(Weather::ROUGH)?;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut pair, &mut ledgers, 5 * SECOND)?;
        pair.asleep[1] = true;
        play(&mut pair, &mut ledgers, 8 * SECOND)?;
        assert!(pair.sides[0].outage_left().is_some());
        assert_eq!(pair.sides[0].gone_hint(), None, "it may only be cut off");

        pair.sides[1] = Lockstep::join(guest_config("b")?, 4_444);
        pair.asleep[1] = false;
        pair.address[1] = address;
        play(&mut pair, &mut ledgers, 2 * SECOND)?;
        assert_eq!(pair.sides[0].gone_hint(), Some(GoneHint::AsksAgain));
        assert!(pair.sides[0].outage_left().is_some(), "a hint ends nothing");
        assert_eq!(pair.sides[1].phase(), Phase::Busy, "from {address}");
    }
    Ok(())
}

#[test]
fn a_host_that_was_killed_and_hosts_again_is_told_from_one_that_is_cut_off() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.asleep[0] = true;
    play(&mut pair, &mut ledgers, 8 * SECOND)?;
    assert_eq!(pair.sides[1].gone_hint(), None);

    pair.sides[0] = Lockstep::host(host_config(["a", "b"], 6)?, 3_333)?;
    pair.asleep[0] = false;
    pair.welcoming = false;
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    assert_eq!(pair.sides[1].gone_hint(), Some(GoneHint::Forgotten));
    assert!(pair.sides[1].outage_left().is_some(), "a hint ends nothing");
    assert_eq!(pair.sides[0].question(), None, "nobody asked its player");
    assert_eq!(pair.sides[0].last_guest(), None);
    Ok(())
}

/// Only one way of the line fails, so that the guest's questions reach the host of the match.
#[test]
fn a_host_that_still_plays_gives_no_hint_and_the_peers_return_takes_one_back() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.address[1] = 7;
    let (host, there) = (pair.address[0], 9);
    pair.peer[1] = there;
    // The guest's datagrams arrive as from a new address; the host's go astray.
    for _ in 0..1_000 {
        play(&mut pair, &mut ledgers, Duration::from_millis(5))?;
        for (_, datagram) in pair.network.arrivals(pair.now, there) {
            assert_eq!(pair.sides[0].answer_elsewhere(machine(7), &datagram), None);
            pair.sides[0].receive_from_elsewhere(&datagram);
        }
    }
    assert!(pair.sides[1].outage_left().is_some());
    assert_eq!(pair.sides.each_ref().map(Lockstep::gone_hint), [None; 2]);

    let hello = Lockstep::join(guest_config("b")?, 3).outgoing();
    pair.network.weather.cut = true;
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    assert!(pair.sides[0]
        .answer_elsewhere(machine(7), &hello.ok_or("a hello")?)
        .is_some());
    assert_eq!(pair.sides[0].gone_hint(), Some(GoneHint::AsksAgain));
    pair.network.weather.cut = false;
    pair.peer = [7, host];
    assert_goes_on(&mut pair, &mut ledgers)?;
    pair.network.weather.cut = true;
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    assert!(pair.sides[0].outage_left().is_some());
    assert_eq!(pair.sides[0].gone_hint(), None, "of the outage before");
    Ok(())
}

#[test]
fn a_computer_that_slept_goes_on_without_a_rush() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.asleep[1] = true;
    play(
        &mut pair,
        &mut ledgers,
        OUTAGE_LIMIT.saturating_sub(10 * SECOND),
    )?;
    pair.asleep[1] = false;
    let before = ledgers[1].ticks;
    // Its first frame is longer than any limit.
    play(&mut pair, &mut ledgers, Duration::from_millis(35))?;
    let rush = ledgers[1].ticks - before;
    assert!(rush <= 6, "{rush} ticks in the first frame");
    assert_goes_on(&mut pair, &mut ledgers)
}

#[test]
fn whoever_waits_out_an_outage_learns_at_its_end_that_the_other_has_left() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.network.weather.cut = true;
    play(&mut pair, &mut ledgers, 20 * SECOND)?;
    pair.sides[1].leave();
    assert_eq!(end(&pair.sides[1]), Some(&EndReason::Left));
    play(&mut pair, &mut ledgers, OUTAGE_LIMIT / 2)?;
    assert_eq!(end(&pair.sides[0]), None, "nothing told the host");
    // The guest's program is still there, at a new address.
    pair.network.weather.cut = false;
    pair.address[1] = 7;
    play(&mut pair, &mut ledgers, 3 * SECOND)?;
    assert_eq!(end(&pair.sides[0]), Some(&EndReason::PeerGaveUp));
    let before = pair.network.sent;
    play(&mut pair, &mut ledgers, 10 * SECOND)?;
    // Both know. The host shows once a second that it can still be asked, in case the guest's window was
    // closed, and nobody answers that.
    let datagrams = pair.network.sent.1 - before.1;
    assert!((9..=11).contains(&datagrams), "{datagrams}");
    assert!(pair.sides[1].take_farewell().is_none());
    Ok(())
}

/// The peer's datagrams do not reach the leaver, but the leaver's reach the peer once a second.
#[test]
fn a_goodbye_nobody_confirms_is_repeated_slowly_and_not_forever() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.asleep[0] = true;
    pair.sides[1].leave();
    play(&mut pair, &mut ledgers, SECOND)?;
    let count = |pair: &mut Pair, ledgers: &mut _, duration| {
        let before = pair.network.sent.1;
        play(pair, ledgers, duration).map(|()| pair.network.sent.1 - before)
    };
    let minute = count(&mut pair, &mut ledgers, 60 * SECOND)?;
    assert!((50..=61).contains(&minute), "{minute} in a minute");
    play(&mut pair, &mut ledgers, OUTAGE_LIMIT)?;
    assert_eq!(count(&mut pair, &mut ledgers, 60 * SECOND)?, 0);
    Ok(())
}

/// Someone who read the traffic cannot make a farewell talk with what was read, and someone who
/// did not cannot say goodbye for a player.
#[test]
fn a_strangers_goodbye_ends_nothing_and_a_farewell_answers_no_stranger() -> TestResult {
    let mut honest = pair(Weather::CLEAR)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut honest, &mut ledgers, 5 * SECOND)?;
    let mut other = Pair::new(
        host_config(["a", "b"], 6)?,
        guest_config("b")?,
        Weather::CLEAR,
    )?;
    // The same two players in another match, with other tokens.
    other.sides = [
        Lockstep::host(host_config(["a", "b"], 5)?, 3_333)?,
        Lockstep::join(guest_config("b")?, 4_444),
    ];
    play(&mut other, &mut ledgers, 5 * SECOND)?;
    let mut goodbyes = Vec::new();
    for side in &mut other.sides {
        side.leave();
        goodbyes.extend(std::iter::from_fn(|| side.outgoing()));
    }
    assert!(goodbyes.len() >= 2);
    for side in &mut honest.sides {
        for goodbye in &goodbyes {
            side.receive(machine(7), goodbye);
            assert!(!side.receive_from_elsewhere(goodbye));
        }
        assert_eq!(end(side), None);
    }

    let mut read = Vec::new();
    while read.len() < 20 {
        honest.sides[0].advance(Duration::from_millis(40));
        read.extend(honest.sides[0].outgoing());
    }
    let guest = &mut honest.sides[1];
    guest.receive(machine(0), &read[19]);
    guest.leave();
    while guest.outgoing().is_some() {}
    for datagram in read.iter().chain(&goodbyes) {
        guest.receive(machine(0), datagram);
        assert!(!guest.receive_from_elsewhere(datagram));
        guest.advance(Duration::from_millis(1));
    }
    assert_eq!(guest.outgoing(), None, "copies and strangers get no answer");
    Ok(())
}

#[test]
fn an_agreed_match_that_never_loads_is_given_up() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    pair.run(LOADING_LIMIT.saturating_sub(5 * SECOND), |_, _| Ok(()))?;
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    pair.run(10 * SECOND, |_, _| Ok(()))?;
    let late = Some(&EndReason::NotLoaded);
    assert_eq!(pair.sides.each_ref().map(end), [late, late]);
    Ok(())
}

/// Computers without a graphics card took up to 91 s to load a match, and weaker ones exist.
#[test]
fn a_load_of_four_minutes_still_starts_the_match() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    pair.run(240 * SECOND, |_, _| Ok(()))?;
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    play(&mut pair, &mut ledgers, 10 * SECOND)?;
    assert_goes_on(&mut pair, &mut ledgers)
}

#[test]
fn a_side_that_vanishes_while_it_loads_is_missed() -> TestResult {
    for side in 0..2 {
        let mut pair = pair(Weather::ROUGH)?;
        pair.run(3 * SECOND, |_, _| Ok(()))?;
        assert!(pair.sides.iter().all(|side| offered(side).is_some()));
        pair.asleep[side] = true;
        pair.run(LOADING_SILENCE.saturating_sub(SECOND), |_, _| Ok(()))?;
        assert_eq!(end(&pair.sides[1 - side]), None);
        pair.run(2 * SECOND, |_, _| Ok(()))?;
        assert_eq!(end(&pair.sides[1 - side]), Some(&EndReason::TimedOut));
    }
    Ok(())
}

/// A computer without a graphics card stood still for 52 s over the first picture.
#[test]
fn a_side_that_stands_still_while_it_loads_is_waited_for() -> TestResult {
    for side in 0..2 {
        let mut pair = pair(Weather::ROUGH)?;
        let mut ledgers = <[Ledger; 2]>::default();
        pair.run(3 * SECOND, |_, _| Ok(()))?;
        assert!(pair.sides.iter().all(|side| offered(side).is_some()));
        pair.asleep[side] = true;
        play(&mut pair, &mut ledgers, 60 * SECOND)?;
        let waiting = pair.sides[1 - side].next_tick();
        assert_eq!(waiting, Step::Wait(Wait::Loading));
        pair.asleep[side] = false;
        play(&mut pair, &mut ledgers, 10 * SECOND)?;
        assert_goes_on(&mut pair, &mut ledgers)?;
    }
    Ok(())
}

#[test]
fn a_pause_stops_both_and_its_time_is_limited() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    pair.sides[0].set_paused(true)?;
    play(&mut pair, &mut ledgers, SECOND)?;
    let stopped = ledgers.each_ref().map(|ledger| ledger.ticks);
    play(&mut pair, &mut ledgers, 60 * SECOND)?;
    assert_eq!(ledgers.each_ref().map(|ledger| ledger.ticks), stopped);
    let (by_us, by_peer) = (false, true);
    let paused = Step::Wait(Wait::Paused { by_us, by_peer });
    assert_eq!(pair.sides[1].next_tick(), paused);

    pair.sides[0].set_paused(false)?;
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    assert!(ledgers[1].ticks > stopped[1] + 90);

    // A pause nobody ends ends by itself.
    pair.sides[0].set_paused(true)?;
    let resumed = ledgers[1].ticks;
    play(&mut pair, &mut ledgers, PAUSE_ALLOWANCE)?;
    assert!(ledgers[1].ticks > resumed + 1_000);
    assert_eq!(pair.sides[0].set_paused(true), Err(CallError::CannotPause));
    assert_eq!(pair.sides.each_ref().map(end), [None, None]);
    Ok(())
}

/// A match that has not begun is not interrupted, so the time that is told of a pause must run.
#[test]
fn a_pause_counts_while_the_other_side_loads_in_silence() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    pair.run(3 * SECOND, |_, _| Ok(()))?;
    pair.asleep[1] = true;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, SECOND)?;
    pair.sides[0].set_paused(true)?;
    play(&mut pair, &mut ledgers, 20 * SECOND)?;
    assert_eq!(pair.sides[0].outage_left(), None);
    let left = pair.sides[0].pause_left().ok_or("a match")?;
    assert!(left.abs_diff(PAUSE_ALLOWANCE) >= 19 * SECOND, "{left:?}");
    Ok(())
}

#[test]
fn the_other_side_hears_that_a_player_left() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, 5 * SECOND)?;
    // The guest leaves right after a tick of its own, which the host has not reached.
    let last = ledgers[1].ticks;
    pair.sides[1].leave();
    play(&mut pair, &mut ledgers, SECOND)?;
    assert!(ledgers[0].ticks >= last, "{} of {last}", ledgers[0].ticks);
    let ends = [Some(&EndReason::PeerLeft), Some(&EndReason::Left)];
    assert_eq!(pair.sides.each_ref().map(end), ends);
    assert_eq!(
        pair.sides[0].submit(walk(0, 1)),
        Err(SubmitError::NotPlaying)
    );
    Ok(())
}

#[test]
fn two_sides_that_both_ended_fall_silent() -> TestResult {
    let mut pair = pair(Weather::ROUGH)?;
    let differ = |pair: &mut Pair| {
        pair.run(5 * SECOND, |side, session| {
            if offered(session).is_some() {
                session.begin(side as u64)?;
            }
            Ok(())
        })
    };
    differ(&mut pair)?;
    for side in &pair.sides {
        assert!(matches!(end(side), Some(EndReason::Desync(_))), "{side:?}");
    }
    let sent = pair.network.sent;
    differ(&mut pair)?;
    assert_eq!(pair.network.sent, sent);
    Ok(())
}

#[test]
fn either_side_may_leave_while_the_match_loads_and_the_other_hears_it() -> TestResult {
    for side in 0..2 {
        let mut pair = pair(Weather::ROUGH)?;
        pair.run(3 * SECOND, |_, _| Ok(()))?;
        assert!(offered(&pair.sides[1 - side]).is_some());
        pair.sides[side].leave();
        pair.run(SECOND, |_, _| Ok(()))?;
        assert_eq!(end(&pair.sides[1 - side]), Some(&EndReason::PeerLeft));
    }
    Ok(())
}

/// What belongs to another stage of the match does not pass for the truth: a match that runs was built by
/// both, and one that has not begun has no winner.
#[test]
fn a_word_out_of_its_time_is_no_more_than_leaving() -> TestResult {
    for side in 0..2 {
        let mut running = pair(Weather::ROUGH)?;
        let mut ledgers = <[Ledger; 2]>::default();
        play(&mut running, &mut ledgers, 5 * SECOND)?;
        running.sides[side].decline();
        play(&mut running, &mut ledgers, 2 * SECOND)?;
        assert_eq!(end(&running.sides[1 - side]), Some(&EndReason::PeerLeft));

        let mut loading = pair(Weather::ROUGH)?;
        loading.run(3 * SECOND, |_, _| Ok(()))?;
        assert!(offered(&loading.sides[1 - side]).is_some());
        loading.sides[side].set_outcome(Outcome::Won {
            winner: Side::Own,
            by: WonBy::Destruction,
        });
        loading.sides[side].leave();
        loading.run(SECOND, |_, _| Ok(()))?;
        assert_eq!(end(&loading.sides[1 - side]), Some(&EndReason::PeerLeft));
    }
    Ok(())
}

#[test]
fn a_match_that_cannot_be_built_is_declined() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    pair.run(SECOND, |side, session| {
        if side == 1 && offered(session).is_some() {
            session.decline();
        }
        Ok(())
    })?;
    let ends = [
        Some(&EndReason::PeerUnplayable),
        Some(&EndReason::Unplayable),
    ];
    assert_eq!(pair.sides.each_ref().map(end), ends);
    Ok(())
}

#[test]
fn a_guest_that_does_not_fit_is_told_why_and_the_host_keeps_waiting() -> TestResult {
    let mut other_build = guest_config("b")?;
    other_build.identity.build = label("older")?;
    let mut other_rules = guest_config("b")?;
    other_rules.identity.rules = RulesDigest(99);
    let cases: [(GuestConfig, Refusal); 3] = [
        (other_build, Refusal::Build(identity()?.build)),
        (other_rules, Refusal::Rules),
        (guest_config("unknown")?, Refusal::Loadout),
    ];
    for (guest, refusal) in cases {
        let mut pair = Pair::new(host_config(["a", "b"], 5)?, guest, Weather::ROUGH)?;
        pair.run(3 * SECOND, |_, _| Ok(()))?;
        assert_eq!(pair.sides[0].phase(), Phase::Waiting);
        let turned_away = LastGuest::TurnedAway(refusal.clone());
        assert_eq!(pair.sides[0].last_guest(), Some(&turned_away));
        assert_eq!(end(&pair.sides[1]), Some(&EndReason::Refused(refusal)));
    }
    Ok(())
}

#[test]
fn two_versions_of_the_protocol_tell_each_other_apart() -> TestResult {
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1)?;
    let mut guest = Lockstep::join(guest_config("b")?, 2);
    let mut hello = guest.outgoing().ok_or("a guest asks at once")?;
    // The version follows the two bytes that name the game.
    hello[2] ^= 0x40;
    host.receive(machine(1), &hello);
    let mut answer = host.outgoing().ok_or("the host answers any version")?;
    assert_eq!(host.phase(), Phase::Waiting);
    let refusal = Refusal::Build(identity()?.build);
    let turned_away = LastGuest::TurnedAway(refusal);
    assert_eq!(
        host.last_guest(),
        Some(&turned_away),
        "the host reads it too"
    );
    guest.receive(machine(0), &answer);
    assert_eq!(guest.phase(), Phase::Joining, "our own version is no news");
    answer[2] ^= 0x40;
    guest.receive(machine(0), &answer);
    let theirs = PROTOCOL_VERSION ^ 0x40;
    assert_eq!(end(&guest), Some(&EndReason::Version(theirs)));
    Ok(())
}

/// Version 7 did not know how to tell the end of a match. Its first bytes are written out here, since
/// they must never change.
#[test]
fn version_seven_and_this_one_read_each_others_version() -> TestResult {
    assert_eq!(PROTOCOL_VERSION, 8);
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1)?;
    // This version cannot read the rest of the hello and need not.
    host.receive(machine(1), &[b'S', b'L', 7, 0, 1, 99, 99]);
    assert_eq!(host.outgoing().as_deref(), Some(&b"SL\x08\x00\x02"[..]));
    assert!(matches!(host.last_guest(), Some(LastGuest::TurnedAway(_))));
    let mut guest = Lockstep::join(guest_config("b")?, 2);
    guest.receive(machine(0), b"SL\x07\x00\x02");
    assert_eq!(end(&guest), Some(&EndReason::Version(7)));
    Ok(())
}

/// One flipped bit in the version of a host's answer does not make it another version's.
#[test]
fn a_damaged_answer_does_not_end_a_guests_question() -> TestResult {
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1)?;
    let mut guest = Lockstep::join(guest_config("b")?, 2);
    host.receive(machine(1), &guest.outgoing().ok_or("a hello")?);
    let mut answer = host.outgoing().ok_or("a pass")?;
    answer[3] ^= 0x40;
    guest.receive(machine(0), &answer);
    assert_eq!(guest.phase(), Phase::Joining);
    assert_eq!(guest.dropped(), 1);
    Ok(())
}

#[test]
fn calls_out_of_turn_are_refused() -> TestResult {
    let mut shared = host_config(["a", "b"], 5)?;
    shared.guest_slot = shared.seat.slot;
    assert!(matches!(
        Lockstep::host(shared, 1),
        Err(CallError::SharedSlot(_))
    ));
    let mut pair = pair(Weather::CLEAR)?;
    assert_eq!(pair.sides[0].begin(0), Err(CallError::NothingToBegin));
    assert_eq!(pair.sides[0].next_tick(), Step::Wait(Wait::NoMatch));
    let mut ledgers = <[Ledger; 2]>::default();
    play(&mut pair, &mut ledgers, SECOND)?;
    assert_eq!(pair.sides[0].begin(0), Err(CallError::NothingToBegin));
    assert_eq!(
        pair.sides[0].finish_tick(0),
        Err(CallError::NothingToFinish)
    );
    let foreign = Err(SubmitError::NotLocal(PlayerId(1)));
    assert_eq!(pair.sides[0].submit(walk(1, 1)), foreign);
    Ok(())
}

#[test]
fn a_guest_without_a_host_gives_up() -> TestResult {
    let mut pair = pair(Weather::CLEAR)?;
    pair.network.weather.cut = true;
    pair.run(16 * SECOND, |_, _| Ok(()))?;
    assert_eq!(end(&pair.sides[1]), Some(&EndReason::NoAnswer));
    assert_eq!(pair.sides[0].phase(), Phase::Waiting);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A stranger, or a broken router: bytes without the session's token change nothing. Some begin
    /// like a datagram of the game. Those come only once the match is agreed: before that, another
    /// version's header ends a guest's session, which `two_versions_...` holds.
    #[test]
    fn bytes_from_a_stranger_change_nothing(
        noise in proptest::collection::vec(
            (any::<bool>(), proptest::collection::vec(any::<u8>(), 0..1_300)).prop_map(
                |(is_like_ours, bytes)| if is_like_ours { [&b"SL"[..], &bytes].concat() } else { bytes },
            ),
            1..40,
        ),
    ) {
        let mut pair = pair(Weather::CLEAR).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut ledgers = <[Ledger; 2]>::default();
        let foreign = || noise.iter().filter(|datagram| !datagram.starts_with(b"SL"));
        for datagram in foreign() {
            pair.sides[0].receive(machine(7), datagram);
            pair.sides[1].receive(machine(7), datagram);
        }
        play(&mut pair, &mut ledgers, SECOND).map_err(|e| TestCaseError::fail(e.to_string()))?;
        for datagram in &noise {
            pair.sides[0].receive(machine(7), datagram);
            pair.sides[1].receive(machine(7), datagram);
        }
        play(&mut pair, &mut ledgers, SECOND).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert!(ledgers[0].ticks > 40);
        prop_assert_eq!(pair.sides.each_ref().map(end), [None, None]);
        prop_assert_eq!(pair.sides[0].dropped(), (foreign().count() + noise.len()) as u64);
    }
}
