//! Trouble at home: worker rushes, scouts, and what is rebuilt after losses.
//!
//! # Responsibility
//! The opponent's workers beat a rush of workers and go back to mining, a lone scout calls nobody
//! and lures nobody away, and with a hall and money left the workers come back first.
//!
//! # How it fits
//! A part of `match_tests.rs`; the attackers are guests from `support/raid.rs`.
//!
//! # Invariants
//! - The attackers use the commands a player has; losses are inflicted by hand.

use crate::arena::{assets_root, loadouts, map_with_free_fields, Arena};
use crate::raid::{hall_of, worker_rush, workers_of};
use crate::{all, army_kinds, distinct_loadouts, muster, TestResult, AWAY, HOME};
use opponent::LevelSet;
use sim_types::{EntityId, PlayerCommand, PlayerSlot, SimScalar, SimVec2, UnitOrder};

/// Six workers sent at the first second lose at every level, and those who beat them mine on.
#[test]
fn a_rush_of_the_starting_workers_is_beaten_by_workers() -> TestResult {
    let levels = LevelSet::load(&assets_root())?;
    let loadouts = loadouts()?;
    let map = map_with_free_fields()?;
    let matches: Vec<_> = levels
        .levels()
        .iter()
        .zip(loadouts.iter().cycle())
        .collect();
    all(&matches, |(level, loadout)| {
        let words = ["hard", &level.slug];
        let mut arena = Arena::at_levels(&map, [loadout, loadout], &[1], words, 3)?;
        let rush = worker_rush(&arena.world, HOME, AWAY)?;
        arena.guests.push(rush);
        arena.play_until(4_000, |arena| workers_of(&arena.world, HOME).is_empty())?;
        let name = format!("{loadout} at {}: {}", level.slug, arena.census(AWAY));
        assert!(workers_of(&arena.world, HOME).is_empty(), "{name}");
        assert!(hall_of(&arena.world, AWAY).is_some(), "{name}");
        // Two decisions of the slowest level later nobody is under arms.
        arena.play_until(arena.world.current_tick + 100, |_| false)?;
        let left = workers_of(&arena.world, AWAY);
        assert!(left.len() >= 2, "{name}");
        let fights = |unit: &EntityId| {
            let order = arena.world.entities[unit].order_queue.front();
            matches!(order, Some(UnitOrder::AttackMove { .. }))
        };
        assert!(!left.iter().any(fights), "{name}");
        Ok(())
    })
}

/// A lone enemy worker that walks about the base calls no worker away from the minerals; once it
/// strikes, a few answer, and none of them follows it home.
#[test]
fn a_scout_neither_stops_the_mining_nor_lures_anyone_away() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::on(&map_with_free_fields()?, [&loadout, &loadout], &[0], 3)?;
    let home = hall_of(&arena.world, HOME).ok_or("a start has a hall")?;
    let away = hall_of(&arena.world, AWAY).ok_or("a start has a hall")?;
    let kind = arena.world.entities[&workers_of(&arena.world, AWAY)[0]].unit_type_id;
    let corners = [(5, 5), (-5, 5), (-5, -5), (5, -5)];
    let corner = |(x, y)| home + SimVec2::from_i32(x, y);
    let scout = arena.world.spawn_unit(kind, AWAY, corner(corners[0]))?;
    let order = |order: UnitOrder, queue: bool| PlayerCommand {
        player_id: AWAY,
        entities: vec![scout],
        order,
        queue,
    };
    let tell = |arena: &mut Arena, orders: Vec<PlayerCommand>| {
        let mut orders = Some(orders);
        arena.guests = vec![Box::new(move |_, commands| {
            commands.extend(orders.take().unwrap_or_default());
        })];
    };
    // Those called to arms so far, and how far any of them went from the hall.
    let mut called = std::collections::BTreeSet::new();
    let mut farthest = SimScalar::ZERO;
    let mut watch = |arena: &mut Arena, ticks: u32| -> Result<usize, crate::AnyError> {
        for _ in 0..ticks {
            arena.decide();
            for command in arena.ordered().iter().filter(|c| c.player_id == HOME) {
                if matches!(command.order, UnitOrder::AttackMove { .. }) {
                    called.extend(command.entities.iter().copied());
                }
            }
            arena.step()?;
            let places = called.iter().filter_map(|u| arena.world.entities.get(u));
            let far = places.map(|unit| unit.position.distance(home)).max();
            farthest = farthest.max(far.unwrap_or_default());
        }
        Ok(called.len())
    };
    let round = corners.into_iter().cycle().take(8).enumerate();
    let round = round.map(|(index, at)| order(UnitOrder::Move { target: corner(at) }, index > 0));
    tell(&mut arena, round.collect());
    assert_eq!(watch(&mut arena, 500)?, 0, "it only looked");
    let hall = arena
        .world
        .entities
        .values()
        .find(|unit| unit.position == home);
    let hall = hall.ok_or("the hall stands")?.id;
    tell(&mut arena, vec![order(UnitOrder::attack(hall), false)]);
    watch(&mut arena, 120)?;
    tell(
        &mut arena,
        vec![order(UnitOrder::Move { target: away }, false)],
    );
    let called = watch(&mut arena, 600)?;
    assert!((1..=3).contains(&called), "{called} were called");
    assert!(
        farthest < SimScalar::from_i32(24),
        "one went {farthest:?} away"
    );
    Ok(())
}

/// Without a worker left, little supply and the price of two workers in the bank, every script works its way back to
/// a crew. The match's last hall, if it falls with money in the bank, stands again in its place
/// or beside it.
#[test]
fn workers_and_the_hall_come_back_first() -> TestResult {
    let loadouts = distinct_loadouts()?;
    let map = map_with_free_fields()?;
    all(&loadouts, |loadout| {
        let mut arena = Arena::on(&map, [loadout, loadout], &[0], 3)?;
        let crew = |arena: &Arena| workers_of(&arena.world, HOME).len();
        arena.play_until(1_500, |_| false)?;
        for worker in workers_of(&arena.world, HOME) {
            let worker = arena.world.entities.get_mut(&worker).ok_or("listed")?;
            worker.hp = SimScalar::ZERO;
        }
        // An army takes up all the supply but three, so that more supply is wanted as well.
        let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
        let bank = &mut arena.world.player_resources[PlayerSlot::ALL[0]];
        bank.minerals = 100;
        let room = bank.supply_max.halves() - 6;
        let each = arena.world.catalog.get(fighter)?.supply_cost.halves();
        let place = hall_of(&arena.world, HOME).ok_or("the hall stands")?;
        let place = place + SimVec2::from_i32(9, 3);
        muster(
            &mut arena,
            HOME,
            fighter,
            i32::try_from(room / each)?,
            place,
        )?;
        arena.play_until(1_600, |_| false)?;
        assert!(crew(&arena) <= 1);
        arena.play_until(4_500, |arena| crew(arena) >= 3)?;
        assert!(crew(&arena) >= 3, "{loadout}: {}", arena.census(HOME));
        if *loadout != loadouts[0] {
            return Ok(());
        }
        let place = hall_of(&arena.world, HOME).ok_or("the hall stands")?;
        let mut units = arena.world.entities.values_mut();
        let hall = units.find(|unit| unit.position == place);
        hall.ok_or("the hall stands")?.hp = SimScalar::ZERO;
        arena.world.player_resources[PlayerSlot::ALL[0]].minerals = 500;
        let now = arena.world.current_tick;
        arena.play_until(now + 5, |_| false)?;
        arena.play_until(now + 1_000, |arena| hall_of(&arena.world, HOME).is_some())?;
        let again = hall_of(&arena.world, HOME).ok_or("no hall came back")?;
        // Beside it if somebody stood in the way.
        let beside = SimScalar::from_i32(6);
        assert!(again.distance(place) < beside, "{loadout}: {again:?}");
        Ok(())
    })
}
