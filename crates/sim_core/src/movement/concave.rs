//! The concave as a goal (plan `2026-11-20-contact-solver` G-2, G-3, Amendment 7 item 2).
//!
//! # Responsibility
//! The geometry of the ring round a chase target, the circle on which the unit's weapon just
//! reaches it (the band's outer edge):
//! - [`blocking_interval`]: the arc a body blocks on the circle of radius `ρ` round the target
//!   (G-2);
//! - [`is_free`]: whether an angle lies outside every blocked arc;
//! - [`choose_slot`]: the free angle nearest the unit's bearing, ties clockwise (G-3);
//! - [`slot_point`]: the point at an angle on the circle.
//!
//! It also owns the polar horizon's free-arc search ([`FreeArcList`]): the complement of the
//! blocked intervals round a walker, the bearing nearest its goal, and which free arc's end that
//! bearing was inset from ([`ArcEnd`], read by `D-B304′` in `movement::horizon` to find the body
//! whose shadow set it).
//!
//! # How it fits
//! The solver pipeline's ring rule (`movement::ring`) runs these over the tick-start snapshot
//! for every chase. There are no claims: occupancy is geometry only (Amendment 7, item 2), so no
//! unit's choice depends on another's choice this tick. Angles are `SimAngle` binary units
//! (65,536 per turn) from `atan2`, so no float or trigonometric library is involved.
//!
//! # Invariants
//! - An angle is free when it lies strictly outside every blocked interval.
//! - The chosen angle depends on the bearing and the set of intervals only; equal distances go
//!   clockwise (decreasing angle), so no id decides.
//! - A free arc's ends are exactly blocked intervals' bounds: its start is one unit past an
//!   interval's counter-clockwise bound `centre + half`, its end an interval's clockwise bound
//!   `centre − half` (modulo 65,536), so [`ArcEnd::is_set_by`] matches by equality, no tolerance.

use super::math::{checked_vec_add, checked_vec_scale};
use super::MovementMathError;
use sim_types::{SimAngle, SimScalar, SimVec2};

/// Half a turn in binary angle units: an interval this wide blocks the whole circle.
pub(crate) const HALF_TURN: u16 = 32_768;

/// An arc of the slot circle that a body blocks: `centre ± half`, binary units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArcInterval {
    /// The direction from the target to the blocking body.
    pub centre: SimAngle,
    /// Half the blocked width; [`HALF_TURN`] blocks every angle.
    pub half: u16,
}

impl ArcInterval {
    /// Whether `angle` lies inside the interval (its ends included).
    #[must_use]
    pub(crate) fn blocks(self, angle: SimAngle) -> bool {
        self.half >= HALF_TURN || self.centre.diff(angle).unsigned_abs() <= self.half
    }
}

/// The interval that a body of radius `other_radius` at `other` blocks for a unit of radius
/// `radius` on the circle of radius `rho` round `target`, or `None` when it blocks no point of it
/// (G-2, exact since plan Amendment 11, P1).
///
/// A point of the circle at angle `φ` is blocked when the unit's disc there would overlap the
/// body's: `ρ² + d² − 2ρd·cos(φ − β) < R²`, with `d` the body's distance from the target, `β` its
/// bearing and `R = r + r_o`. The blocked arc is `β ± acos(c)` with `c = (ρ² + d² − R²) / (2ρd)`:
/// the whole circle when `c ≤ −1`, nothing when `c ≥ 1`. The half-width is computed as
/// `atan2(√(1 − c²), c)`, so no trigonometric table is involved.
///
/// # Errors
/// An unrepresentable distance or ratio.
pub(crate) fn blocking_interval(
    target: SimVec2,
    rho: SimScalar,
    radius: SimScalar,
    other: SimVec2,
    other_radius: SimScalar,
) -> Result<Option<ArcInterval>, MovementMathError> {
    let unrepresentable = || MovementMathError::Unrepresentable;
    let reach = radius
        .checked_add(other_radius)
        .ok_or_else(unrepresentable)?;
    let distance = super::checked_distance(other, target).ok_or_else(unrepresentable)?;
    let off_circle = distance.checked_sub(rho).ok_or_else(unrepresentable)?;
    if off_circle.abs() >= reach {
        return Ok(None);
    }
    let centre = SimAngle::atan2(
        other.y.saturating_sub(target.y),
        other.x.saturating_sub(target.x),
    );
    let whole = Some(ArcInterval {
        centre,
        half: HALF_TURN,
    });
    if distance == SimScalar::ZERO {
        return Ok(whole);
    }
    let square = |v: SimScalar| v.checked_mul(v).ok_or_else(unrepresentable);
    let numerator = square(rho)?
        .checked_add(square(distance)?)
        .and_then(|sum| sum.checked_sub(square(reach).ok()?))
        .ok_or_else(unrepresentable)?;
    let denominator = rho
        .checked_mul(distance)
        .and_then(|product| product.checked_mul(SimScalar::from_num(2)))
        .ok_or_else(unrepresentable)?;
    let cosine = numerator
        .checked_div(denominator)
        .ok_or_else(unrepresentable)?;
    if cosine <= -SimScalar::ONE {
        return Ok(whole);
    }
    if cosine >= SimScalar::ONE {
        return Ok(None);
    }
    let sine = SimScalar::ONE
        .checked_sub(square(cosine)?)
        .ok_or_else(unrepresentable)?
        .max(SimScalar::ZERO)
        .sqrt()
        .map_err(|_| unrepresentable())?;
    Ok(Some(ArcInterval {
        centre,
        half: SimAngle::atan2(sine, cosine).raw(),
    }))
}

/// Whether `angle` lies outside every interval of `intervals`.
#[must_use]
pub(crate) fn is_free(angle: SimAngle, intervals: &[ArcInterval]) -> bool {
    intervals.iter().all(|interval| !interval.blocks(angle))
}

/// The free angle nearest `bearing` among the bearing itself and the outer ends of every blocked
/// interval, for which `admissible` holds (G-3: inside the leash and the unit's terrain domain);
/// equal distances go clockwise. `None` when no candidate is free.
pub(crate) fn choose_slot(
    bearing: SimAngle,
    intervals: &[ArcInterval],
    mut admissible: impl FnMut(SimAngle) -> bool,
) -> Option<SimAngle> {
    let ends = intervals
        .iter()
        .filter(|i| i.half < HALF_TURN)
        .flat_map(|interval| {
            let past = interval.half.saturating_add(1);
            [
                SimAngle::from_raw(interval.centre.raw().wrapping_add(past)),
                SimAngle::from_raw(interval.centre.raw().wrapping_sub(past)),
            ]
        });
    let mut best: Option<(u16, bool, SimAngle)> = None;
    for candidate in std::iter::once(bearing).chain(ends) {
        if !is_free(candidate, intervals) {
            continue;
        }
        let turn = bearing.diff(candidate);
        // Ties: clockwise (a negative turn) first.
        let key = (turn.unsigned_abs(), turn >= 0, candidate);
        if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) && admissible(candidate) {
            best = Some(key);
        }
    }
    best.map(|(_, _, angle)| angle)
}

/// The point at `angle` on the circle of radius `rho` round `target`.
///
/// # Errors
/// An unrepresentable product or sum.
pub(crate) fn slot_point(
    target: SimVec2,
    rho: SimScalar,
    angle: SimAngle,
) -> Result<SimVec2, MovementMathError> {
    checked_vec_add(
        target,
        checked_vec_scale(SimVec2::new(angle.cos(), angle.sin()), rho)?,
    )
}

/// Full turn in binary angle units (`2^16`).
pub(crate) const FULL_TURN: u32 = 65_536;

/// Stack capacity of [`FreeArcList`] (covers up to 32 wrap-splitting blockers without heap use).
const STACK_ARC_CAP: usize = 64;

/// Losslessly wraps an unwrapped `u32` binary angle modulo `65_536` into [`SimAngle`].
#[must_use]
pub(crate) const fn wrap_binary_angle(raw: u32) -> SimAngle {
    let [b0, b1, _, _] = raw.to_le_bytes();
    SimAngle::from_raw(u16::from_le_bytes([b0, b1]))
}

/// Decays a Q10 lateral turn preference (`[-1024, 1024]`) when desired heading is clear.
#[must_use]
pub(crate) const fn decay_side_pref(side_pref: i16) -> i16 {
    let num = super::tuning::HORIZON_SIDE_DECAY_NUM;
    let den = super::tuning::HORIZON_SIDE_DECAY_DEN;
    (side_pref / den) * num + ((side_pref % den) * num) / den
}

/// Updates a Q10 lateral turn preference (`[-1024, 1024]`) after a signed binary-angle `turn`.
#[must_use]
pub(crate) fn update_side_pref(side_pref: i16, turn: i16) -> i16 {
    if turn.unsigned_abs() <= super::tuning::HORIZON_SIDE_TURN_DEADZONE {
        return decay_side_pref(side_pref);
    }
    let clamped = side_pref.clamp(
        -super::tuning::HORIZON_SIDE_MAX,
        super::tuning::HORIZON_SIDE_MAX,
    );
    let target = if turn > 0 {
        super::tuning::HORIZON_SIDE_MAX
    } else {
        -super::tuning::HORIZON_SIDE_MAX
    };
    i16::midpoint(clamped, target)
}

/// A maximal contiguous unblocked half-open interval `[start, end)` of binary angles on `S^1`.
///
/// When the whole circle is free, `start = 0` and `end = 65_536`. Otherwise `0 <= start < 65_536`
/// and `start < end < start + 65_536` (a free arc wrapping across `0` has `end > 65_536`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct FreeArc {
    /// Inclusive start in binary angle units (`0..65_536`).
    pub start: u32,
    /// Exclusive end in unwrapped binary angle units (`start + 1 ..= start + 65_536`).
    pub end: u32,
}

impl FreeArc {
    /// Angular width in binary angle units (`1..=65_536`).
    #[must_use]
    pub(crate) const fn width(self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// The arc's inclusive bounds `(lo, hi)` (unwrapped binary angle units) inset at each end by
    /// up to `max_margin` clearance, but never by more than `7 / 20` of a narrow arc's span
    /// ([`super::tuning::HORIZON_ARC_MARGIN_NUM`] / [`super::tuning::HORIZON_ARC_MARGIN_DEN`]), so
    /// `lo <= hi` for every non-empty arc. These are the bearings polar steering may choose.
    #[must_use]
    pub(crate) fn margin_bounds(self, max_margin: u16) -> (u32, u32) {
        let inclusive_span = self.width() - 1;
        let margin = u32::from(max_margin).min(
            inclusive_span * super::tuning::HORIZON_ARC_MARGIN_NUM
                / super::tuning::HORIZON_ARC_MARGIN_DEN,
        );
        (self.start + margin, self.end - 1 - margin)
    }

    /// The ends `lo` and `hi` of [`Self::margin_bounds`] as bearings, each with the arc end it
    /// was inset from: `lo` from the start ([`ArcEnd::Start`]), `hi` from the end
    /// ([`ArcEnd::End`]).
    #[must_use]
    fn inset_ends(self, max_margin: u16) -> [(u32, ArcEnd); 2] {
        let (lo, hi) = self.margin_bounds(max_margin);
        [
            (lo, ArcEnd::Start(wrap_binary_angle(self.start))),
            (hi, ArcEnd::End(wrap_binary_angle(self.end))),
        ]
    }

    /// Whether `angle` lies inside `[start, end)` modulo `65_536`.
    #[must_use]
    pub(crate) fn contains(self, angle: SimAngle) -> bool {
        let raw = u32::from(angle.raw());
        (self.start..self.end).contains(&raw) || (self.start..self.end).contains(&(raw + FULL_TURN))
    }
}

/// The end of a free arc that a bearing chosen by the free-arc search was inset from (plan
/// `2026-11-28-unified-crowd-horizon` §28.4, `D-B304′`), as the bearing of that end.
///
/// A free arc `[start, end)` is bounded by blocked intervals: `Start(start)` is the arc's
/// clockwise end, one unit past the counter-clockwise bound `centre + half` of the interval that
/// sets it; `End(end)` is its counter-clockwise end, the first blocked bearing, the clockwise bound
/// `centre − half` of the interval that sets it. Both are binary angles modulo 65,536.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArcEnd {
    /// The arc's clockwise end, its first free bearing.
    Start(SimAngle),
    /// The arc's counter-clockwise end, the first bearing blocked past it.
    End(SimAngle),
}

impl ArcEnd {
    /// Whether `interval`'s bound is exactly this end: for [`ArcEnd::Start`] its
    /// counter-clockwise bound plus one, for [`ArcEnd::End`] its clockwise bound (binary angle
    /// units modulo 65,536). A merged run of intervals has its end set by the interval that
    /// reaches furthest, and only that one matches.
    #[must_use]
    pub(crate) fn is_set_by(self, interval: ArcInterval) -> bool {
        let centre = interval.centre.raw();
        match self {
            Self::Start(angle) => centre.wrapping_add(interval.half).wrapping_add(1) == angle.raw(),
            Self::End(angle) => centre.wrapping_sub(interval.half) == angle.raw(),
        }
    }
}

/// The free-arc search's cost key of one candidate bearing: the cost (turn, continuity, side
/// hysteresis and rotary bias), the turn's size and whether it turns counter-clockwise; smaller
/// wins, so equal costs go to the smaller turn and then clockwise.
type SearchKey = (i32, i32, bool);

/// The free-arc search's answer ([`FreeArcList::closest_choice`]): the chosen bearing, the side
/// preference updated by its turn, and the arc end it was inset from (`None` when the desired
/// bearing itself is free and chosen).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArcChoice {
    /// The chosen bearing.
    pub angle: SimAngle,
    /// The Q10 side preference after the turn to `angle` (`[-1024, 1024]`).
    pub side_pref: i16,
    /// The free arc's end `angle` was inset from; `None` when `angle` is the desired bearing.
    pub inset_from: Option<ArcEnd>,
}

/// Stack-backed complement of blocked [`ArcInterval`]s on `S^1`.
// PERFORMANCE RATIONALE:
// Why: Polar horizon steering and engagement-ring scans subtract angular shadows for every active
//      mover each tick; heap-allocating `Vec`s per unit would violate steady-state zero-allocation.
// What: Store up to 64 maximal free arcs inline on the stack and sort up to 64 split linear
//      segments on the stack, spilling to a retained workspace `Vec` only past 32 blockers.
// Trade-off: 512 bytes of stack frame during arc subtraction for zero per-tick heap allocations.
#[derive(Debug, Clone)]
pub(crate) struct FreeArcList {
    arcs: [FreeArc; STACK_ARC_CAP],
    len: usize,
}

impl FreeArcList {
    /// Empty complement (entire circle blocked).
    #[must_use]
    pub(crate) const fn empty() -> Self {
        Self {
            arcs: [FreeArc { start: 0, end: 0 }; STACK_ARC_CAP],
            len: 0,
        }
    }

    /// Full circle `[0, 65_536)` free.
    #[must_use]
    pub(crate) const fn full() -> Self {
        let mut arcs = [FreeArc { start: 0, end: 0 }; STACK_ARC_CAP];
        arcs[0] = FreeArc {
            start: 0,
            end: FULL_TURN,
        };
        Self { arcs, len: 1 }
    }

    /// Whether every angle on `S^1` is blocked.
    #[must_use]
    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Slice of maximal contiguous free arcs on `S^1`.
    #[must_use]
    pub(crate) fn as_slice(&self) -> &[FreeArc] {
        &self.arcs[..self.len]
    }

    /// Exact sum of free binary angle units in `0..=65_536`.
    #[must_use]
    pub(crate) fn total_free_units(&self) -> u32 {
        self.as_slice().iter().map(|arc| arc.width()).sum()
    }

    /// Whether `angle` lies inside any free arc of the complement.
    #[must_use]
    pub(crate) fn contains_angle(&self, angle: SimAngle) -> bool {
        self.as_slice().iter().any(|arc| arc.contains(angle))
    }

    /// These free arcs less those whose index `i` has bit `i` of `dropped` set (an arc of the
    /// list is removed whole; the others keep their order).
    #[must_use]
    pub(crate) fn without(&self, dropped: u64) -> Self {
        let mut kept = Self::empty();
        for (index, &arc) in self.as_slice().iter().enumerate() {
            if dropped & (1_u64 << index) == 0 {
                kept.arcs[kept.len] = arc;
                kept.len += 1;
            }
        }
        kept
    }

    /// Computes the exact complement of `blocked` on `S^1`.
    pub(crate) fn subtract_intervals(
        blocked: &[ArcInterval],
        workspace_scratch: &mut Vec<(u32, u32)>,
    ) -> Self {
        if blocked.is_empty() {
            return Self::full();
        }
        if blocked.iter().any(|b| b.half >= HALF_TURN) {
            return Self::empty();
        }
        if blocked.len() <= STACK_ARC_CAP / 2 {
            let mut stack_segs = [(0_u32, 0_u32); STACK_ARC_CAP];
            let mut count = 0_usize;
            for interval in blocked {
                let c = interval.centre.raw();
                let lo = c.wrapping_sub(interval.half);
                let hi = c.wrapping_add(interval.half);
                if lo <= hi {
                    stack_segs[count] = (u32::from(lo), u32::from(hi) + 1);
                    count += 1;
                } else {
                    stack_segs[count] = (0, u32::from(hi) + 1);
                    stack_segs[count + 1] = (u32::from(lo), FULL_TURN);
                    count += 2;
                }
            }
            return Self::from_segments(&mut stack_segs[..count]);
        }
        workspace_scratch.clear();
        for interval in blocked {
            let c = interval.centre.raw();
            let lo = c.wrapping_sub(interval.half);
            let hi = c.wrapping_add(interval.half);
            if lo <= hi {
                workspace_scratch.push((u32::from(lo), u32::from(hi) + 1));
            } else {
                workspace_scratch.push((0, u32::from(hi) + 1));
                workspace_scratch.push((u32::from(lo), FULL_TURN));
            }
        }
        Self::from_segments(workspace_scratch.as_mut_slice())
    }

    fn from_segments(segs: &mut [(u32, u32)]) -> Self {
        if segs.is_empty() {
            return Self::full();
        }
        segs.sort_unstable_by_key(|&(s, _)| s);
        let mut arcs = [FreeArc { start: 0, end: 0 }; STACK_ARC_CAP];
        let mut len = 0_usize;
        let mut cur_s = segs[0].0;
        let mut cur_e = segs[0].1;
        let mut cursor = 0_u32;
        for &(s, e) in &segs[1..] {
            if s <= cur_e {
                cur_e = cur_e.max(e);
            } else {
                if cur_s > cursor && len < STACK_ARC_CAP {
                    arcs[len] = FreeArc {
                        start: cursor,
                        end: cur_s,
                    };
                    len += 1;
                }
                cursor = cur_e;
                cur_s = s;
                cur_e = e;
            }
        }
        if cur_s > cursor && len < STACK_ARC_CAP {
            arcs[len] = FreeArc {
                start: cursor,
                end: cur_s,
            };
            len += 1;
        }
        if cur_e < FULL_TURN && len < STACK_ARC_CAP {
            arcs[len] = FreeArc {
                start: cur_e,
                end: FULL_TURN,
            };
            len += 1;
        }
        if len >= 2 && arcs[0].start == 0 && arcs[len - 1].end == FULL_TURN {
            let first_end = arcs[0].end;
            let last_start = arcs[len - 1].start;
            arcs.copy_within(1..len - 1, 0);
            arcs[len - 2] = FreeArc {
                start: last_start,
                end: FULL_TURN + first_end,
            };
            len -= 1;
        }
        Self { arcs, len }
    }

    /// Selects the free angle nearest `desired` within `max_turn` binary units and up to
    /// `max_margin` clearance from blockers, applying `side_pref` hysteresis and `right_bias`
    /// rotary preference (ties clockwise). [`Self::closest_choice`] without the arc end.
    #[must_use]
    pub(crate) fn closest_angle_with_margin(
        &self,
        desired: SimAngle,
        max_margin: u16,
        max_turn: u16,
        side_pref: i16,
        right_bias: i32,
        prev_heading: Option<SimAngle>,
    ) -> Option<(SimAngle, i16)> {
        self.closest_choice(
            desired,
            max_margin,
            max_turn,
            side_pref,
            right_bias,
            prev_heading,
        )
        .map(|choice| (choice.angle, choice.side_pref))
    }

    /// Selects the free angle nearest `desired` within `max_turn` binary units and up to
    /// `max_margin` clearance from blockers, applying `side_pref` hysteresis and `right_bias`
    /// rotary preference (ties clockwise), and reports the free arc's end the chosen bearing was
    /// inset from ([`ArcChoice::inset_from`]; `None` when `desired` is free and chosen).
    #[must_use]
    pub(crate) fn closest_choice(
        &self,
        desired: SimAngle,
        max_margin: u16,
        max_turn: u16,
        side_pref: i16,
        right_bias: i32,
        prev_heading: Option<SimAngle>,
    ) -> Option<ArcChoice> {
        if self.is_empty() {
            return None;
        }
        let du = u32::from(desired.raw());
        let free_desired = ArcChoice {
            angle: desired,
            side_pref: decay_side_pref(side_pref),
            inset_from: None,
        };
        // The best candidate so far: its cost key (cost, turn size, counter-clockwise), bearing,
        // signed turn and arc end.
        let mut best: Option<(SearchKey, SimAngle, i16, ArcEnd)> = None;
        for &arc in self.as_slice() {
            if arc.width() >= FULL_TURN {
                return Some(free_desired);
            }
            let (lo, hi) = arc.margin_bounds(max_margin);
            if (lo..=hi).contains(&du) || (lo..=hi).contains(&(du + FULL_TURN)) {
                return Some(free_desired);
            }
            for (raw, end) in arc.inset_ends(max_margin) {
                let cand = wrap_binary_angle(raw);
                let turn = desired.diff(cand);
                if turn.unsigned_abs() > max_turn {
                    continue;
                }
                let turn_i32 = i32::from(turn);
                let cont_pen = prev_heading.map_or(0, |prev| {
                    let v_diff = i32::from(prev.diff(cand).unsigned_abs());
                    let over = (v_diff - i32::from(super::tuning::HORIZON_CONTINUITY_KNEE)).max(0);
                    over * super::tuning::HORIZON_CONTINUITY_WEIGHT
                });
                let cost = turn_i32.abs() * 1_024 + cont_pen
                    - i32::from(side_pref)
                        * turn_i32.signum()
                        * super::tuning::HORIZON_SIDE_HYST_WEIGHT
                    + if turn_i32 < 0 { right_bias } else { 0 };
                let key = (cost, turn_i32.abs(), turn_i32 >= 0);
                if best.is_none_or(|(b_key, _, _, _)| key < b_key) {
                    best = Some((key, cand, turn, end));
                }
            }
        }
        best.map(|(_, angle, turn, end)| ArcChoice {
            angle,
            side_pref: update_side_pref(side_pref, turn),
            inset_from: Some(end),
        })
    }

    /// The margin-inset arc end nearest `desired` on its `side` (the sign of a binary-angle turn
    /// from `desired`: positive counter-clockwise, negative clockwise) within `max_turn` binary
    /// units, with the arc end it was inset from, or `None` when that side holds none (plan
    /// `2026-11-28-unified-crowd-horizon` §28.4 item 3, `D-B304′`).
    ///
    /// The candidates are the ones [`Self::closest_choice`] weighs (each free arc's two
    /// margin-inset ends, `max_margin` as there), restricted to one side and without hysteresis;
    /// equal turns keep the first in arc order. A free `desired` is not a candidate: the caller
    /// asks only when the search turned off it.
    #[must_use]
    pub(crate) fn nearest_end_on_side(
        &self,
        desired: SimAngle,
        max_margin: u16,
        max_turn: u16,
        side: i32,
    ) -> Option<(SimAngle, ArcEnd)> {
        let mut best: Option<(u16, SimAngle, ArcEnd)> = None;
        for &arc in self.as_slice() {
            if arc.width() >= FULL_TURN {
                continue;
            }
            for (raw, end) in arc.inset_ends(max_margin) {
                let cand = wrap_binary_angle(raw);
                let turn = desired.diff(cand);
                let off = turn.unsigned_abs();
                if off <= max_turn
                    && i32::from(turn).signum() == side.signum()
                    && best.is_none_or(|(b, _, _)| off < b)
                {
                    best = Some((off, cand, end));
                }
            }
        }
        best.map(|(_, angle, end)| (angle, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    fn degrees(value: i32) -> SimAngle {
        SimAngle::from_degrees(value)
    }

    /// G-2 against a hand-built ring (exact geometry, plan Amendment 11, P1): on a circle of
    /// radius 2 round the origin, a unit of radius 0.5 is blocked by a body of radius 0.5 on the
    /// circle within `acos(7/8)` ≈ 28.96° of its bearing (the angle at which the two discs touch),
    /// and not by a body off the circle.
    #[test]
    fn free_intervals_match_a_hand_built_ring() -> Result<(), Box<dyn std::error::Error>> {
        let (rho, r) = (SimScalar::from_num(2), SimScalar::HALF);
        let east = blocking_interval(SimVec2::ZERO, rho, r, at(2.0, 0.0), r)?.ok_or("east")?;
        let north = blocking_interval(SimVec2::ZERO, rho, r, at(0.0, 2.0), r)?.ok_or("north")?;
        assert!(blocking_interval(SimVec2::ZERO, rho, r, at(4.5, 0.0), r)?.is_none());
        // acos(7/8) is 28.955°: 5271 or 5272 binary units.
        assert!((5270..=5273).contains(&east.half), "{}", east.half);
        let intervals = [east, north];
        for (angle, free) in [
            (0, false),
            (28, false),
            (30, true),
            (45, true),
            (60, true),
            (62, false),
            (180, true),
        ] {
            assert_eq!(is_free(degrees(angle), &intervals), free, "{angle}°");
        }
        // A ring too small for the pair blocks everything.
        let whole = blocking_interval(SimVec2::ZERO, SimScalar::HALF, r, at(0.5, 0.0), r)?;
        assert_eq!(whole.map(|i| i.half), Some(HALF_TURN));
        Ok(())
    }

    /// P1 against §4's capacity: filling a ring one body at a time, each at the free angle nearest
    /// the last, places `C = ⌊π / asin(r / ρ)⌋` bodies, for every ring the arc family draws
    /// (`ρ = P + r + R`). The old half-width `asin(2r / ρ)` placed fewer, and none beyond one at
    /// `ρ ≤ 2r`.
    #[test]
    fn a_ring_filled_greedily_holds_its_capacity() -> Result<(), Box<dyn std::error::Error>> {
        let mut checked = 0;
        for pillar in [0.5_f64, 1.0, 1.5, 2.0, 2.5] {
            for range in [0.1, 0.5, 1.0, 2.0, 4.0] {
                for radius in [0.375, 0.5, 0.5625, 0.625, 0.75, 0.875, 1.0] {
                    let rho = pillar + radius + range;
                    let half = (radius / rho).asin();
                    let capacity = (1_u32..=256)
                        .take_while(|&k| f64::from(k) * half <= std::f64::consts::PI)
                        .count();
                    let (rho, r) = (SimScalar::from_num(rho), SimScalar::from_num(radius));
                    let mut placed: Vec<SimVec2> = Vec::new();
                    let mut bearing = SimAngle::from_raw(0);
                    loop {
                        let intervals = placed
                            .iter()
                            .map(|&p| blocking_interval(SimVec2::ZERO, rho, r, p, r))
                            .collect::<Result<Vec<_>, _>>()?
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>();
                        let Some(angle) = choose_slot(bearing, &intervals, |_| true) else {
                            break;
                        };
                        placed.push(slot_point(SimVec2::ZERO, rho, angle)?);
                        bearing = angle;
                    }
                    // Q32.32 rounding may cost the last place when the fit is within a hair.
                    assert!(
                        placed.len() == capacity || placed.len() + 1 == capacity,
                        "P {pillar} R {range} r {radius}: {} placed, capacity {capacity}",
                        placed.len()
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 175);
        Ok(())
    }

    /// G-3: the bearing itself when free; else the nearer end of the interval blocking it; and an
    /// exact tie goes clockwise.
    #[test]
    fn the_nearest_free_angle_is_chosen_and_ties_go_clockwise() {
        let interval = ArcInterval {
            centre: degrees(90),
            half: 4096,
        };
        assert_eq!(
            choose_slot(degrees(180), &[interval], |_| true),
            Some(degrees(180))
        );
        // The bearing sits on the interval's centre: both ends are equally far; clockwise wins.
        let chosen = choose_slot(degrees(90), &[interval], |_| true);
        assert_eq!(chosen.map(SimAngle::raw), Some(degrees(90).raw() - 4097));
        // With the clockwise end inadmissible, the other end.
        let other = choose_slot(degrees(90), &[interval], |a| a.raw() > degrees(90).raw());
        assert_eq!(other.map(SimAngle::raw), Some(degrees(90).raw() + 4097));
        // Nothing free.
        let all = ArcInterval {
            centre: degrees(0),
            half: HALF_TURN,
        };
        assert_eq!(choose_slot(degrees(10), &[all], |_| true), None);
    }

    /// `without` removes exactly the arcs whose bits are set and keeps the others in order,
    /// including the arc that wraps across zero; no bit set keeps the list as it is.
    #[test]
    fn without_drops_exactly_the_marked_arcs() {
        let blocked = [
            ArcInterval {
                centre: SimAngle::from_raw(1_000),
                half: 100,
            },
            ArcInterval {
                centre: SimAngle::from_raw(20_000),
                half: 100,
            },
            ArcInterval {
                centre: SimAngle::from_raw(40_000),
                half: 100,
            },
        ];
        let list = FreeArcList::subtract_intervals(&blocked, &mut Vec::new());
        assert_eq!(list.as_slice().len(), 3);
        assert_eq!(list.without(0).as_slice(), list.as_slice());
        let kept = list.without(0b010);
        assert_eq!(kept.as_slice(), [list.as_slice()[0], list.as_slice()[2]]);
        assert!(list.without(0b111).is_empty());
        assert!(
            list.as_slice()[2].end > FULL_TURN,
            "premise: the last arc wraps"
        );
        assert_eq!(list.without(0b011).as_slice(), [list.as_slice()[2]]);
    }

    #[test]
    fn free_arc_list_agrees_with_is_free_and_is_permutation_invariant() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0xFCA1_2026);
        let mut scratch = Vec::new();
        for trial in 0..80_u32 {
            let count = rng.gen_range::<u32, _>(0..40) as usize;
            let mut intervals = Vec::with_capacity(count);
            for _ in 0..count {
                intervals.push(ArcInterval {
                    centre: SimAngle::from_raw(rng.gen::<u16>()),
                    half: rng.gen_range::<u16, _>(0..20_000),
                });
            }
            let free = FreeArcList::subtract_intervals(&intervals, &mut scratch);
            let step = if trial < 12 { 1_u32 } else { 17_u32 };
            let mut counted = 0_u32;
            let mut k = 0_u32;
            while k < FULL_TURN {
                let angle = wrap_binary_angle(k);
                let expected = is_free(angle, &intervals);
                assert_eq!(
                    free.contains_angle(angle),
                    expected,
                    "trial {trial} angle {k}"
                );
                if expected {
                    counted += 1;
                }
                k += step;
            }
            if step == 1 {
                assert_eq!(free.total_free_units(), counted);
            }
            let mut reversed = intervals.clone();
            reversed.reverse();
            let free_rev = FreeArcList::subtract_intervals(&reversed, &mut scratch);
            assert_eq!(free.total_free_units(), free_rev.total_free_units());
            assert_eq!(free.as_slice(), free_rev.as_slice());
        }
    }

    #[test]
    fn closest_angle_with_margin_has_no_zero_crossing_seam_and_respects_hysteresis(
    ) -> Result<(), &'static str> {
        let mut scratch = Vec::new();
        // Single blocker at 180°: 2° lies well clear of blockers across 0° and stays unshifted.
        let opposite = [ArcInterval {
            centre: degrees(180),
            half: 4_096,
        }];
        let free = FreeArcList::subtract_intervals(&opposite, &mut scratch);
        let (chosen, pref) = free
            .closest_angle_with_margin(SimAngle::from_raw(364), 522, u16::MAX, 500, 0, None)
            .ok_or("expected open angle")?;
        assert_eq!(chosen, SimAngle::from_raw(364));
        assert_eq!(pref, 400);

        // Symmetric blocker directly ahead at 0°: zero pref ties clockwise; positive pref picks CCW.
        let ahead = [ArcInterval {
            centre: SimAngle::ZERO,
            half: 4_096,
        }];
        let free_ahead = FreeArcList::subtract_intervals(&ahead, &mut scratch);
        let (cw, cw_pref) = free_ahead
            .closest_angle_with_margin(SimAngle::ZERO, 200, u16::MAX, 0, 0, None)
            .ok_or("expected cw angle")?;
        assert!(SimAngle::ZERO.diff(cw) < 0, "ties break clockwise: {cw:?}");
        assert!(cw_pref < 0);
        let (ccw, ccw_pref) = free_ahead
            .closest_angle_with_margin(SimAngle::ZERO, 200, u16::MAX, 800, 0, None)
            .ok_or("expected ccw angle")?;
        assert!(
            SimAngle::ZERO.diff(ccw) > 0,
            "positive side_pref holds CCW: {ccw:?}"
        );
        assert!(ccw_pref > 0);
        Ok(())
    }

    /// Plan Amendment 24 §28.7 test 8 (`D-B304′`): the search reports the free arc's end it inset
    /// its bearing from, and the exact bound match finds the interval, and through the tags the
    /// body, that set it. Shadows A (−10°..50°, body 7) and B (40°..80°, body 3) merge; the free
    /// arc runs from just past 80° to −10°. From 60° the nearer end is the arc's start, set by
    /// the outer body B (A's bound lies inside the merged run and does not match); from 30° it is
    /// the arc's end, set by A. One side only: from 60° the clockwise side's nearest end is the
    /// arc's end.
    #[test]
    fn the_search_reports_the_arc_end_and_the_tag_finds_its_body() {
        let shadows = [
            ArcInterval {
                centre: degrees(20),
                half: 5_461,
            },
            ArcInterval {
                centre: degrees(60),
                half: 3_641,
            },
        ];
        let tags = [7_usize, 3];
        let free = FreeArcList::subtract_intervals(&shadows, &mut Vec::new());
        let setter = |end: ArcEnd| {
            shadows
                .iter()
                .zip(&tags)
                .find(|&(&interval, _)| end.is_set_by(interval))
                .map(|(_, &tag)| tag)
        };
        let from_sixty = free
            .closest_choice(degrees(60), 522, u16::MAX, 0, 0, None)
            .and_then(|choice| choice.inset_from);
        assert!(
            matches!(from_sixty, Some(ArcEnd::Start(_))),
            "{from_sixty:?}"
        );
        assert_eq!(
            from_sixty.and_then(setter),
            Some(3),
            "the outer body sets it"
        );
        let from_thirty = free
            .closest_choice(degrees(30), 522, u16::MAX, 0, 0, None)
            .and_then(|choice| choice.inset_from);
        assert!(
            matches!(from_thirty, Some(ArcEnd::End(_))),
            "{from_thirty:?}"
        );
        assert_eq!(from_thirty.and_then(setter), Some(7));
        let clockwise = free.nearest_end_on_side(degrees(60), 522, u16::MAX, -1);
        assert!(
            matches!(clockwise, Some((_, ArcEnd::End(_)))),
            "{clockwise:?}"
        );
        assert_eq!(clockwise.and_then(|(_, end)| setter(end)), Some(7));
        assert_eq!(free.nearest_end_on_side(degrees(60), 522, 1_000, -1), None);
        let open = FreeArcList::full().closest_choice(degrees(60), 522, u16::MAX, 0, 0, None);
        assert_eq!(
            open.and_then(|choice| choice.inset_from),
            None,
            "a free bearing has no end"
        );
    }
}
