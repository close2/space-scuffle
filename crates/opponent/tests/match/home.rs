//! Trouble at home: what is rebuilt after losses.
//!
//! # Responsibility
//! With a hall and money left the workers come back first.
//!
//! # How it fits
//! A part of `match_tests.rs`.
//!
//! # Invariants
//! - Losses are inflicted by hand.

use crate::arena::{loadouts, map_with_free_fields, Arena};
use crate::raid::{hall_of, workers_of};
use crate::{all, army_kinds, muster, TestResult, HOME};
use sim_types::{PlayerSlot, SimScalar, SimVec2};

/// Without a worker left, little supply and the price of two workers in the bank, every script works its way back to
/// a crew. The match's last hall, if it falls with money in the bank, stands again in its place
/// or beside it.
#[test]
fn workers_and_the_hall_come_back_first() -> TestResult {
    let loadouts = loadouts()?;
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
