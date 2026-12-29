//! Where in the view something sounds, as loudness and side.
//!
//! The player hears what the picture shows: loudest in the middle of the view, quieter towards its
//! edge, and fading out just beyond it, from the side it lies on.

use bevy::math::Vec3;

/// Loudness at the edge of the view, of 1 in its middle.
const AT_EDGE: f32 = 0.6;

/// Where nothing is heard any more, in half widths and half heights of the view from its middle.
const SILENT_AT: f32 = 1.5;

/// How far to one side a sound at the edge of the view is, of 1 for one ear alone.
const WIDEST: f32 = 0.7;

/// How a place is heard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hearing {
    /// Loudness, above 0 and at most 1.
    pub loudness: f32,
    /// Side, -1 (left) to 1 (right).
    pub side: f32,
}

impl Hearing {
    /// As something of the interface is heard: whole and in the middle.
    pub const INTERFACE: Self = Self {
        loudness: 1.0,
        side: 0.0,
    };

    /// How the place `ndc` of the view is heard (normalised device coordinates: -1 to 1 from left
    /// to right and from bottom to top, depth above 0 in front of the camera). `None` when it is
    /// too far outside or behind the camera.
    #[must_use]
    pub fn at(ndc: Vec3) -> Option<Self> {
        let from_middle = ndc.x.abs().max(ndc.y.abs());
        // A place that is no number compares as not inside.
        let inside = ndc.z > 0.0 && from_middle < SILENT_AT;
        if !inside {
            return None;
        }
        let loudness = if from_middle <= 1.0 {
            1.0 - (1.0 - AT_EDGE) * from_middle
        } else {
            AT_EDGE * (SILENT_AT - from_middle) / (SILENT_AT - 1.0)
        };
        Some(Self {
            loudness,
            side: ndc.x.clamp(-1.0, 1.0) * WIDEST,
        })
    }

    /// The factors for the left and the right ear of a sound with the factor `gain`. Their power
    /// together does not depend on the side.
    #[must_use]
    pub fn ears(self, gain: f32) -> [f32; 2] {
        let (right, left) = ((self.side + 1.0) * std::f32::consts::FRAC_PI_4).sin_cos();
        [left, right].map(|ear| ear * self.loudness * gain)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn heard(x: f32, y: f32) -> Option<Hearing> {
        Hearing::at(Vec3::new(x, y, 0.5))
    }

    #[test]
    fn a_sound_is_loudest_in_the_middle_and_gone_far_outside() {
        let loudness = |x, y| heard(x, y).map_or(0.0, |heard| heard.loudness);
        assert!((loudness(0.0, 0.0) - 1.0).abs() < 1e-6);
        assert!((loudness(1.0, 0.0) - 0.6).abs() < 1e-6);
        assert!((loudness(0.0, -1.0) - 0.6).abs() < 1e-6);
        assert!((loudness(1.25, 0.0) - 0.3).abs() < 1e-6);
        assert_eq!(heard(1.5, 0.0), None);
        assert_eq!(heard(0.0, 3.0), None);
        assert_eq!(heard(f32::NAN, f32::NAN), None);
        assert_eq!(Hearing::at(Vec3::new(0.0, 0.0, -0.5)), None, "behind");
    }

    #[test]
    fn a_sound_comes_from_its_side_with_the_same_power() {
        let ears = |x| heard(x, 0.0).unwrap().ears(1.0);
        let [left, right] = ears(0.0);
        assert!((left - right).abs() < 1e-6);
        let [left, right] = ears(-1.0);
        assert!(left > 3.0 * right && right > 0.0, "{left} {right}");
        let mirrored = ears(1.0);
        assert!((mirrored[1] - left).abs() < 1e-6 && (mirrored[0] - right).abs() < 1e-6);
        assert!((left.hypot(right) - 0.6).abs() < 1e-6);
    }
}
