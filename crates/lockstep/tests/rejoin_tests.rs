//! A player whose game was closed in the middle of a match comes back into it.
//!
//! # Responsibility
//! One side of two real worlds is thrown away at a random moment, rebuilt from the other side's
//! record of the match, and plays on to equal checksums. How the record and the handover travel is
//! not part of it: the test hands them over itself.
//!
//! # How it fits
//! `support/world.rs` is the client's part and `support/network.rs` the network's, which goes on
//! delivering what the closed game had sent. `crates/gate/suites.ron` classes this target as slow.

#[path = "support/network.rs"]
mod network;
#[path = "support/world.rs"]
mod world;

use lockstep::{Lockstep, Phase, RejoinError, Slug};
use network::{guest_config, host_config, AnyError, Pair, TestResult, Weather};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_types::{EntityId, PlayerCommand, PlayerId, Tick, UnitOrder};
use std::time::Duration;
use world::{frame, Player, Shipped};

const MAP: &str = "showcase_canyon";
const LOADOUTS: [&str; 2] = ["standard_automaton", "standard_swarm"];

/// Two clients in a match over a poor network.
struct Match {
    shipped: Shipped,
    pair: Pair,
    players: [Option<Box<Player>>; 2],
    seed: u64,
}

impl Match {
    fn new(seed: u64) -> Result<Self, AnyError> {
        let shipped = Shipped::load(MAP)?;
        let mut host = host_config(LOADOUTS, seed)?;
        host.map = Slug::new(MAP)?;
        host.map_digest = shipped.digest(&format!("maps/{MAP}.scmap.ron"))?;
        Ok(Self {
            shipped,
            pair: Pair::new(host, guest_config(LOADOUTS[1])?, Weather::ROUGH)?,
            players: [None, None],
            seed,
        })
    }

    fn run(&mut self, milliseconds: u64) -> TestResult {
        let (shipped, players) = (&self.shipped, &mut self.players);
        self.pair
            .run(Duration::from_millis(milliseconds), |side, session| {
                frame(shipped, &mut players[side], u8::from(side == 1), session)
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

    /// The session of a restarted game on `side`.
    fn restarted(&self, side: usize, token: u64) -> Result<Lockstep, AnyError> {
        Ok(if side == 0 {
            Lockstep::host(host_config(LOADOUTS, self.seed)?, token)?
        } else {
            Lockstep::join(guest_config(LOADOUTS[1])?, token)
        })
    }
}

/// Orders to a crowd that is not there: a turn of several datagrams, which may arrive in part.
fn order_crowds(session: &mut Lockstep, side: usize) -> TestResult {
    for _ in 0..8 {
        session.submit(PlayerCommand {
            player_id: PlayerId(u8::from(side == 1)),
            entities: (0..240).map(|unit| EntityId(900_000 + unit)).collect(),
            order: UnitOrder::Stop,
            queue: false,
        })?;
    }
    Ok(())
}

/// Commands of the player of `side` among the ticks from `tick` on.
fn commands_since(player: &Player, side: usize, tick: usize) -> usize {
    let commands = player.record[tick..].iter().flat_map(|run| &run.commands);
    commands
        .filter(|command| command.player_id.0 == u8::from(side == 1))
        .count()
}

#[test]
fn a_side_rebuilt_from_the_others_record_plays_on() -> TestResult {
    let mut ran_on = 0;
    for (seed, first) in [(51, 1), (52, 0), (53, 1)] {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut game = Match::new(seed)?;
        // Each side once: the second time the record is that of the side that was rebuilt.
        for (round, lost) in [(0, first), (1, 1 - first)] {
            let stayed = 1 - lost;
            game.run(rng.gen_range::<u64, _>(3_000..20_000))?;
            order_crowds(&mut game.pair.sides[lost], lost)?;
            game.run(rng.gen_range::<u64, _>(30..300))?;
            game.pair.asleep[lost] = true;
            game.players[lost] = None;
            // What was sent before still arrives in this time, or only later.
            game.run(rng.gen_range::<u64, _>(0..200))?;

            let tokens = [10 + round, 20 + round];
            let handover = game.pair.sides[stayed].readmit(tokens[stayed], tokens[lost])?;
            let tick = handover.tick().0 as usize;
            // Meanwhile the partner goes on with the turns it has.
            game.run(1_000)?;
            let partner = game.player(stayed)?;
            ran_on += partner.record.len() - tick;
            let slot = u8::from(lost == 1);
            let record = &partner.record[..tick];
            let back = Player::rebuilt(&game.shipped, handover.setup(), slot, record)?;
            let mut session = game.restarted(lost, tokens[lost])?;
            session.rejoin(
                handover,
                tokens[stayed],
                Tick(back.world.current_tick),
                back.world.last_checksum(),
            )?;
            game.pair.sides[lost] = session;
            game.players[lost] = Some(Box::new(back));
            game.pair.asleep[lost] = false;

            game.run(24_000)?;
            let common = game.common()?;
            assert!(common >= tick + 500, "seed {seed}: {tick} to {common}");
            for side in 0..2 {
                let commands = commands_since(game.player(stayed)?, side, tick + 30);
                assert!(commands > 0, "seed {seed}: side {side} gave no command");
            }
        }
    }
    assert!(ran_on > 0, "no turn was under way in any of the crashes");
    Ok(())
}

#[test]
fn a_record_that_does_not_lead_to_the_partners_world_is_refused() -> TestResult {
    let mut game = Match::new(55)?;
    let refused = game.pair.sides[0].readmit(10, 20).map(|_| ());
    assert_eq!(refused, Err(RejoinError::NoMatch));
    game.run(8_000)?;
    let handover = game.pair.sides[0].readmit(10, 20)?;
    let tick = handover.tick();
    let record = &game.player(0)?.record[..tick.0 as usize];

    let shortened = &record[..record.len() - 1];
    let mut wrong = record.to_vec();
    let order = wrong.iter_mut().find(|run| !run.commands.is_empty());
    order.ok_or("somebody gave an order")?.commands.clear();
    let mut session = game.restarted(1, 20)?;
    let mut rejoin = |record| -> Result<Result<(), RejoinError>, AnyError> {
        let world = Player::rebuilt(&game.shipped, handover.setup(), 1, record)?.world;
        let (tick, checksum) = (Tick(world.current_tick), world.last_checksum());
        Ok(session.rejoin(handover.clone(), 10, tick, checksum))
    };
    let expected = Err(RejoinError::WrongTick {
        rebuilt: Tick(tick.0 - 1),
        partner: tick,
    });
    assert_eq!(rejoin(shortened)?, expected);
    assert!(matches!(
        rejoin(&wrong)?,
        Err(RejoinError::WrongWorld { .. })
    ));
    // A refusal leaves the session as it was, so the right record is still taken, once.
    assert_eq!(rejoin(record)?, Ok(()));
    assert_eq!(rejoin(record)?, Err(RejoinError::NotOpen));
    Ok(())
}
