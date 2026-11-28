//! Open-arc engagement frontier, moving-target velocity lead, and spillover retargeting
//! (`MovementPipeline::Horizon`, plan `docs/plans/2026-11-28-unified-crowd-horizon.md` WP2).
//!
//! # Responsibility
//! Computes where an out-of-range pursuer aims on the engagement frontier this tick:
//! - [`is_unpushable_by_obstacle`]: the hierarchical SC1 + SC2 push-priority block predicate read
//!   from the tick-start snapshot (`D-4`);
//! - [`SimWorld::frontier_aim`]: evaluates open engagement-ring arcs around a predicted moving
//!   target centre, filtering outer melee standby rows (`S22`), exempting lower-priority friendly
//!   bodies for heavy pushers (`S11`), preserving `AttackOrigin::Explicit` focus-fire snipes
//!   (`S14`), and spilling `AttackOrigin::Acquired` chases from saturated/occluded vanguard
//!   enemies onto adjacent open enemies within scan and leash range (`S02`, `S09`, `S20`, `B-192`).
//!
//! # How it fits
//! [`SimWorld::prepare_pursuit`] invokes [`SimWorld::frontier_aim`] once per out-of-range chase
//! when `contact.pipeline.runs_horizon()`. All positions, velocities, and engagement flags come
//! strictly from `self.movement.tick_start`, `self.movement.obstacles`, and
//! `self.movement.attacking_at_start`, preserving exact permutation invariance (`PermDiff == 0`).
//!
//! # Invariants
//! - Zero floating-point operations: distances use `SimScalar` (Q32.32) and `i128`, bearings use
//!   `SimAngle` binary units, and arc complements use stack-backed [`FreeArcList`].
//! - `AttackOrigin::Explicit` never alters its target identity under any occlusion state.
//! - `AttackOrigin::Acquired` only switches to visible, weapon-valid enemies of at least equal
//!   `(threat, attack_target_priority, primary)` rank within `AcquireLeashRadius`.

use super::concave::{
    blocking_interval, slot_point, ArcInterval, FreeArcList, FULL_TURN, HALF_TURN,
};
use super::contact::{contact_request, probe_permits};
use super::locomotion::{on_connected_ground, MotionEntry};
use super::math::{
    asin_half_angle, checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, distance,
    squared_distance, within_distance,
};
use super::ring::angle_from;
use super::{AttackBand, MotionPolicy, MovementInvariant, MovementLayer, MovementMathError};
use crate::combat::is_threat_to;
use crate::steering::SteeringObstacle;
use crate::SimWorld;
use sim_map::{Pathfinder, SimMap};
use sim_types::{AttackOrigin, EntityId, PlayerId, SimAngle, SimScalar, SimVec2};

/// Maximum number of visible enemy candidates evaluated per `AttackOrigin::Acquired` tick.
const MAX_SPILLOVER_CANDIDATES: usize = 8;

/// Open-ring binary units below which pocket-occlusion penalty ramps up (`~22%` of `65_536`).
const POCKET_OPEN_THRESHOLD: u32 = 14_418;

/// Number of evenly spaced terrain samples round a ground engagement ring.
const TERRAIN_RING_SAMPLES: u32 = 24;

/// Half-width in binary units of one blocked terrain ring sample (`> 65_536 / 48` so neighbours merge).
const TERRAIN_SAMPLE_HALF: u16 = 1_900;

/// Acquisition priority tuple `(is_threat, attack_target_priority, primary_weapon_reaches)`.
type TargetRank = (bool, u8, bool);

/// Whether `other` holds its ground unconditionally (`HoldPosition`, immobile, or `unpushable`),
/// read from the tick-start snapshot (`anchored` minus `attacking_at_start`).
#[must_use]
pub(crate) fn obstacle_holds_ground(
    other: &SteeringObstacle,
    attacking_at_start: &[(EntityId, AttackBand)],
) -> bool {
    other.anchored
        && attacking_at_start
            .binary_search_by_key(&other.id, |&(id, _)| id)
            .is_err()
}

/// Hierarchical SC1 + SC2 push-priority rule (`D-4`): whether `other` refuses to yield to an
/// approaching actor owned by `actor_owner` with `actor_prio`.
#[must_use]
pub(crate) fn is_unpushable_by_obstacle(
    other: &SteeringObstacle,
    attacking_at_start: &[(EntityId, AttackBand)],
    actor_owner: PlayerId,
    actor_prio: u8,
) -> bool {
    if other.owner != actor_owner {
        return true;
    }
    if !other.anchored {
        return other.push_priority > actor_prio;
    }
    if obstacle_holds_ground(other, attacking_at_start) {
        return true;
    }
    other.push_priority >= actor_prio
}

/// Decision returned by [`SimWorld::frontier_aim`] for one out-of-range pursuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrontierAim {
    /// Bearing onto `target`'s stationary engagement ring is unobstructed (`ring_point` recorded
    /// in `MovementMemory::slot`).
    Straight {
        /// Selected enemy target (`target_id` or an `Acquired` spillover target).
        target: EntityId,
        /// Point on the engagement ring along the pursuer's approach bearing.
        ring_point: SimVec2,
    },
    /// Steer toward `aim_point` (an open ring gap, moving-target intercept, or outer skirt arc).
    Gap {
        /// Selected enemy target.
        target: EntityId,
        /// Immediate world-space steering goal for this tick.
        aim_point: SimVec2,
        /// Remembered point on the engagement ring (`MovementMemory::slot`).
        ring_point: SimVec2,
    },
    /// Every reachable candidate's ring is saturated and the pursuer is already at standby depth.
    Stand {
        /// Retained enemy target.
        target: EntityId,
    },
}

/// Query inputs for [`SimWorld::frontier_aim`].
#[derive(Clone, Copy)]
pub(crate) struct FrontierQuery {
    /// Validated pursuer entry.
    pub entry: MotionEntry,
    /// Owning player of the pursuer.
    pub owner: PlayerId,
    /// Tick-start position of the pursuer, in world units.
    pub position: SimVec2,
    /// Current target on the front attack order.
    pub current_target: EntityId,
    /// Whether the attack order is `Explicit` or `Acquired`.
    pub origin: AttackOrigin,
    /// Optional `(leash_origin, leash_radius)` for `Acquired` chases.
    pub leash: Option<(SimVec2, SimScalar)>,
    /// Optional remembered ring slot from the previous tick.
    pub kept_slot: Option<(EntityId, SimVec2)>,
    /// Lateral preference from `MovementMemory::side_pref` (`[-1024, 1024]`).
    pub side_pref: i16,
}

#[derive(Clone, Copy, Default)]
struct TargetSpec {
    id: EntityId,
    pos: SimVec2,
    pred: SimVec2,
    r_eng: SimScalar,
    is_melee: bool,
    ground: bool,
    foundation: bool,
}

#[derive(Clone, Copy)]
struct EvaluatedTarget {
    id: EntityId,
    aim_point: SimVec2,
    ring_point: SimVec2,
    straight: bool,
    open: bool,
    stand_now: bool,
    score_raw: i128,
}

/// Whether `policy`'s terrain disc fits at `point`.
fn disc_fits_at(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    point: SimVec2,
) -> bool {
    if !policy.contains(map, point) || !policy.permits_segment(map, point, point) {
        return false;
    }
    if policy.layer != MovementLayer::Ground || pathfinder.navmesh().is_none() {
        return true;
    }
    let req = contact_request(point, policy.terrain_radius());
    pathfinder.segment_is_passable(map, &req, point, point)
}

/// Clamped engagement-ring radius `r_eng` inside `[max(r_u + r_e + 0.02, min + 0.04), max]`.
fn engagement_ring_radius(
    actor_radius: SimScalar,
    target_radius: SimScalar,
    band_min: i128,
    band_max: i128,
) -> SimScalar {
    let max_s = SimScalar::from_raw(i64::try_from(band_max).unwrap_or(i64::MAX));
    let min_s = SimScalar::from_raw(i64::try_from(band_min).unwrap_or(0));
    let margin = if max_s >= SimScalar::from_i32(5) / SimScalar::from_i32(4) {
        SimScalar::ONE / 50
    } else {
        SimScalar::from_i32(3) / SimScalar::from_i32(50)
    };
    let touch_floor = actor_radius
        .saturating_add(target_radius)
        .saturating_add(SimScalar::ONE / 50);
    let min_floor = if band_min > 0 {
        min_s.saturating_add(SimScalar::ONE / 25)
    } else {
        SimScalar::ZERO
    };
    max_s
        .saturating_sub(margin)
        .max(touch_floor)
        .max(min_floor)
        .min(max_s)
}

/// Predicts a moving target's near-term centre, validated by [`probe_permits`] so lead prediction
/// never crosses walls, cliffs, or map bounds (`S18`).
fn predicted_target_center(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    (actor_pos, actor_speed): (SimVec2, SimScalar),
    (target_pos, target_vel): (SimVec2, SimVec2),
    target_policy: MotionPolicy,
    r_eng: SimScalar,
) -> SimVec2 {
    let drift_floor = SimScalar::ONE / 50;
    if actor_speed <= SimScalar::ZERO
        || within_distance(target_vel, SimVec2::ZERO, i128::from(drift_floor.raw()))
    {
        return target_pos;
    }
    let Ok(sep) = distance(actor_pos, target_pos) else {
        return target_pos;
    };
    let gap = sep.saturating_sub(r_eng).max(SimScalar::ZERO);
    let ticks = (gap / actor_speed).clamp(SimScalar::ZERO, SimScalar::from_i32(9))
        * SimScalar::from_i32(13)
        / SimScalar::from_i32(20);
    let Ok(offset) = checked_vec_scale(target_vel, ticks) else {
        return target_pos;
    };
    let Ok(pred) = checked_vec_add(target_pos, offset) else {
        return target_pos;
    };
    if !target_policy.contains(map, pred) {
        return target_pos;
    }
    if target_policy.layer == MovementLayer::Ground
        && !probe_permits(map, pathfinder, target_policy, target_pos, pred)
    {
        return target_pos;
    }
    pred
}

/// Appends the ring shadow cast by `body` onto `spec.r_eng` around `spec.pred`, if any.
fn push_body_ring_shadow(
    map: &SimMap,
    attacking_at_start: &[(EntityId, AttackBand)],
    query: &FrontierQuery,
    spec: &TargetSpec,
    actor_dist: SimScalar,
    body: &SteeringObstacle,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let policy = query.entry.policy;
    let actor_r = policy.radius;
    if body.id == query.entry.id || body.id == spec.id {
        return Ok(());
    }
    let ref_pt = if spec.foundation {
        query.position
    } else {
        spec.pred
    };
    if policy.layer == MovementLayer::Ground && !on_connected_ground(map, ref_pt, body.pos) {
        return Ok(());
    }
    let ring_pad = SimScalar::ONE / 50;
    if body.owner != query.owner {
        if let Some(iv) = blocking_interval(
            spec.pred,
            spec.r_eng,
            actor_r.saturating_add(ring_pad),
            body.pos,
            body.radius,
        )? {
            intervals.push(iv);
        }
        return Ok(());
    }
    if query.entry.push_priority > body.push_priority
        && !obstacle_holds_ground(body, attacking_at_start)
    {
        return Ok(());
    }
    let d_ek = distance(body.pos, spec.pred)?;
    let slack_eps = SimScalar::from_i32(2) / SimScalar::from_i32(25);
    let fixed = is_unpushable_by_obstacle(
        body,
        attacking_at_start,
        query.owner,
        query.entry.push_priority,
    );
    let ahead = d_ek.saturating_add(slack_eps) < actor_dist
        || ((d_ek - actor_dist).abs() <= slack_eps && body.id < query.entry.id);
    if !(fixed || ahead) {
        return Ok(());
    }
    let r_sum = actor_r.saturating_add(body.radius);
    let radial_off = d_ek - spec.r_eng;
    let outer_lim = if spec.is_melee {
        r_sum * SimScalar::from_i32(41) / SimScalar::from_i32(50)
    } else {
        r_sum.saturating_add(SimScalar::from_i32(7) / SimScalar::from_i32(20))
    };
    if radial_off < -(SimScalar::from_i32(3) / SimScalar::from_i32(5)) || radial_off > outer_lim {
        return Ok(());
    }
    if spec.is_melee {
        let centre = angle_from(spec.pred, body.pos);
        let eff_chord = if spec.r_eng >= r_sum * SimScalar::from_i32(3) / SimScalar::from_i32(2) {
            r_sum * SimScalar::from_i32(17) / SimScalar::from_i32(20)
        } else {
            r_sum
        };
        let half_chord =
            asin_half_angle(eff_chord, spec.r_eng.saturating_mul(SimScalar::from_i32(2)));
        let half = u16::try_from((2 * u32::from(half_chord)).min(u32::from(HALF_TURN)))
            .unwrap_or(HALF_TURN);
        intervals.push(ArcInterval { centre, half });
    } else if let Some(iv) = blocking_interval(
        spec.pred,
        spec.r_eng,
        actor_r.saturating_add(ring_pad),
        body.pos,
        body.radius,
    )? {
        intervals.push(iv);
    }
    Ok(())
}

/// Computes open engagement-ring arcs around `spec.pred`, filtering outer melee standby rows
/// (`S22`) and exempting lower-priority non-holding allies (`S11`).
#[expect(
    clippy::too_many_arguments,
    reason = "borrows disjoint map, pathfinder, grid, obstacle, and scratch slices without cloning"
)]
fn compute_open_engagement_arcs(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    grid: &super::grid::BodyGrid,
    obstacles: &[SteeringObstacle],
    largest_radius: SimScalar,
    attacking_at_start: &[(EntityId, AttackBand)],
    query: &FrontierQuery,
    spec: &TargetSpec,
    intervals: &mut Vec<ArcInterval>,
    arc_scratch: &mut Vec<(u32, u32)>,
) -> Result<FreeArcList, MovementMathError> {
    intervals.clear();
    let policy = query.entry.policy;
    let actor_dist = distance(query.position, spec.pred)?;
    let reach = spec
        .r_eng
        .saturating_add(policy.radius)
        .saturating_add(largest_radius)
        .saturating_add(SimScalar::ONE);
    let mut fault: Option<MovementMathError> = None;

    grid.for_each_near(spec.pred, reach, |idx| {
        if fault.is_none() {
            if let Err(err) = push_body_ring_shadow(
                map,
                attacking_at_start,
                query,
                spec,
                actor_dist,
                &obstacles[idx],
                intervals,
            ) {
                fault = Some(err);
            }
        }
    });
    if let Some(err) = fault {
        return Err(err);
    }
    if policy.layer == MovementLayer::Ground {
        let ref_pt = if spec.foundation {
            query.position
        } else {
            spec.pred
        };
        for s in 0..TERRAIN_RING_SAMPLES {
            let raw = (s * FULL_TURN + FULL_TURN / 2) / TERRAIN_RING_SAMPLES;
            let ang = SimAngle::from_raw(u16::try_from(raw & 0xFFFF).unwrap_or(0));
            let pt = slot_point(spec.pred, spec.r_eng, ang)?;
            let disconnected =
                spec.is_melee && spec.ground && !on_connected_ground(map, ref_pt, pt);
            if disconnected || !disc_fits_at(map, pathfinder, policy, pt) {
                intervals.push(ArcInterval {
                    centre: ang,
                    half: TERRAIN_SAMPLE_HALF,
                });
            }
        }
    }
    Ok(FreeArcList::subtract_intervals(intervals, arc_scratch))
}

#[derive(Clone, Copy)]
struct FrontierTables<'a> {
    map: &'a SimMap,
    grid: &'a super::grid::BodyGrid,
    obstacles: &'a [SteeringObstacle],
    largest_radius: SimScalar,
    attacking_at_start: &'a [(EntityId, AttackBand)],
}

/// Occlusion cost in world units of unpushable bodies along the straight chord `[actor_pos, ring_pt]`.
fn chord_occlusion_cost(
    tables: FrontierTables<'_>,
    query: &FrontierQuery,
    target_id: EntityId,
    ring_pt: SimVec2,
) -> Result<SimScalar, MovementMathError> {
    let FrontierTables {
        map,
        grid,
        obstacles,
        largest_radius,
        attacking_at_start,
    } = tables;
    let seg = checked_vec_sub(ring_pt, query.position)?;
    let seg_len = distance(query.position, ring_pt)?;
    if seg_len <= SimScalar::ONE / 20 {
        return Ok(SimScalar::ZERO);
    }
    let dir = SimVec2::new(seg.x / seg_len, seg.y / seg_len);
    let mid = checked_vec_add(query.position, checked_vec_scale(seg, SimScalar::HALF)?)?;
    let span =
        seg_len * SimScalar::HALF + query.entry.policy.radius + largest_radius + SimScalar::HALF;
    let margin_end = seg_len / SimScalar::from_i32(25);
    let mut cost = SimScalar::ZERO;

    grid.for_each_near(mid, span, |idx| {
        let other = &obstacles[idx];
        if other.id == query.entry.id {
            return;
        }
        if query.entry.policy.layer == MovementLayer::Ground
            && !on_connected_ground(map, query.position, other.pos)
        {
            return;
        }
        if !is_unpushable_by_obstacle(
            other,
            attacking_at_start,
            query.owner,
            query.entry.push_priority,
        ) {
            return;
        }
        let Ok(rel) = checked_vec_sub(other.pos, query.position) else {
            return;
        };
        let Ok(along) = checked_dot(rel, dir) else {
            return;
        };
        if along <= margin_end || along >= seg_len - margin_end {
            return;
        }
        let Ok(proj) = checked_vec_add(
            query.position,
            checked_vec_scale(dir, along).unwrap_or(SimVec2::ZERO),
        ) else {
            return;
        };
        let Ok(perp) = distance(other.pos, proj) else {
            return;
        };
        let r_sum = query.entry.policy.radius.saturating_add(other.radius);
        let thresh = r_sum * SimScalar::from_i32(9) / SimScalar::from_i32(10);
        if perp < thresh && thresh > SimScalar::ZERO {
            let pen = SimScalar::ONE - perp / thresh;
            let weight = if other.id == target_id {
                SimScalar::from_i32(13) / SimScalar::from_i32(5)
            } else {
                SimScalar::from_i32(11) / SimScalar::from_i32(5)
            };
            let add = weight * r_sum * (SimScalar::from_i32(9) / SimScalar::from_i32(20) + pen);
            cost = cost.saturating_add(add);
        }
    });
    Ok(cost)
}

/// Computes the outer-skirt tangent waypoint when a melee attacker wraps around a close target.
fn melee_skirt_aim(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    policy: MotionPolicy,
    spec: &TargetSpec,
    actor_dist: SimScalar,
    (bearing, cand_angle): (SimAngle, SimAngle),
    ring_pt: SimVec2,
) -> SimVec2 {
    let turn = bearing.diff(cand_angle);
    if !spec.is_melee
        || turn.unsigned_abs() <= 6_900
        || actor_dist
            >= spec
                .r_eng
                .saturating_add(SimScalar::from_i32(16) / SimScalar::from_i32(5))
    {
        return ring_pt;
    }
    let clamped_step = turn.unsigned_abs().min(10_800);
    let step_ang = if turn > 0 {
        SimAngle::from_raw(bearing.raw().wrapping_add(clamped_step))
    } else {
        SimAngle::from_raw(bearing.raw().wrapping_sub(clamped_step))
    };
    let outer = spec
        .r_eng
        .saturating_add(policy.radius * SimScalar::from_i32(33) / SimScalar::from_i32(20));
    let skirt_r = actor_dist
        .min(outer)
        .max(spec.r_eng.saturating_add(SimScalar::ONE / 20));
    match slot_point(spec.pred, skirt_r, step_ang) {
        Ok(pt) if disc_fits_at(map, pathfinder, policy, pt) => pt,
        _ => ring_pt,
    }
}

/// Builds the candidate free angles to test on `spec`'s engagement ring.
fn build_candidate_angles(
    query: &FrontierQuery,
    spec: &TargetSpec,
    bearing: SimAngle,
    free_arcs: &FreeArcList,
    out: &mut [SimAngle; 98],
) -> usize {
    let mut len = 0_usize;
    if free_arcs.contains_angle(bearing) {
        out[0] = bearing;
        len = 1;
    }
    if let Some((_, slot_pt)) = query.kept_slot.filter(|&(t, _)| t == spec.id) {
        let kept_ang = angle_from(spec.pred, slot_pt);
        if free_arcs.contains_angle(kept_ang) && len < out.len() {
            out[len] = kept_ang;
            len += 1;
        }
    }
    for arc in free_arcs.as_slice() {
        if arc.width() >= FULL_TURN {
            break;
        }
        let margin = 260_u32.min((arc.width() - 1) * 7 / 20);
        let lo = SimAngle::from_raw(u16::try_from((arc.start + margin) & 0xFFFF).unwrap_or(0));
        let hi = SimAngle::from_raw(u16::try_from((arc.end - 1 - margin) & 0xFFFF).unwrap_or(0));
        for endpoint in [lo, hi] {
            if len < out.len() {
                out[len] = endpoint;
                len += 1;
            }
        }
        if spec.foundation && len < out.len() {
            out[len] = SimAngle::from_raw(
                u16::try_from(u32::midpoint(arc.start, arc.end) & 0xFFFF).unwrap_or(0),
            );
            len += 1;
        }
    }
    len
}

/// Builds the fallback standby evaluation when every angle on `spec`'s engagement ring is full.
fn standby_target_eval(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    bearing: SimAngle,
    actor_dist: SimScalar,
    hyst: SimScalar,
) -> Result<EvaluatedTarget, MovementMathError> {
    let policy = query.entry.policy;
    let standby_r = spec
        .r_eng
        .saturating_add(policy.radius * SimScalar::from_i32(2))
        .saturating_add(SimScalar::HALF);
    let stand_pt = slot_point(spec.pred, standby_r, bearing)?;
    let leashed = query
        .leash
        .is_none_or(|(origin, limit)| within_distance(origin, stand_pt, i128::from(limit.raw())));
    let stand_fits = leashed && disc_fits_at(map, pathfinder, policy, stand_pt);
    let stand_now = !stand_fits
        || actor_dist <= standby_r.saturating_add(SimScalar::from_i32(2) / SimScalar::from_i32(5));
    let standby_score =
        i128::from((distance(query.position, stand_pt)? + SimScalar::from_i32(60) - hyst).raw());
    Ok(EvaluatedTarget {
        id: spec.id,
        aim_point: stand_pt,
        ring_point: stand_pt,
        straight: false,
        open: false,
        stand_now,
        score_raw: standby_score,
    })
}

/// Scores open-arc candidates on `spec` and falls back to [`standby_target_eval`] when `free_arcs`
/// has no admissible angle.
#[derive(Clone, Copy)]
struct TargetScoringContext {
    bearing: SimAngle,
    actor_dist: SimScalar,
    hyst: SimScalar,
    pocket_pen: SimScalar,
}

/// Scores one candidate angle `cand_ang` on `spec`'s engagement ring, returning `(score_raw, aim, ring, straight)`.
fn score_candidate_angle(
    tables: FrontierTables<'_>,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    ctx: TargetScoringContext,
    cand_ang: SimAngle,
) -> Result<Option<(i128, SimVec2, SimVec2, bool)>, MovementMathError> {
    let policy = query.entry.policy;
    let ring_pt = slot_point(spec.pred, spec.r_eng, cand_ang)?;
    let leashed = query
        .leash
        .is_none_or(|(origin, limit)| within_distance(origin, ring_pt, i128::from(limit.raw())));
    if !leashed || !disc_fits_at(tables.map, pathfinder, policy, ring_pt) {
        return Ok(None);
    }
    let direct_d = distance(query.position, ring_pt)?;
    let turn = ctx.bearing.diff(cand_ang);
    let arc_rad = SimScalar::from_i32(i32::from(turn.unsigned_abs())) / SimScalar::from_i32(10_430);
    let occ = if spec.is_melee || query.origin == AttackOrigin::Acquired {
        chord_occlusion_cost(tables, query, spec.id, ring_pt)?
    } else {
        SimScalar::ZERO
    };
    let terrain_pen = if policy.layer == MovementLayer::Ground
        && !policy.permits_segment(tables.map, query.position, ring_pt)
    {
        SimScalar::from_i32(6)
    } else {
        SimScalar::ZERO
    };
    let side_bonus = SimScalar::from_i32(i32::from(query.side_pref) * i32::from(turn.signum()))
        / SimScalar::from_i32(8_192);
    let pocket_spike = if spec.is_melee
        && query.origin == AttackOrigin::Acquired
        && occ > SimScalar::from_i32(26) / SimScalar::from_i32(5)
    {
        SimScalar::from_i32(18)
    } else {
        SimScalar::ZERO
    };
    let kept_bonus = if query.kept_slot.is_some_and(|(t, p)| {
        t == spec.id && angle_from(spec.pred, p).diff(cand_ang).unsigned_abs() <= 300
    }) {
        SimScalar::ONE / 5
    } else {
        SimScalar::ZERO
    };
    let total = direct_d * SimScalar::from_i32(3) / SimScalar::from_i32(5)
        + (arc_rad * spec.r_eng) * SimScalar::HALF
        + occ
        + ctx.pocket_pen
        + pocket_spike
        + terrain_pen
        - ctx.hyst
        - kept_bonus
        - side_bonus;
    let score_raw = i128::from(total.raw());
    let aim_pt = melee_skirt_aim(
        tables.map,
        pathfinder,
        policy,
        spec,
        ctx.actor_dist,
        (ctx.bearing, cand_ang),
        ring_pt,
    );
    let straight = cand_ang == ctx.bearing && aim_pt == ring_pt;
    Ok(Some((score_raw, aim_pt, ring_pt, straight)))
}

/// Scores open-arc candidates on `spec` and falls back to [`standby_target_eval`] when `free_arcs`
/// has no admissible angle.
fn evaluate_target_frontier(
    tables: FrontierTables<'_>,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    free_arcs: &FreeArcList,
) -> Result<EvaluatedTarget, MovementMathError> {
    let bearing = angle_from(spec.pred, query.position);
    let own_pt = slot_point(spec.pred, spec.r_eng, bearing)?;
    let own_leashed = query
        .leash
        .is_none_or(|(origin, limit)| within_distance(origin, own_pt, i128::from(limit.raw())));
    // When the unit's own bearing point lies beyond the leash (or off walkable ground while no
    // body blocks that bearing), let `chase_target` run directly so `beyond_leash` /
    // `reroute_pursuit` fire cleanly (`ring.rs:233`, C-10).
    if spec.id == query.current_target && !own_leashed && free_arcs.contains_angle(bearing) {
        return Ok(EvaluatedTarget {
            id: spec.id,
            aim_point: spec.pos,
            ring_point: own_pt,
            straight: true,
            open: false,
            stand_now: false,
            score_raw: i128::from(
                (distance(query.position, own_pt)? + SimScalar::from_i32(50)).raw(),
            ),
        });
    }
    let actor_dist = distance(query.position, spec.pred)?;
    let hyst = if spec.id == query.current_target {
        SimScalar::from_i32(9) / SimScalar::from_i32(20)
    } else {
        SimScalar::ZERO
    };
    let open_units = free_arcs.total_free_units();
    let pocket_pen = if query.origin == AttackOrigin::Acquired && open_units < POCKET_OPEN_THRESHOLD
    {
        let deficit = i32::try_from(POCKET_OPEN_THRESHOLD - open_units).unwrap_or(0);
        let denom = i32::try_from(2 * POCKET_OPEN_THRESHOLD).unwrap_or(1);
        SimScalar::from_i32(5) * SimScalar::from_i32(deficit) / SimScalar::from_i32(denom)
    } else {
        SimScalar::ZERO
    };
    let ctx = TargetScoringContext {
        bearing,
        actor_dist,
        hyst,
        pocket_pen,
    };

    let mut cands = [SimAngle::ZERO; 98];
    let cand_len = build_candidate_angles(query, spec, bearing, free_arcs, &mut cands);
    let mut best_open: Option<(i128, SimVec2, SimVec2, bool)> = None;
    for &cand_ang in &cands[..cand_len] {
        if let Some(scored) = score_candidate_angle(tables, pathfinder, query, spec, ctx, cand_ang)?
        {
            if best_open.is_none_or(|(b_score, _, _, _)| scored.0 < b_score) {
                best_open = Some(scored);
            }
        }
    }

    if let Some((score_raw, aim_point, ring_point, straight)) = best_open {
        return Ok(EvaluatedTarget {
            id: spec.id,
            aim_point,
            ring_point,
            straight,
            open: true,
            stand_now: false,
            score_raw,
        });
    }
    standby_target_eval(
        tables.map, pathfinder, query, spec, bearing, actor_dist, hyst,
    )
}

impl SimWorld {
    /// Evaluates the open-arc engagement frontier (and `Acquired` spillover candidates) for
    /// `query` under `MovementPipeline::Horizon`.
    pub(crate) fn frontier_aim(
        &mut self,
        query: FrontierQuery,
    ) -> Result<FrontierAim, MovementInvariant> {
        let fault = |source| MovementInvariant::Arithmetic {
            entity: query.entry.id,
            operation: "frontier aim",
            source,
        };
        let (candidates, cand_count) = self.collect_frontier_targets(&query)?;
        let class = query.entry.policy.class.index();
        let mut intervals = std::mem::take(&mut self.movement.ring_intervals);
        let mut arc_scratch = std::mem::take(&mut self.movement.arc_scratch);
        let mut best: Option<EvaluatedTarget> = None;
        let mut eval_err: Option<MovementMathError> = None;

        for spec in &candidates[..cand_count] {
            let arcs = compute_open_engagement_arcs(
                &self.map,
                &mut self.pathfinder,
                &self.movement.grids[class],
                &self.movement.obstacles[class],
                self.movement.largest_radius[class],
                &self.movement.attacking_at_start,
                &query,
                spec,
                &mut intervals,
                &mut arc_scratch,
            );
            let tables = FrontierTables {
                map: &self.map,
                grid: &self.movement.grids[class],
                obstacles: &self.movement.obstacles[class],
                largest_radius: self.movement.largest_radius[class],
                attacking_at_start: &self.movement.attacking_at_start,
            };
            let evaluated = arcs.and_then(|free| {
                evaluate_target_frontier(tables, &mut self.pathfinder, &query, spec, &free)
            });
            match evaluated {
                Ok(cand) => {
                    let better = match best {
                        None => true,
                        Some(prev) if cand.open != prev.open => cand.open,
                        Some(prev) => (cand.score_raw, cand.id) < (prev.score_raw, prev.id),
                    };
                    if better {
                        best = Some(cand);
                    }
                }
                Err(err) => {
                    eval_err = Some(err);
                    break;
                }
            }
        }
        self.movement.ring_intervals = intervals;
        self.movement.arc_scratch = arc_scratch;
        if let Some(err) = eval_err {
            return Err(fault(err));
        }
        let Some(chosen) = best else {
            let pos = self.tick_start_position(query.current_target);
            return Ok(FrontierAim::Straight {
                target: query.current_target,
                ring_point: pos,
            });
        };
        if !chosen.open {
            let keep_id = query.current_target;
            if chosen.straight {
                return Ok(FrontierAim::Straight {
                    target: keep_id,
                    ring_point: chosen.ring_point,
                });
            }
            if chosen.stand_now {
                return Ok(FrontierAim::Stand { target: keep_id });
            }
            return Ok(FrontierAim::Gap {
                target: keep_id,
                aim_point: chosen.aim_point,
                ring_point: chosen.ring_point,
            });
        }
        if chosen.straight {
            Ok(FrontierAim::Straight {
                target: chosen.id,
                ring_point: chosen.ring_point,
            })
        } else {
            Ok(FrontierAim::Gap {
                target: chosen.id,
                aim_point: chosen.aim_point,
                ring_point: chosen.ring_point,
            })
        }
    }

    /// Builds [`TargetSpec`] for `target_id` if `actor` has a valid weapon against it.
    fn build_target_spec(
        &mut self,
        query: &FrontierQuery,
        target_id: EntityId,
    ) -> Result<Option<(TargetSpec, TargetRank)>, MovementInvariant> {
        let Some(actor) = self.entities.get(&query.entry.id) else {
            return Ok(None);
        };
        let Some(target) = self.entities.get(&target_id) else {
            return Ok(None);
        };
        let Some(pursuit) =
            self.pursuit_band(query.entry, actor, target, target_id, query.origin)?
        else {
            return Ok(None);
        };
        let target_policy = MotionPolicy::resolve(&self.catalog, &self.map, target)?;
        let actor_arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(query.entry.id))?;
        let target_arch = self
            .catalog
            .get(target.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(target_id))?;
        let rank = (
            is_threat_to(target_arch, target, actor_arch),
            target_arch.attack_target_priority,
            actor_arch.primary_weapon_reaches(target_arch.mover_type),
        );
        let r_eng = engagement_ring_radius(
            query.entry.policy.radius,
            target_policy.radius,
            pursuit.min,
            pursuit.max,
        );
        let weapon_reach = SimScalar::from_raw(i64::try_from(pursuit.max).unwrap_or(i64::MAX))
            .saturating_sub(
                query
                    .entry
                    .policy
                    .radius
                    .saturating_add(target_policy.radius),
            );
        let is_melee = weapon_reach <= SimScalar::from_i32(11) / SimScalar::from_i32(20);
        let (pos, vel) = self.tick_start_motion(target_id);
        let pred = predicted_target_center(
            &self.map,
            &mut self.pathfinder,
            (query.position, query.entry.speed),
            (pos, vel),
            target_policy,
            r_eng,
        );
        Ok(Some((
            TargetSpec {
                id: target_id,
                pos,
                pred,
                r_eng,
                is_melee,
                ground: target_policy.layer == MovementLayer::Ground,
                foundation: self.map.structures().contains_key(&target_id),
            },
            rank,
        )))
    }

    /// Collects `[current_target]` for `Explicit` orders, or up to 8 visible equal-or-higher-rank
    /// enemy candidates within scan/leash range for `Acquired` orders, on the stack.
    fn collect_frontier_targets(
        &mut self,
        query: &FrontierQuery,
    ) -> Result<([TargetSpec; MAX_SPILLOVER_CANDIDATES], usize), MovementInvariant> {
        let mut out = [TargetSpec::default(); MAX_SPILLOVER_CANDIDATES];
        let Some((cur_spec, cur_rank)) = self.build_target_spec(query, query.current_target)?
        else {
            return Ok((out, 0));
        };
        out[0] = cur_spec;
        let mut len = 1_usize;
        if query.origin == AttackOrigin::Explicit {
            return Ok((out, len));
        }
        let Some(actor) = self.entities.get(&query.entry.id) else {
            return Ok((out, len));
        };
        let abandoned = actor.movement.abandoned_target;
        let scan_span = query
            .entry
            .scan_range
            .max(distance(query.position, cur_spec.pos).unwrap_or(SimScalar::ZERO))
            .saturating_add(SimScalar::from_i32(4));
        let mut nearby_ids = std::mem::take(&mut self.movement.frontier_ids);
        self.spatial_hash
            .query_radius_unordered(query.position, scan_span, &mut nearby_ids);
        if nearby_ids.is_empty() && self.entities.len() > 1 {
            nearby_ids.extend(self.movement.tick_start.iter().map(|&(id, _, _)| id));
        }

        let mut ranked: [((u128, u128), EntityId); 32] =
            [((u128::MAX, u128::MAX), EntityId(0)); 32];
        let mut ranked_len = 0_usize;
        for &cand_id in &nearby_ids {
            if cand_id == query.current_target || Some(cand_id) == abandoned {
                continue;
            }
            let Some(cand_ent) = self.entities.get(&cand_id) else {
                continue;
            };
            if cand_ent.owner == query.owner || !Self::is_damageable(cand_ent) {
                continue;
            }
            let cand_pos = self.tick_start_position(cand_id);
            let revealed = cand_ent.is_attack_revealed_to(query.owner);
            let visible = if cand_ent.is_concealed() {
                Self::is_cloak_revealed(
                    &self.map,
                    &self.vision_maps,
                    query.owner,
                    cand_pos,
                    revealed,
                )
            } else {
                Self::sees_point(
                    &self.map,
                    &self.vision_maps,
                    query.owner,
                    cand_pos,
                    revealed,
                )
            };
            if !visible {
                continue;
            }
            if let Some((leash_orig, leash_r)) = query.leash {
                let allow = leash_r.saturating_add(SimScalar::from_i32(3));
                if !within_distance(leash_orig, cand_pos, i128::from(allow.raw())) {
                    continue;
                }
            }
            let d2 = squared_distance(query.position, cand_pos);
            if ranked_len < ranked.len() {
                ranked[ranked_len] = (d2, cand_id);
                ranked_len += 1;
            } else if let Some((max_idx, _)) = ranked
                .iter()
                .enumerate()
                .max_by_key(|&(_, &(dist, id))| (dist, id))
            {
                if (d2, cand_id) < ranked[max_idx] {
                    ranked[max_idx] = (d2, cand_id);
                }
            }
        }
        self.movement.frontier_ids = nearby_ids;
        ranked[..ranked_len].sort_unstable();

        for &(_, cand_id) in &ranked[..ranked_len] {
            if len >= MAX_SPILLOVER_CANDIDATES {
                break;
            }
            if let Some((spec, rank)) = self.build_target_spec(query, cand_id)? {
                if rank >= cur_rank {
                    out[len] = spec;
                    len += 1;
                }
            }
        }
        Ok((out, len))
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use super::*;

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn pt(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    #[test]
    fn push_priority_matrix_respects_hold_position_and_exempts_lower_tier_attackers() {
        let holder_id = EntityId(10);
        let attacker_id = EntityId(11);
        let attacking = [(
            attacker_id,
            AttackBand {
                target: EntityId(99),
                min: SimScalar::ZERO,
                max: SimScalar::from_i32(2),
            },
        )];
        let holder = SteeringObstacle {
            id: holder_id,
            pos: pt(5, 1, 5, 1),
            radius: s(1, 2),
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: true,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let attacker = SteeringObstacle {
            id: attacker_id,
            ..holder
        };
        // Friendly HoldPosition blocks even higher push_priority (20 > 10).
        assert!(is_unpushable_by_obstacle(
            &holder,
            &attacking,
            PlayerId(0),
            20
        ));
        // Equal-priority attacker blocks equal-priority mover (10 == 10).
        assert!(is_unpushable_by_obstacle(
            &attacker,
            &attacking,
            PlayerId(0),
            10
        ));
        // Higher-priority mover (20 > 10) CAN push through lower-priority attacking ally!
        assert!(!is_unpushable_by_obstacle(
            &attacker,
            &attacking,
            PlayerId(0),
            20
        ));
    }

    #[test]
    fn melee_outer_standby_row_does_not_shadow_inner_ring_and_heavy_sees_through_light(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let r_u = s(3, 8);
        let r_e = s(3, 4);
        let r_eng = r_u + r_e + s(1, 25);
        // Outer standby ally standing 1.5 world units outside `r_eng` at 0°, plus engaged ally at 90°.
        let standby = SteeringObstacle {
            id: EntityId(2),
            pos: SimVec2::new(s(12, 1) + r_eng + s(3, 2), s(12, 1)),
            radius: r_u,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let engaged = SteeringObstacle {
            id: EntityId(3),
            pos: SimVec2::new(s(12, 1), s(12, 1) + r_eng),
            anchored: true,
            ..standby
        };
        let obstacles = vec![standby, engaged];
        let mut grid = super::super::grid::BodyGrid::default();
        grid.rebuild(24, 24, obstacles.iter().map(|o| o.pos));
        let attacking = [(
            EntityId(3),
            AttackBand {
                target: EntityId(99),
                min: SimScalar::ZERO,
                max: r_eng + s(1, 10),
            },
        )];
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius: r_u,
            terrain: r_u,
            class: sim_types::CollisionClass::GROUND,
        };
        let entry = MotionEntry {
            id: EntityId(1),
            policy,
            speed: s(1, 8),
            step: s(1, 8),
            deceleration: None,
            push_priority: 10,
            turn_rate: 4096,
            turn_before_move: false,
            surround_walk: true,
            scan_range: s(6, 1),
            foundation: false,
        };
        let query = FrontierQuery {
            entry,
            owner: PlayerId(0),
            position: pt(16, 1, 12, 1),
            current_target: EntityId(99),
            origin: AttackOrigin::Acquired,
            leash: None,
            kept_slot: None,
            side_pref: 0,
        };
        let spec = TargetSpec {
            id: EntityId(99),
            pos: pt(12, 1, 12, 1),
            pred: pt(12, 1, 12, 1),
            r_eng,
            is_melee: true,
            ground: true,
            foundation: false,
        };
        let mut intervals = Vec::new();
        let mut scratch = Vec::new();
        let free = compute_open_engagement_arcs(
            &map,
            &mut pathfinder,
            &grid,
            &obstacles,
            r_u,
            &attacking,
            &query,
            &spec,
            &mut intervals,
            &mut scratch,
        )?;
        // 0° (behind outer standby unit) remains 100% open; 90° (engaged equal-tier ally) is blocked.
        assert!(free.contains_angle(SimAngle::ZERO));
        assert!(!free.contains_angle(SimAngle::DEG_90));

        // Heavy pusher (`push_priority: 20`) ignores equal-10 engaged ally at 90° too!
        let heavy_query = FrontierQuery {
            entry: MotionEntry {
                push_priority: 20,
                ..entry
            },
            ..query
        };
        let free_heavy = compute_open_engagement_arcs(
            &map,
            &mut pathfinder,
            &grid,
            &obstacles,
            r_u,
            &attacking,
            &heavy_query,
            &spec,
            &mut intervals,
            &mut scratch,
        )?;
        assert!(free_heavy.contains_angle(SimAngle::DEG_90));
        assert_eq!(free_heavy.total_free_units(), FULL_TURN);
        Ok(())
    }
}
