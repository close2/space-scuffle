//! Leaving a mode by itself: the unburrow autocast (plan `2026-12-12-sc2-mechanic-gaps` D-4;
//! 5.0.14's burrow-ups with `Flags AutoCast`, `AutoCastRange` and `AutoCastFilters`, B-343).
//!
//! # Responsibility
//! Finds, each tick, the units settled in a mode whose [`sim_types::UnitModeSpec::auto_leave`]
//! rule is switched on by their `AutocastSource::LeaveMode` autocast, and starts the leave of
//! each one that an enemy has come near: the same leave a player's switch starts, through the
//! cast pipeline with the leave timing.
//!
//! # How it fits
//! The production phase (`world/upkeep.rs`) notes the candidates during its per-entity walk
//! ([`note_auto_leave`]) and, after the walk and beside the automatic morphs, calls
//! [`SimWorld::leave_modes_by_autocast`], before acquisition. The enemy test reads the visibility
//! acquisition reads (`passes_weapon_filters`: a visible cell, and detection for a concealed
//! unit), against the vision of the previous tick's vision phase, as acquisition's own reads
//! are prepared.
//!
//! # Invariants
//! - Candidates are noted and acted on in `EntityId` order, and the enemy test is a pure
//!   function of the world, so the phase is deterministic.
//! - A unit whose switch is off, that is channelling, hidden, action-locked, carrying orders, or
//!   not in a mode with an `auto_leave` rule, is never noted: a world where no switch is on (every
//!   shipped world: the switches are off at creation) is left untouched and pays one archetype
//!   lookup per unit in a mode.
//! - Nothing here reads a unit, mode or ability identity: the rule, the switch and the leave are
//!   read from data (charter §3.3).

use super::abilities::Caster;
use crate::catalog::UnitCatalog;
use crate::entity::Entity;
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, AutoLeaveSpec, AutocastSource, EntityId, ModeDirection,
    MoverType, ShapeKind,
};

/// Notes `entity` in `out`, with the index of its mode's switch, when it is a living, completed,
/// visible unit settled in a mode with an `auto_leave` rule (no channel, no order, not
/// action-locked) and the `LeaveMode` autocast naming that mode is switched on.
pub(super) fn note_auto_leave(
    entity: &Entity,
    catalog: &UnitCatalog,
    out: &mut Vec<(EntityId, u8)>,
) {
    let Some(mode_name) = entity.active_mode.as_deref() else {
        return;
    };
    if !entity.is_alive()
        || !entity.is_completed
        || entity.is_hidden()
        || entity.channeling_remaining_ticks > 0
        || entity.is_action_locked()
        || !entity.order_queue.is_empty()
    {
        return;
    }
    let Ok(arch) = catalog.get(entity.unit_type_id) else {
        return;
    };
    if arch
        .get_mode(mode_name)
        .and_then(|mode| mode.auto_leave)
        .is_none()
    {
        return;
    }
    let switched_on = arch
        .capabilities
        .autocasts
        .iter()
        .position(
            |spec| matches!(&spec.source, AutocastSource::LeaveMode(name) if name == mode_name),
        )
        .is_some_and(|index| entity.autocast().is_on(index));
    if !switched_on {
        return;
    }
    let switch = arch.abilities.iter().position(|ability| {
        ability.target_kind == AbilityTargetKind::ToggleMode
            && matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name: name } if name == mode_name)
    });
    if let Some(index) = switch.and_then(|index| u8::try_from(index).ok()) {
        out.push((entity.id, index));
    }
}

impl SimWorld {
    /// Starts the leave of each unit of `units` (noted by [`note_auto_leave`], with its switch's
    /// index) that an enemy has come near ([`Self::enemy_near`]), in `EntityId` order, through
    /// the cast pipeline as a player's switch is cast, its orders replaced as by that switch. A
    /// leave the cast's own admission refuses (cooldown, a stance that refuses the switch, no
    /// ground for a placing switch) does not start; nothing else changes.
    pub(super) fn leave_modes_by_autocast(&mut self, units: &[(EntityId, u8)]) {
        for &(id, ability_index) in units {
            if !self.enemy_near(id) {
                continue;
            }
            match self.try_cast_as(
                Caster::Player,
                id,
                ability_index,
                (None, None),
                Some(ModeDirection::Leave),
            ) {
                Ok(true) => {
                    if let Some(entity) = self.entities.get_mut(&id) {
                        entity.replace_orders_after_mode_switch();
                    }
                }
                Ok(false) => {}
                Err(source) => self.report_movement_invariant(source),
            }
        }
    }

    /// Whether a unit that `id`'s mode rule admits is near it (D-4, Q0216 U-39): an enemy of its
    /// owner (another player, not neutral), alive, not hidden, seen by its owner (detected if
    /// concealed), on a plane the rule admits and a structure only if the rule admits
    /// structures, whose edge lies within the rule's range of `id`'s edge.
    // PERFORMANCE RATIONALE:
    // Why: The test runs only for a unit settled in a mode whose leave switch is on, which no
    //      shipped world and no skirmish script turns on (F-G6).
    // What: One walk over the entities per such unit, with the distance compared first.
    // Trade-off: O(N) per switched-on unit instead of a spatial query; the spatial hash is
    //      rebuilt only by acquisition, later in the tick, so it would hold the previous tick's
    //      positions here.
    fn enemy_near(&self, id: EntityId) -> bool {
        let Some(unit) = self.entities.get(&id) else {
            return false;
        };
        let Ok(arch) = self.catalog.get(unit.unit_type_id) else {
            return false;
        };
        let Some(rule) = unit
            .active_mode
            .as_deref()
            .and_then(|mode| arch.get_mode(mode))
            .and_then(|mode| mode.auto_leave)
        else {
            return false;
        };
        self.entities.values().any(|enemy| {
            enemy.owner != unit.owner
                && enemy.owner.slot().is_some()
                && self
                    .catalog
                    .get(enemy.unit_type_id)
                    .is_ok_and(|enemy_arch| {
                        let edge = unit.position.distance(enemy.position)
                            - arch.collision_radius
                            - enemy_arch.collision_radius;
                        edge <= rule.range
                            && admits(
                                rule,
                                enemy.combat_plane(enemy_arch),
                                matches!(enemy_arch.shape, ShapeKind::BuildingDome { .. }),
                            )
                            && Self::passes_weapon_filters(
                                enemy,
                                &self.map,
                                &self.vision_maps,
                                unit.owner,
                            )
                    })
        })
    }
}

/// Whether `rule` admits an enemy on `plane` that is a structure (`structure`) or not.
const fn admits(rule: AutoLeaveSpec, plane: MoverType, structure: bool) -> bool {
    let plane_admitted = match plane {
        MoverType::Air => rule.air,
        _ => rule.ground,
    };
    plane_admitted && (rule.structures || !structure)
}
