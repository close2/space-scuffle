//! Which poses of its model a unit shows: the timing of its clips.
//!
//! A model brings two clips. Walking plays the one by the ground it covers, so its feet stay where
//! they are set down; a weapon's swing plays the other so that its strike falls on the release of
//! the shot. Everything else borrows from them: rest is the attack clip's first pose, the rest pose
//! by the models' contract, with a slow breath towards the pose after it; work repeats the attack.
//!
//! Times are seconds of game time; a pose is the index of one baked set of joint matrices.

use sim_types::AttackSwing;

/// Seconds of game time in one simulation tick.
pub const TICK_SECONDS: f32 = 1.0 / sim_types::TICKS_PER_SECOND as f32;
/// Seconds of one breath at rest.
const BREATH_SECONDS: f32 = 2.6;
/// Time into the attack clip a breath leans to.
const BREATH_LEAN_SECONDS: f32 = 0.1;
/// Seconds between two strokes of work.
const WORK_SECONDS: f32 = 1.35;

/// One clip's place among the poses of its model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    /// Its first pose.
    pub first: u32,
    /// Its poses, at least two; the last is its end, which for a loop is its beginning again.
    pub poses: u32,
    /// Its length.
    pub seconds: f32,
}

impl Clip {
    /// The pose nearest to `at` seconds into the clip, held at its ends.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a clip has fewer than 10,000 poses and the share is clamped to 0..=1"
    )]
    pub fn pose(&self, at: f32) -> u32 {
        let share = (at / self.seconds).clamp(0.0, 1.0);
        self.first + (share * (self.poses - 1) as f32).round() as u32
    }
}

/// The clips of a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelClips {
    /// A loop of steps on the spot.
    pub walk: Clip,
    /// A strike from the rest pose and back to it.
    pub attack: Clip,
}

/// The part of the attack clip a weapon repeats, in seconds of the clip.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrikeWindow {
    /// The stance between two strikes.
    pub from: f32,
    /// The strike itself.
    pub strike: f32,
    /// Where the clip is back in the stance.
    pub to: f32,
}

/// What a unit does, as far as its pose depends on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// It stands.
    Rest,
    /// It is on its way, this share of a loop of its walk into it.
    Walk(f32),
    /// Its weapon swings, this many seconds into the swing.
    Strike(AttackSwing, f32),
    /// It gathers, builds or casts.
    Work,
}

impl Act {
    /// Whether both are of one kind, so that the clip runs on between them.
    #[must_use]
    pub fn continues(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// Two poses and the share of the second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// The pose shown at share 0.
    pub from: u32,
    /// The pose shown at share 1.
    pub to: u32,
    /// Share of `to`, 0 to 1.
    pub share: f32,
}

impl Pose {
    /// One pose alone.
    #[must_use]
    pub const fn still(pose: u32) -> Self {
        Self {
            from: pose,
            to: pose,
            share: 1.0,
        }
    }

    /// The pose of the two that shows more.
    #[must_use]
    pub fn nearest(&self) -> u32 {
        if self.share < 0.5 {
            self.from
        } else {
            self.to
        }
    }
}

/// Time in the attack clip `since` seconds after the start of a swing of `swing`.
///
/// The strike of `window` falls on the release. The clip runs at its own speed, faster only where
/// the weapon repeats sooner than the window lasts; the wind-up of the next strike ends with its
/// release, in the cooldown of this one, and what is left between stands in the stance.
#[must_use]
pub fn strike_time(window: StrikeWindow, swing: AttackSwing, since: f32) -> f32 {
    let period = f32::from(swing.period_ticks.max(1)) * TICK_SECONDS;
    let length = window.to - window.from;
    let rate = (length / period).max(1.0);
    let release = f32::from(swing.damage_point_ticks) * TICK_SECONDS;
    let after = (since - release) * rate;
    let settled = window.strike + after;
    if settled < window.to {
        return settled.max(window.from);
    }
    (window.strike - (period * rate - after)).max(window.from)
}

/// The pose of `act` at `now` seconds of game time; `seed` keeps units of a kind out of step.
#[must_use]
pub fn shown(clips: &ModelClips, window: StrikeWindow, act: Act, now: f32, seed: f32) -> Pose {
    match act {
        Act::Rest => {
            let breath = 0.5 - 0.5 * ((now / BREATH_SECONDS + seed) * std::f32::consts::TAU).cos();
            Pose {
                from: clips.attack.pose(0.0),
                to: clips.attack.pose(BREATH_LEAN_SECONDS),
                share: breath,
            }
        }
        Act::Walk(share) => {
            Pose::still(clips.walk.pose(share.rem_euclid(1.0) * clips.walk.seconds))
        }
        Act::Strike(swing, since) => {
            Pose::still(clips.attack.pose(strike_time(window, swing, since)))
        }
        Act::Work => {
            let at = (now + seed * WORK_SECONDS).rem_euclid(WORK_SECONDS);
            Pose::still(clips.attack.pose(at))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIPS: ModelClips = ModelClips {
        walk: Clip {
            first: 0,
            poses: 25,
            seconds: 0.5,
        },
        attack: Clip {
            first: 25,
            poses: 51,
            seconds: 1.0,
        },
    };
    const WINDOW: StrikeWindow = StrikeWindow {
        from: 0.0,
        strike: 0.4,
        to: 1.0,
    };

    fn swing(damage_point_ticks: u16, period_ticks: u16) -> AttackSwing {
        AttackSwing {
            elapsed_ticks: 0,
            damage_point_ticks,
            period_ticks,
        }
    }

    /// The clip's time `ticks` after the start of `swing`.
    fn at(swing: AttackSwing, ticks: f32) -> f32 {
        strike_time(WINDOW, swing, ticks * TICK_SECONDS)
    }

    #[test]
    fn the_strike_falls_on_the_release_and_the_next_swing_goes_on_without_a_jump() {
        // Slower than the clip, as long, and more than twice as fast; the last without a wind-up.
        for swing in [swing(3, 50), swing(3, 25), swing(2, 11), swing(0, 21)] {
            let release = f32::from(swing.damage_point_ticks);
            assert!(
                (at(swing, release) - WINDOW.strike).abs() < 1e-4,
                "{swing:?}"
            );
            let period = f32::from(swing.period_ticks);
            let gap = (at(swing, period) - at(swing, 0.0)).abs();
            assert!(gap < 1e-3, "{swing:?}: {gap}");
        }
    }

    #[test]
    fn a_slow_weapon_stands_in_its_stance_between_two_strikes_and_never_runs_backwards() {
        let slow = swing(3, 75);
        assert!((at(slow, 40.0) - WINDOW.from).abs() < 1e-6);
        for tick in 3_u8..17 {
            let step = f32::from(tick);
            assert!(at(slow, step + 1.0) > at(slow, step));
        }
    }

    #[test]
    fn a_walk_loops_by_its_share_and_every_pose_lies_in_its_clip() {
        let pose = |act| shown(&CLIPS, WINDOW, act, 7.3, 0.4);
        assert_eq!(pose(Act::Walk(0.25)), pose(Act::Walk(3.25)));
        assert_eq!(pose(Act::Walk(0.5)).to, 12);
        for act in [Act::Rest, Act::Work, Act::Strike(swing(1, 9), 9.0)] {
            assert!((25..76).contains(&pose(act).from), "{act:?}");
            assert!((25..76).contains(&pose(act).to), "{act:?}");
        }
    }
}
