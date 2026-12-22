//! Units weighed and measured: the player's fighters, the enemies in sight and what they are worth.
//!
//! # Responsibility
//! Reduces own units to [`Fighter`]s, picks the armed enemies and the threats to the own
//! structures out of the view, and weighs both sides in supply. `army` and `wave` decide on these.
//!
//! # Invariants
//! - Strength is counted in supply: a fighter's own, and for an armed structure the supply its
//!   price would buy ([`PRICE_PER_HALF`]). Workers and unarmed structures weigh nothing.

use crate::script::{is_fighter, Strategy};
use crate::sight::{footprint, Sight};
use crate::turn::Turn;
use sim_core::UnitArchetype;
use sim_types::{EntityId, SeenUnitView, SimVec2, Supply};

/// Minerals and gas together that weigh as much as half a supply: basic units cost 50 a supply.
const PRICE_PER_HALF: u32 = 25;

/// A fighter, reduced to what the decisions read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fighter {
    pub entity: EntityId,
    pub position: SimVec2,
    pub supply: Supply,
    pub flies: bool,
}

/// The player's fighters; in a last stand, its workers.
pub(crate) fn fighters(turn: &Turn<'_, '_>, last_stand: bool) -> Vec<Fighter> {
    turn.sight
        .own()
        .filter(|(unit, archetype)| {
            unit.completed
                && unit.commandable
                && (is_fighter(archetype)
                    || last_stand && archetype.capabilities.harvester.is_some())
        })
        .map(|(unit, archetype)| Fighter {
            entity: unit.entity,
            position: unit.position,
            supply: archetype.supply_cost,
            flies: archetype.default_locomotion.mover_type == sim_types::MoverType::Air,
        })
        .collect()
}

/// Whether `fighter` has a weapon against `enemy`.
pub(crate) fn can_hit(sight: Sight<'_>, fighter: &Fighter, enemy: &SeenUnitView) -> bool {
    let own = sight.forces.own_unit(fighter.entity);
    let own = own.and_then(|unit| sight.archetype(unit.unit_type));
    let mover = sight.archetype(enemy.unit_type);
    own.zip(mover).is_some_and(|(own, enemy)| {
        let mover = enemy.default_locomotion.mover_type;
        own.stance_weapon_against(None, mover).is_some()
    })
}

/// The strength of `fighters` together.
pub(crate) fn strength_of<'f>(fighters: impl IntoIterator<Item = &'f Fighter>) -> Supply {
    let halves = fighters.into_iter().map(|fighter| fighter.supply.halves());
    Supply::from_halves(halves.fold(0, u32::saturating_add))
}

/// The strength of enemies seen; the unarmed among them weigh nothing.
pub(crate) fn seen_strength<'u>(
    sight: Sight<'_>,
    units: impl IntoIterator<Item = &'u SeenUnitView>,
) -> Supply {
    let halves = units.into_iter().map(|unit| {
        sight.archetype(unit.unit_type).map_or(0, |archetype| {
            if is_fighter(archetype) {
                archetype.supply_cost.halves()
            } else if footprint(archetype).is_some() && archetype.stance_armed(None) {
                (archetype.mineral_cost.saturating_add(archetype.gas_cost)) / PRICE_PER_HALF
            } else {
                0
            }
        })
    });
    Supply::from_halves(halves.fold(0, u32::saturating_add))
}

/// What `archetype` is worth in a small fight: the root of its hit points and shields times its
/// damage in a thousand ticks. By Lanchester's square law those of a group add up, so it compares
/// a few units of different kinds better than supply does. 0 for the unarmed.
pub(crate) fn might(archetype: &UnitArchetype) -> u64 {
    let weapon = archetype.ground_weapon.as_ref();
    let Some(weapon) = weapon.or(archetype.weapon.as_ref()) else {
        return 0;
    };
    let life = archetype.max_hp.saturating_add(archetype.max_shields);
    let strike =
        u64::from(weapon.base_damage.saturating_to_u32()) * u64::from(weapon.attacks_count);
    let rate = strike * 1_000 / u64::from(weapon.period_ticks.max(1));
    (u64::from(life.saturating_to_u32()) * rate).isqrt()
}

/// Whether `ours` is more than `percent` per cent of `theirs`.
pub(crate) fn exceeds(ours: Supply, percent: u32, theirs: Supply) -> bool {
    u64::from(ours.halves()) * 100 > u64::from(theirs.halves()) * u64::from(percent)
}

/// The enemies in sight, fighters and armed structures, that can hurt a wave.
pub(crate) fn armed_enemies(sight: Sight<'_>) -> impl Iterator<Item = &SeenUnitView> {
    let others = sight.forces.others.iter();
    others.filter(move |unit| !seen_strength(sight, [*unit]).is_zero())
}

/// The enemy units, armed or not, within the script's defended distance of an own structure.
pub(crate) fn threats(sight: Sight<'_>, strategy: &Strategy) -> Vec<SeenUnitView> {
    let structures: Vec<SimVec2> = sight
        .own()
        .filter(|(_, archetype)| footprint(archetype).is_some())
        .map(|(unit, _)| unit.position)
        .collect();
    let is_near = |unit: &SeenUnitView| {
        structures
            .iter()
            .any(|own| own.distance(unit.position) <= strategy.defend_radius)
    };
    let others = sight.forces.others.iter();
    others
        .filter(|unit| !is_structure(sight, unit) && is_near(unit))
        .copied()
        .collect()
}

pub(crate) fn is_structure(sight: Sight<'_>, unit: &SeenUnitView) -> bool {
    sight
        .archetype(unit.unit_type)
        .is_some_and(|archetype| footprint(archetype).is_some())
}

/// The fighter nearest the group's mean place, whose position is one a unit really holds.
pub(crate) fn middle_of(fighters: &[Fighter]) -> Option<SimVec2> {
    let count = i32::try_from(fighters.len())
        .ok()
        .filter(|&count| count > 0)?;
    let sum = fighters
        .iter()
        .fold(SimVec2::default(), |sum, fighter| sum + fighter.position);
    let mean = sum / count;
    fighters
        .iter()
        .min_by_key(|fighter| (fighter.position.distance_sq(mean), fighter.entity))
        .map(|fighter| fighter.position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strength_is_compared_strictly_and_by_share() {
        let supply = Supply::whole;
        assert!(exceeds(supply(17), 160, supply(10)));
        assert!(!exceeds(supply(16), 160, supply(10)), "equal is not more");
        assert!(exceeds(supply(1), 160, Supply::ZERO));
        assert!(!exceeds(Supply::ZERO, 0, Supply::ZERO));
    }

    #[test]
    fn the_middle_of_a_group_is_where_one_of_it_stands() {
        let at = |id, x| Fighter {
            entity: EntityId(id),
            position: SimVec2::from_i32(x, 0),
            supply: Supply::ONE,
            flies: false,
        };
        assert_eq!(middle_of(&[]), None);
        let group = [at(1, 0), at(2, 4), at(3, 20)];
        assert_eq!(middle_of(&group), Some(SimVec2::from_i32(4, 0)));
    }
}
