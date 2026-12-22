//! Salvage: a structure removes itself for a refund (plan `2026-12-12-sc2-mechanic-gaps` D-1,
//! B-336; 5.0.14's `SalvageEffect` on the Bunker and the Sensor Tower, `voidmulti`
//! AbilData:1851–1862).
//!
//! # Responsibility
//! A `Salvage` ability ([`sim_types::AbilityEffectSpec::Salvage`]) on a completed structure that
//! carries no cargo starts a countdown, [`crate::entity::Entity::salvage_remaining_ticks`], of
//! the spec's `duration_ticks`. While it runs the structure is inert
//! ([`crate::entity::Entity::is_salvaging`]): no order reaches it (command routing drops it, so
//! it casts, loads, unloads, rallies, trains and researches nothing; a queue already running
//! keeps running), nobody boards it, it starts no swing and detects nothing. Damage that lands
//! ends the countdown with no refund (`Entity::apply_damage`, Q0216 U-38). When the countdown
//! runs out the structure's owner gains its refund, each resource's cost times the spec's
//! `refund_fraction`, rounded half up (Q0216 U-37 (b), plan Amendment 1), and the structure is
//! removed by the reap as a cancelled foundation is: no death spawn, no death burst.
//!
//! # How it fits
//! - Admission: `world/abilities.rs` `admit_cast` refuses a `Salvage` cast while the structure
//!   carries a passenger ([`SimWorld::carries_cargo`]), and `world/commands.rs` refuses a command
//!   whose every recipient is so refused with `GameCommandError::CarrierOccupied` (5.0.14
//!   `HasNoCargo`, G3, G4).
//! - The production phase (`world/upkeep.rs`) counts each countdown down during its per-entity
//!   walk ([`count_down_salvage`]), notes the structures whose countdown ran out, and then calls
//!   [`SimWorld::complete_salvages`].
//! - [`SimWorld::salvages`] publishes the tick's completed salvages for the client's feed.
//!
//! # Invariants
//! - A countdown starts only on a completed structure with no cargo and nobody can board it
//!   while it runs, so a salvaged structure never holds a passenger.
//! - Completions are noted and applied in `EntityId` order; the refund is integer arithmetic on
//!   `SimScalar`, so the phase is deterministic.
//! - Nothing here reads a structure's identity: the duration and the refund are data (charter
//!   §3.3).

use crate::entity::Entity;
use crate::SimWorld;
use sim_types::{EntityId, PlayerId, SimScalar, Tick};

/// One structure whose salvage completed (plan `2026-12-12-sc2-mechanic-gaps` §5), for the
/// client's feed. Cleared at the start of every tick.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SalvageRecord {
    /// The tick the structure was removed.
    pub tick: Tick,
    /// The structure.
    pub entity: EntityId,
    /// Its owner, who received the refund.
    pub player: PlayerId,
    /// The refund, `[minerals, gas]`.
    pub refund: [u32; 2],
}

/// `fraction` of `cost`, rounded half up (Q0216 U-37 (b)): 0.75 of 50 is 38. `None` when the
/// product does not fit a `SimScalar`.
#[must_use]
pub fn salvage_share(cost: u32, fraction: SimScalar) -> Option<u32> {
    let whole = SimScalar::from_num(cost)
        .checked_mul(fraction)?
        .checked_add(SimScalar::HALF)?;
    Some(whole.saturating_to_u32())
}

/// Counts `entity`'s salvage down by one tick; `true` on the tick it runs out from 1, when the
/// structure is to be removed with its refund. An entity that is not salvaging, or is dead, is
/// left as it was.
pub(super) fn count_down_salvage(entity: &mut Entity) -> bool {
    if !entity.is_salvaging() || !entity.is_alive() {
        return false;
    }
    entity.salvage_remaining_ticks -= 1;
    entity.salvage_remaining_ticks == 0
}

impl SimWorld {
    /// The salvages that completed in the current tick, in `EntityId` order (plan
    /// `2026-12-12-sc2-mechanic-gaps` §5).
    #[must_use]
    pub fn salvages(&self) -> &[SalvageRecord] {
        &self.production.self_driven.salvage_records
    }

    /// Whether `carrier` holds any passenger (5.0.14 `HasNoCargo` reads the cargo load, G4).
    pub(crate) fn carries_cargo(&self, carrier: EntityId) -> bool {
        self.has_transport_passengers_prevalidated(carrier)
    }

    /// Removes each structure of `salvaged` (noted in `EntityId` order by the upkeep walk) and
    /// pays its owner the refund of its archetype's `Salvage` ability: the structure's life
    /// drops to 0 and it is marked [`Entity::salvaged`], so this tick's reap removes it as it
    /// removes a cancelled foundation, with no death spawn (plan D-1).
    pub(super) fn complete_salvages(&mut self, salvaged: &[EntityId]) {
        for &id in salvaged {
            let Some(entity) = self.entities.get(&id) else {
                continue;
            };
            let refund = self.catalog.get(entity.unit_type_id).ok().and_then(|arch| {
                let spec = arch
                    .abilities
                    .iter()
                    .find_map(|ability| match ability.effect {
                        sim_types::AbilityEffectSpec::Salvage(spec) => Some(spec),
                        _ => None,
                    })?;
                Some([
                    salvage_share(arch.mineral_cost, spec.refund_fraction)?,
                    salvage_share(arch.gas_cost, spec.refund_fraction)?,
                ])
            });
            let owner = entity.owner;
            let refund = refund.unwrap_or([0, 0]);
            if let Some(resources) = self.player_resources.get_mut(owner) {
                resources.minerals = resources.minerals.saturating_add(refund[0]);
                resources.gas = resources.gas.saturating_add(refund[1]);
                self.match_state.note_progress(self.current_tick);
            }
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.hp = SimScalar::ZERO;
                entity.shields = SimScalar::ZERO;
                entity.salvaged = true;
            }
            self.production
                .self_driven
                .salvage_records
                .push(SalvageRecord {
                    tick: Tick(self.current_tick),
                    entity: id,
                    player: owner,
                    refund,
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// U-37 (b): three quarters of 100 is 75, of 50 is 37.5, rounded half up to 38; of 0 is 0.
    #[test]
    fn the_share_rounds_half_up() {
        let fraction = |n: i32, d: i32| SimScalar::from_i32(n) / SimScalar::from_i32(d);
        let three_quarters = fraction(3, 4);
        assert_eq!(salvage_share(100, three_quarters), Some(75));
        assert_eq!(salvage_share(50, three_quarters), Some(38));
        assert_eq!(salvage_share(0, three_quarters), Some(0));
        assert_eq!(salvage_share(1, fraction(1, 4)), Some(0));
        assert_eq!(salvage_share(3, fraction(1, 2)), Some(2));
    }
}
