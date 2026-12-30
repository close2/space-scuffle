//! The pose the portrait keeps for a moment.
//!
//! # Responsibility
//! [`HeldPose`] follows what one unit's bubble shows and says what the portrait shows instead: the
//! same, except that a pose stays for [`HOLD_TICKS`] and a blow until it has landed. A melee unit in
//! a crowd steps and strikes in turn, and large in the panel every step of two pictures is a cut.
//!
//! # Invariants
//! - It counts presented ticks: a paused battle holds its pose, and a tick before the pose began (a
//!   new battle) ends it.
//! - A held pose keeps the lanes the bubble last played it with, so it goes on without a jump.
//! - Another unit, another mode and a morph are shown at once; only the action is held.

use sim_types::{AnimState, AttackSwing, EntityId, Tick, UnitTypeId};

use crate::flipbook_clock::{FlipbookLanes, ShownStance};

/// Least ticks the portrait shows an action before the next one: 0.4 s of game time.
const HOLD_TICKS: u32 = 10;

/// What a bubble plays: the part of its look that decides the portrait's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pose {
    /// Whose bubble.
    pub unit: EntityId,
    /// What that unit is.
    pub unit_type: UnitTypeId,
    /// What the unit does.
    pub action: AnimState,
    /// Which atlas shows it.
    pub stance: ShownStance,
    /// How the clock picks the atlas's layers.
    pub lanes: FlipbookLanes,
}

/// The pose the portrait shows, and since which presented tick it shows its action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldPose {
    pose: Pose,
    since: Tick,
}

impl HeldPose {
    /// What the portrait shows at the presented tick `now`, when the bubble shows `pose`, its unit's
    /// weapon is in `swing` and the portrait showed `before`.
    #[must_use]
    pub fn next(before: Option<Self>, pose: Pose, swing: Option<AttackSwing>, now: Tick) -> Self {
        let new = Self { pose, since: now };
        let same_unit = |shown: Pose| (shown.unit, shown.unit_type) == (pose.unit, pose.unit_type);
        let Some(before) = before.filter(|before| same_unit(before.pose)) else {
            return new;
        };
        let Some(shown_for) = now.0.checked_sub(before.since.0) else {
            return new;
        };
        if before.pose.action == pose.action {
            return Self {
                since: before.since,
                ..new
            };
        }
        let stance = before.pose.stance;
        let same_body = stance == pose.stance || stance.changes_only_load(pose.stance);
        if same_body && (shown_for < HOLD_TICKS || before.is_about_to_strike(swing)) {
            before
        } else {
            new
        }
    }

    /// The pose to draw.
    #[must_use]
    pub const fn pose(&self) -> Pose {
        self.pose
    }

    /// Whether it shows an attack whose blow, by the weapon's `swing`, is still to fall.
    fn is_about_to_strike(&self, swing: Option<AttackSwing>) -> bool {
        let to_come = |swing: AttackSwing| swing.elapsed_ticks < swing.damage_point_ticks;
        self.pose.action == AnimState::Attack && swing.is_some_and(to_come)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_SWING: Option<AttackSwing> = None;

    fn pose(action: AnimState, layer: u32) -> Pose {
        Pose {
            unit: EntityId(7),
            unit_type: UnitTypeId(3),
            action,
            stance: ShownStance::Default,
            lanes: FlipbookLanes::fixed(layer),
        }
    }

    /// A swing `elapsed_ticks` old whose blow falls after `damage_point_ticks`.
    fn swing(elapsed_ticks: u16, damage_point_ticks: u16) -> AttackSwing {
        AttackSwing {
            elapsed_ticks,
            damage_point_ticks,
            period_ticks: 40,
        }
    }

    /// Shows `poses`, each with its tick and swing, and returns the actions the portrait shows.
    fn shown(poses: &[(u32, AnimState, Option<AttackSwing>)]) -> Vec<AnimState> {
        let mut held = None;
        let show = |&(tick, action, swing): &(u32, AnimState, Option<AttackSwing>)| {
            let next = HeldPose::next(held, pose(action, tick), swing, Tick(tick));
            held = Some(next);
            next.pose().action
        };
        poses.iter().map(show).collect()
    }

    #[test]
    fn a_step_between_two_blows_is_not_shown_and_a_way_is() {
        use AnimState::{Attack, Walk};
        let steps = [
            (100, Attack, NO_SWING),
            (103, Walk, NO_SWING),
            (105, Attack, NO_SWING),
            (109, Walk, NO_SWING),
            (110, Walk, NO_SWING),
            (112, Attack, NO_SWING),
            (120, Attack, NO_SWING),
        ];
        let expected = [Attack, Attack, Attack, Attack, Walk, Walk, Attack];
        assert_eq!(shown(&steps), expected);
    }

    #[test]
    fn an_attack_is_shown_until_its_blow_has_fallen() {
        use AnimState::{Attack, Walk};
        let steps = [
            (0, Attack, Some(swing(0, 14))),
            (13, Walk, Some(swing(13, 14))),
            (14, Walk, Some(swing(14, 14))),
        ];
        assert_eq!(shown(&steps), [Attack, Attack, Walk]);
        // A swing that was broken off has no blow to wait for.
        let steps = [(0, Attack, Some(swing(0, 14))), (12, Walk, NO_SWING)];
        assert_eq!(shown(&steps), [Attack, Walk]);
    }

    #[test]
    fn another_unit_another_mode_and_another_battle_are_shown_at_once() {
        let attack = pose(AnimState::Attack, 1);
        let walk = pose(AnimState::Walk, 2);
        let held = Some(HeldPose::next(None, attack, NO_SWING, Tick(50)));
        let next = |pose, tick| HeldPose::next(held, pose, NO_SWING, Tick(tick)).pose();
        assert_eq!(next(walk, 51), attack, "held, with its own lanes");
        assert_eq!(next(walk, 3), walk, "an earlier tick");
        let other = Pose {
            unit: EntityId(8),
            ..walk
        };
        assert_eq!(next(other, 51), other);
        let sieged = Pose {
            stance: ShownStance::Enter(0),
            ..walk
        };
        assert_eq!(next(sieged, 51), sieged);
    }
}
