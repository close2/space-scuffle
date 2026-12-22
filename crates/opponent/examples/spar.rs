//! Plays one headless match between scripts and reports its course and the opponents' cost.
//!
//! # Responsibility
//! The tool for writing and judging scripts: `cargo run --release -p opponent --example spar --
//! <loadout> <loadout|idle> [seed] [tick limit] [report period]`. With `idle` as the second word the
//! other side has the first side's loadout and gives no orders. Words after
//! those: `map=<stem>` plays on that shipped map instead of the skirmish scenario's, `swap` puts the
//! two slots in each other's places on it, `rush` sends slot 0's starting workers at slot 1 instead
//! of playing it, and `<level>:<level>` sets the strength of slot 0 and
//! slot 1 (`hard:hard` when left out).
//!
//! # How it fits
//! Uses the integration tests' `support/arena.rs`, so it plays exactly the matches they judge.

#[path = "../tests/support/arena.rs"]
mod arena;
#[path = "../tests/support/raid.rs"]
mod raid;

use arena::{map_named, shipped_map, with_starts_swapped, AnyError, Arena};
use sim_types::PlayerId;
use std::time::Duration;

#[expect(
    clippy::disallowed_methods,
    reason = "a timing report; the clock reaches no decision"
)]
fn main() -> Result<(), AnyError> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [first, second, rest @ ..] = words.as_slice() else {
        return Err(
            "usage: spar <loadout> <loadout|idle> [seed] [tick limit] [period] [map=<stem>] [swap] [level:level]".into(),
        );
    };
    let number = |index: usize, default: u32| -> Result<u32, AnyError> {
        Ok(rest.get(index).map_or(Ok(default), |word| word.parse())?)
    };
    let (seed, limit, period) = (number(0, 1)?, number(1, 60_000)?, number(2, 2_500)?);
    let (mut map, mut levels, mut swap) = (shipped_map()?, ["hard", "hard"], false);
    let mut rush = false;
    for word in rest.iter().skip(3) {
        if let Some(stem) = word.strip_prefix("map=") {
            map = map_named(stem)?;
        } else if let Some((one, two)) = word.split_once(':') {
            levels = [one, two];
        } else if word == "swap" {
            swap = true;
        } else if word == "rush" {
            rush = true;
        } else {
            return Err(format!("unknown word {word:?}").into());
        }
    }
    if swap {
        map = with_starts_swapped(map);
    }
    let mut arena = if rush {
        let mut arena = Arena::at_levels(&map, [first, second], &[1], levels, u64::from(seed))?;
        let guest = raid::worker_rush(&arena.world, PlayerId(0), PlayerId(1))?;
        arena.guests.push(guest);
        arena
    } else if second == "idle" {
        Arena::at_levels(&map, [first, first], &[0], levels, u64::from(seed))?
    } else {
        Arena::at_levels(&map, [first, second], &[0, 1], levels, u64::from(seed))?
    };
    let (mut thinking, mut stepping) = (Duration::ZERO, Duration::ZERO);
    let (mut worst, mut worst_step) = (Duration::ZERO, Duration::ZERO);
    while !arena.is_over() && arena.world.current_tick < limit {
        let start = std::time::Instant::now();
        arena.decide();
        let decided = start.elapsed();
        arena.step()?;
        let stepped = start.elapsed().saturating_sub(decided);
        stepping += stepped;
        worst_step = worst_step.max(stepped);
        thinking += decided;
        worst = worst.max(decided);
        if arena.world.current_tick.is_multiple_of(period) {
            println!("tick {}", arena.world.current_tick);
            for (player, opponent) in arena.opponents.iter().map(|o| (o.player(), o)) {
                println!(
                    "  {player:?} waves {} {}",
                    opponent.waves(),
                    arena.census(player)
                );
            }
        }
    }
    let ticks = arena.world.current_tick.max(1);
    println!(
        "result {:?} at tick {ticks}",
        arena.world.match_state.result
    );
    for player in [PlayerId(0), PlayerId(1)] {
        println!("  {player:?} {}", arena.census(player));
    }
    println!(
        "decide: mean {:?} a tick, worst {worst:?}; step: mean {:?}, worst {worst_step:?}; commands {}; refused {}",
        thinking / ticks,
        stepping / ticks,
        arena.commands,
        arena.refusals.len()
    );
    for refusal in arena.refusals.iter().take(12) {
        println!("  {refusal}");
    }
    Ok(())
}
