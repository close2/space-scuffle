//! Early attacks with workers, given as a player would give them.
//!
//! # Responsibility
//! [`worker_rush`] sends the starting workers at the enemy at the first second and keeps them at it.
//!
//! # How it fits
//! A guest of `arena.rs`, for the tests of the opponent's defence and the `spar` example.
//!
//! # Invariants
//! - Its commands are ordinary attack-moves, one a second at most.

#![allow(dead_code)]

use crate::arena::{AnyError, Guest};
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerCommand, PlayerId, SimVec2, UnitOrder};

/// Ticks between two looks at the attackers.
const PERIOD: u32 = 25;

/// Every worker of `player`, by entity ID.
pub fn workers_of(world: &SimWorld, player: PlayerId) -> Vec<EntityId> {
    let own = world.entities.values().filter(|unit| {
        unit.owner == player
            && unit.is_alive()
            && world
                .catalog
                .get(unit.unit_type_id)
                .is_ok_and(|kind| kind.capabilities.harvester.is_some())
    });
    own.map(|unit| unit.id).collect()
}

/// The place of the first hall of `player`.
pub fn hall_of(world: &SimWorld, player: PlayerId) -> Option<SimVec2> {
    let mut units = world.entities.values();
    units
        .find(|unit| {
            unit.owner == player
                && world
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|kind| kind.capabilities.is_resource_dropoff)
        })
        .map(|unit| unit.position)
}

/// `player` sends all the workers it has now at the hall of `enemy`, and orders those that stand
/// idle on again. It does nothing else.
pub fn worker_rush(world: &SimWorld, player: PlayerId, enemy: PlayerId) -> Result<Guest, AnyError> {
    let target = hall_of(world, enemy).ok_or("the enemy has a hall")?;
    let crew = workers_of(world, player);
    let start = world.current_tick;
    Ok(Box::new(move |world, commands: &mut Vec<PlayerCommand>| {
        let now = world.current_tick;
        if !(now - start).is_multiple_of(PERIOD) {
            return;
        }
        let entities: Vec<EntityId> = crew
            .iter()
            .filter(|unit| {
                let unit = world.entities.get(unit);
                unit.is_some_and(|unit| {
                    unit.is_alive() && (now == start || unit.order_queue.is_empty())
                })
            })
            .copied()
            .collect();
        if !entities.is_empty() {
            commands.push(PlayerCommand {
                player_id: player,
                entities,
                order: UnitOrder::AttackMove { target },
                queue: false,
            });
        }
    }))
}
