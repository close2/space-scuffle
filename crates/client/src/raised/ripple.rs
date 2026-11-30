//! Foot-hit ripple state and lower-glass glow evaluation for raised units (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-12).
//!
//! # Responsibility
//! Owns [`FootRippleState`], the per-bubble component tracking the presented battle time of the
//! newest strike on a raised unit's mist pillar foot, together with the pure evaluation functions
//! [`ripple_age`] and [`lower_glass_hit_glow`].
//!
//! # How it fits
//! When [`crate::effects::systems::spawn_effects_from_events`] admits a strike hitting a raised
//! target in the [`StrikePlane::Foot`](super::planes::StrikePlane::Foot) plane, it records the
//! presented battle clock time into the target's [`FootRippleState`]. The newest hit replaces any
//! older hit (a single active ripple, matching the owner-tuned prototype). Because the battle
//! clock stands still when paused, ripples freeze on pause and resume smoothly. WP4 reads
//! [`FootRippleState`] to drive the mist pillar shader's ripple age and `ShellUniformGpu.body`.
//!
//! # Invariants
//! - Before any foot hit (or after [`FootRippleState::reset`]), [`ripple_age`] returns
//!   [`NO_RIPPLE_AGE`] and [`lower_glass_hit_glow`] returns `0.0`.
//! - Recording a hit allocates nothing and replaces any previous timestamp.

use bevy::prelude::*;

/// Sentinel ripple age in seconds when no foot hit has occurred (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-12).
pub const NO_RIPPLE_AGE: f32 = 99.0;

/// Width of the lower-glass ripple glow pulse in world units (`proto.wgsl` line 275).
const GLOW_BAND_WIDTH: f32 = 0.6;

/// Exponential temporal decay rate (`s^-1`) of the lower-glass ripple glow (`proto.wgsl` line 275).
const GLOW_DECAY_RATE: f32 = 0.6;

/// Per-bubble ripple tracker storing the presented battle time (seconds) of the latest foot hit
/// (plan `2026-11-28-raised-bubble-mist-pillar` D-12).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct FootRippleState {
    /// Presented battle time in seconds when the latest foot strike landed, or `None` if none has
    /// landed since spawn or reuse.
    pub last_foot_hit: Option<f32>,
}

impl FootRippleState {
    /// Creates an empty ripple state with no recorded foot hit.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_foot_hit: None,
        }
    }

    /// Records a foot strike at `battle_time` (seconds on the presented battle clock), replacing
    /// any earlier hit.
    pub fn record_hit(&mut self, battle_time: f32) {
        self.last_foot_hit = Some(battle_time);
    }

    /// Clears the recorded hit (e.g. when a parked render entity is reused for a new arrival).
    pub fn reset(&mut self) {
        self.last_foot_hit = None;
    }

    /// Returns the elapsed ripple age in seconds at `battle_time`, or [`NO_RIPPLE_AGE`] when no
    /// hit has been recorded.
    #[must_use]
    pub fn age(&self, battle_time: f32) -> f32 {
        ripple_age(self.last_foot_hit, battle_time)
    }

    /// Evaluates the lower-glass hit glow `[0.0, 1.0]` at `battle_time` for a column height
    /// `reach` (world units from the foot to the bubble's bottom) and `ripple_speed` (`u/s`).
    #[must_use]
    pub fn lower_glass_glow(&self, battle_time: f32, reach: f32, ripple_speed: f32) -> f32 {
        if self.last_foot_hit.is_none() {
            return 0.0;
        }
        lower_glass_hit_glow(self.age(battle_time), reach, ripple_speed)
    }
}

/// Returns the elapsed age in seconds since `last_hit` at `battle_time`, or [`NO_RIPPLE_AGE`]
/// when `last_hit` is `None` (plan `2026-11-28-raised-bubble-mist-pillar` D-12).
#[must_use]
pub fn ripple_age(last_hit: Option<f32>, battle_time: f32) -> f32 {
    match last_hit {
        Some(hit_time) if hit_time.is_finite() && battle_time.is_finite() => {
            (battle_time - hit_time).max(0.0)
        }
        Some(_) | None => NO_RIPPLE_AGE,
    }
}

/// Evaluates the lower-glass hit glow `exp(-((age * ripple_speed - reach) / 0.6)^2) * exp(-0.6 * age)`
/// (plan `2026-11-28-raised-bubble-mist-pillar` D-12, `proto.wgsl` line 275).
///
/// Returns `0.0` before any hit (`age >= NO_RIPPLE_AGE`) or for non-finite / non-positive inputs.
#[must_use]
pub fn lower_glass_hit_glow(age: f32, reach: f32, ripple_speed: f32) -> f32 {
    if !age.is_finite()
        || !reach.is_finite()
        || !ripple_speed.is_finite()
        || age < 0.0
        || age >= NO_RIPPLE_AGE
        || ripple_speed <= 0.0
    {
        return 0.0;
    }
    let band = (age * ripple_speed - reach) / GLOW_BAND_WIDTH;
    (-band * band).exp() * (-GLOW_DECAY_RATE * age).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u7_glow_is_zero_before_any_hit() {
        let state = FootRippleState::new();
        assert_eq!(state.age(10.0), NO_RIPPLE_AGE);
        assert_eq!(ripple_age(None, 10.0), NO_RIPPLE_AGE);
        assert_eq!(lower_glass_hit_glow(NO_RIPPLE_AGE, 2.0, 7.5), 0.0);
        assert_eq!(state.lower_glass_glow(10.0, 2.0, 7.5), 0.0);
    }

    #[test]
    fn u7_glow_peaks_around_arrival_and_decays() {
        let reach = 2.0_f32;
        let ripple_speed = 7.5_f32;
        let arrival = reach / ripple_speed;

        let at_hit = lower_glass_hit_glow(0.0, reach, ripple_speed);
        let at_arrival = lower_glass_hit_glow(arrival, reach, ripple_speed);
        let later = lower_glass_hit_glow(arrival + 0.3, reach, ripple_speed);
        let far_later = lower_glass_hit_glow(arrival + 2.0, reach, ripple_speed);

        let expected_at_arrival = (-GLOW_DECAY_RATE * arrival).exp();
        assert!(
            (at_arrival - expected_at_arrival).abs() < 1e-6,
            "arrival glow {at_arrival} vs {expected_at_arrival}"
        );
        assert!(at_arrival > at_hit, "{at_arrival} > {at_hit}");
        assert!(at_arrival > later, "{at_arrival} > {later}");
        assert!(later > far_later, "{later} > {far_later}");
        assert!(far_later < 1e-4, "decays near zero: {far_later}");
    }

    #[test]
    fn u7_newest_hit_replaces_older_and_reset_clears() {
        let mut state = FootRippleState::default();
        state.record_hit(2.0);
        assert!((state.age(3.0) - 1.0).abs() < 1e-6);

        // Recording a newer hit replaces the previous timestamp.
        state.record_hit(3.0);
        assert!((state.age(3.0) - 0.0).abs() < 1e-6);
        let arrival = 2.0 / 7.5;
        let glow_after_new = state.lower_glass_glow(3.0 + arrival, 2.0, 7.5);
        assert!((glow_after_new - (-GLOW_DECAY_RATE * arrival).exp()).abs() < 1e-6);

        state.reset();
        assert_eq!(state.last_foot_hit, None);
        assert_eq!(state.age(4.0), NO_RIPPLE_AGE);
        assert_eq!(state.lower_glass_glow(4.0, 2.0, 7.5), 0.0);
    }
}
