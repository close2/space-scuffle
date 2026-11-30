//! A splash's frontal sector: the part of its disc an arc splash reaches, for its look (B-257).
//!
//! # Responsibility
//! Owns [`Sector`], the sector a live effect is drawn within when its event bound a frontal arc
//! ([`Binding::SplashArc`] above zero, opening away from the attacker, against
//! [`Binding::Facing`]), the turn of the sector's opening that placements and particle bursts
//! spread over ([`Opening`]), and the CPU reference of the shaders' soft mask
//! ([`Sector::fade`]), which `sector_fade` in `assets/shaders/effects/common.wgsl` ports.
//!
//! # How it fits
//! The simulation publishes an arc splash's facing and half-angle on its `SplashVisual`
//! (`sim_types::ArcView`); the event wiring binds them. The runtime writes the sector into every
//! card (its particles' included) and decal of the effect ([`Sector::write_card`],
//! [`Sector::write_decal`]); the sprite and decal shaders fade each fragment by where it lies in
//! the sector, seen from the camera on the apex's level. Placements spread their instances over the opening, and particle bursts
//! throw their particles into it, so the effect keeps its density inside the sector instead of
//! drawing half of it behind the struck unit only to mask it. A light, which no mask cuts, stands
//! ahead of the apex by the soft edge's width ([`Sector::lead`]).
//!
//! # Invariants
//! - An effect without an arc (a circle, a line, any other event) has no sector: its records
//!   keep every sector field zero, the shaders skip the mask, and placements and bursts draw
//!   exactly the angles they drew before, so its picture is unchanged bit for bit.
//! - The half-angle is at most a quarter turn (the simulation's `SplashArc` bound), so the
//!   sector is convex and is the intersection of the two half planes inside its boundary rays.

use super::binding::BoundValues;
use super::catalog::schema::Binding;
use super::instances::{DecalInstance, SpriteInstance};
use bevy::math::{Vec2, Vec3};

/// Width of a sector's soft edge as a share of its splash's reach: the mask falls from full to
/// nothing over this distance outside the boundary rays. It is wide enough that the cut reads as
/// dust thinning out rather than a drawn line at the default zoom (0.3 world units, about 12
/// pixels, for the 5.0.14 cleave's reach of 2), and narrower than the smallest ground unit's
/// radius, as far beyond the arc as the simulation still strikes a unit whose disc meets the
/// sector (plan `2026-11-05-sc2-deviation-fixes` D-8c-1).
pub const SECTOR_FEATHER_SHARE: f32 = 0.15;

/// The turn a sector opens over, in radians in the ground plane (Bevy `atan2(z, x)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    /// The direction the sector opens along: away from the attacker.
    pub middle: f32,
    /// Half its width either side of `middle`, in `(0, π/2]`.
    pub half: f32,
}

impl Opening {
    /// The opening bound in `bound`: [`Binding::SplashArc`] either side of the direction
    /// opposite [`Binding::Facing`]; `None` when no arc is bound.
    #[must_use]
    pub fn of(bound: &BoundValues) -> Option<Self> {
        let half = bound.get(Binding::SplashArc);
        (half > 0.0).then(|| Self {
            middle: bound.get(Binding::Facing) + std::f32::consts::PI,
            half: half.min(std::f32::consts::FRAC_PI_2),
        })
    }

    /// The angle a draw `u` in `[0, 1)` stands for: spread evenly from the opening's right
    /// boundary ray (`u` 0) to its left one (`u` 1).
    #[must_use]
    pub fn angle(&self, u: f32) -> f32 {
        self.middle + (2.0 * u - 1.0) * self.half
    }
}

/// The sector a live effect is drawn within: its apex, its boundary rays and its soft edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sector {
    /// The apex in world space: the search point, which is the effect's anchor.
    pub apex: Vec3,
    /// The boundary ray at the smaller angle of the opening (`middle − half`), a unit vector in
    /// world `(x, z)`.
    pub right: Vec2,
    /// The boundary ray at the larger angle (`middle + half`), a unit vector in world `(x, z)`.
    pub left: Vec2,
    /// World units outside the boundary rays over which the mask falls to nothing.
    pub feather: f32,
}

impl Sector {
    /// The sector of an effect anchored at `anchor` and bound to `bound`; `None` when no arc
    /// is bound.
    #[must_use]
    pub fn of(anchor: Vec3, bound: &BoundValues) -> Option<Self> {
        let opening = Opening::of(bound)?;
        let ray = |angle: f32| Vec2::new(angle.cos(), angle.sin());
        Some(Self {
            apex: anchor,
            right: ray(opening.middle - opening.half),
            left: ray(opening.middle + opening.half),
            feather: SECTOR_FEATHER_SHARE * bound.get(Binding::SplashReach),
        })
    }

    /// The mask at the ground point `point` (world `(x, z)`): 1 inside the sector, falling
    /// smoothly to 0 at [`Self::feather`] outside its nearer boundary ray. The CPU reference of
    /// the shaders' `sector_fade` for a point on the apex's level.
    #[must_use]
    pub fn fade(&self, point: Vec2) -> f32 {
        let offset = point - Vec2::new(self.apex.x, self.apex.z);
        let inside = self.right.perp_dot(offset).min(offset.perp_dot(self.left));
        if inside >= 0.0 {
            return 1.0;
        }
        if self.feather <= 0.0 {
            return 0.0;
        }
        let t = (1.0 + inside / self.feather).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The offset, on the ground, of [`Self::feather`] along the middle of the opening: where a
    /// light of the effect stands ahead of the apex. No mask can cut a light's glow, so moved
    /// ahead by the soft edge's width it falls off behind the apex as the cards' soft edge does.
    #[must_use]
    pub fn lead(&self) -> Vec3 {
        // `left − right` is the middle turned a quarter turn the positive way, times twice the
        // sine of the half-angle (never zero: the half-angle is positive).
        let across = self.left - self.right;
        let middle = Vec2::new(across.y, -across.x).normalize_or_zero();
        Vec3::new(middle.x, 0.0, middle.y) * self.feather
    }

    /// Writes the sector into `card`'s sector fields.
    pub fn write_card(&self, card: &mut SpriteInstance) {
        card.sector_apex = self.apex.to_array();
        card.sector_feather = self.feather;
        card.sector_right = self.right.to_array();
        card.sector_left = self.left.to_array();
    }

    /// Writes the sector into `decal`'s sector fields.
    pub fn write_decal(&self, decal: &mut DecalInstance) {
        decal.sector_apex = self.apex.to_array();
        decal.sector_feather = self.feather;
        decal.sector_right = self.right.to_array();
        decal.sector_left = self.left.to_array();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    /// Bound values of an arc of half-angle `half` whose attacker lies along `facing`, of
    /// reach 2.
    fn arc(facing: f32, half: f32) -> BoundValues {
        BoundValues::default()
            .with(Binding::SplashReach, 2.0)
            .with(Binding::Facing, facing)
            .with(Binding::SplashArc, half)
    }

    #[test]
    fn no_arc_bound_is_no_sector_and_no_opening() {
        let bound = BoundValues::default()
            .with(Binding::SplashReach, 2.0)
            .with(Binding::Facing, 1.0);
        assert_eq!(Opening::of(&bound), None);
        assert_eq!(Sector::of(Vec3::ZERO, &bound), None);
    }

    #[test]
    fn a_half_disc_opens_away_from_the_attacker_and_fades_outside_it() {
        // The attacker lies along -x, so the half disc opens along +x.
        let sector =
            Sector::of(Vec3::new(1.0, 0.5, 2.0), &arc(PI, FRAC_PI_2)).expect("an arc is bound");
        assert!((sector.feather - 0.3).abs() < 1e-6);
        let at = |x: f32, z: f32| sector.fade(Vec2::new(1.0 + x, 2.0 + z));
        assert!((at(1.5, 0.0) - 1.0).abs() < 1e-6, "ahead along the attack");
        assert!((at(0.0, 1.5) - 1.0).abs() < 1e-6, "on a boundary ray");
        assert!((at(0.01, -1.9) - 1.0).abs() < 1e-6, "just inside the other");
        assert!(at(-1.5, 0.0).abs() < 1e-6, "behind the struck point");
        assert!(at(-0.31, 1.0).abs() < 1e-6, "beyond the feather");
        let soft = at(-0.15, 0.0);
        assert!(
            (soft - 0.5).abs() < 1e-3,
            "half way across the feather: {soft}"
        );
        assert!(at(-0.05, 0.0) > at(-0.2, 0.0), "falling outward");
    }

    #[test]
    fn a_light_leads_the_apex_along_the_opening_by_the_soft_edge() {
        let half = Sector::of(Vec3::ZERO, &arc(PI, FRAC_PI_2)).expect("an arc is bound");
        assert!((half.lead() - Vec3::new(0.3, 0.0, 0.0)).length() < 1e-5);
        let narrow = Sector::of(Vec3::ZERO, &arc(FRAC_PI_2, FRAC_PI_4)).expect("an arc is bound");
        assert!((narrow.lead() - Vec3::new(0.0, 0.0, -0.3)).length() < 1e-5);
    }

    #[test]
    fn a_narrow_arc_spares_the_sides_and_the_reflected_wedge() {
        // Attacker along +z: the quarter disc (half-angle 45°) opens along -z.
        let sector = Sector::of(Vec3::ZERO, &arc(FRAC_PI_2, FRAC_PI_4)).expect("an arc is bound");
        let at = |x: f32, z: f32| sector.fade(Vec2::new(x, z));
        assert!((at(0.0, -1.5) - 1.0).abs() < 1e-6);
        assert!(
            (at(0.9, -1.0) - 1.0).abs() < 1e-6,
            "inside, near the right ray"
        );
        assert!(at(1.5, -0.2) < 1e-6, "beside the attack, outside the arc");
        assert!(at(0.0, 1.5) < 1e-6, "the reflected wedge behind the apex");
    }

    #[test]
    fn an_opening_spreads_draws_from_one_boundary_ray_to_the_other() {
        let opening = Opening::of(&arc(0.0, FRAC_PI_2)).expect("an arc is bound");
        assert!((opening.middle - PI).abs() < 1e-6);
        assert!((opening.angle(0.0) - FRAC_PI_2).abs() < 1e-6);
        assert!((opening.angle(0.5) - PI).abs() < 1e-6);
        assert!((opening.angle(1.0) - 1.5 * PI).abs() < 1e-6);
        // A half-angle beyond a quarter turn is held to it: the sector stays convex.
        let wide = Opening::of(&arc(0.0, PI)).expect("an arc is bound");
        assert!((wide.half - FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn a_sector_writes_its_fields_and_no_sector_leaves_them_zero() {
        let sector =
            Sector::of(Vec3::new(3.0, 0.0, 4.0), &arc(PI, FRAC_PI_2)).expect("an arc is bound");
        let mut card = SpriteInstance::default();
        sector.write_card(&mut card);
        assert_eq!(card.sector_apex, [3.0, 0.0, 4.0]);
        assert!((card.sector_feather - 0.3).abs() < 1e-6);
        assert!((Vec2::from_array(card.sector_right) - Vec2::new(0.0, -1.0)).length() < 1e-6);
        assert!((Vec2::from_array(card.sector_left) - Vec2::new(0.0, 1.0)).length() < 1e-6);
        let mut decal = DecalInstance::default();
        sector.write_decal(&mut decal);
        assert_eq!(decal.sector_left, card.sector_left);
        assert_eq!(decal.sector_feather, card.sector_feather);
        let plain = SpriteInstance::default();
        assert_eq!(
            plain.sector_feather, 0.0,
            "no sector: the shader skips the mask"
        );
    }
}
