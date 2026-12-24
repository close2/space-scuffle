//! Plays many headless matches between the computer opponents and fails when any tick reports an
//! error, which would stop a match a person plays.
//!
//! # Responsibility
//! The check to run by hand before a change of the simulation is pushed:
//! `cargo run --release -p opponent --example soak -- [seeds] [tick limit] [map ...]`. Every pairing
//! of start loadouts plays `seeds` matches (3) of at most `tick limit` ticks (15,000, ten minutes)
//! on each named map, or on every shipped map. Four matches run at a time.
//!
//! Both sides also fumble: now and then a player stops some of their units at once, workers in the
//! middle of their trip among them, as people do and the opponents alone never would. The next
//! orders come from the opponents.
//!
//! It prints one line per failed match with the words that repeat it alone, then how many matches
//! ran, how many units were set on legal ground or left standing without any
//! (`RouteOutcomeKind::Relocated` and `Stranded`) and how many task orders were given up because
//! the unit could not get to its task (`TaskEventKind::Unreachable`), and exits with an error if
//! any match failed.
//!
//! # How it fits
//! Uses the integration tests' `support/arena.rs`, so it plays the matches they judge, on the
//! shipped files at their runtime paths.
//!
//! # Invariants
//! - A match is a function of its map, loadouts and seed: the fumbles are drawn from the seed.

#[path = "../tests/support/arena.rs"]
mod arena;

use arena::{assets_root, loadouts, map_named, AnyError, Arena};
use sim_core::economy::TaskEventKind;
use sim_core::movement::RouteOutcomeKind;
use sim_types::{EntityId, PlayerCommand, PlayerId, UnitOrder};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Matches played at once: the server is shared.
const PARALLEL: usize = 4;

/// A player fumbles on one tick in this many, on average.
const FUMBLE_PERIOD: u64 = 400;

/// One match to play.
struct Match {
    map: String,
    loadouts: [String; 2],
    seed: u64,
}

/// What a match without an error counted.
#[derive(Default)]
struct Tally {
    ticks: u32,
    relocated: usize,
    stranded: usize,
    /// Task orders given up because the unit could not get to where the task is.
    unreachable: usize,
}

fn main() -> Result<(), AnyError> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let number = |index: usize, default: u32| -> Result<u32, AnyError> {
        Ok(words.get(index).map_or(Ok(default), |word| word.parse())?)
    };
    let (seeds, limit) = (number(0, 3)?, number(1, 15_000)?);
    let maps = match words.get(2..) {
        Some(named) if !named.is_empty() => named.to_vec(),
        _ => shipped_maps()?,
    };
    let sides = loadouts()?;
    let mut matches = Vec::new();
    for map in &maps {
        for seed in 1..=u64::from(seeds) {
            for first in &sides {
                for second in &sides {
                    matches.push(Match {
                        map: map.clone(),
                        loadouts: [first.clone(), second.clone()],
                        seed,
                    });
                }
            }
        }
    }
    let next = AtomicUsize::new(0);
    let results = Mutex::new((Tally::default(), 0_usize));
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL {
            scope.spawn(|| {
                while let Some(game) = matches.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let played = play(game, limit);
                    let Ok(mut results) = results.lock() else {
                        return;
                    };
                    match played {
                        Ok(tally) => {
                            results.0.ticks += tally.ticks;
                            results.0.relocated += tally.relocated;
                            results.0.stranded += tally.stranded;
                            results.0.unreachable += tally.unreachable;
                        }
                        Err(error) => {
                            results.1 += 1;
                            let [first, second] = &game.loadouts;
                            println!(
                                "FAILED {} {first} {second} seed {}: {error}",
                                game.map, game.seed
                            );
                        }
                    }
                }
            });
        }
    });
    let (tally, failed) = results.into_inner()?;
    println!(
        "{} matches on {maps:?}, {} ticks in those without an error; {} units set on legal ground, \
         {} left without any, {} tasks given up as out of reach",
        matches.len(),
        tally.ticks,
        tally.relocated,
        tally.stranded,
        tally.unreachable
    );
    if failed > 0 {
        return Err(format!("{failed} matches stopped with a simulation error").into());
    }
    Ok(())
}

/// The stems of every shipped map, sorted.
fn shipped_maps() -> Result<Vec<String>, AnyError> {
    let mut stems = Vec::new();
    for entry in std::fs::read_dir(assets_root().join("maps"))? {
        let name = entry?.file_name();
        if let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".scmap.ron")) {
            stems.push(stem.to_owned());
        }
    }
    stems.sort_unstable();
    Ok(stems)
}

/// Plays one match to its end or `limit` ticks.
fn play(game: &Match, limit: u32) -> Result<Tally, AnyError> {
    let [first, second] = &game.loadouts;
    let mut arena = Arena::on(&map_named(&game.map)?, [first, second], &[0, 1], game.seed)?;
    let mut tally = Tally::default();
    // Knuth's MMIX generator: the draws only have to be scattered and repeatable.
    let mut state = game.seed;
    let mut draw = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    while !arena.is_over() && arena.world.current_tick < limit {
        arena.decide();
        for player in [PlayerId(0), PlayerId(1)] {
            if draw(FUMBLE_PERIOD) == 0 {
                let keep = 1 + draw(4);
                let stopped = fumbled(&arena, player, |id| u64::from(id.0) % keep == 0);
                arena.add([stopped]);
            }
        }
        arena.step()?;
        for outcome in arena.world.route_outcomes() {
            match outcome.kind {
                RouteOutcomeKind::Relocated { .. } => tally.relocated += 1,
                RouteOutcomeKind::Stranded => tally.stranded += 1,
                _ => {}
            }
        }
        for event in arena.world.task_events() {
            if matches!(event.kind, TaskEventKind::Unreachable(_)) {
                tally.unreachable += 1;
            }
        }
    }
    tally.ticks = arena.world.current_tick;
    Ok(tally)
}

/// The order that stops every unit of `player` that `picked` names.
fn fumbled(arena: &Arena, player: PlayerId, picked: impl Fn(EntityId) -> bool) -> PlayerCommand {
    let units = arena.world.entities.values();
    PlayerCommand {
        player_id: player,
        entities: units
            .filter(|e| e.owner == player && !e.is_immobile && !e.is_hidden() && picked(e.id))
            .map(|e| e.id)
            .collect(),
        order: UnitOrder::Stop,
        queue: false,
    }
}
