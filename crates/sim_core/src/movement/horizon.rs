//! Analytical 1D polar horizon steering (`MovementPipeline::Horizon`, plan
//! `docs/plans/2026-11-28-unified-crowd-horizon.md` WP3).
//!
//! # Responsibility
//! Computes a mover's per-tick desired displacement vector by projecting nearby blocking terrain
//! edges and non-yielding neighbour bodies onto the 1D circle of bearings `S^1` (`SimAngle`),
//! subtracting their shadows via [`FreeArcList`], and selecting the lowest-cost unobstructed
//! bearing with lateral hysteresis (`MovementMemory::side_pref`) and right-hand rotary counterflow
//! bias (`S06`, `S07`, `S08`, `S11`, `S12`, `S13`, `S17`).
//!
//! # How it fits
//! Invoked from `locomotion::step_toward` whenever `contact.pipeline.runs_horizon()`. All body
//! positions, velocities, priorities, and engagement states are read strictly from the tick-start
//! snapshot, keeping Phase 5 completely independent of entity visitation order (`PermDiff == 0`).
//! Downstream terrain settlement (`slide_along_wall`, `settle_on_terrain`) and hull-turn gating
//! (`gate_step_by_facing` for `turn_before_move` archetypes) run unchanged on the returned step.
//!
//! # Invariants
//! - Zero floating-point arithmetic (`SimScalar`, `SimVec2`, `SimAngle` only).
//! - Zero per-tick heap allocations once [`HorizonScratch`] reaches steady-state capacity.
//! - Friendly `HoldPosition` / immobile bodies cast hard shadows even on higher-`push_priority`
//!   movers, whereas lower-priority non-holding allies cast zero shadow and trigger a `1/2`
//!   parting throttle on contact.

use super::concave::{decay_side_pref, ArcInterval, FreeArcList};
use super::contact::{contact_request, probe_permits};
use super::frontier::{is_unpushable_by_obstacle, obstacle_holds_ground};
use super::math::{
    asin_half_angle, checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction,
    distance, within_distance,
};
use super::ring::angle_from;
use super::tuning::{
    HORIZON_BODY_MAX_HALF, HORIZON_BODY_MIN_LOOKAHEAD, HORIZON_BODY_SHADOW_PAD,
    HORIZON_BOXED_THROTTLE, HORIZON_BUMPER_CONE, HORIZON_BUMPER_MAX_HALF,
    HORIZON_BUMPER_RADIUS_FACTOR, HORIZON_CLEARANCE_MARGIN, HORIZON_CLOSE_TARGET_SHELL,
    HORIZON_COMOVING_COS, HORIZON_FIRING_LINE_MAX_TURN, HORIZON_FIRING_LINE_WAIT_SHELL,
    HORIZON_GAP_OVERSHOOT, HORIZON_HEAVY_SHELL_FACTOR, HORIZON_IDLE_BACKSTOP_REACH,
    HORIZON_IDLE_CLEAR_MARGIN, HORIZON_IDLE_CLUSTER_GAP, HORIZON_IDLE_OCCLUDER_CONE,
    HORIZON_IDLE_PART_MAX_HALF, HORIZON_IDLE_PART_SHELL, HORIZON_MARCH_RECOVERY_MAX_DIFF,
    HORIZON_MARCH_RECOVERY_RATE, HORIZON_MAX_TURN, HORIZON_MOVING_PEER_SPEED_FRAC,
    HORIZON_ONCOMING_CONE, HORIZON_ONCOMING_COS, HORIZON_ONCOMING_DIST_FACTOR,
    HORIZON_REVERSE_SETTLE_ANGLE, HORIZON_RIGHT_HAND_BIAS, HORIZON_ROTARY_HALF_DEN,
    HORIZON_ROTARY_HALF_NUM, HORIZON_ROTARY_MAX_HALF, HORIZON_ROTARY_RADIUS_FACTOR,
    HORIZON_ROTARY_SHIFT_DEN, HORIZON_ROTARY_SHIFT_NUM, HORIZON_SAME_TARGET_NUDGE_FACTOR,
    HORIZON_SLOW_PEER_MAX_HALF, HORIZON_SLOW_PEER_RADIUS_FACTOR, HORIZON_SLOW_PEER_SHELL,
    HORIZON_TURN_DROP_DEN, HORIZON_TURN_DROP_NUM, HORIZON_TURN_MIN_SCALE,
    HORIZON_WALL_CORNER_SETTLE_ANGLE, HORIZON_WALL_MAX_HALF, HORIZON_WALL_MIN_LOOKAHEAD,
    HORIZON_WALL_RADIUS_FACTOR, HORIZON_WALL_SPEED_TICKS, HORIZON_WALL_SUBDIV_MIN_LEN,
    HORIZON_WALL_SUBDIV_MIN_SPAN, HORIZON_WALL_SUBDIV_STEPS, SOLVER_M1_MIN_SPEED_DIV,
};
use super::{AttackBand, MotionPolicy, MovementLayer, MovementMathError};
use crate::steering::{ContactBody, SteeringObstacle};
use sim_map::{Pathfinder, SimMap, WallSegment};
use sim_types::{EntityId, SimAngle, SimScalar, SimVec2};

/// Reusable scratch buffers for [`horizon_step`], stored inside `MovementWorkspace`.
// PERFORMANCE RATIONALE:
// Why: `horizon_step` runs for every moving unit on every tick (400 calls/tick in large clashes);
//      allocating wall-segment or angular-interval `Vec`s per unit would allocate in steady state.
// What: Retain cleared `Vec`s in `MovementWorkspace` so steady-state ticks perform zero heap
//      allocations (`sync_allocation_count_tests.rs`).
// Trade-off: Retains high-water capacity for one unit's local neighbourhood (< 4 KiB).
#[derive(Default)]
pub(crate) struct HorizonScratch {
    /// Nearby blocking `NavMesh` wall segments for ground horizon projection.
    pub wall_segments: Vec<WallSegment>,
    /// Blocked angular intervals collected around the mover this tick.
    pub intervals: Vec<ArcInterval>,
    /// Overflow linear-segment buffer for [`FreeArcList::subtract_intervals`].
    pub arc_scratch: Vec<(u32, u32)>,
}

/// Unengaged `AttackMove` / `AcquireMove` steering regime (`WP9`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AttackWalkMode {
    /// Not an unengaged `AttackMove` / `AcquireMove` walk (`Move`, pursuit, etc.).
    #[default]
    None,
    /// Unengaged `AttackMove` walk converging onto a focused target cluster or near terrain.
    Standard,
    /// Open-field unengaged `AttackMove` walk capped at `~60°` behind a wide battle line.
    LineCap,
}

impl AttackWalkMode {
    const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    const fn caps_line_turn(self) -> bool {
        matches!(self, Self::LineCap)
    }
}

/// Immutable per-step inputs to [`horizon_step`].
pub(crate) struct HorizonInput<'a> {
    /// Authoritative map.
    pub map: &'a SimMap,
    /// Mover's collision and terrain policy.
    pub policy: MotionPolicy,
    /// Mover's identity, owner, priority, tick-start position, and collision radius.
    pub body: ContactBody,
    /// Mover's effective top speed in world units per tick.
    pub top_speed: SimScalar,
    /// Accelerated and braked step budget for this tick, in world units.
    pub step_budget: SimScalar,
    /// Active steering waypoint or destination, in world units.
    pub goal: SimVec2,
    /// Euclidean distance from `body.pos` to `goal`, in world units.
    pub gap: SimScalar,
    /// Optional target entity (chase or follow) exempted from horizon body shadows.
    pub ignored: Option<EntityId>,
    /// Whether `ignored` is exempted at all distances (`true` for straight pursuit and `Follow`;
    /// `false` when wrapping around `ignored` toward an open ring gap).
    pub ignore_far: bool,
    /// Whether `D-δ` tangential melee ring nudging is active for this pursuit.
    pub melee_nudge: bool,
    /// Unengaged `AttackMove` / `AcquireMove` mode (`WP9`).
    pub attack_walk: AttackWalkMode,
    /// Nearby tick-start obstacles in `policy.class`.
    pub neighbours: &'a [SteeringObstacle],
    /// Sorted tick-start attacking units (`(id, band)`).
    pub attacking_at_start: &'a [(EntityId, AttackBand)],
    /// Sorted entities whose non-queued orders were replaced by player commands this tick.
    pub fresh_command_ids: &'a [EntityId],
    /// Mover's tick-start achieved velocity, in world units per tick (`T1` continuity).
    pub prev_velocity: SimVec2,
    /// Whether the mover's current order was already active before this tick (`T1` continuity).
    pub order_continuing: bool,
    /// Current Q10 lateral turn preference (`[-1024, 1024]`).
    pub side_pref: i16,
}

/// Returns `Some(prev_heading)` when the mover's ongoing order achieved `> top_speed / 4` last tick.
fn active_prev_heading(input: &HorizonInput<'_>) -> Result<Option<SimAngle>, MovementMathError> {
    if !input.order_continuing {
        return Ok(None);
    }
    let prev_spd = distance(input.prev_velocity, SimVec2::ZERO)?;
    if prev_spd <= input.top_speed / SOLVER_M1_MIN_SPEED_DIV {
        return Ok(None);
    }
    Ok(Some(angle_from(SimVec2::ZERO, input.prev_velocity)))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ShadowBarrierKind {
    #[default]
    None,
    AlliedAttackersOnly,
    HardBarrier,
}

impl ShadowBarrierKind {
    fn record_allied(&mut self) {
        if *self == Self::None {
            *self = Self::AlliedAttackersOnly;
        }
    }

    fn record_hard(&mut self) {
        *self = Self::HardBarrier;
    }
}

#[derive(Clone, Copy, Default)]
struct BodyScanModifiers {
    parting_throttle: bool,
    right_bias: i32,
    front_idle_ally: Option<(SimAngle, SimScalar)>,
    barrier_kind: ShadowBarrierKind,
    touching_allied_front_ahead: bool,
}

/// Finds the nearest equal-priority `idle` ally directly ahead of `input.body`, if any (`E2-T5`).
fn find_front_idle_ally(
    input: &HorizonInput<'_>,
    desired_angle: SimAngle,
) -> Result<Option<(SimAngle, SimScalar)>, MovementMathError> {
    let body = input.body;
    let mut best: Option<(SimAngle, SimScalar)> = None;
    for other in input.neighbours {
        if other.id == body.id
            || other.owner != body.owner
            || other.push_priority != body.push_priority
            || is_unpushable_by_obstacle(
                other,
                input.attacking_at_start,
                body.owner,
                body.push_priority,
            )
        {
            continue;
        }
        let other_idle = other.idle || other.settled_on.is_some() || other.resting_on.is_some();
        if !other_idle {
            continue;
        }
        let max_d = body
            .radius
            .saturating_add(other.radius)
            .saturating_add(input.step_budget)
            .saturating_add(SimScalar::HALF);
        if !within_distance(other.pos, body.pos, i128::from(max_d.raw()) + 1) {
            continue;
        }
        let d = distance(other.pos, body.pos)?;
        if d <= SimScalar::EPSILON || d > max_d {
            continue;
        }
        let phi = angle_from(body.pos, other.pos);
        if desired_angle.diff(phi).unsigned_abs() <= HORIZON_IDLE_OCCLUDER_CONE
            && best.is_none_or(|(_, bd)| d < bd)
        {
            best = Some((phi, d));
        }
    }
    Ok(best)
}

/// Casts angular wall shadows from nearby `NavMesh` blocking edges onto `intervals` (ground only).
fn cast_wall_shadows(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    lookahead: SimScalar,
    wall_segments: &mut Vec<WallSegment>,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    if input.policy.layer != MovementLayer::Ground {
        return Ok(());
    }
    let origin = input.body.pos;
    let terrain_r = input.policy.terrain_radius();
    let max_reach = lookahead.saturating_add(terrain_r);
    // PERFORMANCE RATIONALE:
    // Why: When peer body shadows make `intervals` non-empty in open-field 400-unit clashes, an
    //      unconditional mesh query would still inspect an 81-cell box per unit.
    // What: Skip `blocking_segments_within` in O(1) whenever `Pathfinder::is_clear_within` proves
    //      zero blocking edges lie within `max_reach` of `origin`.
    // Trade-off: None — `blocking_segments_within` produces an empty slice whenever `is_clear_within`
    //      returns `true`, keeping results bit-identical.
    if pathfinder.navmesh().is_none() || pathfinder.is_clear_within(input.map, origin, max_reach) {
        return Ok(());
    }
    let req = contact_request(origin, max_reach);
    pathfinder.blocking_segments_within(input.map, &req, origin, wall_segments);

    for seg in wall_segments.iter() {
        let foot = seg.contact.point;
        let d_foot = distance(foot, origin)?;
        let phi_foot = if d_foot <= SimScalar::EPSILON {
            angle_from(SimVec2::ZERO, -seg.contact.normal)
        } else {
            angle_from(origin, foot)
        };
        let half_foot = if d_foot <= terrain_r {
            HORIZON_WALL_MAX_HALF
        } else {
            asin_half_angle(terrain_r, d_foot)?.min(HORIZON_WALL_MAX_HALF)
        };
        intervals.push(ArcInterval {
            centre: phi_foot,
            half: half_foot,
        });

        let edge_len = distance(seg.start, seg.end)?;
        if edge_len <= HORIZON_WALL_SUBDIV_MIN_LEN {
            continue;
        }
        let edge_dir = direction(seg.end, seg.start)?;
        let foot_t = checked_dot(checked_vec_sub(foot, seg.start)?, edge_dir)?
            .clamp(SimScalar::ZERO, edge_len);
        let t_lo = (foot_t - max_reach).max(SimScalar::ZERO);
        let t_hi = (foot_t + max_reach).min(edge_len);
        let span = t_hi - t_lo;
        if span <= HORIZON_WALL_SUBDIV_MIN_SPAN {
            continue;
        }
        for k in 0..=HORIZON_WALL_SUBDIV_STEPS {
            let t = t_lo
                + span * SimScalar::from_i32(k) / SimScalar::from_i32(HORIZON_WALL_SUBDIV_STEPS);
            let sample = checked_vec_add(seg.start, checked_vec_scale(edge_dir, t)?)?;
            let ds = distance(sample, origin)?;
            if ds > SimScalar::EPSILON && ds <= max_reach {
                let half = if ds <= terrain_r {
                    HORIZON_WALL_MAX_HALF
                } else {
                    asin_half_angle(terrain_r, ds)?.min(HORIZON_WALL_MAX_HALF)
                };
                intervals.push(ArcInterval {
                    centre: angle_from(origin, sample),
                    half,
                });
            }
        }
    }
    Ok(())
}

/// Casts angular shadow (or rotary counterflow / parting modifier) for one neighbour `other`.
// PERFORMANCE RATIONALE:
// Why: In 400-unit marches each unit gathers ~70 deferred horizon neighbours; calling
//      `admits` (`on_connected_ground` Bresenham walk), `distance` (`isqrt`), and `atan2` on
//      co-moving or idle peers that cast zero shadow burned ~60% of `step_toward` instructions.
// What: Reject out-of-range, `idle`, and non-bumper co-moving peers via `within_distance` and
//      heading-dot filters first, invoking `admits`, `distance`, and `angle_from` only on
//      neighbours that can emit a shadow or parting modifier.
// Trade-off: A few extra integer comparisons on active blockers to skip >95% of Bresenham walks,
//      roots, and `atan2` calls with bit-identical results.
#[expect(
    clippy::too_many_arguments,
    reason = "borrows horizon inputs, precomputed desired direction, admits closure, and scratch"
)]
fn cast_single_body_shadow(
    input: &HorizonInput<'_>,
    pathfinder: &Pathfinder,
    other: &SteeringObstacle,
    lookahead: SimScalar,
    desired_dir: SimVec2,
    desired_angle: SimAngle,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let body = input.body;
    let origin = body.pos;
    let max_reach = lookahead.saturating_add(other.radius);
    if !within_distance(other.pos, origin, i128::from(max_reach.raw()) + 1) {
        return Ok(());
    }
    let r_base = body.radius.saturating_add(other.radius);
    if input.ignored == Some(other.id) && input.ignore_far {
        return Ok(());
    }
    if other.owner == body.owner
        && body.push_priority > other.push_priority
        && !obstacle_holds_ground(other, input.attacking_at_start)
    {
        if !modifiers.parting_throttle {
            let shell = r_base * HORIZON_HEAVY_SHELL_FACTOR;
            let rel = checked_vec_sub(other.pos, origin)?;
            if within_distance(other.pos, origin, i128::from(shell.raw()) + 1)
                && checked_dot(rel, desired_dir)? > SimScalar::ZERO
                && admits(other)
            {
                let d = distance(other.pos, origin)?;
                if d > SimScalar::EPSILON && d <= max_reach && d < shell {
                    modifiers.parting_throttle = true;
                }
            }
        }
        return Ok(());
    }

    let comb_r = r_base.saturating_add(HORIZON_BODY_SHADOW_PAD);
    if !is_unpushable_by_obstacle(
        other,
        input.attacking_at_start,
        body.owner,
        body.push_priority,
    ) {
        let other_idle = other.idle || other.settled_on.is_some() || other.resting_on.is_some();
        if other_idle {
            let geometry = ShadowGeometry {
                max_reach,
                r_base,
                comb_r,
                desired_dir,
            };
            return cast_lone_idle_ally_shadow(
                input, pathfinder, other, geometry, admits, intervals,
            );
        }
        if input.attack_walk.is_active() && other.owner == body.owner && other.is_standing() {
            let wait_shell = r_base.saturating_add(HORIZON_FIRING_LINE_WAIT_SHELL);
            if within_distance(other.pos, origin, i128::from(wait_shell.raw()) + 1) {
                let rel = checked_vec_sub(other.pos, origin)?;
                if checked_dot(rel, desired_dir)? > SimScalar::ZERO
                    && admits(other)
                    && distance(other.pos, origin)? <= wait_shell
                {
                    modifiers.touching_allied_front_ahead = true;
                }
            }
        }
        return cast_moving_ally_shadow(
            input,
            other,
            max_reach,
            r_base,
            comb_r,
            desired_dir,
            desired_angle,
            admits,
            modifiers,
            intervals,
        );
    }

    if !admits(other) {
        return Ok(());
    }
    let geometry = ShadowGeometry {
        max_reach,
        r_base,
        comb_r,
        desired_dir,
    };
    cast_unpushable_body_shadow(input, other, geometry, modifiers, intervals)
}

/// Geometry `cast_single_body_shadow` precomputes for one neighbour and shares with its helpers:
/// the neighbour's reach (lookahead plus its radius), the radius sum `r_a + r_b` and its padded
/// shadow radius, world units, and the unit desired direction of the walker.
#[derive(Clone, Copy)]
struct ShadowGeometry {
    max_reach: SimScalar,
    r_base: SimScalar,
    comb_r: SimScalar,
    desired_dir: SimVec2,
}

/// Emits a gentle core deflection shadow around a lone open-terrain `idle` ally so marching squads
/// do not snowplow their own stationary spellcasters into enemy range (`WP9`, Battle `38b`), while
/// suppressing the shadow in narrow corridors (`S10`, `E2-T5`), behind enemy/holding backstops
/// (`E2-T5`), when touching at tick start (`push_priority_tests`), or inside multi-unit idle
/// clusters (`S06`).
fn cast_lone_idle_ally_shadow(
    input: &HorizonInput<'_>,
    pathfinder: &Pathfinder,
    other: &SteeringObstacle,
    geometry: ShadowGeometry,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let ShadowGeometry {
        max_reach,
        r_base,
        desired_dir,
        ..
    } = geometry;
    let body = input.body;
    if !input.attack_walk.is_active()
        || other.owner != body.owner
        || body.push_priority != other.push_priority
        || obstacle_holds_ground(other, input.attacking_at_start)
    {
        return Ok(());
    }
    let origin = body.pos;
    let shell = r_base.saturating_add(HORIZON_IDLE_PART_SHELL);
    if !within_distance(other.pos, origin, i128::from(shell.raw()) + 1) {
        return Ok(());
    }
    if checked_dot(checked_vec_sub(other.pos, origin)?, desired_dir)? <= SimScalar::ZERO {
        return Ok(());
    }
    if input.policy.layer == MovementLayer::Ground
        && !pathfinder.is_clear_within(
            input.map,
            other.pos,
            other.radius.saturating_add(HORIZON_IDLE_CLEAR_MARGIN),
        )
    {
        return Ok(());
    }
    if !admits(other) {
        return Ok(());
    }
    let d = distance(other.pos, origin)?;
    let min_d = r_base * crate::movement::tuning::EMERGENCY_SEPARATION;
    if d <= min_d || d > shell.min(max_reach) {
        return Ok(());
    }
    for n in input.neighbours {
        if n.id == body.id || n.id == other.id {
            continue;
        }
        if n.owner != body.owner || obstacle_holds_ground(n, input.attacking_at_start) {
            let back_reach = other
                .radius
                .saturating_add(n.radius)
                .saturating_add(HORIZON_IDLE_BACKSTOP_REACH);
            if within_distance(n.pos, other.pos, i128::from(back_reach.raw()) + 1)
                && checked_dot(checked_vec_sub(n.pos, other.pos)?, desired_dir)? > SimScalar::ZERO
                && distance(n.pos, other.pos)? <= back_reach
            {
                return Ok(());
            }
        } else if n.idle || n.settled_on.is_some() || n.resting_on.is_some() {
            let clus_reach = other
                .radius
                .saturating_add(n.radius)
                .saturating_add(HORIZON_IDLE_CLUSTER_GAP);
            if within_distance(n.pos, other.pos, i128::from(clus_reach.raw()) + 1)
                && distance(n.pos, other.pos)? <= clus_reach
            {
                return Ok(());
            }
        }
    }
    let eff_r = r_base.min(d.saturating_sub(SimScalar::EPSILON));
    if eff_r > SimScalar::ZERO {
        let half = asin_half_angle(eff_r, d)?.min(HORIZON_IDLE_PART_MAX_HALF);
        intervals.push(ArcInterval {
            centre: angle_from(origin, other.pos),
            half,
        });
    }
    Ok(())
}

/// Appends the hard horizon shadow cast by an admitted unpushable neighbour `other`.
fn cast_unpushable_body_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    geometry: ShadowGeometry,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let ShadowGeometry {
        max_reach,
        r_base,
        comb_r,
        desired_dir,
    } = geometry;
    let body = input.body;
    let origin = body.pos;
    let d = distance(other.pos, origin)?;
    if d <= SimScalar::EPSILON || d > max_reach {
        return Ok(());
    }
    if input.ignored == Some(other.id) && d <= r_base.saturating_add(HORIZON_CLOSE_TARGET_SHELL) {
        return Ok(());
    }
    let phi = angle_from(origin, other.pos);
    if let Some((idle_phi, idle_d)) = modifiers.front_idle_ally {
        if other.owner != body.owner
            && idle_phi.diff(phi).unsigned_abs() <= HORIZON_IDLE_OCCLUDER_CONE
            && d > idle_d.saturating_add(other.radius)
        {
            return Ok(());
        }
    }
    let holds_ground = obstacle_holds_ground(other, input.attacking_at_start);
    let heavy_approaching = other.owner == body.owner
        && other.push_priority > body.push_priority
        && !other.is_standing();
    let nudges_same_target = input.melee_nudge
        && other.owner == body.owner
        && other.push_priority == body.push_priority
        && !holds_ground
        && input.ignored.is_some_and(|tgt| {
            input
                .attacking_at_start
                .binary_search_by_key(&other.id, |&(id, _)| id)
                .is_ok_and(|idx| input.attacking_at_start[idx].1.target == tgt)
        });
    let eff_r = if heavy_approaching {
        r_base * HORIZON_HEAVY_SHELL_FACTOR
    } else if nudges_same_target {
        r_base * HORIZON_SAME_TARGET_NUDGE_FACTOR
    } else {
        comb_r
    };
    let half = if d <= eff_r {
        HORIZON_BODY_MAX_HALF
    } else {
        asin_half_angle(eff_r, d)?
    };
    intervals.push(ArcInterval {
        centre: phi,
        half: half.min(HORIZON_BODY_MAX_HALF),
    });
    if other.owner != body.owner || holds_ground || other.push_priority > body.push_priority {
        modifiers.barrier_kind.record_hard();
    } else {
        modifiers.barrier_kind.record_allied();
        if d <= r_base.saturating_add(HORIZON_FIRING_LINE_WAIT_SHELL)
            && checked_dot(checked_vec_sub(other.pos, origin)?, desired_dir)? > SimScalar::ZERO
        {
            modifiers.touching_allied_front_ahead = true;
        }
    }
    Ok(())
}

/// Emits a clockwise-biased rotary shadow when an oncoming peer approaches within [`HORIZON_ONCOMING_CONE`].
fn emit_oncoming_rotary(
    origin: SimVec2,
    other_pos: SimVec2,
    d: SimScalar,
    comb_r: SimScalar,
    desired_angle: SimAngle,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let phi = angle_from(origin, other_pos);
    if desired_angle.diff(phi).unsigned_abs() < HORIZON_ONCOMING_CONE {
        let raw_hw = asin_half_angle(comb_r * HORIZON_ROTARY_RADIUS_FACTOR, d.max(comb_r))?;
        let shift = (raw_hw / HORIZON_ROTARY_SHIFT_DEN) * HORIZON_ROTARY_SHIFT_NUM
            + ((raw_hw % HORIZON_ROTARY_SHIFT_DEN) * HORIZON_ROTARY_SHIFT_NUM)
                / HORIZON_ROTARY_SHIFT_DEN;
        let half = ((raw_hw / HORIZON_ROTARY_HALF_DEN) * HORIZON_ROTARY_HALF_NUM
            + ((raw_hw % HORIZON_ROTARY_HALF_DEN) * HORIZON_ROTARY_HALF_NUM)
                / HORIZON_ROTARY_HALF_DEN)
            .min(HORIZON_ROTARY_MAX_HALF);
        intervals.push(ArcInterval {
            centre: SimAngle::from_raw(phi.raw().wrapping_add(shift)),
            half,
        });
        modifiers.right_bias = HORIZON_RIGHT_HAND_BIAS;
    }
    Ok(())
}

/// Casts asymmetric right-hand rotary shadow for oncoming/crossing equal-priority peers (`D-4`),
/// plus a narrow bumper shadow for immediately touching co-moving pursuers (`F-1'`).
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper sharing precomputed geometry from cast_single_body_shadow"
)]
fn cast_moving_ally_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    max_reach: SimScalar,
    r_base: SimScalar,
    comb_r: SimScalar,
    desired_dir: SimVec2,
    desired_angle: SimAngle,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let origin = input.body.pos;
    let oncoming_lim = r_base * HORIZON_ONCOMING_DIST_FACTOR;
    let slow_lim = comb_r.saturating_add(HORIZON_SLOW_PEER_SHELL);
    let peer_lim = oncoming_lim.max(slow_lim);
    if !within_distance(other.pos, origin, i128::from(peer_lim.raw()) + 1) {
        return Ok(());
    }
    let other_vel = if !input.fresh_command_ids.is_empty()
        && input.fresh_command_ids.binary_search(&other.id).is_ok()
    {
        SimVec2::ZERO
    } else {
        other.velocity
    };
    let v_dot = checked_dot(other_vel, desired_dir)?;
    let v_l1 = other_vel.x.abs().saturating_add(other_vel.y.abs());
    if input.ignored.is_none() && v_dot >= v_l1 * HORIZON_ONCOMING_COS {
        return Ok(());
    }
    let min_peer_spd = input.top_speed * HORIZON_MOVING_PEER_SPEED_FRAC;
    let fast_possible = !within_distance(other_vel, SimVec2::ZERO, i128::from(min_peer_spd.raw()));
    let ospd = if fast_possible {
        distance(other_vel, SimVec2::ZERO)?
    } else {
        SimScalar::ZERO
    };
    if ospd > min_peer_spd {
        if v_dot > ospd * HORIZON_COMOVING_COS {
            return emit_comoving_bumper(
                input,
                other,
                max_reach,
                comb_r,
                desired_angle,
                admits,
                intervals,
            );
        }
        if v_dot < ospd * HORIZON_ONCOMING_COS
            && within_distance(other.pos, origin, i128::from(oncoming_lim.raw()) + 1)
            && admits(other)
        {
            let d = distance(other.pos, origin)?;
            if d > SimScalar::EPSILON
                && d <= max_reach
                && d < oncoming_lim
                && !(input.ignored == Some(other.id)
                    && d <= r_base.saturating_add(HORIZON_CLOSE_TARGET_SHELL))
            {
                emit_oncoming_rotary(
                    origin,
                    other.pos,
                    d,
                    comb_r,
                    desired_angle,
                    modifiers,
                    intervals,
                )?;
            }
        }
    } else {
        emit_slow_pursuit_shadow(
            input, other, max_reach, r_base, comb_r, slow_lim, admits, intervals,
        )?;
    }
    Ok(())
}

/// Rule `D-H7k` (plan `2026-11-28-unified-crowd-horizon` §14.5, B-272, mechanism M7): whether a
/// non-pursuit walker that is itself blocked touches the slow friend `other`, so it gets the
/// slow-peer shadow pursuers already cast ([`emit_slow_pursuit_shadow`]'s geometry and
/// constants). Blocked means its order is continuing and it achieved no more than
/// [`HORIZON_MOVING_PEER_SPEED_FRAC`] of its top speed last tick, the horizon's own "actively
/// moving" threshold, which also made `other` slow; touching means within the padded radius sum
/// `comb_r`.
///
/// Why it is right in general: in `StarCraft` II a unit that cannot advance paths round a
/// stationary friend; it pushes only idle friends, and a friend that is itself blocked is not
/// idle. Without the shadow, two blocked walkers facing each other (in a doorway, a choke or a
/// crossing flow) each steer straight into the other for ever, and only a give-up from behind
/// releases them; a turn along the friend's tangent can make progress where pressing cannot. The
/// walker must be blocked itself, so free-flowing walkers keep passing through moving friends
/// (D-β): the rejected prototype that cast the shadow for every walker deflected them.
fn blocked_walker_touches(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    comb_r: SimScalar,
) -> bool {
    let crawl = input.top_speed * HORIZON_MOVING_PEER_SPEED_FRAC;
    input.ignored.is_none()
        && input.order_continuing
        && other.owner == input.body.owner
        && within_distance(input.prev_velocity, SimVec2::ZERO, i128::from(crawl.raw()))
        && within_distance(other.pos, input.body.pos, i128::from(comb_r.raw()) + 1)
}

/// Emits a soft ring-wrapping shadow around slow pursuing peers, and (`D-H7k`) around a slow
/// friend that a blocked non-pursuit walker touches.
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper sharing precomputed geometry from cast_moving_ally_shadow"
)]
fn emit_slow_pursuit_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    max_reach: SimScalar,
    r_base: SimScalar,
    comb_r: SimScalar,
    slow_lim: SimScalar,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let origin = input.body.pos;
    let pursuit = input.ignored.is_some() && !input.ignore_far;
    if (pursuit || blocked_walker_touches(input, other, comb_r))
        && within_distance(other.pos, origin, i128::from(slow_lim.raw()) + 1)
        && admits(other)
    {
        let d = distance(other.pos, origin)?;
        if d > SimScalar::EPSILON
            && d <= max_reach
            && d < slow_lim
            && !(input.ignored == Some(other.id)
                && d <= r_base.saturating_add(HORIZON_CLOSE_TARGET_SHELL))
        {
            let half = asin_half_angle(comb_r * HORIZON_SLOW_PEER_RADIUS_FACTOR, d.max(comb_r))?;
            intervals.push(ArcInterval {
                centre: angle_from(origin, other.pos),
                half: half.min(HORIZON_SLOW_PEER_MAX_HALF),
            });
        }
    }
    Ok(())
}

/// Emits a narrow overlapping co-moving pursuit bumper when two peers step onto the same ring slot.
fn emit_comoving_bumper(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    max_reach: SimScalar,
    comb_r: SimScalar,
    desired_angle: SimAngle,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let origin = input.body.pos;
    if input.ignored.is_none()
        || !within_distance(other.pos, origin, i128::from(comb_r.raw()) + 1)
        || !admits(other)
    {
        return Ok(());
    }
    let d = distance(other.pos, origin)?;
    if d > SimScalar::EPSILON && d <= max_reach && d < comb_r {
        let phi = angle_from(origin, other.pos);
        if desired_angle.diff(phi).unsigned_abs() < HORIZON_BUMPER_CONE {
            let half = asin_half_angle(comb_r * HORIZON_BUMPER_RADIUS_FACTOR, comb_r)?
                .min(HORIZON_BUMPER_MAX_HALF);
            intervals.push(ArcInterval { centre: phi, half });
        }
    }
    Ok(())
}

/// Casts wall shadows only when the direct step hits terrain or peer bodies deflected the mover,
/// so units walking tangent to a structure face or onto a resource/foundation stay on their line.
fn maybe_cast_wall_shadows(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    desired_dir: SimVec2,
    wall_lookahead: SimScalar,
    scratch: &mut HorizonScratch,
) -> Result<(), MovementMathError> {
    let direct_step = checked_vec_add(
        input.body.pos,
        checked_vec_scale(desired_dir, input.step_budget.min(input.gap))?,
    )?;
    if !scratch.intervals.is_empty()
        || (input.policy.layer == MovementLayer::Ground
            && !probe_permits(
                input.map,
                pathfinder,
                input.policy,
                input.body.pos,
                direct_step,
            ))
    {
        cast_wall_shadows(
            input,
            pathfinder,
            wall_lookahead,
            &mut scratch.wall_segments,
            &mut scratch.intervals,
        )?;
    }
    Ok(())
}

/// Applies `T1` snap-back settling and smooth march recovery to `chosen_angle`; returns `None`
/// when `chosen_angle` reverses `prev_heading` past the settle threshold.
fn apply_heading_continuity(
    input: &HorizonInput<'_>,
    free_arcs: &FreeArcList,
    has_walls: bool,
    desired_angle: SimAngle,
    prev_heading: Option<SimAngle>,
    mut chosen_angle: SimAngle,
) -> Option<SimAngle> {
    let Some(prev) = prev_heading else {
        return Some(chosen_angle);
    };
    let prev_diff = prev.diff(chosen_angle).unsigned_abs();
    let settle_limit = if input.ignored.is_none() && has_walls {
        HORIZON_WALL_CORNER_SETTLE_ANGLE
    } else {
        HORIZON_REVERSE_SETTLE_ANGLE
    };
    if prev_diff > settle_limit {
        return None;
    }
    if input.ignored.is_none()
        && chosen_angle == desired_angle
        && prev_diff > HORIZON_MARCH_RECOVERY_RATE
        && prev_diff <= HORIZON_MARCH_RECOVERY_MAX_DIFF
    {
        let eased = prev.rotate_towards(chosen_angle, HORIZON_MARCH_RECOVERY_RATE);
        if free_arcs.contains_angle(eased) {
            chosen_angle = eased;
        }
    }
    Some(chosen_angle)
}

/// Computes `(velocity, updated_side_pref)` for one mover using the 1D polar horizon.
pub(crate) fn horizon_step(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
    mut admits: impl FnMut(&SteeringObstacle) -> bool,
) -> Result<(SimVec2, i16), MovementMathError> {
    if input.gap <= SimScalar::EPSILON || input.step_budget <= SimScalar::ZERO {
        return Ok((SimVec2::ZERO, decay_side_pref(input.side_pref)));
    }
    let desired_dir = direction(input.goal, input.body.pos)?;
    if desired_dir == SimVec2::ZERO {
        return Ok((SimVec2::ZERO, decay_side_pref(input.side_pref)));
    }
    let desired_angle = angle_from(input.body.pos, input.goal);
    let wall_horizon = (input.top_speed * HORIZON_WALL_SPEED_TICKS)
        .max(input.policy.radius * HORIZON_WALL_RADIUS_FACTOR)
        .max(HORIZON_WALL_MIN_LOOKAHEAD);
    let body_horizon = wall_horizon.max(HORIZON_BODY_MIN_LOOKAHEAD);
    let gap_cap = input.gap.saturating_add(HORIZON_GAP_OVERSHOOT);
    let wall_lookahead = wall_horizon.min(gap_cap);
    let body_lookahead = body_horizon.min(gap_cap);

    scratch.intervals.clear();
    scratch.wall_segments.clear();
    let mut modifiers = BodyScanModifiers {
        front_idle_ally: find_front_idle_ally(input, desired_angle)?,
        ..BodyScanModifiers::default()
    };
    for other in input.neighbours {
        if other.id != input.body.id {
            cast_single_body_shadow(
                input,
                pathfinder,
                other,
                body_lookahead,
                desired_dir,
                desired_angle,
                &mut admits,
                &mut modifiers,
                &mut scratch.intervals,
            )?;
        }
    }
    maybe_cast_wall_shadows(input, pathfinder, desired_dir, wall_lookahead, scratch)?;
    if !scratch.wall_segments.is_empty() {
        modifiers.barrier_kind.record_hard();
    }

    let free_arcs = FreeArcList::subtract_intervals(&scratch.intervals, &mut scratch.arc_scratch);
    let mut budget = input.step_budget.min(input.gap);
    if modifiers.parting_throttle {
        budget *= SimScalar::HALF;
    }
    let prev_heading = active_prev_heading(input)?;
    let firing_line_wrap = input.attack_walk.caps_line_turn()
        && modifiers.barrier_kind == ShadowBarrierKind::AlliedAttackersOnly;
    let max_turn = if firing_line_wrap {
        HORIZON_FIRING_LINE_MAX_TURN
    } else {
        HORIZON_MAX_TURN
    };
    let Some((raw_angle, next_pref)) = free_arcs.closest_angle_with_margin(
        desired_angle,
        HORIZON_CLEARANCE_MARGIN,
        max_turn,
        input.side_pref,
        modifiers.right_bias,
        prev_heading,
    ) else {
        if prev_heading.is_some() || (firing_line_wrap && modifiers.touching_allied_front_ahead) {
            return Ok((SimVec2::ZERO, decay_side_pref(input.side_pref)));
        }
        let boxed = input.step_budget * HORIZON_BOXED_THROTTLE;
        let damped = budget.min(boxed);
        return Ok((
            checked_vec_scale(desired_dir, damped)?,
            decay_side_pref(input.side_pref),
        ));
    };
    let Some(chosen_angle) = apply_heading_continuity(
        input,
        &free_arcs,
        !scratch.wall_segments.is_empty(),
        desired_angle,
        prev_heading,
        raw_angle,
    ) else {
        return Ok((SimVec2::ZERO, next_pref));
    };

    let turn_abs = i32::from(desired_angle.diff(chosen_angle).unsigned_abs());
    let turn_drop = SimScalar::from_i32(turn_abs) * HORIZON_TURN_DROP_NUM / HORIZON_TURN_DROP_DEN;
    let cos_scale = (SimScalar::ONE - turn_drop).max(HORIZON_TURN_MIN_SCALE);
    let final_speed = (budget * cos_scale).min(input.gap);
    let chosen_dir = SimVec2::new(chosen_angle.cos(), chosen_angle.sin());
    Ok((checked_vec_scale(chosen_dir, final_speed)?, next_pref))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::{CollisionClass, PlayerId};

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn pt(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    fn test_policy(r: SimScalar) -> MotionPolicy {
        MotionPolicy {
            layer: MovementLayer::Ground,
            radius: r,
            terrain: r,
            class: CollisionClass::GROUND,
        }
    }

    #[test]
    fn head_on_equal_priority_movers_both_choose_clockwise_right_hand_pass(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(3, 8);
        let spd = s(1, 8);

        let a_obs = SteeringObstacle {
            id: EntityId(1),
            pos: pt(10, 1, 12, 1),
            radius: r,
            velocity: pt(1, 8, 0, 1),
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let b_obs = SteeringObstacle {
            id: EntityId(2),
            pos: pt(12, 1, 12, 1),
            velocity: pt(-1, 8, 0, 1),
            ..a_obs
        };

        let (vel_a, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: a_obs.id,
                    owner: a_obs.owner,
                    push_priority: 10,
                    pos: a_obs.pos,
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(18, 1, 12, 1),
                gap: s(8, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                attack_walk: AttackWalkMode::None,
                neighbours: &[b_obs],
                attacking_at_start: &[],
                fresh_command_ids: &[],
                prev_velocity: a_obs.velocity,
                order_continuing: true,
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        let (vel_b, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: b_obs.id,
                    owner: b_obs.owner,
                    push_priority: 10,
                    pos: b_obs.pos,
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(4, 1, 12, 1),
                gap: s(8, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                attack_walk: AttackWalkMode::None,
                neighbours: &[a_obs],
                attacking_at_start: &[],
                fresh_command_ids: &[],
                prev_velocity: b_obs.velocity,
                order_continuing: true,
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        // Eastbound A turns south (-y, CW); westbound B turns north (+y, CW): clean separation!
        assert!(
            vel_a.y < SimScalar::ZERO,
            "eastbound turns south: {vel_a:?}"
        );
        assert!(
            vel_b.y > SimScalar::ZERO,
            "westbound turns north: {vel_b:?}"
        );
        Ok(())
    }

    #[test]
    fn idle_ally_casts_zero_shadow_while_hold_position_blocks_even_heavy_mover(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(1, 2);
        let spd = s(1, 8);
        let idle_ally = SteeringObstacle {
            id: EntityId(2),
            pos: pt(11, 1, 12, 1),
            radius: r,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: true,
            settled_on: None,
            resting_on: None,
        };
        let (vel_into_idle, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: EntityId(1),
                    owner: PlayerId(0),
                    push_priority: 10,
                    pos: pt(10, 1, 12, 1),
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(16, 1, 12, 1),
                gap: s(6, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                attack_walk: AttackWalkMode::None,
                neighbours: &[idle_ally],
                attacking_at_start: &[],
                fresh_command_ids: &[],
                prev_velocity: SimVec2::ZERO,
                order_continuing: false,
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_eq!(vel_into_idle.y, SimScalar::ZERO);
        assert!(vel_into_idle.x > SimScalar::ZERO);

        // HoldPosition ally (`anchored: true` and not in `attacking_at_start`) deflects `prio: 20`!
        let hold_ally = SteeringObstacle {
            anchored: true,
            idle: false,
            ..idle_ally
        };
        let (vel_into_hold, pref) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: EntityId(1),
                    owner: PlayerId(0),
                    push_priority: 20,
                    pos: pt(10, 1, 12, 1),
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(16, 1, 12, 1),
                gap: s(6, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                attack_walk: AttackWalkMode::None,
                neighbours: &[hold_ally],
                attacking_at_start: &[],
                fresh_command_ids: &[],
                prev_velocity: SimVec2::ZERO,
                order_continuing: false,
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_ne!(vel_into_hold.y, SimScalar::ZERO);
        assert_ne!(pref, 0);
        Ok(())
    }

    #[test]
    fn attack_move_lone_idle_deflects_on_open_ground_and_suppresses_near_backstop_or_cluster(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(1, 2);
        let spd = s(1, 8);
        let idle_ally = SteeringObstacle {
            id: EntityId(2),
            pos: pt(115, 10, 12, 1),
            radius: r,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: true,
            settled_on: None,
            resting_on: None,
        };
        let base_input = HorizonInput {
            map: &map,
            policy: test_policy(r),
            body: ContactBody {
                id: EntityId(1),
                owner: PlayerId(0),
                push_priority: 10,
                pos: pt(10, 1, 12, 1),
                radius: r,
            },
            top_speed: spd,
            step_budget: spd,
            goal: pt(20, 1, 12, 1),
            gap: s(10, 1),
            ignored: None,
            ignore_far: false,
            melee_nudge: false,
            attack_walk: AttackWalkMode::Standard,
            neighbours: &[],
            attacking_at_start: &[],
            fresh_command_ids: &[],
            prev_velocity: SimVec2::ZERO,
            order_continuing: false,
            side_pref: 0,
        };

        // 1. Lone open-terrain idle ally on `AttackMove` deflects walker laterally (`vel.y != 0`).
        let single = [idle_ally];
        let (vel_open, _) = horizon_step(
            &HorizonInput {
                neighbours: &single,
                ..base_input
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_ne!(vel_open.y, SimScalar::ZERO);

        // 2. Enemy backstop within `HORIZON_IDLE_BACKSTOP_REACH` ahead suppresses shadow (`vel.y == 0`).
        let backstop_enemy = SteeringObstacle {
            id: EntityId(3),
            pos: pt(135, 10, 12, 1),
            owner: PlayerId(1),
            idle: false,
            ..idle_ally
        };
        let with_enemy = [idle_ally, backstop_enemy];
        let (vel_backstop, _) = horizon_step(
            &HorizonInput {
                neighbours: &with_enemy,
                ..base_input
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_eq!(vel_backstop.y, SimScalar::ZERO);

        // 3. Adjacent second idle ally (`cluster`) suppresses shadow (`vel.y == 0`).
        let second_idle = SteeringObstacle {
            id: EntityId(4),
            pos: pt(115, 10, 132, 10),
            ..idle_ally
        };
        let cluster = [idle_ally, second_idle];
        let (vel_cluster, _) = horizon_step(
            &HorizonInput {
                neighbours: &cluster,
                ..base_input
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_eq!(vel_cluster.y, SimScalar::ZERO);
        Ok(())
    }

    #[test]
    fn firing_line_turn_cap_waits_behind_wide_allied_rank_and_continuity_rejects_snapback(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(1, 2);
        let spd = s(1, 8);
        let engaged_ally = SteeringObstacle {
            id: EntityId(2),
            pos: pt(11, 1, 12, 1),
            radius: r,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: true,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let attacking = [(
            EntityId(2),
            AttackBand {
                target: EntityId(99),
                min: SimScalar::ZERO,
                max: s(6, 1),
            },
        )];
        let nbrs = [engaged_ally];
        let input = HorizonInput {
            map: &map,
            policy: test_policy(r),
            body: ContactBody {
                id: EntityId(1),
                owner: PlayerId(0),
                push_priority: 10,
                pos: pt(10, 1, 12, 1),
                radius: r,
            },
            top_speed: spd,
            step_budget: spd,
            goal: pt(20, 1, 12, 1),
            gap: s(10, 1),
            ignored: None,
            ignore_far: false,
            melee_nudge: false,
            attack_walk: AttackWalkMode::LineCap,
            neighbours: &nbrs,
            attacking_at_start: &attacking,
            fresh_command_ids: &[],
            prev_velocity: pt(1, 8, 0, 1),
            order_continuing: true,
            side_pref: 0,
        };
        let (vel_capped, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_eq!(vel_capped, SimVec2::ZERO);

        let free_arcs = FreeArcList::subtract_intervals(&[], &mut scratch.arc_scratch);
        let rejected = apply_heading_continuity(
            &input,
            &free_arcs,
            false,
            SimAngle::ZERO,
            Some(SimAngle::ZERO),
            SimAngle::DEG_180,
        );
        assert_eq!(rejected, None);

        let mut bumper_ivs = Vec::new();
        let chase_input = HorizonInput {
            ignored: Some(EntityId(99)),
            attack_walk: AttackWalkMode::None,
            ..input
        };
        emit_comoving_bumper(
            &chase_input,
            &SteeringObstacle {
                id: EntityId(5),
                pos: pt(106, 10, 12, 1),
                anchored: false,
                ..engaged_ally
            },
            s(2, 1),
            SimScalar::ONE,
            SimAngle::ZERO,
            &mut |_| true,
            &mut bumper_ivs,
        )?;
        assert_eq!(bumper_ivs.len(), 1);
        Ok(())
    }

    /// One step of a walker of radius 1/2 at (10, 12) bound east for (16, 12) on a continuing
    /// non-pursuit order, with achieved velocity `prev_velocity` last tick, touching a friend of
    /// the same radius and priority at (11, 12) that creeps toward it at 1/64 a tick: slower
    /// than [`HORIZON_MOVING_PEER_SPEED_FRAC`] of the walker's top speed 1/8, not idle and not
    /// anchored (the `corner` doorway lock of plan `2026-11-28-unified-crowd-horizon` §14.5).
    fn step_against_a_blocked_friend(prev_velocity: SimVec2) -> Result<SimVec2, MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(1, 2);
        let spd = s(1, 8);
        let friend = SteeringObstacle {
            id: EntityId(2),
            pos: pt(11, 1, 12, 1),
            radius: r,
            velocity: pt(-1, 64, 0, 1),
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let (velocity, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: EntityId(1),
                    owner: PlayerId(0),
                    push_priority: 10,
                    pos: pt(10, 1, 12, 1),
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(16, 1, 12, 1),
                gap: s(6, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                attack_walk: AttackWalkMode::None,
                neighbours: &[friend],
                attacking_at_start: &[],
                fresh_command_ids: &[],
                prev_velocity,
                order_continuing: true,
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        Ok(velocity)
    }

    /// `D-H7k` (B-272, §14.5): a walker that achieved nothing last tick and touches a stopped
    /// friend pressing back into it steers round that friend instead of into it. Before `D-H7k`
    /// a non-pursuit walker cast no shadow for a slow friend, so two blocked walkers each walked
    /// straight into the other: the head-on doorway lock of `corner` XD 7,013,232.
    #[test]
    fn a_blocked_walker_steers_round_a_stopped_friend_it_touches() -> Result<(), MovementMathError>
    {
        let velocity = step_against_a_blocked_friend(SimVec2::ZERO)?;
        assert_ne!(velocity.y, SimScalar::ZERO, "deflected: {velocity:?}");
        Ok(())
    }

    /// `D-H7k` (§14.10 test 5.5): a walker that flowed at full speed last tick still passes
    /// through the same slow friend on its line (moving friends push each other, D-β); the
    /// shadow is only for a walker that is itself blocked. The rejected prototype `dj`, which
    /// cast it for every walker, deflected free-flowing walkers (`cross` give-ups 22 → 29).
    #[test]
    fn a_free_flowing_walker_still_passes_through_a_moving_friend() -> Result<(), MovementMathError>
    {
        let velocity = step_against_a_blocked_friend(pt(1, 8, 0, 1))?;
        assert_eq!(velocity.y, SimScalar::ZERO, "on its line: {velocity:?}");
        assert!(velocity.x > SimScalar::ZERO, "walks on: {velocity:?}");
        Ok(())
    }
}
