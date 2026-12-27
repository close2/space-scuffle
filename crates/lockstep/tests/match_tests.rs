//! Two real worlds, each on its own side of a bad network, stay equal, or say where they parted.
//!
//! # Responsibility
//! The proof of the crate (plan `2026-12-22-lockstep-multiplayer` §5): scripted players command
//! both sides through their sessions on the shipped map and rules.
//!
//! # How it fits
//! `support/world.rs` is the client's part and `support/network.rs` the network's.
//! `crates/gate/suites.ron` classes this target as slow.

#[path = "support/network.rs"]
mod network;
#[path = "support/world.rs"]
mod world;

use lockstep::{EndReason, Phase, Slug, Turn};
use network::{guest_config, host_config, Pair, TestResult, Weather};
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerCommand, PlayerId, Tick, TickBundle, UnitOrder};
use std::time::Duration;
use world::{drop_lost, frame, Player, Shipped};

const MAP: &str = "showcase_canyon";
const LOADOUTS: [&str; 2] = ["standard_automaton", "standard_swarm"];

fn start(shipped: &Shipped, weather: Weather, seed: u64) -> Result<Pair, network::AnyError> {
    let mut host = host_config(LOADOUTS, seed)?;
    host.map = Slug::new(MAP)?;
    host.map_digest = shipped.digest(&format!("maps/{MAP}.scmap.ron"))?;
    Pair::new(host, guest_config(LOADOUTS[1])?, weather)
}

/// Plays `duration`; `meddle` may change a world before its frame.
fn play(
    shipped: &Shipped,
    pair: &mut Pair,
    players: &mut [Option<Box<Player>>; 2],
    duration: Duration,
    mut meddle: impl FnMut(usize, &mut SimWorld),
) -> TestResult {
    pair.run(duration, |side, session| {
        if let Some(player) = &mut players[side] {
            meddle(side, &mut player.world);
        }
        frame(shipped, &mut players[side], u8::from(side == 1), session)
    })
}

#[test]
fn two_worlds_stay_equal_over_a_poor_network_and_an_outage() -> TestResult {
    let shipped = Shipped::load(MAP)?;
    let mut pair = start(&shipped, Weather::ROUGH, 41)?;
    let mut players = [None, None];
    let mut run = |pair: &mut Pair, seconds| {
        let duration = Duration::from_secs(seconds);
        play(&shipped, pair, &mut players, duration, |_, _| {})
    };
    run(&mut pair, 60)?;
    pair.network.weather.cut = true;
    run(&mut pair, 5)?;
    pair.network.weather.cut = false;
    run(&mut pair, 90)?;
    for side in &pair.sides {
        assert!(matches!(side.phase(), Phase::Playing(_)), "{side:?}");
    }
    let [Some(host), Some(guest)] = players else {
        return Err("both worlds were built".into());
    };
    let common = host.checksums.len().min(guest.checksums.len());
    // 150 seconds of 25 ticks, less what the start and the countdown after the outage cost.
    assert!(common > 3_500, "{common} ticks");
    assert_eq!(host.checksums[..common], guest.checksums[..common]);
    assert!(host.commands > 50, "{} commands", host.commands);
    Ok(())
}

#[test]
fn a_forced_desync_is_reported_by_both_sides_at_its_tick() -> TestResult {
    const MEDDLED: u32 = 400;
    let shipped = Shipped::load(MAP)?;
    for meddler in 0..2 {
        let mut pair = start(&shipped, Weather::ROUGH, 42)?;
        let mut players = [None, None];
        let duration = Duration::from_secs(30);
        let mut done = false;
        play(
            &shipped,
            &mut pair,
            &mut players,
            duration,
            |side, world| {
                // One mineral more in the bank of one of the two worlds: no order shows it for long.
                if side == meddler && !done && world.current_tick >= MEDDLED {
                    world.player_resources[sim_types::PlayerSlot::ALL[0]].minerals += 1;
                    done = true;
                }
            },
        )?;
        let [Some(host), Some(guest)] = &players else {
            return Err("both worlds were built".into());
        };
        let parted = (0..)
            .zip(host.checksums.iter().zip(&guest.checksums))
            .find(|(_, (ours, theirs))| ours != theirs);
        let (tick, (&hosts, &guests)) = parted.ok_or("the worlds differ")?;
        assert!((MEDDLED + 1..MEDDLED + 10).contains(&tick), "{tick}");
        for (side, ours, theirs) in [(0, hosts, guests), (1, guests, hosts)] {
            let Phase::Ended(EndReason::Desync(found)) = pair.sides[side].phase() else {
                return Err(format!("side {side}: {:?}", pair.sides[side].phase()).into());
            };
            assert_eq!(
                (found.tick, found.ours, found.theirs),
                (Tick(tick), ours, theirs)
            );
        }
        // Neither side ran on for longer than the way of a checksum.
        assert!(host.checksums.len().max(guest.checksums.len()) < tick as usize + 40);
    }
    Ok(())
}

#[test]
fn different_starting_worlds_are_noticed_before_the_first_tick() -> TestResult {
    let shipped = Shipped::load(MAP)?;
    let mut pair = start(&shipped, Weather::CLEAR, 43)?;
    pair.run(Duration::from_secs(2), |side, session| {
        if let Some(mut setup) = network::offered(session) {
            // The guest builds another match than the agreed one.
            setup.seed += u64::from(side == 1);
            session.begin(shipped.world(&setup)?.last_checksum())?;
        }
        Ok(())
    })?;
    for side in &pair.sides {
        let Phase::Ended(EndReason::Desync(found)) = side.phase() else {
            return Err(format!("{:?}", side.phase()).into());
        };
        assert_eq!(found.tick, Tick::ZERO);
    }
    Ok(())
}

/// A surrender names no unit, so it must pass the dropping of lost recipients as it is.
#[test]
fn a_surrender_ends_the_match_on_both_machines() -> TestResult {
    let shipped = Shipped::load(MAP)?;
    let mut pair = start(&shipped, Weather::ROUGH, 43)?;
    let mut players = [None, None];
    let few = Duration::from_secs(5);
    play(&shipped, &mut pair, &mut players, few, |_, _| {})?;
    pair.sides[1].submit(PlayerCommand {
        player_id: PlayerId(1),
        entities: Vec::new(),
        order: UnitOrder::Surrender,
        queue: false,
    })?;
    play(&shipped, &mut pair, &mut players, few, |_, _| {})?;
    let [Some(host), Some(guest)] = players else {
        return Err("both worlds were built".into());
    };
    for player in [&host, &guest] {
        assert!(player.world.match_state.is_defeated(PlayerId(1)));
        assert!(!player.world.match_state.is_defeated(PlayerId(0)));
    }
    let common = host.checksums.len().min(guest.checksums.len());
    assert_eq!(host.checksums[..common], guest.checksums[..common]);
    Ok(())
}

#[test]
fn an_order_outlives_the_units_that_die_on_its_way() -> TestResult {
    let shipped = Shipped::load(MAP)?;
    let mut pair = start(&shipped, Weather::CLEAR, 44)?;
    pair.run(Duration::from_millis(500), |_, _| Ok(()))?;
    let setup = network::offered(&pair.sides[0]).ok_or("the match is agreed")?;
    let mut world = shipped.world(&setup)?;
    let own = world
        .entities
        .values()
        .filter(|entity| entity.owner == PlayerId(0) && !entity.is_immobile && entity.is_alive());
    let mut entities: Vec<EntityId> = own.map(|entity| entity.id).collect();
    let target = world.entities[&entities[0]].position;
    let survivors = entities.len();
    // One that is gone by the time of the tick.
    entities.insert(1, EntityId(9_999));
    let bundle = TickBundle {
        tick: Tick(0),
        commands: vec![PlayerCommand {
            player_id: PlayerId(0),
            entities,
            order: UnitOrder::Move { target },
            queue: false,
        }],
        state_checksum: None,
    };
    let mut refusing = shipped.world(&setup)?;
    refusing.step(&bundle);
    assert!(refusing.movement_outcomes()[0].result.is_err());

    let mut turn = Turn {
        bundle,
        local: 0..1,
    };
    drop_lost(&mut turn, &world);
    world.step(&turn.bundle);
    let receipt = world.movement_outcomes()[0].result.clone()?;
    assert_eq!(receipt.recipient_count, survivors);
    Ok(())
}
