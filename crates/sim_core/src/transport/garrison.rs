//! What a loaded garrison threatens (plan `2026-12-09-bunker-garrison` Amendment 1, A1.2; the
//! owner's answer Q0201 U-14 (b)).
//!
//! # Responsibility
//! Owns the per-tick list of carriers whose cargo fires, each with the attributes its
//! passengers' usable weapons can strike on either plane ([`CargoThreat`]), and the lookup
//! that lets enemy target priority rank such a carrier as a threat, as an armed unit ranks.
//!
//! # How it fits
//! Target acquisition (phase 4) rebuilds the list first ([`SimWorld::cargo_threat_entry`],
//! [`SimWorld::finish_garrison_threats`]) while it fills the spatial grid, and [`SimWorld::threatens`](crate::SimWorld::threatens) reads
//! it ([`SimWorld::cargo_threatens`]) for every candidate that acquisition (phase 4) and
//! movement's engagement frontier (phase 5) rank. Both readers run after the rebuild in every
//! tick, so the list always describes the tick's cargo; it is derived from hashed state and
//! never hashed itself.
//!
//! # Invariants
//! - An entry exists exactly for each carrier with at least one passenger that fires from
//!   cargo and has a usable weapon on some plane (a melee-only passenger silenced by the
//!   garrison adds nothing), sorted by carrier id with one entry per carrier.
//! - With no such carrier the list is empty and the lookup is one length test, so a world
//!   without a loaded garrison pays nothing per candidate.

use crate::entity::Entity;
use crate::SimWorld;
use sim_types::{AttributeFlags, EntityId, MoverType};

/// The attributes a carrier's firing cargo can strike, per plane of the unit choosing a target
/// (5.0.14: a unit that has a weapon able to target the chooser is a threat to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CargoThreat {
    /// Attributes some passenger's usable weapon against ground units targets.
    ground: AttributeFlags,
    /// Attributes some passenger's usable weapon against air units targets.
    air: AttributeFlags,
}

impl CargoThreat {
    /// The threat of one passenger, `entity` of archetype `arch`: an archetype that is always
    /// a threat threatens every attribute on both planes; otherwise each plane's usable weapon
    /// in the passenger's stance gives its target flags. `None` when it threatens nothing.
    fn of(entity: &Entity, arch: &crate::UnitArchetype) -> Option<Self> {
        if arch.always_a_threat {
            return Some(Self {
                ground: AttributeFlags::all(),
                air: AttributeFlags::all(),
            });
        }
        let flags = |plane| {
            arch.weapon_in_stance(plane, entity.stance_weapons(arch))
                .filter(|weapon| entity.weapon_usable(weapon))
                .map_or(AttributeFlags::empty(), |weapon| weapon.target_flags)
        };
        let threat = Self {
            ground: flags(MoverType::Ground),
            air: flags(MoverType::Air),
        };
        (!threat.ground.is_empty() || !threat.air.is_empty()).then_some(threat)
    }

    /// Whether a chooser with `attributes` on `plane` is a legal target of this cargo.
    fn reaches(self, plane: MoverType, attributes: AttributeFlags) -> bool {
        let flags = match plane {
            MoverType::Air => self.air,
            _ => self.ground,
        };
        flags.intersects(attributes)
    }

    /// The union of two threats.
    fn union(self, other: Self) -> Self {
        Self {
            ground: self.ground | other.ground,
            air: self.air | other.air,
        }
    }
}

impl SimWorld {
    /// The tick's entry for hidden unit `entity`, if it fires from cargo and threatens anything:
    /// its carrier and its [`CargoThreat`]. Acquisition calls it for every hidden unit while it
    /// fills the spatial grid, so the list costs one predicate per hidden unit and nothing per
    /// visible one.
    pub(crate) fn cargo_threat_entry(
        catalog: &crate::UnitCatalog,
        entity: &Entity,
    ) -> Option<(EntityId, CargoThreat)> {
        if !entity.fires_from_cargo() {
            return None;
        }
        let carrier = entity.transport_carrier()?;
        let arch = catalog.get(entity.unit_type_id).ok()?;
        CargoThreat::of(entity, arch).map(|threat| (carrier, threat))
    }

    /// The unit the shots and strikes of `attacker` are presented as coming from: its carrier
    /// while it fires from cargo (plan `2026-12-09-bunker-garrison` D-11: the shot leaves the
    /// dome's rim and names the Bunker, and a struck player's reveal and snapshot are of the
    /// Bunker), else `attacker` itself, also when it no longer exists.
    pub(crate) fn presented_attacker(&self, attacker: EntityId) -> EntityId {
        self.entities
            .get(&attacker)
            .filter(|entity| entity.fires_from_cargo())
            .and_then(Entity::transport_carrier)
            .unwrap_or(attacker)
    }

    // PERFORMANCE RATIONALE:
    // Why: every ranked candidate asks whether it is a loaded garrison, in the hottest loop of
    // acquisition (A1.2 must not add a scan of the candidate's cargo there).
    // What: the passengers are gathered once per tick into a list sorted by carrier, merged to
    // one entry each, which a candidate looks up by binary search.
    // Trade-off: one sort of a list as long as the firing passengers (usually empty) per tick
    // for an O(log k) lookup per candidate, k the loaded garrisons.
    /// Sorts the tick's list by carrier and merges each carrier's passengers into one entry.
    pub(crate) fn finish_garrison_threats(&mut self) {
        let threats = &mut self.transport.garrison_threats;
        if threats.len() < 2 {
            return;
        }
        threats.sort_unstable_by_key(|&(carrier, _)| carrier);
        threats.dedup_by(|later, kept| {
            if later.0 == kept.0 {
                kept.1 = kept.1.union(later.1);
                true
            } else {
                false
            }
        });
    }

    /// Whether `candidate` is a carrier whose cargo fires this tick with a weapon that can
    /// target a chooser with `attributes` on `plane` (A1.2): such a carrier ranks as a threat.
    pub(crate) fn cargo_threatens(
        &self,
        candidate: EntityId,
        plane: MoverType,
        attributes: AttributeFlags,
    ) -> bool {
        let threats = &self.transport.garrison_threats;
        !threats.is_empty()
            && threats
                .binary_search_by_key(&candidate, |&(carrier, _)| carrier)
                .is_ok_and(|index| threats[index].1.reaches(plane, attributes))
    }
}

#[cfg(test)]
mod tests {
    use super::CargoThreat;
    use sim_types::{AttributeFlags, MoverType};

    #[test]
    fn a_threat_reaches_only_the_attributes_of_its_plane() {
        let threat = CargoThreat {
            ground: AttributeFlags::BIOLOGICAL,
            air: AttributeFlags::empty(),
        };
        assert!(threat.reaches(MoverType::Ground, AttributeFlags::BIOLOGICAL));
        assert!(!threat.reaches(MoverType::Ground, AttributeFlags::MECHANICAL));
        assert!(!threat.reaches(MoverType::Air, AttributeFlags::BIOLOGICAL));
        let both = threat.union(CargoThreat {
            ground: AttributeFlags::empty(),
            air: AttributeFlags::MECHANICAL,
        });
        assert!(both.reaches(MoverType::Air, AttributeFlags::MECHANICAL));
        assert!(both.reaches(MoverType::Ground, AttributeFlags::BIOLOGICAL));
    }
}
