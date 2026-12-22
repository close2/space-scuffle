//! Open-arc engagement frontier, moving-target velocity lead, and spillover retargeting
//! (`MovementPipeline::Horizon`, plan `docs/plans/2026-11-28-unified-crowd-horizon.md` WP2 & WP7).
//!
//! # Responsibility
//! Computes where an out-of-range pursuer aims on the engagement frontier this tick:
//! - [`is_unpushable_by_obstacle`]: the hierarchical SC1 + SC2 push-priority block predicate read
//!   from the tick-start snapshot (`D-4`);
//! - [`SimWorld::frontier_aim`]: evaluates open engagement-ring arcs around a predicted moving
//!   target centre, filtering outer melee standby rows (`S22`), exempting lower-priority friendly
//!   bodies for heavy pushers (`S11`), preserving `AttackOrigin::Explicit` focus-fire snipes
//!   (`S14`), halting queued rear ranks behind full rings (`T1`), and spilling
//!   `AttackOrigin::Acquired` chases from saturated vanguard enemies onto adjacent open enemies
//!   within scan and leash range (`S02`, `S09`, `S20`, `B-192`), under the commitment rule of
//!   Amendment 7 (`D-H7a`, `D-H7b`; see `commits_to_current_target` and
//!   `spill_candidate_replaces`).
//! - The ring's terrain arcs come from the `terrain` submodule: located to one binary angle unit
//!   by bisection between the 24 lattice samples, with the pursuer's own bearing arc carved out
//!   when a free arc narrower than the sample pitch holds it, and a ring that terrain alone closes
//!   chased straight in rather than stood at (`D-H7f` rules 1–3, Amendment 8, B-266).
//! - A free arc of the ring that lies between terrain and a settled friend's shadow, and that the
//!   pursuer cannot walk into while that friend holds, is taken from the arcs offered: the
//!   `pocket` submodule (`D-H7h`, Amendment 9, B-268). Each body interval the ring builds is
//!   tagged with the settled friend that cast it, so the pocket's body is read, not searched.
//! - A body's shadow on a ground pursuer's ring is kept when the body stands on ground connected
//!   to the ring slot nearest it (`occupies_ring_ground`, `D-H7t`, Amendment 16, B-296), so a
//!   ring centred over a plateau keeps the shadows of the bodies at its foot.
//!
//! # How it fits
//! [`SimWorld::prepare_pursuit`] invokes [`SimWorld::frontier_aim`] once per out-of-range chase
//! when `contact.pipeline.runs_horizon()`. All positions, velocities, and engagement flags come
//! strictly from `self.movement.tick_start`, `self.movement.obstacles`, and
//! `self.movement.attacking_at_start`, preserving exact permutation invariance (`PermDiff == 0`).
//!
//! # Invariants
//! - Bodies across a cliff from the ring slot they overlap never shadow it (the cliff-separation
//!   invariant, D-5 item 2), measured from that slot, never from the target's centre.
//! - Zero floating-point operations: distances use `SimScalar` (Q32.32) and `i128`, bearings use
//!   `SimAngle` binary units, and arc complements use stack-backed [`FreeArcList`].
//! - `AttackOrigin::Explicit` never alters its target identity under any occlusion state.
//! - `AttackOrigin::Acquired` only switches to visible, weapon-valid enemies of at least equal
//!   `(threat, attack_target_priority, primary)` rank within `AcquireLeashRadius`, only while its
//!   current target's ring has no admissible open angle, and only to an enemy whose ring has one.

mod pocket;
mod terrain;

pub(crate) use pocket::PocketVerdict;
pub(crate) use terrain::CarvedArc;
use terrain::RingTerrain;

use super::concave::{
    blocking_interval, slot_point, wrap_binary_angle, ArcInterval, FreeArcList, FULL_TURN,
    HALF_TURN,
};
use super::contact::{contact_request, probe_permits};
use super::locomotion::{on_connected_ground, MotionEntry};
use super::math::{
    asin_half_angle, checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction,
    distance, squared_distance, within_distance,
};
use super::ring::{angle_from, disc_sweeps, RingWalk};
use super::tuning::{
    FRONTIER_AHEAD_SLACK, FRONTIER_ARC_ENDPOINT_MARGIN, FRONTIER_CHORD_BASE_PEN,
    FRONTIER_CHORD_BLOCKER_WEIGHT, FRONTIER_CHORD_END_MARGIN_DIV, FRONTIER_CHORD_TARGET_WEIGHT,
    FRONTIER_CHORD_WIDTH_FACTOR, FRONTIER_DIRECT_DIST_WEIGHT, FRONTIER_INNER_RING_CUTOFF,
    FRONTIER_KEPT_SLOT_BONUS, FRONTIER_KEPT_SLOT_TOL, FRONTIER_LEAD_DAMPING,
    FRONTIER_LEAD_DRIFT_FLOOR, FRONTIER_LEAD_MAX_TICKS, FRONTIER_MAX_CANDIDATES,
    FRONTIER_MELEE_OUTER_FACTOR, FRONTIER_MELEE_PACK_FACTOR, FRONTIER_MELEE_REACH_CUTOFF,
    FRONTIER_MELEE_RING_MARGIN, FRONTIER_MELEE_SLIDE_RING_RATIO, FRONTIER_MIN_CHORD_LEN,
    FRONTIER_MIN_RANGE_MARGIN, FRONTIER_POCKET_DEFICIT_DEN, FRONTIER_POCKET_DEFICIT_NUM,
    FRONTIER_POCKET_OPEN_UNITS, FRONTIER_POCKET_SPIKE_PENALTY, FRONTIER_POCKET_SPIKE_THRESHOLD,
    FRONTIER_RAD_DIVISOR, FRONTIER_RANGED_BAND_CUTOFF, FRONTIER_RANGED_OUTER_MARGIN,
    FRONTIER_RANGED_RING_MARGIN, FRONTIER_REVERSE_VEL_DIV, FRONTIER_REVERSE_VEL_PENALTY,
    FRONTIER_SIDE_PREF_DIV, FRONTIER_SKIRT_MAX_GAP, FRONTIER_SKIRT_MAX_STEP,
    FRONTIER_SKIRT_MIN_OFFSET, FRONTIER_SKIRT_MIN_TURN, FRONTIER_SKIRT_RADIUS_FACTOR,
    FRONTIER_SPILL_LEASH_SLACK, FRONTIER_SPILL_SCAN_MARGIN, FRONTIER_SPILL_SIDE_BONUS_MAX,
    FRONTIER_STANDBY_OFFSET, FRONTIER_STANDBY_PENALTY, FRONTIER_STICKINESS_BONUS,
    FRONTIER_TERRAIN_CHORD_PENALTY, FRONTIER_UNLEASHED_STANDBY_PENALTY, HORIZON_ARC_MARGIN_DEN,
    HORIZON_ARC_MARGIN_NUM,
};
use super::{AttackBand, MotionPolicy, MovementInvariant, MovementLayer, MovementMathError};
use crate::steering::SteeringObstacle;
use crate::SimWorld;
use sim_map::{Pathfinder, SimMap};
use sim_types::{AttackOrigin, CollisionClass, EntityId, PlayerId, SimAngle, SimScalar, SimVec2};

/// Acquisition priority tuple `(is_threat, attack_target_priority, primary_weapon_reaches)`.
type TargetRank = (bool, u8, bool);

/// Key identifying one per-tick cached target engagement ring in `MovementWorkspace`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrontierRingKey {
    target_id: EntityId,
    pred: SimVec2,
    r_eng: SimScalar,
    actor_r: SimScalar,
    terrain_r: SimScalar,
    layer: MovementLayer,
    class: CollisionClass,
    /// The pursuer's step class (plan `2026-12-10-cliff-walkers-and-jumpers` D-4): the ring's
    /// terrain samples are taken in it.
    step_class: sim_map::TerrainClass,
    owner: PlayerId,
    is_melee: bool,
    has_inner_ring: bool,
    ground: bool,
}

/// Cached spans of body and terrain shadow intervals for one [`FrontierRingKey`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrontierRingCacheEntry {
    key: FrontierRingKey,
    body_span: (usize, usize),
    terrain_span: (usize, usize),
    terrain_fault: Option<MovementMathError>,
}

/// Precomputed body ring shadow stored in `MovementWorkspace::frontier_ring_bodies`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CachedRingBody {
    /// Enemy blocker casting an unconditional shadow on the engagement ring.
    Enemy {
        /// Blocker entity id.
        id: EntityId,
        /// Blocked angular interval on `S^1`.
        interval: ArcInterval,
    },
    /// Friendly blocker filtered per chaser by `(push_priority, actor_dist, actor_id)`.
    Ally {
        /// Blocker entity id.
        id: EntityId,
        /// Blocker's push priority.
        prio: u8,
        /// Whether blocker was anchored at tick start.
        anchored: bool,
        /// Whether blocker holds ground unconditionally (`HoldPosition` / immobile).
        holds_ground: bool,
        /// Distance from blocker to `spec.pred`, world units.
        d_ek: SimScalar,
        /// Blocked angular interval on `S^1`.
        interval: ArcInterval,
        /// The blocker's `D-H7h` tag ([`seal_tag`]): its index in this tick's steering list of
        /// its collision class when it can seal a ring pocket.
        seal: Option<usize>,
    },
    /// Arithmetic fault recorded in deterministic grid order.
    Fault(MovementMathError),
}

impl CachedRingBody {
    /// The shadow this cached body casts for `query`'s pursuer, standing `actor_dist` from the
    /// ring's centre, with its `D-H7h` tag ([`seal_tag`]), or
    /// `None` when the pursuer sees through it: itself, a lower-priority friend that yields, or a
    /// friend neither fixed nor ahead of it (the per-chaser filter of `push_body_ring_shadow`).
    ///
    /// # Errors
    /// The arithmetic fault recorded when the ring was cached.
    fn shadow_for(
        &self,
        query: &FrontierQuery,
        actor_dist: SimScalar,
    ) -> Result<Option<(ArcInterval, Option<usize>)>, MovementMathError> {
        match *self {
            Self::Fault(err) => Err(err),
            Self::Enemy { id, interval } => Ok((id != query.entry.id).then_some((interval, None))),
            Self::Ally {
                id,
                prio,
                anchored,
                holds_ground,
                d_ek,
                interval,
                seal,
            } => {
                let actor_prio = query.entry.push_priority;
                if id == query.entry.id || (actor_prio > prio && !holds_ground) {
                    return Ok(None);
                }
                let fixed = if !anchored {
                    prio > actor_prio
                } else if holds_ground {
                    true
                } else {
                    prio >= actor_prio
                };
                let ahead = d_ek.saturating_add(FRONTIER_AHEAD_SLACK) < actor_dist
                    || ((d_ek - actor_dist).abs() <= FRONTIER_AHEAD_SLACK && id < query.entry.id);
                Ok((fixed || ahead).then_some((interval, seal)))
            }
        }
    }
}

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
    /// Every reachable candidate's ring is saturated and the pursuer is at standby or behind a
    /// standing ally queue.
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
    /// Pursuer's tick-start achieved velocity, in world units per tick (`T1` continuity).
    pub prev_velocity: SimVec2,
    /// Lateral preference from `MovementMemory::side_pref` (`[-1024, 1024]`).
    pub side_pref: i16,
}

#[derive(Clone, Copy, Default)]
struct TargetSpec {
    id: EntityId,
    pos: SimVec2,
    pred: SimVec2,
    r_eng: SimScalar,
    inner_ring: Option<SimScalar>,
    is_melee: bool,
    ground: bool,
    foundation: bool,
}

#[derive(Clone, Copy)]
enum EvalKind {
    Open {
        straight: bool,
        unoccluded_direct: bool,
    },
    Standby {
        straight: bool,
        stand_now: bool,
    },
}

#[derive(Clone, Copy)]
struct EvaluatedTarget {
    id: EntityId,
    aim_point: SimVec2,
    ring_point: SimVec2,
    kind: EvalKind,
    score_raw: i128,
}

impl EvaluatedTarget {
    const fn is_open(self) -> bool {
        matches!(self.kind, EvalKind::Open { .. })
    }

    const fn is_unoccluded_direct(self) -> bool {
        matches!(
            self.kind,
            EvalKind::Open {
                unoccluded_direct: true,
                ..
            }
        )
    }
}

#[derive(Clone, Copy)]
struct FrontierTables<'a> {
    map: &'a SimMap,
    grid: &'a super::grid::BodyGrid,
    obstacles: &'a [SteeringObstacle],
    largest_radius: SimScalar,
    attacking_at_start: &'a [(EntityId, AttackBand)],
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
    let req = contact_request(policy.step_class, point, policy.terrain_radius());
    pathfinder.segment_is_passable(map, &req, point, point)
}

/// Clamped engagement-ring radius `r_eng` inside `[max(r_u + r_e + 0.02, min + 0.04), max]`.
fn engagement_ring_radius(
    actor_radius: SimScalar,
    target_radius: SimScalar,
    band_min: i128,
    band_max: i128,
) -> Result<SimScalar, MovementMathError> {
    let max_s = SimScalar::from_raw(
        i64::try_from(band_max).map_err(|_| MovementMathError::Unrepresentable)?,
    );
    let min_s = SimScalar::from_raw(
        i64::try_from(band_min.max(0)).map_err(|_| MovementMathError::Unrepresentable)?,
    );
    let margin = if max_s >= FRONTIER_RANGED_BAND_CUTOFF {
        FRONTIER_RANGED_RING_MARGIN
    } else {
        FRONTIER_MELEE_RING_MARGIN
    };
    let touch_floor = actor_radius
        .saturating_add(target_radius)
        .saturating_add(FRONTIER_RANGED_RING_MARGIN);
    let min_floor = if band_min > 0 {
        min_s.saturating_add(FRONTIER_MIN_RANGE_MARGIN)
    } else {
        SimScalar::ZERO
    };
    Ok(max_s
        .saturating_sub(margin)
        .max(touch_floor)
        .max(min_floor)
        .min(max_s))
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
) -> Result<SimVec2, MovementMathError> {
    if actor_speed <= SimScalar::ZERO
        || within_distance(
            target_vel,
            SimVec2::ZERO,
            i128::from(FRONTIER_LEAD_DRIFT_FLOOR.raw()),
        )
    {
        return Ok(target_pos);
    }
    let sep = distance(actor_pos, target_pos)?;
    if sep <= SimScalar::EPSILON {
        return Ok(target_pos);
    }
    let u = direction(target_pos, actor_pos)?;
    let rad_v = checked_dot(target_vel, u)?;
    let eff_vel = if rad_v < SimScalar::ZERO {
        if r_eng >= FRONTIER_RANGED_BAND_CUTOFF {
            return Ok(target_pos);
        }
        checked_vec_sub(target_vel, checked_vec_scale(u, rad_v)?)?
    } else {
        target_vel
    };
    if within_distance(
        eff_vel,
        SimVec2::ZERO,
        i128::from(FRONTIER_LEAD_DRIFT_FLOOR.raw()),
    ) {
        return Ok(target_pos);
    }
    let gap = sep.saturating_sub(r_eng).max(SimScalar::ZERO);
    let ticks =
        (gap / actor_speed).clamp(SimScalar::ZERO, FRONTIER_LEAD_MAX_TICKS) * FRONTIER_LEAD_DAMPING;
    let offset = checked_vec_scale(eff_vel, ticks)?;
    let pred = checked_vec_add(target_pos, offset)?;
    if !target_policy.contains(map, pred) {
        return Ok(target_pos);
    }
    if target_policy.layer == MovementLayer::Ground
        && !probe_permits(map, pathfinder, target_policy, target_pos, pred)
    {
        return Ok(target_pos);
    }
    Ok(pred)
}

/// Whether a friend whose radius sum with the pursuer is `r_sum` shadows `spec`'s ring with the
/// melee packing chord (a small melee ring with no inner ring: friends pack along it closer than
/// their discs allow) rather than with its disc's exact shadow ([`blocking_interval`]).
fn packs_melee_chord(spec: &TargetSpec, r_sum: SimScalar) -> bool {
    spec.is_melee && spec.inner_ring.is_none() && spec.r_eng < r_sum * SimScalar::from_i32(2)
}

/// The `D-H7h` tag of a friend's ring shadow: the friend's steering-list `index` when it can
/// seal a pocket, a settled friend ([`SteeringObstacle::anchored`]) casting its disc's shadow;
/// `None` for a friend that walks or yields, and for a melee packing chord, which already
/// presumes pursuers press in beside the friend (`pocket` module).
fn seal_tag(
    spec: &TargetSpec,
    actor_r: SimScalar,
    body: &SteeringObstacle,
    index: usize,
) -> Option<usize> {
    (body.anchored && !packs_melee_chord(spec, actor_r.saturating_add(body.radius)))
        .then_some(index)
}

/// Rule `D-H7t` (plan `2026-11-28-unified-crowd-horizon` Amendment 16, §20.3): whether a ground
/// `body` whose shadow falls on `spec`'s engagement ring occupies it, that is, stands on ground
/// connected to the ring slot nearest it ([`slot_point`] at the body's bearing from the ring's
/// centre, which is also the centre of its shadow).
///
/// A ring shadow says that a pursuer cannot stand at those ring points because a body is there.
/// That holds when a pursuer at the slot would touch the body, whatever level the target's centre
/// is on; a body across a cliff from the slot (on high ground above a low-ground slot, or below a
/// slot on a plateau) never touches a pursuer standing there, so its shadow stays out: the
/// cliff-separation invariant (D-5 item 2: units across a cliff edge never shadow or push each
/// other). The rule replaced a test against the target's centre (or, for a foundation's ring,
/// the pursuer), which dropped every body below a ring centred over a plateau, so the ring read
/// free where the steering and contact rules keep it shut (B-296). For a target on its
/// pursuers' ground the two tests agree.
///
/// Integer only and allocation-free; it depends only on `spec` and `body`, both already in the
/// ring cache's key and entry, so the cache stays exact.
fn occupies_ring_ground(
    map: &SimMap,
    spec: &TargetSpec,
    body: &SteeringObstacle,
) -> Result<bool, MovementMathError> {
    let slot = slot_point(spec.pred, spec.r_eng, angle_from(spec.pred, body.pos))?;
    Ok(on_connected_ground(map, body.step_class, slot, body.pos))
}

/// Computes the ring shadow interval of a friendly `body` on `spec.r_eng`, if within radial band.
fn compute_ally_ring_interval(
    spec: &TargetSpec,
    actor_r: SimScalar,
    body: &SteeringObstacle,
    d_ek: SimScalar,
) -> Result<Option<ArcInterval>, MovementMathError> {
    let r_sum = actor_r.saturating_add(body.radius);
    let radial_off = d_ek - spec.r_eng;
    let outer_lim = if spec.is_melee {
        r_sum * FRONTIER_MELEE_OUTER_FACTOR
    } else {
        r_sum.saturating_add(FRONTIER_RANGED_OUTER_MARGIN)
    };
    let inner_lim = if spec.is_melee {
        FRONTIER_INNER_RING_CUTOFF
    } else {
        r_sum.saturating_add(FRONTIER_RANGED_OUTER_MARGIN)
    };
    if radial_off < -inner_lim || radial_off > outer_lim {
        return Ok(None);
    }
    if packs_melee_chord(spec, r_sum) {
        let centre = angle_from(spec.pred, body.pos);
        let eff_chord = if spec.r_eng >= r_sum * FRONTIER_MELEE_SLIDE_RING_RATIO {
            r_sum * FRONTIER_MELEE_PACK_FACTOR
        } else {
            r_sum
        };
        let half_chord =
            asin_half_angle(eff_chord, spec.r_eng.saturating_mul(SimScalar::from_i32(2)))?;
        let half = half_chord.saturating_mul(2).min(HALF_TURN);
        Ok(Some(ArcInterval { centre, half }))
    } else {
        blocking_interval(
            spec.pred,
            spec.r_eng,
            actor_r.saturating_add(FRONTIER_RANGED_RING_MARGIN),
            body.pos,
            body.radius,
        )
    }
}

/// Appends the ring shadow cast by `body` (index `index` of this tick's steering list) onto
/// `spec.r_eng` around `spec.pred`, if any, and its `D-H7h` tag ([`seal_tag`]) to `tags`. For a
/// ground pursuer the shadow is kept only when the body occupies the ring's ground there (rule
/// `D-H7t`, [`occupies_ring_ground`]: on ground connected to the ring slot nearest it), so bodies
/// across a cliff from the ring never shadow it and bodies at its foot always do.
#[expect(
    clippy::too_many_arguments,
    reason = "borrows the disjoint snapshot tables and the two parallel output buffers"
)]
fn push_body_ring_shadow(
    map: &SimMap,
    attacking_at_start: &[(EntityId, AttackBand)],
    query: &FrontierQuery,
    spec: &TargetSpec,
    actor_dist: SimScalar,
    (index, body): (usize, &SteeringObstacle),
    intervals: &mut Vec<ArcInterval>,
    tags: &mut Vec<Option<usize>>,
) -> Result<(), MovementMathError> {
    let policy = query.entry.policy;
    let actor_r = policy.radius;
    if body.id == query.entry.id || body.id == spec.id {
        return Ok(());
    }
    if body.owner != query.owner {
        if let Some(iv) = blocking_interval(
            spec.pred,
            spec.r_eng,
            actor_r.saturating_add(FRONTIER_RANGED_RING_MARGIN),
            body.pos,
            body.radius,
        )? {
            if policy.layer != MovementLayer::Ground || occupies_ring_ground(map, spec, body)? {
                intervals.push(iv);
                tags.push(None);
            }
        }
        return Ok(());
    }
    if query.entry.push_priority > body.push_priority
        && !obstacle_holds_ground(body, attacking_at_start)
    {
        return Ok(());
    }
    let d_ek = distance(body.pos, spec.pred)?;
    let fixed = is_unpushable_by_obstacle(
        body,
        attacking_at_start,
        query.owner,
        query.entry.push_priority,
    );
    let ahead = d_ek.saturating_add(FRONTIER_AHEAD_SLACK) < actor_dist
        || ((d_ek - actor_dist).abs() <= FRONTIER_AHEAD_SLACK && body.id < query.entry.id);
    if !(fixed || ahead) {
        return Ok(());
    }
    if let Some(iv) = compute_ally_ring_interval(spec, actor_r, body, d_ek)? {
        if policy.layer != MovementLayer::Ground || occupies_ring_ground(map, spec, body)? {
            intervals.push(iv);
            tags.push(seal_tag(spec, actor_r, body, index));
        }
    }
    Ok(())
}

/// A ring's free arcs and where its terrain intervals begin in the interval buffer they were
/// computed from (the bodies' intervals come first), so `D-H7f` rule 3 can ask whether the
/// terrain alone closes the ring ([`terrain::terrain_alone_closes`]); and the ring's slot in
/// this tick's ring cache, `None` when it was computed without the cache.
struct RingArcs {
    free: FreeArcList,
    terrain_from: usize,
    slot: Option<usize>,
}

/// Computes open engagement-ring arcs around `spec.pred` directly without consulting the cache.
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
    tags: &mut Vec<Option<usize>>,
    arc_scratch: &mut Vec<(u32, u32)>,
) -> Result<RingArcs, MovementMathError> {
    intervals.clear();
    tags.clear();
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
                (idx, &obstacles[idx]),
                intervals,
                tags,
            ) {
                fault = Some(err);
            }
        }
    });
    if let Some(err) = fault {
        return Err(err);
    }
    let ref_pt = if spec.foundation {
        query.position
    } else {
        spec.pred
    };
    let ring = RingTerrain {
        map,
        policy,
        spec,
        ref_pt,
    };
    let terrain_from = intervals.len();
    ring.append_blocked_arcs(pathfinder, intervals)?;
    let bearing = angle_from(spec.pred, query.position);
    if terrain::covers(&intervals[terrain_from..], bearing) {
        if let Some(arc) = ring.locate_bearing_arc(pathfinder, bearing)? {
            terrain::carve_free_arc(intervals, terrain_from, arc);
        }
    }
    Ok(RingArcs {
        free: FreeArcList::subtract_intervals(intervals, arc_scratch),
        terrain_from,
        slot: None,
    })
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
    if seg_len <= FRONTIER_MIN_CHORD_LEN {
        return Ok(SimScalar::ZERO);
    }
    let dir = SimVec2::new(seg.x / seg_len, seg.y / seg_len);
    let mid = checked_vec_add(query.position, checked_vec_scale(seg, SimScalar::HALF)?)?;
    let span =
        seg_len * SimScalar::HALF + query.entry.policy.radius + largest_radius + SimScalar::HALF;
    let margin_end = seg_len / FRONTIER_CHORD_END_MARGIN_DIV;
    let mut cost = SimScalar::ZERO;
    let mut fault: Option<MovementMathError> = None;

    // PERFORMANCE RATIONALE:
    // Why: `grid.for_each_near(mid, span)` visits every body inside the bounding square of the
    //      chord `[query.position, ring_pt]` (~150 bodies in 400-unit crowds); running a multi-cell
    //      Bresenham walk (`on_connected_ground`) and `isqrt` (`distance`) before testing whether a
    //      body lies inside the narrow chord tube cost 18.5 B Ir in `67 casters, 400`.
    // What: Filter by `along` projection and squared perpendicular distance (`within_distance`) in
    //       O(1) first, calling `distance` and `on_connected_ground` only on bodies inside the tube.
    // Trade-off: None — bit-for-bit identical occlusion score with >95% fewer Bresenham walks.
    grid.for_each_near(mid, span, |idx| {
        if fault.is_some() {
            return;
        }
        let other = &obstacles[idx];
        if other.id == query.entry.id
            || !is_unpushable_by_obstacle(
                other,
                attacking_at_start,
                query.owner,
                query.entry.push_priority,
            )
        {
            return;
        }
        let calc = (|| -> Result<Option<SimScalar>, MovementMathError> {
            let rel = checked_vec_sub(other.pos, query.position)?;
            let along = checked_dot(rel, dir)?;
            if along <= margin_end || along >= seg_len - margin_end {
                return Ok(None);
            }
            let r_sum = query.entry.policy.radius.saturating_add(other.radius);
            let thresh = r_sum * FRONTIER_CHORD_WIDTH_FACTOR;
            if thresh <= SimScalar::ZERO {
                return Ok(None);
            }
            let proj = checked_vec_add(query.position, checked_vec_scale(dir, along)?)?;
            if !within_distance(other.pos, proj, i128::from(thresh.raw())) {
                return Ok(None);
            }
            let perp = distance(other.pos, proj)?;
            if perp < thresh
                && (query.entry.policy.layer != MovementLayer::Ground
                    || on_connected_ground(
                        map,
                        query.entry.policy.step_class.max(other.step_class),
                        query.position,
                        other.pos,
                    ))
            {
                let pen = SimScalar::ONE - perp / thresh;
                let weight = if other.id == target_id {
                    FRONTIER_CHORD_TARGET_WEIGHT
                } else {
                    FRONTIER_CHORD_BLOCKER_WEIGHT
                };
                Ok(Some(weight * r_sum * (FRONTIER_CHORD_BASE_PEN + pen)))
            } else {
                Ok(None)
            }
        })();
        match calc {
            Ok(Some(add)) => cost = cost.saturating_add(add),
            Ok(None) => {}
            Err(err) => fault = Some(err),
        }
    });
    if let Some(err) = fault {
        return Err(err);
    }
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
        || spec.inner_ring.is_some()
        || turn.unsigned_abs() <= FRONTIER_SKIRT_MIN_TURN
        || actor_dist >= spec.r_eng.saturating_add(FRONTIER_SKIRT_MAX_GAP)
    {
        return ring_pt;
    }
    let clamped_step = turn.unsigned_abs().min(FRONTIER_SKIRT_MAX_STEP);
    let step_ang = if turn > 0 {
        SimAngle::from_raw(bearing.raw().wrapping_add(clamped_step))
    } else {
        SimAngle::from_raw(bearing.raw().wrapping_sub(clamped_step))
    };
    let outer = spec
        .r_eng
        .saturating_add(policy.radius * FRONTIER_SKIRT_RADIUS_FACTOR);
    let skirt_r = actor_dist
        .min(outer)
        .max(spec.r_eng.saturating_add(FRONTIER_SKIRT_MIN_OFFSET));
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
    if free_arcs.total_free_units() < FULL_TURN {
        if let Some((_, slot_pt)) = query.kept_slot.filter(|&(t, _)| t == spec.id) {
            let kept_ang = angle_from(spec.pred, slot_pt);
            if free_arcs.contains_angle(kept_ang) && len < out.len() {
                out[len] = kept_ang;
                len += 1;
            }
        }
    }
    for arc in free_arcs.as_slice() {
        if arc.width() >= FULL_TURN {
            break;
        }
        let margin = FRONTIER_ARC_ENDPOINT_MARGIN
            .min((arc.width() - 1) * HORIZON_ARC_MARGIN_NUM / HORIZON_ARC_MARGIN_DEN);
        let lo = wrap_binary_angle(arc.start + margin);
        let hi = wrap_binary_angle(arc.end - 1 - margin);
        for endpoint in [lo, hi] {
            if len < out.len() {
                out[len] = endpoint;
                len += 1;
            }
        }
        if spec.foundation && len < out.len() {
            out[len] = wrap_binary_angle(u32::midpoint(arc.start, arc.end));
            len += 1;
        }
    }
    len
}

/// Builds a lazy [`RingWalk`] when `own_pt` fits on ground near walls, so slots behind a plugged
/// corridor (`corridor`, `deep-queue`) are rejected just like `RingAim` in `ring.rs`.
fn maybe_ring_walk(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    bearing: SimAngle,
    own_pt: SimVec2,
) -> Option<RingWalk> {
    let policy = query.entry.policy;
    if spec.foundation
        || policy.layer != MovementLayer::Ground
        || pathfinder.is_clear_within_in(
            policy.step_class,
            map,
            spec.pred,
            spec.r_eng.saturating_add(policy.terrain_radius()),
        )
        || !disc_sweeps(map, pathfinder, policy, own_pt, own_pt)
    {
        return None;
    }
    Some(RingWalk::new(spec.pred, spec.r_eng, bearing, policy.radius))
}

/// Builds the fallback standby evaluation when every reachable angle on `spec`'s ring is full.
fn standby_target_eval(
    query: &FrontierQuery,
    spec: &TargetSpec,
    bearing: SimAngle,
    hyst: SimScalar,
) -> Result<EvaluatedTarget, MovementMathError> {
    let standby_r = spec
        .r_eng
        .saturating_add(query.entry.policy.radius * SimScalar::from_i32(2))
        .saturating_add(FRONTIER_STANDBY_OFFSET);
    let stand_pt = slot_point(spec.pred, standby_r, bearing)?;
    let standby_score =
        i128::from((distance(query.position, stand_pt)? + FRONTIER_STANDBY_PENALTY - hyst).raw());
    Ok(EvaluatedTarget {
        id: spec.id,
        aim_point: stand_pt,
        ring_point: stand_pt,
        kind: EvalKind::Standby {
            straight: false,
            stand_now: true,
        },
        score_raw: standby_score,
    })
}

#[derive(Clone, Copy)]
struct TargetScoringContext {
    bearing: SimAngle,
    hyst: SimScalar,
    pocket_pen: SimScalar,
}

#[derive(Clone, Copy, Default)]
struct BaseCandidate {
    base_raw: i128,
    orig_idx: usize,
    cand_ang: SimAngle,
    ring_pt: SimVec2,
    base_score: SimScalar,
    terrain_clear: bool,
}

/// Penalty added to `base_score` when `[query.position, ring_pt]` opposes `query.prev_velocity`.
fn velocity_reversal_penalty(
    query: &FrontierQuery,
    ring_pt: SimVec2,
    direct_d: SimScalar,
) -> Result<SimScalar, MovementMathError> {
    let prev_spd = distance(query.prev_velocity, SimVec2::ZERO)?;
    if prev_spd <= query.entry.step / FRONTIER_REVERSE_VEL_DIV || direct_d <= SimScalar::EPSILON {
        return Ok(SimScalar::ZERO);
    }
    let chord = checked_vec_sub(ring_pt, query.position)?;
    let align = checked_dot(chord, query.prev_velocity)?;
    let thresh = -(direct_d * prev_spd / FRONTIER_REVERSE_VEL_DIV);
    Ok(if align < thresh {
        FRONTIER_REVERSE_VEL_PENALTY
    } else {
        SimScalar::ZERO
    })
}

/// Computes the cheap geometric lower-bound score (excluding non-negative `occ + pocket_spike`)
/// for `cand_ang` if `ring_pt` is inside leash and walkable.
fn prefilter_candidate_angle(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    ctx: TargetScoringContext,
    orig_idx: usize,
    cand_ang: SimAngle,
) -> Result<Option<BaseCandidate>, MovementMathError> {
    let policy = query.entry.policy;
    let ring_pt = slot_point(spec.pred, spec.r_eng, cand_ang)?;
    let leashed = query
        .leash
        .is_none_or(|(origin, limit)| within_distance(origin, ring_pt, i128::from(limit.raw())));
    if !leashed || !disc_fits_at(map, pathfinder, policy, ring_pt) {
        return Ok(None);
    }
    let direct_d = distance(query.position, ring_pt)?;
    let turn = ctx.bearing.diff(cand_ang);
    let arc_rad = SimScalar::from_i32(i32::from(turn.unsigned_abs())) / FRONTIER_RAD_DIVISOR;
    let terrain_clear = policy.layer != MovementLayer::Ground
        || policy.permits_segment(map, query.position, ring_pt);
    let terrain_pen = if terrain_clear {
        SimScalar::ZERO
    } else {
        FRONTIER_TERRAIN_CHORD_PENALTY
    };
    let rev_pen = velocity_reversal_penalty(query, ring_pt, direct_d)?;
    let side_bonus = SimScalar::from_i32(i32::from(query.side_pref) * i32::from(turn.signum()))
        / FRONTIER_SIDE_PREF_DIV;
    let kept_bonus = if query.kept_slot.is_some_and(|(t, p)| {
        t == spec.id
            && angle_from(spec.pred, p).diff(cand_ang).unsigned_abs() <= FRONTIER_KEPT_SLOT_TOL
    }) {
        FRONTIER_KEPT_SLOT_BONUS
    } else {
        SimScalar::ZERO
    };
    let base_score = direct_d * FRONTIER_DIRECT_DIST_WEIGHT
        + (arc_rad * spec.r_eng) * SimScalar::HALF
        + ctx.pocket_pen
        + terrain_pen
        + rev_pen
        - ctx.hyst
        - kept_bonus
        - side_bonus;
    Ok(Some(BaseCandidate {
        base_raw: i128::from(base_score.raw()),
        orig_idx,
        cand_ang,
        ring_pt,
        base_score,
        terrain_clear,
    }))
}

/// Selects the lowest-cost `(score_raw, BaseCandidate, occ)` using exact lower-bound pruning.
// PERFORMANCE RATIONALE:
// Why: Evaluating `chord_occlusion_cost` across up to 40+ ring endpoints per spillover target
//      performed millions of spatial-grid body-chord `isqrt` tests per tick in 400-unit clashes.
// What: Compute `base_score` (all terms except `occ + pocket_spike`, both >= 0) first on a fixed
//      stack array, sort by `(base_raw, orig_idx)`, and stop as soon as `base_raw >= best_raw` —
//      when the direct bearing has zero chord occlusion, all remaining endpoints prune on step 1.
// Trade-off: Sorting up to 98 stack records to skip 95%+ of spatial-grid chord scans while
//      returning the exact same minimum score and tie-break order.
fn find_best_open_candidate(
    tables: FrontierTables<'_>,
    pathfinder: &mut Pathfinder,
    query: &FrontierQuery,
    spec: &TargetSpec,
    ctx: TargetScoringContext,
    own_pt: SimVec2,
    cands: &[SimAngle],
) -> Result<Option<(i128, BaseCandidate, SimScalar)>, MovementMathError> {
    let mut base_cands = [BaseCandidate::default(); 98];
    let mut valid_len = 0_usize;
    for (idx, &cand_ang) in cands.iter().enumerate() {
        if let Some(bc) =
            prefilter_candidate_angle(tables.map, pathfinder, query, spec, ctx, idx, cand_ang)?
        {
            base_cands[valid_len] = bc;
            valid_len += 1;
        }
    }
    base_cands[..valid_len].sort_unstable_by_key(|c| (c.base_raw, c.orig_idx));
    let mut ring_walk = maybe_ring_walk(tables.map, pathfinder, query, spec, ctx.bearing, own_pt);

    let mut best_open: Option<(i128, usize, BaseCandidate, SimScalar)> = None;
    for &bc in &base_cands[..valid_len] {
        if let Some((best_raw, best_idx, _, _)) = best_open {
            if bc.base_raw > best_raw || (bc.base_raw == best_raw && bc.orig_idx > best_idx) {
                break;
            }
        }
        if let Some(rw) = ring_walk.as_mut() {
            let turn = i32::from(ctx.bearing.diff(bc.cand_ang));
            if !rw.reaches(turn, tables.map, pathfinder, query.entry.policy)? {
                continue;
            }
        }
        let occ = if spec.is_melee || query.origin == AttackOrigin::Acquired {
            chord_occlusion_cost(tables, query, spec.id, bc.ring_pt)?
        } else {
            SimScalar::ZERO
        };
        let pocket_spike = if spec.is_melee
            && query.origin == AttackOrigin::Acquired
            && occ > FRONTIER_POCKET_SPIKE_THRESHOLD
        {
            FRONTIER_POCKET_SPIKE_PENALTY
        } else {
            SimScalar::ZERO
        };
        let total_raw = i128::from((bc.base_score + occ + pocket_spike).raw());
        let beats =
            best_open.is_none_or(|(b_raw, b_idx, _, _)| (total_raw, bc.orig_idx) < (b_raw, b_idx));
        if beats {
            best_open = Some((total_raw, bc.orig_idx, bc, occ));
        }
    }
    Ok(best_open.map(|(raw, _, bc, occ)| (raw, bc, occ)))
}

/// Scores open-arc candidates on `spec` with exact lower-bound pruning (`WP7`) and falls back to
/// [`standby_target_eval`] when `free_arcs` has no admissible angle.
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
    if spec.id == query.current_target && !own_leashed && free_arcs.contains_angle(bearing) {
        return Ok(EvaluatedTarget {
            id: spec.id,
            aim_point: spec.pos,
            ring_point: own_pt,
            kind: EvalKind::Standby {
                straight: true,
                stand_now: false,
            },
            score_raw: i128::from(
                (distance(query.position, own_pt)? + FRONTIER_UNLEASHED_STANDBY_PENALTY).raw(),
            ),
        });
    }
    let actor_dist = distance(query.position, spec.pred)?;
    let hyst = if spec.id == query.current_target {
        FRONTIER_STICKINESS_BONUS
    } else {
        SimScalar::ZERO
    };
    let open_units = free_arcs.total_free_units();
    let pocket_pen =
        if query.origin == AttackOrigin::Acquired && open_units < FRONTIER_POCKET_OPEN_UNITS {
            let deficit = i32::try_from(FRONTIER_POCKET_OPEN_UNITS - open_units)
                .map_err(|_| MovementMathError::Unrepresentable)?;
            let open_i32 = i32::try_from(FRONTIER_POCKET_OPEN_UNITS)
                .map_err(|_| MovementMathError::Unrepresentable)?;
            let denom = FRONTIER_POCKET_DEFICIT_DEN * open_i32;
            SimScalar::from_i32(FRONTIER_POCKET_DEFICIT_NUM) * SimScalar::from_i32(deficit)
                / SimScalar::from_i32(denom)
        } else {
            SimScalar::ZERO
        };
    let ctx = TargetScoringContext {
        bearing,
        hyst,
        pocket_pen,
    };
    let mut cands = [SimAngle::ZERO; 98];
    let cand_len = build_candidate_angles(query, spec, bearing, free_arcs, &mut cands);
    if let Some((score_raw, bc, occ)) = find_best_open_candidate(
        tables,
        pathfinder,
        query,
        spec,
        ctx,
        own_pt,
        &cands[..cand_len],
    )? {
        let aim_point = melee_skirt_aim(
            tables.map,
            pathfinder,
            query.entry.policy,
            spec,
            actor_dist,
            (bearing, bc.cand_ang),
            bc.ring_pt,
        );
        let straight = bc.cand_ang == bearing && aim_point == bc.ring_pt;
        let unoccluded_direct = straight
            && occ == SimScalar::ZERO
            && bc.terrain_clear
            && open_units >= FRONTIER_POCKET_OPEN_UNITS;
        return Ok(EvaluatedTarget {
            id: spec.id,
            aim_point,
            ring_point: bc.ring_pt,
            kind: EvalKind::Open {
                straight,
                unoccluded_direct,
            },
            score_raw,
        });
    }
    standby_target_eval(query, spec, bearing, hyst)
}

/// `D-H7f` rule 3 (plan `2026-11-28-unified-crowd-horizon` Amendment 8): terrain alone never
/// makes a stand. When `eval` tells the pursuer to stand ([`standby_target_eval`]) and the ring's
/// terrain intervals `terrain` alone leave it no free angle (a corridor narrower than the ring
/// whose bearing point lies in the wall, so rule 2 could not carve its arc), the pursuer chases
/// straight in at its target, as `Solver`'s ring rule does when its bearing point is not
/// admissible. A stand is kept for a ring that bodies fill. The chase stays a standby evaluation
/// (not open), so an `Acquired` pursuer may still spill to an open ring and the score is kept.
fn chase_when_terrain_closes(
    eval: EvaluatedTarget,
    query: &FrontierQuery,
    spec: &TargetSpec,
    terrain: &[ArcInterval],
    arc_scratch: &mut Vec<(u32, u32)>,
) -> Result<EvaluatedTarget, MovementMathError> {
    let stands = matches!(
        eval.kind,
        EvalKind::Standby {
            stand_now: true,
            ..
        }
    );
    if !stands || !terrain::terrain_alone_closes(terrain, arc_scratch) {
        return Ok(eval);
    }
    let bearing = angle_from(spec.pred, query.position);
    Ok(EvaluatedTarget {
        id: spec.id,
        aim_point: spec.pos,
        ring_point: slot_point(spec.pred, spec.r_eng, bearing)?,
        kind: EvalKind::Standby {
            straight: true,
            stand_now: false,
        },
        score_raw: eval.score_raw,
    })
}

/// Whether a pursuer keeps its current target without evaluating any spill-over candidate
/// (plan `2026-11-28-unified-crowd-horizon` Amendment 7, `D-H7a`).
///
/// SC2 keeps an automatically chosen target "until it ceases being a valid target …,
/// leaves the weapon range or a higher-priority target enters the weapon range" (Liquipedia,
/// *Automatic Targeting*, quoted in `docs/evidence/2026-11-05-sc2-deviation-fixes.md` §4.1), and
/// Phase 4's B-9 rule implements that. Horizon's spill-over (B-192's fix) is a recorded deviation
/// that lets an `Acquired` chaser leave a target whose engagement ring is full; this rule narrows
/// it to exactly that case. An `Explicit` order never spills (`S14`), and an `Acquired` chaser
/// keeps its target while `current`, the frontier's evaluation of that target, found an
/// admissible open angle on its ring ([`EvalKind::Open`]), however another enemy would score.
const fn commits_to_current_target(origin: AttackOrigin, current: EvaluatedTarget) -> bool {
    matches!(origin, AttackOrigin::Explicit) || current.is_open()
}

/// Whether the spill-over candidate `cand` replaces `best`, the evaluation chosen so far, which
/// starts as the current target's own (`Standby`) evaluation (plan
/// `2026-11-28-unified-crowd-horizon` Amendment 7, `D-H7b`).
///
/// Only a candidate whose ring has an admissible open angle replaces anything: a full ring never
/// replaces a full ring, so a queued unit is not moved between two saturated targets by their
/// standby scores. Among open candidates the lower score wins, ties broken by the lower id.
fn spill_candidate_replaces(best: EvaluatedTarget, cand: EvaluatedTarget) -> bool {
    cand.is_open() && (!best.is_open() || (cand.score_raw, cand.id) < (best.score_raw, best.id))
}

/// The frontier's retained buffers, taken from `MovementWorkspace` for one
/// [`SimWorld::frontier_aim`] and given back when it returns: the ring's blocked intervals (the
/// bodies' first, then the terrain's), the `D-H7h` tag of each body interval, and the overflow
/// segment buffer of [`FreeArcList::subtract_intervals`].
struct RingScratch {
    intervals: Vec<ArcInterval>,
    tags: Vec<Option<usize>>,
    arcs: Vec<(u32, u32)>,
}

impl SimWorld {
    /// Takes the frontier's retained buffers out of the workspace (no allocation).
    fn take_ring_scratch(&mut self) -> RingScratch {
        RingScratch {
            intervals: std::mem::take(&mut self.movement.ring_intervals),
            tags: std::mem::take(&mut self.movement.ring_body_tags),
            arcs: std::mem::take(&mut self.movement.arc_scratch),
        }
    }

    /// Gives the frontier's buffers back to the workspace, keeping their capacity.
    fn restore_ring_scratch(&mut self, scratch: RingScratch) {
        self.movement.ring_intervals = scratch.intervals;
        self.movement.ring_body_tags = scratch.tags;
        self.movement.arc_scratch = scratch.arcs;
    }

    /// Converts a winning [`EvaluatedTarget`] into the public [`FrontierAim`] decision.
    fn finish_frontier_aim(current_target: EntityId, chosen: EvaluatedTarget) -> FrontierAim {
        match chosen.kind {
            EvalKind::Standby {
                straight,
                stand_now,
            } => {
                if straight {
                    FrontierAim::Straight {
                        target: current_target,
                        ring_point: chosen.ring_point,
                    }
                } else if stand_now {
                    FrontierAim::Stand {
                        target: current_target,
                    }
                } else {
                    FrontierAim::Gap {
                        target: current_target,
                        aim_point: chosen.aim_point,
                        ring_point: chosen.ring_point,
                    }
                }
            }
            EvalKind::Open { straight, .. } => {
                if straight {
                    FrontierAim::Straight {
                        target: chosen.id,
                        ring_point: chosen.ring_point,
                    }
                } else {
                    FrontierAim::Gap {
                        target: chosen.id,
                        aim_point: chosen.aim_point,
                        ring_point: chosen.ring_point,
                    }
                }
            }
        }
    }

    /// Computes or retrieves cached open engagement-ring arcs for `(query, spec)` this tick.
    // PERFORMANCE RATIONALE:
    // Why: In Battles 26–29 and 400-unit clashes, dozens of friendly chasers evaluate the exact
    //      same enemy's engagement ring on the same tick; scanning 24 `disc_fits_at` terrain probes
    //      and `blocking_interval` trig per chaser repeated identical geometry 50x–100x.
    // What: Cache per-tick terrain ring blocks and tagged neighbour intervals keyed by
    //      `FrontierRingKey` in `MovementWorkspace`, filtering only `(id, push_priority, ahead)`
    //      per chaser; bypassed for structure foundations (whose `ref_pt` is `query.position`) and
    //      when `ring_cache_disabled` is set in tests.
    // Trade-off: Retained flat workspace `Vec`s cleared once per tick, verified bit-identical to
    //      uncached scans by `frontier_ring_cache_is_bit_identical_to_uncached_evaluation`.
    fn cached_open_engagement_arcs(
        &mut self,
        query: &FrontierQuery,
        spec: &TargetSpec,
        intervals: &mut Vec<ArcInterval>,
        tags: &mut Vec<Option<usize>>,
        arc_scratch: &mut Vec<(u32, u32)>,
    ) -> Result<RingArcs, MovementMathError> {
        let policy = query.entry.policy;
        let class = policy.class.index();
        if spec.foundation || self.movement.ring_cache_disabled {
            return compute_open_engagement_arcs(
                &self.map,
                &mut self.pathfinder,
                &self.movement.grids[class],
                &self.movement.obstacles[class],
                self.movement.largest_radius[class],
                &self.movement.attacking_at_start,
                query,
                spec,
                intervals,
                tags,
                arc_scratch,
            );
        }
        let key = FrontierRingKey {
            target_id: spec.id,
            pred: spec.pred,
            r_eng: spec.r_eng,
            actor_r: policy.radius,
            terrain_r: policy.terrain,
            layer: policy.layer,
            class: policy.class,
            step_class: policy.step_class,
            owner: query.owner,
            is_melee: spec.is_melee,
            has_inner_ring: spec.inner_ring.is_some(),
            ground: spec.ground,
        };
        let (slot, entry) = if let Some(found) = self.movement.frontier_ring_cache
            [..self.movement.frontier_ring_used]
            .iter()
            .position(|e| e.key == key)
        {
            (found, self.movement.frontier_ring_cache[found])
        } else {
            (
                self.movement.frontier_ring_used,
                self.populate_frontier_ring_cache(key, spec),
            )
        };
        intervals.clear();
        tags.clear();
        let actor_dist = distance(query.position, spec.pred)?;
        for item in &self.movement.frontier_ring_bodies[entry.body_span.0..entry.body_span.1] {
            if let Some((interval, tag)) = item.shadow_for(query, actor_dist)? {
                intervals.push(interval);
                tags.push(tag);
            }
        }
        if let Some(err) = entry.terrain_fault {
            return Err(err);
        }
        let terrain_from = intervals.len();
        intervals.extend_from_slice(
            &self.movement.frontier_ring_terrain[entry.terrain_span.0..entry.terrain_span.1],
        );
        let bearing = angle_from(spec.pred, query.position);
        if terrain::covers(&intervals[terrain_from..], bearing) {
            if let Some(arc) = self.cached_bearing_arc(slot, policy, spec, bearing)? {
                terrain::carve_free_arc(intervals, terrain_from, arc);
            }
        }
        Ok(RingArcs {
            free: FreeArcList::subtract_intervals(intervals, arc_scratch),
            terrain_from,
            slot: Some(slot),
        })
    }

    /// The terrain-free arc round `bearing` on the ring of cache slot `slot` (`D-H7f` rule 2),
    /// taken from this tick's carved arcs of that ring when one holds the bearing, else located
    /// and recorded.
    // PERFORMANCE RATIONALE:
    // Why: In a queue every pursuer's bearing lies in the same narrow free arc of the leader's
    //      ring (`corridor`, `deep-queue`), and locating it costs two pitch walks and two
    //      bisections of about 12 `disc_fits_at` probes each, per pursuer and tick.
    // What: Record each located arc with its ring's cache slot in
    //      `MovementWorkspace::frontier_ring_carves`, cleared with the ring cache each tick, and
    //      reuse it for any later pursuer of the ring whose bearing it holds, without probing.
    // Trade-off: A retained `Vec` and a linear scan of this tick's carves of one ring (rarely more
    //      than one). A reused arc equals the one the pursuer would locate itself whenever the fit
    //      predicate changes once between its bearing and each located end, the precondition of
    //      bisection; `a_carved_bearing_arc_is_bit_identical_cached_and_uncached` checks it.
    fn cached_bearing_arc(
        &mut self,
        slot: usize,
        policy: MotionPolicy,
        spec: &TargetSpec,
        bearing: SimAngle,
    ) -> Result<Option<CarvedArc>, MovementMathError> {
        if let Some(&(_, arc)) = self
            .movement
            .frontier_ring_carves
            .iter()
            .find(|&&(s, arc)| s == slot && arc.contains(bearing))
        {
            return Ok(Some(arc));
        }
        let ring = RingTerrain {
            map: &self.map,
            policy,
            spec,
            ref_pt: spec.pred,
        };
        let arc = ring.locate_bearing_arc(&mut self.pathfinder, bearing)?;
        if let Some(arc) = arc {
            self.movement.frontier_ring_carves.push((slot, arc));
        }
        Ok(arc)
    }

    /// Appends one nearby obstacle's ring shadow into `bodies_out`, returning `true` on math fault.
    /// A ground ring keeps a body's shadow only when the body occupies the ring's ground there
    /// (rule `D-H7t`, [`occupies_ring_ground`]), as the uncached [`push_body_ring_shadow`] does.
    // PERFORMANCE RATIONALE:
    // Why: `BodyGrid` queries around `spec.pred` return every unit inside the disk `0..r_eng + r`,
    //      most of which lie strictly inside ranged `r_eng` and cast zero ring shadow; running
    //      the ground-connectivity walk before the radial-band test cost 3.6 B Ir per 300 ticks.
    // What: Test radial ring intersection (`blocking_interval` / `compute_ally_ring_interval`) in
    //       O(1) first and run `occupies_ring_ground` only when `Some(interval)` is produced.
    // Trade-off: None — bit-for-bit identical cached ring intervals.
    fn push_cached_ring_body(
        map: &SimMap,
        attacking: &[(EntityId, AttackBand)],
        key: FrontierRingKey,
        spec: &TargetSpec,
        (index, body): (usize, &SteeringObstacle),
        bodies_out: &mut Vec<CachedRingBody>,
    ) -> bool {
        if body.id == spec.id {
            return false;
        }
        let occupies = || {
            if key.layer == MovementLayer::Ground {
                occupies_ring_ground(map, spec, body)
            } else {
                Ok(true)
            }
        };
        if body.owner != key.owner {
            match blocking_interval(
                spec.pred,
                spec.r_eng,
                key.actor_r.saturating_add(FRONTIER_RANGED_RING_MARGIN),
                body.pos,
                body.radius,
            )
            .and_then(|iv| match iv {
                Some(iv) if occupies()? => Ok(Some(iv)),
                _ => Ok(None),
            }) {
                Ok(Some(interval)) => {
                    bodies_out.push(CachedRingBody::Enemy {
                        id: body.id,
                        interval,
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    bodies_out.push(CachedRingBody::Fault(err));
                    return true;
                }
            }
            return false;
        }
        let step = distance(body.pos, spec.pred).and_then(|d_ek| {
            Ok((
                d_ek,
                match compute_ally_ring_interval(spec, key.actor_r, body, d_ek)? {
                    Some(iv) if occupies()? => Some(iv),
                    _ => None,
                },
            ))
        });
        match step {
            Ok((d_ek, Some(interval))) => {
                bodies_out.push(CachedRingBody::Ally {
                    id: body.id,
                    prio: body.push_priority,
                    anchored: body.anchored,
                    holds_ground: obstacle_holds_ground(body, attacking),
                    d_ek,
                    interval,
                    seal: seal_tag(spec, key.actor_r, body, index),
                });
            }
            Ok((_, None)) => {}
            Err(err) => {
                bodies_out.push(CachedRingBody::Fault(err));
                return true;
            }
        }
        false
    }

    /// Scans `key`'s body and terrain ring shadows once into `MovementWorkspace` and returns its entry.
    fn populate_frontier_ring_cache(
        &mut self,
        key: FrontierRingKey,
        spec: &TargetSpec,
    ) -> FrontierRingCacheEntry {
        let class = key.class.index();
        let body_start = self.movement.frontier_ring_bodies.len();
        let reach = spec
            .r_eng
            .saturating_add(key.actor_r)
            .saturating_add(self.movement.largest_radius[class])
            .saturating_add(SimScalar::ONE);
        let map = &self.map;
        let obstacles = &self.movement.obstacles[class];
        let attacking = &self.movement.attacking_at_start;
        let bodies_out = &mut self.movement.frontier_ring_bodies;
        let mut faulted = false;

        self.movement.grids[class].for_each_near(spec.pred, reach, |idx| {
            if !faulted {
                faulted = Self::push_cached_ring_body(
                    map,
                    attacking,
                    key,
                    spec,
                    (idx, &obstacles[idx]),
                    bodies_out,
                );
            }
        });
        let body_span = (body_start, self.movement.frontier_ring_bodies.len());
        let terrain_start = self.movement.frontier_ring_terrain.len();
        let policy = MotionPolicy {
            layer: key.layer,
            radius: key.actor_r,
            terrain: key.terrain_r,
            class: key.class,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        let terrain_fault = if faulted {
            None
        } else {
            RingTerrain {
                map: &self.map,
                policy,
                spec,
                ref_pt: spec.pred,
            }
            .append_blocked_arcs(
                &mut self.pathfinder,
                &mut self.movement.frontier_ring_terrain,
            )
            .err()
        };
        let terrain_span = (terrain_start, self.movement.frontier_ring_terrain.len());
        let entry = FrontierRingCacheEntry {
            key,
            body_span,
            terrain_span,
            terrain_fault,
        };
        let slot = self.movement.frontier_ring_used;
        if slot < self.movement.frontier_ring_cache.len() {
            self.movement.frontier_ring_cache[slot] = entry;
        } else {
            self.movement.frontier_ring_cache.push(entry);
        }
        self.movement.frontier_ring_used += 1;
        entry
    }

    /// The free arcs of `spec`'s ring offered to `query`'s pursuer: the ring's free arcs
    /// ([`Self::cached_open_engagement_arcs`]) less the pockets it cannot enter (`D-H7h`,
    /// [`Self::close_unreachable_pockets`]).
    fn offered_engagement_arcs(
        &mut self,
        query: &FrontierQuery,
        spec: &TargetSpec,
        scratch: &mut RingScratch,
    ) -> Result<RingArcs, MovementMathError> {
        let mut arcs = self.cached_open_engagement_arcs(
            query,
            spec,
            &mut scratch.intervals,
            &mut scratch.tags,
            &mut scratch.arcs,
        )?;
        self.close_unreachable_pockets(query, spec, &mut arcs, &scratch.intervals, &scratch.tags)?;
        Ok(arcs)
    }

    /// Evaluates one [`TargetSpec`] through the per-tick ring cache and candidate scorer.
    fn eval_single_frontier_target(
        &mut self,
        query: &FrontierQuery,
        spec: &TargetSpec,
        scratch: &mut RingScratch,
    ) -> Result<EvaluatedTarget, MovementMathError> {
        let arcs = self.offered_engagement_arcs(query, spec, scratch)?;
        let class = query.entry.policy.class.index();
        let tables = FrontierTables {
            map: &self.map,
            grid: &self.movement.grids[class],
            obstacles: &self.movement.obstacles[class],
            largest_radius: self.movement.largest_radius[class],
            attacking_at_start: &self.movement.attacking_at_start,
        };
        let outer =
            evaluate_target_frontier(tables, &mut self.pathfinder, query, spec, &arcs.free)?;
        let outer = chase_when_terrain_closes(
            outer,
            query,
            spec,
            &scratch.intervals[arcs.terrain_from..],
            &mut scratch.arcs,
        )?;
        if let Some(inner_r) = spec
            .inner_ring
            .filter(|&r| r < spec.r_eng && !outer.is_unoccluded_direct())
        {
            let inner_spec = TargetSpec {
                r_eng: inner_r,
                inner_ring: None,
                ..*spec
            };
            let inner_arcs = self.offered_engagement_arcs(query, &inner_spec, scratch)?;
            let inner_tables = FrontierTables {
                map: &self.map,
                grid: &self.movement.grids[class],
                obstacles: &self.movement.obstacles[class],
                largest_radius: self.movement.largest_radius[class],
                attacking_at_start: &self.movement.attacking_at_start,
            };
            let inner = evaluate_target_frontier(
                inner_tables,
                &mut self.pathfinder,
                query,
                &inner_spec,
                &inner_arcs.free,
            )?;
            let inner = chase_when_terrain_closes(
                inner,
                query,
                &inner_spec,
                &scratch.intervals[inner_arcs.terrain_from..],
                &mut scratch.arcs,
            )?;
            if (inner.is_open() && !outer.is_open())
                || (inner.is_open() == outer.is_open() && inner.score_raw < outer.score_raw)
            {
                return Ok(inner);
            }
        }
        Ok(outer)
    }

    /// Evaluates the open-arc engagement frontier (and `Acquired` spillover candidates) for
    /// `query` under `MovementPipeline::Horizon`.
    // PERFORMANCE RATIONALE:
    // Why: Querying `spatial_hash` and building `TargetSpec`s for up to 7 spillover enemies on
    //      every approaching unit wasted >70% of `frontier_aim` time.
    // What: Evaluate `current_target` first and return at once when the commitment rule
    //      (`commits_to_current_target`, `D-H7a`) keeps it; once a spill-over candidate is open,
    //      skip any farther candidate whose pure distance lower bound cannot beat it.
    // Trade-off: None — the early return is the rule itself, not a shortcut of it, and the
    //      lower bound omits only non-negative score terms, so the chosen target is exact.
    pub(crate) fn frontier_aim(
        &mut self,
        query: FrontierQuery,
    ) -> Result<FrontierAim, MovementInvariant> {
        let fault = |source| MovementInvariant::Arithmetic {
            entity: query.entry.id,
            operation: "frontier aim",
            source,
        };
        let Some((cur_spec, cur_rank)) = self.build_target_spec(&query, query.current_target)?
        else {
            let pos = self.tick_start_position(query.current_target);
            return Ok(FrontierAim::Straight {
                target: query.current_target,
                ring_point: pos,
            });
        };
        let mut scratch = self.take_ring_scratch();
        let first_res = self.eval_single_frontier_target(&query, &cur_spec, &mut scratch);
        let mut best = match first_res {
            Ok(ev) => ev,
            Err(err) => {
                self.restore_ring_scratch(scratch);
                return Err(fault(err));
            }
        };
        if commits_to_current_target(query.origin, best) {
            self.restore_ring_scratch(scratch);
            return Ok(Self::finish_frontier_aim(query.current_target, best));
        }

        let spill_res = self.collect_spillover_specs(&query, &cur_spec, cur_rank);
        let (spill_specs, spill_len) = match spill_res {
            Ok(pair) => pair,
            Err(inv) => {
                self.restore_ring_scratch(scratch);
                return Err(inv);
            }
        };
        let mut eval_err: Option<MovementMathError> = None;
        for spec in &spill_specs[..spill_len] {
            if best.is_open() {
                let d_pred = match distance(query.position, spec.pred) {
                    Ok(d) => d,
                    Err(err) => {
                        eval_err = Some(err);
                        break;
                    }
                };
                let min_ring_d = d_pred.saturating_sub(spec.r_eng).max(SimScalar::ZERO);
                let lb = min_ring_d * FRONTIER_DIRECT_DIST_WEIGHT - FRONTIER_SPILL_SIDE_BONUS_MAX;
                if i128::from(lb.raw()) >= best.score_raw {
                    continue;
                }
            }
            match self.eval_single_frontier_target(&query, spec, &mut scratch) {
                Ok(cand) => {
                    if spill_candidate_replaces(best, cand) {
                        best = cand;
                    }
                }
                Err(err) => {
                    eval_err = Some(err);
                    break;
                }
            }
        }
        self.restore_ring_scratch(scratch);
        if let Some(err) = eval_err {
            return Err(fault(err));
        }
        Ok(Self::finish_frontier_aim(query.current_target, best))
    }

    /// Builds [`TargetSpec`] for `target_id` if `actor` has a valid weapon against it.
    fn build_target_spec(
        &mut self,
        query: &FrontierQuery,
        target_id: EntityId,
    ) -> Result<Option<(TargetSpec, TargetRank)>, MovementInvariant> {
        let fault = |source| MovementInvariant::Arithmetic {
            entity: query.entry.id,
            operation: "frontier target spec",
            source,
        };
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
        let target_policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), target)?;
        let actor_arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(query.entry.id))?;
        let target_arch = self
            .catalog
            .get(target.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(target_id))?;
        let rank = (
            self.threatens(target_arch, target, (actor_arch, actor)),
            target_arch.attack_target_priority,
            actor_arch.primary_weapon_reaches(target.combat_plane(target_arch)),
        );
        let r_eng = engagement_ring_radius(
            query.entry.policy.radius,
            target_policy.radius,
            pursuit.min,
            pursuit.max,
        )
        .map_err(fault)?;
        let max_raw =
            i64::try_from(pursuit.max).map_err(|_| fault(MovementMathError::Unrepresentable))?;
        let weapon_reach = SimScalar::from_raw(max_raw).saturating_sub(
            query
                .entry
                .policy
                .radius
                .saturating_add(target_policy.radius),
        );
        let is_melee = weapon_reach <= FRONTIER_MELEE_REACH_CUTOFF;
        let (pos, vel) = self.tick_start_motion(target_id);
        let pred = predicted_target_center(
            &self.map,
            &mut self.pathfinder,
            (query.position, query.entry.speed),
            (pos, vel),
            target_policy,
            r_eng,
        )
        .map_err(fault)?;
        let inner_ring = (is_melee
            && !query.entry.policy.class.touches(target_policy.class)
            && pursuit.min <= 0)
            .then(|| {
                (query.entry.policy.radius * SimScalar::from_i32(2))
                    .min(r_eng)
                    .max(query.entry.policy.radius)
            });
        Ok(Some((
            TargetSpec {
                id: target_id,
                pos,
                pred,
                r_eng,
                inner_ring,
                is_melee,
                ground: target_policy.layer == MovementLayer::Ground,
                foundation: self.map.structures().contains_key(&target_id),
            },
            rank,
        )))
    }

    /// Collects up to `FRONTIER_MAX_CANDIDATES - 1` visible equal-or-higher-rank spillover enemies.
    fn collect_spillover_specs(
        &mut self,
        query: &FrontierQuery,
        cur_spec: &TargetSpec,
        cur_rank: TargetRank,
    ) -> Result<([TargetSpec; FRONTIER_MAX_CANDIDATES], usize), MovementInvariant> {
        let mut out = [TargetSpec::default(); FRONTIER_MAX_CANDIDATES];
        let Some(actor) = self.entities.get(&query.entry.id) else {
            return Ok((out, 0));
        };
        let abandoned = actor.movement.abandoned_target;
        let cur_dist = distance(query.position, cur_spec.pos).map_err(|source| {
            MovementInvariant::Arithmetic {
                entity: query.entry.id,
                operation: "frontier spillover scan",
                source,
            }
        })?;
        let scan_span = query
            .entry
            .scan_range
            .max(cur_dist)
            .saturating_add(FRONTIER_SPILL_SCAN_MARGIN);
        let mut nearby_ids = std::mem::take(&mut self.movement.frontier_ids);
        self.spatial_hash
            .query_radius_unordered(query.position, scan_span, &mut nearby_ids);
        if nearby_ids.is_empty() && self.entities.len() > 1 {
            nearby_ids.extend(self.movement.tick_start.iter().map(|&(id, _, _)| id));
        }

        let mut ranked: [((u128, u128), EntityId); 32] =
            [((u128::MAX, u128::MAX), EntityId(0)); 32];
        let mut ranked_len = 0_usize;
        let mut worst_idx = 0_usize;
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
            if !self.is_spillover_visible(query.owner, cand_ent, cand_pos) {
                continue;
            }
            if let Some((leash_orig, leash_r)) = query.leash {
                let allow = leash_r.saturating_add(FRONTIER_SPILL_LEASH_SLACK);
                if !within_distance(leash_orig, cand_pos, i128::from(allow.raw())) {
                    continue;
                }
            }
            let key = (squared_distance(query.position, cand_pos), cand_id);
            if ranked_len < ranked.len() {
                ranked[ranked_len] = key;
                if key > ranked[worst_idx] {
                    worst_idx = ranked_len;
                }
                ranked_len += 1;
            } else if key < ranked[worst_idx] {
                ranked[worst_idx] = key;
                worst_idx = ranked
                    .iter()
                    .enumerate()
                    .max_by_key(|&(_, &entry)| entry)
                    .map_or(0, |(idx, _)| idx);
            }
        }
        self.movement.frontier_ids = nearby_ids;
        ranked[..ranked_len].sort_unstable();

        let mut len = 0_usize;
        for &(_, cand_id) in &ranked[..ranked_len] {
            if len + 1 >= FRONTIER_MAX_CANDIDATES {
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

    /// Whether `cand_ent` at `cand_pos` is visible (including cloak detection) to `owner`.
    fn is_spillover_visible(
        &self,
        owner: PlayerId,
        cand_ent: &crate::entity::Entity,
        cand_pos: SimVec2,
    ) -> bool {
        let revealed = cand_ent.is_attack_revealed_to(owner);
        if cand_ent.is_concealed() {
            Self::is_cloak_revealed(&self.map, &self.vision_maps, owner, cand_pos, revealed)
        } else {
            Self::sees_point(&self.map, &self.vision_maps, owner, cand_pos, revealed)
        }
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

    /// Horizon plan Amendment 36 (D-H18): the frontier's target spec and rank choose the
    /// pursuer's weapon against the target's combat plane, so a pursuer armed only against the
    /// air has none against a ground target, and one, which its rank counts as reaching, once a
    /// status lifts the target into the air plane.
    #[test]
    fn the_target_spec_and_rank_read_a_lifted_targets_combat_plane(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::{air_only_and_ground_kinds, lift_into_air};
        use sim_map::{CliffLevel, GameMap, MapCell};
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::horizon_world(map, 0xD_4818);
        let (air_only, ground) = air_only_and_ground_kinds(&world);
        let target = world.spawn_unit(ground, PlayerId(1), pt(24, 1, 24, 1))?;
        let pursuer = world.spawn_unit(air_only, PlayerId(0), pt(18, 1, 24, 1))?;
        world.prepare_movement_snapshot_for_tests();
        let query = cliff_ring_query(&world, pursuer, target)?;
        assert!(
            world.build_target_spec(&query, target)?.is_none(),
            "premise: no weapon against a ground target"
        );
        lift_into_air(&mut world, target);
        let (_, rank) = world
            .build_target_spec(&query, target)?
            .ok_or("a weapon against the lifted target")?;
        assert!(rank.2, "the primary weapon reaches the lifted target");
        Ok(())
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
            step_class: sim_map::TerrainClass::GROUND,
        };
        let attacker = SteeringObstacle {
            id: attacker_id,
            ..holder
        };
        assert!(is_unpushable_by_obstacle(
            &holder,
            &attacking,
            PlayerId(0),
            20
        ));
        assert!(is_unpushable_by_obstacle(
            &attacker,
            &attacking,
            PlayerId(0),
            10
        ));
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
            step_class: sim_map::TerrainClass::GROUND,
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
            class: CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        let entry = MotionEntry {
            id: EntityId(1),
            policy,
            speed: s(1, 8),
            step: s(1, 8),
            deceleration: None,
            own_velocity: SimVec2::ZERO,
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
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        };
        let spec = TargetSpec {
            id: EntityId(99),
            pos: pt(12, 1, 12, 1),
            pred: pt(12, 1, 12, 1),
            r_eng,
            inner_ring: None,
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
            &mut Vec::new(),
            &mut scratch,
        )?
        .free;
        assert!(free.contains_angle(SimAngle::ZERO));
        assert!(!free.contains_angle(SimAngle::DEG_90));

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
            &mut Vec::new(),
            &mut scratch,
        )?
        .free;
        assert!(free_heavy.contains_angle(SimAngle::DEG_90));
        assert_eq!(free_heavy.total_free_units(), FULL_TURN);
        Ok(())
    }

    /// An evaluation of `id` for the decision-rule tests: open or standby, with `score` world
    /// units as its score.
    fn evaluated(id: u32, open: bool, score: i32) -> EvaluatedTarget {
        EvaluatedTarget {
            id: EntityId(id),
            aim_point: SimVec2::ZERO,
            ring_point: SimVec2::ZERO,
            kind: if open {
                EvalKind::Open {
                    straight: false,
                    unoccluded_direct: false,
                }
            } else {
                EvalKind::Standby {
                    straight: false,
                    stand_now: true,
                }
            },
            score_raw: i128::from(SimScalar::from_i32(score).raw()),
        }
    }

    /// `D-H7a` (Amendment 7): an `Acquired` chaser commits to a current target whose ring is
    /// open, whatever its score; it looks at spill-over candidates only when the current target
    /// evaluates to `Standby`. An `Explicit` order always commits (`S14`).
    #[test]
    fn the_commitment_rule_keeps_an_open_target_and_spills_only_from_a_full_ring() {
        let open_far = evaluated(7, true, 40);
        let full = evaluated(7, false, 2);
        assert!(commits_to_current_target(AttackOrigin::Acquired, open_far));
        assert!(!commits_to_current_target(AttackOrigin::Acquired, full));
        assert!(commits_to_current_target(AttackOrigin::Explicit, full));
        assert!(commits_to_current_target(AttackOrigin::Explicit, open_far));
    }

    /// `D-H7b` (Amendment 7): a full ring never replaces a full ring, however much lower its
    /// standby score; an open candidate replaces a full current target; among open candidates
    /// the lower score wins, ties to the lower id.
    #[test]
    fn a_spill_candidate_replaces_only_with_an_open_ring() {
        let current_full = evaluated(7, false, 60);
        assert!(!spill_candidate_replaces(
            current_full,
            evaluated(3, false, 1)
        ));
        assert!(spill_candidate_replaces(
            current_full,
            evaluated(9, true, 80)
        ));
        let open_best = evaluated(9, true, 5);
        assert!(spill_candidate_replaces(open_best, evaluated(4, true, 3)));
        assert!(!spill_candidate_replaces(open_best, evaluated(4, true, 7)));
        assert!(spill_candidate_replaces(open_best, evaluated(4, true, 5)));
        assert!(!spill_candidate_replaces(open_best, evaluated(11, true, 5)));
        assert!(!spill_candidate_replaces(
            open_best,
            evaluated(4, false, -9)
        ));
    }

    /// `D-H7a` red-first test (i): an `Acquired` chaser whose current target, ten units away, has
    /// an open ring keeps it although a second enemy four units away scores lower by far more than
    /// the stickiness and kept-slot bonuses together. On `3cc363b0` the chaser, holding a kept
    /// slot (so the early return did not apply), switched to the nearer enemy.
    #[test]
    fn an_acquired_chaser_keeps_an_open_target_against_a_nearer_open_enemy(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{MoverType, Tick, TickBundle};
        let map = sim_map::GameMap::new(
            48,
            48,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )?;
        let mut world = crate::test_support::horizon_world(map, 0xD7A_2026);
        let melee_kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| w.melee)
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("melee ground archetype")?;
        let chaser = world.spawn_unit(melee_kind, PlayerId(0), pt(10, 1, 24, 1))?;
        let far = world.spawn_unit(melee_kind, PlayerId(1), pt(20, 1, 24, 1))?;
        let near = world.spawn_unit(melee_kind, PlayerId(1), pt(10, 1, 28, 1))?;
        world.step(&TickBundle {
            tick: Tick(0),
            commands: Vec::new(),
            state_checksum: None,
        });
        world.prepare_movement_snapshot_for_tests();
        let entry = world.motion_entry(chaser)?;
        let position = world.tick_start_position(chaser);
        let query = FrontierQuery {
            entry,
            owner: PlayerId(0),
            position,
            current_target: far,
            origin: AttackOrigin::Acquired,
            leash: None,
            kept_slot: Some((far, position)),
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        };
        let aim = world.frontier_aim(query)?;
        let target = match aim {
            FrontierAim::Straight { target, .. }
            | FrontierAim::Gap { target, .. }
            | FrontierAim::Stand { target } => target,
        };
        assert_eq!(target, far, "kept the open target, not {near:?}");
        Ok(())
    }

    #[test]
    fn frontier_ring_cache_is_bit_identical_to_uncached_evaluation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{MoverType, PlayerCommand, Tick, TickBundle, UnitOrder};
        let run = |cache_on: bool| -> Result<u64, Box<dyn std::error::Error>> {
            let mut map = sim_map::GameMap::new(
                32,
                32,
                sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
            )?;
            for y in 13..18 {
                map.cell_mut(16, y)?.flags = sim_map::CellFlags::UNPASSABLE_CLIFF;
            }
            let mut world = crate::test_support::horizon_world(map, 0xCA0E_2026);
            world.set_ring_interval_cache(cache_on);
            let melee_kind = world
                .catalog
                .archetypes()
                .filter(|a| {
                    a.default_locomotion.mover_type == MoverType::Ground
                        && a.default_locomotion.max_speed > SimScalar::ZERO
                        && a.weapon_against(MoverType::Ground, None)
                            .is_some_and(|w| w.melee)
                })
                .map(|a| a.unit_type_id)
                .min()
                .ok_or("melee ground archetype")?;
            let mut blue = Vec::new();
            for i in 0..16_i32 {
                let pos = SimVec2::new(s(6 + (i % 4), 1), s(10 + (i / 4) * 2, 1));
                blue.push(world.spawn_unit(melee_kind, PlayerId(0), pos)?);
            }
            let mut red = Vec::new();
            for j in 0..4_i32 {
                let pos = SimVec2::new(s(20, 1), s(11 + j * 2, 1));
                red.push(world.spawn_unit(melee_kind, PlayerId(1), pos)?);
            }
            world.step(&TickBundle {
                tick: Tick(0),
                commands: vec![
                    PlayerCommand {
                        player_id: PlayerId(0),
                        entities: blue,
                        order: UnitOrder::AttackMove {
                            target: pt(24, 1, 14, 1),
                        },
                        queue: false,
                    },
                    PlayerCommand {
                        player_id: PlayerId(1),
                        entities: red,
                        order: UnitOrder::HoldPosition,
                        queue: false,
                    },
                ],
                state_checksum: None,
            });
            for t in 1..60_u32 {
                world.step(&TickBundle {
                    tick: Tick(t),
                    commands: Vec::new(),
                    state_checksum: None,
                });
            }
            Ok(world.compute_checksum())
        };
        assert_eq!(run(true)?, run(false)?);
        // Plan Amendment 16 §20.5 test 5: a ring over a plateau (test 1's scene, the ring cache
        // in use) and a structure's foundation ring beside a cliff (computed without the cache).
        assert_eq!(cliff_ring_checksum(true)?, cliff_ring_checksum(false)?);
        assert_eq!(
            cliff_foundation_checksum(true)?,
            cliff_foundation_checksum(false)?
        );
        Ok(())
    }

    /// The world checksum after test 1's scene ([`CliffTarget::AirOverPlateau`]) is played 80
    /// ticks with the ring cache on or off: the pursuer and its partners attack-move past the
    /// target, which holds and strikes them (so they see it).
    fn cliff_ring_checksum(cache_on: bool) -> Result<u64, Box<dyn std::error::Error>> {
        use sim_types::{PlayerCommand, Tick, TickBundle, UnitOrder};
        let mut scene = cliff_ring_scene(CliffTarget::AirOverPlateau)?;
        scene.world.set_ring_interval_cache(cache_on);
        let past = checked_vec_add(cliff_target_at(CliffTarget::AirOverPlateau), pt(4, 1, 0, 1))?;
        let mut entities = vec![scene.pursuer];
        entities.extend(scene.partners);
        scene.world.step(&TickBundle {
            tick: Tick(1),
            commands: vec![PlayerCommand {
                player_id: PlayerId(0),
                entities,
                order: UnitOrder::AttackMove { target: past },
                queue: false,
            }],
            state_checksum: None,
        });
        for t in 2..80_u32 {
            scene.world.step(&TickBundle {
                tick: Tick(t),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        Ok(scene.world.compute_checksum())
    }

    /// The world checksum after 60 ticks of ranged attackers, six on the low ground and three on
    /// a plateau, attack-moving onto a 3 × 3 structure that stands on the low ground beside the
    /// plateau's cliff, with the ring cache on or off.
    fn cliff_foundation_checksum(cache_on: bool) -> Result<u64, Box<dyn std::error::Error>> {
        use sim_types::{PlayerCommand, ShapeKind, Tick, TickBundle, UnitOrder};
        let mut world =
            crate::test_support::horizon_world(plateau_map(CLIFF_RING_PLATEAU)?, 0x000A_16F0);
        world.set_ring_interval_cache(cache_on);
        let (hydra, _) = cliff_ring_kinds(&mut world)?;
        let structure_type = world
            .catalog
            .archetypes()
            .find(|a| {
                matches!(
                    a.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 3,
                        footprint_h: 3,
                        ..
                    }
                )
            })
            .map(|a| a.unit_type_id)
            .ok_or("a 3x3 structure")?;
        world.spawn_structure(structure_type, PlayerId(1), 20, 22)?;
        let mut attackers = Vec::new();
        for i in 0..6_i32 {
            attackers.push(world.spawn_unit(
                hydra,
                PlayerId(0),
                pt(10 + (i % 2) * 2, 1, 20 + (i / 2) * 3, 1),
            )?);
        }
        for i in 0..3_i32 {
            attackers.push(world.spawn_unit(hydra, PlayerId(0), pt(28, 1, 21 + i * 3, 1))?);
        }
        world.step(&TickBundle {
            tick: Tick(0),
            commands: vec![PlayerCommand {
                player_id: PlayerId(0),
                entities: attackers,
                order: UnitOrder::AttackMove {
                    target: pt(43, 2, 47, 2),
                },
                queue: false,
            }],
            state_checksum: None,
        });
        for t in 1..60_u32 {
            world.step(&TickBundle {
                tick: Tick(t),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        Ok(world.compute_checksum())
    }

    #[test]
    fn engagement_ring_radius_predicted_center_and_standby_eval_obey_bounds(
    ) -> Result<(), MovementMathError> {
        let r_melee = engagement_ring_radius(
            s(3, 8),
            s(1, 2),
            0,
            i128::from((s(3, 8) + s(1, 2) + s(1, 10)).raw()),
        )?;
        assert!(r_melee >= s(3, 8) + s(1, 2) && r_melee <= s(3, 8) + s(1, 2) + s(1, 10));

        let r_min_band = engagement_ring_radius(
            s(1, 2),
            s(1, 2),
            i128::from(s(2, 1).raw()),
            i128::from(s(6, 1).raw()),
        )?;
        assert!(r_min_band >= s(2, 1) + FRONTIER_MIN_RANGE_MARGIN && r_min_band <= s(6, 1));

        let mut map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        for y in 0..24 {
            if let Ok(cell) = map.cell_mut(15, y) {
                cell.flags = sim_map::CellFlags::UNPASSABLE_CLIFF;
            }
        }
        let mut pathfinder = Pathfinder::new(&map);
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius: s(1, 2),
            terrain: s(1, 2),
            class: CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        let pred = predicted_target_center(
            &map,
            &mut pathfinder,
            (pt(8, 1, 12, 1), s(1, 4)),
            (pt(144, 10, 12, 1), pt(1, 2, 0, 1)),
            policy,
            SimScalar::ONE,
        )?;
        // Wall at column 15 clamps predicted target centre west of the cliff (`S18`).
        assert!(pred.x < s(15, 1));

        let entry = MotionEntry {
            id: EntityId(1),
            speed: s(1, 8),
            step: s(1, 8),
            deceleration: None,
            own_velocity: SimVec2::ZERO,
            policy,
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
            position: pt(8, 1, 12, 1),
            current_target: EntityId(99),
            origin: AttackOrigin::Acquired,
            leash: None,
            kept_slot: None,
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        };
        let spec = TargetSpec {
            id: EntityId(99),
            pos: pt(12, 1, 12, 1),
            pred: pt(12, 1, 12, 1),
            r_eng: SimScalar::ONE,
            inner_ring: None,
            is_melee: true,
            ground: true,
            foundation: false,
        };
        let eval = standby_target_eval(&query, &spec, SimAngle::DEG_180, SimScalar::ZERO)?;
        assert!(matches!(
            eval.kind,
            EvalKind::Standby {
                straight: false,
                stand_now: true
            }
        ));
        let aim = SimWorld::finish_frontier_aim(EntityId(99), eval);
        assert_eq!(
            aim,
            FrontierAim::Stand {
                target: EntityId(99)
            }
        );
        Ok(())
    }

    #[test]
    fn melee_outer_row_filter_and_chord_occlusion_cost_behave_exact(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let spec = TargetSpec {
            id: EntityId(99),
            pos: pt(12, 1, 12, 1),
            pred: pt(12, 1, 12, 1),
            r_eng: SimScalar::ONE,
            inner_ring: None,
            is_melee: true,
            ground: true,
            foundation: false,
        };
        // Outer-row ally `3.5` units from `spec.pred` (`> r_eng + r_u + r_k = 2.0`) casts zero
        // melee ring shadow (`S22`).
        let far_ally = SteeringObstacle {
            id: EntityId(2),
            pos: pt(155, 10, 12, 1),
            radius: s(1, 2),
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: false,
            settled_on: None,
            resting_on: None,
            step_class: sim_map::TerrainClass::GROUND,
        };
        let iv = compute_ally_ring_interval(&spec, s(1, 2), &far_ally, s(35, 10))?;
        assert!(iv.is_none());

        let blocker = SteeringObstacle {
            id: EntityId(3),
            pos: pt(10, 1, 12, 1),
            anchored: true,
            ..far_ally
        };
        let obstacles = [blocker];
        let mut grid = crate::movement::grid::BodyGrid::default();
        grid.rebuild(24, 24, obstacles.iter().map(|o| o.pos));
        let tables = FrontierTables {
            map: &map,
            grid: &grid,
            obstacles: &obstacles,
            largest_radius: s(1, 2),
            attacking_at_start: &[],
        };
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius: s(1, 2),
            terrain: s(1, 2),
            class: CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        let query = FrontierQuery {
            entry: MotionEntry {
                id: EntityId(1),
                speed: s(1, 8),
                step: s(1, 8),
                deceleration: None,
                own_velocity: SimVec2::ZERO,
                policy,
                push_priority: 10,
                turn_rate: 4096,
                turn_before_move: false,
                surround_walk: true,
                scan_range: s(6, 1),
                foundation: false,
            },
            owner: PlayerId(0),
            position: pt(8, 1, 12, 1),
            current_target: EntityId(99),
            origin: AttackOrigin::Acquired,
            leash: None,
            kept_slot: None,
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        };
        let blocked_cost = chord_occlusion_cost(tables, &query, EntityId(99), pt(12, 1, 12, 1))?;
        let clear_cost = chord_occlusion_cost(tables, &query, EntityId(99), pt(8, 1, 15, 1))?;
        assert!(blocked_cost > SimScalar::ZERO);
        assert_eq!(clear_cost, SimScalar::ZERO);
        Ok(())
    }

    /// The plateau's first column in the cliff-ring scenes of plan Amendment 16 (§20.5): every
    /// cell with x at or above it stands one cliff level up, with no ramp.
    const CLIFF_RING_PLATEAU: u32 = 24;

    /// Where a cliff-ring scene's target stands (§20.5).
    #[derive(Clone, Copy)]
    enum CliffTarget {
        /// An air unit hovering over the plateau, 3 from its edge (tests 1, 5).
        AirOverPlateau,
        /// A ground unit standing on the plateau, 3 from its edge (test 2).
        GroundOnPlateau,
        /// An air unit over the low ground, 7 from the plateau's edge (test 7).
        AirBelow,
    }

    /// A §20.5 scene: a target, two allied ranged attackers on the low ground at the edge of
    /// their band round it, closer together than the pursuer's disc allows (battle 41's #2 and
    /// #6: 2.39 apart for discs of 0.625), and the pursuer behind the gap between them, its
    /// bearing point on the ring between their discs.
    struct CliffRing {
        world: SimWorld,
        pursuer: EntityId,
        target: EntityId,
        partners: [EntityId; 2],
    }

    /// A map of 48 × 48 cells at cliff level 1 whose cells with x at or above `plateau` stand at
    /// level 2, with no ramp.
    fn plateau_map(plateau: u32) -> Result<SimMap, Box<dyn std::error::Error>> {
        let mut map = sim_map::GameMap::new(
            48,
            48,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )?;
        for y in 0..48 {
            for x in plateau..48 {
                map.cell_mut(x, y)?.cliff_level = sim_map::CliffLevel(2);
            }
        }
        Ok(map)
    }

    /// Registers a copy of `kind` whose life is a hundred times the shipped one, so a scene's
    /// fight outlives its window; returns the copy's identity. No archetype is named (C5).
    fn sturdy_copy(
        world: &mut SimWorld,
        kind: sim_types::UnitTypeId,
    ) -> Result<sim_types::UnitTypeId, Box<dyn std::error::Error>> {
        let next = world
            .catalog
            .archetypes()
            .map(|a| a.unit_type_id.0)
            .max()
            .ok_or("a shipped archetype")?
            + 1;
        let mut copy = world.catalog.get(kind)?.clone();
        copy.unit_type_id = sim_types::UnitTypeId(next);
        copy.slug = format!("scratch_cliff_ring_{next}");
        copy.max_hp *= SimScalar::from_i32(100);
        world.catalog.register(copy);
        Ok(sim_types::UnitTypeId(next))
    }

    /// The scene's archetypes, chosen by capability from the shipped catalog: a mobile ranged
    /// ground unit with weapons against air and ground (the pursuer and its partners), and a
    /// mobile air unit with a weapon against ground; both made sturdy ([`sturdy_copy`]).
    fn cliff_ring_kinds(
        world: &mut SimWorld,
    ) -> Result<(sim_types::UnitTypeId, sim_types::UnitTypeId), Box<dyn std::error::Error>> {
        use sim_types::MoverType;
        let ranged = |w: Option<&crate::catalog::WeaponSpec>| {
            w.is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_i32(4))
        };
        let hydra = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && !a.is_detector()
                    && ranged(a.weapon_against(MoverType::Air, None))
                    && ranged(a.weapon_against(MoverType::Ground, None))
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("a ranged ground archetype that hits air and ground")?;
        let flyer = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Air
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None).is_some()
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("an armed air archetype")?;
        Ok((sturdy_copy(world, hydra)?, sturdy_copy(world, flyer)?))
    }

    /// The frontier query of `pursuer` attacking `target` on an explicit order.
    fn cliff_ring_query(
        world: &SimWorld,
        pursuer: EntityId,
        target: EntityId,
    ) -> Result<FrontierQuery, Box<dyn std::error::Error>> {
        Ok(FrontierQuery {
            entry: world.motion_entry(pursuer)?,
            owner: PlayerId(0),
            position: world.tick_start_position(pursuer),
            current_target: target,
            origin: AttackOrigin::Explicit,
            leash: None,
            kept_slot: None,
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        })
    }

    /// The target's centre in a scene of kind `kind`, world units.
    fn cliff_target_at(kind: CliffTarget) -> SimVec2 {
        match kind {
            CliffTarget::AirOverPlateau | CliffTarget::GroundOnPlateau => pt(27, 1, 24, 1),
            CliffTarget::AirBelow => pt(17, 1, 24, 1),
        }
    }

    /// Builds the scene of `kind` and steps its first tick with the target holding position;
    /// the pursuer and its partners stand idle where they spawned. With `r_eng` unknown the
    /// scene holds only the target and a pursuer far west of it, which [`cliff_ring_scene`]
    /// uses to measure the ring.
    fn build_cliff_ring(
        kind: CliffTarget,
        r_eng: Option<SimScalar>,
    ) -> Result<CliffRing, Box<dyn std::error::Error>> {
        use sim_types::{PlayerCommand, Tick, TickBundle, UnitOrder};
        let mut world =
            crate::test_support::horizon_world(plateau_map(CLIFF_RING_PLATEAU)?, 0xA16_2026);
        let (hydra, flyer) = cliff_ring_kinds(&mut world)?;
        let target_kind = match kind {
            CliffTarget::GroundOnPlateau => hydra,
            CliffTarget::AirOverPlateau | CliffTarget::AirBelow => flyer,
        };
        let at = cliff_target_at(kind);
        let target = world.spawn_unit(target_kind, PlayerId(1), at)?;
        let r = world.catalog.get(hydra)?.collision_radius;
        let (pursuer_at, partners_at) = match r_eng {
            None => (checked_vec_add(at, pt(-9, 1, 0, 1))?, None),
            Some(r_eng) => {
                // Battle 41's geometry (§20.1): the partners 0.02 inside the ring, a gap 0.11
                // narrower than the pursuer's disc between them, the pursuer 0.26 outside it.
                let half_sep = (r * SimScalar::from_i32(4) - s(11, 100)) / SimScalar::from_i32(2);
                let d_p = r_eng - s(2, 100);
                let dx = (d_p * d_p - half_sep * half_sep).sqrt()?;
                let pursuer_at =
                    checked_vec_add(at, SimVec2::new(-(r_eng + s(26, 100)), SimScalar::ZERO))?;
                let north = checked_vec_add(at, SimVec2::new(-dx, half_sep))?;
                let south = checked_vec_add(at, SimVec2::new(-dx, -half_sep))?;
                for partner in [north, south] {
                    assert!(
                        distance(partner, pursuer_at)? >= r * SimScalar::from_i32(2),
                        "premise: the pursuer touches its partners without overlap"
                    );
                }
                (pursuer_at, Some([north, south]))
            }
        };
        let pursuer = world.spawn_unit(hydra, PlayerId(0), pursuer_at)?;
        let partners = match partners_at {
            Some([north, south]) => [
                world.spawn_unit(hydra, PlayerId(0), north)?,
                world.spawn_unit(hydra, PlayerId(0), south)?,
            ],
            None => [pursuer, pursuer],
        };
        world.step(&TickBundle {
            tick: Tick(0),
            commands: vec![PlayerCommand {
                player_id: PlayerId(1),
                entities: vec![target],
                order: UnitOrder::HoldPosition,
                queue: false,
            }],
            state_checksum: None,
        });
        world.prepare_movement_snapshot_for_tests();
        Ok(CliffRing {
            world,
            pursuer,
            target,
            partners,
        })
    }

    /// Builds the §20.5 scene of `kind` ([`CliffRing`]), its partners placed round the
    /// pursuer's measured engagement ring.
    fn cliff_ring_scene(kind: CliffTarget) -> Result<CliffRing, Box<dyn std::error::Error>> {
        let mut probe = build_cliff_ring(kind, None)?;
        let query = cliff_ring_query(&probe.world, probe.pursuer, probe.target)?;
        let (spec, _) = probe
            .world
            .build_target_spec(&query, probe.target)?
            .ok_or("the pursuer has a weapon against the target")?;
        build_cliff_ring(kind, Some(spec.r_eng))
    }

    /// What [`cliff_ring_reading`] reads off a scene: the offered free arcs, the pursuer's
    /// bearing from the ring's centre, the ring's body shadows and the frontier's aim.
    type CliffRingReading = (FreeArcList, SimAngle, Vec<ArcInterval>, FrontierAim);

    /// The offered free arcs of the pursuer's ring in `scene`, its bearing from the ring's
    /// centre, the ring's body shadows, and the frontier's aim.
    fn cliff_ring_reading(
        scene: &mut CliffRing,
    ) -> Result<CliffRingReading, Box<dyn std::error::Error>> {
        let query = cliff_ring_query(&scene.world, scene.pursuer, scene.target)?;
        let (spec, _) = scene
            .world
            .build_target_spec(&query, scene.target)?
            .ok_or("the pursuer has a weapon against the target")?;
        let mut scratch = scene.world.take_ring_scratch();
        let arcs = scene
            .world
            .offered_engagement_arcs(&query, &spec, &mut scratch);
        let bodies = scratch.intervals.clone();
        scene.world.restore_ring_scratch(scratch);
        let arcs = arcs?;
        let body_shadows = bodies[..arcs.terrain_from].to_vec();
        let bearing = angle_from(spec.pred, query.position);
        let aim = scene.world.frontier_aim(query)?;
        Ok((arcs.free, bearing, body_shadows, aim))
    }

    /// Asserts §20.5 tests 1 and 2's reading: the partners' shadows close the pursuer's bearing
    /// on the ring and the frontier does not aim it `Straight` into the gap between them.
    fn assert_boxed_bearing_is_shadowed(
        kind: CliffTarget,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = cliff_ring_scene(kind)?;
        let (free, bearing, shadows, aim) = cliff_ring_reading(&mut scene)?;
        assert!(
            shadows.iter().any(|iv| iv.blocks(bearing)),
            "a partner's ring shadow covers the pursuer's bearing ({} body shadows)",
            shadows.len()
        );
        assert!(
            !free.contains_angle(bearing),
            "the offered free arcs leave the pursuer's bearing point between its partners open"
        );
        let straight_at = match aim {
            FrontierAim::Straight { ring_point, .. } => Some(ring_point),
            FrontierAim::Gap { .. } | FrontierAim::Stand { .. } => None,
        };
        assert_eq!(
            straight_at, None,
            "the pursuer is aimed Straight at its bearing point between partners {:?}",
            scene.partners
        );
        Ok(())
    }

    /// Plan Amendment 16 §20.5 test 1 (`D-H7t`, red on `main`): an air target over a plateau
    /// keeps the ring shadows of the attackers engaged at its foot. Before `D-H7t` every body
    /// shadow on that ring was dropped (no low-ground body is connected to a centre over the
    /// plateau), the ring read free from 0° to 360° and the pursuer was aimed `Straight` at its
    /// bearing point between its partners (battle 41, B-296).
    #[test]
    fn a_ring_over_high_ground_keeps_the_shadows_of_bodies_at_its_foot(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_boxed_bearing_is_shadowed(CliffTarget::AirOverPlateau)
    }

    /// Plan Amendment 16 §20.5 test 2 (`D-H7t`, red on `main`): the same with a ground target
    /// standing on the plateau, attacked by ranged units below.
    #[test]
    fn a_ground_target_on_high_ground_keeps_the_shadows_of_ranged_attackers_below(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert_boxed_bearing_is_shadowed(CliffTarget::GroundOnPlateau)
    }

    /// A §20.5 scene on a map whose plateau begins at column `plateau`: a low-ground air target
    /// placed so that its pursuer's ring crosses the plateau's edge `slot_from_edge` east of it
    /// (negative: west, below the cliff), an ally of the pursuer due east of the target with its
    /// disc `ally_gap` east of the edge (on the plateau), and the pursuer 9 west of the target.
    /// Returns the world, the pursuer, the target and the ally.
    fn low_target_with_ally_east(
        plateau: u32,
        slot_from_edge: SimScalar,
        ally_gap: SimScalar,
    ) -> Result<(SimWorld, EntityId, EntityId, EntityId), Box<dyn std::error::Error>> {
        use sim_types::{PlayerCommand, Tick, TickBundle, UnitOrder};
        let edge = SimScalar::from_i32(i32::try_from(plateau)?);
        let mut r_eng = None;
        loop {
            let mut world = crate::test_support::horizon_world(plateau_map(plateau)?, 0xA16_2027);
            let (hydra, flyer) = cliff_ring_kinds(&mut world)?;
            let r = world.catalog.get(hydra)?.collision_radius;
            let at = SimVec2::new(
                r_eng.map_or(edge - SimScalar::from_i32(9), |r_eng| {
                    edge + slot_from_edge - r_eng
                }),
                SimScalar::from_i32(24),
            );
            let target = world.spawn_unit(flyer, PlayerId(1), at)?;
            let pursuer =
                world.spawn_unit(hydra, PlayerId(0), checked_vec_add(at, pt(-9, 1, 0, 1))?)?;
            let ally =
                world.spawn_unit(hydra, PlayerId(0), SimVec2::new(edge + r + ally_gap, at.y))?;
            world.step(&TickBundle {
                tick: Tick(0),
                commands: vec![PlayerCommand {
                    player_id: PlayerId(1),
                    entities: vec![target],
                    order: UnitOrder::HoldPosition,
                    queue: false,
                }],
                state_checksum: None,
            });
            world.prepare_movement_snapshot_for_tests();
            if r_eng.is_some() {
                return Ok((world, pursuer, target, ally));
            }
            let query = cliff_ring_query(&world, pursuer, target)?;
            let (spec, _) = world
                .build_target_spec(&query, target)?
                .ok_or("the pursuer has a weapon against the target")?;
            r_eng = Some(spec.r_eng);
        }
    }

    /// The pursuer's ring in `world`: its spec and its body shadows.
    fn ring_body_shadows(
        world: &mut SimWorld,
        pursuer: EntityId,
        target: EntityId,
    ) -> Result<(TargetSpec, Vec<ArcInterval>, FreeArcList), Box<dyn std::error::Error>> {
        let query = cliff_ring_query(world, pursuer, target)?;
        let (spec, _) = world
            .build_target_spec(&query, target)?
            .ok_or("the pursuer has a weapon against the target")?;
        let mut scratch = world.take_ring_scratch();
        let arcs = world.offered_engagement_arcs(&query, &spec, &mut scratch);
        let bodies = scratch.intervals.clone();
        world.restore_ring_scratch(scratch);
        let arcs = arcs?;
        Ok((spec, bodies[..arcs.terrain_from].to_vec(), arcs.free))
    }

    /// Plan Amendment 16 §20.5 test 3 (`D-H7t`, green before and after): an ally standing on a
    /// plateau just above a low-ground target's ring, the ring slot nearest it on the low ground
    /// below the cliff, casts no ring shadow: a pursuer at that slot and the ally never touch
    /// (the cliff-separation invariant, D-5 item 2).
    #[test]
    fn a_body_across_a_cliff_from_its_nearest_ring_slot_casts_no_ring_shadow(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // The ring crosses the column 0.1 short of the plateau's edge; the ally stands on the
        // plateau, its disc 0.02 past the edge, inside the ring's radial band.
        let (mut world, pursuer, target, ally) =
            low_target_with_ally_east(CLIFF_RING_PLATEAU, s(-1, 10), s(2, 100))?;
        let (spec, shadows, _) = ring_body_shadows(&mut world, pursuer, target)?;
        let ally_at = world.entities[&ally].position;
        let slot = slot_point(spec.pred, spec.r_eng, angle_from(spec.pred, ally_at))?;
        assert!(
            !on_connected_ground(&world.map, sim_map::TerrainClass::GROUND, slot, ally_at),
            "premise: a cliff separates the ally from its nearest ring slot"
        );
        let policy = world.motion_entry(pursuer)?.policy;
        let body = world.movement.obstacles[policy.class.index()]
            .iter()
            .find(|o| o.id == ally)
            .ok_or("the ally's steering body")?;
        assert!(
            compute_ally_ring_interval(&spec, policy.radius, body, distance(body.pos, spec.pred)?)?
                .is_some(),
            "premise: the ally stands in the ring's radial band"
        );
        let bearing = angle_from(spec.pred, ally_at);
        assert!(
            !shadows.iter().any(|iv| iv.blocks(bearing)),
            "an ally across a cliff from its ring slot shadows it"
        );
        Ok(())
    }

    /// Plan Amendment 16 §20.5 test 4 (`D-H7t`, red on `main`): a ranged ring of a low-ground
    /// target reaches up onto an adjacent plateau, where an ally stands at the ring; its shadow is
    /// kept, since a pursuer at that slot would touch it. Before `D-H7t` it was dropped (the ally
    /// is not connected to the target's centre below).
    #[test]
    fn a_body_at_a_high_ground_slot_of_a_low_ground_target_shadows_that_slot(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // The ring crosses the column 0.3 past the plateau's edge; the ally stands on the plateau
        // beside that slot, its disc 0.05 past the edge.
        let (mut world, pursuer, target, ally) =
            low_target_with_ally_east(CLIFF_RING_PLATEAU, s(3, 10), s(5, 100))?;
        let (spec, shadows, free) = ring_body_shadows(&mut world, pursuer, target)?;
        let ally_at = world.entities[&ally].position;
        let bearing = angle_from(spec.pred, ally_at);
        let slot = slot_point(spec.pred, spec.r_eng, bearing)?;
        assert!(
            on_connected_ground(&world.map, sim_map::TerrainClass::GROUND, slot, ally_at)
                && !on_connected_ground(
                    &world.map,
                    sim_map::TerrainClass::GROUND,
                    spec.pred,
                    ally_at
                ),
            "premise: the ally stands on the plateau with its slot, above the target's ground"
        );
        assert!(
            shadows.iter().any(|iv| iv.blocks(bearing)),
            "the ally at a plateau slot casts no ring shadow"
        );
        assert!(
            !free.contains_angle(bearing),
            "the slot the ally occupies is offered as free"
        );
        Ok(())
    }

    /// Plan Amendment 16 §20.5 test 7 (`D-H7t`; green wherever it compiles): in test 6's scene
    /// with the target moved over the low ground ([`CliffTarget::AirBelow`]), for every body in
    /// the pursuer's ring's radial band, the slot predicate ([`occupies_ring_ground`]) equals the
    /// centre predicate it replaced on each of 50 ticks: the two agree wherever the target's
    /// centre is connected to the bodies' ground, which is why `D-H7t` moves nothing else. (It
    /// lives here, not in `tests/horizon_cliff_ring_tests.rs`, because the predicate is private.)
    #[test]
    fn the_slot_and_centre_predicates_agree_on_a_target_on_its_pursuers_ground(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{PlayerCommand, Tick, TickBundle, UnitOrder};
        let mut scene = cliff_ring_scene(CliffTarget::AirBelow)?;
        let past = checked_vec_add(cliff_target_at(CliffTarget::AirBelow), pt(4, 1, 0, 1))?;
        let mut entities = vec![scene.pursuer];
        entities.extend(scene.partners);
        let mut compared = 0_u32;
        for t in 1..=50_u32 {
            let commands = if t == 1 {
                vec![PlayerCommand {
                    player_id: PlayerId(0),
                    entities: entities.clone(),
                    order: UnitOrder::AttackMove { target: past },
                    queue: false,
                }]
            } else {
                Vec::new()
            };
            scene.world.step(&TickBundle {
                tick: Tick(t),
                commands,
                state_checksum: None,
            });
            assert!(
                scene.world.entities.contains_key(&scene.target)
                    && scene.world.entities.contains_key(&scene.pursuer),
                "premise: the scene's target and pursuer outlive the window"
            );
            scene.world.prepare_movement_snapshot_for_tests();
            let query = cliff_ring_query(&scene.world, scene.pursuer, scene.target)?;
            let (spec, _) = scene
                .world
                .build_target_spec(&query, scene.target)?
                .ok_or("the pursuer has a weapon against the target")?;
            let class = query.entry.policy.class.index();
            let actor_r = query.entry.policy.radius;
            for body in &scene.world.movement.obstacles[class] {
                if body.id == scene.target
                    || blocking_interval(
                        spec.pred,
                        spec.r_eng,
                        actor_r.saturating_add(FRONTIER_RANGED_RING_MARGIN),
                        body.pos,
                        body.radius,
                    )?
                    .is_none()
                {
                    continue;
                }
                compared += 1;
                assert_eq!(
                    occupies_ring_ground(&scene.world.map, &spec, body)?,
                    on_connected_ground(
                        &scene.world.map,
                        sim_map::TerrainClass::GROUND,
                        spec.pred,
                        body.pos,
                    ),
                    "tick {t}: the predicates disagree on body {:?}",
                    body.id
                );
            }
        }
        assert!(
            compared > 0,
            "premise: bodies stand in the ring's radial band"
        );
        Ok(())
    }
}
