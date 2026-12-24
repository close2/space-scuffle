//! Giving up: a beaten opponent ends the match instead of leaving its last structures to be found.
//!
//! # Responsibility
//! The rule in a whole match: an army razes the start base, the opponent surrenders with a
//! remote structure standing, and the recorded commands alone play the same match again.
//!
//! # How it fits
//! A part of `match_tests.rs`; the edges of the decision are unit tests of the crate's `surrender`
//! module.
//!
//! # Invariants
//! - The attackers use the commands a player has.

use crate::arena::{assets_root, loadouts, map_with_free_fields, AnyError, Arena};
use crate::raid::hall_of;
use crate::{army_kinds, muster, TestResult, AWAY, HOME};
use opponent::ScriptLibrary;
use sim_types::{EntityId, PlayerCommand, SimScalar, SimVec2, UnitOrder};

/// When the army leaves: the opponent then has a base of several structures.
const ATTACK_TICK: u32 = 5_000;

/// The tick by which the match must be over.
const LIMIT: u32 = 12_000;

/// How far from both halls the structure nobody finds stands, cells.
const REMOTE: i32 = 40;

/// A match of slot 0's script, with a supply provider far from its base, against an idle player
/// with a large army at its own hall. Returns the army and the place of the opponent's hall too.
fn against_an_army() -> Result<(Arena, Vec<EntityId>, SimVec2), AnyError> {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0], 5)?;
    let target = hall_of(&arena.world, HOME).ok_or("a hall")?;
    let own = hall_of(&arena.world, AWAY).ok_or("a hall")?;
    let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
    let middle = own + (target - own) / 6;
    let army = muster(&mut arena, AWAY, fighter, 48, middle)?;
    let library = ScriptLibrary::load(&assets_root())?;
    let entry = library.for_loadout(&loadout).next();
    let provider = &entry.ok_or("a script")?.script.supply_provider;
    let provider = arena.world.catalog.id_by_slug(provider);
    let provider = provider.ok_or("a provider")?;
    let (width, height) = (arena.world.map.width(), arena.world.map.height());
    let is_remote = |x: u32, y: u32| {
        let cell = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let reach = SimScalar::from_i32(REMOTE);
        cell.distance(target) > reach && cell.distance(own) > reach
    };
    let mut cells = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let placed = cells
        .any(|(x, y)| is_remote(x, y) && arena.world.spawn_structure(provider, HOME, x, y).is_ok());
    assert!(placed, "a remote site");
    Ok((arena, army, target))
}

#[test]
fn a_beaten_opponent_gives_up_and_the_replay_agrees() -> TestResult {
    let (mut arena, army, target) = against_an_army()?;
    arena.guests = vec![Box::new(move |world, commands| {
        if world.current_tick == ATTACK_TICK {
            commands.push(PlayerCommand {
                player_id: AWAY,
                entities: army.clone(),
                order: UnitOrder::AttackMove { target },
                queue: false,
            });
        }
    })];
    let mut log: Vec<Vec<PlayerCommand>> = Vec::new();
    while !arena.is_over() && arena.world.current_tick < LIMIT {
        arena.decide();
        log.push(arena.ordered().to_vec());
        arena.step()?;
    }
    assert_eq!(arena.winner(), Some(AWAY), "{}", arena.census(HOME));
    let last = log.last().and_then(|commands| commands.last());
    assert!(
        last.is_some_and(|c| c.player_id == HOME && c.order == UnitOrder::Surrender),
        "{last:?}"
    );
    let structures = arena.world.map.structures().keys();
    let standing = structures
        .filter(|id| arena.world.entities[id].owner == HOME)
        .count();
    assert!(standing > 0, "the last structures need not be found");
    assert_eq!(arena.refusals, Vec::<String>::new());

    let (mut replay, _, _) = against_an_army()?;
    replay.opponents.clear();
    for commands in log {
        replay.decide();
        replay.add(commands);
        replay.step()?;
    }
    assert_eq!(replay.winner(), Some(AWAY));
    assert_eq!(replay.checksums, arena.checksums);
    assert_eq!(
        replay.world.compute_checksum(),
        arena.world.compute_checksum()
    );
    Ok(())
}
