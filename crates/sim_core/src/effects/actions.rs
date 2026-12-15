//! The leaf actions of the effect engine: spell damage with its responses (plan D-9), vital
//! changes and order cancellation (D-1).
//!
//! Spell damage is absorbed by a raised barrier first (B-41), then by shields, then by life;
//! armour never applies. A `Damage` of 0 changes nothing but raises its responses. Every spell
//! damage, of 0 too, then shows its caster to the struck unit's owner as its `visibility` says,
//! through the hook a weapon's strike uses, before the responses run, as a weapon's strike
//! records before its retaliation (plan `2026-11-27-launch-and-spell-visibility` D-2).

use crate::combat_resolution::AttackCause;
use crate::SimWorld;
use sim_types::{
    AttackVisibility, AttributeBonuses, DamageResponses, EffectContext, EntityId, ModeDirection,
    SimAngle, SimScalar, SimVec2, UnitOrder, VitalChange,
};

/// `change + change_fraction × current`, clamped to `0..=max`.
fn changed_vital(current: SimScalar, max: SimScalar, change: VitalChange) -> SimScalar {
    current
        .saturating_add(change.change)
        .saturating_add(change.change_fraction.saturating_mul(current))
        .clamp(SimScalar::ZERO, max.max(SimScalar::ZERO))
}

impl SimWorld {
    /// Deals spell damage of `amount` plus the bonus for each of the target's attributes,
    /// records what `visibility` shows of the context's caster to the unit's owner (plan
    /// `2026-11-27-launch-and-spell-visibility` D-2), then raises `responses` against the caster
    /// and from the context's source point (D-9).
    pub(crate) fn apply_spell_damage(
        &mut self,
        unit: EntityId,
        amount: SimScalar,
        bonus: &AttributeBonuses,
        responses: DamageResponses,
        visibility: AttackVisibility,
        context: &EffectContext,
    ) {
        let Some(entity) = self.entities.get_mut(&unit) else {
            return;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        let total = bonus
            .against(arch.attributes)
            .fold(amount, SimScalar::saturating_add);
        // An invulnerable bearer takes nothing (plan `2026-12-15-hellbat-archon-battlecruiser`
        // D-8).
        if total > SimScalar::ZERO && !entity.status_modifiers().invulnerable {
            let dealt = entity
                .barrier
                .absorb(arch.capabilities.barrier.as_ref(), total);
            if dealt < total {
                self.presentation.record_barrier_hit(unit);
            }
            if dealt > SimScalar::ZERO {
                let shield = dealt.min(entity.shields);
                entity.apply_damage(shield, dealt - shield, SimAngle::ZERO);
            }
        }
        self.record_attack_presentation(AttackCause::spell(visibility, context), unit);
        if responses.acquire || responses.flee {
            self.apply_spell_responses(unit, context.caster, context.source_point, responses);
        }
    }

    /// Changes life, shields and energy of `unit`, in that order, each clamped to its maximum.
    pub(crate) fn modify_vitals(&mut self, unit: EntityId, changes: [Option<VitalChange>; 3]) {
        let Some(entity) = self.entities.get_mut(&unit) else {
            return;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        let [life, shields, energy] = changes;
        if let Some(change) = life {
            entity.hp = changed_vital(entity.hp, entity.max_hp, change);
        }
        if let Some(change) = shields {
            entity.shields = changed_vital(entity.shields, arch.max_shields, change);
        }
        if let Some(change) = energy {
            entity.energy = changed_vital(entity.energy, arch.max_energy, change);
        }
    }

    /// Clears the orders, hold, target, route and weapon swing of `unit` (`CEffectCancelOrder`).
    /// A mode channel in progress continues; with `force_unburrow`, a burrowed mode is left at
    /// once (D-8). With `stop_channel` the unit's spell channel ends too, as 5.0.14's
    /// `IssueOrder stop` ends it (plan `2026-12-08-control-spells` D-2): the channel pass of
    /// this tick tears it down. With `restore_plane`, a unit whose mode switch would leave it on
    /// another plane than it holds now is ordered back ([`Self::restore_plane_order`], plan
    /// `2026-12-12-sc2-mechanic-gaps` D-9).
    pub(crate) fn cancel_orders_by_effect(
        &mut self,
        unit: EntityId,
        force_unburrow: bool,
        stop_channel: bool,
        restore_plane: bool,
    ) {
        if stop_channel {
            self.note_channel_end(unit, crate::world::channels::ChannelEnd::Stopped);
        }
        let restore = restore_plane
            .then(|| self.restore_plane_order(unit))
            .flatten();
        self.cancel_orders_and_unburrow(unit, force_unburrow);
        if let Some(order) = restore {
            self.queue_restore_order(unit, order);
        }
    }

    /// The switch that returns `unit` to the stance of the plane it holds now, if the stance its
    /// orders leave it in lies on another plane (plan `2026-12-12-sc2-mechanic-gaps` D-9, Q0216
    /// U-42). The plane it holds is its current stance's mover, the stance it is leaving while a
    /// mode channel runs; it ends in the running channel's result, else its stance. Only a
    /// `SwitchMode` ability whose mode's mover differs from the default stance's is read, so
    /// nothing is issued to a unit whose modes keep its plane, or that already holds the stance.
    fn restore_plane_order(&self, unit: EntityId) -> Option<UnitOrder> {
        use crate::world::mode_switch::switch_parts;
        let entity = self.entities.get(&unit)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let base = arch.default_locomotion().mover_type;
        let held = entity.locomotion(arch).mover_type;
        let mover_of = |mode: &sim_types::UnitModeSpec| {
            mode.locomotion
                .map_or(base, |locomotion| locomotion.mover_type)
        };
        let index = (0_u8..).take(arch.abilities.len()).find(|&index| {
            switch_parts(arch, index).is_some_and(|(_, mode)| mover_of(mode) != base)
        })?;
        let ends_in = match entity
            .pending_ability
            .filter(|_| entity.channeling_remaining_ticks > 0)
        {
            Some((pending, _, _)) => switch_parts(arch, pending).map_or(held, |(_, target)| {
                if entity.active_mode.as_deref() == Some(target.mode_name.as_str()) {
                    base
                } else {
                    mover_of(target)
                }
            }),
            None => held,
        };
        (ends_in != held).then_some(UnitOrder::SwitchMode {
            ability_index: index,
            direction: if held == base {
                ModeDirection::Leave
            } else {
                ModeDirection::Enter
            },
            target: None,
        })
    }

    /// Queues `order` on `unit`, behind the mode channel that runs (D-9, Y5: neither Viking morph
    /// is interruptible); an admission failure is a tick diagnostic.
    fn queue_restore_order(&mut self, unit: EntityId, order: UnitOrder) {
        let Some(entity) = self.entities.get_mut(&unit) else {
            return;
        };
        if let Err(source) = entity.issue_order(order, true) {
            self.tick_diagnostics.push(
                crate::weapon_timing::SimulationDiagnostic::MovementInvariant {
                    tick: sim_types::Tick(self.current_tick),
                    source: crate::movement::MovementInvariant::Admission {
                        entity: unit,
                        source,
                    },
                },
            );
        }
    }

    /// Clears `unit`'s orders as [`Self::cancel_orders_by_effect`] does, leaving a burrowed mode
    /// at once with `force_unburrow`.
    fn cancel_orders_and_unburrow(&mut self, unit: EntityId, force_unburrow: bool) {
        let Some(entity) = self.entities.get_mut(&unit) else {
            return;
        };
        // An effect that cancels the unit's orders ends its cliff jump where it stands (plan
        // `2026-12-10-cliff-walkers-and-jumpers` Amendment 1 C-4: Abduct, Graviton Beam).
        entity.end_cliff_jump();
        entity.cancel_orders_for_effect();
        if !force_unburrow {
            return;
        }
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        let burrowed = entity
            .active_mode
            .as_deref()
            .and_then(|mode| arch.get_mode(mode))
            .is_some_and(|mode| mode.burrowed);
        if burrowed {
            entity.leave_mode(arch);
            entity.velocity = SimVec2::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vital_change_adds_points_and_a_fraction_then_clamps() {
        let ten = SimScalar::from_i32(10);
        let hundred = SimScalar::from_i32(100);
        let change = |change: i32, fraction: SimScalar| VitalChange {
            change: SimScalar::from_i32(change),
            change_fraction: fraction,
        };
        assert_eq!(
            changed_vital(ten, hundred, change(5, SimScalar::ZERO)),
            SimScalar::from_i32(15)
        );
        assert_eq!(
            changed_vital(ten, hundred, change(0, -SimScalar::ONE)),
            SimScalar::ZERO
        );
        assert_eq!(
            changed_vital(ten, hundred, change(0, SimScalar::HALF)),
            SimScalar::from_i32(15)
        );
        assert_eq!(
            changed_vital(ten, hundred, change(500, SimScalar::ZERO)),
            hundred
        );
        assert_eq!(
            changed_vital(ten, hundred, change(-50, SimScalar::ZERO)),
            SimScalar::ZERO
        );
    }
}
