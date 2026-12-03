//! What creep does to the bodies on it (plan `2026-12-02-creep` D-7): the speed factor of a
//! ground body standing on creep.
//!
//! # Responsibility
//! [`SimWorld::creep_speed_factor`] is 5.0.14's `SpeedMultiplierCreep`: the archetype's
//! `creep_speed_multiplier` when the entity moves on the ground and the cell under its position
//! has creep, else one. The movement phase folds it into its single speed composition
//! (`SimWorld::motion_entry` in `movement/locomotion.rs`: base and upgrades × buffs × creep,
//! then status modifiers), which every movement pipeline reads, Horizon among them (D-8).
//! Acceleration is not scaled.
//!
//! # How it fits
//! It reads only the true [`super::CreepField`] (creep is neutral, so whoever's source made it
//! counts, an enemy's included) and the archetype's data, never an identity (charter §3.3). The
//! creep phase runs before movement, so a body reads the creep of its own tick.
//!
//! # Invariants
//! - The factor is one for an air body, for a row without a multiplier and off creep; it is
//!   never below one (catalog validation).
//! - One bit test per moving ground body with a multiplier; nothing is allocated or hashed.

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::movement::MovementLayer;
use crate::world::SimWorld;
use sim_types::SimScalar;

impl SimWorld {
    /// The factor creep puts on `entity`'s speed (D-7): `arch.creep_speed_multiplier` when
    /// `arch` moves on the ground layer and the cell holding `entity`'s position (world units)
    /// has creep, else one. `arch` is `entity`'s archetype.
    #[must_use]
    pub fn creep_speed_factor(&self, arch: &UnitArchetype, entity: &Entity) -> SimScalar {
        if arch.creep_speed_multiplier == SimScalar::ONE
            || MovementLayer::from_mover(arch.mover_type) != MovementLayer::Ground
            || !self.creep.field.has_creep_at(entity.position)
        {
            return SimScalar::ONE;
        }
        arch.creep_speed_multiplier
    }
}
