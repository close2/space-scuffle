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

use super::concave::{decay_side_pref, ArcChoice, ArcEnd, ArcInterval, FreeArcList};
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
    HORIZON_SIDE_MAX, HORIZON_SLOW_PEER_MAX_HALF, HORIZON_SLOW_PEER_RADIUS_FACTOR,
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
    /// For each body shadow `intervals[k]` (`k` below the wall shadows' start), the index into
    /// `HorizonInput::neighbours` of the body that cast it; gathered only for a walker the line
    /// cap may limit, so `D-B304′` finds the body whose shadow set a free arc's end. Wall shadows
    /// are untagged (they follow every body shadow).
    pub interval_sources: Vec<usize>,
    /// Blocking wall segments near the edge body `D-B304′` tests for a shut passage.
    pub passage_segments: Vec<WallSegment>,
    /// The index into `HorizonInput::neighbours` of each body that cast a body shadow in this
    /// scan, in scan order: the candidates of `D-H23` ([`single_file_waist_step`]).
    pub shadow_casters: Vec<usize>,
}

impl HorizonScratch {
    /// Clears the per-step buffers (capacity kept); `passage_segments` is cleared by each query.
    fn clear(&mut self) {
        self.intervals.clear();
        self.wall_segments.clear();
        self.hard_intervals.clear();
        self.interval_sources.clear();
        self.shadow_casters.clear();
    }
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
    if pathfinder.navmesh().is_none()
        || pathfinder.is_clear_within_in(input.policy.step_class, input.map, origin, max_reach)
    {
        return Ok(());
    }
    let req = contact_request(input.policy.step_class, origin, max_reach);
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
        && !pathfinder.is_clear_within_in(
            input.policy.step_class,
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

/// Casts every neighbour's body shadow onto `scratch.intervals` ([`cast_single_body_shadow`])
/// and returns the scan's modifiers. It lists each neighbour that cast a shadow in
/// `scratch.shadow_casters` (`D-H23`'s candidates). For a walker the line cap may limit
/// (`D-H7s`), it also gathers the hard shadows into `scratch.hard_intervals` and tags each body
/// shadow with its neighbour index in `scratch.interval_sources` (`D-B304′`).
fn cast_body_shadows(
    input: &HorizonInput<'_>,
    pathfinder: &Pathfinder,
    scratch: &mut HorizonScratch,
    body_lookahead: SimScalar,
    desired_dir: SimVec2,
    desired_angle: SimAngle,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
) -> Result<BodyScanModifiers, MovementMathError> {
    let line_cap = input.attack_walk.caps_line_turn();
    let mut modifiers = BodyScanModifiers {
        front_idle_ally: find_front_idle_ally(input, desired_angle)?,
        ..BodyScanModifiers::default()
    };
    for (index, other) in input.neighbours.iter().enumerate() {
        if other.id != input.body.id {
            let start = scratch.intervals.len();
            let hard = cast_single_body_shadow(
                input,
                pathfinder,
                other,
                body_lookahead,
                desired_dir,
                desired_angle,
                admits,
                &mut modifiers,
                &mut scratch.intervals,
            )?;
            if scratch.intervals.len() > start {
                scratch.shadow_casters.push(index);
            }
            // PERFORMANCE RATIONALE:
            // Why: The attribution test (`D-H7s`) needs the hard shadows alone, but only for a
            //      walker under the half-plane limit; tagging every scan would copy enemy shadows
            //      for every unit of a 400-unit clash.
            // What: Copy a hard body's shadow into the retained `hard_intervals`, and tag each
            //       body shadow with its neighbour index (`D-B304′`), only in scope.
            // Trade-off: Two retained `Vec`s (4-byte intervals, word-sized tags); bit-identical
            //       steps.
            if line_cap {
                if hard {
                    scratch
                        .hard_intervals
                        .extend_from_slice(&scratch.intervals[start..]);
                }
                scratch
                    .interval_sources
                    .resize(scratch.intervals.len(), index);
            }
        }
    }
    Ok(modifiers)
}

/// The walker's wall and body lookaheads (world units): the wall horizon is the larger of
/// [`HORIZON_WALL_SPEED_TICKS`] ticks at top speed, [`HORIZON_WALL_RADIUS_FACTOR`] radii and
/// [`HORIZON_WALL_MIN_LOOKAHEAD`]; the body horizon at least [`HORIZON_BODY_MIN_LOOKAHEAD`]; both
/// capped at the gap to the step goal plus [`HORIZON_GAP_OVERSHOOT`].
fn lookaheads(input: &HorizonInput<'_>) -> (SimScalar, SimScalar) {
    let wall_horizon = (input.top_speed * HORIZON_WALL_SPEED_TICKS)
        .max(input.policy.radius * HORIZON_WALL_RADIUS_FACTOR)
        .max(HORIZON_WALL_MIN_LOOKAHEAD);
    let body_horizon = wall_horizon.max(HORIZON_BODY_MIN_LOOKAHEAD);
    let gap_cap = input.gap.saturating_add(HORIZON_GAP_OVERSHOOT);
    (wall_horizon.min(gap_cap), body_horizon.min(gap_cap))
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
    let (wall_lookahead, body_lookahead) = lookaheads(input);
    scratch.clear();
    let line_cap = input.attack_walk.caps_line_turn();
    let mut modifiers = cast_body_shadows(
        input,
        pathfinder,
        scratch,
        body_lookahead,
        desired_dir,
        desired_angle,
        &mut admits,
    )?;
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
    let heading = HeadingContext {
        free_arcs: &free_arcs,
        desired: desired_angle,
        prev_heading,
    };
    let firing_line_wrap = line_cap
        && modifiers.shadows.allied
        && (!modifiers.shadows.hard
            || hard_shadows_leave_a_line_bearing(scratch, wall_start, desired_angle));
    let max_turn = if firing_line_wrap {
        HORIZON_HALF_PLANE_TURN
    } else {
        HORIZON_MAX_TURN
    };
    let Some(choice) = free_arcs.closest_choice(
        desired_angle,
        HORIZON_CLEARANCE_MARGIN,
        max_turn,
        input.side_pref,
        modifiers.right_bias,
        prev_heading,
    ) else {
        let waits =
            prev_heading.is_some() || (firing_line_wrap && modifiers.touching_allied_front_ahead);
        if let Some(out) =
            single_file_waist_step(input, pathfinder, scratch, &mut admits, &heading, budget)?
        {
            return Ok(out);
        }
        return boxed_step(input, budget, desired_dir, waits);
    };
    let verdict = if firing_line_wrap {
        shut_passage_verdict(
            input,
            pathfinder,
            scratch,
            &free_arcs,
            desired_angle,
            choice,
        )?
    } else {
        PassageVerdict::Keep
    };
    let (raw_angle, next_pref) = match verdict {
        PassageVerdict::Keep => (choice.angle, choice.side_pref),
        PassageVerdict::OtherSide(angle, side_pref) => (angle, side_pref),
        PassageVerdict::Wait => return Ok((SimVec2::ZERO, input.side_pref)),
    };
    if desired_angle.diff(raw_angle).unsigned_abs() > HORIZON_BODY_MAX_HALF {
        if let Some(out) =
            single_file_waist_step(input, pathfinder, scratch, &mut admits, &heading, budget)?
        {
            return Ok(out);
        }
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
/// throttled push along `desired_dir` of at most [`HORIZON_BOXED_THROTTLE`] of its step budget
/// (world units). The side preference decays either way.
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
/// `gap`, the distance left to the step goal (world units).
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

/// What rule `D-B304′` makes of the bearing the free-arc search chose under the half-plane limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassageVerdict {
    /// The rule does not apply or the chosen edge's passage is open: take the search's choice.
    Keep,
    /// The chosen edge is shut; take this bearing on the other side, with this side preference.
    OtherSide(SimAngle, i16),
    /// The chosen edge is shut and the other side holds no open admissible edge: wait, keeping
    /// the side preference unchanged.
    Wait,
}

/// Rule `D-B304′` (plan `2026-11-28-unified-crowd-horizon` §28.4, B-304): an allied edge whose
/// passage is shut by terrain is not a way round.
///
/// Called only under the half-plane limit (`firing_line_wrap`, `D-H7s′`'s scope). When the search
/// turned off `desired` to side *s* (the sign of `desired.diff(choice.angle)`) and the free arc's
/// end it was inset from is set by a standing body of the walker's own side, E, the edge is
/// **shut** when terrain lies within `r(E) + r(walker) + terrain radius(walker)` of E's centre on
/// side *s* of the line from the walker through E ([`edge_passage_shut`]): bodies meet terrain at
/// their terrain radius and other bodies at their collision radius, so the walker cannot pass
/// between E and that wall, and the polar view, which has no depth, cannot see the wall inside
/// E's shadow. A shut edge yields to the nearest admissible margin-inset end on the other side
/// within the same `HORIZON_HALF_PLANE_TURN` if its own passage is open, with the side preference
/// set to that side at the committed midpoint `HORIZON_SIDE_MAX / 2` (`update_side_pref`'s first
/// step from neutral); otherwise the walker waits. Edges set by walls, enemies or moving bodies,
/// and every edge past which the walker fits, are kept: on ground with no terrain within a body's
/// width of a standing friend the rule never fires.
fn shut_passage_verdict(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
    free_arcs: &FreeArcList,
    desired: SimAngle,
    choice: ArcChoice,
) -> Result<PassageVerdict, MovementMathError> {
    let side = i32::from(desired.diff(choice.angle)).signum();
    let Some(end) = choice.inset_from else {
        return Ok(PassageVerdict::Keep);
    };
    if side == 0 || !edge_passage_shut(input, pathfinder, scratch, end, side)? {
        return Ok(PassageVerdict::Keep);
    }
    let other = -side;
    if let Some((angle, other_end)) = free_arcs.nearest_end_on_side(
        desired,
        HORIZON_CLEARANCE_MARGIN,
        HORIZON_HALF_PLANE_TURN,
        other,
    ) {
        if !edge_passage_shut(input, pathfinder, scratch, other_end, other)? {
            let committed = HORIZON_SIDE_MAX / 2;
            let side_pref = if other > 0 { committed } else { -committed };
            return Ok(PassageVerdict::OtherSide(angle, side_pref));
        }
    }
    Ok(PassageVerdict::Wait)
}

/// The edge body of `end` (`D-B304′`, §28.4 item 1): the neighbour whose body shadow sets that
/// free arc's end exactly ([`ArcEnd::is_set_by`]; the first in neighbour order on a tie), when it
/// is a standing unit of the walker's own side; `None` when a wall shadow, an enemy or a moving
/// body sets it.
fn edge_body<'a>(
    input: &HorizonInput<'a>,
    scratch: &HorizonScratch,
    end: ArcEnd,
) -> Option<&'a SteeringObstacle> {
    let source = scratch
        .intervals
        .iter()
        .zip(&scratch.interval_sources)
        .find(|&(&interval, _)| end.is_set_by(interval))
        .map(|(_, &source)| source)?;
    input
        .neighbours
        .get(source)
        .filter(|body| body.owner == input.body.owner && body.is_standing())
}

/// Whether the passage past the edge body of `end` on `side` is shut by terrain (`D-B304′`,
/// §28.4 item 2): a blocking wall segment's nearest point lies strictly closer to E's centre than
/// `r(E) + r(walker) + terrain radius(walker)` (world units) and on side `side` of the line from
/// the walker through E (the sign of the cross product of E − walker and that point − E; positive
/// is the counter-clockwise side). `false` off the ground layer, without a navigation mesh, or when
/// no standing friend sets the end.
// PERFORMANCE RATIONALE:
// Why: The test runs only when a walker under the half-plane limit chose an edge a standing friend
//      sets, but a fresh `Vec` per query would allocate in steady state behind a firing rank.
// What: Query the mesh into the retained `HorizonScratch::passage_segments` and compare exact
//      squared distances and cross products on raw fixed-point values (`i128`), no root taken.
// Trade-off: One more retained `Vec<WallSegment>` per workspace; results are exact.
fn edge_passage_shut(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
    end: ArcEnd,
    side: i32,
) -> Result<bool, MovementMathError> {
    if input.policy.layer != MovementLayer::Ground || pathfinder.navmesh().is_none() {
        return Ok(false);
    }
    let Some(edge) = edge_body(input, scratch, end) else {
        return Ok(false);
    };
    let reach = edge
        .radius
        .checked_add(input.body.radius)
        .and_then(|r| r.checked_add(input.policy.terrain_radius()))
        .ok_or(MovementMathError::Unrepresentable)?;
    pathfinder.blocking_segments_within(
        input.map,
        &contact_request(input.policy.step_class, edge.pos, reach),
        edge.pos,
        &mut scratch.passage_segments,
    );
    let reach_sq = i128::from(reach.raw()) * i128::from(reach.raw());
    let to_edge = checked_vec_sub(edge.pos, input.body.pos)?;
    let shut = scratch.passage_segments.iter().any(|segment| {
        let contact = segment.contact.point;
        let (dx, dy) = (
            i128::from(contact.x.raw()) - i128::from(edge.pos.x.raw()),
            i128::from(contact.y.raw()) - i128::from(edge.pos.y.raw()),
        );
        let cross = i128::from(to_edge.x.raw()) * dy - i128::from(to_edge.y.raw()) * dx;
        segment.contact.distance_sq < reach_sq && cross.signum() == i128::from(side.signum())
    });
    Ok(shut)
}

/// A single-file waist that the walker's way to its step goal crosses (rules `D-H20`/`D-H23`,
/// firing test steps 1–2, §47.5): the standing body B and the side of the line from the walker
/// through B on which the passage terrain's nearest contact `Q_s` lies.
#[derive(Debug, Clone, Copy)]
struct CrossedWaist {
    /// Index of B in `HorizonInput::neighbours`.
    body: usize,
    /// The side s: `+1` counter-clockwise, `-1` clockwise of the line from the walker through B.
    side: i32,
    /// |`Q_s` − b|² in raw Q32.32 units squared (exact).
    contact_sq: i128,
}

/// The heading state a replacing step is passed through ([`apply_heading_continuity`]), exactly
/// as the free-arc search's choice would be.
struct HeadingContext<'a> {
    /// This scan's free arcs.
    free_arcs: &'a FreeArcList,
    /// Bearing from the walker to its step goal (binary angle).
    desired: SimAngle,
    /// The walker's previous heading, when it continues a move ([`active_prev_heading`]).
    prev_heading: Option<SimAngle>,
}

/// Rule `D-H23` (plan `2026-11-28-unified-crowd-horizon` §53.4, trial Z″, B-359): a walker whose
/// way to its goal crosses a single-file waist beside a standing body is walked along the
/// waist's middle circle; the map's whole outer hull is left out of passage terrain.
///
/// It is `D-H20` (§47.5) with one change to passage terrain (§53.1, §53.4). Called in
/// [`horizon_step`] for a ground walker with a navigation mesh, after the free-arc search and
/// [`shut_passage_verdict`], on two outcomes only: **boxed** (no admissible bearing) and a
/// **back edge** (the chosen bearing more than [`HORIZON_BODY_MAX_HALF`] off `desired`). It never
/// replaces `D-B304′`'s wait, a free `desired` or a forward edge. The geometry is §45.4's: the
/// walker has centre p, radius r and terrain radius t; a standing body B has centre b and radius
/// `r_B`; its fit is f = `r_B` + r + t; a passage whose nearest terrain contact `Q_s` on side s lies at
/// f ≤ |`Q_s` − b| < f + 2r is single-file; its middle circle is the circle round b of radius
/// `R_m` = ((`r_B` + r) + (|`Q_s` − b| − t)) / 2 (world units).
///
/// The firing test ([`crossed_waist`], [`middle_circle_step`], [`waist_step_is_clear`]):
/// 1. the candidates are the standing neighbours that cast a body shadow in this scan;
/// 2. B is the nearest candidate (lowest id on a tie) with exactly one waist [b, `Q_s`] that the
///    segment [p, goal] crosses properly, and s is that side;
/// 3. the passage on s is single-file (a contact nearer than f is `D-B304′`'s shut passage);
/// 4. the step is towards the middle circle's point at the walker's bearing from b turned by
///    budget / `R_m` radians round b on side s, at most `budget` long;
/// 5. every admitted neighbour stays no nearer the step's segment than the lesser of its radius
///    sum and its distance from p, and `probe_permits` holds on the full mesh.
///
/// When it fires (`Some`), the step goes through [`apply_heading_continuity`] as any chosen
/// bearing (a reversal past the settle limit gives a zero step), and the side preference is set
/// to s at the committed midpoint `HORIZON_SIDE_MAX / 2`. `None` leaves the outcome as it was.
/// Once the walker passes the waist, [p, goal] no longer crosses it and the rule stops (§47.1).
/// It adds no per-unit state, no checksum field and no constant.
fn single_file_waist_step(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    heading: &HeadingContext<'_>,
    budget: SimScalar,
) -> Result<Option<(SimVec2, i16)>, MovementMathError> {
    if input.policy.layer != MovementLayer::Ground || pathfinder.navmesh().is_none() {
        return Ok(None);
    }
    let Some(waist) = crossed_waist(input, pathfinder, scratch)? else {
        return Ok(None);
    };
    let Some(step) = middle_circle_step(input, waist, budget)? else {
        return Ok(None);
    };
    if !waist_step_is_clear(input, pathfinder, admits, step)? {
        return Ok(None);
    }
    let step_angle = angle_from(SimVec2::ZERO, step);
    let out = match apply_heading_continuity(
        input,
        heading.free_arcs,
        !scratch.wall_segments.is_empty(),
        heading.desired,
        heading.prev_heading,
        step_angle,
    ) {
        None => SimVec2::ZERO,
        Some(angle) if angle == step_angle => step,
        Some(angle) => checked_vec_scale(
            SimVec2::new(angle.cos(), angle.sin()),
            distance(step, SimVec2::ZERO)?,
        )?,
    };
    let committed = HORIZON_SIDE_MAX / 2;
    let side_pref = if waist.side > 0 {
        committed
    } else {
        -committed
    };
    Ok(Some((out, side_pref)))
}

/// Exact orientation of `c` against the directed line `a` → `b`: the sign of
/// (b − a) × (c − a) on raw Q32.32 values (`+1` counter-clockwise, `0` collinear).
fn orientation(a: SimVec2, b: SimVec2, c: SimVec2) -> i128 {
    let (ux, uy) = (
        i128::from(b.x.raw()) - i128::from(a.x.raw()),
        i128::from(b.y.raw()) - i128::from(a.y.raw()),
    );
    let (wx, wy) = (
        i128::from(c.x.raw()) - i128::from(a.x.raw()),
        i128::from(c.y.raw()) - i128::from(a.y.raw()),
    );
    (ux * wy - uy * wx).signum()
}

/// Whether the segments [p, g] and [c, q] cross properly: each pair of orientations is strictly
/// of opposite sign (exact; a touching or collinear end does not cross).
fn segments_cross(p: SimVec2, g: SimVec2, c: SimVec2, q: SimVec2) -> bool {
    orientation(p, g, c) * orientation(p, g, q) < 0
        && orientation(c, q, p) * orientation(c, q, g) < 0
}

/// Exact squared distance between `a` and `b` in raw Q32.32 units squared.
fn raw_distance_sq(a: SimVec2, b: SimVec2) -> i128 {
    let (dx, dy) = (
        i128::from(a.x.raw()) - i128::from(b.x.raw()),
        i128::from(a.y.raw()) - i128::from(b.y.raw()),
    );
    dx * dx + dy * dy
}

/// The fit f = `r_B` + r + t of `body` for the walker, and f + 2r (world units; §45.4).
fn waist_fit(
    input: &HorizonInput<'_>,
    body: &SteeringObstacle,
) -> Result<(SimScalar, SimScalar), MovementMathError> {
    let r = input.body.radius;
    let fit = body
        .radius
        .checked_add(r)
        .and_then(|x| x.checked_add(input.policy.terrain_radius()))
        .ok_or(MovementMathError::Unrepresentable)?;
    let reach = fit
        .checked_add(r)
        .and_then(|x| x.checked_add(r))
        .ok_or(MovementMathError::Unrepresentable)?;
    Ok((fit, reach))
}

/// Firing test steps 1–2 of `D-H23` (§47.5, §53.4): B, the nearest standing shadow-casting
/// neighbour (lowest id on a tie) with exactly one crossed waist, its side s and |`Q_s` − b|².
///
/// A candidate C's passage terrain is the blocking segments within f + 2r of c, queried as
/// [`edge_passage_shut`] queries them, less the map's outer hull ([`is_outer_hull`]); `Q_s` is the
/// nearest remaining contact on side s (exact squared distance; the first on a tie), the side
/// being the sign of (c − p) × (Q − c). C's waist on s, [c, `Q_s`], is crossed when [p, goal]
/// crosses it properly ([`segments_cross`]).
// PERFORMANCE RATIONALE:
// Why: Each candidate costs a navigation-mesh query, and the candidates are every standing body
//      that shadows the walker; a body farther from p than its query reach plus the gap to the
//      goal has every waist point beyond the segment [p, goal], so no crossing is possible.
// What: Skip such a candidate, and one no nearer than the best so far, before the query; the
//       query fills the retained `HorizonScratch::passage_segments`.
// Trade-off: One exact distance test per candidate; identical outcomes.
fn crossed_waist(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
) -> Result<Option<CrossedWaist>, MovementMathError> {
    let p = input.body.pos;
    // (squared distance from p, id, waist) of the best candidate so far.
    let mut best: Option<(i128, u32, CrossedWaist)> = None;
    for &index in &scratch.shadow_casters {
        let Some(other) = input.neighbours.get(index) else {
            continue;
        };
        if other.id == input.body.id || !other.is_standing() {
            continue;
        }
        let d = raw_distance_sq(other.pos, p);
        if best.is_some_and(|(bd, bid, _)| (d, other.id.0) >= (bd, bid)) {
            continue;
        }
        let (_, reach) = waist_fit(input, other)?;
        let precheck = i128::from(reach.raw()) + i128::from(input.gap.raw()) + 1;
        if !within_distance(other.pos, p, precheck) {
            continue;
        }
        pathfinder.blocking_segments_within(
            input.map,
            &contact_request(input.policy.step_class, other.pos, reach),
            other.pos,
            &mut scratch.passage_segments,
        );
        let contacts = nearest_contact_per_side(input, other.pos, &scratch.passage_segments)?;
        let mut crossed = contacts
            .iter()
            .zip([1_i32, -1])
            .filter_map(|(contact, side)| contact.map(|(sq, q)| (side, sq, q)))
            .filter(|&(_, _, q)| segments_cross(p, input.goal, other.pos, q));
        if let (Some((side, contact_sq, _)), None) = (crossed.next(), crossed.next()) {
            let waist = CrossedWaist {
                body: index,
                side,
                contact_sq,
            };
            best = Some((d, other.id.0, waist));
        }
    }
    Ok(best.map(|(_, _, waist)| waist))
}

/// The nearest passage-terrain contact to `centre` on each side of the line from the walker
/// through `centre` (`[0]` counter-clockwise, `[1]` clockwise): (|Q − centre|², Q), exact, the
/// first on a tie. Segments of the map's outer hull and contacts on the line are left out.
fn nearest_contact_per_side(
    input: &HorizonInput<'_>,
    centre: SimVec2,
    segments: &[WallSegment],
) -> Result<[Option<(i128, SimVec2)>; 2], MovementMathError> {
    let to_centre = checked_vec_sub(centre, input.body.pos)?;
    let mut nearest: [Option<(i128, SimVec2)>; 2] = [None, None];
    for segment in segments {
        if is_outer_hull(input.map, segment) {
            continue;
        }
        let contact = segment.contact.point;
        let (dx, dy) = (
            i128::from(contact.x.raw()) - i128::from(centre.x.raw()),
            i128::from(contact.y.raw()) - i128::from(centre.y.raw()),
        );
        let cross = i128::from(to_centre.x.raw()) * dy - i128::from(to_centre.y.raw()) * dx;
        let slot = match cross.signum() {
            1 => 0,
            -1 => 1,
            _ => continue,
        };
        let sq = segment.contact.distance_sq;
        if nearest[slot].is_none_or(|(best, _)| sq < best) {
            nearest[slot] = Some((sq, contact));
        }
    }
    Ok(nearest)
}

/// Whether `segment` is of the map's outer hull and so left out of passage terrain (`D-H23`,
/// §53.4; §53.1 traces trial Z′'s corner firings to the toes):
/// - (i) **a straight side**: its two ends lie on the same side of the map rectangle, x = 0,
///   x = width, y = 0 or y = height (`D-H20`); or
/// - (ii) **a corner toe**: its two ends both lie in the closed half-cell square at one corner C
///   of the map rectangle, `|x − C_x| ≤ ½` and `|y − C_y| ≤ ½`. The half cell is `ConvexBevel`'s
///   toe offset (the toe passes through the edge midpoints beside C), so the square holds the
///   whole toe; no interior wall can lie in it, because a blocked cell's edges lie on whole-cell
///   lines.
///
/// Width and height are `GameMap::width`/`height` in world units (one per cell); both tests
/// compare raw Q32.32 values exactly.
fn is_outer_hull(map: &SimMap, segment: &WallSegment) -> bool {
    let width = i64::from(map.width()) << 32;
    let height = i64::from(map.height()) << 32;
    let (a, b) = (segment.start, segment.end);
    let straight_side = (a.x.raw() == b.x.raw() && (a.x.raw() == 0 || a.x.raw() == width))
        || (a.y.raw() == b.y.raw() && (a.y.raw() == 0 || a.y.raw() == height));
    let half = SimScalar::HALF.raw();
    let in_square = |v: SimVec2, cx: i64, cy: i64| {
        (i128::from(v.x.raw()) - i128::from(cx)).abs() <= i128::from(half)
            && (i128::from(v.y.raw()) - i128::from(cy)).abs() <= i128::from(half)
    };
    straight_side
        || [(0, 0), (width, 0), (0, height), (width, height)]
            .iter()
            .any(|&(cx, cy)| in_square(a, cx, cy) && in_square(b, cx, cy))
}

/// Firing test steps 3–4 of `D-H23` (§45.4, §47.5): the step along the middle circle round B on
/// side s, or `None` when the passage is shut (|`Q_s` − b| < f, `D-B304′`'s domain), not
/// single-file (|`Q_s` − b| ≥ f + 2r) or degenerate. The target T is the middle circle's point at
/// the walker's bearing β from b turned by Δ = `budget` / `R_m` radians (as a binary angle, at most
/// a quarter turn) towards side s; the step is T − p, scaled down to `budget` (world units per
/// tick) if longer.
fn middle_circle_step(
    input: &HorizonInput<'_>,
    waist: CrossedWaist,
    budget: SimScalar,
) -> Result<Option<SimVec2>, MovementMathError> {
    let p = input.body.pos;
    let body = input
        .neighbours
        .get(waist.body)
        .ok_or(MovementMathError::Unrepresentable)?;
    let (fit, reach) = waist_fit(input, body)?;
    let fit_sq = i128::from(fit.raw()) * i128::from(fit.raw());
    let reach_sq = i128::from(reach.raw()) * i128::from(reach.raw());
    if waist.contact_sq < fit_sq || waist.contact_sq >= reach_sq {
        return Ok(None);
    }
    let q_raw = i64::try_from(waist.contact_sq.cast_unsigned().isqrt())
        .map_err(|_| MovementMathError::Unrepresentable)?;
    // `R_m` = ((`r_B` + r) + (|Q - b| - t)) / 2, truncated toward zero on raw values.
    let r_m_raw = body
        .radius
        .raw()
        .checked_add(input.body.radius.raw())
        .and_then(|x| x.checked_add(q_raw))
        .and_then(|x| x.checked_sub(input.policy.terrain_radius().raw()))
        .ok_or(MovementMathError::Unrepresentable)?
        / 2;
    if r_m_raw <= 0 {
        return Ok(None);
    }
    let r_m = SimScalar::from_raw(r_m_raw);
    // Δ in binary angle units: (budget / `R_m`) radians × 32,768 / π.
    let delta = i128::from(budget.raw()) * 32_768 * (1_i128 << 32)
        / (i128::from(r_m_raw) * i128::from(SimScalar::PI.raw()));
    let delta = u16::try_from(delta.min(16_384)).map_err(|_| MovementMathError::Unrepresentable)?;
    let beta = angle_from(body.pos, p);
    let turned = if waist.side > 0 {
        SimAngle::from_raw(beta.raw().wrapping_sub(delta))
    } else {
        SimAngle::from_raw(beta.raw().wrapping_add(delta))
    };
    let target = checked_vec_add(
        body.pos,
        checked_vec_scale(SimVec2::new(turned.cos(), turned.sin()), r_m)?,
    )?;
    let mut step = checked_vec_sub(target, p)?;
    let length = distance(step, SimVec2::ZERO)?;
    if length <= SimScalar::ZERO {
        return Ok(None);
    }
    if length > budget {
        step = checked_vec_scale(direction(target, p)?, budget)?;
    }
    Ok((step != SimVec2::ZERO).then_some(step))
}

/// Firing test step 5 of `D-H23` (§45.5, §47.5), exact: every admitted neighbour within its
/// radius sum plus the step's length of p stays no nearer the segment p → p + `step` than the
/// lesser of its radius sum and its distance from p (a body already nearer may not be
/// approached), and `probe_permits(p, p + step)` holds on the full mesh, the map's edge included.
fn waist_step_is_clear(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    admits: &mut impl FnMut(&SteeringObstacle) -> bool,
    step: SimVec2,
) -> Result<bool, MovementMathError> {
    let p = input.body.pos;
    let (vx, vy) = (i128::from(step.x.raw()), i128::from(step.y.raw()));
    let vv = vx * vx + vy * vy;
    let step_len = distance(step, SimVec2::ZERO)?;
    for other in input.neighbours {
        if other.id == input.body.id {
            continue;
        }
        let sum = other.radius.saturating_add(input.body.radius);
        if !within_distance(
            other.pos,
            p,
            i128::from(sum.saturating_add(step_len).raw()) + 1,
        ) || !admits(other)
        {
            continue;
        }
        let (wx, wy) = (
            i128::from(other.pos.x.raw()) - i128::from(p.x.raw()),
            i128::from(other.pos.y.raw()) - i128::from(p.y.raw()),
        );
        let ww = wx * wx + wy * wy;
        let limit_sq = (i128::from(sum.raw()) * i128::from(sum.raw())).min(ww);
        let wv = wx * vx + wy * vy;
        let clear = if wv <= 0 {
            ww >= limit_sq
        } else if wv >= vv {
            let (ex, ey) = (wx - vx, wy - vy);
            ex * ex + ey * ey >= limit_sq
        } else {
            // The perpendicular foot lies inside the segment: |w|² vv − (w·v)² ≥ limit² vv.
            // An overflow refuses the step.
            match (
                ww.checked_mul(vv),
                wv.checked_mul(wv),
                limit_sq.checked_mul(vv),
            ) {
                (Some(a), Some(c), Some(l)) => a - c >= l,
                _ => false,
            }
        };
        if !clear {
            return Ok(false);
        }
    }
    let to = checked_vec_add(p, step)?;
    Ok(probe_permits(input.map, pathfinder, input.policy, p, to))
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
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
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
            step_class: sim_map::TerrainClass::GROUND,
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
            step_class: sim_map::TerrainClass::GROUND,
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
            step_class: sim_map::TerrainClass::GROUND,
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
            step_class: sim_map::TerrainClass::GROUND,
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
            step_class: sim_map::TerrainClass::GROUND,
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
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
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
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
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

    /// The showcase's boxed walker at the shut edge (plan Amendment 24 §28.2: P0 #8 at tick 998
    /// of arm R; its tick 1,111 on `main` is the same scene): positions in thousandths of a world
    /// unit before the scene's offset, the walker first, then the three allies of radius 3/8
    /// firing at P1's structure (#4, #9, #6). #4 sets the clockwise end of the walker's free arc.
    const SHUT_EDGE_SCENE: [(i32, i32); 4] = [
        (47_274, 52_286),
        (48_324, 51_895),
        (47_967, 52_598),
        (47_693, 53_423),
    ];

    /// The offset (thousandths of a world unit) that puts the mineral block's corner, the cell
    /// corner (49, 51) of the block [`south_east_block`], 0.92 from #4's centre on the clockwise
    /// passage, behind #4 as the walker sees it (§28.2: 0.918 = |(0.500, −0.770)|; the walker
    /// fits past #4 only where the wall is at least 3/8 + 3/8 + 3/8 = 1.125 from its centre).
    const SHUT_OFFSET: (i32, i32) = (176, -125);

    /// The mineral block of the shut-edge scenes: cells x 49–52, y 46–50 (its north-west corner
    /// is the point (49, 51)).
    fn south_east_block(x: u32, y: u32) -> bool {
        (49..53).contains(&x) && (46..51).contains(&y)
    }

    /// The outcome of one step of the shut-edge scene: the step (world units), the returned side
    /// preference, the bearing to the goal and the horizon scratch the step left.
    struct ShutEdgeStep {
        step: SimVec2,
        side: i16,
        desired: SimAngle,
        scratch: HorizonScratch,
    }

    impl ShutEdgeStep {
        /// The signed turn of the step off the goal bearing (binary angle units, positive
        /// counter-clockwise; 0 for a zero step).
        fn turn(&self) -> i16 {
            if self.step == SimVec2::ZERO {
                return 0;
            }
            self.desired.diff(angle_from(SimVec2::ZERO, self.step))
        }
    }

    /// One step of the walker of [`SHUT_EDGE_SCENE`] moved by `offset` (thousandths of a world
    /// unit) on a 64 × 64 map whose cells for which `wall` holds are cliffs, attack-moving under
    /// the line cap towards a goal 5 away at a bearing of `goal_degrees`, with side preference
    /// `side_pref`.
    fn shut_edge_step(
        offset: (i32, i32),
        wall: impl Fn(u32, u32) -> bool,
        goal_degrees: i32,
        side_pref: i16,
    ) -> Result<ShutEdgeStep, MovementMathError> {
        let (map, mut pathfinder) = walled(64, wall)?;
        let at = |(x, y): (i32, i32)| pt(x + offset.0, 1_000, y + offset.1, 1_000);
        let from = at(SHUT_EDGE_SCENE[0]);
        let allies = [
            friend(4, at(SHUT_EDGE_SCENE[1])),
            friend(9, at(SHUT_EDGE_SCENE[2])),
            friend(6, at(SHUT_EDGE_SCENE[3])),
        ];
        let attacking = firing(&allies);
        let raw = goal_degrees.rem_euclid(360) * 65_536 / 360;
        let desired =
            SimAngle::from_raw(u16::try_from(raw).map_err(|_| MovementMathError::Unrepresentable)?);
        let unit = SimVec2::new(desired.cos(), desired.sin());
        let goal = checked_vec_add(from, checked_vec_scale(unit, s(5, 1))?)?;
        let mut input = walker(
            &map,
            from,
            goal,
            AttackWalkMode::LineCap,
            &allies,
            &attacking,
        )?;
        input.side_pref = side_pref;
        let mut scratch = HorizonScratch::default();
        let (step, side) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        Ok(ShutEdgeStep {
            step,
            side,
            desired: angle_from(from, goal),
            scratch,
        })
    }

    /// The showcase's side preference at the shut edge (#8 at tick 998 of arm R), clockwise.
    const SHUT_EDGE_SIDE: i16 = -896;

    /// Plan Amendment 24 §28.7 test 1 (`D-B304′`; red before it): the boxed walker north-west of
    /// #4, whose clockwise passage the mineral block closes 0.92 from #4's centre, with its
    /// counter-clockwise edge beyond the half-plane (goal bearing 3°): the step is zero and the
    /// side preference unchanged, where before it stepped clockwise along #4 into the pocket
    /// (§26.2's cycle 1 swap).
    #[test]
    fn a_walker_whose_allied_edge_is_shut_by_terrain_waits() -> Result<(), MovementMathError> {
        let out = shut_edge_step(SHUT_OFFSET, south_east_block, 3, SHUT_EDGE_SIDE)?;
        assert!(
            !out.scratch.wall_segments.is_empty(),
            "premise: the block is within the wall lookahead"
        );
        assert_eq!(out.step, SimVec2::ZERO, "the walker waits");
        assert_eq!(out.side, SHUT_EDGE_SIDE, "its side preference is unchanged");
        Ok(())
    }

    /// Asserts a clockwise step within [`HORIZON_HALF_PLANE_TURN`] and a clockwise preference.
    fn assert_clockwise_step(out: &ShutEdgeStep) {
        let turn = out.turn();
        assert!(
            turn < 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a clockwise step within the half-plane: turn {turn}, {:?}",
            out.step
        );
        assert!(out.side < 0, "the preference is clockwise: {}", out.side);
    }

    /// Plan Amendment 24 §28.7 test 2 (guard): test 1 with the block's corner 1.24 from #4's
    /// centre (offset (−0.124, 0.055)), past the sum 1.125: the walker fits and the clockwise
    /// step is taken.
    #[test]
    fn a_walker_that_fits_past_its_allied_edge_takes_it() -> Result<(), MovementMathError> {
        let out = shut_edge_step((-124, 55), south_east_block, 3, SHUT_EDGE_SIDE)?;
        assert!(
            !out.scratch.wall_segments.is_empty(),
            "premise: the block is within the wall lookahead"
        );
        assert_clockwise_step(&out);
        Ok(())
    }

    /// Plan Amendment 24 §28.7 test 3 (guard): test 1 with the block on #4's far side from the
    /// clockwise passage (its corner 0.78 from #4's centre, to the left of the line from the
    /// walker through #4): the clockwise passage is open and the clockwise step is taken.
    #[test]
    fn terrain_on_the_far_side_of_the_edge_body_does_not_shut_the_edge(
    ) -> Result<(), MovementMathError> {
        let north_east_block = |x: u32, y: u32| (49..53).contains(&x) && (52..56).contains(&y);
        let out = shut_edge_step((76, -395), north_east_block, 3, SHUT_EDGE_SIDE)?;
        let edge = pt(48_324 + 76, 1_000, 51_895 - 395, 1_000);
        assert!(
            distance(pt(49, 1, 52, 1), edge)? < s(9, 8),
            "premise: the block's corner lies within the passage reach of #4"
        );
        assert!(
            !out.scratch.wall_segments.is_empty(),
            "premise: the block is within the wall lookahead"
        );
        assert_clockwise_step(&out);
        Ok(())
    }

    /// Plan Amendment 24 §28.7 test 4 (guard): test 1's scene with the goal at a bearing of 22°,
    /// so the search chooses the shut clockwise edge (about 88° off) while the counter-clockwise
    /// edge (about 92° off, within the half-plane) passes #6 and #9 on open ground: the walker
    /// steps counter-clockwise and its side preference is set to that side at the committed
    /// midpoint, `HORIZON_SIDE_MAX / 2`.
    #[test]
    fn a_shut_edge_yields_to_an_open_edge_on_the_other_side() -> Result<(), MovementMathError> {
        let out = shut_edge_step(SHUT_OFFSET, south_east_block, 22, 0)?;
        let turn = out.turn();
        assert!(
            turn > 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a counter-clockwise step within the half-plane: turn {turn}, {:?}",
            out.step
        );
        assert_eq!(out.side, HORIZON_SIDE_MAX / 2);
        Ok(())
    }

    /// Plan Amendment 24 §28.7 test 5 (guard): with the block 0.32 further east (offset
    /// (0.5, 0)) its west face casts shadows past #4's, so a wall sets the clockwise end of the
    /// free arc: the rule does not judge a wall edge and the walker slides clockwise along it, as
    /// before.
    #[test]
    fn an_edge_set_by_a_wall_shadow_is_unchanged() -> Result<(), MovementMathError> {
        let out = shut_edge_step((500, 0), south_east_block, 3, SHUT_EDGE_SIDE)?;
        let scratch = &out.scratch;
        let free = FreeArcList::subtract_intervals(&scratch.intervals, &mut Vec::new());
        let end = free
            .closest_choice(
                out.desired,
                HORIZON_CLEARANCE_MARGIN,
                HORIZON_HALF_PLANE_TURN,
                0,
                0,
                None,
            )
            .and_then(|choice| choice.inset_from)
            .ok_or(MovementMathError::Unrepresentable)?;
        let setters: Vec<usize> = (0..scratch.intervals.len())
            .filter(|&k| end.is_set_by(scratch.intervals[k]))
            .collect();
        assert!(
            !setters.is_empty() && setters.iter().all(|&k| k >= scratch.interval_sources.len()),
            "premise: only wall shadows set the clockwise end: {setters:?}"
        );
        assert_clockwise_step(&out);
        Ok(())
    }

    /// Plan Amendment 24 §28.7 test 6 (guard): open ground (no terrain), battle 39a's shape: four
    /// allies firing abreast across the walker's bearing north (0.8 apart, narrower than a body
    /// and its margin), the walker 1.0 behind the second from the east end: the clockwise flank
    /// step round the rank's east end is taken, and no terrain is queried.
    #[test]
    fn a_flank_walk_round_a_rank_on_open_ground_is_unchanged() -> Result<(), MovementMathError> {
        let (map, mut pathfinder) = walled(32, |_, _| false)?;
        let rank = [
            friend(2, pt(90, 10, 10, 1)),
            friend(3, pt(98, 10, 10, 1)),
            friend(4, pt(106, 10, 10, 1)),
            friend(5, pt(114, 10, 10, 1)),
        ];
        let attacking = firing(&rank);
        let (from, goal) = (pt(106, 10, 9, 1), pt(106, 10, 20, 1));
        let input = walker(&map, from, goal, AttackWalkMode::LineCap, &rank, &attacking)?;
        let mut scratch = HorizonScratch::default();
        let (step, side) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        let turn = angle_from(from, goal).diff(angle_from(SimVec2::ZERO, step));
        assert!(
            step != SimVec2::ZERO && turn < 0 && turn.unsigned_abs() <= HORIZON_HALF_PLANE_TURN,
            "a clockwise flank step within the half-plane: turn {turn}, {step:?}"
        );
        assert!(side < 0, "the preference is clockwise: {side}");
        assert!(scratch.passage_segments.is_empty(), "no terrain is near");
        Ok(())
    }

    /// A player-0 body of radius 0.75 (raw `3_221_225_472`) at `pos` with last-tick velocity
    /// `velocity`, as test 17's dump shows each neighbour: priority 10, not idle, not settled.
    fn corner_enemy(id: u32, pos: SimVec2, velocity: SimVec2, anchored: bool) -> SteeringObstacle {
        SteeringObstacle {
            velocity,
            anchored,
            ..friend_sized(id, pos, SimScalar::from_raw(3_221_225_472))
        }
    }

    /// A vector from raw Q32.32 components.
    fn raw(x: i64, y: i64) -> SimVec2 {
        SimVec2::new(SimScalar::from_raw(x), SimScalar::from_raw(y))
    }

    /// Test 17's six neighbours, in the scan order of the dump: id, centre, last-tick velocity
    /// and whether anchored, raw Q32.32.
    fn corner_scene_neighbours() -> Vec<SteeringObstacle> {
        vec![
            corner_enemy(47, raw(190_446_396_068, 187_724_617_622), raw(0, 0), false),
            corner_enemy(39, raw(201_489_606_690, 182_416_410_282), raw(0, 0), false),
            corner_enemy(54, raw(184_500_082_077, 190_131_953_810), raw(0, 0), false),
            corner_enemy(
                45,
                raw(194_789_428_602, 192_796_531_266),
                raw(43_378_625, -30_164_904),
                true,
            ),
            corner_enemy(38, raw(201_420_647_516, 191_370_324_732), raw(0, 0), false),
            corner_enemy(
                37,
                raw(191_756_977_268, 198_466_472_518),
                raw(634_346_939, 161_305_974),
                true,
            ),
        ]
    }

    /// Test 17's attacking list as dumped: (attacker, target), each band 0 to 2 world units.
    fn corner_scene_attacking() -> Vec<(EntityId, AttackBand)> {
        [
            (37, 7),
            (45, 7),
            (48, 4),
            (51, 2),
            (52, 3),
            (53, 6),
            (56, 4),
            (57, 2),
            (61, 2),
            (62, 1),
            (63, 6),
            (65, 3),
        ]
        .iter()
        .map(|&(id, target)| {
            (
                EntityId(id),
                AttackBand {
                    target: EntityId(target),
                    min: SimScalar::ZERO,
                    max: SimScalar::from_raw(8_589_934_592),
                },
            )
        })
        .collect()
    }

    /// Plan Amendment 49 §53.7 test 17 (`D-H23`; a map's corner is not a passage). The scene is
    /// chosen by rule, not by hand: the `enemy-press` scene with the lowest seed, then the lowest
    /// tick, at which `WP98`'s print arm `HBd` prints `A49S … 1 0 0` (`D-H20` fires, `D-H23` does
    /// not): seed 1, tick 331, walker #7 (player 1, radius and terrain radius 0.75, top speed and
    /// budget 0.15625, continuing its order), beside the north-east corner of the 48 × 48 open
    /// map. Its whole `horizon_step` input was dumped from HB: the step goal, its six neighbours in
    /// scan order (player 0, radius 0.75; #45 and #37 anchored), all admitted, and the attacking
    /// list. The step equals HB's bit for bit: the corner toe is no passage wall, so the rule
    /// leaves the step alone (`D-H20` replaced it: trial Z′'s corner firings, §53.1).
    #[test]
    fn a_map_corner_is_not_a_passage() -> Result<(), MovementMathError> {
        let cells = vec![sim_map::MapCell::default_ground(sim_map::CliffLevel(0)); 48 * 48];
        let map = sim_map::GameMap::from_cells(48, 48, cells, Vec::new(), Vec::new())
            .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        pathfinder.recompute_clearance(&map);
        let neighbours = corner_scene_neighbours();
        let attacking = corner_scene_attacking();
        let r = SimScalar::from_raw(3_221_225_472);
        let speed = SimScalar::from_raw(671_088_640);
        let input = HorizonInput {
            body: ContactBody {
                id: EntityId(7),
                owner: PlayerId(1),
                push_priority: 10,
                pos: raw(199_619_320_583, 199_788_427_605),
                radius: r,
            },
            top_speed: speed,
            step_budget: speed,
            gap: SimScalar::from_raw(5_250_079_341),
            attacking_at_start: &attacking,
            prev_velocity: raw(-96_658_681, 72_448_341),
            order_continuing: true,
            ..walker_sized(
                &map,
                raw(199_619_320_583, 199_788_427_605),
                raw(195_418_304_554, 202_937_204_736),
                AttackWalkMode::None,
                &neighbours,
                &[],
                r,
            )?
        };
        let mut scratch = HorizonScratch::default();
        let (step, side) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        assert_eq!(
            (step.x.raw(), step.y.raw(), side),
            (-96_658_681, 72_448_341, 0),
            "the step equals HB's bit for bit"
        );
        Ok(())
    }

    /// A `width` × `height` map built as the movement harness builds it (level-0 open ground,
    /// `blocked` cells without flags, no resources), and every distinct blocking segment of its
    /// ground navigation mesh: each cell centre's segments within 2 world units, as
    /// `(start x, start y, end x, end y)` raw Q32.32.
    fn harness_map_segments(
        width: u32,
        height: u32,
        blocked: impl Fn(u32, u32) -> bool,
    ) -> Result<(sim_map::GameMap, Vec<WallSegment>), MovementMathError> {
        let mut cells = vec![
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0));
            (width * height) as usize
        ];
        for y in 0..height {
            for x in 0..width {
                if blocked(x, y) {
                    cells[(y * width + x) as usize].flags = sim_map::CellFlags::empty();
                }
            }
        }
        let map = sim_map::GameMap::from_cells(width, height, cells, Vec::new(), Vec::new())
            .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        pathfinder.recompute_clearance(&map);
        let mut all: Vec<WallSegment> = Vec::new();
        let mut found = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let at = SimVec2::new(
                    SimScalar::from_num(x) + SimScalar::HALF,
                    SimScalar::from_num(y) + SimScalar::HALF,
                );
                pathfinder.blocking_segments_within(
                    &map,
                    &contact_request(sim_map::TerrainClass::GROUND, at, s(2, 1)),
                    at,
                    &mut found,
                );
                for seg in &found {
                    let key = |w: &WallSegment| {
                        (
                            w.start.x.raw(),
                            w.start.y.raw(),
                            w.end.x.raw(),
                            w.end.y.raw(),
                        )
                    };
                    if !all.iter().any(|w| key(w) == key(seg)) {
                        all.push(*seg);
                    }
                }
            }
        }
        all.sort_by_key(|w| {
            (
                w.start.x.raw(),
                w.start.y.raw(),
                w.end.x.raw(),
                w.end.y.raw(),
            )
        });
        Ok((map, all))
    }

    /// Whether `seg` joins `a` and `b` (either way round), world units as (x, y) halves.
    fn joins(seg: &WallSegment, a: (i64, i64), b: (i64, i64)) -> bool {
        let half = |v: i64| v << 31;
        let at = |w: SimVec2, p: (i64, i64)| w.x.raw() == half(p.0) && w.y.raw() == half(p.1);
        (at(seg.start, a) && at(seg.end, b)) || (at(seg.start, b) && at(seg.end, a))
    }

    /// The four corner toes of a `w` × `h` map (`ConvexBevel`, plan §53.1), in half units.
    fn toes(w: i64, h: i64) -> [((i64, i64), (i64, i64)); 4] {
        let (w2, h2) = (2 * w, 2 * h);
        [
            ((0, 1), (1, 0)),
            ((w2 - 1, 0), (w2, 1)),
            ((0, h2 - 1), (1, h2)),
            ((w2 - 1, h2), (w2, h2 - 1)),
        ]
    }

    /// Plan Amendment 49 §53.7 test 18 (`D-H23`'s hull classifier, `is_outer_hull`): every
    /// blocking segment of three maps built as the harness builds them. A 48 × 48 open map: all
    /// eight segments are of the outer hull (four straight sides, four corner toes). A 64 × 16
    /// `corridor` map with faces y = 6 and y = 10: the two walls (0, 6)–(64, 6) and
    /// (0, 10)–(64, 10) are not hull, although both ends of each lie on the map's boundary. A
    /// 48 × 48 `gap` map (column x = 24 blocked but rows 22 and 23): the wall (24, 0)–(24, 22) is
    /// not hull, and the four toes are.
    #[test]
    fn the_map_hull_is_its_sides_and_corner_toes_only() -> Result<(), MovementMathError> {
        let (open, segs) = harness_map_segments(48, 48, |_, _| false)?;
        assert_eq!(segs.len(), 8, "four sides and four toes: {segs:?}");
        assert!(
            segs.iter().all(|seg| is_outer_hull(&open, seg)),
            "all hull: {segs:?}"
        );
        for (a, b) in toes(48, 48) {
            assert!(
                segs.iter().any(|seg| joins(seg, a, b)),
                "toe {a:?}-{b:?} present"
            );
        }

        let (corridor, segs) = harness_map_segments(64, 16, |_, y| !(6..10).contains(&y))?;
        for y in [6, 10] {
            let wall = segs
                .iter()
                .find(|seg| joins(seg, (0, 2 * y), (128, 2 * y)))
                .ok_or(MovementMathError::Unrepresentable)?;
            assert!(
                !is_outer_hull(&corridor, wall),
                "the corridor wall y = {y} is passage terrain"
            );
        }

        let (gap, segs) = harness_map_segments(48, 48, |x, y| x == 24 && !(22..24).contains(&y))?;
        let wall = segs
            .iter()
            .find(|seg| joins(seg, (48, 0), (48, 44)))
            .ok_or(MovementMathError::Unrepresentable)?;
        assert!(
            !is_outer_hull(&gap, wall),
            "the gap wall (24, 0)-(24, 22) is passage terrain"
        );
        for (a, b) in toes(48, 48) {
            let toe = segs
                .iter()
                .find(|seg| joins(seg, a, b))
                .ok_or(MovementMathError::Unrepresentable)?;
            assert!(is_outer_hull(&gap, toe), "toe {a:?}-{b:?} is hull");
        }
        Ok(())
    }

    /// The north wall's edge of the narrow-passage scenes (§45.8 tests 1–4): cells with
    /// `y >= 11` are cliffs on a 32 × 32 map, so the wall's face is the line `y = 11`.
    const PASSAGE_WALL_Y: i32 = 11;

    /// The outcome of one step of the narrow-passage scene: the walker's position, its step and
    /// returned side preference (world units), and the standing friend's centre.
    struct PassageStep {
        from: SimVec2,
        step: SimVec2,
        side: i16,
        friend: SimVec2,
    }

    /// One step of the narrow-passage scene of plan Amendment 41 §45.8 (`D-H19`, B-359): a
    /// friend of radius 1/2 that holds position (anchored, not attacking) at x = 16, its centre
    /// `gap` thousandths of a world unit from the wall `y = 11`; the walker, radius and terrain
    /// radius 1/2, under a `Move` at (−0.553, +0.849) from the friend (the wall side), heading
    /// for (24, 10.5) beyond the friend along the wall at a pulse bot's top speed. `extra` adds
    /// a second standing friend of radius 1/2 (test 4).
    fn passage_step(gap: i32, extra: Option<SimVec2>) -> Result<PassageStep, MovementMathError> {
        let (map, mut pathfinder) = walled(32, |_, y| y >= 11)?;
        passage_step_on(&map, &mut pathfinder, gap, extra)
    }

    /// [`passage_step`] on `map`, whose terrain face is the line `y = 11` (blocked cells, or the
    /// map's outer edge for test 10).
    fn passage_step_on(
        map: &sim_map::GameMap,
        pathfinder: &mut Pathfinder,
        gap: i32,
        extra: Option<SimVec2>,
    ) -> Result<PassageStep, MovementMathError> {
        let friend_at = pt(16, 1, PASSAGE_WALL_Y * 1_000 - gap, 1_000);
        let from = pt(
            16_000 - 553,
            1_000,
            PASSAGE_WALL_Y * 1_000 - gap + 849,
            1_000,
        );
        let mut friends = vec![friend_sized(5, friend_at, s(1, 2))];
        if let Some(at) = extra {
            friends.push(friend_sized(6, at, s(1, 2)));
        }
        let goal = pt(24, 1, 21, 2);
        let input = walker_sized(
            map,
            from,
            goal,
            AttackWalkMode::None,
            &friends,
            &[],
            s(1, 2),
        )?;
        let mut scratch = HorizonScratch::default();
        let (step, side) = horizon_step(&input, pathfinder, &mut scratch, |_| true)?;
        Ok(PassageStep {
            from,
            step,
            side,
            friend: friend_at,
        })
    }

    /// Plan Amendment 41 §45.8 test 1 (`D-H19`; red before it, where the walker with no heading
    /// takes a back edge, (−0.071, −0.055), away from the passage): the friend's centre is 1.544 from the wall, against the fit
    /// 0.5 + 0.5 + 0.5 = 1.5 and below the single-file bound 1.5 + 1.0, so the walker's centre
    /// can pass only in a lane 0.5 to 0.544 from the wall. The step is at least half the budget
    /// long, ends at least the radius sum 1.0 from the friend and the terrain radius 0.5 from
    /// the wall, and carries the walker round the friend on the wall side (clockwise about it,
    /// towards the wall from the line through it).
    #[test]
    fn a_walker_is_stepped_into_a_single_file_passage_beside_a_standing_friend(
    ) -> Result<(), MovementMathError> {
        let out = passage_step(1_544, None)?;
        let to = checked_vec_add(out.from, out.step)?;
        let length = distance(out.step, SimVec2::ZERO)?;
        assert!(
            length >= s(126, 1000) * SimScalar::HALF,
            "at least half the budget: {length:?}, step {:?}",
            out.step
        );
        assert!(
            distance(to, out.friend)? >= SimScalar::ONE,
            "the radius sum from the friend"
        );
        assert!(
            SimScalar::from_i32(PASSAGE_WALL_Y) - to.y >= SimScalar::HALF,
            "the terrain radius from the wall: {to:?}"
        );
        let to_friend = checked_vec_sub(out.friend, out.from)?;
        let (from_friend, to_from_friend) = (
            checked_vec_sub(out.from, out.friend)?,
            checked_vec_sub(to, out.friend)?,
        );
        let cross = |a: SimVec2, b: SimVec2| {
            i128::from(a.x.raw()) * i128::from(b.y.raw())
                - i128::from(a.y.raw()) * i128::from(b.x.raw())
        };
        assert!(
            cross(to_friend, out.step) > 0,
            "the step turns to the wall side of the line through the friend"
        );
        assert!(
            cross(from_friend, to_from_friend) < 0,
            "the walker goes round the friend clockwise, on the wall side"
        );
        Ok(())
    }

    /// HB's step at the narrow-passage scenes the rule must leave alone (`main` `f7b38c25`, the
    /// base of trial Z, §45.8 tests 2–4): raw Q32.32 step components and the side preference.
    fn assert_hb_step(out: &PassageStep, x: i64, y: i64, side: i16) {
        assert_eq!(
            (out.step.x.raw(), out.step.y.raw(), out.side),
            (x, y, side),
            "the step equals HB's bit for bit"
        );
    }

    /// Plan Amendment 41 §45.8 test 2 (guard): test 1 with the friend 1.49 from the wall, under
    /// the fit 1.5: the passage is shut (`D-B304′`'s domain) and the step is HB's, a back edge
    /// away from it.
    #[test]
    fn a_shut_single_file_passage_is_unchanged() -> Result<(), MovementMathError> {
        assert_hb_step(
            &passage_step(1_490, None)?,
            -306_139_961,
            -234_971_636,
            -512,
        );
        Ok(())
    }

    /// Plan Amendment 41 §45.8 test 3 (guard): test 1 with the friend 2.6 from the wall, past the
    /// single-file bound 1.5 + 1.0: the passage admits two discs abreast, the polar view keeps it
    /// and the step is HB's forward step.
    #[test]
    fn a_wide_passage_is_unchanged() -> Result<(), MovementMathError> {
        assert_hb_step(&passage_step(2_600, None)?, 463_699_499, 237_208_240, 512);
        Ok(())
    }

    /// Plan Amendment 41 §45.8 test 4 (guard): test 1 with a second standing friend of radius 1/2
    /// on the passage's middle circle (radius 1.022 round the first) 0.3 ahead of the walker, at
    /// (15.714, 10.437): the step is HB's.
    #[test]
    fn a_second_body_in_the_lane_refuses_the_step() -> Result<(), MovementMathError> {
        let out = passage_step(1_544, Some(pt(15_714, 1_000, 10_437, 1_000)))?;
        assert_hb_step(&out, -305_828_681, -234_732_720, -512);
        Ok(())
    }

    /// Plan Amendment 43 §47.8 test 10 (guard; `D-H20` leaves the map's edge out of passage
    /// terrain, §47.2): test 1's scene on a 32 × 11 map with no blocked cell, so the friend's
    /// centre is 1.544 from the map's outer edge `y = 11` (single-file, were that edge a wall). The
    /// step equals HB's bit for bit (`origin/main` `52ed5f2a`, the base of trial Z′).
    #[test]
    fn the_map_edge_is_not_a_passage() -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            32,
            11,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        pathfinder.recompute_clearance(&map);
        let out = passage_step_on(&map, &mut pathfinder, 1_544, None)?;
        eprintln!(
            "test 10: step raw ({}, {}) side {}",
            out.step.x.raw(),
            out.step.y.raw(),
            out.side
        );
        assert_hb_step(&out, -305_828_681, -234_732_720, -512);
        Ok(())
    }

    /// Plan Amendment 43 §47.8 test 9 (`D-H20`; red before it): `corridor` 788's corner pocket at
    /// tick 284 (§47.1). A corridor with faces `y = 6` and `y = 10` (blocked cells: interior
    /// terrain), an enemy body of radius 2 at (54, 8), friends of radius 3/8 holding at
    /// (51.520, 8.797), (51.438, 8.028) and (51.521, 7.198); the walker, radius and terrain
    /// radius 3/8, at (50.735, 8.904) under a continuing `Move` with previous step
    /// (0.0595, 0.1778), at `corridor` 788's speed 0.1875, heading for the north pocket's room
    /// point (51.896, 9.536). The walker is 0.792 from the friend B at (51.520, 8.797), on the
    /// passage's middle circle at bearing 172° from B, and its way to the goal crosses B's waist,
    /// the segment from B to (51.520, 10) on the north face. HB takes a back edge, (−0.129,
    /// 0.052), the start of §47.1's walk back; the step must end at least the radius sum 0.75
    /// from every friend and the terrain radius 0.375 from both faces, and turn the walker's
    /// bearing from B towards 90° (the waist) by going round B to the waist: it ends nearer the
    /// waist than it started (the back edge turns the bearing by 2° but walks away from it).
    #[test]
    fn a_walker_is_held_on_the_curve_after_desired_leaves_the_friends_shadow(
    ) -> Result<(), MovementMathError> {
        let (map, mut pathfinder) = walled(64, |_, y| !(6..10).contains(&y))?;
        let b_at = pt(51_520, 1_000, 8_797, 1_000);
        let friends = [
            friend(4, b_at),
            friend(5, pt(51_438, 1_000, 8_028, 1_000)),
            friend(2, pt(51_521, 1_000, 7_198, 1_000)),
        ];
        let pillar = SteeringObstacle {
            id: EntityId(9),
            pos: pt(54, 1, 8, 1),
            radius: s(2, 1),
            owner: PlayerId(1),
            ..friends[0]
        };
        let mut all = friends.to_vec();
        all.push(pillar);
        all.sort_by_key(|o| o.id);
        let from = pt(50_735, 1_000, 8_904, 1_000);
        let goal = pt(51_896, 1_000, 9_536, 1_000);
        let speed = s(1_875, 10_000);
        let input = HorizonInput {
            top_speed: speed,
            step_budget: speed,
            prev_velocity: pt(595, 10_000, 1_778, 10_000),
            order_continuing: true,
            ..walker(&map, from, goal, AttackWalkMode::None, &all, &[])?
        };
        let mut scratch = HorizonScratch::default();
        let (step, _) = horizon_step(&input, &mut pathfinder, &mut scratch, |_| true)?;
        let to = checked_vec_add(from, step)?;
        eprintln!(
            "test 9: step ({:.4}, {:.4}) to ({:.4}, {:.4})",
            step.x.to_f32(),
            step.y.to_f32(),
            to.x.to_f32(),
            to.y.to_f32()
        );
        for f in &friends {
            assert!(
                distance(to, f.pos)? >= s(3, 4),
                "the radius sum from friend {:?}: {to:?}",
                f.id
            );
        }
        let terrain = s(3, 8);
        assert!(
            to.y <= SimScalar::from_i32(10) - terrain && to.y >= SimScalar::from_i32(6) + terrain,
            "the terrain radius from both faces: {to:?}"
        );
        let waist = SimAngle::from_raw(16_384);
        let before = angle_from(b_at, from).diff(waist).unsigned_abs();
        let after = angle_from(b_at, to).diff(waist).unsigned_abs();
        assert!(
            after < before,
            "the bearing from B turns towards 90°: {before} -> {after}, step {step:?}"
        );
        let waist_end = pt(51_520, 1_000, 10, 1);
        assert!(
            nearer_segment(to, from, b_at, waist_end),
            "the step goes round B to its waist, not away from it: {step:?}"
        );
        Ok(())
    }

    /// Whether `a` lies strictly nearer the segment `[u, v]` than `b` does, on coordinates
    /// rounded down to 2⁻¹⁶ world units (so the fourth powers fit `i128`): each squared distance
    /// is scaled by `|v − u|²` so no division is taken.
    fn nearer_segment(a: SimVec2, b: SimVec2, u: SimVec2, v: SimVec2) -> bool {
        let raw = |w: SimVec2| (i128::from(w.x.raw() >> 16), i128::from(w.y.raw() >> 16));
        let ((ux, uy), (vx, vy)) = (raw(u), raw(v));
        let (dx, dy) = (vx - ux, vy - uy);
        let len = dx * dx + dy * dy;
        let scaled = |w: SimVec2| {
            let (wx, wy) = raw(w);
            let (px, py) = (wx - ux, wy - uy);
            let along = px * dx + py * dy;
            if along <= 0 {
                (px * px + py * py) * len
            } else if along >= len {
                ((wx - vx) * (wx - vx) + (wy - vy) * (wy - vy)) * len
            } else {
                let cross = px * dy - py * dx;
                cross * cross
            }
        };
        scaled(a) < scaled(b)
    }
}
