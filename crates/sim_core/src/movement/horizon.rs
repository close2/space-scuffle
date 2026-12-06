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
    HORIZON_COMOVING_COS, HORIZON_FIRING_LINE_WAIT_SHELL, HORIZON_GAP_OVERSHOOT,
    HORIZON_HALF_PLANE_TURN, HORIZON_HEAVY_SHELL_FACTOR, HORIZON_IDLE_BACKSTOP_REACH,
    HORIZON_IDLE_CLEAR_MARGIN, HORIZON_IDLE_CLUSTER_GAP, HORIZON_IDLE_OCCLUDER_CONE,
    HORIZON_IDLE_PART_MAX_HALF, HORIZON_IDLE_PART_SHELL, HORIZON_MARCH_RECOVERY_MAX_DIFF,
    HORIZON_MARCH_RECOVERY_RATE, HORIZON_MAX_TURN, HORIZON_MOVING_PEER_SPEED_FRAC,
    HORIZON_ONCOMING_CONE, HORIZON_ONCOMING_COS, HORIZON_ONCOMING_DIST_FACTOR,
    HORIZON_REVERSE_SETTLE_ANGLE, HORIZON_RIGHT_HAND_BIAS, HORIZON_ROTARY_HALF_DEN,
    HORIZON_ROTARY_HALF_NUM, HORIZON_ROTARY_MAX_HALF, HORIZON_ROTARY_RADIUS_FACTOR,
    HORIZON_ROTARY_SHIFT_DEN, HORIZON_ROTARY_SHIFT_NUM, HORIZON_SAME_TARGET_NUDGE_FACTOR,
    HORIZON_SIDE_COMMITTED, HORIZON_SLOW_PEER_MAX_HALF, HORIZON_SLOW_PEER_RADIUS_FACTOR,
    HORIZON_SLOW_PEER_SHELL, HORIZON_TURN_DROP_DEN, HORIZON_TURN_DROP_NUM, HORIZON_TURN_MIN_SCALE,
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
    /// The hard-tagged subset of `intervals` (body shadows classed hard, then the wall shadows),
    /// gathered only for a walker under the half-plane limit's attribution test (`D-H7s`).
    pub hard_intervals: Vec<ArcInterval>,
}

/// Unengaged `AttackMove` / `AcquireMove` steering regime (`WP9`; plan
/// `2026-11-28-unified-crowd-horizon` Amendment 15, `D-H7s`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AttackWalkMode {
    /// Not an unengaged `AttackMove` / `AcquireMove` walk (`Move`, pursuit, etc.).
    #[default]
    None,
    /// Unengaged `AttackMove` walk converging onto a nearby engaged squadmate's focused target
    /// cluster (the assist goal, `WP9`): the turn limit stays [`HORIZON_MAX_TURN`].
    Standard,
    /// Unengaged `AttackMove` / `AcquireMove` walk under the forward half-plane (`D-H7s`): when
    /// allies cast shadows, the turn is limited to [`HORIZON_HALF_PLANE_TURN`] unless the hard
    /// shadows alone (walls, enemies, ground-holders, higher-priority anchored allies) close every
    /// bearing within it.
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

/// Which kinds of blocking shadow one scan cast (`D-H7s`): `allied`, the shadow of an allied
/// body that will move once its fight moves (an attacking or anchored friend of no higher push
/// priority that does not hold its ground); `hard`, a wall segment or a body that stays (an enemy,
/// a ground-holder, a higher-priority ally).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ShadowAttribution {
    allied: bool,
    hard: bool,
}

impl ShadowAttribution {
    fn record_allied(&mut self) {
        self.allied = true;
    }

    fn record_hard(&mut self) {
        self.hard = true;
    }
}

#[derive(Clone, Copy, Default)]
struct BodyScanModifiers {
    parting_throttle: bool,
    right_bias: i32,
    front_idle_ally: Option<(SimAngle, SimScalar)>,
    shadows: ShadowAttribution,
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

/// Casts angular shadow (or rotary counterflow / parting modifier) for one neighbour `other`, and
/// returns whether the shadow cast is hard ([`cast_unpushable_body_shadow`], `D-H7s`).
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
) -> Result<bool, MovementMathError> {
    let body = input.body;
    let origin = body.pos;
    let max_reach = lookahead.saturating_add(other.radius);
    if !within_distance(other.pos, origin, i128::from(max_reach.raw()) + 1) {
        return Ok(false);
    }
    let r_base = body.radius.saturating_add(other.radius);
    if input.ignored == Some(other.id) && input.ignore_far {
        return Ok(false);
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
        return Ok(false);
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
            cast_lone_idle_ally_shadow(input, pathfinder, other, geometry, admits, intervals)?;
            return Ok(false);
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
        cast_moving_ally_shadow(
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
        )?;
        return Ok(false);
    }

    if !admits(other) {
        return Ok(false);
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

/// Appends the horizon shadow cast by an admitted unpushable neighbour `other`, and returns whether
/// it is hard: cast by an enemy, a ground-holder or a higher-priority ally, rather than by an
/// allied attacker (`D-H7s`).
fn cast_unpushable_body_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    geometry: ShadowGeometry,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<bool, MovementMathError> {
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
        return Ok(false);
    }
    if input.ignored == Some(other.id) && d <= r_base.saturating_add(HORIZON_CLOSE_TARGET_SHELL) {
        return Ok(false);
    }
    let phi = angle_from(origin, other.pos);
    if let Some((idle_phi, idle_d)) = modifiers.front_idle_ally {
        if other.owner != body.owner
            && idle_phi.diff(phi).unsigned_abs() <= HORIZON_IDLE_OCCLUDER_CONE
            && d > idle_d.saturating_add(other.radius)
        {
            return Ok(false);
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
        modifiers.shadows.record_hard();
        return Ok(true);
    }
    modifiers.shadows.record_allied();
    if d <= r_base.saturating_add(HORIZON_FIRING_LINE_WAIT_SHELL)
        && checked_dot(checked_vec_sub(other.pos, origin)?, desired_dir)? > SimScalar::ZERO
    {
        modifiers.touching_allied_front_ahead = true;
    }
    Ok(false)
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

/// Emits a soft ring-wrapping shadow around slow pursuing peers.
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
    if input.ignored.is_some()
        && !input.ignore_far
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

/// Whether the hard shadows of this scan alone (the hard body shadows gathered in
/// `scratch.hard_intervals`, then the wall shadows, `scratch.intervals[wall_start..]`) leave a
/// bearing within [`HORIZON_HALF_PLANE_TURN`] of `desired`, with the clearance margin the step
/// itself keeps (`D-H7s`). When they do, terrain and bodies that stay do not require a turn away
/// from the goal and allies close the forward half-plane, so the limit applies; when they do not,
/// the way to the waypoint is round an obstacle that will still be there, and the wide turn
/// ([`HORIZON_MAX_TURN`]) is the legitimate wall-rounding turn.
// PERFORMANCE RATIONALE:
// Why: One more arc subtraction per limited step would cost every unengaged attack-mover.
// What: Called only when the walker is in scope and both an allied and a hard shadow are present;
//      the wall shadows are appended to the retained `hard_intervals`, never allocated afresh.
// Trade-off: One `FreeArcList::subtract_intervals` in those steps; no allocation in steady state.
fn hard_shadows_leave_a_line_bearing(
    scratch: &mut HorizonScratch,
    wall_start: usize,
    desired: SimAngle,
) -> bool {
    scratch
        .hard_intervals
        .extend_from_slice(&scratch.intervals[wall_start..]);
    FreeArcList::subtract_intervals(&scratch.hard_intervals, &mut scratch.arc_scratch)
        .closest_angle_with_margin(
            desired,
            HORIZON_CLEARANCE_MARGIN,
            HORIZON_HALF_PLANE_TURN,
            0,
            0,
            None,
        )
        .is_some()
}

/// Rule `D-B304` (plan `2026-11-28-unified-crowd-horizon` §26.4, B-304): whether a walker under
/// the half-plane limit of `D-H7s′` waits rather than take `chosen`, the admissible bearing
/// [`FreeArcList::closest_angle_with_margin`] chose for `desired`.
///
/// It waits when its side is committed (`|side_pref|` at least [`HORIZON_SIDE_COMMITTED`]),
/// `chosen` lies on the other side of `desired`, and the free arcs still hold a bearing on the
/// committed side within [`HORIZON_MAX_TURN`] with the same clearance margin: the committed edge
/// is open but beyond the half-plane, typically because the aim point moves with the walker. Taking
/// the other edge there swaps sides every few ticks behind a rank of friends (the showcase's
/// rocking attack-mover); waiting is the fallback `D-H7s` prescribes for a walker its allies box
/// in. A committed walker whose own edge is within the half-plane never reaches this test (the
/// search takes that edge), and one whose own side is shut within the wide turn turns to the
/// other side as before. The caller returns a zero step and leaves `side_pref` unchanged.
fn committed_side_waits(
    free_arcs: &FreeArcList,
    desired: SimAngle,
    chosen: SimAngle,
    side_pref: i16,
) -> bool {
    let side = i32::from(side_pref).signum();
    side_pref.unsigned_abs() >= HORIZON_SIDE_COMMITTED.unsigned_abs()
        && i32::from(desired.diff(chosen)).signum() == -side
        && free_arcs.holds_bearing_on_side(
            desired,
            HORIZON_CLEARANCE_MARGIN,
            HORIZON_MAX_TURN,
            side,
        )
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
    scratch.hard_intervals.clear();
    let line_cap = input.attack_walk.caps_line_turn();
    let mut modifiers = BodyScanModifiers {
        front_idle_ally: find_front_idle_ally(input, desired_angle)?,
        ..BodyScanModifiers::default()
    };
    for other in input.neighbours {
        if other.id != input.body.id {
            let start = scratch.intervals.len();
            let hard = cast_single_body_shadow(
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
            // PERFORMANCE RATIONALE:
            // Why: The attribution test (`D-H7s`) needs the hard shadows alone, but only for a
            //      walker under the half-plane limit; tagging every scan would copy enemy shadows
            //      for every unit of a 400-unit clash.
            // What: Copy a hard body's shadow into the retained `hard_intervals` only in scope.
            // Trade-off: One retained `Vec` of 4-byte intervals; bit-identical steps.
            if hard && line_cap {
                scratch
                    .hard_intervals
                    .extend_from_slice(&scratch.intervals[start..]);
            }
        }
    }
    let wall_start = scratch.intervals.len();
    maybe_cast_wall_shadows(input, pathfinder, desired_dir, wall_lookahead, scratch)?;
    if !scratch.wall_segments.is_empty() {
        modifiers.shadows.record_hard();
    }

    let free_arcs = FreeArcList::subtract_intervals(&scratch.intervals, &mut scratch.arc_scratch);
    let mut budget = input.step_budget.min(input.gap);
    if modifiers.parting_throttle {
        budget *= SimScalar::HALF;
    }
    let prev_heading = active_prev_heading(input)?;
    let firing_line_wrap = line_cap
        && modifiers.shadows.allied
        && (!modifiers.shadows.hard
            || hard_shadows_leave_a_line_bearing(scratch, wall_start, desired_angle));
    let max_turn = if firing_line_wrap {
        HORIZON_HALF_PLANE_TURN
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
        let waits =
            prev_heading.is_some() || (firing_line_wrap && modifiers.touching_allied_front_ahead);
        return boxed_step(input, budget, desired_dir, waits);
    };
    if firing_line_wrap
        && committed_side_waits(&free_arcs, desired_angle, raw_angle, input.side_pref)
    {
        return Ok((SimVec2::ZERO, input.side_pref));
    }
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

    Ok((
        turned_step(desired_angle, chosen_angle, budget, input.gap)?,
        next_pref,
    ))
}

/// The step of a walker whose horizon holds no admissible bearing: a zero step when it `waits`
/// (it had a heading, or the half-plane limit boxes it against a touching ally ahead), otherwise a
/// throttled push along `desired_dir` of at most [`HORIZON_BOXED_THROTTLE`] of its step budget.
/// The side preference decays either way.
fn boxed_step(
    input: &HorizonInput<'_>,
    budget: SimScalar,
    desired_dir: SimVec2,
    waits: bool,
) -> Result<(SimVec2, i16), MovementMathError> {
    let side = decay_side_pref(input.side_pref);
    if waits {
        return Ok((SimVec2::ZERO, side));
    }
    let damped = budget.min(input.step_budget * HORIZON_BOXED_THROTTLE);
    Ok((checked_vec_scale(desired_dir, damped)?, side))
}

/// The step along `chosen` (binary angle) of length `budget` (world units per tick) slowed by its
/// turn off `desired` (the linear turn drop, floored at [`HORIZON_TURN_MIN_SCALE`]) and capped at
/// `gap`, the distance left to the step goal.
fn turned_step(
    desired: SimAngle,
    chosen: SimAngle,
    budget: SimScalar,
    gap: SimScalar,
) -> Result<SimVec2, MovementMathError> {
    let turn_abs = i32::from(desired.diff(chosen).unsigned_abs());
    let turn_drop = SimScalar::from_i32(turn_abs) * HORIZON_TURN_DROP_NUM / HORIZON_TURN_DROP_DEN;
    let cos_scale = (SimScalar::ONE - turn_drop).max(HORIZON_TURN_MIN_SCALE);
    let final_speed = (budget * cos_scale).min(gap);
    checked_vec_scale(SimVec2::new(chosen.cos(), chosen.sin()), final_speed)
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
        // `D-H7s′` (Amendment 16 §20.7): one touching ally centred on the bearing leaves the
        // tangent beside it inside [`HORIZON_HALF_PLANE_TURN`], so the capped walker slides round
        // it rather than waiting (under `WP9`'s 60° cap and the reverted 16_906 it waited); it
        // still never turns back along the line.
        let (vel_capped, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_ne!(vel_capped, SimVec2::ZERO);
        assert!(turn_of(vel_capped, input.body.pos, input.goal) <= HORIZON_HALF_PLANE_TURN);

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

    /// A level-1 `size` × `size` map whose cells for which `wall` holds are cliffs, with the
    /// pathfinder's navigation mesh built (so `horizon_step` casts wall shadows).
    fn walled(
        size: u32,
        wall: impl Fn(u32, u32) -> bool,
    ) -> Result<(sim_map::GameMap, Pathfinder), MovementMathError> {
        let mut map = sim_map::GameMap::new(
            size,
            size,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        for y in 0..size {
            for x in 0..size {
                if wall(x, y) {
                    map.cell_mut(x, y)
                        .map_err(|_| MovementMathError::Unrepresentable)?
                        .flags = sim_map::CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        let mut pathfinder = Pathfinder::new(&map);
        pathfinder.recompute_clearance(&map);
        Ok((map, pathfinder))
    }

    /// An allied body of radius 3/8 at `pos`, anchored: it stands firing when it is in the
    /// attacking list [`firing`] builds, and holds its ground otherwise.
    fn friend(id: u32, pos: SimVec2) -> SteeringObstacle {
        friend_sized(id, pos, s(3, 8))
    }

    /// [`friend`] with collision radius `radius` (world units).
    fn friend_sized(id: u32, pos: SimVec2, radius: SimScalar) -> SteeringObstacle {
        SteeringObstacle {
            id: EntityId(id),
            pos,
            radius,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: true,
            idle: false,
            settled_on: None,
            resting_on: None,
        }
    }

    /// The attacking list of `friends`, sorted by id, each firing at entity 99 from up to 6 away.
    fn firing(friends: &[SteeringObstacle]) -> Vec<(EntityId, AttackBand)> {
        let mut list: Vec<_> = friends
            .iter()
            .map(|f| {
                (
                    f.id,
                    AttackBand {
                        target: EntityId(99),
                        min: SimScalar::ZERO,
                        max: s(6, 1),
                    },
                )
            })
            .collect();
        list.sort_by_key(|&(id, _)| id);
        list
    }

    /// A walker of radius 3/8 at `pos` for player 0 heading for `goal` under `attack_walk`, at a
    /// pulse bot's top speed (0.126 world units per tick), with no previous heading.
    fn walker<'a>(
        map: &'a sim_map::GameMap,
        pos: SimVec2,
        goal: SimVec2,
        attack_walk: AttackWalkMode,
        neighbours: &'a [SteeringObstacle],
        attacking: &'a [(EntityId, AttackBand)],
    ) -> Result<HorizonInput<'a>, MovementMathError> {
        walker_sized(map, pos, goal, attack_walk, neighbours, attacking, s(3, 8))
    }

    /// [`walker`] with collision radius `r` (world units).
    fn walker_sized<'a>(
        map: &'a sim_map::GameMap,
        pos: SimVec2,
        goal: SimVec2,
        attack_walk: AttackWalkMode,
        neighbours: &'a [SteeringObstacle],
        attacking: &'a [(EntityId, AttackBand)],
        r: SimScalar,
    ) -> Result<HorizonInput<'a>, MovementMathError> {
        let spd = s(126, 1000);
        Ok(HorizonInput {
            map,
            policy: test_policy(r),
            body: ContactBody {
                id: EntityId(1),
                owner: PlayerId(0),
                push_priority: 10,
                pos,
                radius: r,
            },
            top_speed: spd,
            step_budget: spd,
            goal,
            gap: distance(goal, pos)?,
            ignored: None,
            ignore_far: false,
            melee_nudge: false,
            attack_walk,
            neighbours,
            attacking_at_start: attacking,
            fresh_command_ids: &[],
            prev_velocity: SimVec2::ZERO,
            order_continuing: false,
            side_pref: 0,
        })
    }

    /// The turn of `step` off the bearing from `from` to `goal`, binary angle units (0 for a zero
    /// step).
    fn turn_of(step: SimVec2, from: SimVec2, goal: SimVec2) -> u16 {
        if step == SimVec2::ZERO {
            return 0;
        }
        angle_from(from, goal)
            .diff(angle_from(SimVec2::ZERO, step))
            .unsigned_abs()
    }

    /// The 60° limit `HORIZON_FIRING_LINE_MAX_TURN` that `D-H7s` replaced (`~60°`, binary angle
    /// units), kept here only to state what the tests show it forbade.
    const REMOVED_SIXTY_DEGREE_CAP: u16 = 10_923;

    /// Plan Amendment 15 test 1 (§18.5 test 4; red before `D-H7s`): a wall face parallel to the
    /// desired bearing within the wall lookahead marks a hard shadow, yet the hard shadows alone
    /// leave the bearing free; allied attackers across it and one beside the walker on the open
    /// side close the forward half-plane: the rear walker turns at most
    /// [`HORIZON_HALF_PLANE_TURN`] off its bearing or waits, and never backs off along the wall
    /// (B-292, the showcase's #7, #8), as the uncapped limit does here (a step about 154° off).
    #[test]
    fn a_rear_attack_mover_beside_a_wall_does_not_back_off_from_its_firing_line(
    ) -> Result<(), MovementMathError> {
        let (map, mut pathfinder) = walled(24, |x, _| x >= 11)?;
        let mut scratch = HorizonScratch::default();
        let (from, goal, line) = beside_a_wall_scene();
        let attacking = firing(&line);
        let input = walker(&map, from, goal, AttackWalkMode::LineCap, &line, &attacking)?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert!(
            !scratch.wall_segments.is_empty(),
            "premise: the wall is within the lookahead"
        );
        assert!(
            turn_of(step, from, goal) <= HORIZON_HALF_PLANE_TURN,
            "the rear walker backs off: {step:?}"
        );
        Ok(())
    }

    /// Test 1's scene: a walker of radius 3/8 at (9.5, 8) bound north for (9.5, 20) beside a wall
    /// face at x = 11, three allies of radius 3/8 across its bearing 0.85 ahead (§18.5 test 4's
    /// line) and a fourth 0.8 beside it on the open side, at (8.7, 8). With the line alone the
    /// uncapped step turns about 86° and stays within the half-plane, so the fourth ally makes
    /// the scene the showcase's boxed rear walker.
    fn beside_a_wall_scene() -> (SimVec2, SimVec2, [SteeringObstacle; 4]) {
        (
            pt(19, 2, 8, 1),
            pt(19, 2, 20, 1),
            [
                friend(2, pt(35, 4, 177, 20)),
                friend(3, pt(19, 2, 177, 20)),
                friend(4, pt(41, 4, 177, 20)),
                friend(5, pt(87, 10, 8, 1)),
            ],
        )
    }

    /// Plan Amendment 15 test 2 (§18.5 test 5; red before `D-H7p`/`D-H7s` by construction): an
    /// unengaged attack-move on a route of three legs (no wall nearby, no assist goal) walks under
    /// the half-plane limit; before, `MotionDraft::walk` gave it the limit only on the last leg in
    /// open terrain. The helper `MotionDraft::walk` calls is read, as in Amendment 14.
    #[test]
    fn a_rear_attack_mover_on_a_multi_leg_route_is_capped() {
        assert_eq!(
            super::super::locomotion::attack_walk_mode(true, false),
            AttackWalkMode::LineCap
        );
        assert_eq!(
            super::super::locomotion::attack_walk_mode(true, true),
            AttackWalkMode::Standard,
            "converging on an engaged squadmate's fight keeps the assist's own gates"
        );
        assert_eq!(
            super::super::locomotion::attack_walk_mode(false, false),
            AttackWalkMode::None
        );
    }

    /// Plan Amendment 15 test 3 (red under the 60° limit, green under `D-H7s`): battle 41's rear
    /// Hydralisk analogue #1 in isolation (§19.2, seed 4): a walker of radius 5/8 at
    /// (42.21, 44.09) bound for the cliff's foot (46, 45), 1.24 behind its front partner #2 of the
    /// same radius at (43.45, 44.03), which stands firing; nothing else. The partner's shadow is
    /// the full ±90° of a touching body; the walker steps round it on the tangent side more than
    /// 60° and at most [`HORIZON_HALF_PLANE_TURN`] off its bearing, where the 60° limit made it
    /// wait.
    #[test]
    fn a_rear_attack_mover_touching_its_front_partner_slides_round_it(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            64,
            64,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let radius = s(5, 8);
        let from = pt(4221, 100, 4409, 100);
        let goal = pt(46, 1, 45, 1);
        let partner = [friend_sized(2, pt(4345, 100, 4403, 100), radius)];
        assert!(
            distance(partner[0].pos, from)? < radius * 2,
            "premise: the partner touches the walker"
        );
        let attacking = firing(&partner);
        let input = walker_sized(
            &map,
            from,
            goal,
            AttackWalkMode::LineCap,
            &partner,
            &attacking,
            radius,
        )?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_ne!(step, SimVec2::ZERO, "the walker slides round its partner");
        let turn = turn_of(step, from, goal);
        assert!(
            turn > REMOVED_SIXTY_DEGREE_CAP && turn <= HORIZON_HALF_PLANE_TURN,
            "the slide is the tangent, beyond 60° and within the half-plane: turn {turn}, {step:?}"
        );
        Ok(())
    }

    /// Plan Amendment 16 §20.7 (`D-H7s′`; red with the reverted `16_906`, green with `16_907`):
    /// test 3's walker with its touching partner (distance 1.24, radius sum 1.25) centred exactly
    /// on its bearing, the commonest offset (a rear unit straight behind its front partner in a
    /// column); the step is non-zero and turns at most [`HORIZON_HALF_PLANE_TURN`].
    #[test]
    fn a_rear_attack_mover_touching_a_partner_exactly_on_its_bearing_slides_round_it(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            64,
            64,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let radius = s(5, 8);
        let from = pt(20, 1, 32, 1);
        let goal = pt(30, 1, 32, 1);
        let partner = [friend_sized(2, pt(2124, 100, 32, 1), radius)];
        let attacking = firing(&partner);
        let input = walker_sized(
            &map,
            from,
            goal,
            AttackWalkMode::LineCap,
            &partner,
            &attacking,
            radius,
        )?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_ne!(step, SimVec2::ZERO, "the walker slides round its partner");
        let turn = turn_of(step, from, goal);
        assert!(
            turn <= HORIZON_HALF_PLANE_TURN,
            "the slide stays within the half-plane: turn {turn}, {step:?}"
        );
        Ok(())
    }

    /// Plan Amendment 15 test 4 (`D-H7s`): three allied attackers 0.8 ahead and one 1.0 to each
    /// side close every bearing within the half-plane, leaving free only bearings about 140° off
    /// (which the uncapped limit would take); the walker, touching its front, waits: the step is
    /// zero. Its order is the movement system's, which a zero step leaves as it is.
    #[test]
    fn a_pocket_of_allies_closing_the_half_plane_makes_the_walker_wait(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let from = pt(8, 1, 8, 1);
        let goal = pt(8, 1, 20, 1);
        let pocket = [
            friend(2, pt(73, 10, 88, 10)),
            friend(3, pt(8, 1, 88, 10)),
            friend(4, pt(87, 10, 88, 10)),
            friend(5, pt(7, 1, 8, 1)),
            friend(6, pt(9, 1, 8, 1)),
        ];
        let attacking = firing(&pocket);
        let uncapped = walker(
            &map,
            from,
            goal,
            AttackWalkMode::Standard,
            &pocket,
            &attacking,
        )?;
        let (wide, _) = horizon_step(&uncapped, &mut pathfinder, &mut scratch, |_| true)?;
        assert!(
            turn_of(wide, from, goal) > HORIZON_HALF_PLANE_TURN,
            "premise: only bearings beyond the half-plane are free: {wide:?}"
        );
        let input = walker(
            &map,
            from,
            goal,
            AttackWalkMode::LineCap,
            &pocket,
            &attacking,
        )?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_eq!(
            step,
            SimVec2::ZERO,
            "the boxed walker waits behind its allies"
        );
        Ok(())
    }

    /// Plan Amendment 15 test 5 (§18.5 test 6 with the new limit; green before and after): walls
    /// north, east and north-west of the walker close its forward half-plane by themselves, so it
    /// keeps the wide turn ([`HORIZON_MAX_TURN`]) beyond [`HORIZON_HALF_PLANE_TURN`] and steps out
    /// round them, an ally elsewhere notwithstanding; the ~180° dead end of a corridor is still
    /// rejected.
    #[test]
    fn a_wall_that_closes_the_half_plane_keeps_the_wide_turn() -> Result<(), MovementMathError> {
        let (map, mut pathfinder) = walled(24, |x, y| y >= 11 || x >= 11 || (x <= 8 && y >= 10))?;
        let mut scratch = HorizonScratch::default();
        let from = pt(10, 1, 104, 10);
        let goal = pt(10, 1, 20, 1);
        let side = [friend(2, pt(75, 10, 79, 10))];
        let attacking = firing(&side);
        let input = walker(&map, from, goal, AttackWalkMode::LineCap, &side, &attacking)?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert!(
            turn_of(step, from, goal) > HORIZON_HALF_PLANE_TURN,
            "the wall-rounding turn is kept: {step:?}"
        );
        assert!(step.y < SimScalar::ZERO, "out of the pocket: {step:?}");

        let (pocket, mut pocket_paths) = walled(24, |x, y| x <= 8 || x >= 10 || y >= 11)?;
        let from = pt(19, 2, 19, 2);
        let goal = pt(19, 2, 20, 1);
        let input = walker(&pocket, from, goal, AttackWalkMode::LineCap, &[], &[])?;
        let (step, _) = horizon_step(&input, &mut pocket_paths, &mut scratch, |_| true)?;
        assert!(
            step.y >= SimScalar::ZERO,
            "no pure-backward step out of the dead end: {step:?}"
        );
        Ok(())
    }

    /// Plan Amendment 15 item 6 (§18.5 test 7, unchanged; green before and after): a line of
    /// allies holding their ground casts hard shadows only, so the walker keeps the wide wrap
    /// round it.
    #[test]
    fn a_hold_position_line_keeps_the_wide_wrap() -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let from = pt(10, 1, 8, 1);
        let goal = pt(10, 1, 20, 1);
        let holders = [
            friend(2, pt(37, 4, 177, 20)),
            friend(3, pt(10, 1, 177, 20)),
            friend(4, pt(43, 4, 177, 20)),
        ];
        let input = walker(&map, from, goal, AttackWalkMode::LineCap, &holders, &[])?;
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_ne!(step, SimVec2::ZERO, "the walker wraps round the holders");
        assert!(
            turn_of(step, from, goal) > REMOVED_SIXTY_DEGREE_CAP,
            "the wide wrap round a Hold Position line is kept: {step:?}"
        );
        Ok(())
    }

    /// Plan Amendment 15 test 7 (green before and after): test 1's scene walked as a chase (the
    /// target set as `ignored`, no attack walk) is not limited by `D-H7s`: the pursuit may turn
    /// beyond [`HORIZON_HALF_PLANE_TURN`], as it does there (its own detours are B-294's).
    #[test]
    fn a_pursuer_is_not_capped() -> Result<(), MovementMathError> {
        let (map, mut pathfinder) = walled(24, |x, _| x >= 11)?;
        let mut scratch = HorizonScratch::default();
        let (from, goal, line) = beside_a_wall_scene();
        let attacking = firing(&line);
        let mut input = walker(&map, from, goal, AttackWalkMode::None, &line, &attacking)?;
        input.ignored = Some(EntityId(99));
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert!(
            turn_of(step, from, goal) > HORIZON_HALF_PLANE_TURN,
            "the pursuit keeps the uncapped limit: {step:?}"
        );
        Ok(())
    }

    /// Plan Amendment 22 §26.2's boxed rear walker (the showcase's P0 #8 at tick 1,102 of
    /// `d4eafcc4`, §26.7): a walker of radius 3/8 at (47.209, 52.451) whose step goal is `goal`,
    /// beside three allies of radius 3/8 firing at a structure from (48.324, 51.895),
    /// (47.967, 52.598) and (47.693, 53.423), on open ground. With the step goal (48.082, 52.710),
    /// the point `aim_past_parked_body` sets round the first ally (a bearing of about 16.5°), the
    /// allies' shadows leave free only the arc of about [108°, 293°): its counter-clockwise edge
    /// lies beyond [`HORIZON_HALF_PLANE_TURN`] of the bearing and its clockwise edge within it.
    fn boxed_rear_walker(
        map: &sim_map::GameMap,
        goal: SimVec2,
        side_pref: i16,
        neighbours: &[SteeringObstacle],
        attacking: &[(EntityId, AttackBand)],
        mode: AttackWalkMode,
    ) -> Result<(SimVec2, i16), MovementMathError> {
        let from = boxed_rear_walker_from();
        let mut pathfinder = Pathfinder::new(map);
        pathfinder.recompute_clearance(map);
        let mut scratch = HorizonScratch::default();
        let mut input = walker(map, from, goal, mode, neighbours, attacking)?;
        input.side_pref = side_pref;
        horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)
    }

    /// The boxed rear walker's position, (47.209, 52.451) (world units).
    fn boxed_rear_walker_from() -> SimVec2 {
        pt(47_209, 1_000, 52_451, 1_000)
    }

    /// The step goal at a bearing of about 16.5° from the boxed rear walker, (48.082, 52.710).
    fn boxed_rear_walker_goal() -> SimVec2 {
        pt(48_082, 1_000, 52_710, 1_000)
    }

    /// The three allies firing beside the boxed rear walker (radius 3/8, world units).
    fn boxed_rear_walker_allies() -> [SteeringObstacle; 3] {
        [
            friend(4, pt(48_324, 1_000, 51_895, 1_000)),
            friend(9, pt(47_967, 1_000, 52_598, 1_000)),
            friend(6, pt(47_693, 1_000, 53_423, 1_000)),
        ]
    }

    /// An open level-1 64 × 64 map for the boxed rear walker.
    fn open_map() -> Result<sim_map::GameMap, MovementMathError> {
        sim_map::GameMap::new(
            64,
            64,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)
    }

    /// The signed turn of `step` off the bearing from the boxed rear walker to `goal` (binary angle
    /// units, positive counter-clockwise; 0 for a zero step).
    fn signed_turn(step: SimVec2, goal: SimVec2) -> i16 {
        if step == SimVec2::ZERO {
            return 0;
        }
        angle_from(boxed_rear_walker_from(), goal).diff(angle_from(SimVec2::ZERO, step))
    }

    /// The committed side preference of §26.7 test 1, `+986` (counter-clockwise), the value the
    /// showcase's #8 carried into the edge swap.
    const COMMITTED_CCW: i16 = 986;

    /// Plan Amendment 22 §26.7 test 1 (`D-B304`; red before it): the boxed rear walker, committed
    /// counter-clockwise (`side_pref` +986), whose committed edge lies beyond the half-plane while
    /// the free arcs hold it within [`HORIZON_MAX_TURN`]: it waits (a zero step) and keeps its
    /// side preference, where before it stepped clockwise and its preference fell to −19 (the
    /// edge swap of B-304).
    #[test]
    fn a_committed_boxed_walker_waits_and_keeps_its_side() -> Result<(), MovementMathError> {
        let map = open_map()?;
        let allies = boxed_rear_walker_allies();
        let attacking = firing(&allies);
        let goal = boxed_rear_walker_goal();
        let (step, side) = boxed_rear_walker(
            &map,
            goal,
            COMMITTED_CCW,
            &allies,
            &attacking,
            AttackWalkMode::LineCap,
        )?;
        assert_eq!(step, SimVec2::ZERO, "the committed walker waits");
        assert_eq!(side, COMMITTED_CCW, "its side preference is kept");
        Ok(())
    }

    /// Plan Amendment 22 §26.7 test 2 (guard, green before and after `D-B304`): test 1's walker
    /// with no side preference takes the nearer admissible edge, clockwise and within the
    /// half-plane.
    #[test]
    fn an_uncommitted_boxed_walker_takes_the_nearer_edge() -> Result<(), MovementMathError> {
        let map = open_map()?;
        let allies = boxed_rear_walker_allies();
        let attacking = firing(&allies);
        let goal = boxed_rear_walker_goal();
        let (step, side) =
            boxed_rear_walker(&map, goal, 0, &allies, &attacking, AttackWalkMode::LineCap)?;
        let turn = signed_turn(step, goal);
        assert!(
            turn < 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a clockwise step within the half-plane: turn {turn}, {step:?}"
        );
        assert!(side < 0, "the preference turns clockwise: {side}");
        Ok(())
    }

    /// Plan Amendment 22 §26.7 test 3 (guard, green before and after `D-B304`): test 1's committed
    /// walker with its step goal at a bearing of about 31°, so the committed edge lies within the
    /// half-plane: it steps counter-clockwise along it.
    #[test]
    fn a_committed_walker_whose_edge_is_within_the_cap_slides_along_it(
    ) -> Result<(), MovementMathError> {
        let map = open_map()?;
        let allies = boxed_rear_walker_allies();
        let attacking = firing(&allies);
        let goal = pt(47_980, 1_000, 52_915, 1_000);
        let (step, side) = boxed_rear_walker(
            &map,
            goal,
            COMMITTED_CCW,
            &allies,
            &attacking,
            AttackWalkMode::LineCap,
        )?;
        let turn = signed_turn(step, goal);
        assert!(
            turn > 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a counter-clockwise step within the half-plane: turn {turn}, {step:?}"
        );
        assert!(side > 0, "the preference stays counter-clockwise: {side}");
        Ok(())
    }

    /// Plan Amendment 22 §26.7 test 4 (guard, green before and after `D-B304`): test 1's
    /// committed walker with cliffs west and north-west of it (faces at x = 46 and, north of
    /// y = 53, at x = 47) closing every counter-clockwise bearing: the free arc is about
    /// [228°, 293°), so its committed side is shut within [`HORIZON_MAX_TURN`], while the hard
    /// shadows alone leave its bearing free and the half-plane limit applies. It turns to the
    /// other side, clockwise and within the half-plane.
    #[test]
    fn a_committed_walker_whose_side_a_wall_shuts_turns_to_the_other(
    ) -> Result<(), MovementMathError> {
        let (map, _) = walled(64, |x, y| x <= 45 || (x <= 46 && y >= 53))?;
        let allies = boxed_rear_walker_allies();
        let attacking = firing(&allies);
        let goal = boxed_rear_walker_goal();
        let (step, side) = boxed_rear_walker(
            &map,
            goal,
            COMMITTED_CCW,
            &allies,
            &attacking,
            AttackWalkMode::LineCap,
        )?;
        let turn = signed_turn(step, goal);
        assert!(
            turn < 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a clockwise step within the half-plane: turn {turn}, {step:?}"
        );
        assert!(
            side < COMMITTED_CCW,
            "the preference moves clockwise: {side}"
        );
        Ok(())
    }

    /// Plan Amendment 22 §26.7 test 5 (guard, green before and after `D-B304`): test 1's committed
    /// walker beside the same three allies holding their ground (hard shadows only, no allied
    /// shadow) is outside the half-plane limit: [`HORIZON_MAX_TURN`] applies and it wraps round
    /// them counter-clockwise beyond [`HORIZON_HALF_PLANE_TURN`].
    #[test]
    fn a_committed_walker_beside_holders_keeps_the_wide_turn() -> Result<(), MovementMathError> {
        let map = open_map()?;
        let allies = boxed_rear_walker_allies();
        let goal = boxed_rear_walker_goal();
        let (step, side) = boxed_rear_walker(
            &map,
            goal,
            COMMITTED_CCW,
            &allies,
            &[],
            AttackWalkMode::LineCap,
        )?;
        let turn = signed_turn(step, goal);
        assert!(
            turn > 0 && turn.unsigned_abs() > HORIZON_HALF_PLANE_TURN,
            "a counter-clockwise wrap beyond the half-plane: turn {turn}, {step:?}"
        );
        assert!(side > 0, "the preference stays counter-clockwise: {side}");
        Ok(())
    }

    /// Plan Amendment 15 item 6 (§18.5 test 8, unchanged; green before and after): an attack-mover
    /// limited behind a line of five allies firing (each at an unarmed enemy holding its ground,
    /// spread wider than a focused cluster so that no assist goal is taken) waits queued, not stalled:
    /// over 200 ticks no `NoProgress` outcome is reported and its attack-move is kept. The walker
    /// stands beyond its scan range of the enemies, so it acquires none.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one world scene built from the shipped catalog, then 200 ticks"
    )]
    fn a_capped_attack_mover_waiting_behind_an_attacker_is_queued_not_stalled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::movement::RouteOutcomeKind;
        use sim_types::{MoverType, PlayerCommand, Tick, TickBundle, UnitOrder};
        let map = sim_map::GameMap::new(
            48,
            48,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 21);
        let gap = s(4, 5);
        // The shooters: a ranged ground archetype that, standing `gap` behind a friend at its
        // weapon's reach, is beyond its scan range of the enemy.
        let (kind, range, radius) = world
            .catalog
            .archetypes()
            .filter(|a| a.mover_type == MoverType::Ground && a.max_speed > SimScalar::ZERO)
            .filter(|a| a.capabilities.harvester.is_none())
            .filter_map(|a| {
                let w = a.weapon_against(MoverType::Ground, None)?;
                (w.min_range == SimScalar::ZERO && w.max_range + gap > a.scan_range + s(1, 5))
                    .then_some((a.unit_type_id, w.max_range, a.collision_radius))
            })
            .min_by_key(|&(id, _, _)| id)
            .ok_or("a ranged ground archetype whose reach plus 0.8 passes its scan range")?;
        let flags = world
            .catalog
            .get(kind)?
            .weapon_against(MoverType::Ground, None)
            .map(|w| w.target_flags)
            .ok_or("the shooter's ground weapon")?;
        // The targets: the unarmed mobile ground archetype with the most health and shields.
        let (target, target_radius) = world
            .catalog
            .archetypes()
            .filter(|a| a.mover_type == MoverType::Ground && a.max_speed > SimScalar::ZERO)
            .filter(|a| a.ground_weapon.is_none() && a.air_weapon.is_none() && a.weapon.is_none())
            .filter(|a| a.capabilities.harvester.is_none() && flags.intersects(a.attributes))
            .max_by_key(|a| (a.max_hp + a.max_shields, std::cmp::Reverse(a.unit_type_id)))
            .map(|a| (a.unit_type_id, a.collision_radius))
            .ok_or("an unarmed mobile ground archetype the shooters can strike")?;
        let reach = range + radius + target_radius - s(1, 20);
        let (wx, y) = (s(12, 1), s(24, 1));
        let front = wx + gap + s(1, 20);
        let walker = world.spawn_unit(kind, PlayerId(0), SimVec2::new(wx, y))?;
        let mut commands = vec![PlayerCommand {
            player_id: PlayerId(0),
            entities: vec![walker],
            order: UnitOrder::AttackMove {
                target: SimVec2::from_i32(44, 24),
            },
            queue: false,
        }];
        let mut line = Vec::new();
        for k in -2_i32..=2 {
            let ally_at = SimVec2::new(front, y + (radius * 2 + s(1, 20)) * SimScalar::from_i32(k));
            let enemy_at = SimVec2::new(front + reach, y + SimScalar::from_i32(k));
            let ally = world.spawn_unit(kind, PlayerId(0), ally_at)?;
            let enemy = world.spawn_unit(target, PlayerId(1), enemy_at)?;
            line.push(ally);
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![ally],
                order: UnitOrder::attack(enemy),
                queue: false,
            });
            commands.push(PlayerCommand {
                player_id: PlayerId(1),
                entities: vec![enemy],
                order: UnitOrder::HoldPosition,
                queue: false,
            });
        }
        let mut stalled = false;
        for t in 0..200_u32 {
            world.step(&TickBundle {
                tick: Tick(t),
                commands: if t == 0 {
                    std::mem::take(&mut commands)
                } else {
                    Vec::new()
                },
                state_checksum: None,
            });
            stalled |= world
                .route_outcomes()
                .iter()
                .any(|o| o.entity == walker && o.kind == RouteOutcomeKind::NoProgress);
        }
        let unit = world.entities.get(&walker).ok_or("walker")?;
        assert!(!stalled, "the waiting walker is queued, not stalled");
        assert!(
            unit.order_queue
                .iter()
                .any(|o| matches!(o, UnitOrder::AttackMove { .. })),
            "the attack-move is kept: {:?}",
            unit.order_queue
        );
        assert!(
            line.iter()
                .all(|id| world.entities.get(id).is_some_and(|a| matches!(
                    a.order_queue.front(),
                    Some(UnitOrder::AttackTarget { .. })
                ))),
            "premise: the line still fires after 200 ticks"
        );
        assert!(
            unit.position.x < front,
            "premise: the walker waited behind the line: {:?}",
            unit.position
        );
        Ok(())
    }
}
