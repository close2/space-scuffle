//! Blocked-direction arcs of layer 3 (steering) in integer form: the pseudo-angle, tangents to a
//! disc, arc build and split at the ±180° wrap, the union connected to the desired direction,
//! and the truncated hit test (plan `2026-12-20-cleanroom-movement` §4.1–§4.2, design CR-§5).
//!
//! # Responsibility
//! A steering unit looks along its desired direction ("direction 0") and sees each neighbour
//! as a disc of radius `R` (both bodies' radii plus a margin) at offset `c`. The disc blocks the
//! directions between its two tangents. The prototype measures those with `atan2` and `asin`;
//! here no transcendental function is used:
//! - a tangent direction is the vector `t = (c·√(d²−R²) ± c⊥·R) / d²` (one integer root);
//! - directions are ordered by a [`PseudoAngle`], monotone in the true angle and computed with
//!   one division;
//! - the chosen edge of a merged arc is one of those tangent vectors, so no `sin`/`cos` is needed
//!   to turn the result back into a heading.
//!
//! The module is **pure** (plan §2.3): it reads no `SimWorld`, `Entity` or catalog, so it moves
//! unchanged with the `sim_motion` split.
//!
//! # Invariants
//! - A [`PseudoAngle`] of a vector lies in `(−2, 2]`, with 0 the desired direction, ±1 the
//!   perpendiculars (+1 counter-clockwise) and 2 straight behind. Arc bounds lie in `[−2, 2]`:
//!   −2 is used only as the lower bound of the piece split off at the wrap.
//! - Every stored arc has `lo ≤ hi`.
//! - [`merge_connected_to_zero`] sorts by a key that orders every field of an arc, so its result
//!   does not depend on the input order or on sort stability (plan §4.2 hard part 1).
//! - Divisions truncate toward zero through `fixed`; no signed value is shifted.

use sim_types::{SimScalar, SimVec2};

use super::fixed::{
    apply_sign, narrow, normalize_or_fallback, shr_toward_zero, CleanroomMathError, FRACTION_BITS,
};
use crate::movement::integer_sqrt;

/// One quarter turn in raw pseudo-angle units: 2^32 (the pseudo-angle is a Q32.32 number).
const QUARTER: i64 = 1 << FRACTION_BITS;

/// Largest bit length of the pseudo-angle's denominator before both operands are reduced, so
/// that the numerator shifted by 32 bits stays below 2^128.
const RATIO_DENOMINATOR_BITS: u32 = 95;

/// A direction measured from the desired direction without trigonometry: Q32.32 in `(−2, 2]`.
///
/// For the vector `(x, y)` in the desired direction's frame (`x` along it, `y` to its left),
/// the value is `y / (|x| + |y|)` for `x ≥ 0`, `2 − y / (|x| + |y|)` for `x < 0, y ≥ 0` and
/// `−2 − y / (|x| + |y|)` for `x < 0, y < 0`. It is strictly monotone in the true angle; the
/// integer form truncates the one division toward zero, which keeps it monotone (not strictly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PseudoAngle(i64);

impl PseudoAngle {
    /// The desired direction.
    pub const ZERO: Self = Self(0);
    /// A quarter turn counter-clockwise (+90°).
    pub const LEFT: Self = Self(QUARTER);
    /// A quarter turn clockwise (−90°).
    pub const RIGHT: Self = Self(-QUARTER);
    /// Straight behind (±180°), the largest value of a vector.
    pub const BEHIND: Self = Self(2 * QUARTER);
    /// The wrap seen from the other side: the lower bound of an arc piece split off at ±180°.
    pub const BEHIND_FROM_RIGHT: Self = Self(-2 * QUARTER);

    /// The pseudo-angle with raw Q32.32 value `raw` (2^32 per quarter turn).
    #[must_use]
    pub const fn from_raw(raw: i64) -> Self {
        Self(raw)
    }

    /// The raw Q32.32 value (2^32 per quarter turn).
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.0
    }

    /// The pseudo-angle of the binary angle `angle` measured from +x, through the shared sine
    /// table: a way to state an angular tolerance (e.g. a margin of a few degrees) as a
    /// pseudo-angle.
    ///
    /// # Errors
    /// None in practice; the unit vector of a binary angle is never zero.
    pub fn of_angle(angle: sim_types::SimAngle) -> Result<Self, CleanroomMathError> {
        Frame::new(SimVec2::X_AXIS, 0).pseudo_angle(SimVec2::new(angle.cos(), angle.sin()))
    }

    /// `self + other`, saturating at the raw `i64` range.
    #[must_use]
    pub fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl std::ops::Neg for PseudoAngle {
    type Output = Self;

    /// The mirror direction across direction 0 (`p(−θ) = −p(θ)`); exact on `[−2, 2]`.
    fn neg(self) -> Self {
        Self(self.0.saturating_neg())
    }
}

/// The steering frame of one unit: its desired direction as a unit vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    forward: SimVec2,
}

impl Frame {
    /// The frame looking along `desired` (any nonzero length, world units), or along the
    /// fallback direction of unit `id` when `desired` is the zero vector.
    #[must_use]
    pub fn new(desired: SimVec2, id: u32) -> Self {
        Self {
            forward: normalize_or_fallback(desired, id),
        }
    }

    /// The unit vector of direction 0.
    #[must_use]
    pub fn forward(&self) -> SimVec2 {
        self.forward
    }

    /// The pseudo-angle of `v` (any length, world units) in this frame.
    ///
    /// # Errors
    /// [`CleanroomMathError::ZeroVector`] for the zero vector, which has no direction.
    pub fn pseudo_angle(&self, v: SimVec2) -> Result<PseudoAngle, CleanroomMathError> {
        let f = self.forward;
        let along = wide_dot(f, v);
        let left = wide_cross(f, v);
        if along == 0 && left == 0 {
            return Err(CleanroomMathError::ZeroVector);
        }
        let mut sum = along.unsigned_abs() + left.unsigned_abs();
        let mut part = left.unsigned_abs();
        let bits = 128 - sum.leading_zeros();
        if bits > RATIO_DENOMINATOR_BITS {
            let reduce = bits - RATIO_DENOMINATOR_BITS;
            sum = sum.checked_shr(reduce).unwrap_or(0);
            part = part.checked_shr(reduce).unwrap_or(0);
        }
        let shifted = part
            .checked_mul(1u128 << FRACTION_BITS)
            .ok_or(CleanroomMathError::Overflow)?;
        // sum ≥ part, and sum > 0 after the reduction (its top bit stays set), so the quotient
        // is at most 2^32.
        let quotient = i64::try_from(shifted / sum).map_err(|_| CleanroomMathError::Overflow)?;
        let raw = match (along >= 0, left >= 0) {
            (true, true) => quotient,
            (true, false) => -quotient,
            (false, true) => 2 * QUARTER - quotient,
            (false, false) => -2 * QUARTER + quotient,
        };
        Ok(PseudoAngle(raw))
    }
}

/// `a · b` on raw components, in 2^-64 world units squared.
fn wide_dot(a: SimVec2, b: SimVec2) -> i128 {
    i128::from(a.x.raw()) * i128::from(b.x.raw()) + i128::from(a.y.raw()) * i128::from(b.y.raw())
}

/// `a × b` (the z component, positive when `b` is counter-clockwise of `a`) on raw components.
fn wide_cross(a: SimVec2, b: SimVec2) -> i128 {
    i128::from(a.x.raw()) * i128::from(b.y.raw()) - i128::from(a.y.raw()) * i128::from(b.x.raw())
}

/// How a disc of blocking radius `R` at offset `c` appears from the unit: its two tangent
/// directions, right (clockwise) and left (counter-clockwise), as unit vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscView {
    /// `d > R`: the tangents `t = (c·√(d²−R²) ± c⊥·R) / d²`.
    Outside {
        /// The clockwise tangent `(c·√(d²−R²) − c⊥·R) / d²`.
        right: SimVec2,
        /// The counter-clockwise tangent `(c·√(d²−R²) + c⊥·R) / d²`.
        left: SimVec2,
    },
    /// `d ≤ R`: the unit is inside the blocking radius, so the disc blocks the half-plane
    /// towards it (the prototype's `hw = π/2`); the edges are `c` turned by ∓90°. Contact
    /// resolution separates the bodies; steering only learns which side is closed.
    Touching {
        /// `c` turned 90° clockwise.
        right: SimVec2,
        /// `c` turned 90° counter-clockwise.
        left: SimVec2,
    },
}

impl DiscView {
    /// The clockwise and counter-clockwise edges, in that order.
    #[must_use]
    pub fn edges(&self) -> (SimVec2, SimVec2) {
        match *self {
            Self::Outside { right, left } | Self::Touching { right, left } => (right, left),
        }
    }
}

/// The tangent directions from the unit to a disc of radius `radius` (world units) whose centre
/// is at `offset` from the unit. A zero `offset` (coincident centres) takes the direction of
/// the neighbour's fallback `fallback_id` and is [`DiscView::Touching`].
///
/// Rounding: the root is the floor root of `d² − R²` in raw units squared; each component is
/// the raw numerator times 2^32 divided by `d²`, truncated toward zero (operands reduced by the
/// same unsigned shift when `d²` exceeds 2^95, far beyond any map).
///
/// # Errors
/// [`CleanroomMathError::InvalidRing`] for a negative radius, [`CleanroomMathError::Overflow`]
/// when a numerator leaves `i128` (offsets beyond about 2^31 world units).
pub fn disc_tangents(
    offset: SimVec2,
    radius: SimScalar,
    fallback_id: u32,
) -> Result<DiscView, CleanroomMathError> {
    if radius < SimScalar::ZERO {
        return Err(CleanroomMathError::InvalidRing);
    }
    let d2 = raw_square(offset);
    let r_raw = radius.raw().unsigned_abs();
    let r2 = u128::from(r_raw) * u128::from(r_raw);
    if d2 <= r2 {
        let towards = normalize_or_fallback(offset, fallback_id);
        return Ok(DiscView::Touching {
            right: SimVec2::new(towards.y, -towards.x),
            left: SimVec2::new(-towards.y, towards.x),
        });
    }
    let root = i128::try_from(integer_sqrt(d2 - r2)).map_err(|_| CleanroomMathError::Overflow)?;
    let r = i128::from(radius.raw());
    let (cx, cy) = (i128::from(offset.x.raw()), i128::from(offset.y.raw()));
    let term = |a: i128, b: i128, c: i128, e: i128, plus: bool| {
        let first = a.checked_mul(b).ok_or(CleanroomMathError::Overflow)?;
        let second = c.checked_mul(e).ok_or(CleanroomMathError::Overflow)?;
        let sum = if plus {
            first.checked_add(second)
        } else {
            first.checked_sub(second)
        };
        ratio_q32(sum.ok_or(CleanroomMathError::Overflow)?, d2)
    };
    // c⊥ = (−cy, cx): right = c·s − c⊥·R, left = c·s + c⊥·R.
    let right = SimVec2::new(term(cx, root, cy, r, true)?, term(cy, root, cx, r, false)?);
    let left = SimVec2::new(term(cx, root, cy, r, false)?, term(cy, root, cx, r, true)?);
    Ok(DiscView::Outside { right, left })
}

/// `x² + y²` of the raw components, exactly.
fn raw_square(v: SimVec2) -> u128 {
    let x = u128::from(v.x.raw().unsigned_abs());
    let y = u128::from(v.y.raw().unsigned_abs());
    x * x + y * y
}

/// `numerator / denominator` as a Q32.32 scalar, truncated toward zero, for
/// `|numerator| ≤ denominator · 2` (a component of a unit vector).
fn ratio_q32(numerator: i128, denominator: u128) -> Result<SimScalar, CleanroomMathError> {
    let mut magnitude = numerator.unsigned_abs();
    let mut den = denominator;
    let bits = 128 - den.leading_zeros();
    if bits > RATIO_DENOMINATOR_BITS {
        let reduce = bits - RATIO_DENOMINATOR_BITS;
        magnitude = magnitude.checked_shr(reduce).unwrap_or(0);
        den = den.checked_shr(reduce).unwrap_or(0);
    }
    if den == 0 {
        return Err(CleanroomMathError::DivisionByZero);
    }
    let shifted = magnitude
        .checked_mul(1u128 << FRACTION_BITS)
        .ok_or(CleanroomMathError::Overflow)?;
    narrow(apply_sign(shifted / den, numerator < 0)?)
}

/// One blocked interval of directions, `[lo, hi]` in the unit's frame, with the tangent vector
/// at each end. Produced by [`push_blocked_arc`]; an arc behind the unit is stored as two pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedArc {
    /// Clockwise end.
    pub lo: PseudoAngle,
    /// Counter-clockwise end, `≥ lo`.
    pub hi: PseudoAngle,
    /// Unit vector of the clockwise end (the frame's backward vector at a split).
    pub lo_edge: SimVec2,
    /// Unit vector of the counter-clockwise end (the frame's backward vector at a split).
    pub hi_edge: SimVec2,
    /// Caller-defined kind bits (hard, pushable, oncoming …), combined by OR when merged.
    pub flags: u8,
    /// The neighbour's id; part of the total sort key and the tie rule.
    pub neighbour: u32,
}

impl BlockedArc {
    /// The total order of [`merge_connected_to_zero`]: every field, starting with the bounds.
    fn sort_key(&self) -> (i64, i64, u32, u8, [i64; 4]) {
        (
            self.lo.raw(),
            self.hi.raw(),
            self.neighbour,
            self.flags,
            [
                self.lo_edge.x.raw(),
                self.lo_edge.y.raw(),
                self.hi_edge.x.raw(),
                self.hi_edge.y.raw(),
            ],
        )
    }
}

/// Appends the arc blocked by `neighbour`'s disc of blocking radius `radius` at `offset` (world
/// units, relative to the unit) to `out`, split into two pieces when it contains the direction
/// straight behind. Returns the number of pieces appended (1 or 2).
///
/// An arc whose clockwise end lies counter-clockwise of its other end in pseudo-angle order
/// wraps through ±180° (an arc is never wider than 180°): it becomes `[lo, 2]` and `[−2, hi]`,
/// the split ends carrying the frame's backward vector.
///
/// # Errors
/// As [`disc_tangents`] and [`Frame::pseudo_angle`].
pub fn push_blocked_arc(
    out: &mut Vec<BlockedArc>,
    frame: &Frame,
    offset: SimVec2,
    radius: SimScalar,
    neighbour: u32,
    flags: u8,
) -> Result<usize, CleanroomMathError> {
    let (right, left) = disc_tangents(offset, radius, neighbour)?.edges();
    let lo = frame.pseudo_angle(right)?;
    let hi = frame.pseudo_angle(left)?;
    let arc = |lo, hi, lo_edge, hi_edge| BlockedArc {
        lo,
        hi,
        lo_edge,
        hi_edge,
        flags,
        neighbour,
    };
    if lo <= hi {
        out.push(arc(lo, hi, right, left));
        return Ok(1);
    }
    let back = -frame.forward();
    out.push(arc(lo, PseudoAngle::BEHIND, right, back));
    out.push(arc(PseudoAngle::BEHIND_FROM_RIGHT, hi, back, left));
    Ok(2)
}

/// The union of blocked arcs connected to direction 0, with the edge vectors of its ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergedArc {
    /// Clockwise end of the union.
    pub lo: PseudoAngle,
    /// Counter-clockwise end of the union.
    pub hi: PseudoAngle,
    /// Edge vector at `lo` (of the first arc in sort order that reaches it).
    pub lo_edge: SimVec2,
    /// Edge vector at `hi` (of the first arc in sort order that reaches it).
    pub hi_edge: SimVec2,
    /// OR of the flags of every arc in the union.
    pub flags: u8,
}

/// The connected union of the arcs that contain direction 0, or `None` when direction 0 is free.
///
/// Only arcs whose flags include all of `required_flags` take part (0: every arc). Two arcs are
/// connected when the gap between them is at most `join` (the prototype's 0.02 rad tolerance,
/// stated by the caller as a pseudo-angle). The arcs are sorted in place by a key covering every
/// field, then swept once in order of `lo`: the result is the exact connected component of 0,
/// independent of input order. The union does not continue across ±180°: pieces split at the
/// wrap are separate, as in the prototype.
///
/// The prototype's two-pass scan can miss a chain of two or more arcs that reach the component
/// only from its clockwise side; this sweep includes them (plan Amendment 3, A3-5).
pub fn merge_connected_to_zero(
    arcs: &mut [BlockedArc],
    join: PseudoAngle,
    required_flags: u8,
) -> Option<MergedArc> {
    arcs.sort_unstable_by_key(BlockedArc::sort_key);
    let mut current: Option<(MergedArc, bool)> = None;
    for arc in arcs
        .iter()
        .filter(|a| a.flags & required_flags == required_flags)
    {
        let contains_zero = arc.lo <= PseudoAngle::ZERO && PseudoAngle::ZERO <= arc.hi;
        match current.as_mut() {
            Some((merged, zero)) if arc.lo <= merged.hi.saturating_add(join) => {
                if arc.hi > merged.hi {
                    merged.hi = arc.hi;
                    merged.hi_edge = arc.hi_edge;
                }
                merged.flags |= arc.flags;
                *zero |= contains_zero;
            }
            _ => {
                if let Some((merged, true)) = current {
                    return Some(merged);
                }
                let merged = MergedArc {
                    lo: arc.lo,
                    hi: arc.hi,
                    lo_edge: arc.lo_edge,
                    hi_edge: arc.hi_edge,
                    flags: arc.flags,
                };
                current = Some((merged, contains_zero));
            }
        }
    }
    current.and_then(|(merged, zero)| zero.then_some(merged))
}

/// The truncated hit test: the distance (world units) along the unit direction `direction`
/// at which the unit's centre first comes within `radius` of a body at `offset`, or `None` when
/// the straight run never does (the body is behind, `along ≤ 0`, or passes beside it,
/// `perp ≥ radius`). The result is negative when the unit is already within `radius`.
///
/// Rounding: `along` and `perp` are exact products truncated toward zero to Q32.32; the
/// comparisons `along > 0` and `perp < radius` are made on the exact products; the root is the
/// floor root of `radius² − perp²` in raw units squared.
///
/// # Errors
/// [`CleanroomMathError::InvalidRing`] for a negative radius, [`CleanroomMathError::Overflow`]
/// when the result leaves Q32.32.
pub fn truncated_hit(
    offset: SimVec2,
    direction: SimVec2,
    radius: SimScalar,
) -> Result<Option<SimScalar>, CleanroomMathError> {
    if radius < SimScalar::ZERO {
        return Err(CleanroomMathError::InvalidRing);
    }
    let along_wide = wide_dot(offset, direction);
    let perp_wide = wide_cross(direction, offset).unsigned_abs();
    let radius_wide = u128::from(radius.raw().unsigned_abs()) << FRACTION_BITS;
    if along_wide <= 0 || perp_wide >= radius_wide {
        return Ok(None);
    }
    let along = shr_toward_zero(along_wide, FRACTION_BITS);
    let perp = perp_wide.checked_shr(FRACTION_BITS).unwrap_or(0);
    let r = u128::from(radius.raw().unsigned_abs());
    // perp ≤ perp_wide / 2^32 < radius, so the difference is positive.
    let root = integer_sqrt(r * r - perp * perp);
    let root = i128::try_from(root).map_err(|_| CleanroomMathError::Overflow)?;
    narrow(along - root).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::SimAngle;

    const Q: i64 = 1 << 32;

    fn v(x: i32, y: i32) -> SimVec2 {
        SimVec2::from_i32(x, y)
    }

    fn s(n: i32) -> SimScalar {
        SimScalar::from_i32(n)
    }

    #[test]
    fn pseudo_angle_cardinal_and_diagonal_values() -> Result<(), CleanroomMathError> {
        let frame = Frame::new(v(3, 0), 1);
        assert_eq!(frame.pseudo_angle(v(7, 0))?, PseudoAngle::ZERO);
        assert_eq!(frame.pseudo_angle(v(0, 2))?, PseudoAngle::LEFT);
        assert_eq!(frame.pseudo_angle(v(0, -2))?, PseudoAngle::RIGHT);
        assert_eq!(frame.pseudo_angle(v(-1, 0))?, PseudoAngle::BEHIND);
        assert_eq!(frame.pseudo_angle(v(1, 1))?.raw(), Q / 2);
        assert_eq!(frame.pseudo_angle(v(1, -1))?.raw(), -Q / 2);
        assert_eq!(frame.pseudo_angle(v(-1, 1))?.raw(), 3 * Q / 2);
        assert_eq!(frame.pseudo_angle(v(-1, -1))?.raw(), -3 * Q / 2);
        // Measured from the desired direction, not from +x.
        let up = Frame::new(v(0, 5), 1);
        assert_eq!(up.pseudo_angle(v(0, 1))?, PseudoAngle::ZERO);
        assert_eq!(up.pseudo_angle(v(-1, 0))?, PseudoAngle::LEFT);
        assert_eq!(up.pseudo_angle(v(0, -1))?, PseudoAngle::BEHIND);
        Ok(())
    }

    #[test]
    fn pseudo_angle_is_monotone_round_the_circle() -> Result<(), CleanroomMathError> {
        let frame = Frame::new(v(1, 0), 0);
        // From just past −180° to +180° in binary-angle steps.
        let mut previous = PseudoAngle::BEHIND_FROM_RIGHT;
        for step in 1..=65_536u32 {
            let raw = (32_768 + step) % 65_536;
            let angle = SimAngle(u16::try_from(raw).unwrap_or(0));
            let p = frame.pseudo_angle(SimVec2::new(angle.cos(), angle.sin()))?;
            assert!(p >= previous, "step {step}: {p:?} < {previous:?}");
            if step % 8 == 0 {
                assert!(p > PseudoAngle::BEHIND_FROM_RIGHT);
            }
            previous = p;
        }
        assert_eq!(previous, PseudoAngle::BEHIND);
        Ok(())
    }

    #[test]
    fn pseudo_angle_of_zero_vector_is_an_error_and_zero_frame_falls_back() {
        let frame = Frame::new(v(1, 0), 0);
        assert_eq!(
            frame.pseudo_angle(SimVec2::ZERO),
            Err(CleanroomMathError::ZeroVector)
        );
        let fallback = Frame::new(SimVec2::ZERO, 9);
        assert_eq!(
            fallback.forward(),
            super::super::fixed::fallback_direction(9)
        );
        assert_eq!(
            fallback.pseudo_angle(fallback.forward()),
            Ok(PseudoAngle::ZERO)
        );
    }

    #[test]
    fn pseudo_angle_of_binary_angles() -> Result<(), CleanroomMathError> {
        assert_eq!(PseudoAngle::of_angle(SimAngle::ZERO)?, PseudoAngle::ZERO);
        assert_eq!(PseudoAngle::of_angle(SimAngle::DEG_90)?, PseudoAngle::LEFT);
        assert_eq!(
            PseudoAngle::of_angle(SimAngle::DEG_180)?,
            PseudoAngle::BEHIND
        );
        assert_eq!(
            PseudoAngle::of_angle(SimAngle::DEG_270)?,
            PseudoAngle::RIGHT
        );
        Ok(())
    }

    #[test]
    fn tangents_of_a_three_four_five_disc_are_pinned() -> Result<(), CleanroomMathError> {
        // d = 5, R = 3: √(d² − R²) = 4, tangents (0.8, ∓0.6) truncated toward zero.
        let view = disc_tangents(v(5, 0), s(3), 0)?;
        let right = SimVec2::new(
            SimScalar::from_raw(3_435_973_836),
            SimScalar::from_raw(-2_576_980_377),
        );
        let left = SimVec2::new(
            SimScalar::from_raw(3_435_973_836),
            SimScalar::from_raw(2_576_980_377),
        );
        assert_eq!(view, DiscView::Outside { right, left });
        // A zero radius sees the centre direction on both sides.
        let point = disc_tangents(v(0, 4), SimScalar::ZERO, 0)?;
        assert_eq!(point.edges(), (v(0, 1), v(0, 1)));
        Ok(())
    }

    #[test]
    fn tangents_on_and_inside_the_disc_block_the_half_plane() -> Result<(), CleanroomMathError> {
        let inside = disc_tangents(v(2, 0), s(3), 0)?;
        assert_eq!(
            inside,
            DiscView::Touching {
                right: v(0, -1),
                left: v(0, 1)
            }
        );
        let on = disc_tangents(v(0, 3), s(3), 0)?;
        assert_eq!(
            on,
            DiscView::Touching {
                right: v(1, 0),
                left: v(-1, 0)
            }
        );
        // Coincident centres take the neighbour's fallback direction.
        let towards = super::super::fixed::fallback_direction(4);
        let coincident = disc_tangents(SimVec2::ZERO, s(1), 4)?;
        assert_eq!(
            coincident,
            DiscView::Touching {
                right: SimVec2::new(towards.y, -towards.x),
                left: SimVec2::new(-towards.y, towards.x),
            }
        );
        assert_eq!(
            disc_tangents(v(5, 0), -s(1), 0),
            Err(CleanroomMathError::InvalidRing)
        );
        Ok(())
    }

    #[test]
    fn arcs_ahead_beside_and_behind() -> Result<(), CleanroomMathError> {
        let frame = Frame::new(v(1, 0), 0);
        let mut out = Vec::new();
        assert_eq!(push_blocked_arc(&mut out, &frame, v(5, 0), s(3), 7, 1)?, 1);
        assert!(out[0].lo < PseudoAngle::ZERO && out[0].hi > PseudoAngle::ZERO);
        assert_eq!(out[0].lo.raw(), -out[0].hi.raw());
        out.clear();
        // Exactly beside (+90°): the arc is centred on LEFT.
        assert_eq!(push_blocked_arc(&mut out, &frame, v(0, 5), s(3), 7, 1)?, 1);
        assert!(out[0].lo < PseudoAngle::LEFT && out[0].hi > PseudoAngle::LEFT);
        out.clear();
        // Straight behind: split into [lo, 2] and [−2, hi].
        assert_eq!(push_blocked_arc(&mut out, &frame, v(-5, 0), s(3), 7, 1)?, 2);
        assert_eq!(out[0].hi, PseudoAngle::BEHIND);
        assert_eq!(out[1].lo, PseudoAngle::BEHIND_FROM_RIGHT);
        assert_eq!(out[0].hi_edge, v(-1, 0));
        assert_eq!(out[1].lo_edge, v(-1, 0));
        assert_eq!(out[0].lo.raw(), -out[1].hi.raw());
        out.clear();
        // A touching body behind blocks exactly the back half-plane.
        assert_eq!(push_blocked_arc(&mut out, &frame, v(-1, 0), s(3), 7, 1)?, 2);
        assert_eq!(
            (out[0].lo, out[0].hi),
            (PseudoAngle::LEFT, PseudoAngle::BEHIND)
        );
        assert_eq!(
            (out[1].lo, out[1].hi),
            (PseudoAngle::BEHIND_FROM_RIGHT, PseudoAngle::RIGHT)
        );
        Ok(())
    }

    fn arc(lo: i64, hi: i64, neighbour: u32, flags: u8) -> BlockedArc {
        BlockedArc {
            lo: PseudoAngle::from_raw(lo),
            hi: PseudoAngle::from_raw(hi),
            lo_edge: SimVec2::from_i32(i32::try_from(neighbour).unwrap_or(0), 0),
            hi_edge: SimVec2::from_i32(0, i32::try_from(neighbour).unwrap_or(0)),
            flags,
            neighbour,
        }
    }

    #[test]
    fn merge_returns_none_when_direction_zero_is_free() {
        let mut arcs = vec![arc(Q / 4, Q / 2, 1, 1), arc(-Q, -Q / 8, 2, 1)];
        assert_eq!(
            merge_connected_to_zero(&mut arcs, PseudoAngle::from_raw(0), 0),
            None
        );
        assert_eq!(
            merge_connected_to_zero(&mut [], PseudoAngle::from_raw(10), 0),
            None
        );
    }

    #[test]
    fn merge_follows_chains_on_both_sides_regardless_of_order() {
        // The clockwise chain the prototype's two-pass scan misses: [−1.5, −0.9] reaches the
        // component only through [−1, −0.1].
        let base = [
            arc(-Q / 5, 3 * Q / 10, 1, 1),
            arc(-Q, -Q / 10, 2, 2),
            arc(-3 * Q / 2, -9 * Q / 10, 3, 4),
            arc(Q / 4, Q, 4, 8),
            arc(3 * Q / 2, 2 * Q, 5, 16),
        ];
        let expected = MergedArc {
            lo: PseudoAngle::from_raw(-3 * Q / 2),
            hi: PseudoAngle::from_raw(Q),
            lo_edge: v(3, 0),
            hi_edge: v(0, 4),
            flags: 1 | 2 | 4 | 8,
        };
        let mut order: Vec<usize> = (0..base.len()).collect();
        for rotation in 0..base.len() {
            order.rotate_left(1);
            for reverse in [false, true] {
                let mut arcs: Vec<BlockedArc> = order.iter().map(|&i| base[i]).collect();
                if reverse {
                    arcs.reverse();
                }
                assert_eq!(
                    merge_connected_to_zero(&mut arcs, PseudoAngle::ZERO, 0),
                    Some(expected),
                    "rotation {rotation}, reverse {reverse}"
                );
            }
        }
    }

    #[test]
    fn merge_join_tolerance_is_inclusive() {
        let join = PseudoAngle::from_raw(100);
        let mut touching = vec![arc(-10, 10, 1, 1), arc(110, 500, 2, 1)];
        assert_eq!(
            merge_connected_to_zero(&mut touching, join, 0).map(|m| m.hi.raw()),
            Some(500)
        );
        let mut apart = vec![arc(-10, 10, 1, 1), arc(111, 500, 2, 1)];
        assert_eq!(
            merge_connected_to_zero(&mut apart, join, 0).map(|m| m.hi.raw()),
            Some(10)
        );
    }

    #[test]
    fn merge_coincident_arcs_ties_by_neighbour_id() {
        let mut a = vec![arc(-Q, Q, 9, 1), arc(-Q, Q, 3, 2)];
        let mut b = vec![arc(-Q, Q, 3, 2), arc(-Q, Q, 9, 1)];
        let ma = merge_connected_to_zero(&mut a, PseudoAngle::ZERO, 0);
        assert_eq!(ma, merge_connected_to_zero(&mut b, PseudoAngle::ZERO, 0));
        assert_eq!(
            ma.map(|m| (m.lo_edge, m.hi_edge, m.flags)),
            Some((v(3, 0), v(0, 3), 3))
        );
    }

    #[test]
    fn merge_filters_by_required_flags() {
        let mut arcs = vec![
            arc(-Q / 4, Q / 4, 1, 4),
            arc(Q / 4, Q, 2, 1),
            arc(-Q, -Q / 4, 3, 5),
        ];
        let hard = merge_connected_to_zero(&mut arcs, PseudoAngle::ZERO, 4);
        assert_eq!(
            hard.map(|m| (m.lo.raw(), m.hi.raw(), m.flags)),
            Some((-Q, Q / 4, 5))
        );
        let mut soft_only = vec![arc(-Q / 4, Q / 4, 1, 1)];
        assert_eq!(
            merge_connected_to_zero(&mut soft_only, PseudoAngle::ZERO, 4),
            None
        );
    }

    #[test]
    fn truncated_hit_distances() -> Result<(), CleanroomMathError> {
        let east = v(1, 0);
        assert_eq!(truncated_hit(v(5, 0), east, s(3))?, Some(s(2)));
        // perp = 3 = R: grazing is not a hit; behind is not a hit.
        assert_eq!(truncated_hit(v(5, 3), east, s(3))?, None);
        assert_eq!(truncated_hit(v(-5, 0), east, s(3))?, None);
        assert_eq!(truncated_hit(v(0, 1), east, s(3))?, None);
        // Already within R: negative distance.
        assert_eq!(truncated_hit(v(5, 0), east, s(6))?, Some(-s(1)));
        // perp 3, R 5: hit at 8 − 4.
        assert_eq!(truncated_hit(v(8, -3), east, s(5))?, Some(s(4)));
        assert_eq!(
            truncated_hit(v(5, 0), east, -s(1)),
            Err(CleanroomMathError::InvalidRing)
        );
        Ok(())
    }
}
