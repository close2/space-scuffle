//! The match's two countdowns: to a draw for want of progress, and to the reveal of a player
//! without a hall.
//!
//! # Responsibility
//! An opponent ends the countdown to a draw with whatever it has left, begins a hall before its own
//! reveal, and plays as if there were no such rules while neither countdown runs.
//!
//! # How it fits
//! A part of `match_tests.rs`; the rules are `sim_core::match_state`'s.
//!
//! # Invariants
//! - Losses and banks are set by hand; what follows is played through commands.

use crate::arena::{assets_root, loadouts, map_with_free_fields, AnyError, Arena};
use crate::raid::{hall_of, workers_of};
use crate::{
    all, army_kinds, distinct_loadouts, far_halls, muster, replay_with, stay_home, TestResult,
    AWAY, HOME,
};
use opponent::ScriptLibrary;
use sim_core::catalog::MatchRules;
use sim_types::{EntityId, PlayerCommand, PlayerSlot, ResourceKind, SimScalar, SimVec2, UnitOrder};

/// Kills `units` as damage would.
fn kill(arena: &mut Arena, units: &[EntityId]) {
    for unit in units {
        if let Some(unit) = arena.world.entities.get_mut(unit) {
            unit.hp = SimScalar::ZERO;
        }
    }
}

fn set_minerals(arena: &mut Arena, minerals: u32) {
    let bank = &mut arena.world.player_resources[PlayerSlot::ALL[0]];
    (bank.minerals, bank.gas) = (minerals, 0);
}

fn is_stalling(arena: &Arena) -> bool {
    arena.world.stalemate_countdown().is_some()
}

/// Kills the only hall of slot 0. Returns its place and price.
fn fell_hall(arena: &mut Arena) -> Result<(SimVec2, u32), AnyError> {
    let place = hall_of(&arena.world, HOME).ok_or("the hall stands")?;
    let mut units = arena.world.entities.values();
    let hall = units.find(|unit| unit.owner == HOME && unit.position == place);
    let hall = hall.ok_or("the hall stands")?;
    let (id, kind) = (hall.id, hall.unit_type_id);
    let price = arena.world.catalog.get(kind)?.mineral_cost;
    kill(arena, &[id]);
    Ok((place, price))
}

/// Without workers and money, but with a few fighters and minerals in the ground, the opponent
/// stays at home until the countdown to a draw runs. Then the few leave and win.
#[test]
fn an_army_at_home_ends_the_countdown_to_a_draw() -> TestResult {
    const FEW: i32 = 8;
    all(&distinct_loadouts()?, |loadout| {
        let mut arena = Arena::new([loadout, loadout], &[0], 7)?;
        replay_with(&mut arena, |script| {
            stay_home(script);
            script.goals.clear();
        })?;
        let workers = workers_of(&arena.world, HOME);
        kill(&mut arena, &workers);
        set_minerals(&mut arena, 0);
        let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
        let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
        let place = home + SimVec2::from_i32(9, 3);
        muster(&mut arena, HOME, fighter, FEW, place)?;
        arena.play_until(20_000, is_stalling)?;
        assert!(is_stalling(&arena), "{loadout}: no countdown");
        assert_eq!(arena.opponents[0].waves(), 0, "{loadout} left before it");
        arena.play_until(40_000, |_| false)?;
        assert_eq!(
            arena.winner(),
            Some(HOME),
            "{loadout}: {:?}, {}",
            arena.world.match_state.result,
            arena.census(HOME)
        );
        Ok(())
    })
}

/// With its base mined out, the countdown running, a worker and the price of a hall, the
/// opponent begins a base where there are minerals, although its script waits for more supply.
#[test]
fn a_new_base_ends_the_countdown_to_a_draw() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0], 7)?;
    let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
    for node in arena.world.map.resources_mut() {
        if node.kind == ResourceKind::Mineral && node.pos.distance(home) < SimScalar::from_i32(22) {
            node.remaining = 0;
        }
    }
    // The opponent joins when the countdown begins; before that its workers would leave to fight.
    let opponents = std::mem::take(&mut arena.opponents);
    arena.play_until(20_000, is_stalling)?;
    assert!(is_stalling(&arena), "no countdown");
    arena.opponents = opponents;
    let hall = arena.world.entities.values().find(|e| e.position == home);
    let kind = hall.ok_or("the hall stands")?.unit_type_id;
    let price = arena.world.catalog.get(kind)?.mineral_cost;
    set_minerals(&mut arena, price);
    arena.play_until(20_000, |arena| !is_stalling(arena))?;
    assert!(!arena.is_over(), "{:?}", arena.world.match_state.result);
    let halls = far_halls(&arena, HOME, home);
    assert_eq!(halls.len(), 1, "{}", arena.census(HOME));
    Ok(())
}

/// Plays until slot 0 has a hall again or is revealed, and says which.
fn begins_a_hall(arena: &mut Arena) -> Result<bool, AnyError> {
    let end = arena.world.current_tick + 2_000;
    arena.play_until(end, |arena| {
        arena.world.match_state.is_revealed(HOME)
            || (arena.world.reveal_countdown(HOME).is_none()
                && hall_of(&arena.world, HOME).is_some())
    })?;
    Ok(!arena.world.match_state.is_revealed(HOME) && hall_of(&arena.world, HOME).is_some())
}

/// The hall falls, and what is left is its price and one worker, who is on the way to raise
/// something else: it raises the hall instead, before the reveal.
#[test]
fn a_lost_hall_is_begun_before_the_reveal() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    all(&[false, true], |is_walking| {
        let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0], 3)?;
        arena.play_until(1_500, |_| false)?;
        let workers = workers_of(&arena.world, HOME);
        let (builder, others) = workers.split_first().ok_or("a worker")?;
        kill(&mut arena, others);
        let (place, price) = fell_hall(&mut arena)?;
        set_minerals(&mut arena, price);
        if *is_walking {
            let walk = far_site(&arena, place)?;
            let mut orders = Some(PlayerCommand {
                player_id: HOME,
                entities: vec![*builder],
                order: walk,
                queue: false,
            });
            arena.guests = vec![Box::new(move |_, commands| commands.extend(orders.take()))];
        }
        arena.play_until(arena.world.current_tick + 1, |_| false)?;
        let order = arena.world.entities[builder].order_queue.front();
        let walks = matches!(order, Some(UnitOrder::Build { .. }));
        assert!(!is_walking || walks, "{order:?}");
        assert!(
            begins_a_hall(&mut arena)?,
            "walking {is_walking}: {}",
            arena.census(HOME)
        );
        assert_eq!(arena.refusals, Vec::<String>::new());
        Ok(())
    })
}

/// An order to raise a supply provider of slot 0's script as far from `place` as the base goes.
fn far_site(arena: &Arena, place: SimVec2) -> Result<UnitOrder, AnyError> {
    let world = &arena.world;
    let library = ScriptLibrary::load(&assets_root())?;
    let entry = library.for_loadout(&arena.loadouts[0]).next();
    let provider = &entry
        .ok_or("the loadout has a script")?
        .script
        .supply_provider;
    let kind = world.catalog.get_by_slug(provider).ok_or("a provider")?;
    let structure_type = kind.unit_type_id;
    let (x, y) = (place.x.saturating_to_u32(), place.y.saturating_to_u32());
    let around = |middle: u32| middle.saturating_sub(24)..middle + 24;
    let far = around(y)
        .flat_map(|y| around(x).map(move |x| (x, y)))
        .filter(|&(x, y)| world.preview_site(HOME, structure_type, x, y).is_ok())
        .max_by_key(|&(cx, cy)| (cx.abs_diff(x) + cy.abs_diff(y), cx, cy));
    let (cell_x, cell_y) = far.ok_or("a site")?;
    Ok(UnitOrder::Build {
        structure_type,
        cell_x,
        cell_y,
    })
}

/// While the hall's price is not there, nothing else is bought; once it is, the hall is begun.
#[test]
fn a_hall_is_saved_for_before_the_reveal() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0], 3)?;
    // By then producers stand that would spend the money.
    arena.play_until(5_500, |_| false)?;
    let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
    assert_eq!(far_halls(&arena, HOME, home), Vec::<EntityId>::new());
    let (_, price) = fell_hall(&mut arena)?;
    set_minerals(&mut arena, price - 25);
    for _ in 0..200 {
        arena.decide();
        let buys = |command: &&PlayerCommand| {
            matches!(
                command.order,
                UnitOrder::Produce { .. }
                    | UnitOrder::Build { .. }
                    | UnitOrder::Research { .. }
                    | UnitOrder::Morph { .. }
            )
        };
        let bought = arena.ordered().iter().find(buys);
        // The hall falls in the first of these ticks, after that tick's orders.
        assert!(
            arena.world.reveal_countdown(HOME).is_none() || bought.is_none(),
            "{bought:?}"
        );
        arena.step()?;
    }
    assert!(arena.world.reveal_countdown(HOME).is_some());
    set_minerals(&mut arena, price);
    assert!(begins_a_hall(&mut arena)?, "{}", arena.census(HOME));
    Ok(())
}

/// While neither countdown runs, a match under the rules is played as one without them.
#[test]
fn without_a_countdown_the_rules_change_no_command() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let play = |has_rules: bool| -> Result<Vec<PlayerCommand>, AnyError> {
        let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0, 1], 9)?;
        if has_rules {
            assert_ne!(arena.world.catalog.match_rules(), MatchRules::NONE);
        } else {
            arena.world.catalog.set_match_rules(MatchRules::NONE);
        }
        let mut commands = Vec::new();
        while arena.world.current_tick < 6_000 {
            let world = &arena.world;
            let reveals = [HOME, AWAY].map(|player| world.reveal_countdown(player));
            assert_eq!((world.stalemate_countdown(), reveals), (None, [None; 2]));
            arena.decide();
            commands.extend(arena.ordered().iter().cloned());
            arena.step()?;
        }
        Ok(commands)
    };
    let with_rules = play(true)?;
    assert!(with_rules.len() > 100);
    assert_eq!(with_rules, play(false)?);
    Ok(())
}
