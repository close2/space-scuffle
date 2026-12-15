//! A zoned mode's circle on the ground (plan `2026-12-08-liberator-defender-viking-landing`
//! D-3, B-27: 5.0.14's Defender Mode), with its periodic search, its marks and its break delay
//! (plan `2026-12-14-morph-sections` D-3, D-4, B-332).
//!
//! # Responsibility
//! Owns the rules a mode's [`ModeZoneSpec`] adds to a unit: which targets its weapons may take
//! ([`SimWorld::zone_admits`]: those its searches marked), when the zone searches, marks and
//! ends ([`SimWorld::hold_mode_zones`]: the leash, a displacement, carriage, then the break
//! delay) and the vision the point gives its owner ([`SimWorld::zone_reveal`]). The point
//! itself is the hashed `Entity::mode_zone` and the search state the hashed
//! `Entity::zone_marks` ([`ZoneMarks`]), both set when the entering channel starts and cleared
//! when the leaving one starts (`abilities.rs`).
//!
//! # How it fits
//! Acquisition, the explicit attack's continuation and the weapon's launch read
//! [`SimWorld::zone_admits`]; upkeep calls [`SimWorld::hold_mode_zones`] after the effect engine,
//! so an Abduct cast this tick ends the zone on the tick its displacement starts. Upkeep runs
//! before the same tick's weapons, so a search at tick t is read by tick t's launches (plan
//! `2026-12-14-morph-sections` V-5 note). Vision adds the reveal as a second source of the unit.
//!
//! # Invariants
//! - A unit whose active mode has no zone is never restricted here: one `Option` test.
//! - A zoned unit shoots only while its mode has settled (no channel) and at a target its
//!   searches marked whose mark still runs. Position and the filter are read only by a search
//!   (5.0.14's `LiberatorAGTargets` validator reads the mark alone).
//! - `zone_marks` is `Some` exactly while `mode_zone` is; its marks are in ascending id, each
//!   with a positive remaining count, at most one per unit (5.0.14 `MaxStackCountPerCaster 1`).
//! - A search runs every `period_ticks` from `delay_ticks + period_ticks` countdowns after the
//!   entering channel starts, counted as the channel's own countdown is, while the zone holds.
//!   Once it breaks it neither searches nor reveals, and its leaving channel starts
//!   `break_delay_ticks` later.

use crate::catalog::UnitArchetype;
use crate::effects::filter::passes_filter;
use crate::entity::Entity;
use crate::movement::math::within_distance;
use crate::SimWorld;
use sim_types::{
    AbilitySource, EffectContext, EffectTarget, EntityId, ModeZoneSpec, SimScalar, SimVec2,
    ZoneSampling,
};

/// A zoned unit's search clock and the units its searches marked (plan
/// `2026-12-14-morph-sections` D-3, D-4; 5.0.14's `LiberatorTargetMorphPersistent` and its
/// hidden buff `LiberatorTargetMorphAGAttackable`, kept on the caster rather than the targets).
/// Hashed. Counts are ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneMarks {
    /// Countdowns until the next search; counts down while the zone holds.
    pub search_in: u16,
    /// Countdowns until the leaving channel starts once the zone broke; `None` while it holds.
    pub break_in: Option<u16>,
    /// Units the searches marked, ascending id, each with the mark's remaining countdowns
    /// (positive). A mark admits its unit as a target while it runs.
    pub marks: Vec<(EntityId, u16)>,
}

impl ZoneMarks {
    /// The state of a zone whose entering channel starts now: its first search falls
    /// `delay_ticks + period_ticks` countdowns later (the creation delay, then one period: Q0219
    /// U-55), and nothing is marked.
    #[must_use]
    pub fn new(sampling: ZoneSampling) -> Self {
        Self {
            search_in: sampling.delay_ticks.saturating_add(sampling.period_ticks),
            break_in: None,
            marks: Vec::new(),
        }
    }

    /// Whether `id` bears a running mark.
    #[must_use]
    pub fn marks(&self, id: EntityId) -> bool {
        self.marks
            .binary_search_by_key(&id, |&(marked, _)| marked)
            .is_ok()
    }

    /// Marks `id` for `ticks`, refreshing a mark it already bears (one per caster).
    fn mark(&mut self, id: EntityId, ticks: u16) {
        match self.marks.binary_search_by_key(&id, |&(marked, _)| marked) {
            Ok(index) => {
                if let Some(entry) = self.marks.get_mut(index) {
                    entry.1 = ticks;
                }
            }
            Err(index) => self.marks.insert(index, (id, ticks)),
        }
    }

    /// Counts every mark down by one countdown and drops those that run out.
    fn age(&mut self) {
        self.marks.retain_mut(|(_, left)| {
            *left = left.saturating_sub(1);
            *left > 0
        });
    }
}

/// What the zone's break test found for one unit this tick (plan `2026-12-14-morph-sections`
/// D-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoneHold {
    /// The zone holds.
    Holds,
    /// The zone no longer holds; its unit can still leave its mode by itself.
    Breaks,
    /// The unit is dead or hidden: it loses its zone now and starts no channel.
    Lost,
}

/// The zone of `entity`'s active mode, if that mode has one. `arch` must be `entity`'s.
pub(crate) fn active_zone<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
) -> Option<&'a ModeZoneSpec> {
    let mode = entity.active_mode.as_deref()?;
    arch.get_mode(mode)?.zone.as_ref()
}

impl SimWorld {
    /// Whether `attacker` (of archetype `arch`) may target `target` by its zone: always for a
    /// unit whose active mode has no zone; for a zoned one only once its mode has settled (no
    /// channel runs) and while `target` bears a running mark of its searches (plan
    /// `2026-12-14-morph-sections` D-3, rule 7: 5.0.14 `LiberatorAGTargets`). The target's
    /// position and the zone's filter were judged by the search that marked it.
    #[must_use]
    pub fn zone_admits(&self, attacker: &Entity, arch: &UnitArchetype, target: &Entity) -> bool {
        if active_zone(attacker, arch).is_none() {
            return true;
        }
        attacker.channeling_remaining_ticks == 0
            && attacker
                .zone_marks
                .as_ref()
                .is_some_and(|zone| zone.marks(target.id))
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
    /// 5.0.14 `RevealRadius 5.5` with `Unfog`): its zone's point while it is set and has not
    /// broken (the reveal belongs to the persistent the break destroys: plan
    /// `2026-12-14-morph-sections` D-4), by the zone of the mode it is in or entering, when that
    /// zone has a reveal radius.
    #[must_use]
    pub(crate) fn zone_reveal(
        entity: &Entity,
        arch: &UnitArchetype,
    ) -> Option<(SimVec2, SimScalar)> {
        let point = entity.mode_zone?;
        if entity
            .zone_marks
            .as_ref()
            .is_some_and(|zone| zone.break_in.is_some())
        {
            return None;
        }
        let zone = entity.settled_mode(arch)?.zone.as_ref()?;
        zone.reveal_radius.map(|radius| (point, radius))
    }

    /// Holds every zone for one tick, visiting zoned units in id order (plan D-3, plan
    /// `2026-12-14-morph-sections` D-3, D-4): each unit's marks count down; a zone that no
    /// longer holds (5.0.14 `LiberatorMorphValidatorCombine`: the unit is carried or hidden, or
    /// it is in its zoned mode, settled, and more than the zone's leash from the point or under
    /// a displacement such as Abduct) starts its break delay, after which the point is cleared
    /// and the unit starts its leaving channel; a zone that holds searches when its clock runs
    /// out. A dead or hidden unit loses its zone at once, with no channel.
    // PERFORMANCE RATIONALE:
    // Why: Upkeep runs every tick and almost no unit holds a zone.
    // What: The zoned units are found by resuming an ordered range scan after the last one
    //   visited, rather than by collecting their ids into a list first.
    // Trade-off: A lookup per zoned unit, against no allocation in any tick.
    pub(crate) fn hold_mode_zones(&mut self) {
        let mut from = EntityId(0);
        loop {
            let Some(id) = self
                .entities
                .range(from..)
                .find(|(_, entity)| entity.zone_marks.is_some())
                .map(|(&id, _)| id)
            else {
                return;
            };
            self.hold_mode_zone(id);
            let Some(next) = id.0.checked_add(1) else {
                return;
            };
            from = EntityId(next);
        }
    }

    /// One tick of the zone of unit `id`, which holds `zone_marks` (see
    /// [`Self::hold_mode_zones`]).
    fn hold_mode_zone(&mut self, id: EntityId) {
        let Some(mut state) = self
            .entities
            .get_mut(&id)
            .and_then(|entity| entity.zone_marks.take())
        else {
            return;
        };
        let Some((hold, sampling, break_delay_ticks)) = self.zone_hold(id) else {
            // No point or no zoned stance: the state has nothing to describe.
            self.break_mode_zone(id);
            return;
        };
        state.age();
        let breaking = match (hold, state.break_in) {
            (ZoneHold::Lost, _) => None,
            (_, Some(left)) => Some(left.saturating_sub(1)),
            (ZoneHold::Breaks, None) => Some(break_delay_ticks),
            (ZoneHold::Holds, None) => {
                state.search_in = state.search_in.saturating_sub(1);
                if state.search_in == 0 {
                    self.search_zone(id, &mut state);
                    state.search_in = sampling.period_ticks;
                }
                self.restore_zone_marks(id, state);
                return;
            }
        };
        match breaking {
            Some(left) if left > 0 => {
                state.break_in = Some(left);
                self.restore_zone_marks(id, state);
            }
            _ => self.break_mode_zone(id),
        }
    }

    /// Puts the zone state of unit `id` back after a tick of [`Self::hold_mode_zone`].
    fn restore_zone_marks(&mut self, id: EntityId, state: ZoneMarks) {
        if let Some(entity) = self.entities.get_mut(&id) {
            entity.zone_marks = Some(state);
        }
    }

    /// Whether the zone of unit `id` holds this tick, with the sampling and break delay of its
    /// zone (that of the stance it is in or entering); `None` when the unit has no point or no
    /// zoned stance.
    fn zone_hold(&self, id: EntityId) -> Option<(ZoneHold, ZoneSampling, u16)> {
        let entity = self.entities.get(&id)?;
        let point = entity.mode_zone?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let zone = entity.settled_mode(arch)?.zone.as_ref()?;
        let settled_zone =
            active_zone(entity, arch).filter(|_| entity.channeling_remaining_ticks == 0);
        let hold = if entity.is_hidden() || !entity.is_alive() {
            ZoneHold::Lost
        } else if settled_zone.is_some_and(|settled| {
            entity.displacement.is_some()
                || !within_distance(entity.position, point, i128::from(settled.leash.raw()))
        }) {
            ZoneHold::Breaks
        } else {
            ZoneHold::Holds
        };
        Some((hold, zone.sampling, zone.break_delay_ticks))
    }

    /// The search of the zone of unit `id` around its point (5.0.14
    /// `LiberatorTargetMorphSearchArea`): marks, or refreshes to `mark_ticks`, every unit that
    /// passes the zone's filter (judged against its stance plane) with its centre within the
    /// zone's radius of the point (the effect engine's `Search` reach), in id order.
    fn search_zone(&self, id: EntityId, state: &mut ZoneMarks) {
        let Some(caster) = self.entities.get(&id) else {
            return;
        };
        let (Some(point), Ok(arch)) = (caster.mode_zone, self.catalog.get(caster.unit_type_id))
        else {
            return;
        };
        let Some(zone) = caster
            .settled_mode(arch)
            .and_then(|mode| mode.zone.as_ref())
        else {
            return;
        };
        let Some(filter) = self.catalog.spells().resolve_filter(&zone.filter) else {
            return;
        };
        let reach = i128::from(zone.radius.raw());
        for target in self.entities.values() {
            if !within_distance(point, target.position, reach) {
                continue;
            }
            let context = EffectContext {
                owner: caster.owner,
                caster: Some(caster.id),
                ability: AbilitySource {
                    unit_type: caster.unit_type_id,
                    ability: 0,
                },
                origin: point,
                source_point: caster.position,
                target: EffectTarget::Unit(target.id),
                cast_point: None,
            };
            if passes_filter(
                filter,
                &context,
                target,
                (&self.catalog, &self.effects, &self.entities),
            ) {
                state.mark(target.id, zone.sampling.mark_ticks);
            }
        }
    }
}
