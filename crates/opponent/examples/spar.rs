//! Plays one headless match between scripts and reports its course and the opponents' cost.
//!
//! # Responsibility
//! The tool for writing and judging scripts: `cargo run --release -p opponent --example spar --
//! <loadout> <loadout|idle> [seed] [tick limit] [report period]`. With `idle` as the second word the
//! other side has the first side's loadout and gives no orders. Words after
//! those: `map=<stem>` plays on that shipped map instead of the skirmish scenario's, `swap` puts the
//! two slots in each other's places on it, `rush` sends slot 0's starting workers at slot 1 instead
//! of playing it, `playon` keeps those who give up in the match and reports when they would have left, `newcomer` has the tests' newcomer play slot 0, and `<level>:<level>` sets the strength of slot 0 and
//! slot 1 (`hard:hard` when left out).
//!
//! # How it fits
//! Uses the integration tests' `support/arena.rs`, so it plays exactly the matches they judge.

#[path = "../tests/support/arena.rs"]
mod arena;
#[path = "../tests/support/newcomer.rs"]
mod newcomer;
#[path = "../tests/support/raid.rs"]
mod raid;

use arena::{map_named, shipped_map, with_starts_swapped, AnyError, Arena};
use newcomer::Newcomer;
use sim_types::{PlayerId, SimVec2, UnitOrder};
use std::time::Duration;

#[expect(
    clippy::disallowed_methods,
    reason = "a timing report; the clock reaches no decision"
)]
fn main() -> Result<(), AnyError> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [first, second, rest @ ..] = words.as_slice() else {
        return Err(
            "usage: spar <loadout> <loadout|idle> [seed] [tick limit] [period] [map=<stem>] [swap] [rush] [playon] [newcomer] [level:level]".into(),
        );
    };
    let number = |index: usize, default: u32| -> Result<u32, AnyError> {
        Ok(rest.get(index).map_or(Ok(default), |word| word.parse())?)
    };
    let (seed, limit, period) = (number(0, 1)?, number(1, 60_000)?, number(2, 2_500)?);
    let (mut map, mut levels, mut swap) = (shipped_map()?, ["hard", "hard"], false);
    let (mut rush, mut newcomer, mut play_on) = (false, false, false);
    for word in rest.iter().skip(3) {
        if let Some(stem) = word.strip_prefix("map=") {
            map = map_named(stem)?;
        } else if let Some((one, two)) = word.split_once(':') {
            levels = [one, two];
        } else if word == "swap" {
            swap = true;
        } else if word == "rush" {
            rush = true;
        } else if word == "playon" {
            play_on = true;
        } else if word == "newcomer" {
            newcomer = true;
        } else {
            return Err(format!("unknown word {word:?}").into());
        }
    }
    if swap {
        map = with_starts_swapped(map);
    }
    let mut arena = if newcomer {
        let mut arena = Arena::at_levels(&map, [first, second], &[1], levels, u64::from(seed))?;
        let guest = Newcomer::new(&arena.world, PlayerId(0), first, u64::from(seed))?;
        arena.guests.push(guest.seated());
        arena
    } else if rush {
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
    let place = |player| raid::hall_of(&arena.world, player).ok_or("a start has a hall");
    let homes = [place(PlayerId(0))?, place(PlayerId(1))?];
    let mut attacks = [None; 2];
    let mut casts = [Casts::default(); 2];
    let mut surrenders = [None; 2];
    while !arena.is_over() && arena.world.current_tick < limit {
        let start = std::time::Instant::now();
        arena.decide();
        note_surrenders(&mut arena, play_on, &mut surrenders);
        note_attacks(&arena, homes, &mut attacks);
        note_casts(&arena, &mut casts);
        let decided = start.elapsed();
        arena.step()?;
        let stepped = start.elapsed().saturating_sub(decided);
        stepping += stepped;
        worst_step = worst_step.max(stepped);
        thinking += decided;
        worst = worst.max(decided);
        if arena.world.current_tick.is_multiple_of(period) {
            print_course(&arena);
        }
    }
    let ticks = arena.world.current_tick.max(1);
    println!(
        "result {:?} at tick {ticks}",
        arena.world.match_state.result
    );
    println!("first attacks {attacks:?}");
    println!("casts {casts:?}");
    println!("surrenders {surrenders:?}");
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

/// Prints the tick and what everyone has.
fn print_course(arena: &Arena) {
    println!("tick {}", arena.world.current_tick);
    if arena.guests.len() == 1 {
        println!("  {:?} {}", PlayerId(0), arena.census(PlayerId(0)));
    }
    for (player, opponent) in arena.opponents.iter().map(|o| (o.player(), o)) {
        println!(
            "  {player:?} waves {} {}",
            opponent.waves(),
            arena.census(player)
        );
    }
}

/// The units each player had use an ability.
#[derive(Debug, Clone, Copy, Default)]
struct Casts {
    /// The tick of the first.
    first: Option<u32>,
    boosts: usize,
    switches: usize,
    spells: usize,
}

/// Adds the coming tick's casts.
fn note_casts(arena: &Arena, casts: &mut [Casts; 2]) {
    for command in arena.ordered() {
        let own = &mut casts[usize::from(command.player_id != PlayerId(0))];
        let count = match command.order {
            UnitOrder::UseStim => &mut own.boosts,
            UnitOrder::SwitchMode { .. } => &mut own.switches,
            UnitOrder::CastAbility { .. } => &mut own.spells,
            _ => continue,
        };
        *count += command.entities.len();
        own.first.get_or_insert(arena.world.current_tick);
    }
}

/// Notes the first tick on which each player gives up, and takes the command back when they
/// `play_on`.
fn note_surrenders(arena: &mut Arena, play_on: bool, surrenders: &mut [Option<u32>; 2]) {
    let quitters = if play_on {
        arena.withdraw_surrenders()
    } else {
        let gives_up = arena.ordered().iter();
        gives_up
            .filter(|command| command.order == UnitOrder::Surrender)
            .map(|command| command.player_id)
            .collect()
    };
    for player in quitters {
        let own = &mut surrenders[usize::from(player != PlayerId(0))];
        own.get_or_insert(arena.world.current_tick);
    }
}

/// Notes the first tick on which each player sends units at a place in the other's half.
fn note_attacks(arena: &Arena, homes: [SimVec2; 2], attacks: &mut [Option<u32>; 2]) {
    for command in arena.ordered() {
        let (own, enemy) = match command.player_id {
            PlayerId(0) => (0, homes[1]),
            _ => (1, homes[0]),
        };
        if let UnitOrder::AttackMove { target } = command.order {
            if attacks[own].is_none() && target.distance(enemy) < target.distance(homes[own]) {
                attacks[own] = Some(arena.world.current_tick);
            }
        }
    }
}
