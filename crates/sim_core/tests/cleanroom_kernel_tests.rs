//! # Integration Test: the clean-room fixed-point kernels against a float reference
//!
//! # Responsibility
//! Plan `2026-12-20-cleanroom-movement` WP-C1, through the public API of
//! `sim_core::movement::cleanroom`:
//! - T-F1 (property): on generated neighbour sets, including bodies straight behind and exactly
//!   beside the unit, the union of blocked arcs connected to the desired direction has the same
//!   edges as an `f64` reference built with `atan2`/`asin`, within 2^-20 rad, except on near-ties
//!   (a perturbation of the join tolerance, of direction 0 or of the frame's heading by 1e-7
//!   changes the float choice), where any perturbed choice is accepted. The heading matters for
//!   an arc end exactly straight behind: rounding decides whether the arc is split at the wrap,
//!   and the two pieces join other arcs differently from the whole (the union stops at ±180°);
//! - T-F2 (property): the rounding helpers obey their stated rules for every sign combination;
//! - pinned outputs: one steering scene and one place ring give fixed raw values, so a change of
//!   any kernel's rounding shows here.
//!
//! # How it fits
//! The kernels are pure (no `SimWorld`); no tick calls them before WP-C5, so these tests are
//! their only callers. Floats appear only here, as the reference.
//!
//! # Invariants
//! The float reference is independent of the integer code: tangents by `atan2 ± asin`, the
//! pseudo-angle from `cos`/`sin` of the relative angle, the union by a fixpoint iteration rather
//! than the kernel's sorted sweep.

use proptest::prelude::*;
use sim_core::movement::cleanroom::arcs::{
    merge_connected_to_zero, push_blocked_arc, BlockedArc, Frame, MergedArc, PseudoAngle,
};
use sim_core::movement::cleanroom::fixed::{
    div_round_half_away, div_toward_zero, shr_toward_zero, CleanroomMathError,
};
use sim_core::movement::cleanroom::places::{place_angle, place_count, place_position};
use sim_types::{SimAngle, SimScalar, SimVec2};
use std::f64::consts::PI;

/// The prototype's arc join tolerance, 0.02, as a raw pseudo-angle.
const JOIN_RAW: i64 = 85_899_346;
/// Allowed edge direction error (plan §4.2 hard part 1).
const EDGE_TOLERANCE: f64 = 1.0 / 1_048_576.0;
/// Perturbation that marks a near-tie.
const TIE_EPSILON: f64 = 1e-7;

/// World units in 1/256 steps.
fn w(n: i32) -> SimScalar {
    SimScalar::from_raw(i64::from(n) << 24)
}

fn to_f64(s: SimScalar) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "test inputs are below 2^40 raw")]
    let raw = s.raw() as f64;
    raw / 4_294_967_296.0
}

fn wrap(mut a: f64) -> f64 {
    while a > PI {
        a -= 2.0 * PI;
    }
    while a <= -PI {
        a += 2.0 * PI;
    }
    a
}

fn float_pseudo(relative: f64) -> f64 {
    let (y, x) = relative.sin_cos();
    let q = y / (x.abs() + y.abs());
    match (x >= 0.0, y >= 0.0) {
        (true, _) => q,
        (false, true) => 2.0 - q,
        (false, false) => -2.0 - q,
    }
}

/// A float arc: pseudo bounds and the absolute angle of each edge.
#[derive(Clone, Copy, Debug)]
struct FloatArc {
    lo: f64,
    hi: f64,
    lo_angle: f64,
    hi_angle: f64,
    flags: u8,
}

fn float_arcs(heading: f64, bodies: &[(SimVec2, SimScalar, u8)]) -> Vec<FloatArc> {
    let mut out = Vec::new();
    for &(c, r, flags) in bodies {
        let (cx, cy, r) = (to_f64(c.x), to_f64(c.y), to_f64(r));
        let d = cx.hypot(cy);
        let th = wrap(cy.atan2(cx) - heading);
        let hw = if d <= r { PI / 2.0 } else { (r / d).asin() };
        let (lo, hi) = (th - hw, th + hw);
        let mut push = |lo_rel: f64, hi_rel: f64, lo_p: Option<f64>, hi_p: Option<f64>| {
            out.push(FloatArc {
                lo: lo_p.unwrap_or_else(|| float_pseudo(lo_rel)),
                hi: hi_p.unwrap_or_else(|| float_pseudo(hi_rel)),
                lo_angle: heading + lo_rel,
                hi_angle: heading + hi_rel,
                flags,
            });
        };
        if lo < -PI {
            push(lo + 2.0 * PI, PI, None, Some(2.0));
            push(-PI, hi, Some(-2.0), None);
        } else if hi > PI {
            push(lo, PI, None, Some(2.0));
            push(-PI, hi - 2.0 * PI, Some(-2.0), None);
        } else {
            push(lo, hi, None, None);
        }
    }
    out
}

/// The union connected to direction `zero` by fixpoint iteration; returns the edge angles.
fn float_merge(arcs: &[FloatArc], join: f64, zero: f64, required: u8) -> Option<(f64, f64)> {
    let usable: Vec<&FloatArc> = arcs
        .iter()
        .filter(|a| a.flags & required == required)
        .collect();
    let mut taken: Vec<bool> = usable
        .iter()
        .map(|a| a.lo <= zero && zero <= a.hi)
        .collect();
    if !taken.iter().any(|&t| t) {
        return None;
    }
    loop {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (a, _) in usable.iter().zip(&taken).filter(|(_, &t)| t) {
            lo = lo.min(a.lo);
            hi = hi.max(a.hi);
        }
        let mut grew = false;
        for (a, t) in usable.iter().zip(taken.iter_mut()) {
            if !*t && a.lo <= hi + join && a.hi >= lo - join {
                *t = true;
                grew = true;
            }
        }
        if !grew {
            let lo_arc = usable
                .iter()
                .zip(&taken)
                .filter(|(_, &t)| t)
                .map(|(a, _)| a);
            let lo_angle = lo_arc
                .clone()
                .min_by(|a, b| a.lo.total_cmp(&b.lo))
                .map(|a| a.lo_angle)?;
            let hi_angle = lo_arc
                .max_by(|a, b| a.hi.total_cmp(&b.hi))
                .map(|a| a.hi_angle)?;
            return Some((lo_angle, hi_angle));
        }
    }
}

fn edge_angle(v: SimVec2) -> f64 {
    to_f64(v.y).atan2(to_f64(v.x))
}

fn same_edges(fixed: Option<MergedArc>, float: Option<(f64, f64)>) -> bool {
    match (fixed, float) {
        (None, None) => true,
        (Some(m), Some((lo, hi))) => {
            wrap(edge_angle(m.lo_edge) - lo).abs() <= EDGE_TOLERANCE
                && wrap(edge_angle(m.hi_edge) - hi).abs() <= EDGE_TOLERANCE
        }
        _ => false,
    }
}

/// A neighbour: a general offset, or a multiple of the desired direction (ahead or straight
/// behind), or of its perpendicular (exactly beside).
#[derive(Clone, Debug)]
enum Place {
    General(i32, i32),
    Along(i32),
    Beside(i32),
}

fn place_strategy() -> impl Strategy<Value = Place> {
    prop_oneof![
        3 => (-1536..=1536i32, -1536..=1536i32).prop_map(|(x, y)| Place::General(x, y)),
        1 => prop_oneof![-6..=-1i32, 1..=6i32].prop_map(Place::Along),
        1 => prop_oneof![-6..=-1i32, 1..=6i32].prop_map(Place::Beside),
    ]
}

fn offset_of(place: &Place, dx: i32, dy: i32) -> SimVec2 {
    match *place {
        Place::General(x, y) => SimVec2::new(w(x), w(y)),
        Place::Along(k) => SimVec2::new(w(k * dx), w(k * dy)),
        Place::Beside(k) => SimVec2::new(w(-k * dy), w(k * dx)),
    }
}

/// A generated neighbour: where it is, its blocking radius in 1/256 world units, its flags.
type Neighbour = (Place, i32, u8);

/// A pinned place: binary angle, raw x, raw y.
type RingPlace = (u16, i64, i64);

fn run_t_f1(dx: i32, dy: i32, neighbours: &[Neighbour], required: u8) -> Result<(), TestCaseError> {
    let desired = SimVec2::new(w(dx), w(dy));
    let frame = Frame::new(desired, 0);
    let bodies: Vec<(SimVec2, SimScalar, u8)> = neighbours
        .iter()
        .map(|(p, r, f)| (offset_of(p, dx, dy), w(*r), *f))
        .filter(|(c, _, _)| *c != SimVec2::ZERO)
        .collect();
    let mut arcs: Vec<BlockedArc> = Vec::new();
    for (id, &(c, r, flags)) in bodies.iter().enumerate() {
        let id = u32::try_from(id).map_err(|e| TestCaseError::fail(e.to_string()))?;
        push_blocked_arc(&mut arcs, &frame, c, r, id, flags)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
    }
    let fixed = merge_connected_to_zero(&mut arcs, PseudoAngle::from_raw(JOIN_RAW), required);
    let heading = to_f64(desired.y).atan2(to_f64(desired.x));
    #[expect(
        clippy::cast_precision_loss,
        reason = "the join constant is below 2^27"
    )]
    let join = JOIN_RAW as f64 / 4_294_967_296.0;
    // The exact reference first, then the perturbed ones. Turning the frame decides on which
    // side of ±180° an arc end that lies on the wrap falls, and so whether the arc is split.
    let mut variants = Vec::new();
    for dh in [0.0, -TIE_EPSILON, TIE_EPSILON] {
        let reference = float_arcs(heading + dh, &bodies);
        for dj in [0.0, -TIE_EPSILON, TIE_EPSILON] {
            for dz in [0.0, -TIE_EPSILON, TIE_EPSILON] {
                variants.push(float_merge(&reference, join + dj, dz, required));
            }
        }
    }
    let exact = variants[0];
    let tie = variants.iter().any(|v| !same_float(*v, exact));
    if tie {
        prop_assert!(
            variants.iter().any(|v| same_edges(fixed, *v)),
            "near-tie: fixed {fixed:?} matches no perturbed float choice {variants:?}"
        );
    } else {
        prop_assert!(
            same_edges(fixed, exact),
            "fixed {fixed:?} vs float {exact:?}"
        );
    }
    Ok(())
}

fn same_float(a: Option<(f64, f64)>, b: Option<(f64, f64)>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some((al, ah)), Some((bl, bh))) => {
            wrap(al - bl).abs() <= EDGE_TOLERANCE && wrap(ah - bh).abs() <= EDGE_TOLERANCE
        }
        _ => false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// T-F1: the merged arc's edges match the float reference (module docs).
    #[test]
    fn t_f1_merged_arc_matches_float_reference(
        (dx, dy) in (-1024..=1024i32, -1024..=1024i32).prop_filter("nonzero", |(x, y)| *x != 0 || *y != 0),
        neighbours in prop::collection::vec(
            (place_strategy(), 13..=640i32, prop_oneof![Just(1u8), Just(4u8), Just(5u8)]),
            1..10,
        ),
        hard_only in any::<bool>(),
    ) {
        run_t_f1(dx, dy, &neighbours, if hard_only { 4 } else { 0 })?;
    }

    /// T-F2: truncation leaves a remainder of the numerator's sign, smaller than the divisor.
    #[test]
    fn t_f2_div_toward_zero_rule(n in any::<i64>(), d in any::<i64>().prop_filter("nonzero", |d| *d != 0)) {
        let (n, d) = (i128::from(n), i128::from(d));
        let q = div_toward_zero(n, d).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let r = n - q * d;
        prop_assert!(r.abs() < d.abs());
        prop_assert!(r == 0 || r.signum() == n.signum());
    }

    /// T-F2: rounding to nearest leaves at most half the divisor, and a half rounds away from 0.
    #[test]
    fn t_f2_div_round_half_away_rule(n in any::<i64>(), d in any::<i64>().prop_filter("nonzero", |d| *d != 0)) {
        let (n, d) = (i128::from(n), i128::from(d));
        let q = div_round_half_away(n, d).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let r = n - q * d;
        prop_assert!(2 * r.abs() <= d.abs());
        if 2 * r.abs() == d.abs() {
            prop_assert!((q * d).abs() > n.abs(), "half of {n}/{d} rounded to {q}");
        }
    }

    /// T-F2: against the float rule (`f64::round` rounds halves away from zero) on small values.
    #[test]
    fn t_f2_div_round_half_away_matches_float(n in -(1i32 << 20)..(1i32 << 20), d in (1i32..(1 << 20)), negate in any::<bool>()) {
        let d = if negate { -d } else { d };
        let q = div_round_half_away(i128::from(n), i128::from(d)).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let expected = (f64::from(n) / f64::from(d)).round();
        #[expect(clippy::cast_precision_loss, reason = "|q| ≤ 2^20")]
        let q = q as f64;
        prop_assert!((q - expected).abs() < 0.5);
    }

    /// T-F2: a shift of a signed value is the division by the power of two, toward zero.
    #[test]
    fn t_f2_shift_is_division(v in any::<i128>(), k in 0u32..127) {
        prop_assert_eq!(Ok(shr_toward_zero(v, k)), div_toward_zero(v, 1i128 << k));
    }
}

#[test]
fn t_f1_hand_cases_ahead_behind_and_beside() -> Result<(), CleanroomMathError> {
    // Directly ahead, behind, and exactly beside, with the desired direction along +y.
    let cases: [(i32, i32, &[Neighbour]); 3] = [
        (
            0,
            256,
            &[(Place::Along(1), 64, 1), (Place::Along(-1), 64, 1)],
        ),
        (
            0,
            256,
            &[(Place::Beside(1), 300, 1), (Place::Beside(-1), 300, 1)],
        ),
        (
            -256,
            -1,
            &[
                (Place::General(-300, 0), 256, 1),
                (Place::General(300, 10), 256, 1),
            ],
        ),
    ];
    for (dx, dy, neighbours) in cases {
        run_t_f1(dx, dy, neighbours, 0).map_err(|_| CleanroomMathError::Overflow)?;
    }
    Ok(())
}

/// The case that failed on 2026-12-24: the unit is inside the blocking radius of a body exactly
/// beside it, so that body's half-plane arc starts exactly straight behind. The kernel splits
/// it into `[−2, 0]` and the zero-width piece `[2, 2]`, and the other body's arc, which ends
/// within the join tolerance of straight behind, joins that piece: every direction is blocked
/// and both edges are the backward vector. The float reference's rounding left the arc whole,
/// one ulp short of the wrap, which only a perturbed heading reveals as a tie.
#[test]
fn t_f1_arc_end_exactly_behind_joins_across_the_tolerance() -> Result<(), CleanroomMathError> {
    let (dx, dy) = (184, -72);
    let neighbours = [
        (Place::General(100, 241), 261, 4u8),
        (Place::Beside(-1), 198, 4u8),
    ];
    let frame = Frame::new(SimVec2::new(w(dx), w(dy)), 0);
    let mut arcs = Vec::new();
    for (id, (place, r, flags)) in (0u32..).zip(&neighbours) {
        push_blocked_arc(
            &mut arcs,
            &frame,
            offset_of(place, dx, dy),
            w(*r),
            id,
            *flags,
        )?;
    }
    assert_eq!(arcs.len(), 3, "the half-plane arc splits at the wrap");
    let merged = merge_connected_to_zero(&mut arcs, PseudoAngle::from_raw(JOIN_RAW), 0);
    let back = -frame.forward();
    assert_eq!(
        merged,
        Some(MergedArc {
            lo: PseudoAngle::BEHIND_FROM_RIGHT,
            hi: PseudoAngle::BEHIND,
            lo_edge: back,
            hi_edge: back,
            flags: 4,
        })
    );
    for required in [0, 4] {
        run_t_f1(dx, dy, &neighbours, required).map_err(|_| CleanroomMathError::Overflow)?;
    }
    Ok(())
}

#[test]
fn pinned_steering_scene() -> Result<(), CleanroomMathError> {
    let frame = Frame::new(SimVec2::new(w(300), w(-100)), 11);
    let mut arcs = Vec::new();
    let bodies = [
        (SimVec2::new(w(512), w(-80)), w(200), 4u8, 3u32),
        (SimVec2::new(w(700), w(240)), w(180), 1, 8),
        (SimVec2::new(w(-400), w(130)), w(150), 1, 2),
        (SimVec2::new(w(200), w(-300)), w(160), 4, 5),
    ];
    for (c, r, flags, id) in bodies {
        push_blocked_arc(&mut arcs, &frame, c, r, id, flags)?;
    }
    assert_eq!(arcs.len(), 5, "the body behind splits at the wrap");
    let merged = merge_connected_to_zero(&mut arcs, PseudoAngle::from_raw(JOIN_RAW), 0);
    let pinned = merged.map(|m| {
        (
            m.lo.raw(),
            m.hi.raw(),
            m.lo_edge.x.raw(),
            m.lo_edge.y.raw(),
            m.hi_edge.x.raw(),
            m.hi_edge.y.raw(),
            m.flags,
        )
    });
    assert_eq!(pinned, PINNED_SCENE);
    Ok(())
}

/// Raw values of `pinned_steering_scene`'s merged arc.
const PINNED_SCENE: Option<(i64, i64, i64, i64, i64, i64, u8)> = Some((
    -2_896_116_206,
    2_389_790_851,
    549_160_388,
    -4_259_714_419,
    3_601_953_118,
    2_339_375_516,
    5,
));

#[test]
fn pinned_place_ring() -> Result<(), CleanroomMathError> {
    let count = place_count(w(96), w(400))?;
    let mut raw = Vec::new();
    for i in 0..count {
        let angle = place_angle(i, count, SimAngle(5000))?;
        let p = place_position(SimVec2::new(w(2560), w(-1280)), w(400), angle)?;
        raw.push((angle.0, p.x.raw(), p.y.raw()));
    }
    assert_eq!(
        (count, raw.first().copied(), raw.last().copied()),
        PINNED_RING
    );
    Ok(())
}

/// Count, first and last place of `pinned_place_ring`.
const PINNED_RING: (u16, Option<RingPlace>, Option<RingPlace>) = (
    12,
    Some((5000, 48_904_147_635, -18_379_646_484)),
    Some((65074, 49_653_976_422, -21_771_989_211)),
);
