//! The action a battle bubble goes on showing for a moment after its unit does something else.
//!
//! # Responsibility
//! A unit in a melee steps, waits and strikes in turn, and a clip shown for one or two pictures
//! reads as flicker. [`ActionHold`] is the rule that every look and the portrait share:
//! - A strike shows on its first tick, and so does every action that is neither walking nor
//!   standing. A change of mode or of the unit's kind never waits.
//! - Walking and an attack stay until the unit has done something else for [`WAIT_TICKS`] without a
//!   break, and an attack at least until its blow has fallen. The rest of a swing whose blow was
//!   shown waits as walking and standing do; one that began between two pictures shows at once.
//! - A unit that has stood for [`STOOD_TICKS`] walks off at once.
//!
//! # Invariants
//! - It counts presented ticks: a paused battle holds what it shows, and a tick before the hold
//!   began (a new battle) ends it.
//! - An attack held after its swing is over, or was broken off, stands still where the swing ended:
//!   it never shows a blow that does not fall ([`HeldSwing`]).
//! - The hold changes when an action or a swing begins or ends, not from tick to tick.

use sim_types::{AnimState, AttackSwing, BubbleRenderInstance, Tick};

/// Ticks for which a unit must have done something else before it stops walking or attacking in its
/// picture: 0.24 s of game time, so nobody sees a unit walk on the spot.
const WAIT_TICKS: u32 = 6;
/// Ticks a unit must have been shown standing to walk off without a wait: 0.4 s of game time.
const STOOD_TICKS: u32 = 10;

/// The last swing a bubble showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldSwing {
    /// Presented tick the swing began on.
    began: Tick,
    /// Ticks from there to its blow.
    damage_point_ticks: u16,
    /// Ticks from there to the earliest next swing.
    period_ticks: u16,
    /// Presented tick on which the unit was no longer in the swing.
    ended: Option<Tick>,
}

impl HeldSwing {
    /// The swing `swing`, under way at the presented tick `now`.
    fn under_way(swing: AttackSwing, now: Tick) -> Self {
        Self {
            began: Tick(now.0.saturating_sub(u32::from(swing.elapsed_ticks))),
            damage_point_ticks: swing.damage_point_ticks,
            period_ticks: swing.period_ticks.max(1),
            ended: None,
        }
    }

    /// The swing, over at the tick `now` at the latest.
    fn ended_by(self, now: Tick) -> Self {
        Self {
            ended: self.ended.or(Some(now)),
            ..self
        }
    }

    /// Ticks since its end at the tick `now`, 0 while it is under way.
    fn ended_for(&self, now: Tick) -> u32 {
        self.ended.map_or(0, |ended| now.0.saturating_sub(ended.0))
    }

    /// The moment of the swing at which the bubble stands still, and the tick it was reached;
    /// `None` while the swing is under way. A swing that ran to its end stands where the next one
    /// begins.
    #[must_use]
    pub fn stopped(&self) -> Option<(AttackSwing, Tick)> {
        let ended = self.ended?;
        let elapsed = ended.0.saturating_sub(self.began.0) % u32::from(self.period_ticks);
        let swing = AttackSwing {
            elapsed_ticks: u16::try_from(elapsed).unwrap_or(0),
            damage_point_ticks: self.damage_point_ticks,
            period_ticks: self.period_ticks,
        };
        Some((swing, ended))
    }
}

/// What a bubble remembers to hold its action: since when the unit does something else, and the
/// swing it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionHold {
    /// Presented tick the action shown began on; `None` for the first of a bubble, which counts as
    /// shown for long, so a unit walks off at once from where it appears.
    began: Option<Tick>,
    /// Presented tick since which the unit has done something else than its bubble shows.
    left: Option<Tick>,
    /// The swing shown last.
    swing: Option<HeldSwing>,
}

impl ActionHold {
    /// The hold of a bubble that has shown nothing yet.
    pub const NEW: Self = Self {
        began: None,
        left: None,
        swing: None,
    };

    /// The action to show at the presented tick `now` of the unit in `record`, which does `wanted`,
    /// and the hold after it. `shown` is the action shown so far; `None` for a new bubble and where
    /// the unit's mode changed.
    #[must_use]
    pub fn next(
        self,
        shown: Option<AnimState>,
        wanted: AnimState,
        record: &BubbleRenderInstance,
        now: Tick,
    ) -> (AnimState, Self) {
        let swing = record.attack_swing;
        let mut left = None;
        let mut action = wanted;
        if let Some(old) = shown.filter(|&old| old != wanted) {
            let since_left = self.left.unwrap_or(now);
            let long = self
                .began
                .is_none_or(|began| now.0.saturating_sub(began.0) >= STOOD_TICKS);
            let left_for = now.0.checked_sub(since_left.0);
            if left_for
                .is_some_and(|left_for| self.holds((old, long), wanted, record, (now, left_for)))
            {
                (action, left) = (old, Some(since_left));
            }
        }
        let began = match shown {
            Some(old) if old == action => self.began,
            Some(_) => Some(now),
            None => None,
        };
        let swing = match (action, swing) {
            (AnimState::Attack | AnimState::Idle, Some(swing)) => {
                Some(HeldSwing::under_way(swing, now))
            }
            (AnimState::Attack, None) if shown == Some(AnimState::Attack) => self
                .swing
                .map(|held| held.ended_by(now))
                // The unit may still publish its attack on the tick after its swing; for longer it
                // is another kind of attack, which has none.
                .filter(|held| left.is_some() || held.ended_for(now) < WAIT_TICKS),
            (AnimState::Attack, None) => None,
            _ => self.swing,
        };
        (action, Self { began, left, swing })
    }

    /// Whether a bubble goes on showing `old`, for [`STOOD_TICKS`] by now if `long`, although its
    /// unit in `record` has been doing something else for `left_for` ticks at the tick `now`, now
    /// `wanted`.
    fn holds(
        &self,
        (old, long): (AnimState, bool),
        wanted: AnimState,
        record: &BubbleRenderInstance,
        (now, left_for): (Tick, u32),
    ) -> bool {
        use AnimState::{Attack, Idle, Walk};
        if record.stance.transition.is_some() || !matches!(old, Idle | Walk | Attack) {
            return false;
        }
        let swing = record.attack_swing;
        let blow_shown = |swing: AttackSwing| {
            let began = HeldSwing::under_way(swing, now).began;
            swing.elapsed_ticks > swing.damage_point_ticks
                && self.swing.is_some_and(|shown| shown.began == began)
        };
        let can_wait = match wanted {
            Walk => true,
            Idle => swing.is_none_or(blow_shown),
            // Without a swing it is no weapon's attack: it has no rest after a blow.
            Attack => swing.is_some_and(blow_shown),
            _ => false,
        };
        let blow_to_come = old == Attack
            && swing.is_some_and(|swing| swing.elapsed_ticks < swing.damage_point_ticks);
        can_wait && (blow_to_come || (!(old == Idle && long) && left_for < WAIT_TICKS))
    }

    /// Where a held attack whose swing is over stands still ([`HeldSwing::stopped`]).
    #[must_use]
    pub fn stopped_swing(&self) -> Option<(AttackSwing, Tick)> {
        self.swing.and_then(|swing| swing.stopped())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bubble_look::tests::record;
    use sim_types::{ModeTransitionView, StanceView};
    use AnimState::{Attack, Cast, Idle, Walk};

    /// A swing `elapsed_ticks` old whose blow falls after 3 ticks and which repeats after 12.
    fn swing(elapsed_ticks: u16) -> AttackSwing {
        AttackSwing {
            elapsed_ticks,
            damage_point_ticks: 3,
            period_ticks: 12,
        }
    }

    /// Shows a unit's `steps`, each a presented tick, what the unit does and its swing, and returns
    /// the actions shown and the last hold.
    fn show(steps: &[(u32, AnimState, Option<AttackSwing>)]) -> (Vec<AnimState>, ActionHold) {
        let mut hold = ActionHold::NEW;
        let mut shown = None;
        let actions = steps.iter().map(|&(tick, wanted, attack_swing)| {
            let record = BubbleRenderInstance {
                attack_swing,
                ..record()
            };
            let (action, next) = hold.next(shown, wanted, &record, Tick(tick));
            hold = next;
            shown = Some(action);
            action
        });
        (actions.collect(), hold)
    }

    #[test]
    fn a_strike_shows_on_its_first_tick_whatever_was_shown() {
        for old in [Walk, Idle] {
            let steps = [(0, old, None), (1, Attack, Some(swing(0)))];
            assert_eq!(show(&steps).0, [old, Attack]);
        }
        // The pictures missed the first ticks of the swing.
        let missed = [(0, Walk, None), (5, Attack, Some(swing(4)))];
        assert_eq!(show(&missed).0, [Walk, Attack]);
        // An atlas without an attack shows Idle in a swing: walking does not outlast its start.
        assert_eq!(
            show(&[(0, Walk, None), (1, Idle, Some(swing(0)))]).0,
            [Walk, Idle]
        );
    }

    #[test]
    fn a_step_and_a_stop_between_two_blows_are_not_shown_and_a_way_is() {
        let steps = [
            (0, Attack, Some(swing(0))),
            (5, Walk, Some(swing(5))),
            (7, Attack, Some(swing(7))),
            (12, Idle, None),
            (13, Attack, Some(swing(0))),
            (20, Walk, Some(swing(7))),
            (25, Walk, None),
            (26, Walk, None),
            (31, Attack, Some(swing(0))),
        ];
        let expected = [
            Attack, Attack, Attack, Attack, Attack, Attack, Attack, Walk, Attack,
        ];
        assert_eq!(show(&steps).0, expected);
    }

    #[test]
    fn the_rest_of_a_swing_whose_blow_was_shown_waits_and_the_next_strike_does_not() {
        let steps = [
            (0, Attack, Some(swing(0))),
            (4, Walk, Some(swing(4))),
            (10, Walk, Some(swing(10))),
            (11, Attack, Some(swing(11))),
            (12, Attack, Some(swing(0))),
        ];
        assert_eq!(show(&steps).0, [Attack, Attack, Walk, Walk, Attack]);
    }

    #[test]
    fn a_unit_that_stops_stands_after_the_wait_and_one_that_stood_walks_off_at_once() {
        let steps = [
            (0, Walk, None),
            (50, Idle, None),
            (55, Idle, None),
            (56, Idle, None),
            (60, Walk, None),
            (61, Idle, None),
            (70, Walk, None),
        ];
        assert_eq!(show(&steps).0, [Walk, Walk, Walk, Idle, Idle, Idle, Walk]);
        let appears = [(0, Idle, None), (1, Walk, None)];
        assert_eq!(show(&appears).0, [Idle, Walk]);
    }

    #[test]
    fn an_attack_is_shown_until_its_blow_has_fallen_however_long_that_takes() {
        let slow = |elapsed_ticks| {
            Some(AttackSwing {
                elapsed_ticks,
                damage_point_ticks: 14,
                period_ticks: 40,
            })
        };
        let steps = [
            (0, Attack, slow(0)),
            (1, Walk, slow(1)),
            (13, Walk, slow(13)),
            (14, Walk, slow(14)),
        ];
        assert_eq!(show(&steps).0, [Attack, Attack, Attack, Walk]);
    }

    #[test]
    fn a_held_attack_stands_still_where_its_swing_ended() {
        let stopped = |steps: &[_]| {
            let (actions, hold) = show(steps);
            assert_eq!(actions.last(), Some(&Attack));
            hold.stopped_swing()
        };
        let blow = (0, Attack, Some(swing(0)));
        assert_eq!(stopped(&[blow]), None, "under way");
        // Broken off before its blow: it does not go on to it.
        let broken = [blow, (2, Walk, None), (5, Walk, None)];
        assert_eq!(stopped(&broken), Some((swing(2), Tick(2))));
        // An attack still published after its swing: for a moment, then it is one without a swing.
        let after = [blow, (12, Attack, None)];
        assert_eq!(stopped(&after), Some((swing(0), Tick(12))));
        assert_eq!(stopped(&[blow, after[1], (18, Attack, None)]), None);
        // Run to its end: where the next one begins.
        let ended = [blow, (12, Idle, None), (14, Idle, None)];
        assert_eq!(stopped(&ended), Some((swing(0), Tick(12))));
    }

    #[test]
    fn other_work_a_change_of_mode_and_another_battle_are_shown_at_once() {
        assert_eq!(show(&[(0, Walk, None), (1, Cast, None)]).0, [Walk, Cast]);
        assert_eq!(show(&[(0, Cast, None), (1, Idle, None)]).0, [Cast, Idle]);
        let restarted = [(9, Walk, None), (10, Idle, None), (3, Idle, None)];
        assert_eq!(show(&restarted).0, [Walk, Walk, Idle]);
        let next = |shown, record: &_| {
            let hold = ActionHold::NEW;
            hold.next(shown, Idle, record, Tick(1)).0
        };
        let walk = Some(Walk);
        assert_eq!(next(walk, &record()), Walk);
        assert_eq!(next(None, &record()), Idle, "another mode");
        let burrowing = BubbleRenderInstance {
            stance: StanceView {
                mode: None,
                transition: Some(ModeTransitionView {
                    entering: Some(0),
                    remaining_ticks: 9,
                    nominal_ticks: 9,
                }),
            },
            ..record()
        };
        assert_eq!(next(walk, &burrowing), Idle);
    }
}
