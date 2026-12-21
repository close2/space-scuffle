//! Plays one headless match between scripts and reports its course and the opponents' cost.
//!
//! # Responsibility
//! The tool for writing and judging scripts: `cargo run --release -p opponent --example spar --
//! <loadout> <loadout|idle> [seed] [tick limit] [report period]`. With `idle` as the second word the
//! other side has the first side's loadout and gives no orders. Words after
//! those: `fields` adds a free resource field for each side to the map, and `<level>:<level>` sets the
//! strength of slot 0 and slot 1 (`hard:hard` when left out).
//!
//! # How it fits
//! Uses the integration tests' `support/arena.rs`, so it plays exactly the matches they judge.

#[path = "../tests/support/arena.rs"]
mod arena;

use arena::{map_with_free_fields, shipped_map, AnyError, Arena};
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
            "usage: spar <loadout> <loadout|idle> [seed] [tick limit] [period] [fields] [level:level]".into(),
        );
    };
    let number = |index: usize, default: u32| -> Result<u32, AnyError> {
        Ok(rest.get(index).map_or(Ok(default), |word| word.parse())?)
    };
    let (seed, limit, period) = (number(0, 1)?, number(1, 60_000)?, number(2, 2_500)?);
    let (mut map, mut levels) = (shipped_map()?, ["hard", "hard"]);
    for word in rest.iter().skip(3) {
        match word.split_once(':') {
            Some((one, two)) => levels = [one, two],
            None if word == "fields" => map = map_with_free_fields()?,
            None => return Err(format!("unknown word {word:?}").into()),
        }
    }
    let mut arena = if second == "idle" {
        Arena::at_levels(&map, [first, first], &[0], levels, u64::from(seed))?
    } else {
        Arena::at_levels(&map, [first, second], &[0, 1], levels, u64::from(seed))?
    };
    let (mut thinking, mut worst, mut stepping) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    while !arena.is_over() && arena.world.current_tick < limit {
        let start = std::time::Instant::now();
        arena.decide();
        let decided = start.elapsed();
        arena.step()?;
        stepping += start.elapsed().saturating_sub(decided);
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
        "decide: mean {:?} a tick, worst {worst:?}; step: mean {:?}; commands {}; refused {}",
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
