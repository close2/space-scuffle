//! The strength levels, judged by an ordinary newcomer.
//!
//! # Responsibility
//! The weakest level loses to the newcomer of `support/newcomer.rs` and the strongest beats it in
//! most of three matches (the newcomer wins about one match in fifteen against it), and the
//! newcomer itself keeps to a person's limits.
//!
//! # How it fits
//! A part of `match_tests.rs`. That the level between them is a close match shows only over many
//! matches: a sweep of the `spar` example with its word `newcomer`, too long for every run. The
//! figures are in the messages of the commits that change `assets/opponents/levels.ron`.
//!
//! # Invariants
//! - Both sides are played on the skirmish map, through commands alone.

use crate::arena::{assets_root, loadouts, map_with_free_fields, Arena};
use crate::newcomer::Newcomer;
use crate::{all, TestResult, AWAY, HOME, IDLE_LIMIT};
use opponent::LevelSet;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn a_newcomer_beats_the_weakest_level_and_loses_to_the_strongest() -> TestResult {
    let levels = LevelSet::load(&assets_root())?;
    let [weakest, .., strongest] = levels.levels() else {
        return Err("two levels ship".into());
    };
    let loadouts = loadouts()?;
    let [first, second, third, ..] = loadouts.as_slice() else {
        return Err("three scripts ship".into());
    };
    let map = map_with_free_fields()?;
    let matches = [
        ([first, third], weakest, 1),
        ([third, second], strongest, 1),
        ([third, second], strongest, 2),
        ([third, second], strongest, 3),
    ];
    let beaten = AtomicU32::new(0);
    all(&matches, |([own, other], level, seed)| {
        let words = [level.slug.as_str(); 2];
        let mut arena = Arena::at_levels(&map, [own, other], &[1], words, *seed)?;
        let newcomer = Newcomer::new(&arena.world, HOME, own, *seed)?;
        arena.guests.push(newcomer.seated());
        // Its hands: ticks on which it acted. The opponent decides on its own.
        let mut acted = Vec::new();
        // Long enough for a match to reach its verdict: a beaten newcomer can hide on past
        // 22,000 ticks, and a match cut off counts for neither side.
        while !arena.is_over() && arena.world.current_tick < 2 * IDLE_LIMIT {
            arena.decide();
            if arena
                .ordered()
                .iter()
                .any(|command| command.player_id == HOME)
            {
                acted.push(arena.world.current_tick);
            }
            arena.step()?;
        }
        let name = format!(
            "{own} against {other} at {}, seed {seed}: {}",
            level.slug,
            arena.census(AWAY)
        );
        if level.slug == weakest.slug {
            assert_eq!(arena.winner(), Some(HOME), "{name}");
        } else if arena.winner() == Some(AWAY) {
            beaten.fetch_add(1, Ordering::Relaxed);
        }
        assert_eq!(arena.refusals, Vec::<String>::new(), "{name}");
        assert!(acted.len() > 50, "{name}");
        assert!(acted.windows(2).all(|pair| pair[1] - pair[0] >= 20));
        Ok(())
    })?;
    let beaten = beaten.into_inner();
    assert!(beaten >= 2, "the strongest level won {beaten} of 3");
    Ok(())
}
