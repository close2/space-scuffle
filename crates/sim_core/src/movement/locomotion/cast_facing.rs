//! Cast facing: a caster turns its hull to bring its target within the ability's arc before the
//! cast starts (plan `2026-12-14-cast-facing` D-2, B-367; `StarCraft` II 5.0.14's `Arc` of a
//! `CAbilEffect` ability).
//!
//! # Responsibility
//! Owns the one test that gates the start of a targeted effect cast, of a teleport aimed at a
//! point and of a switch into a zoned mode on the caster's heading: after this tick's hull turn towards the target, the target must
//! bear within half the ability's `facing_arc_deg` ([`cast_facing`]). It also owns which casts the
//! test reads ([`SimWorld::cast_facing_of`]), the command phase's question whether a caster
//! already faces its target with no turn ([`SimWorld::faces_cast_now`]), and the deferral of a
//! teleport whose caster does not face its point to the movement phase
//! ([`SimWorld::defers_unfaced_teleport`], Amendment 1).
//!
//! # How it fits
//! A child of [`super`], the locomotion module. The movement phase's three places that start a
//! cast in range (`start_cast`, reached by the walking `CastAbility` arm and by `switch_motion`,
//! and `anchored_front_cast`) ask [`cast_facing`] with the hull budget the motion commit will
//! spend this tick, so the heading the gate predicts is the heading the commit makes (P-7). A
//! caster that does not yet face commits its stand or glide with the bearing as its heading and
//! keeps the order at the front; one that faces after the turn casts on the same tick, its
//! halting turn applied just before the attempt. Admission (`admit_cast`) never reads the heading.
//!
//! # Invariants
//! - No state of its own: progress is the hashed heading, the order is the hashed front order,
//!   and the arc is catalog data. The test reads only the caster, its target and the catalog.
//! - An unrestricted arc (360° or more) and an ability the gate does not read give no turn and
//!   always face, so such casts start exactly as before the gate (the identity of WP2).
//! - A target that already bears within the arc gives no turn; a target at the caster's centre
//!   faces every heading (Q0220 U-62).
//! - Angles are binary angle units (65 536 per turn); budgets are binary units per tick.

use super::MotionEntry;
use crate::entity::Entity;
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, EntityId, ModeDirection, SimAngle, SimScalar, SimVec2,
};

/// What the gate needs of one cast: the bearing from the caster's centre to its target, `None`
/// when the target lies at the caster's centre, and half the ability's arc, binary angle units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CastFacing {
    /// The direction from the caster's centre to the target unit's centre or the target point.
    pub(super) bearing: Option<SimAngle>,
    /// The greatest deviation of the bearing from the heading the cast admits
    /// ([`SimAngle::half_arc`] of the ability's `facing_arc_deg`).
    pub(super) half_arc: SimAngle,
}

/// Whether a caster heading `heading`, turning its hull by at most `budget` binary units towards
/// the target of `facing` this tick, faces its cast: returns the heading after the turn and
/// whether the target then bears within the half arc (plan `2026-12-14-cast-facing` D-2,
/// §2.2 rule 3). A target already within the arc, or at the caster's centre, gives no turn.
pub(super) fn cast_facing(heading: SimAngle, facing: CastFacing, budget: u16) -> (SimAngle, bool) {
    let Some(bearing) = facing.bearing else {
        return (heading, true);
    };
    let within = |angle: SimAngle| angle.diff(bearing).unsigned_abs() <= facing.half_arc.raw();
    if within(heading) {
        return (heading, true);
    }
    let after = heading.rotate_towards(bearing, budget);
    (after, within(after))
}

/// The hull budget a caster's motion commit spends this tick, binary units: the moving rate
/// `turn_rate` when the committed position differs from where the caster stands, else what is
/// left of this tick's budget (`MotionProposal::commit`, plan `2026-11-05-turn-before-move` D-10).
pub(super) fn commit_budget(entry: MotionEntry, actor: &Entity, position: SimVec2) -> u16 {
    if position == actor.position {
        actor.hull_turn_budget
    } else {
        entry.turn_rate
    }
}

impl SimWorld {
    /// The facing test of `actor`'s cast of the ability at `ability_index` aimed at `target_pos`
    /// or `target_entity`, a mode switch in `switch`'s direction when it is one: `None` when the
    /// gate does not read this cast (plan `2026-12-14-cast-facing` D-1, D-2). The gate reads a
    /// targeted effect cast (an effect tree aimed at a point or a unit), a teleport aimed at a
    /// point (Amendment 1) and a switch into a zoned mode with its point, and only with a
    /// restricted arc, below 360°. The bearing is taken to
    /// the target unit's centre while it exists, else to the target point; with neither the
    /// cast is not gated, and admission decides it.
    pub(super) fn cast_facing_of(
        &self,
        actor: &Entity,
        (ability_index, target_pos, target_entity): (u8, Option<SimVec2>, Option<EntityId>),
        switch: Option<ModeDirection>,
    ) -> Option<CastFacing> {
        let ability = self.cast_ability(actor, ability_index)?;
        let gated = match (&ability.effect, switch) {
            // A healer faces its target before it commits (plan `2026-12-16-heal-and-repair`
            // D-5, 5.0.14 `MedivacHeal`'s `Arc`).
            (AbilityEffectSpec::Effect(_) | AbilityEffectSpec::Healer(_), None) => {
                ability.is_targeted_cast()
            }
            (AbilityEffectSpec::BlinkTeleport { .. }, None) => ability.is_point_teleport(),
            (AbilityEffectSpec::SwitchMode { .. }, Some(direction)) => {
                self.catalog.get(actor.unit_type_id).is_ok_and(|arch| {
                    crate::world::mode_switch::approaches_point(arch, ability_index, direction)
                })
            }
            _ => false,
        };
        let half_arc = SimAngle::half_arc(ability.facing_arc_deg);
        if !gated || half_arc == SimAngle::DEG_180 {
            return None;
        }
        let point = target_entity
            .and_then(|id| self.entities.get(&id))
            .map(|target| target.position)
            .or(target_pos)?;
        let offset = point - actor.position;
        let bearing =
            (offset.length_sq() > SimScalar::EPSILON).then(|| SimAngle::atan2(offset.y, offset.x));
        Some(CastFacing { bearing, half_arc })
    }

    /// Whether `id` already faces its cast of the ability at `ability_index` aimed at
    /// `target_pos` or `target_entity`, with no turn: the command phase casts at once only then
    /// (plan `2026-12-14-cast-facing` D-2); otherwise the movement phase of the same tick turns
    /// the caster. `true` for a cast the gate does not read and for an absent caster.
    pub(crate) fn faces_cast_now(
        &self,
        id: EntityId,
        ability_index: u8,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) -> bool {
        let Some(actor) = self.entities.get(&id) else {
            return true;
        };
        self.cast_facing_of(actor, (ability_index, target_pos, target_entity), None)
            .is_none_or(|facing| cast_facing(actor.heading, facing, 0).1)
    }

    /// Defers the non-queued teleport of `id` aimed at `target_pos` (the ability at
    /// `ability_index`) to the movement phase when the caster does not already face the point
    /// (plan `2026-12-14-cast-facing` Amendment 1): the cast order goes to the front of the
    /// caster's queue, ahead of the orders it keeps, and the movement phase of the same tick
    /// turns the caster and teleports it once it faces, then pops the order, so the caster
    /// resumes what it did, as after a teleport cast at once. Returns whether it deferred;
    /// `false` (the command phase teleports at once, as before the gate) for any other ability,
    /// for a caster that faces, and for one that takes no order (loaded or inside a
    /// foundation).
    pub(crate) fn defers_unfaced_teleport(
        &mut self,
        id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
    ) -> bool {
        let teleport = self
            .entities
            .get(&id)
            .and_then(|actor| self.cast_ability(actor, ability_index))
            .is_some_and(AbilitySpec::is_point_teleport);
        if !teleport || self.faces_cast_now(id, ability_index, (target_pos, None)) {
            return false;
        }
        self.entities
            .get_mut(&id)
            .is_some_and(|actor| actor.issue_cast_at_front(ability_index, target_pos))
    }
}

#[cfg(test)]
mod tests {
    use super::{cast_facing, CastFacing};
    use sim_types::{SimAngle, SimScalar};

    /// 55.99° per tick, the hull rate of the High Templar analogue, binary units.
    const RATE: u16 = 10_193;

    fn facing(bearing_deg: i32, arc_deg: i32) -> CastFacing {
        CastFacing {
            bearing: Some(SimAngle::from_degrees(bearing_deg)),
            half_arc: SimAngle::half_arc(SimScalar::from_i32(arc_deg)),
        }
    }

    #[test]
    fn a_target_behind_needs_four_turns_at_the_templar_rate() {
        // P-1's arithmetic: 180° at 55.99° per tick is three partial turns and a fourth that
        // lands on the bearing.
        let target = facing(180, 0);
        let mut heading = SimAngle::ZERO;
        let mut ticks = 0;
        loop {
            ticks += 1;
            let (after, faces) = cast_facing(heading, target, RATE);
            heading = after;
            if faces {
                break;
            }
            assert!(ticks < 10, "never faced");
        }
        assert_eq!(ticks, 4);
        assert_eq!(heading, SimAngle::from_degrees(180));
    }

    #[test]
    fn a_target_within_the_arc_gives_no_turn() {
        let heading = SimAngle::from_degrees(10);
        assert_eq!(cast_facing(heading, facing(0, 30), RATE), (heading, true));
        // Just outside the half arc: it turns, and the turn lands on the bearing.
        let (after, faces) = cast_facing(SimAngle::from_degrees(20), facing(0, 30), RATE);
        assert!(faces);
        assert_eq!(after, SimAngle::ZERO);
    }

    #[test]
    fn an_unrestricted_arc_or_a_centred_target_always_faces() {
        let heading = SimAngle::from_degrees(90);
        assert_eq!(cast_facing(heading, facing(270, 360), 0), (heading, true));
        let centred = CastFacing {
            bearing: None,
            half_arc: SimAngle::ZERO,
        };
        assert_eq!(cast_facing(heading, centred, 0), (heading, true));
    }

    #[test]
    fn a_zero_budget_never_turns_and_faces_only_an_aligned_target() {
        let heading = SimAngle::from_degrees(45);
        assert_eq!(cast_facing(heading, facing(90, 0), 0), (heading, false));
        assert_eq!(cast_facing(heading, facing(45, 0), 0), (heading, true));
    }

    #[test]
    fn the_turn_stops_short_when_the_budget_does_not_reach_the_arc() {
        // An arc of 30° admits 15° each side; a target 100° away and a budget of 80° leave it
        // 20° out.
        let budget = SimAngle::from_degrees(80).raw();
        let (after, faces) = cast_facing(SimAngle::ZERO, facing(100, 30), budget);
        assert!(!faces);
        assert_eq!(after, SimAngle::from_degrees(80));
    }
}
