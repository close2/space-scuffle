//! What creep does to the bodies on it and to the structures off it (plan `2026-12-02-creep`
//! D-7, D-9): the speed factor of a ground body standing on creep, and the periodic damage of a
//! structure standing off creep.
//!
//! # Responsibility
//! - [`SimWorld::creep_speed_factor`] is 5.0.14's `SpeedMultiplierCreep`: the archetype's
//!   `creep_speed_multiplier` when the entity moves on the ground and the cell under its
//!   position has creep, else one. The movement phase folds it into its single speed
//!   composition (`SimWorld::motion_entry` in `movement/locomotion.rs`: base and upgrades ×
//!   buffs × creep, then status modifiers), which every movement pipeline reads, Horizon among
//!   them (D-8). Acceleration is not scaled.
//! - `SimWorld::apply_off_creep_damage` is 5.0.14's `ZergBuildingNotOnCreep`: every living
//!   entity whose archetype carries an `off_creep_damage` and whose cell has no creep loses the
//!   spec's amount on each tick that ends one of its periods, under construction too.
//!
//! # How it fits
//! Both read only the true [`super::CreepField`] (creep is neutral, so whoever's source made it
//! counts, an enemy's included) and the archetype's data, never an identity (charter §3.3). The
//! creep phase ([`super::phase`]) runs before movement and ends with the damage step, so both
//! read the creep of their own tick.
//!
//! # Invariants
//! - The speed factor is one for an air body, for a row without a multiplier and off creep; it
//!   is never below one (catalog validation). One bit test per moving ground body with a
//!   multiplier; nothing is allocated or hashed.
//! - The damage period is counted on the world's clock ([`ends_period`]): tick `t` ends a
//!   period `p` when `⌊t / p⌋ > ⌊(t − 1) / p⌋`, in exact fixed point. Off creep a structure
//!   takes one hit per `p` ticks on average and its hits are `⌊p⌋` or `⌈p⌉` ticks apart. No
//!   per-entity state exists, so nothing new is hashed (plan AB-17).
//! - The damage goes through `Entity::apply_damage` with no attacker: no kill credit, no
//!   retaliation, no attack reveal. Shields absorb it first (no shipped carrier has any).

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::movement::MovementLayer;
use crate::world::SimWorld;
use sim_types::{SimAngle, SimScalar};

/// Whether tick `tick` ends a period of `period` ticks counted from tick 0 on the world's
/// clock: whether `⌊tick / period⌋` exceeds `⌊(tick − 1) / period⌋`, computed in the exact raw
/// fixed-point form. Tick 0 ends none. A period below one tick counts as one tick (a loaded
/// catalog has none).
pub(crate) fn ends_period(tick: u32, period: SimScalar) -> bool {
    let raw = i128::from(period.raw()).max(1_i128 << 32);
    let whole = |t: u32| (i128::from(t) << 32) / raw;
    tick > 0 && whole(tick) > whole(tick - 1)
}

impl SimWorld {
    /// The factor creep puts on `entity`'s speed (D-7): `arch.creep_speed_multiplier` when
    /// `arch` moves on the ground layer and the cell holding `entity`'s position (world units)
    /// has creep, else one. `arch` is `entity`'s archetype.
    #[must_use]
    pub fn creep_speed_factor(&self, arch: &UnitArchetype, entity: &Entity) -> SimScalar {
        if arch.creep_speed_multiplier == SimScalar::ONE
            || MovementLayer::from_mover(entity.locomotion(arch).mover_type)
                != MovementLayer::Ground
            || !self.creep.field.has_creep_at(entity.position)
        {
            return SimScalar::ONE;
        }
        arch.creep_speed_multiplier
    }

    /// The off-creep damage step (D-9): each living entity, by id, whose archetype carries an
    /// `off_creep_damage`, whose period ends on this tick and the cell holding whose position
    /// has no creep, loses the spec's amount (hit points), shields first, with no attacker.
    pub(crate) fn apply_off_creep_damage(&mut self) {
        let tick = self.current_tick;
        let catalog = &self.catalog;
        let field = &self.creep.field;
        for entity in self.entities.values_mut() {
            if !entity.is_alive() {
                continue;
            }
            let Some(spec) = catalog
                .get(entity.unit_type_id)
                .ok()
                .and_then(|arch| arch.capabilities.off_creep_damage)
            else {
                continue;
            };
            if !ends_period(tick, spec.period_ticks) || field.has_creep_at(entity.position) {
                continue;
            }
            let shield = spec.amount.min(entity.shields);
            entity.apply_damage(shield, spec.amount - shield, SimAngle::ZERO);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ends_period;
    use sim_types::SimScalar;

    #[test]
    fn a_fractional_period_ends_on_its_exact_ceilings() {
        let period = SimScalar::from_num(5.95);
        let ends: Vec<u32> = (0..40).filter(|&t| ends_period(t, period)).collect();
        // ⌈k · 5.95⌉ for k = 1..=6 in fixed point: 5.95 is stored a hair under, so 6, 12, 18,
        // 24, 30 and 36 ticks, never two within five ticks.
        assert_eq!(ends.len(), 6);
        assert!(ends.windows(2).all(|pair| pair[1] - pair[0] >= 5));
        let hits = (0..5_950_u32).filter(|&t| ends_period(t, period)).count();
        assert!((999..=1_000).contains(&hits), "{hits}");
    }

    #[test]
    fn a_whole_period_ends_on_its_multiples_and_tick_zero_on_none() {
        let period = SimScalar::from_num(4);
        let ends: Vec<u32> = (0..13).filter(|&t| ends_period(t, period)).collect();
        assert_eq!(ends, [4, 8, 12]);
        assert!(!ends_period(0, SimScalar::ONE));
        assert!(ends_period(1, SimScalar::ONE));
        // A period below one tick counts as one tick.
        assert!(ends_period(3, SimScalar::HALF));
    }
}
