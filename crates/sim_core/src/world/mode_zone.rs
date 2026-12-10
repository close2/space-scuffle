//! A zoned mode's circle on the ground (plan `2026-12-08-liberator-defender-viking-landing`
//! D-3, B-27: 5.0.14's Defender Mode).
//!
//! # Responsibility
//! Owns the rules a mode's [`ModeZoneSpec`] adds to a unit: which targets its weapons may take
//! ([`SimWorld::zone_admits`]), when the zone ends ([`SimWorld::hold_mode_zones`]: the leash, a
//! displacement, carriage) and the vision the point gives its owner
//! ([`SimWorld::zone_reveal`]). The point itself is the hashed `Entity::mode_zone`, set when
//! the entering channel starts and cleared when the leaving one starts (`abilities.rs`).
//!
//! # How it fits
//! Acquisition, the explicit attack's continuation and the weapon's launch read
//! [`SimWorld::zone_admits`]; upkeep calls [`SimWorld::hold_mode_zones`] after the effect engine,
//! so an Abduct cast this tick ends the zone on the tick its displacement starts; vision adds the
//! reveal as a second source of the unit.
//!
//! # Invariants
//! - A unit whose active mode has no zone is never restricted here: one `Option` test.
//! - A zoned unit shoots only while its mode has settled (no channel), its point is set, and
//!   the target passes the zone's filter and has its centre within the radius of the point.
//! - The 5.0.14 search every 0.25 s and its 0.3125 s mark are a containment test at each read
//!   (minor deviation B-332); nothing here keeps per-target state.

use crate::catalog::UnitArchetype;
use crate::effects::filter::passes_filter;
use crate::entity::Entity;
use crate::movement::math::within_distance;
use crate::SimWorld;
use sim_types::{
    AbilitySource, EffectContext, EffectTarget, EntityId, ModeZoneSpec, SimScalar, SimVec2,
};

/// The zone of `entity`'s active mode, if that mode has one. `arch` must be `entity`'s.
pub(crate) fn active_zone<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
) -> Option<&'a ModeZoneSpec> {
    let mode = entity.active_mode.as_deref()?;
    arch.get_mode(mode)?.zone.as_ref()
}

impl SimWorld {
    /// Whether `attacker` (of archetype `arch`) may target `target` by its zone (plan D-3):
    /// always for a unit whose active mode has no zone; for a zoned one only once its mode has
    /// settled (no channel runs), while its point is set, for a target that passes the zone's
    /// filter (judged against the target's plane in its stance) and whose centre lies within the
    /// zone's radius of the point (the effect engine's `Search` reach).
    #[must_use]
    pub fn zone_admits(&self, attacker: &Entity, arch: &UnitArchetype, target: &Entity) -> bool {
        let Some(zone) = active_zone(attacker, arch) else {
            return true;
        };
        let Some(point) = attacker.mode_zone else {
            return false;
        };
        if attacker.channeling_remaining_ticks > 0
            || !within_distance(point, target.position, i128::from(zone.radius.raw()))
        {
            return false;
        }
        let Some(filter) = self.catalog.spells().resolve_filter(&zone.filter) else {
            return false;
        };
        let context = EffectContext {
            owner: attacker.owner,
            caster: Some(attacker.id),
            ability: AbilitySource {
                unit_type: attacker.unit_type_id,
                ability: 0,
            },
            origin: point,
            source_point: attacker.position,
            target: EffectTarget::Unit(target.id),
        };
        passes_filter(
            filter,
            &context,
            target,
            (&self.catalog, &self.effects, &self.entities),
        )
    }

    /// Whether the unit `attacker_id` may target `target_id` by its zone ([`Self::zone_admits`]);
    /// `false` when either is missing.
    #[must_use]
    pub(crate) fn zone_admits_ids(&self, attacker_id: EntityId, target_id: EntityId) -> bool {
        let (Some(attacker), Some(target)) = (
            self.entities.get(&attacker_id),
            self.entities.get(&target_id),
        ) else {
            return false;
        };
        self.catalog
            .get(attacker.unit_type_id)
            .is_ok_and(|arch| self.zone_admits(attacker, arch, target))
    }

    /// The point and radius `entity` (of archetype `arch`) reveals to its owner (plan D-3,
    /// 5.0.14 `RevealRadius 5.5` with `Unfog`): its zone's point while it is set, by the zone of
    /// the mode it is in or entering, when that zone has a reveal radius.
    #[must_use]
    pub(crate) fn zone_reveal(
        entity: &Entity,
        arch: &UnitArchetype,
    ) -> Option<(SimVec2, SimScalar)> {
        let point = entity.mode_zone?;
        let zone = entity.settled_mode(arch)?.zone.as_ref()?;
        zone.reveal_radius.map(|radius| (point, radius))
    }

    /// Ends every zone that no longer holds (plan D-3, 5.0.14 `LiberatorMorphValidatorCombine`):
    /// the unit is carried or hidden, or it is in its zoned mode (settled) and more than the
    /// zone's leash from the point or under a displacement (Abduct). The point is cleared and
    /// the unit starts its leaving channel on the same tick (5.0.14 waits 0.125 s: minor
    /// deviation B-332). Visits units in id order.
    pub(crate) fn hold_mode_zones(&mut self) {
        // Empty in every tick no zone breaks, so it allocates only when one does.
        let mut broken = Vec::new();
        for entity in self.entities.values() {
            let Some(point) = entity.mode_zone else {
                continue;
            };
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let settled_zone =
                active_zone(entity, arch).filter(|_| entity.channeling_remaining_ticks == 0);
            let breaks = entity.is_hidden()
                || !entity.is_alive()
                || settled_zone.is_some_and(|zone| {
                    entity.displacement.is_some()
                        || !within_distance(entity.position, point, i128::from(zone.leash.raw()))
                });
            if breaks {
                broken.push(entity.id);
            }
        }
        for id in broken {
            self.break_mode_zone(id);
        }
    }
}
