//! Per-actor locomotion: following routes, arriving and chasing targets.
//!
//! Owns tick phase 5. Each actor prepares one [`MotionProposal`] from a tick-start snapshot of
//! its neighbours, and scalar pose edits and route or order edits commit together after all
//! fallible work. Earlier successful actors stay committed when a later actor is diagnosed.
//! Preparation runs in named stages over one [`MotionDraft`]: route upkeep, the arrival
//! decision, the progress check and the step, with a range check first for pursuit.
//!
//! # The rules of an order's life
//! - A route is checked when something may have invalidated it, not every tick: on a spaced
//!   schedule, when the owner's knowledge of the map changes, and when a step is refused.
//! - A unit is done when it reaches the destination, or when it touches a body that already
//!   settled on the same destination. Standing still proves nothing about a neighbour.
//! - A unit that stops getting closer rebuilds its route, and in the end gives the order up.
//! - An unreachable destination is replaced by the nearest reachable point and reported.
//! - A unit with a finite deceleration brakes at it into its destination and into its weapon's
//!   range, and glides to rest at it when its order ends without arriving (B-39, Q0067).
//! - A caster walking to a targeted cast brakes into its cast reach, or not at all when the
//!   ability stops it without deceleration; in range it halts, casts while it glides, or glides
//!   to rest and then casts, by the ability's `NoDeceleration` and `AllowMovement` ([`CastStart`],
//!   plan `2026-12-07-ability-no-deceleration`, B-283).
//!
//! Pursuit obeys the same route, steering and contact rules. Only its goal moves. A player's
//! attack order whose target its player has lost to fog is no pursuit: the unit walks, as on a
//! move order, to where the target was last seen, and the order ends there (plan
//! `2026-11-24-weapon-validation` Amendment 2, B-195; Q0106 part 1 (a)).
//!
//! A follow (plan `2026-11-26-follow-order`) is a pursuit of a unit with a dead band instead of a
//! weapon band: its submodule [`follow`] walks a follower to its target's tick-start position,
//! rests it on touch, and walks it again once the target has moved past the slop.
//!
//! # Invariants
//! - No route search runs twice for one actor within [`REPATH_COOLDOWN_TICKS`].
//! - Everything that decides an outcome is read from the tick-start snapshot or the map, so the
//!   result does not depend on the order actors are processed in beyond the committed pose.
//! - A unit whose archetype is flagged `turn_before_move` translates by its own motion on a tick
//!   only if, after that tick's hull turn, its heading equals the direction of its step (plan
//!   `2026-11-05-turn-before-move` D-1, Q0050). While the step lies further from its heading than
//!   one moving tick's turn, it turns in place at its stationary rate: it keeps its order and
//!   route, and its velocity is zero. Collision pushes are not its own motion and are not gated. Every other unit moves
//!   along its path at once while its hull follows.

use super::contact::{probe_permits, settle_on_terrain, slide_along_wall};
use super::frontier::{is_unpushable_by_obstacle, FrontierAim, FrontierQuery};
use super::grid::BodyGrid;
use super::horizon::{horizon_step, AttackWalkMode, HorizonInput, HorizonScratch};
use super::intent::{intent_heading, IntentInput, SideMemory};
use super::math::{
    checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, difference_product,
    direction, distance, within_distance,
};
use super::ring::{RingAim, RingChase};
use super::structure_reach;
use super::tuning::{
    ABANDONED_TARGET_TICKS, ARRIVAL_WITNESS_REACH, FLANK_REVERSE_TICKS,
    HORIZON_ASSIST_CLEAR_MARGIN, HORIZON_BODY_MIN_LOOKAHEAD, HORIZON_CONCAVE_FOCUS_SPAN,
    HORIZON_MELEE_NUDGE_MAX_SLACK, HORIZON_MELEE_NUDGE_RADIUS_FACTOR, HORIZON_REVERSE_SETTLE_ANGLE,
    HORIZON_WALL_RADIUS_FACTOR, HORIZON_WALL_SPEED_TICKS, PURSUIT_ROUTE_DRIFT,
    REPATH_COOLDOWN_TICKS, ROUTE_CHECK_PERIOD, ROUTE_START_TOLERANCE, SOLVER_M1_MIN_SPEED_DIV,
    STALL_ABANDON_TICKS, STALL_ARRIVAL_REACH, STALL_PROGRESS, STALL_REPATH_TICKS, STANDING_DRIFT,
    STEERING_LOOKAHEAD, TERRAIN_GUARD_HORIZON, WAIT_THRESHOLD, WAYPOINT_HANDOFF_MARGIN,
};
use super::{
    MotionPolicy, MovementInvariant, MovementLayer, MovementMathError, MovementWorkspace,
    RouteOutcome, RouteOutcomeKind,
};
use crate::catalog::{ContactRules, MovementPipeline};
use crate::entity::{Entity, MovementMemory, SlotClaim};
use crate::steering::{
    check_cluster_arrival_with, remove_blocked_velocity, steer_body, surround_side, ContactBody,
    SteeringObstacle,
};
use crate::{SimWorld, WeaponPhase};
use sim_map::{
    MapError, PathRequestWithVision, PathResult, Pathfinder, PlayerVisionMap, SimMap, TerrainClass,
};
use sim_types::{
    AbilitySpec, AllowedMovement, AnimState, AttackOrigin, EntityId, ModeDirection, MoverType,
    PerPlayer, PlayerSlot, SimAngle, SimScalar, SimVec2, Tick, UnitOrder, MAX_PLAYERS,
};
use std::ops::ControlFlow;

mod cast_facing;
mod follow;

/// An actor validated for this tick, with the rates it moves at.
#[derive(Clone, Copy)]
pub(crate) struct MotionEntry {
    pub(crate) id: EntityId,
    pub(crate) policy: MotionPolicy,
    /// Effective top speed in world units per tick, including upgrades and buffs.
    pub(crate) speed: SimScalar,
    /// This tick's own-motion budget in world units per tick: [`Self::speed`] limited by the
    /// archetype's acceleration from the speed achieved on the tick before (plan
    /// `2026-11-05-sc2-deviation-fixes` WP12). A walking unit lowers it further to brake into
    /// its destination ([`braking_speed`]).
    pub(crate) step: SimScalar,
    /// Speed lost per tick when braking, world units per tick per tick, or `None` when the
    /// archetype stops within one tick (its `deceleration` is at least its `max_speed`).
    pub(crate) deceleration: Option<SimScalar>,
    /// The actor's own motion on the tick before, world units per tick
    /// ([`Entity::own_velocity`] as the movement phase found it, before it rests every unit):
    /// what a glide carries on (plan `2026-12-03-slowing-and-no-deceleration` D-1, D-2).
    pub(crate) own_velocity: SimVec2,
    /// Authored priority for friendly contact.
    pub(crate) push_priority: u8,
    /// Hull rate in binary angle units per tick (the archetype's `turn_rate`).
    pub(crate) turn_rate: u16,
    /// Whether the hull must face a step before the unit takes it.
    pub(crate) turn_before_move: bool,
    /// Whether a blocked attacker walks round its own crowd (the archetype's `surround_walk`).
    pub(crate) surround_walk: bool,
    /// Auto-acquisition scan range in world units, edge to edge: how far a surround walk without
    /// a target goes before it ends.
    pub(crate) scan_range: SimScalar,
    /// Whether the actor is a registered structure (`map.structures()` holds its id, plan 49's
    /// foundation identity). A registered structure is no body: it is neither a steering obstacle
    /// nor a collision body, and meets units only through its footprint at their terrain radius
    /// (plan `2026-11-18-structure-contact` D-1, B-131).
    pub(crate) foundation: bool,
}

/// The nearest reachable point last found, so a group costs one region scan, not one per unit.
#[derive(Clone, Copy)]
pub(super) struct ReachCache {
    tick: u32,
    goal: SimVec2,
    /// The radius the point was found for: the mesh answers per disc size.
    radius: SimScalar,
    /// The terrain class the point was found in (plan `2026-12-10-cliff-walkers-and-jumpers`
    /// D-4): each class has its own mesh, so its own reachable set.
    class: TerrainClass,
    owner: u8,
    reachable: SimVec2,
}

/// Every edit one actor's motion makes this tick, applied together in [`Self::commit`].
struct MotionProposal {
    position: SimVec2,
    velocity: SimVec2,
    /// The facing this motion asks for; the hull turns towards it within its rate on commit.
    heading: SimAngle,
    anim: AnimState,
    clear_route: bool,
    replacement: Option<Vec<SimVec2>>,
    remove_prefix: usize,
    pop_order: bool,
    retarget: Option<SimVec2>,
    switched_target: Option<EntityId>,
    clear_target: bool,
    memory: MovementMemory,
}

impl MotionProposal {
    fn new(actor: &Entity, policy: MotionPolicy) -> Self {
        let mut memory = actor.movement;
        memory.repath_cooldown = memory.repath_cooldown.saturating_sub(1);
        memory.abandoned_ticks = memory.abandoned_ticks.saturating_sub(1);
        if memory.abandoned_ticks == 0 {
            memory.abandoned_target = None;
        }
        Self {
            position: actor.position,
            velocity: actor.velocity,
            heading: actor.heading,
            anim: actor.current_anim,
            clear_route: policy.layer == MovementLayer::Air,
            replacement: None,
            remove_prefix: 0,
            pop_order: false,
            retarget: None,
            switched_target: None,
            clear_target: false,
            memory,
        }
    }

    fn route<'a>(&'a self, actor: &'a Entity) -> &'a [SimVec2] {
        let route = match self.replacement.as_ref() {
            Some(route) => route.as_slice(),
            None if self.clear_route => &[],
            None => actor.current_funnel_waypoints.as_slice(),
        };
        &route[self.remove_prefix.min(route.len())..]
    }

    fn drop_route(&mut self) {
        self.clear_route = true;
        self.replacement = None;
        self.remove_prefix = 0;
        self.memory.corner_round = 0;
    }

    /// Consumes the route's first waypoint. The sense chosen to round a body parked on it is
    /// forgotten, unless the next waypoint lies within `reach` of it: the two are points of one
    /// arc round the same corner (plan Amendment 2), and the body is still to be rounded.
    fn pass_waypoint(&mut self, actor: &Entity, reach: SimScalar) {
        let same_arc = match *self.route(actor) {
            [passed, next, ..] => within_distance(passed, next, i128::from(reach.raw())),
            _ => false,
        };
        self.remove_prefix += 1;
        if !same_arc {
            self.memory.corner_round = 0;
        }
    }

    /// Ends a move order on arrival at `destination`.
    fn finish(&mut self, destination: SimVec2) {
        self.discard_order();
        self.anim = AnimState::Idle;
        self.memory.restart();
        self.memory.arrived_at = Some(destination);
    }

    fn discard_order(&mut self) {
        self.velocity = SimVec2::ZERO;
        self.pop_order = true;
        self.drop_route();
    }

    /// Ends an attack order whose target is gone or out of reach. The order beneath it, an
    /// attack-move the acquired target interrupted, starts afresh as after a new order: its
    /// progress is measured toward its own goal, not from the chase's best distance to the target,
    /// which a walk to a far goal never beats (B-112).
    ///
    /// The unit's `current_target` goes with the order ([`Self::commit`], B-295).
    fn end_attack(&mut self) {
        self.discard_order();
        self.memory.restart();
    }

    /// Ends an attack order on a target this unit cannot get to, and leaves that target alone.
    fn abandon_target(&mut self, target: EntityId) {
        self.discard_order();
        self.clear_target = true;
        self.memory.restart();
        self.memory.abandoned_target = Some(target);
        self.memory.abandoned_ticks = ABANDONED_TARGET_TICKS;
    }

    /// Installs a freshly searched route, dropping its first point if that is where we stand.
    fn adopt_route(
        &mut self,
        position: SimVec2,
        waypoints: Vec<SimVec2>,
    ) -> Result<(), MovementMathError> {
        self.clear_route = false;
        self.remove_prefix = 0;
        self.memory.corner_round = 0;
        if let Some(&first) = waypoints.first() {
            if distance(first, position)? <= ROUTE_START_TOLERANCE {
                self.remove_prefix = 1;
            }
        }
        self.replacement = Some(waypoints);
        Ok(())
    }

    /// Applies every edit to `actor`. A unit this motion translates turns its hull at the moving
    /// rate `turn_rate` (binary units per tick) this tick; any other keeps the stationary budget
    /// the phase started with (plan `2026-11-05-turn-before-move` D-10). Nothing spends the
    /// budget before this, the actor's one motion commit of the tick.
    fn commit(self, actor: &mut Entity, turn_rate: u16) {
        if self.position != actor.position {
            actor.hull_turn_budget = turn_rate;
        }
        actor.pos_at_tick_start = actor.position;
        actor.position = self.position;
        actor.velocity = self.velocity;
        actor.turn_hull_towards(self.heading);
        actor.current_anim = self.anim;
        actor.movement = self.memory;
        if let Some(route) = self.replacement {
            actor.current_funnel_waypoints = route;
        } else if self.clear_route {
            actor.current_funnel_waypoints.clear();
        }
        if self.remove_prefix > 0 {
            let count = self.remove_prefix.min(actor.current_funnel_waypoints.len());
            actor.current_funnel_waypoints.drain(..count);
        }
        if let Some(destination) = self.retarget {
            match actor.order_queue.front_mut() {
                Some(UnitOrder::Move { target } | UnitOrder::AttackMove { target }) => {
                    *target = destination;
                }
                // A walk to a lost target's last seen point keeps the reachable point it found.
                Some(UnitOrder::AttackTarget { target, .. } | UnitOrder::Follow { target, .. }) => {
                    if let Some(seen) = actor.movement.last_seen.as_mut() {
                        if seen.target == *target {
                            seen.point = destination;
                        }
                    }
                }
                _ => {}
            }
            if actor.has_task_order() {
                actor.task.goal = Some(destination);
            }
        }
        if let Some(new_target) = self.switched_target {
            if let Some(UnitOrder::AttackTarget {
                target,
                origin: AttackOrigin::Acquired,
            }) = actor.order_queue.front_mut()
            {
                *target = new_target;
                actor.current_target = Some(new_target);
            }
        }
        if self.clear_target {
            actor.current_target = None;
        }
        if self.pop_order {
            // Movement ends a task's leg, never the task: the task decides what comes next.
            if actor.has_task_order() {
                actor.task.goal = None;
            } else if let Some(UnitOrder::AttackTarget { .. }) = actor.order_queue.pop_front() {
                // The one place movement ends an attack order (its target gone, unavailable or
                // out of reach, or its walk to a lost target's last seen point arrived): the
                // `current_target` it named goes with it, keeping the invariant of
                // [`Entity::current_target`] (B-295). Left naming the ended target, an
                // attack-mover resumes its walk naming a dead or unavailable unit, and one whose
                // ended target is alive (concealed, loaded, lost to fog) counts as anchored in
                // combat while it stands ([`engaged_target`]).
                actor.current_target = None;
            }
        }
    }
}

pub(crate) type CastRequest = (EntityId, u8, Option<SimVec2>, Option<EntityId>);

/// A cast prepared in the walking pass, run after every walker: its request and, for a caster
/// that casts while it still glides ([`CastStart::CastGliding`]), the glide committed after the
/// cast is attempted (plan `2026-12-07-ability-no-deceleration` D-3).
pub(crate) struct PreparedCast {
    /// The caster, the ability index and the cast's targets.
    request: CastRequest,
    /// The direction of a mode switch (plan `2026-12-08-liberator-defender-viking-landing`
    /// D-1); `None` for every other cast.
    switch: Option<ModeDirection>,
    /// The caster's glide this tick, or `None` when it halts.
    glide: Option<MotionProposal>,
    /// The bearing a halting caster turns its hull towards just before the attempt, when it
    /// faces its cast only after this tick's turn (plan `2026-12-14-cast-facing` D-2); `None`
    /// when it needs no turn. A gliding caster turns in its glide's commit instead.
    turn: Option<SimAngle>,
}

/// How a caster whose targeted cast has come in range spends the tick (plan
/// `2026-12-07-ability-no-deceleration` D-3, 5.0.14 `Flags NoDeceleration` and
/// `Flags AllowMovement` of a `CAbilEffect` ability).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CastStart {
    /// The caster halts and casts now: its deceleration is instant, the ability stops it without
    /// deceleration, or it is at rest by the glide law ([`glide_step`] is zero).
    Halt,
    /// The caster casts now and glides on at its deceleration (`AllowMovement`).
    CastGliding,
    /// The caster glides on at its deceleration and keeps the order; it casts on the first tick
    /// it is at rest.
    WaitForRest,
}

/// The point a walk heads for, and how far short of it the walk brakes (plan
/// `2026-12-07-ability-no-deceleration` D-2).
#[derive(Debug, Clone, Copy)]
struct WalkGoal {
    /// The goal, world units.
    point: SimVec2,
    /// World units short of [`Self::point`] the walk brakes to rest: zero for a destination, a
    /// cast's reach for its approach, `None` for an approach that does not decelerate.
    brake_short: Option<SimScalar>,
}

enum MotionAction {
    Commit(MotionProposal),
    /// The front order is a mode switch the unit's settled stance refuses: it is dropped and the
    /// next order is prepared on the same tick (plan `2026-12-08-liberator-defender-viking-landing`
    /// D-1).
    DropSwitch,
    Pursue(EntityId, AttackOrigin),
    Cast(PreparedCast),
    /// The unit follows its front order's target ([`follow`]); prepared in entity order.
    Follow(EntityId),
}

/// The result of asking for a route.
enum RouteSearch {
    /// The goal can be reached.
    Found(PathResult),
    /// The goal cannot be reached; this route ends at the nearest point that can.
    Retargeted(SimVec2, PathResult),
    /// Nothing nearer can be reached from here.
    Blocked,
}

/// Snapshot context read by `MovementPipeline::Horizon` inside [`step_toward`].
#[derive(Clone, Copy)]
pub(super) struct HorizonContext<'a> {
    pub(super) top_speed: SimScalar,
    pub(super) attacking_at_start: &'a [(EntityId, super::AttackBand)],
    pub(super) fresh_command_ids: &'a [EntityId],
    pub(super) ignore_far: bool,
    pub(super) melee_nudge: bool,
    pub(super) attack_walk: AttackWalkMode,
    pub(super) order_continuing: bool,
}

/// Everything the step toward a waypoint reads.
struct StepContext<'a> {
    map: &'a SimMap,
    policy: MotionPolicy,
    speed: SimScalar,
    body: ContactBody,
    neighbours: &'a [SteeringObstacle],
    /// The facing a `turn_before_move` unit must reach before it steps; `None` for every other
    /// unit, whose steps are never gated by facing.
    hull: Option<HullGate>,
    /// For a unit that may walk round a crowd blocking it ([`surround_walk`]), the target it
    /// approaches (`None` for an attack-move without one); `None` for every other unit.
    #[expect(
        clippy::option_option,
        reason = "whether the unit walks, then the target it walks for, which an attack-move lacks"
    )]
    surround: Option<Option<EntityId>>,
    /// The unit's auto-acquisition scan range in world units, edge to edge.
    scan_range: SimScalar,
    /// Under the solver pipeline, the side rule's horizon factor (`contact.side_horizon_factor`,
    /// plan `2026-11-20-contact-solver` I-3a): the step steers by intent and contact is the
    /// solver's. `None` under the legacy pipeline.
    intent: Option<u8>,
    /// Under `MovementPipeline::Horizon`, the mover's top speed and tick-start engagement table.
    horizon: Option<HorizonContext<'a>>,
    /// The near reach's margin beyond the radius sum, world units ([`near_margin`]): a
    /// neighbour beyond it was listed without its ground test ([`Self::admits`]).
    near_margin: SimScalar,
}

impl StepContext<'_> {
    /// Whether `obstacle`, one of [`Self::neighbours`], lies within the near reach: the reach
    /// every rule but the side rule reads (the legacy pipeline's whole reach).
    fn is_near(&self, obstacle: &SteeringObstacle) -> bool {
        let radii = i128::from(self.body.radius.raw()) + i128::from(obstacle.radius.raw());
        within_distance(
            self.body.pos,
            obstacle.pos,
            radii + i128::from(self.near_margin.raw()),
        )
    }

    /// Whether `obstacle`, one of [`Self::neighbours`], is a neighbour by the ground test that
    /// [`gather_neighbours`] defers for bodies beyond the near reach: always for an air unit or a
    /// near body, else when the ground between the two is connected. Only the side rule reads
    /// bodies beyond the near reach.
    fn admits(&self, obstacle: &SteeringObstacle) -> bool {
        self.policy.layer == MovementLayer::Air
            || self.is_near(obstacle)
            || on_connected_ground(
                self.map,
                self.policy.step_class.max(obstacle.step_class),
                self.body.pos,
                obstacle.pos,
            )
    }
}

/// What gates a `turn_before_move` unit's step: its tick-start heading and its moving hull rate.
#[derive(Clone, Copy)]
struct HullGate {
    /// The hull's facing at the start of the tick.
    heading: SimAngle,
    /// The hull rate of a tick on which the unit translates (`turn_rate`, not the stationary
    /// rate the tick's budget starts at), in binary angle units per tick.
    rate: u16,
}

/// Whether a hull facing `heading` can face `direction` within `rate` binary angle units, so a
/// `turn_before_move` unit may take a step in that direction this tick.
///
/// The boundary is inclusive: a remaining turn equal to the rate fits (Q0050: rotate in place
/// only when the angle exceeds one tick's turn). A rate of half a turn (32 768) allows any step.
fn hull_allows_step(heading: SimAngle, direction: SimAngle, rate: u16) -> bool {
    heading.diff(direction).unsigned_abs() <= rate
}

/// Applies a `turn_before_move` unit's hull gate to the step `proposal` holds from `origin`.
///
/// The hull is asked to face the step's velocity. When that facing lies beyond one tick's turn,
/// the step is voided: the unit stays at `origin` with zero velocity and turns in place, still
/// walking. Every step-derived edit made after this reads the unmoved position and does nothing.
fn gate_step_by_facing(hull: Option<HullGate>, origin: SimVec2, proposal: &mut MotionProposal) {
    let Some(gate) = hull else {
        return;
    };
    let step = proposal.velocity;
    if step == SimVec2::ZERO {
        return;
    }
    let direction = SimAngle::atan2(step.y, step.x);
    proposal.heading = direction;
    if !hull_allows_step(gate.heading, direction, gate.rate) {
        proposal.position = origin;
        proposal.velocity = SimVec2::ZERO;
        proposal.anim = AnimState::Walk;
    }
}

/// `point` moved, if need be, into the terrain-radius domain of `policy`'s body on `map`.
fn clamp_into_domain(policy: MotionPolicy, map: &SimMap, point: SimVec2) -> SimVec2 {
    let r = policy.terrain_radius();
    let clamp = |value: SimScalar, extent: u32| {
        let high = SimScalar::from_num(extent).saturating_sub(r);
        if high < r {
            SimScalar::from_num(extent).saturating_mul(SimScalar::HALF)
        } else {
            value.clamp(r, high)
        }
    };
    SimVec2::new(clamp(point.x, map.width()), clamp(point.y, map.height()))
}

/// The target `actor` fights: its current target, or else the target of its attack order. A
/// target lost to fog, which the unit walks away from to its last seen point, is none (plan
/// `2026-11-24-weapon-validation` Amendment 2): the unit is a walker, not engaged.
pub(super) fn engaged_target(actor: &Entity) -> Option<EntityId> {
    actor
        .current_target
        .or(match actor.order_queue.front() {
            Some(UnitOrder::AttackTarget { target, .. }) => Some(*target),
            _ => None,
        })
        .filter(|&id| actor.movement.lost_target_point(id).is_none())
}

fn arithmetic(id: EntityId, source: MovementMathError) -> MovementInvariant {
    MovementInvariant::Arithmetic {
        entity: id,
        operation: "prepare locomotion",
        source,
    }
}

/// Whether two ground points lie on terrain that connects them directly for bodies of terrain
/// class `class`: the larger of the two bodies' step classes (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-4), so a cliff walker crossing an edge meets the
/// bodies on both levels while two ground bodies on two levels never touch.
pub(super) fn on_connected_ground(
    map: &SimMap,
    class: TerrainClass,
    a: SimVec2,
    b: SimVec2,
) -> bool {
    map.world_to_cell(a).ok() == map.world_to_cell(b).ok()
        || map.ground_segment_is_connected_in(class, a, b, |_, _| true)
}

/// The tick-start bodies one actor reads its neighbours from.
struct NeighbourIndex<'a> {
    grid: &'a BodyGrid,
    obstacles: &'a [SteeringObstacle],
    largest_radius: SimScalar,
}

/// The margin beyond the radius sum within which a body is a neighbour under the legacy
/// pipeline, world units: the steering lookahead and two steps at `entry`'s speed. Under the
/// solver pipeline it is the **near** reach, inside which neighbours are read by every rule.
fn near_margin(entry: MotionEntry) -> SimScalar {
    STEERING_LOOKAHEAD + entry.speed + entry.speed
}

/// Collects the bodies that can affect `entry` this tick from the tick-start snapshot.
///
/// Bodies across a cliff are left out: ground units cannot touch through terrain. Under the
/// solver pipeline (`horizon` set) the reach adds the side rule's horizon, `h · (r + r_b)` world
/// units for the largest `r_b` (plan `2026-11-20-contact-solver` WP3, I-3a); a body beyond the
/// near reach ([`near_margin`]) is listed without its ground test, which
/// [`StepContext::admits`] makes for the side rule, the only rule that reads such far bodies;
/// every other rule reads the near reach alone ([`StepContext::is_near`]).
// PERFORMANCE RATIONALE:
// Why: Scanning every body per unit is O(N^2): 160,000 pair tests per tick at 400 units. Under
// the solver the horizon widens the reach about fivefold in area, and the ground test of each
// far body walks the cells between the two (evidence §5.3: the gather tripled its share).
// What: Read candidates from a grid built once at the start of the phase, and copy the few that
// pass an exact distance test into one retained buffer. A far body's ground test is deferred to
// the rule that can act on it: the side rule, for a body that is a threat or the committed
// partner (plan Amendment 3, item 1, option 4).
// Trade-off: Copies ~56-byte records per neighbour, in exchange for flat scans downstream and
// O(N) work per tick; `out` stops growing once the densest crowd has been seen. Every rule that
// reads far bodies must ask [`StepContext::admits`]; the rules that do not read them are bounded
// by the near reach.
fn gather_neighbours(
    index: &NeighbourIndex<'_>,
    map: &SimMap,
    (entry, position): (MotionEntry, SimVec2),
    horizon_reach: SimScalar,
    out: &mut Vec<SteeringObstacle>,
) {
    out.clear();
    let near = near_margin(entry);
    let margin = near + horizon_reach;
    let reach = entry.policy.radius + index.largest_radius + margin;
    index.grid.for_each_near(position, reach, |body| {
        let obstacle = &index.obstacles[body];
        if obstacle.id == entry.id {
            return;
        }
        let radii = i128::from(entry.policy.radius.raw()) + i128::from(obstacle.radius.raw());
        if !within_distance(position, obstacle.pos, radii + i128::from(margin.raw())) {
            return;
        }
        let deferred = horizon_reach > SimScalar::ZERO
            && !within_distance(position, obstacle.pos, radii + i128::from(near.raw()));
        if entry.policy.layer == MovementLayer::Air
            || deferred
            || on_connected_ground(
                map,
                entry.policy.step_class.max(obstacle.step_class),
                position,
                obstacle.pos,
            )
        {
            out.push(*obstacle);
        }
    });
}

/// Moves `from` as far toward `to` as terrain allows, sliding along the larger axis first.
///
/// A step refused at a corner keeps most of its value along its dominant axis, while the other
/// axis can walk a unit along a wall and away from the way through.
pub(super) fn slide_target(
    map: &SimMap,
    policy: MotionPolicy,
    from: SimVec2,
    to: SimVec2,
) -> Option<SimVec2> {
    if policy.permits_segment(map, from, to) {
        return Some(to);
    }
    let along_x = SimVec2::new(to.x, from.y);
    let along_y = SimVec2::new(from.x, to.y);
    let x_dominant = to.x.raw().abs_diff(from.x.raw()) >= to.y.raw().abs_diff(from.y.raw());
    let (first, second) = if x_dominant {
        (along_x, along_y)
    } else {
        (along_y, along_x)
    };
    if policy.permits_segment(map, from, first) {
        Some(first)
    } else if policy.permits_segment(map, from, second) {
        Some(second)
    } else {
        None
    }
}

/// Runs one route search, escalating from the exact goal to the nearest reachable point.
fn search_route(
    pathfinder: &mut Pathfinder,
    map: &SimMap,
    request: &PathRequestWithVision<'_>,
    cache: &mut Option<ReachCache>,
    tick: u32,
    owner: u8,
) -> RouteSearch {
    // Physics only tests a unit's centre, so a body can stand where its disc does not fit:
    // spawned in a gap, or pushed into one. The mesh lets it leave (plan D-3: the start triangle
    // is entered whatever its width), so no narrower retry is needed.
    let request = *request;
    match pathfinder.find_path_with_vision(map, &request) {
        Ok(path) => RouteSearch::Found(path),
        Err(MapError::InvalidGoal(_) | MapError::NoPathFound { .. }) => {
            let cached = cache
                .filter(|c| {
                    (c.tick, c.goal, c.radius, c.class, c.owner)
                        == (tick, request.goal, request.radius, request.class, owner)
                })
                .map(|c| c.reachable);
            let reachable = match cached {
                Some(point) => Some(point),
                None => pathfinder
                    .nearest_reachable_point(map, &request)
                    .ok()
                    .flatten(),
            };
            let Some(reachable) = reachable else {
                return RouteSearch::Blocked;
            };
            *cache = Some(ReachCache {
                tick,
                goal: request.goal,
                radius: request.radius,
                class: request.class,
                owner,
                reachable,
            });
            let retargeted = PathRequestWithVision {
                goal: reachable,
                ..request
            };
            pathfinder
                .find_path_with_vision(map, &retargeted)
                .map_or(RouteSearch::Blocked, |path| {
                    RouteSearch::Retargeted(reachable, path)
                })
        }
        Err(_) => RouteSearch::Blocked,
    }
}

/// The route query for `actor`, seeing the map through the owner's `knowledge`, if any, in the
/// body's route class (plan `2026-12-10-cliff-walkers-and-jumpers` D-4).
fn route_request<'a>(
    actor: &Entity,
    policy: MotionPolicy,
    goal: SimVec2,
    knowledge: Option<(&'a PlayerVisionMap, &'a Vec<bool>)>,
) -> PathRequestWithVision<'a> {
    PathRequestWithVision {
        start: actor.position,
        goal,
        radius: policy.terrain_radius(),
        vision: knowledge.map(|(vision, _)| vision),
        block_unexplored_ramps: false,
        known_structures: knowledge.map(|(_, known)| known.as_slice()),
        class: policy.route_class,
    }
}

/// Whether a ground unit's centre may walk the straight leg from `start` to `end` as the route
/// search sees the map (plan `2026-12-03-movement-work-on-solver` D-K, B-263): `end` lies in the
/// body's terrain-radius domain ([`MotionPolicy::contains`]), and the centre line, a disc of
/// radius zero, passes only triangles that `request`'s knowledge opens. A structure the owner has
/// not seen is open ground here, as it is to the search; a structure it knows, and all terrain,
/// close the leg as they do to the search. With complete knowledge this is the terrain rule
/// ([`MotionPolicy::permits_segment`]) on every leg of the routing corpus (test
/// `the_centre_line_under_complete_knowledge_is_the_terrain_rule`).
///
/// Recast/Detour re-checks a path corridor with the query filter it was planned with
/// (`dtPathCorridor::isValid`, `movePosition` and `optimizePathVisibility` all take the
/// planner's `dtQueryFilter`): a route is re-checked only against what its planner could have
/// avoided. The step itself stays physical, so an unseen structure still stops the body; once it
/// is seen the knowledge changes and this test refuses the leg.
fn known_leg_permits(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    request: &PathRequestWithVision<'_>,
    policy: MotionPolicy,
    start: SimVec2,
    end: SimVec2,
) -> bool {
    let centre = PathRequestWithVision {
        start,
        goal: end,
        radius: SimScalar::ZERO,
        ..*request
    };
    policy.contains(map, end) && pathfinder.segment_is_passable(map, &centre, start, end)
}

/// Whether a stored route still works from `position`, asked with the knowledge `request` plans
/// under: a route is refused only for what its search could have avoided (D-K, B-263).
///
/// The first leg asks only whether the unit's centre can walk it ([`known_leg_permits`]). The
/// remaining legs ask the mesh predicate whether the unit's disc fits along them. A body pushed
/// into a narrow gap has a first leg its disc would not fit, and that must not cost it the route
/// it is still able to follow.
///
/// A later leg from a waypoint where the disc does not fit, up to the first where it does, leads
/// a wedged body out (plan `2026-11-20-tastar-budget` D-3) and is held to the centre line under
/// the request's knowledge ([`known_leg_permits`]), as the first leg is and as the search held
/// it, not to the true map (plan `2026-12-14-partial-knowledge-navigation` Amendment 2 part 3,
/// B-374): a structure the owner has not seen is open ground to the search that drew the leg.
fn route_is_usable(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    request: &PathRequestWithVision<'_>,
    policy: MotionPolicy,
    position: SimVec2,
    route: &[SimVec2],
) -> bool {
    let Some(&first) = route.first() else {
        return false;
    };
    if !known_leg_permits(map, pathfinder, request, policy, position, first) {
        return false;
    }
    // Legs from waypoints where the disc does not fit, up to the first where it does, lead a
    // wedged body out; they are held to the centre line under the request's knowledge (B-374).
    let mut wedged = true;
    route.windows(2).all(|leg| {
        if wedged {
            wedged = !pathfinder.segment_is_passable(map, request, leg[0], leg[0]);
        }
        if wedged {
            known_leg_permits(map, pathfinder, request, policy, leg[0], leg[1])
        } else {
            pathfinder.segment_is_passable(map, request, leg[0], leg[1])
        }
    })
}

/// Records how much of its route the unit still has to walk, returning how long it has not
/// gained ground.
///
/// Remaining length, not distance to the next waypoint, because a unit can pop waypoints and be
/// handed them back forever without getting anywhere. Only real ground gained clears the count.
fn note_progress(
    memory: &mut MovementMemory,
    position: SimVec2,
    route: &[SimVec2],
    goal: SimVec2,
) -> Result<u16, MovementMathError> {
    let legs = u16::try_from(route.len()).unwrap_or(u16::MAX);
    if memory.progress_legs != legs {
        memory.progress_legs = legs;
        memory.progress_tail = SimScalar::ZERO;
        for leg in route.windows(2) {
            memory.progress_tail = memory
                .progress_tail
                .checked_add(distance(leg[0], leg[1])?)
                .ok_or(MovementMathError::Unrepresentable)?;
        }
    }
    let next = route.first().copied().unwrap_or(goal);
    let remaining = distance(position, next)?
        .checked_add(memory.progress_tail)
        .ok_or(MovementMathError::Unrepresentable)?;
    let gained = memory.progress_best.is_none_or(|best| {
        remaining
            .checked_add(STALL_PROGRESS)
            .is_some_and(|required| required <= best)
    });
    if gained {
        memory.progress_best = Some(remaining);
        memory.stalled_ticks = 0;
    } else {
        memory.stalled_ticks = memory.stalled_ticks.saturating_add(1);
    }
    Ok(memory.stalled_ticks)
}

/// [`note_progress`] for a unit that may be queued: on a `queued` tick that gained nothing, the
/// stall count stays where it was and the best distance is kept (plan
/// `2026-11-19-crowd-edge-steering` D-4). A tick that gains ground re-arms a spent surround walk
/// on the side it last walked: the crowd in front of the unit has moved (plan
/// `2026-11-19-crowd-edge-steering-2` D-2). Returns the stall count.
fn note_queued_progress(
    memory: &mut MovementMemory,
    position: SimVec2,
    route: &[SimVec2],
    goal: SimVec2,
    queued: bool,
) -> Result<u16, MovementMathError> {
    let before = memory.stalled_ticks;
    let gained = note_progress(memory, position, route, goal)? == 0;
    if gained && memory.flank_spent {
        end_surround_walk(memory);
    }
    if queued && !gained {
        memory.stalled_ticks = before;
    }
    Ok(memory.stalled_ticks)
}

impl SimWorld {
    /// Whether `id`, given the order to cast `ability` while it stands in range, casts at once
    /// in the command phase: whether it halts for the cast ([`CastStart::Halt`], plan
    /// `2026-12-07-ability-no-deceleration` D-3). A caster that would glide (`CastGliding`,
    /// `WaitForRest`) keeps the order for the movement phase of the same tick, which starts the
    /// cast by the same rule.
    pub(crate) fn casts_at_once(
        &self,
        id: EntityId,
        ability: &AbilitySpec,
    ) -> Result<bool, MovementInvariant> {
        let entry = self.motion_entry(id)?;
        let start = cast_start(entry, ability).map_err(|e| arithmetic(id, e))?;
        Ok(start == CastStart::Halt)
    }

    pub(crate) fn motion_entry(&self, id: EntityId) -> Result<MotionEntry, MovementInvariant> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "movement actor is absent",
            })?;
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor)?;
        let foundation = self.map.structures().contains_key(&id);
        if foundation && !actor.is_immobile {
            return Err(MovementInvariant::InvalidState {
                entity: id,
                reason: "registered foundation cannot author self-motion without atomic relocation",
            });
        }
        if !policy.contains(&self.map, actor.position) {
            return Err(MovementInvariant::InvalidState {
                entity: id,
                reason: "actor is outside its current terrain-radius movement domain",
            });
        }
        if !actor.is_immobile {
            policy.validate_origin(&self.map, actor)?;
        }
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(id))?;
        // The stance's motion with research (plan `2026-12-08-zerg-burrow` D-4): base and
        // upgrades × buffs × creep (plan `2026-12-02-creep` D-7), then statuses.
        let creep = self.creep_speed_factor(arch, actor);
        let stance = self
            .stance_research()
            .entity_motion(&self.catalog, actor, arch)
            .map_err(|e| arithmetic(id, e))?;
        let speed = actor
            .speed_multiplier()
            .and_then(|multiplier| {
                stance
                    .max_speed
                    .checked_mul(multiplier)
                    .and_then(|speed| speed.checked_mul(creep))
                    .ok_or(MovementMathError::Unrepresentable)
            })
            .map(|speed| actor.status_modifiers().move_speed(speed))
            .map_err(|e| arithmetic(id, e))?;
        let motion = actor.locomotion(arch);
        let step = accelerated_speed(
            speed,
            stance.acceleration,
            stance.stance_speed,
            actor.velocity,
        );
        let deceleration =
            (stance.deceleration < stance.stance_speed).then_some(stance.deceleration);
        Ok(MotionEntry {
            id,
            policy,
            speed,
            step,
            deceleration,
            own_velocity: actor.own_velocity,
            push_priority: arch.push_priority,
            turn_rate: motion.turn_rate.raw(),
            turn_before_move: motion.turn_before_move,
            surround_walk: arch.surround_walk,
            scan_range: actor.scan_range(arch),
            foundation,
        })
    }

    /// Whether this unit stands fighting, so friendly traffic should flow around it.
    pub(crate) fn is_anchored_in_combat(&self, actor: &Entity) -> bool {
        let front_attacks = || {
            matches!(
                actor.order_queue.front(),
                Some(UnitOrder::AttackTarget { .. } | UnitOrder::AttackMove { .. })
            )
        };
        let target_lives = || {
            engaged_target(actor)
                .is_some_and(|id| self.entities.get(&id).is_some_and(Entity::is_alive))
        };
        matches!(
            actor.weapon_phase,
            WeaponPhase::RotatingToTarget { .. }
                | WeaponPhase::Windup { .. }
                | WeaponPhase::Backswing { .. }
        ) || (actor.velocity == SimVec2::ZERO && front_attacks() && target_lives())
    }

    /// Whether `actor` stands engaged, so friendly traffic does not push it: under the legacy
    /// pipeline [`Self::is_anchored_in_combat`]; under the solver pipeline, in range of a live
    /// target it attacks (plan `2026-11-20-contact-solver` Amendment 7, item 1). With hold,
    /// immobile and unpushable this is the one definition of anchored, and under the solver
    /// only contact reads it: the contact shares (C-2) and the idle-yield test of intent, which
    /// asks whether contact would push the body aside.
    pub(crate) fn engaged(&self, entry: MotionEntry, actor: &Entity) -> bool {
        if self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_solver()
        {
            self.in_range_of_live_target(entry, actor)
        } else {
            self.is_anchored_in_combat(actor)
        }
    }

    /// Whether `actor` stands within its weapon's band of a live target: its current target, or
    /// the target of its attack order.
    pub(super) fn in_range_of_live_target(&self, entry: MotionEntry, actor: &Entity) -> bool {
        let Some((id, target)) = engaged_target(actor).and_then(|id| {
            self.entities
                .get(&id)
                .filter(|t| t.is_alive())
                .map(|t| (id, t))
        }) else {
            return false;
        };
        let Ok(Some(band)) = self.pursuit_band(entry, actor, target, id, AttackOrigin::Explicit)
        else {
            return false;
        };
        distance(actor.position, target.position)
            .map(|d| i128::from(d.raw()))
            .is_ok_and(|d| d <= band.max && d >= band.min)
    }

    /// The target and weapon band of `actor`, which stands in range of a live target
    /// ([`Self::in_range_of_live_target`]), for the `Horizon` contact solve (`WP6`). A band that
    /// cannot be resolved (no weapon against the target) is empty (`min > max`) and keeps no ring.
    fn attack_band(
        &self,
        entry: MotionEntry,
        actor: &Entity,
    ) -> Result<super::AttackBand, MovementInvariant> {
        let Some(target) = engaged_target(actor) else {
            return Ok(super::AttackBand {
                target: entry.id,
                min: SimScalar::ONE,
                max: SimScalar::ZERO,
            });
        };
        let Some(target_entity) = self.entities.get(&target) else {
            return Ok(super::AttackBand {
                target,
                min: SimScalar::ONE,
                max: SimScalar::ZERO,
            });
        };
        let Some(band) =
            self.pursuit_band(entry, actor, target_entity, target, AttackOrigin::Explicit)?
        else {
            return Ok(super::AttackBand {
                target,
                min: SimScalar::ONE,
                max: SimScalar::ZERO,
            });
        };
        let min = i64::try_from(band.min)
            .map(SimScalar::from_raw)
            .map_err(|_| arithmetic(entry.id, MovementMathError::Unrepresentable))?;
        let max = i64::try_from(band.max)
            .map(SimScalar::from_raw)
            .map_err(|_| arithmetic(entry.id, MovementMathError::Unrepresentable))?;
        Ok(super::AttackBand { target, min, max })
    }

    /// Deviation D-δ (Q0095, plan Amendment 15, N): when the catalog's
    /// `contact.nudge_engaged_along_ring` is on, the unit vector from `actor`'s target to it if
    /// `actor` is a melee attacker in range of a live target that allies may nudge along its
    /// ring: never on Hold Position (nor immobile or unpushable), and only under the `Solver`
    /// pipeline. `None` otherwise.
    pub(crate) fn nudge_radial(&self, entry: MotionEntry, actor: &Entity) -> Option<SimVec2> {
        let rules = self.catalog.movement_rules().contact();
        if !rules.nudge_engaged_along_ring
            || !matches!(
                rules.pipeline,
                MovementPipeline::Solver | MovementPipeline::Horizon
            )
            || (rules.pipeline.runs_horizon()
                && matches!(actor.weapon_phase, WeaponPhase::Windup { .. }))
            || actor.cannot_be_pushed()
            || !self.in_range_of_live_target(entry, actor)
        {
            return None;
        }
        let target_id = engaged_target(actor)?;
        let target = self.entities.get(&target_id)?;
        let arch = self.catalog.get(actor.unit_type_id).ok()?;
        let target_arch = self.catalog.get(target.unit_type_id).ok()?;
        let melee = arch
            .weapon_in_stance(target.combat_plane(target_arch), actor.stance_weapons(arch))
            .is_some_and(|weapon| weapon.melee);
        if !melee {
            return None;
        }
        let (actor_pos, target_pos) = if rules.pipeline.runs_horizon() {
            (actor.pos_at_tick_start, target.pos_at_tick_start)
        } else {
            (actor.position, target.position)
        };
        let radial = direction(actor_pos, target_pos).ok()?;
        (radial != SimVec2::ZERO).then_some(radial)
    }

    /// Rule `D-H7i` (plan `2026-11-28-unified-crowd-horizon` §14.3, B-270, mechanism M5): under
    /// `MovementPipeline::Horizon`, whether `actor` received a fresh non-attack order this tick
    /// (its non-queued order was replaced by a player command, so it is in
    /// `fresh_command_ids`, and its front order is neither `AttackTarget` nor `AttackMove`), so
    /// the tick-start steering snapshot does not anchor it through [`Self::engaged`].
    ///
    /// Why it is right in general: in `StarCraft` II a move order interrupts the attack at
    /// once (stutter-stepping exists because a moving order cancels the backswing and the unit
    /// walks on the next game tick), so a unit given one is walking away, not a fighter holding
    /// ground. Read as anchored, it is a wall to every friend beside it on the first tick of any
    /// group order given mid-fight (a stutter-step, a retreat, the move-back of a firing line),
    /// and two such walls can close every bearing a walker has. The snapshot describes the
    /// order in force this tick, as `cast_moving_ally_shadow` already does for the same friend's
    /// velocity. Hold Position, immobile and unpushable units still anchor through
    /// `cannot_be_pushed`, and an attack order keeps the anchor, so allies still nudge an
    /// attacking unit only within its band. `Solver` is unchanged (S-H7).
    fn walks_off_this_tick(&self, actor: &Entity) -> bool {
        self.catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon()
            && !matches!(
                actor.order_queue.front(),
                Some(UnitOrder::AttackTarget { .. } | UnitOrder::AttackMove { .. })
            )
            && self
                .movement
                .fresh_command_ids
                .binary_search(&actor.id)
                .is_ok()
    }

    fn obstacle_of(&self, entry: MotionEntry, actor: &Entity) -> SteeringObstacle {
        let idle = matches!(actor.order_queue.front(), None | Some(UnitOrder::Idle));
        SteeringObstacle {
            id: entry.id,
            pos: actor.position,
            radius: entry.policy.radius,
            velocity: actor.velocity,
            owner: actor.owner,
            push_priority: entry.push_priority,
            anchored: actor.cannot_be_pushed()
                || (self.engaged(entry, actor) && !self.walks_off_this_tick(actor)),
            idle: actor.stands_idle(),
            settled_on: actor.movement.arrived_at.filter(|_| idle),
            resting_on: self.resting_on(actor),
            step_class: entry.policy.step_class,
        }
    }

    /// Validates this tick's actors and rebuilds the snapshot every actor steers against.
    fn prepare_movement_snapshot(&mut self, entries: &mut Vec<MotionEntry>) {
        let mut ids = std::mem::take(&mut self.movement.phase_ids);
        ids.clear();
        ids.extend(
            self.entities
                .values()
                .filter(|e| e.takes_part_in_movement())
                .map(|e| e.id),
        );
        // One steering list, grid and largest radius per collision class of the catalog (plan
        // `2026-11-25-collision-classes` D-3); the catalog is fixed for a world, so the tables
        // are sized once and only cleared afterwards.
        let classes = self.catalog.collision_class_count();
        self.movement.obstacles.resize_with(classes, Vec::new);
        self.movement.grids.resize_with(classes, Default::default);
        self.movement.largest_radius.clear();
        self.movement
            .largest_radius
            .resize(classes, SimScalar::ZERO);
        for class in &mut self.movement.obstacles {
            class.clear();
        }
        // `ids` follow the entity table's order, so the record is sorted by id.
        self.movement.tick_start.clear();
        self.movement.attacking_at_start.clear();
        let track_attacking = self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon();
        self.movement.ring_cache_used = 0;
        self.movement.ring_tagged.clear();
        self.movement.frontier_ring_used = 0;
        self.movement.frontier_ring_bodies.clear();
        self.movement.frontier_ring_terrain.clear();
        self.movement.frontier_ring_carves.clear();
        self.movement.frontier_pocket_verdicts.clear();
        self.movement.fresh_command_ids.sort_unstable();
        self.movement.fresh_command_ids.dedup();
        for &id in &ids {
            if let Some(actor) = self.entities.get(&id) {
                self.movement
                    .tick_start
                    .push((id, actor.position, actor.velocity));
            }
            match self.motion_entry(id) {
                Ok(entry) => {
                    // A body without collision (hidden, mining, or a status's suppression) is
                    // no obstacle anyone steers around, and a registered structure is no body:
                    // units meet it through its footprint, as they meet terrain (D-2 B2).
                    if let Some(actor) = self
                        .entities
                        .get(&id)
                        .filter(|a| !entry.foundation && !a.passes_through_units())
                    {
                        let obstacle = self.obstacle_of(entry, actor);
                        if track_attacking && obstacle.anchored && !actor.cannot_be_pushed() {
                            match self.attack_band(entry, actor) {
                                Ok(band) => self.movement.attacking_at_start.push((id, band)),
                                Err(error) => self.report_movement_invariant(error),
                            }
                        }
                        let class = entry.policy.class.index();
                        self.movement.obstacles[class].push(obstacle);
                        self.movement.largest_radius[class] =
                            self.movement.largest_radius[class].max(entry.policy.radius);
                    }
                    entries.push(entry);
                }
                Err(error) => self.report_movement_invariant(error),
            }
        }
        self.movement.phase_ids = ids;
        // Own motion is this phase's to write (plan `2026-12-03-slowing-and-no-deceleration`
        // D-1): every unit starts the phase at rest, and only a committed proposal writes a step.
        // A unit that takes no part, casts, or fails its preparation therefore reads zero.
        for entity in self.entities.values_mut() {
            entity.own_velocity = SimVec2::ZERO;
        }
        let (width, height) = (self.map.width(), self.map.height());
        for class in 0..classes {
            let positions = self.movement.obstacles[class].iter().map(|o| o.pos);
            self.movement.grids[class].rebuild(width, height, positions);
        }
        let navigation = self.pathfinder.nav_version();
        if navigation != self.movement.seen_nav_version {
            self.movement.seen_nav_version = navigation;
            self.movement.recheck_routes = PerPlayer::from_array([true; MAX_PLAYERS]);
        }
    }

    /// Rebuilds the movement phase's tick-start snapshot outside a tick, so a unit test can
    /// query the frontier against the world as it stands (plan `2026-11-28-unified-crowd-horizon`
    /// Amendment 7, `WP14`'s red-first tests).
    #[cfg(test)]
    pub(crate) fn prepare_movement_snapshot_for_tests(&mut self) {
        let mut entries = Vec::new();
        self.prepare_movement_snapshot(&mut entries);
    }

    pub(crate) fn advance_checked_movement(&mut self) {
        // PERFORMANCE RATIONALE:
        // Why: Proposals must not clone an Entity or allocate an ID vector per actor.
        // What: Rebuild retained validated entries/obstacles once and borrow each
        // actor while preparing compact scalar edits and optional new path ownership.
        // Trade-off: Buff/radius validation is phase-entry work; scratch capacities
        // grow at population high-water marks, while pathfinding retains its costs.
        self.reconcile_route_groups();
        self.compute_group_lanes();
        let mut entries = std::mem::take(&mut self.movement.entries);
        entries.clear();
        let mut pursuits = std::mem::take(&mut self.movement.pursuits);
        pursuits.clear();
        let mut casts = std::mem::take(&mut self.movement.casts);
        casts.clear();
        self.prepare_movement_snapshot(&mut entries);
        // Cliff jumps advance in entity order before anyone walks (plan
        // `2026-12-10-cliff-walkers-and-jumpers` D-6); an airborne jumper is in no entry.
        self.advance_cliff_jumps();
        self.movement.proposed_steps.clear();
        // The determinism probe (`set_movement_order_rotation`): the visit starts `offset` places
        // in and wraps round; offset 0 visits in entity order, as shipped.
        for &entry in super::rotated(&entries, self.movement.order_rotation) {
            // A jumper whose leg reaches a cliff it may jump leaves the ground instead of
            // walking (D-5); it reads only its own state and the map, so the order is moot.
            match self.try_begin_cliff_jump(entry) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    self.report_movement_invariant(error);
                    continue;
                }
            }
            let mut action = self.prepare_actor_motion(entry);
            // Each drop shortens the queue, so this ends.
            while matches!(action, Ok(MotionAction::DropSwitch)) {
                if let Some(actor) = self.entities.get_mut(&entry.id) {
                    actor.order_queue.pop_front();
                }
                action = self.prepare_actor_motion(entry);
            }
            match action {
                Ok(MotionAction::DropSwitch) => {}
                Ok(MotionAction::Commit(proposal)) => self.commit_motion(entry, proposal),
                Ok(MotionAction::Pursue(target, origin)) => {
                    pursuits.push((entry, target, origin));
                }
                Ok(MotionAction::Cast(cast)) => casts.push((entry, cast)),
                Ok(MotionAction::Follow(target)) => match self.follow_motion(entry, target) {
                    Ok(proposal) => self.commit_motion(entry, proposal),
                    Err(error) => self.report_movement_invariant(error),
                },
                Err(error) => self.report_movement_invariant(error),
            }
        }
        for (entry, cast) in casts.drain(..) {
            let (_, ability, pos, target) = cast.request;
            let switch = cast.switch;
            let Some(origin) = self.entities.get(&entry.id).map(|actor| actor.position) else {
                self.report_movement_invariant(MovementInvariant::InvalidState {
                    entity: entry.id,
                    reason: "prepared cast actor disappeared",
                });
                continue;
            };
            // A halting caster's turn of this tick, which brings its target within the arc
            // (plan `2026-12-14-cast-facing` D-2), lands before the attempt.
            if let Some(heading) = cast.turn {
                if let Some(actor) = self.entities.get_mut(&entry.id) {
                    actor.turn_hull_towards(heading);
                }
            }
            let attempt = match switch {
                Some(direction) => self.try_switch_prevalidated(entry.id, ability, direction, pos),
                None => self.try_execute_ability_prevalidated(entry.id, ability, pos, target),
            };
            match attempt {
                Ok(_) => {
                    if let Some(actor) = self.entities.get_mut(&entry.id) {
                        actor.pos_at_tick_start = origin;
                        if entry.policy.layer == MovementLayer::Air {
                            actor.current_funnel_waypoints.clear();
                        }
                        actor.order_queue.pop_front();
                    }
                }
                Err(source) => self.report_movement_invariant(source),
            }
            // A caster that casts while gliding commits its glide after the attempt, through the
            // one writer of its own motion (plan `2026-12-07-ability-no-deceleration` D-3).
            if let Some(glide) = cast.glide {
                self.commit_motion(entry, glide);
            }
        }
        for (entry, target, origin) in pursuits.drain(..) {
            match self.prepare_pursuit(entry, target, origin) {
                Ok(proposal) => self.commit_motion(entry, proposal),
                Err(error) => self.report_movement_invariant(error),
            }
        }
        // PERFORMANCE RATIONALE:
        // Why: The reversal meter looks up each unit's proposed step once per tick, and a map
        // keyed by entity would allocate a node per mover every tick.
        // What: Keep the steps in one retained vector, walks and pursuits appended in entity
        // order each, and sort it once by entity so lookups are binary searches.
        // Trade-off: An O(N log N) sort of an almost sorted vector per tick, for no allocation
        // in steady state and O(log N) reads.
        self.movement
            .proposed_steps
            .sort_unstable_by_key(|&(id, _)| id);
        // A jumper that left the ground this tick is no contact body (D-6, U-32).
        entries.retain(|entry| {
            self.entities
                .get(&entry.id)
                .is_some_and(|actor| !actor.is_cliff_jumping())
        });
        self.movement.entries = entries;
        self.movement.entries_are_fresh = true;
        self.movement.pursuits = pursuits;
        self.movement.casts = casts;
        self.movement.recheck_routes = PerPlayer::from_array([false; MAX_PLAYERS]);
    }

    /// Settles `proposal` on the terrain, records its step as this tick's proposed step of
    /// `entry` ([`SimWorld::proposed_step`]) and commits it to the actor, writing the settled
    /// displacement as the actor's own motion, [`Entity::own_velocity`] (plan
    /// `2026-12-03-slowing-and-no-deceleration` D-1). Contact runs later and never writes it.
    fn commit_motion(&mut self, entry: MotionEntry, mut proposal: MotionProposal) {
        self.settle_proposal(entry, &mut proposal);
        if let Some(actor) = self.entities.get_mut(&entry.id) {
            self.movement
                .proposed_steps
                .push((entry.id, proposal.velocity));
            // Both ends lie inside the map, so the difference is representable; a failure is an
            // arithmetic fault, reported once the actor is committed, its own motion read as rest.
            let own = checked_vec_sub(proposal.position, actor.position);
            actor.own_velocity = own.unwrap_or(SimVec2::ZERO);
            proposal.commit(actor, entry.turn_rate);
            if let Err(source) = own {
                self.report_movement_invariant(arithmetic(entry.id, source));
            }
        }
    }

    /// Settles the end of a walking proposal on the terrain before it is committed (plan
    /// `2026-11-11-contact-and-missiles` D-3, B-113): whatever steering mode produced it, the
    /// step may not press the body's disc deeper into a wall. A step that would slides along the
    /// wall, or the body stays where it is, as a refused step does.
    fn settle_proposal(&mut self, entry: MotionEntry, proposal: &mut MotionProposal) {
        let Some(from) = self.entities.get(&entry.id).map(|actor| actor.position) else {
            return;
        };
        match settle_on_terrain(
            &self.map,
            &mut self.pathfinder,
            entry.policy,
            from,
            from,
            proposal.position,
        ) {
            Ok(Some(end)) => proposal.position = end,
            Ok(None) => proposal.position = from,
            Err(source) => {
                proposal.position = from;
                self.report_movement_invariant(MovementInvariant::Arithmetic {
                    entity: entry.id,
                    operation: "wall contact",
                    source,
                });
            }
        }
    }

    /// Whether this tick is one on which `id`'s route gets looked at.
    fn route_check_due(&self, id: EntityId, owner: PlayerSlot) -> bool {
        self.movement.recheck_routes[owner]
            || self
                .current_tick
                .wrapping_add(id.0)
                .is_multiple_of(ROUTE_CHECK_PERIOD)
    }

    /// Prepares one actor's motion for this tick: a committed proposal, or a pursuit or cast to
    /// run after every walking actor has been prepared.
    ///
    /// Walking runs in stages over one [`MotionDraft`]: route upkeep, the arrival decision, the
    /// progress check and the step. A stage that settles the order ends the walk early.
    fn prepare_actor_motion(
        &mut self,
        entry: MotionEntry,
    ) -> Result<MotionAction, MovementInvariant> {
        let id = entry.id;
        let policy = entry.policy;
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "validated actor disappeared",
            })?;
        let proposal = MotionProposal::new(actor, policy);
        let (
            proposal,
            WalkGoal {
                point: target,
                brake_short,
            },
        ) = match self.walking_goal(entry, actor, proposal)? {
            ControlFlow::Continue(walk) => walk,
            ControlFlow::Break(action) => return Ok(action),
        };
        if !policy.contains(&self.map, target) {
            return Err(MovementInvariant::InvalidState {
                entity: id,
                reason: "active movement order is outside the current terrain-radius domain",
            });
        }
        // `MotionEntry` creation already rejected owners without a slot (`effective_max_speed`).
        let owner = actor
            .owner
            .slot()
            .ok_or_else(|| arithmetic(id, MovementMathError::InvalidOwner(actor.owner)))?;
        // Fresh knowledge of the map cannot wait out a cooldown: the route may lead into a wall.
        let map_news = self.movement.recheck_routes[owner];
        let cooled_down = proposal.memory.repath_cooldown == 0 || map_news;
        let check_route = self.route_check_due(id, owner);
        let knowledge = self
            .vision_aware_pathfinding
            .then_some((&self.vision_maps[owner], &self.known_blocked_cells[owner]));
        let mut draft = MotionDraft {
            entry,
            actor,
            proposal,
            goal: target,
            request: route_request(actor, policy, target, knowledge),
            tick: Tick(self.current_tick),
            ground: policy.layer == MovementLayer::Ground,
            cooled_down,
        };
        let mut scene = MotionScene {
            map: &self.map,
            pathfinder: &mut self.pathfinder,
            movement: &mut self.movement,
            current_tick: self.current_tick,
            route_groups: &self.route_groups,
            lane_tolerance: self.catalog.movement_rules().lane_tolerance_permille(),
            contact: self.catalog.movement_rules().contact(),
        };
        let mut neighbours = std::mem::take(&mut scene.movement.neighbours);
        let walked = draft.walk(
            &mut scene,
            &mut neighbours,
            (check_route, map_news),
            brake_short,
        );
        scene.movement.neighbours = neighbours;
        walked?;
        Ok(MotionAction::Commit(draft.proposal))
    }

    /// Settles an actor that does not walk this tick, or finds the point its order walks to.
    ///
    /// Breaks with the finished action for a unit that holds, winds up a weapon that does not fire
    /// while moving ([`Self::wind_up_motion`]), pursues, casts or has nothing to do. Continues with
    /// the proposal and the goal in world units, with how far short of it the walk brakes.
    fn walking_goal(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        mut proposal: MotionProposal,
    ) -> Result<ControlFlow<MotionAction, (MotionProposal, WalkGoal)>, MovementInvariant> {
        let id = entry.id;
        if actor.is_action_locked() {
            // Stunned or locked after a cast (plan `2026-11-10-spellcaster-mechanics` D-7.4):
            // the unit stands, keeping its orders for when the lock ends.
            proposal.clear_route = false;
            proposal.velocity = SimVec2::ZERO;
            if proposal.anim == AnimState::Walk {
                proposal.anim = AnimState::Idle;
            }
            return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
        }
        if actor.is_on_hold() || actor.is_immobile || actor.channeling_remaining_ticks > 0 {
            // A cast queued behind an anchored unit's orders runs when it reaches the front
            // (plan `2026-11-09-client-mode-commands` D-6b): a sieged tank told to focus and
            // then, with Shift, to unsiege, unsieges once the target is gone. A channelling unit
            // finishes its channel first, as the cast's own admission requires.
            if let Some(action) = self.anchored_front_cast(id, actor, &mut proposal) {
                return Ok(ControlFlow::Break(action));
            }
            proposal.clear_route = false;
            if self.stands_anchored(actor) {
                proposal.velocity = SimVec2::ZERO;
            } else {
                self.coast(entry, actor, &mut proposal)?;
            }
            return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
        }
        match self.wind_up_motion(actor)? {
            WindUp::Free => {}
            WindUp::Hold => {
                proposal.velocity = SimVec2::ZERO;
                return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
            }
            WindUp::Glide(target) => {
                self.glide_through_wind_up(entry, actor, target, &mut proposal)?;
                return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
            }
        }
        let mut brake_short = Some(SimScalar::ZERO);
        let target = match actor.order_queue.front() {
            Some(UnitOrder::Move { target } | UnitOrder::AttackMove { target }) => *target,
            Some(_) if actor.has_task_order() && actor.task.goal.is_some() => {
                actor.task.goal.unwrap_or(actor.position)
            }
            Some(&UnitOrder::AttackTarget { target, origin }) => {
                match self.last_seen_goal(entry, actor, target, origin) {
                    Some(goal) => goal,
                    None => return Ok(ControlFlow::Break(MotionAction::Pursue(target, origin))),
                }
            }
            // A follow walks by its own rules (plan `2026-11-26-follow-order` D-3), unless its
            // enemy target is lost to fog: then it walks, as a move, to where the target was
            // last seen, and ends there (D-5).
            Some(&UnitOrder::Follow { target, .. }) => {
                match self.follow_lost_goal(entry, actor, target) {
                    Some(goal) => goal,
                    None => return Ok(ControlFlow::Break(MotionAction::Follow(target))),
                }
            }
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }) => {
                // An effect ability out of range walks toward its target first (plan
                // `2026-11-10-spellcaster-mechanics` D-7.1); the goal stays inside the domain. It
                // brakes into its reach unless the ability stops without deceleration (plan
                // `2026-12-07-ability-no-deceleration` D-2).
                let request = (id, ability_index, target_pos, target_entity);
                let Some(ability) = self.cast_ability(actor, ability_index) else {
                    return Ok(ControlFlow::Break(MotionAction::Cast(PreparedCast {
                        request,
                        switch: None,
                        glide: None,
                        turn: None,
                    })));
                };
                let Some((goal, reach)) =
                    self.cast_approach_goal(actor, ability, target_pos, target_entity)
                else {
                    let start = cast_start(entry, ability).map_err(|e| arithmetic(id, e))?;
                    return self.start_cast(entry, actor, (request, None), start, proposal);
                };
                brake_short = (!ability.stops_without_deceleration).then_some(reach);
                clamp_into_domain(entry.policy, &self.map, goal)
            }
            Some(&UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }) => {
                return self.switch_motion(
                    entry,
                    actor,
                    (ability_index, direction, target),
                    proposal,
                )
            }
            _ => {
                self.coast(entry, actor, &mut proposal)?;
                if proposal.velocity == SimVec2::ZERO && proposal.anim == AnimState::Walk {
                    proposal.anim = AnimState::Idle;
                }
                return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
            }
        };
        Ok(ControlFlow::Continue((
            proposal,
            WalkGoal {
                point: target,
                brake_short,
            },
        )))
    }

    /// Whether anchored `actor` stands still this tick: an immobile or channelling unit, but for
    /// a channel into a mode that glides to rest, which coasts as an idle unit does (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-6). A unit merely holding coasts.
    fn stands_anchored(&self, actor: &Entity) -> bool {
        (actor.is_immobile || actor.channeling_remaining_ticks > 0)
            && !self
                .catalog
                .get(actor.unit_type_id)
                .is_ok_and(|arch| crate::world::mode_switch::mode_channel_glides(actor, arch))
    }

    /// The cast an anchored unit (holding, immobile or channelling) makes of its front order
    /// (plan `2026-11-09-client-mode-commands` D-6b: a sieged tank told to focus and then, with
    /// Shift, to unsiege, unsieges once the target is gone): a cast or a mode switch, once no
    /// channel runs; a switch its settled stance refuses is dropped (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1). A caster that does not face its
    /// target after this tick's turn stands and turns instead: `None`, with `proposal`'s heading
    /// set to the target's bearing (plan `2026-12-14-cast-facing` D-2). `None` for any other
    /// front order.
    fn anchored_front_cast(
        &self,
        id: EntityId,
        actor: &Entity,
        proposal: &mut MotionProposal,
    ) -> Option<MotionAction> {
        if actor.channeling_remaining_ticks > 0 {
            return None;
        }
        if self.front_switch_refused(actor) {
            return Some(MotionAction::DropSwitch);
        }
        let (request, switch) = match actor.order_queue.front() {
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }) => ((id, ability_index, target_pos, target_entity), None),
            Some(&UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }) => ((id, ability_index, target, None), Some(direction)),
            _ => return None,
        };
        // An anchored caster turns in place (plan `2026-12-14-cast-facing` D-2, §2.2 rule 6):
        // it casts once it faces, else it stands and turns towards its target.
        let (_, ability_index, target_pos, target_entity) = request;
        let mut turn = None;
        if let Some(facing) =
            self.cast_facing_of(actor, (ability_index, target_pos, target_entity), switch)
        {
            let (after, faces) =
                cast_facing::cast_facing(actor.heading, facing, actor.hull_turn_budget);
            if !faces {
                proposal.heading = facing.bearing.unwrap_or(actor.heading);
                return None;
            }
            turn = (after != actor.heading).then_some(after);
        }
        Some(MotionAction::Cast(PreparedCast {
            request,
            switch,
            glide: None,
            turn,
        }))
    }

    /// The motion of a mobile unit whose front order is a mode switch (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1, D-3): dropped when its settled stance
    /// refuses it; a switch into a zoned mode first walks until its point is in reach, as a
    /// targeted cast does; any other waits for rest and is cast where the unit stands, as a mode
    /// toggle always has.
    fn switch_motion(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        (ability_index, direction, target): (u8, ModeDirection, Option<SimVec2>),
        proposal: MotionProposal,
    ) -> Result<ControlFlow<MotionAction, (MotionProposal, WalkGoal)>, MovementInvariant> {
        let id = entry.id;
        if self.front_switch_refused(actor) {
            return Ok(ControlFlow::Break(MotionAction::DropSwitch));
        }
        let request = (id, ability_index, target, None);
        let Some(ability) = self.cast_ability(actor, ability_index) else {
            return Ok(ControlFlow::Break(MotionAction::Cast(PreparedCast {
                request,
                switch: Some(direction),
                glide: None,
                turn: None,
            })));
        };
        let approach = target
            .filter(|_| {
                self.catalog.get(actor.unit_type_id).is_ok_and(|arch| {
                    crate::world::mode_switch::approaches_point(arch, ability_index, direction)
                })
            })
            .and_then(|point| self.switch_approach_goal(actor, ability, point));
        let Some((goal, reach)) = approach else {
            let mut start = cast_start(entry, ability).map_err(|e| arithmetic(id, e))?;
            // A switch into a mode that glides to rest does not wait for rest (plan
            // `2026-12-12-sc2-mechanic-gaps` D-6, 5.0.14 `WaitUntilStopped 0`).
            if start == CastStart::WaitForRest
                && self.catalog.get(actor.unit_type_id).is_ok_and(|arch| {
                    crate::world::mode_switch::switch_glides(arch, ability_index, direction)
                })
            {
                start = CastStart::CastGliding;
            }
            return self.start_cast(entry, actor, (request, Some(direction)), start, proposal);
        };
        Ok(ControlFlow::Continue((
            proposal,
            WalkGoal {
                point: clamp_into_domain(entry.policy, &self.map, goal),
                brake_short: (!ability.stops_without_deceleration).then_some(reach),
            },
        )))
    }

    /// The action of a caster on the tick its targeted cast comes in range, by its
    /// [`CastStart`] (plan `2026-12-07-ability-no-deceleration` D-3): a halt casts with no step;
    /// a cast while gliding casts and carries the glide, committed after the attempt; a wait for
    /// rest commits the glide and keeps the order at the front. The glide is the B-39 glide
    /// along the caster's own motion, settled on terrain ([`settle_glide`]).
    fn start_cast(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        (request, switch): (CastRequest, Option<ModeDirection>),
        start: CastStart,
        mut proposal: MotionProposal,
    ) -> Result<ControlFlow<MotionAction, (MotionProposal, WalkGoal)>, MovementInvariant> {
        let (_, ability_index, target_pos, target_entity) = request;
        let facing = self.cast_facing_of(actor, (ability_index, target_pos, target_entity), switch);
        if start == CastStart::Halt {
            let Some(facing) = facing else {
                return Ok(ControlFlow::Break(MotionAction::Cast(PreparedCast {
                    request,
                    switch,
                    glide: None,
                    turn: None,
                })));
            };
            // A halting caster turns in place (plan `2026-12-14-cast-facing` D-2): it casts
            // once the turn brings its target within the arc, else it stands and turns.
            let (after, faces) =
                cast_facing::cast_facing(actor.heading, facing, actor.hull_turn_budget);
            if faces {
                return Ok(ControlFlow::Break(MotionAction::Cast(PreparedCast {
                    request,
                    switch,
                    glide: None,
                    turn: (after != actor.heading).then_some(after),
                })));
            }
            proposal.clear_route = false;
            proposal.velocity = SimVec2::ZERO;
            proposal.heading = facing.bearing.unwrap_or(actor.heading);
            if proposal.anim == AnimState::Walk {
                proposal.anim = AnimState::Idle;
            }
            return Ok(ControlFlow::Break(MotionAction::Commit(proposal)));
        }
        let fault = |e| arithmetic(entry.id, e);
        let step = glide_step(entry).map_err(fault)?;
        proposal.clear_route = false;
        settle_glide(&self.map, entry, actor, step, &mut proposal).map_err(fault)?;
        // A gliding caster turns towards its target while it glides (Q0220 U-61) and casts on
        // the first tick it both may and faces (plan `2026-12-14-cast-facing` D-2).
        let faces = facing.is_none_or(|facing| {
            let budget = cast_facing::commit_budget(entry, actor, proposal.position);
            let (after, faces) = cast_facing::cast_facing(actor.heading, facing, budget);
            if after != actor.heading || !faces {
                proposal.heading = facing.bearing.unwrap_or(actor.heading);
            }
            faces
        });
        Ok(ControlFlow::Break(match start {
            CastStart::CastGliding if faces => MotionAction::Cast(PreparedCast {
                request,
                switch,
                glide: Some(proposal),
                turn: None,
            }),
            CastStart::Halt | CastStart::CastGliding | CastStart::WaitForRest => {
                MotionAction::Commit(proposal)
            }
        }))
    }

    /// The point a unit under its player's attack order walks to instead of pursuing `target`:
    /// where its player last saw the target, once the target is lost to fog and while pursuit
    /// would still chase it (plan `2026-11-24-weapon-validation` Amendment 2, B-195; Q0106 part
    /// 1 (a)). The point is clamped into the unit's domain, as a cast's approach is. The walk is
    /// a move order's: it stops there and the order ends ([`MotionProposal::finish`] pops it).
    /// `None` while the target is seen, never seen under the order, or gone; pursuit decides then.
    /// Acquisition writes the sighting in phase 4 ([`MovementMemory::sight`]), so the answer does
    /// not depend on the order actors move in.
    fn last_seen_goal(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: EntityId,
        origin: AttackOrigin,
    ) -> Option<SimVec2> {
        let point = actor
            .movement
            .lost_target_point(target)
            .filter(|_| origin == AttackOrigin::Explicit)?;
        self.is_entity_available_for_combat(actor.owner, target)
            .then(|| clamp_into_domain(entry.policy, &self.map, point))
    }

    /// How `actor`'s swing lets it move this tick (plan `2026-12-03-slowing-and-no-deceleration`
    /// D-5, B-178; plan `2026-11-23-turret-wind-up` D-6, B-90, B-45): outside a wind-up, or for a
    /// weapon that fires on the move (`Moving`), its order moves it ([`WindUp::Free`]); a
    /// `Slowing` weapon lets it glide on at its deceleration through the wind-up
    /// ([`WindUp::Glide`]); a `Stopped` or `NoDeceleration` weapon, or a swing with no weapon to
    /// resolve (the engine default), holds it ([`WindUp::Hold`]). The mount plays no part.
    ///
    /// The weapon of the swing is the one the combat phase resolves for it (plan
    /// `2026-11-23-turret-wind-up` Amendment 2): against the plane of the swing's bound target; a
    /// sieged unit's siege weapon first. A swing whose target is gone holds nothing (plan
    /// `2026-11-25-wind-up-and-hold-facing` D-2, B-207): in a full tick
    /// [`SimWorld::end_lost_swings`] has already ended it, and any other lost swing, before the
    /// movement phase; only a direct call of the movement phase can still find one. Every
    /// movement pipeline calls this through [`Self::walking_goal`], before pursuit.
    fn wind_up_motion(&self, actor: &Entity) -> Result<WindUp, MovementInvariant> {
        let WeaponPhase::Windup { target_id, .. } = actor.weapon_phase else {
            return Ok(WindUp::Free);
        };
        let Some(target) = self.entities.get(&target_id) else {
            return Ok(WindUp::Free);
        };
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(actor.id))?;
        // The plane the weapon phase's target snapshot gives a target of unknown type.
        let plane = self
            .catalog
            .get(target.unit_type_id)
            .map_or(MoverType::Ground, |arch| target.combat_plane(arch));
        let Some(weapon) = arch.weapon_in_stance(plane, actor.stance_weapons(arch)) else {
            return Ok(WindUp::Hold);
        };
        Ok(match weapon.allowed_movement {
            AllowedMovement::Moving => WindUp::Free,
            AllowedMovement::Slowing if !weapon.stops_without_deceleration => {
                WindUp::Glide(target_id)
            }
            AllowedMovement::Slowing | AllowedMovement::Stopped => WindUp::Hold,
        })
    }

    /// A `Slowing` wind-up's motion (D-5): the unit's order does not walk it; it glides on along
    /// its own motion at its deceleration, cut at its band of the swing's `target` as a stop to
    /// attack is ([`Pursuit::stop_to_attack`]), so the invariant "an engaged attacker is in its
    /// band" holds through the swing. A unit whose deceleration is instant glides zero: it holds.
    fn glide_through_wind_up(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target_id: EntityId,
        proposal: &mut MotionProposal,
    ) -> Result<(), MovementInvariant> {
        let fault = |e| arithmetic(entry.id, e);
        let mut step = glide_step(entry).map_err(fault)?;
        if step != SimVec2::ZERO {
            let band = match self.entities.get(&target_id) {
                Some(target) => {
                    self.pursuit_band(entry, actor, target, target_id, AttackOrigin::Explicit)?
                }
                None => None,
            };
            step = match band {
                Some(band) => band_cut(actor.position, step, band.target_pos, (band.min, band.max))
                    .map_err(fault)?,
                None => SimVec2::ZERO,
            };
        }
        settle_glide(&self.map, entry, actor, step, proposal).map_err(fault)?;
        Ok(())
    }

    /// Settles a unit with no walk this tick, whose order ended without arriving or which holds
    /// (B-39, the owner's answer to Q0067): a unit with a finite deceleration glides on along its
    /// own motion of the tick before ([`MotionEntry::own_velocity`]), losing its deceleration each
    /// tick until it rests; terrain that refuses the glide stops it at once. Any other unit rests
    /// now; its animation is the caller's. A push is not own motion, so a pushed unit at rest does
    /// not glide (plan `2026-12-03-slowing-and-no-deceleration` D-1).
    ///
    /// Only a unit still walking glides: the phases that stop a unit outside movement, a task's
    /// arrival or end and a worker entering the structure it gathers in, end its walk animation,
    /// and with it its momentum (as-built note of plan `2026-12-03-slowing-and-no-deceleration`
    /// WP2). A stop to attack inside the band glides by [`Pursuit::stop_to_attack`] instead.
    fn coast(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        proposal: &mut MotionProposal,
    ) -> Result<(), MovementInvariant> {
        let step = if actor.current_anim == AnimState::Walk {
            glide_step(entry).map_err(|e| arithmetic(entry.id, e))?
        } else {
            SimVec2::ZERO
        };
        settle_glide(&self.map, entry, actor, step, proposal)
            .map(|_| ())
            .map_err(|e| arithmetic(entry.id, e))
    }

    /// Prepares one pursuer's motion toward `target_id`: aim when in range, otherwise chase.
    ///
    /// The range check runs first and needs the whole world. Under the solver pipeline the ring
    /// rule then decides whether the unit stands for want of room (plan
    /// `2026-11-20-contact-solver` Amendment 7, item 2). The chase then runs in stages over a
    /// [`MotionDraft`], like walking, with the target's position as the goal.
    fn prepare_pursuit(
        &mut self,
        entry: MotionEntry,
        mut target_id: EntityId,
        origin: AttackOrigin,
    ) -> Result<MotionProposal, MovementInvariant> {
        let (mut proposal, mut pursuit) = match self.start_pursuit(entry, target_id, origin)? {
            PursuitStart::Settled(proposal) => return Ok(proposal),
            PursuitStart::Chase(proposal, pursuit) => (proposal, pursuit),
        };
        let pipeline = self.catalog.movement_rules().contact().pipeline;
        if pipeline.runs_horizon() && pursuit.max > 0 {
            if self.apply_horizon_frontier(entry, &mut target_id, &mut pursuit, &mut proposal)? {
                return Ok(proposal);
            }
        } else if pipeline.runs_solver() && pursuit.max > 0 {
            let position = self
                .entities
                .get(&entry.id)
                .map_or(SimVec2::ZERO, |a| a.position);
            let leash = (pursuit.origin == AttackOrigin::Acquired).then(|| {
                (
                    proposal.memory.leash_origin.unwrap_or(position),
                    pursuit.leash,
                )
            });
            let kept = proposal.memory.slot.filter(|gap| gap.target == target_id);
            let aim = self.ring_aim(RingChase {
                entry,
                position,
                target: target_id,
                band_max: pursuit.max,
                leash,
                kept: kept.map(|gap| gap.point),
            })?;
            proposal.memory.slot = None;
            match aim {
                RingAim::Stand => {
                    // G-6: no free angle on the ring; the order stays and no stall accrues
                    // (Q0089).
                    proposal.velocity = SimVec2::ZERO;
                    proposal.anim = AnimState::Idle;
                    return Ok(proposal);
                }
                RingAim::Straight => {}
                RingAim::Gap(_, point) => {
                    // A unit walking to a gap measures its progress to the gap point; a new
                    // gap starts that measure afresh.
                    if kept.is_none_or(|gap| gap.point != point) {
                        proposal.memory.progress_best = None;
                    }
                    proposal.memory.slot = Some(SlotClaim {
                        target: target_id,
                        point,
                    });
                    pursuit.gap = Some(point);
                }
            }
        }
        self.chase_target(entry, target_id, proposal, &pursuit)
    }

    /// Evaluates the `Horizon` open-arc frontier (and spillover retargeting for `Acquired` orders),
    /// returning `true` when the tick's proposal is already settled.
    fn apply_horizon_frontier(
        &mut self,
        entry: MotionEntry,
        target_id: &mut EntityId,
        pursuit: &mut Pursuit,
        proposal: &mut MotionProposal,
    ) -> Result<bool, MovementInvariant> {
        let Some((owner, position)) = self.entities.get(&entry.id).map(|a| (a.owner, a.position))
        else {
            return Ok(false);
        };
        let leash = (pursuit.origin == AttackOrigin::Acquired).then(|| {
            (
                proposal.memory.leash_origin.unwrap_or(position),
                pursuit.leash,
            )
        });
        let kept_slot = proposal.memory.slot.map(|s| (s.target, s.point));
        let decision = self.frontier_aim(FrontierQuery {
            entry,
            owner,
            position,
            current_target: *target_id,
            origin: pursuit.origin,
            leash,
            kept_slot,
            prev_velocity: proposal.velocity,
            side_pref: proposal.memory.side_pref,
        })?;
        let chosen_target = match decision {
            FrontierAim::Straight { target, .. }
            | FrontierAim::Gap { target, .. }
            | FrontierAim::Stand { target } => target,
        };
        if chosen_target != *target_id && pursuit.origin == AttackOrigin::Acquired {
            let (Some(actor), Some(next_target)) = (
                self.entities.get(&entry.id),
                self.entities.get(&chosen_target),
            ) else {
                return Ok(false);
            };
            if let Some(next_pursuit) =
                self.pursuit_band(entry, actor, next_target, chosen_target, pursuit.origin)?
            {
                proposal.switched_target = Some(chosen_target);
                // `D-H7e`: automatic targeting will not take the unit straight back to the full
                // ring it left, even while that ring is the enemy it would choose.
                proposal.memory.left_target = Some(*target_id);
                proposal.drop_route();
                proposal.memory.progress_best = None;
                proposal.memory.stalled_ticks = 0;
                *target_id = chosen_target;
                *pursuit = next_pursuit;
                let (target_at, _) = self.pursued_motion(chosen_target, next_target);
                let in_reach =
                    pursuit.aim_if_in_range(&self.map, entry, actor, target_at, proposal)?;
                self.note_chase_in_reach(proposal, in_reach);
                if in_reach {
                    proposal.memory.slot = Some(SlotClaim {
                        target: chosen_target,
                        point: target_at,
                    });
                    return Ok(true);
                }
            }
        }
        match decision {
            FrontierAim::Stand { target } => {
                proposal.memory.slot = Some(SlotClaim {
                    target,
                    point: position,
                });
                proposal.velocity = SimVec2::ZERO;
                proposal.anim = AnimState::Idle;
                Ok(true)
            }
            FrontierAim::Straight { target, ring_point } => {
                proposal.memory.slot = Some(SlotClaim {
                    target,
                    point: ring_point,
                });
                Ok(false)
            }
            FrontierAim::Gap {
                target,
                aim_point,
                ring_point,
            } => {
                if kept_slot.is_none_or(|(t, pt)| t != target || pt != ring_point) {
                    proposal.memory.progress_best = None;
                }
                proposal.memory.slot = Some(SlotClaim {
                    target,
                    point: ring_point,
                });
                pursuit.gap = Some(aim_point);
                Ok(false)
            }
        }
    }

    /// Records in `proposal`'s memory whether the pursuit stands in its weapon's band of its
    /// target this tick (`in_reach`, [`Pursuit::aim_if_in_range`]), under the horizon pipeline
    /// only: automatic targeting reads it next tick to tell a target that left reach from a chase
    /// never in reach (`MovementMemory::chase_in_reach`; plan `2026-11-28-unified-crowd-horizon`
    /// Amendment 28, `D-H11′`). Other pipelines leave it cleared.
    fn note_chase_in_reach(&self, proposal: &mut MotionProposal, in_reach: bool) {
        if self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon()
        {
            proposal.memory.chase_in_reach = in_reach;
        }
    }

    /// The pursuit's first stage: a proposal that settles the tick when the target is gone, the
    /// unit has no weapon against it, or it stands in range and aims; otherwise the chase's
    /// facts.
    fn start_pursuit(
        &self,
        entry: MotionEntry,
        target_id: EntityId,
        origin: AttackOrigin,
    ) -> Result<PursuitStart, MovementInvariant> {
        let id = entry.id;
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "validated pursuer disappeared",
            })?;
        let mut proposal = MotionProposal::new(actor, entry.policy);
        if !self.is_entity_available_for_combat(actor.owner, target_id) {
            proposal.end_attack();
            self.coast(entry, actor, &mut proposal)?;
            return Ok(PursuitStart::Settled(proposal));
        }
        let target = self
            .entities
            .get(&target_id)
            .ok_or(MovementInvariant::InvalidState {
                entity: target_id,
                reason: "available target disappeared",
            })?;
        let Some(pursuit) = self.pursuit_band(entry, actor, target, target_id, origin)? else {
            proposal.end_attack();
            self.coast(entry, actor, &mut proposal)?;
            return Ok(PursuitStart::Settled(proposal));
        };
        let (target_at, _) = self.pursued_motion(target_id, target);
        // A strafing weapon never stands in range to aim (plan
        // `2026-12-03-movement-work-on-solver` D-S2): the unit flies its pass's goal at top
        // speed, and has no band ring to stand on, so the ring rule leaves its chase straight.
        if let Some((strafe, target_radius)) = self.strafe_against(id, actor, target)? {
            let tick = super::strafe::StrafeTick {
                position: actor.position,
                heading: actor.heading,
                radius: entry.policy.radius,
                target_at,
                target_radius,
                step: entry.step,
            };
            let goal = super::strafe::strafe_goal(strafe, tick, &mut proposal.memory, |point| {
                clamp_into_domain(entry.policy, &self.map, point)
            })
            .map_err(|e| arithmetic(id, e))?;
            let pass = Pursuit {
                max: 0,
                min: 0,
                gap: Some(goal),
                ..pursuit
            };
            self.note_chase_in_reach(&mut proposal, false);
            return Ok(PursuitStart::Chase(proposal, pass));
        }
        let in_reach =
            pursuit.aim_if_in_range(&self.map, entry, actor, target_at, &mut proposal)?;
        self.note_chase_in_reach(&mut proposal, in_reach);
        if in_reach {
            return Ok(PursuitStart::Settled(proposal));
        }
        Ok(PursuitStart::Chase(proposal, pursuit))
    }

    /// The chase toward `target_id` as a [`MotionDraft`], once the unit is out of range.
    fn chase_target(
        &mut self,
        entry: MotionEntry,
        target_id: EntityId,
        proposal: MotionProposal,
        pursuit: &Pursuit,
    ) -> Result<MotionProposal, MovementInvariant> {
        let id = entry.id;
        let policy = entry.policy;
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "validated pursuer disappeared",
            })?;
        let goal = if let Some(point) = pursuit.gap {
            point
        } else {
            let target = self
                .entities
                .get(&target_id)
                .ok_or(MovementInvariant::InvalidState {
                    entity: target_id,
                    reason: "available target disappeared",
                })?;
            self.pursued_motion(target_id, target).0
        };
        // `MotionEntry` creation already rejected owners without a slot (`effective_max_speed`).
        let owner = actor
            .owner
            .slot()
            .ok_or_else(|| arithmetic(id, MovementMathError::InvalidOwner(actor.owner)))?;
        let knowledge = self
            .vision_aware_pathfinding
            .then_some((&self.vision_maps[owner], &self.known_blocked_cells[owner]));
        let mut draft = MotionDraft {
            entry,
            actor,
            goal,
            request: route_request(actor, policy, goal, knowledge),
            tick: Tick(self.current_tick),
            ground: policy.layer == MovementLayer::Ground,
            cooled_down: proposal.memory.repath_cooldown == 0,
            proposal,
        };
        let mut scene = MotionScene {
            map: &self.map,
            pathfinder: &mut self.pathfinder,
            movement: &mut self.movement,
            current_tick: self.current_tick,
            route_groups: &self.route_groups,
            lane_tolerance: self.catalog.movement_rules().lane_tolerance_permille(),
            contact: self.catalog.movement_rules().contact(),
        };
        let mut neighbours = std::mem::take(&mut scene.movement.neighbours);
        let chased = draft.chase(&mut scene, &mut neighbours, pursuit);
        scene.movement.neighbours = neighbours;
        chased?;
        Ok(draft.proposal)
    }

    /// Where a pursuer sees its target, world units, and the target's last displacement, world
    /// units per tick: under the solver pipeline the target's tick-start position and motion
    /// (plan `2026-11-20-contact-solver` WP5, §5.4), so a pursuer processed after its target does
    /// not see where the target went this tick; under the legacy pipeline the live entity.
    fn pursued_motion(&self, target_id: EntityId, target: &Entity) -> (SimVec2, SimVec2) {
        if self
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_solver()
        {
            self.tick_start_motion(target_id)
        } else {
            (target.position, target.velocity)
        }
    }

    /// The range band `actor` attacks `target` from, or `None` when it has no weapon against it.
    ///
    /// Range is measured between body centres, so both radii are added to the weapon's reach.
    pub(super) fn pursuit_band(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: &Entity,
        target_id: EntityId,
        origin: AttackOrigin,
    ) -> Result<Option<Pursuit>, MovementInvariant> {
        let id = entry.id;
        let target_policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), target)?;
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(id))?;
        let target_arch = self
            .catalog
            .get(target.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(target_id))?;
        let Some(weapon) =
            arch.weapon_in_stance(target.combat_plane(target_arch), actor.stance_weapons(arch))
        else {
            return Ok(None);
        };
        if self.player_upgrades.get(actor.owner).is_none() {
            return Err(arithmetic(id, MovementMathError::InvalidOwner(actor.owner)));
        }
        // The one range rule of plan `2026-12-10-weapon-and-ability-range-upgrades` D-3, then
        // statuses, as acquisition and the weapon step read it.
        let max = self
            .weapon_research()
            .checked_range(arch, weapon, actor.owner)
            .map(|range| actor.status_modifiers().weapon_range(range, weapon.melee))
            .map_err(|source| arithmetic(id, source))?;
        if max < SimScalar::ZERO || weapon.min_range < SimScalar::ZERO {
            return Err(arithmetic(id, MovementMathError::InvalidDistance));
        }
        let radii = i128::from(entry.policy.radius.raw()) + i128::from(target_policy.radius.raw());
        let max = i128::from(max.raw()) + radii;
        let min = if weapon.min_range > SimScalar::ZERO {
            i128::from(weapon.min_range.raw()) + radii
        } else {
            0
        };
        let (target_pos, target_vel) = self.pursued_motion(target_id, target);
        Ok(Some(Pursuit {
            target: target_id,
            target_pos,
            origin,
            target_moving: target_vel != SimVec2::ZERO,
            has_turret: weapon.has_turret,
            stops_without_deceleration: weapon.stops_without_deceleration,
            max,
            min,
            leash: self.catalog.movement_rules().acquire_leash_radius(),
            gap: None,
        }))
    }
}

/// How a unit's swing lets it move this tick ([`SimWorld::wind_up_motion`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindUp {
    /// Not in a wind-up, or a weapon that fires on the move: the order moves the unit.
    Free,
    /// A `Slowing` wind-up against this target: the unit glides at its deceleration.
    Glide(EntityId),
    /// A wind-up that holds the unit where it stands.
    Hold,
}

/// How a pursuit's first stage ended ([`SimWorld::start_pursuit`]).
enum PursuitStart {
    /// The tick is settled: the proposal is final.
    Settled(MotionProposal),
    /// The unit is out of range: chase.
    Chase(MotionProposal, Pursuit),
}

/// One chase's fixed facts: whom, why, and from how far the pursuer may fire.
pub(super) struct Pursuit {
    target: EntityId,
    target_pos: SimVec2,
    origin: AttackOrigin,
    /// Whether the target moved last tick, which voids the pursuer's stall evidence.
    target_moving: bool,
    /// Whether the weapon aims a turret rather than the whole body.
    has_turret: bool,
    /// Whether the weapon stops its unit without deceleration (`NoDeceleration`, plan
    /// `2026-12-03-slowing-and-no-deceleration` D-3): the band's weapon, so the stop reads the
    /// weapon the band was measured for.
    stops_without_deceleration: bool,
    /// Furthest centre separation the weapon reaches, in raw fixed-point units.
    pub(super) max: i128,
    /// Nearest centre separation the weapon reaches, in raw fixed-point units; 0 when unbounded.
    pub(super) min: i128,
    /// The leash of an automatic chase, world units: 5.0.14's `AcquireLeashRadius`, measured
    /// from where the chase began (B-142).
    leash: SimScalar,
    /// Under the solver pipeline, the free point of the ring the unit walks to when its own
    /// bearing is blocked (plan `2026-11-20-contact-solver` Amendment 7, item 2): the chase's
    /// goal, which it brakes onto and measures its progress against.
    gap: Option<SimVec2>,
}

impl Pursuit {
    /// Stops to attack and aims at `goal` when `actor` stands within the band, and reports
    /// whether it did ([`Self::stop_to_attack`]).
    fn aim_if_in_range(
        &self,
        map: &SimMap,
        entry: MotionEntry,
        actor: &Entity,
        goal: SimVec2,
        proposal: &mut MotionProposal,
    ) -> Result<bool, MovementInvariant> {
        let id = entry.id;
        let separation = i128::from(
            distance(actor.position, goal)
                .map_err(|e| arithmetic(id, e))?
                .raw(),
        );
        if separation > self.max || separation < self.min {
            return Ok(false);
        }
        let gliding = self
            .stop_to_attack(map, entry, actor, goal, proposal)
            .map_err(|e| arithmetic(id, e))?;
        let aim = direction(goal, actor.position).map_err(|e| arithmetic(id, e))?;
        // A turret is turned by the weapon phase alone, at its own rate; a hull weapon asks the
        // hull to face the goal, which it does within its rate when the proposal commits.
        if !self.has_turret {
            proposal.heading = SimAngle::atan2(aim.y, aim.x);
        }
        proposal.anim = if matches!(
            actor.weapon_phase,
            WeaponPhase::Windup { .. } | WeaponPhase::Backswing { .. }
        ) {
            AnimState::Attack
        } else if gliding {
            AnimState::Walk
        } else {
            AnimState::Idle
        };
        Ok(true)
    }

    /// The unit's stop inside its band (plan `2026-12-03-slowing-and-no-deceleration` D-2, D-3):
    /// it halts when its deceleration is instant, its weapon stops without deceleration, or it
    /// has no own motion; otherwise it glides along its own motion at its deceleration (the B-39
    /// law), the glide cut so that its centre stays within `[min, max]` of `goal` and refused by
    /// terrain as [`SimWorld::coast`]'s is. Writes the proposal's position and velocity and
    /// reports whether the unit glides.
    fn stop_to_attack(
        &self,
        map: &SimMap,
        entry: MotionEntry,
        actor: &Entity,
        goal: SimVec2,
        proposal: &mut MotionProposal,
    ) -> Result<bool, MovementMathError> {
        let step = if self.stops_without_deceleration {
            SimVec2::ZERO
        } else {
            band_cut(
                actor.position,
                glide_step(entry)?,
                goal,
                (self.min, self.max),
            )?
        };
        settle_glide(map, entry, actor, step, proposal)
    }
}

/// The glide a unit's own motion carries on this tick, world units per tick: along
/// [`MotionEntry::own_velocity`], its length the own speed less the deceleration (B-39, the owner's
/// answer to Q0067). Zero for a unit that stops within one tick, has no own motion, or whose
/// glide is spent.
fn glide_step(entry: MotionEntry) -> Result<SimVec2, MovementMathError> {
    let Some(deceleration) = entry.deceleration else {
        return Ok(SimVec2::ZERO);
    };
    if entry.own_velocity == SimVec2::ZERO {
        return Ok(SimVec2::ZERO);
    }
    let speed = distance(entry.own_velocity, SimVec2::ZERO)?;
    let left = speed.saturating_sub(deceleration);
    if left <= SimScalar::ZERO {
        return Ok(SimVec2::ZERO);
    }
    checked_vec_scale(direction(entry.own_velocity, SimVec2::ZERO)?, left)
}

/// How a caster spends the tick its targeted cast comes in range (plan
/// `2026-12-07-ability-no-deceleration` D-3), in this order: it halts when its deceleration is
/// instant, when `ability` stops it without deceleration (`NoDeceleration`), or when it is at rest
/// by the glide law ([`glide_step`] zero, `combat::at_rest`'s threshold); otherwise it casts
/// gliding when `ability` allows movement (`AllowMovement`), and waits for rest when not. Both
/// flags together therefore behave as `NoDeceleration` alone (the plan's rule 4).
fn cast_start(entry: MotionEntry, ability: &AbilitySpec) -> Result<CastStart, MovementMathError> {
    if entry.deceleration.is_none()
        || ability.stops_without_deceleration
        || glide_step(entry)? == SimVec2::ZERO
    {
        return Ok(CastStart::Halt);
    }
    Ok(if ability.casts_while_moving {
        CastStart::CastGliding
    } else {
        CastStart::WaitForRest
    })
}

/// Writes the glide `step` into `proposal` when terrain permits its segment from `actor`'s
/// position, and reports whether the unit glides; a zero or refused step rests it.
fn settle_glide(
    map: &SimMap,
    entry: MotionEntry,
    actor: &Entity,
    step: SimVec2,
    proposal: &mut MotionProposal,
) -> Result<bool, MovementMathError> {
    if step != SimVec2::ZERO {
        let to = checked_vec_add(actor.position, step)?;
        if entry.policy.permits_segment(map, actor.position, to) {
            proposal.position = to;
            proposal.velocity = step;
            return Ok(true);
        }
    }
    proposal.velocity = SimVec2::ZERO;
    Ok(false)
}

/// The longest prefix of the glide `step` from `from` that keeps the centre inside the band
/// `[min, max]` (raw centre separations, as [`Pursuit`] holds them) of `centre`, all in world
/// units; `from` lies in the band. The line meets the outer circle once ahead and, when it closes
/// on the centre, may meet the inner circle first; the step ends at the nearer meeting, a
/// fixed-point epsilon short of it, and a step whose end still falls outside the band, by rounding,
/// is cut to zero (plan `2026-12-03-slowing-and-no-deceleration` D-2).
fn band_cut(
    from: SimVec2,
    step: SimVec2,
    centre: SimVec2,
    (min, max): (i128, i128),
) -> Result<SimVec2, MovementMathError> {
    if step == SimVec2::ZERO {
        return Ok(SimVec2::ZERO);
    }
    let length = distance(step, SimVec2::ZERO)?;
    let along = direction(step, SimVec2::ZERO)?;
    let offset = checked_vec_sub(from, centre)?;
    let b = checked_dot(offset, along)?;
    let c = checked_dot(offset, offset)?;
    let radius = |raw: i128| i64::try_from(raw).map(SimScalar::from_raw);
    let outer = radius(max).map_err(|_| MovementMathError::Unrepresentable)?;
    let square = |s: SimScalar| s.checked_mul(s).ok_or(MovementMathError::Unrepresentable);
    let root = |s: SimScalar| {
        s.max(SimScalar::ZERO)
            .sqrt()
            .map_err(|_| MovementMathError::Unrepresentable)
    };
    // |o + s·u|² = c + 2·s·b + s²: the outer edge ahead at s = −b + √(b² − c + max²).
    let mut reach =
        root(square(b)?.saturating_sub(c).saturating_add(square(outer)?))?.saturating_sub(b);
    if min > 0 && b < SimScalar::ZERO {
        let inner = radius(min).map_err(|_| MovementMathError::Unrepresentable)?;
        let disc = square(b)?.saturating_sub(c).saturating_add(square(inner)?);
        if disc >= SimScalar::ZERO {
            reach = reach.min(
                SimScalar::ZERO
                    .saturating_sub(b)
                    .saturating_sub(root(disc)?),
            );
        }
    }
    let cut = if reach >= length {
        length
    } else {
        reach
            .saturating_sub(SimScalar::EPSILON)
            .max(SimScalar::ZERO)
    };
    let kept = checked_vec_scale(along, cut)?;
    let end = i128::from(distance(checked_vec_add(from, kept)?, centre)?.raw());
    Ok(if end > max || end < min {
        SimVec2::ZERO
    } else {
        kept
    })
}

/// Whether a motion stage settled the order (`Break`) or the next stage should run (`Continue`).
type Stage = ControlFlow<()>;

/// The parts of the world a motion stage reads or changes, borrowed apart from the entity table.
struct MotionScene<'a> {
    map: &'a SimMap,
    pathfinder: &'a mut Pathfinder,
    movement: &'a mut MovementWorkspace,
    current_tick: u32,
    /// The world's route groups (plan `2026-11-10-group-routing`).
    route_groups: &'a [super::groups::RouteGroup],
    /// The catalog's lane tolerance in permille; 0 switches group routing off.
    lane_tolerance: u16,
    /// The catalog's contact rules: which pipeline runs, and its side horizon.
    contact: ContactRules,
}

impl MotionScene<'_> {
    /// Collects the tick-start bodies near `position` of `entry`'s collision class into `out`.
    fn gather_neighbours(
        &self,
        entry: MotionEntry,
        position: SimVec2,
        use_horizon: bool,
        out: &mut Vec<SteeringObstacle>,
    ) {
        let class = entry.policy.class.index();
        let largest_radius = self.movement.largest_radius[class];
        let horizon_reach = if use_horizon {
            let body_horizon = (entry.step * HORIZON_WALL_SPEED_TICKS)
                .max(entry.policy.radius * HORIZON_WALL_RADIUS_FACTOR)
                .max(HORIZON_BODY_MIN_LOOKAHEAD);
            body_horizon.saturating_sub(entry.policy.radius + near_margin(entry))
        } else {
            let factor = self.intent().or_else(|| {
                self.contact
                    .pipeline
                    .runs_horizon()
                    .then_some(self.contact.side_horizon_factor)
            });
            factor.map_or(SimScalar::ZERO, |f| {
                (entry.policy.radius + largest_radius).saturating_mul(SimScalar::from_num(f))
            })
        };
        gather_neighbours(
            &NeighbourIndex {
                grid: &self.movement.grids[class],
                obstacles: &self.movement.obstacles[class],
                largest_radius,
            },
            self.map,
            (entry, position),
            horizon_reach,
            out,
        );
    }

    /// The side rule's horizon factor under the solver pipeline, `None` under the legacy one.
    fn intent(&self) -> Option<u8> {
        self.contact
            .pipeline
            .runs_solver()
            .then_some(self.contact.side_horizon_factor)
    }
}

/// One actor's motion while it is prepared: who moves, toward what, and the edits decided so far.
///
/// The actor is read as it stood at the start of the tick; every stage writes only `proposal`,
/// which [`MotionProposal::commit`] applies after all fallible work. Stage order is part of the
/// simulation's rules: a checked operation that fails first decides the reported error.
struct MotionDraft<'a> {
    entry: MotionEntry,
    actor: &'a Entity,
    proposal: MotionProposal,
    /// Where the unit is headed this tick, in world units. A retarget replaces it.
    goal: SimVec2,
    /// The route query toward the goal the order named, seen through the owner's knowledge.
    request: PathRequestWithVision<'a>,
    tick: Tick,
    ground: bool,
    /// Whether a route search may run this tick.
    cooled_down: bool,
}

/// What [`engaged_ally_assist_goal`] reads: the map, the tick-start records of attacking units and
/// of every mover, and the walker (its entry, owner, position in world units, whether it walks on
/// the ground, and its steering neighbours). The pathfinder is passed beside it, mutably.
#[derive(Clone, Copy)]
struct AssistQuery<'a> {
    map: &'a SimMap,
    attacking: &'a [(EntityId, super::AttackBand)],
    tick_start: &'a [(EntityId, SimVec2, SimVec2)],
    entry: MotionEntry,
    owner: sim_types::PlayerId,
    pos: SimVec2,
    ground: bool,
    neighbours: &'a [SteeringObstacle],
}

/// For an unengaged `AttackMove` walker with an empty route, returns `(target_pos, gap)` of the
/// nearest nearby engaged squadmate's tick-start target (`WP9`, Battle 31 & `S01`), ordered
/// canonically by `(distance, ally_id)` (`PermDiff == 0`).
fn engaged_ally_assist_goal(
    query: &AssistQuery<'_>,
    pathfinder: &mut Pathfinder,
) -> Result<Option<(SimVec2, SimScalar)>, MovementMathError> {
    let AssistQuery {
        map,
        attacking,
        tick_start,
        entry,
        owner,
        pos,
        ground,
        neighbours,
    } = *query;
    if attacking.is_empty() {
        return Ok(None);
    }
    if ground
        && !pathfinder.is_clear_within_in(
            entry.policy.step_class,
            map,
            pos,
            entry
                .policy
                .radius
                .saturating_add(HORIZON_ASSIST_CLEAR_MARGIN),
        )
    {
        return Ok(None);
    }
    let mut best: Option<(SimScalar, EntityId, SimVec2)> = None;
    let mut min_x = SimScalar::MAX;
    let mut max_x = SimScalar::MIN;
    let mut min_y = SimScalar::MAX;
    let mut max_y = SimScalar::MIN;
    for other in neighbours {
        if other.owner != owner || other.id == entry.id {
            continue;
        }
        let Ok(idx) = attacking.binary_search_by_key(&other.id, |&(id, _)| id) else {
            continue;
        };
        let target_id = attacking[idx].1.target;
        let Ok(t_idx) = tick_start.binary_search_by_key(&target_id, |&(id, _, _)| id) else {
            continue;
        };
        let t_pos = tick_start[t_idx].1;
        min_x = min_x.min(t_pos.x);
        max_x = max_x.max(t_pos.x);
        min_y = min_y.min(t_pos.y);
        max_y = max_y.max(t_pos.y);
        let d = distance(other.pos, pos)?;
        let key = (d, other.id);
        if best.is_none_or(|(bd, bid, _)| key < (bd, bid)) {
            best = Some((d, other.id, t_pos));
        }
    }
    let Some((_, _, target_pos)) = best else {
        return Ok(None);
    };
    let span = distance(SimVec2::new(min_x, min_y), SimVec2::new(max_x, max_y))?;
    if span > HORIZON_CONCAVE_FOCUS_SPAN {
        return Ok(None);
    }
    if ground
        && (!on_connected_ground(map, entry.policy.step_class, pos, target_pos)
            || (wall_within_horizon(map, pathfinder, entry, pos)
                && !probe_permits(map, pathfinder, entry.policy, pos, target_pos)))
    {
        return Ok(None);
    }
    let gap = distance(target_pos, pos)?;
    Ok((gap > SimScalar::EPSILON).then_some((target_pos, gap)))
}

/// The steering regime of a walk (`WP9`; plan `2026-11-28-unified-crowd-horizon` Amendment 15,
/// `D-H7s`): an unengaged attack-move (`attack_moving`) walks under the forward half-plane limit
/// ([`AttackWalkMode::LineCap`]) unless it converges on an engaged squadmate's fight (`assisted`,
/// [`engaged_ally_assist_goal`], whose own gates keep a multi-leg route and terrain nearby out);
/// route length and wall distance are not read, because which shadows close the forward
/// half-plane is decided where the shadows are known (`horizon_step`). Any other walk is no attack
/// walk.
pub(super) const fn attack_walk_mode(attack_moving: bool, assisted: bool) -> AttackWalkMode {
    if !attack_moving {
        AttackWalkMode::None
    } else if assisted {
        AttackWalkMode::Standard
    } else {
        AttackWalkMode::LineCap
    }
}

impl MotionDraft<'_> {
    fn fault(&self) -> impl Fn(MovementMathError) -> MovementInvariant {
        let id = self.entry.id;
        move |source| arithmetic(id, source)
    }

    /// Whether `self.actor` uses polar-horizon crowd steering (hangar escorts fly ballistic
    /// strafe and recall passes instead).
    pub(super) fn uses_horizon_crowd(&self, scene: &MotionScene<'_>) -> bool {
        scene.contact.pipeline.runs_horizon() && self.actor.hangar_link.is_none()
    }

    /// Whether `self.actor` is continuing an active walk or ongoing combat order from a prior tick.
    pub(super) fn is_order_continuing(&self, fresh_command_ids: &[EntityId]) -> bool {
        if fresh_command_ids.binary_search(&self.entry.id).is_ok() {
            return false;
        }
        matches!(
            self.actor.order_queue.front(),
            Some(UnitOrder::AttackMove { .. } | UnitOrder::AttackTarget { .. })
        ) || self.actor.movement.progress_best.is_some()
            || self.actor.movement.slot.is_some()
            || self.actor.movement.side_pref != 0
    }

    /// What the step toward a waypoint reads, over this tick's `neighbours`.
    fn step_context<'n>(
        &self,
        map: &'n SimMap,
        neighbours: &'n [SteeringObstacle],
        intent: Option<u8>,
        horizon: Option<HorizonContext<'n>>,
    ) -> StepContext<'n> {
        StepContext {
            map,
            policy: self.entry.policy,
            speed: self.entry.step,
            body: ContactBody {
                id: self.entry.id,
                owner: self.actor.owner,
                push_priority: self.entry.push_priority,
                pos: self.actor.position,
                radius: self.entry.policy.radius,
            },
            neighbours,
            hull: self.hull_gate(),
            surround: None,
            scan_range: self.entry.scan_range,
            intent,
            horizon,
            near_margin: near_margin(self.entry),
        }
    }

    /// The hull gate of a `turn_before_move` actor, read from its tick-start heading.
    fn hull_gate(&self) -> Option<HullGate> {
        self.entry.turn_before_move.then_some(HullGate {
            heading: self.actor.heading,
            rate: self.entry.turn_rate,
        })
    }

    /// Whether this actor may move straight onto `goal` this tick. A `turn_before_move` actor
    /// facing too far away instead turns towards it in place, still walking, and the proposal
    /// keeps its order; the same gate as [`gate_step_by_facing`], for the snap onto a goal
    /// within one step.
    fn may_snap_to(&mut self, goal: SimVec2) -> Result<bool, MovementInvariant> {
        let Some(gate) = self.hull_gate() else {
            return Ok(true);
        };
        let step = checked_vec_sub(goal, self.actor.position).map_err(self.fault())?;
        if step == SimVec2::ZERO {
            return Ok(true);
        }
        let direction = SimAngle::atan2(step.y, step.x);
        self.proposal.heading = direction;
        if hull_allows_step(gate.heading, direction, gate.rate) {
            return Ok(true);
        }
        self.proposal.velocity = SimVec2::ZERO;
        self.proposal.anim = AnimState::Walk;
        Ok(false)
    }

    /// Walks a move order: route upkeep, the arrival decision, the progress check, the step.
    /// `route_news` is whether the route is due a check and whether the map changed; the walk
    /// brakes `brake_short` world units short of its goal, or not at all for `None`
    /// ([`WalkGoal::brake_short`]).
    fn walk(
        &mut self,
        scene: &mut MotionScene<'_>,
        neighbours: &mut Vec<SteeringObstacle>,
        (check_route, map_news): (bool, bool),
        brake_short: Option<SimScalar>,
    ) -> Result<(), MovementInvariant> {
        if let Some(short) = brake_short {
            self.brake(short)?;
        }
        if self.upkeep_route(scene, check_route)?.is_break() {
            return Ok(());
        }
        let use_horizon = self.uses_horizon_crowd(scene);
        scene.gather_neighbours(self.entry, self.actor.position, use_horizon, neighbours);
        let attack_moving = matches!(
            self.actor.order_queue.front(),
            Some(UnitOrder::AttackMove { .. })
        );
        let open_field_attack = use_horizon
            && attack_moving
            && self.proposal.route(self.actor).len() <= 1
            && (!self.ground
                || scene.pathfinder.is_clear_within_in(
                    self.entry.policy.step_class,
                    scene.map,
                    self.actor.position,
                    self.entry
                        .policy
                        .radius
                        .saturating_add(HORIZON_ASSIST_CLEAR_MARGIN),
                ));
        let assist_goal = if open_field_attack {
            let query = AssistQuery {
                map: scene.map,
                attacking: &scene.movement.attacking_at_start,
                tick_start: &scene.movement.tick_start,
                entry: self.entry,
                owner: self.actor.owner,
                pos: self.actor.position,
                ground: self.ground,
                neighbours,
            };
            engaged_ally_assist_goal(&query, scene.pathfinder).map_err(self.fault())?
        } else {
            None
        };
        let horizon = use_horizon.then_some(HorizonContext {
            top_speed: self.entry.speed,
            attacking_at_start: &scene.movement.attacking_at_start,
            fresh_command_ids: &scene.movement.fresh_command_ids,
            ignore_far: false,
            melee_nudge: false,
            attack_walk: attack_walk_mode(attack_moving, assist_goal.is_some()),
            order_continuing: self.is_order_continuing(&scene.movement.fresh_command_ids),
        });
        let intent = scene.intent().or_else(|| {
            (horizon.is_none() && scene.contact.pipeline.runs_horizon())
                .then_some(scene.contact.side_horizon_factor)
        });
        let context = StepContext {
            surround: (self.entry.surround_walk && attack_moving && intent.is_none())
                .then_some(None),
            ..self.step_context(scene.map, neighbours, intent, horizon)
        };
        let on_last_leg = match self.decide_arrival(&context, scene.pathfinder)? {
            ControlFlow::Continue(on_last_leg) => on_last_leg,
            ControlFlow::Break(()) => return Ok(()),
        };
        let (next, gap) = self.next_waypoint(&context, scene.pathfinder)?;
        // An attack-move queued behind a friend that holds its ground or converging on a nearby
        // engaged squadmate's fight is not stalled (D-4); a plain move into a blocked spot still is.
        let queued = attack_moving
            && intent.is_none()
            && (assist_goal.is_some()
                || friend_holds_ahead(
                    &context,
                    direction(next, self.actor.position).map_err(self.fault())?,
                )
                .map_err(self.fault())?);
        let routes = &mut scene.movement.route_outcomes;
        let reported = routes.len();
        if self
            .check_progress(routes, on_last_leg, gap, map_news, queued)?
            .is_break()
        {
            // Under the solver a give-up is no arrival: the unit is no witness of the group-arrival
            // chain (WP3b), so a clump's chain never runs back through units that gave up.
            let gave_up = routes[reported..]
                .iter()
                .any(|outcome| outcome.kind == RouteOutcomeKind::NoProgress);
            if gave_up && context.intent.is_some() {
                self.proposal.memory.arrived_at = None;
            }
            return Ok(());
        }
        let (step_next, step_gap) = assist_goal.unwrap_or((next, gap));
        self.propose_step(
            &context,
            scene.pathfinder,
            &mut scene.movement.horizon_scratch,
            step_next,
            step_gap,
        )
    }

    /// Lowers this tick's step so a unit with a finite deceleration can stop `short` world units
    /// before its goal (zero for a walk's destination, the weapon's reach between centres for a
    /// chase), measuring the way left along its stored route and on to the goal.
    fn brake(&mut self, short: SimScalar) -> Result<(), MovementInvariant> {
        let Some(deceleration) = self.entry.deceleration else {
            return Ok(());
        };
        let mut remaining = SimScalar::ZERO;
        let mut from = self.actor.position;
        let route = self.proposal.route(self.actor);
        for &point in route.iter().chain(std::iter::once(&self.goal)) {
            remaining = remaining
                .checked_add(distance(from, point).map_err(self.fault())?)
                .ok_or_else(|| arithmetic(self.entry.id, MovementMathError::Unrepresentable))?;
            from = point;
        }
        let remaining = remaining.saturating_sub(short).max(SimScalar::ZERO);
        let limit = braking_speed(remaining, deceleration).map_err(self.fault())?;
        self.entry.step = self.entry.step.min(limit);
        Ok(())
    }

    /// Immediate active-leg disc passability check (`MovementPipeline::Horizon`, WP3 / WP10): when
    /// crowd separation pushes a straight-line walker behind a choke shoulder (`route.len() == 1`),
    /// drops the straight leg and unlocks an immediate CDT `NavMesh` funnel search.
    // PERFORMANCE RATIONALE:
    // Why: Checking `first_leg_disc_blocked` across long open-field segments on every tick of a
    //      400-unit march (`128x128, 400`) scanned full-map diagonals when zero walls lay near the
    //      walker, duplicating `upkeep_route`'s `ROUTE_CHECK_PERIOD` check.
    // What: Gate `first_leg_disc_blocked` on `wall_within_horizon` (mirroring `chase`), so open
    //      ground returns in O(1) while any walker within `max(speed * 18, radius * 3.5, 2.0)` of
    //      a wall or cliff still unwraps an obstructed leg immediately.
    // Trade-off: One `wall_contact` lookup (`contact_free_near` O(1) table check in open ground)
    //      before testing full-leg disc passability.
    fn unwrap_horizon_walk_leg(&mut self, scene: &mut MotionScene<'_>) {
        if !(self.ground && scene.contact.pipeline.runs_horizon()) {
            return;
        }
        let pos = self.actor.position;
        if !wall_within_horizon(scene.map, scene.pathfinder, self.entry, pos) {
            return;
        }
        let policy = self.entry.policy;
        match *self.proposal.route(self.actor) {
            [only]
                if first_leg_disc_blocked(
                    scene.map,
                    scene.pathfinder,
                    &self.request,
                    policy,
                    pos,
                    only,
                ) =>
            {
                self.proposal.drop_route();
                self.cooled_down = true;
            }
            [] if !self.cooled_down
                && first_leg_disc_blocked(
                    scene.map,
                    scene.pathfinder,
                    &self.request,
                    policy,
                    pos,
                    self.goal,
                ) =>
            {
                self.cooled_down = true;
            }
            _ => {}
        }
    }

    /// Route upkeep: drops a stored route that no longer works, finishes a unit already within
    /// one step of its goal, and searches a new route when the unit has none.
    fn upkeep_route(
        &mut self,
        scene: &mut MotionScene<'_>,
        check_route: bool,
    ) -> Result<Stage, MovementInvariant> {
        let (id, policy, actor) = (self.entry.id, self.entry.policy, self.actor);
        self.unwrap_horizon_walk_leg(scene);
        if self.ground
            && self.cooled_down
            && check_route
            && !self.proposal.route(actor).is_empty()
            && !route_is_usable(
                scene.map,
                scene.pathfinder,
                &self.request,
                policy,
                actor.position,
                self.proposal.route(actor),
            )
        {
            self.proposal.drop_route();
        }
        if !self.proposal.route(actor).is_empty() {
            return Ok(Stage::Continue(()));
        }
        if distance(actor.position, self.goal).map_err(self.fault())? <= self.entry.step
            && probe_permits(
                scene.map,
                scene.pathfinder,
                policy,
                actor.position,
                self.goal,
            )
        {
            if self.may_snap_to(self.goal)? {
                self.proposal.position = self.goal;
                self.proposal.finish(self.goal);
            }
            return Ok(Stage::Break(()));
        }
        if !(self.ground && self.cooled_down) {
            return Ok(Stage::Continue(()));
        }
        self.proposal.memory.repath_cooldown = REPATH_COOLDOWN_TICKS;
        scene.movement.path_searches += 1;
        let search = search_route(
            scene.pathfinder,
            scene.map,
            &self.request,
            &mut scene.movement.reach_cache,
            scene.current_tick,
            actor.owner.0,
        );
        let path = match search {
            // A member of a route group may take its group's lane instead (group-routing D-4).
            RouteSearch::Found(path) => super::groups::GroupedSearch {
                groups: scene.route_groups,
                tolerance: scene.lane_tolerance,
                pathfinder: scene.pathfinder,
                map: scene.map,
                request: &self.request,
                events: &mut scene.movement.route_outcomes,
                searches: &mut scene.movement.path_searches,
                tick: self.tick,
            }
            .decide(actor, self.goal, path),
            RouteSearch::Retargeted(reachable, path) => {
                scene.movement.route_outcomes.push(RouteOutcome {
                    tick: self.tick,
                    entity: id,
                    kind: RouteOutcomeKind::Retargeted {
                        requested: self.goal,
                        reachable,
                    },
                });
                self.goal = reachable;
                self.proposal.retarget = Some(reachable);
                path
            }
            RouteSearch::Blocked => {
                scene.movement.route_outcomes.push(RouteOutcome {
                    tick: self.tick,
                    entity: id,
                    kind: RouteOutcomeKind::Unreachable,
                });
                self.proposal.finish(self.goal);
                return Ok(Stage::Break(()));
            }
        };
        self.proposal
            .adopt_route(actor.position, path.waypoints)
            .map_err(self.fault())?;
        Ok(Stage::Continue(()))
    }

    /// Arrival decision: passes waypoints already done with, then finishes a unit on its last leg
    /// that touches a friendly body already settled on the same goal.
    ///
    /// Continues with whether the unit is on its last leg.
    fn decide_arrival(
        &mut self,
        context: &StepContext<'_>,
        pathfinder: &mut Pathfinder,
    ) -> Result<ControlFlow<(), bool>, MovementInvariant> {
        let (id, actor, goal, ground) = (self.entry.id, self.actor, self.goal, self.ground);
        drop_passed_waypoints(context, pathfinder, actor, &mut self.proposal)
            .map_err(self.fault())?;
        let on_last_leg = self.proposal.route(actor).len() <= 1;
        let priority = self.entry.push_priority;
        let witness = |witness: &SteeringObstacle| {
            witness.owner == actor.owner
                && (!ground
                    || on_connected_ground(
                        context.map,
                        self.entry.policy.step_class.max(witness.step_class),
                        witness.pos,
                        goal,
                    ))
        };
        let arrived = |reach, unpushable_only: bool| {
            check_cluster_arrival_with(
                Some(id),
                actor.position,
                self.entry.policy.radius,
                goal,
                context.neighbours,
                (reach, |seen: &SteeringObstacle| {
                    (!unpushable_only || seen.push_priority > priority) && witness(seen)
                }),
            )
        };
        // Under the solver an arrival this unit cannot push (C-2 row 6: a higher priority) is a
        // witness wherever it stands (WP3b, B-158): the unit gains nothing by pressing on. Only
        // arrivals are witnesses, since a give-up records none (`check_progress`).
        if on_last_leg
            && (arrived(Some(ARRIVAL_WITNESS_REACH), false).map_err(self.fault())?
                || (context.intent.is_some() && arrived(None, true).map_err(self.fault())?))
        {
            self.proposal.finish(goal);
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(on_last_leg))
    }

    /// The point to step toward, the route's first waypoint or else the goal, and its distance
    /// from the unit in world units.
    ///
    /// The route is the pathfinder's, never rewritten here: a body parked on a corner is an
    /// obstacle for steering, as anywhere else on the route (plan `2026-11-09-sc2-pathfinding`
    /// D-9 A1). When a body is parked on the corner, the unit aims past it on the outside of the
    /// turn instead ([`aim_past_parked_body`], D-9 A3).
    fn next_waypoint(
        &mut self,
        context: &StepContext<'_>,
        pathfinder: &mut Pathfinder,
    ) -> Result<(SimVec2, SimScalar), MovementInvariant> {
        let actor = self.actor;
        let next = match *self.proposal.route(actor) {
            [corner, subsequent, ..] => {
                // A rounded corner is a run of points on an arc (plan Amendment 2); the side to
                // pass a parked body on is judged against where the route goes after the arc,
                // its first point beyond a body width of the corner.
                let reach =
                    self.entry.policy.radius + self.entry.policy.radius + WAYPOINT_HANDOFF_MARGIN;
                let subsequent = self.proposal.route(actor)[1..]
                    .iter()
                    .copied()
                    .find(|&point| !within_distance(point, corner, i128::from(reach.raw())))
                    .unwrap_or(subsequent);
                let mut sense = self.proposal.memory.corner_round;
                let aim = aim_past_parked_body(context, pathfinder, corner, subsequent, &mut sense)
                    .map_err(self.fault())?;
                self.proposal.memory.corner_round = sense;
                aim.unwrap_or(corner)
            }
            [last] => last,
            [] => self.goal,
        };
        let gap = distance(actor.position, next).map_err(self.fault())?;
        Ok((next, gap))
    }

    /// Progress check: gives the order up when the unit has stopped gaining ground, finishes it
    /// when the unit is stuck within reach of its goal, and drops the route on a stall to repath.
    /// A `queued` tick, spent behind a friend that holds its ground, does not count as stalled
    /// (plan `2026-11-19-crowd-edge-steering` D-4).
    fn check_progress(
        &mut self,
        outcomes: &mut Vec<RouteOutcome>,
        on_last_leg: bool,
        gap: SimScalar,
        map_news: bool,
        queued: bool,
    ) -> Result<Stage, MovementInvariant> {
        if self.entry.speed > SimScalar::ZERO {
            if map_news || self.proposal.memory.flank_active {
                // A surround walk gains ground round the crowd, not along the route (D-3).
                self.proposal.memory.progress_best = None;
            }
            let route = self.proposal.route(self.actor);
            let mut memory = self.proposal.memory;
            let stalled =
                note_queued_progress(&mut memory, self.actor.position, route, self.goal, queued)
                    .map_err(self.fault())?;
            self.proposal.memory = memory;
            let stuck_at_goal =
                on_last_leg && stalled >= STALL_REPATH_TICKS && gap <= STALL_ARRIVAL_REACH;
            if stalled >= STALL_ABANDON_TICKS || stuck_at_goal {
                if !stuck_at_goal {
                    outcomes.push(RouteOutcome {
                        tick: self.tick,
                        entity: self.entry.id,
                        kind: RouteOutcomeKind::NoProgress,
                    });
                }
                self.proposal.finish(self.goal);
                return Ok(Stage::Break(()));
            }
            if self.ground
                && self.cooled_down
                && stalled > 0
                && stalled.is_multiple_of(STALL_REPATH_TICKS)
            {
                self.proposal.drop_route();
            }
        }
        Ok(Stage::Continue(()))
    }

    /// The step: moves toward `next`, `gap` world units away, drops a route whose leg to `next`
    /// the search's own knowledge refuses ([`known_leg_permits`], D-K) when the step was refused,
    /// and finishes a unit whose step also reaches the goal.
    fn propose_step(
        &mut self,
        context: &StepContext<'_>,
        pathfinder: &mut Pathfinder,
        horizon_scratch: &mut HorizonScratch,
        next: SimVec2,
        gap: SimScalar,
    ) -> Result<(), MovementInvariant> {
        let (policy, actor, map) = (self.entry.policy, self.actor, context.map);
        let refused = step_toward(
            context,
            pathfinder,
            horizon_scratch,
            &mut self.proposal,
            next,
            gap,
            None,
        )
        .map_err(self.fault())?;
        // PERFORMANCE RATIONALE:
        // Why: Evaluating `known_leg_permits` and `probe_permits` eagerly into a local boolean on
        //      every tick ran 400 full-map Bresenham and CDT sweeps on unrefused open-field steps
        //      (`72.9%` of `128x128, 400` Callgrind instructions) and discarded the result.
        // What: Short-circuit the segment passability tests behind `refused && self.ground &&
        //      self.cooled_down && !self.proposal.route(actor).is_empty()`.
        // Trade-off: None — `known_leg_permits` and `probe_permits` are pure queries, so behaviour is
        //      100% bit-identical.
        if refused
            && self.ground
            && self.cooled_down
            && !self.proposal.route(actor).is_empty()
            && (!known_leg_permits(map, pathfinder, &self.request, policy, actor.position, next)
                || (context.horizon.is_some()
                    && self.proposal.route(actor).len() <= 1
                    && !probe_permits(map, pathfinder, policy, actor.position, next)))
        {
            self.proposal.drop_route();
        }
        self.pass_reached_waypoint(next);
        if self.proposal.route(actor).is_empty()
            && self.proposal.position == next
            && distance(next, self.goal).map_err(self.fault())? <= self.entry.step
            && probe_permits(map, pathfinder, policy, next, self.goal)
        {
            self.proposal.position = self.goal;
            self.proposal.finish(self.goal);
        }
        Ok(())
    }

    /// Consumes the route's first point when this tick's step lands exactly on it.
    fn pass_reached_waypoint(&mut self, next: SimVec2) {
        if self.proposal.position == next && self.proposal.route(self.actor).first() == Some(&next)
        {
            let reach =
                self.entry.policy.radius + self.entry.policy.radius + WAYPOINT_HANDOFF_MARGIN;
            self.proposal.pass_waypoint(self.actor, reach);
        }
    }

    /// Chases `pursuit`'s target: route upkeep, waypoint handling, the stall check, the step and,
    /// when terrain refused the step, a fresh route within the leash.
    fn chase(
        &mut self,
        scene: &mut MotionScene<'_>,
        neighbours: &mut Vec<SteeringObstacle>,
        pursuit: &Pursuit,
    ) -> Result<(), MovementInvariant> {
        let stale = self.proposal.route(self.actor).last().is_some_and(|&end| {
            !within_distance(end, self.goal, i128::from(PURSUIT_ROUTE_DRIFT.raw()))
        });
        if self.ground && self.cooled_down && stale {
            self.proposal.drop_route();
        }
        if self.ground
            && scene.contact.pipeline.runs_horizon()
            && self.proposal.route(self.actor).is_empty()
            && (self.cooled_down || self.actor.current_funnel_waypoints.is_empty())
            && wall_within_horizon(scene.map, scene.pathfinder, self.entry, self.actor.position)
            && first_leg_disc_blocked(
                scene.map,
                scene.pathfinder,
                &self.request,
                self.entry.policy,
                self.actor.position,
                self.goal,
            )
        {
            self.reroute_pursuit(scene, pursuit)?;
            if self.proposal.pop_order {
                return Ok(());
            }
        }
        let max_reach = pursuit_max_scalar(pursuit.max).map_err(self.fault())?;
        // A gap point is a destination the chase brakes onto (B-39). The band is not: a unit
        // that decides to attack starts its stop inside the band, at its deceleration or at once
        // ([`Pursuit::aim_if_in_range`]; plan `2026-12-03-slowing-and-no-deceleration` D-2,
        // the 5.0.11 patch note that workers had to wait for their full deceleration).
        if pursuit.gap.is_some() {
            self.brake(SimScalar::ZERO)?;
        }
        let use_horizon = self.uses_horizon_crowd(scene) && pursuit.max > 0;
        scene.gather_neighbours(self.entry, self.actor.position, use_horizon, neighbours);
        let horizon = use_horizon.then_some(HorizonContext {
            top_speed: self.entry.speed,
            attacking_at_start: &scene.movement.attacking_at_start,
            fresh_command_ids: &scene.movement.fresh_command_ids,
            ignore_far: pursuit.gap.is_none(),
            melee_nudge: scene.contact.nudge_engaged_along_ring
                && max_reach
                    <= self.entry.policy.radius * HORIZON_MELEE_NUDGE_RADIUS_FACTOR
                        + HORIZON_MELEE_NUDGE_MAX_SLACK,
            attack_walk: AttackWalkMode::None,
            order_continuing: self.is_order_continuing(&scene.movement.fresh_command_ids),
        });
        let intent = scene.intent().or_else(|| {
            (horizon.is_none() && scene.contact.pipeline.runs_horizon())
                .then_some(scene.contact.side_horizon_factor)
        });
        let context = StepContext {
            surround: (self.entry.surround_walk && intent.is_none())
                .then_some(Some(pursuit.target)),
            ..self.step_context(scene.map, neighbours, intent, horizon)
        };
        drop_passed_waypoints(&context, scene.pathfinder, self.actor, &mut self.proposal)
            .map_err(self.fault())?;
        let (next, gap) = self.next_waypoint(&context, scene.pathfinder)?;
        // A chase queued behind a friend that holds its ground is not stalled (D-4). Under the
        // solver the stall rule reads no class of another body (plan Amendment 7, item 1).
        // Under Horizon the owner's contact rules forbid pressing through any friend that does
        // not yield, so a chase stopped by one is queued too (`D-H7g`, plan
        // `2026-11-28-unified-crowd-horizon` Amendment 8).
        let queued = if scene.contact.pipeline.runs_horizon() {
            friend_unyielding_ahead(
                &context,
                direction(next, self.actor.position).map_err(self.fault())?,
            )
            .map_err(self.fault())?
        } else {
            context.intent.is_none()
                && friend_holds_ahead(
                    &context,
                    direction(next, self.actor.position).map_err(self.fault())?,
                )
                .map_err(self.fault())?
        };
        let routes = &mut scene.movement.route_outcomes;
        if self.beyond_leash(pursuit) {
            self.abandon_pursuit(routes, pursuit.target);
            return Ok(());
        }
        if self
            .check_pursuit_progress(routes, pursuit, queued)?
            .is_break()
        {
            return Ok(());
        }
        let refused = step_toward(
            &context,
            scene.pathfinder,
            &mut scene.movement.horizon_scratch,
            &mut self.proposal,
            next,
            gap,
            Some(pursuit.target),
        )
        .map_err(self.fault())?;
        self.pass_reached_waypoint(next);
        if refused && self.ground && self.cooled_down {
            self.reroute_pursuit(scene, pursuit)?;
        }
        Ok(())
    }

    /// Progress check for a chase: gives the target up when the pursuer stopped gaining ground.
    /// A `queued` tick, spent behind a friend that holds its ground, does not count as stalled
    /// (plan `2026-11-19-crowd-edge-steering` D-4).
    fn check_pursuit_progress(
        &mut self,
        outcomes: &mut Vec<RouteOutcome>,
        pursuit: &Pursuit,
        queued: bool,
    ) -> Result<Stage, MovementInvariant> {
        if self.entry.speed > SimScalar::ZERO {
            if pursuit.target_moving || self.proposal.memory.flank_active {
                // A moving goal says nothing about whether this unit is stuck, and a surround
                // walk gains ground round the crowd, not toward the target (D-3).
                self.proposal.memory.progress_best = None;
            }
            let route = self.proposal.route(self.actor);
            let mut memory = self.proposal.memory;
            let stalled =
                note_queued_progress(&mut memory, self.actor.position, route, self.goal, queued)
                    .map_err(self.fault())?;
            self.proposal.memory = memory;
            if stalled >= STALL_ABANDON_TICKS {
                self.abandon_pursuit(outcomes, pursuit.target);
                return Ok(Stage::Break(()));
            }
        }
        Ok(Stage::Continue(()))
    }

    /// Whether an automatic chase has taken the pursuer beyond its leash: farther than the leash
    /// radius from where the chase began, routed or direct alike (5.0.14's `AcquireLeashRadius`,
    /// plan `2026-11-18-contour-footprints` Amendment 4, B-142). The first tick of a chase records
    /// where it began; an ordered attack never has a leash and clears it.
    fn beyond_leash(&mut self, pursuit: &Pursuit) -> bool {
        if pursuit.origin != AttackOrigin::Acquired {
            self.proposal.memory.leash_origin = None;
            return false;
        }
        let origin = *self
            .proposal
            .memory
            .leash_origin
            .get_or_insert(self.actor.position);
        !within_distance(self.actor.position, origin, i128::from(pursuit.leash.raw()))
    }

    /// Searches a new route after terrain refused a chasing step, and gives the target up when
    /// no route reaches firing range.
    ///
    /// The fallbacks run in order (plan `2026-12-11-unreachable-attack-target` D-3): a route into
    /// the band is adopted; against a placed structure, its contact point (B-348); an explicit
    /// attack walks to the nearest reachable point and ends there (B-360); anything else is
    /// given up.
    fn reroute_pursuit(
        &mut self,
        scene: &mut MotionScene<'_>,
        pursuit: &Pursuit,
    ) -> Result<(), MovementInvariant> {
        self.proposal.memory.repath_cooldown = REPATH_COOLDOWN_TICKS;
        scene.movement.path_searches += 1;
        let search = search_route(
            scene.pathfinder,
            scene.map,
            &self.request,
            &mut scene.movement.reach_cache,
            scene.current_tick,
            self.actor.owner.0,
        );
        match search {
            RouteSearch::Found(path) => self.adopt_detour(path.waypoints),
            RouteSearch::Retargeted(reachable, path)
                if within_distance(reachable, pursuit.target_pos, pursuit.max) =>
            {
                self.adopt_detour(path.waypoints)
            }
            RouteSearch::Retargeted(reachable, path) => {
                let mut waypoints = path.waypoints;
                if let Some(point) = self.structure_contact(scene, pursuit, Some(reachable))? {
                    waypoints.push(point);
                    self.adopt_structure_contact(scene, pursuit, waypoints, point)
                } else if pursuit.origin == AttackOrigin::Explicit {
                    self.walk_to_reachable(scene, pursuit, reachable, waypoints)
                } else {
                    self.abandon_pursuit(&mut scene.movement.route_outcomes, pursuit.target);
                    Ok(())
                }
            }
            RouteSearch::Blocked => {
                if let Some(point) = self.structure_contact(scene, pursuit, None)? {
                    self.adopt_structure_contact(scene, pursuit, vec![point], point)
                } else {
                    self.abandon_pursuit(&mut scene.movement.route_outcomes, pursuit.target);
                    Ok(())
                }
            }
        }
    }

    /// Adopts `waypoints` as the chase's route; leaving the straight line for a detour lengthens
    /// the way on purpose, so the progress record restarts.
    fn adopt_detour(&mut self, waypoints: Vec<SimVec2>) -> Result<(), MovementInvariant> {
        if self.actor.current_funnel_waypoints.is_empty() {
            self.proposal.memory.progress_best = None;
        }
        self.proposal
            .adopt_route(self.actor.position, waypoints)
            .map_err(self.fault())
    }

    /// The contact point a re-route that found no route into the band may walk to instead (plan
    /// `2026-12-11-melee-reach-to-small-structures` D-1 to D-3, B-348), in world units: against a
    /// placed structure, its contact point seen from the search's reachable point (`retargeted`)
    /// or, when the search found nothing nearer and the unit stands beside the structure, from
    /// the unit's own position, if a straight segment reaches it and it lies in the band. `None`
    /// when the target is no placed structure or no such point exists.
    fn structure_contact(
        &self,
        scene: &mut MotionScene<'_>,
        pursuit: &Pursuit,
        retargeted: Option<SimVec2>,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        let Some(structure) = scene.map.structures().get(&pursuit.target) else {
            return Ok(None);
        };
        let from = match retargeted {
            Some(reachable) => reachable,
            None if structure_reach::beside_structure(structure, self.actor.position) => {
                self.actor.position
            }
            None => return Ok(None),
        };
        let point = structure_reach::structure_contact_point(
            scene.map,
            scene.pathfinder,
            self.entry.policy,
            structure,
            from,
        )
        .map_err(self.fault())?;
        Ok(point.filter(|point| within_distance(*point, pursuit.target_pos, pursuit.max)))
    }

    /// Adopts `waypoints`, which end at the structure's contact `point`, and reports the walk to
    /// it (B-348).
    fn adopt_structure_contact(
        &mut self,
        scene: &mut MotionScene<'_>,
        pursuit: &Pursuit,
        waypoints: Vec<SimVec2>,
        point: SimVec2,
    ) -> Result<(), MovementInvariant> {
        self.adopt_detour(waypoints)?;
        scene.movement.route_outcomes.push(RouteOutcome {
            tick: self.tick,
            entity: self.entry.id,
            kind: RouteOutcomeKind::ReachedStructureContact {
                target: pursuit.target,
                point,
            },
        });
        Ok(())
    }

    /// What an explicit chase does with a route that ends at `reachable`, outside its weapon
    /// band (plan `2026-12-11-unreachable-attack-target` D-1, D-2 as restated by Amendment 1,
    /// B-360): walk there along `waypoints`, as a move order to an unreachable point does (S-4).
    ///
    /// The chase arrives when a re-route searches from inside `reachable`'s cell: the search
    /// then answers [`RouteSearch::Blocked`] and `reroute_pursuit` ends the order with
    /// [`RouteOutcomeKind::PursuitAbandoned`], as a move order issued in that cell ends. The
    /// move order's own arrival test (within one step of `reachable`, a straight probe to it
    /// permitted) is kept here as a guard for a step of half a cell or more, which can come
    /// within one step of the point from outside its cell; it ends the order the same way.
    fn walk_to_reachable(
        &mut self,
        scene: &mut MotionScene<'_>,
        pursuit: &Pursuit,
        reachable: SimVec2,
        waypoints: Vec<SimVec2>,
    ) -> Result<(), MovementInvariant> {
        let position = self.actor.position;
        let arrived = distance(position, reachable).map_err(self.fault())? <= self.entry.step
            && probe_permits(
                scene.map,
                scene.pathfinder,
                self.entry.policy,
                position,
                reachable,
            );
        if arrived {
            self.abandon_pursuit(&mut scene.movement.route_outcomes, pursuit.target);
            return Ok(());
        }
        scene.movement.route_outcomes.push(RouteOutcome {
            tick: self.tick,
            entity: self.entry.id,
            kind: RouteOutcomeKind::Retargeted {
                requested: pursuit.target_pos,
                reachable,
            },
        });
        self.adopt_detour(waypoints)
    }

    /// Reports the chase of `target` as abandoned, leaves that target alone for a while, and ends
    /// the chase's leash.
    fn abandon_pursuit(&mut self, outcomes: &mut Vec<RouteOutcome>, target: EntityId) {
        self.proposal.memory.leash_origin = None;
        outcomes.push(RouteOutcome {
            tick: self.tick,
            entity: self.entry.id,
            kind: RouteOutcomeKind::PursuitAbandoned { target },
        });
        self.proposal.abandon_target(target);
    }
}

/// The body parked on `corner`, if any: a tick-start neighbour that will not step aside for this
/// unit and touches the corner point with its own radius and the unit's, and, unless the unit is
/// already `rounding` a body at this corner, stands still.
///
/// A moving body does not start a rounding: it clears the corner by itself, and steering spaces
/// the unit from it like any other flockmate. A rounding once begun is held while any such body
/// touches the corner, moving or not: the decision to round, like its sense
/// ([`MovementMemory::corner_round`]), was taken against one snapshot and is not undone by the
/// next while its cause persists, or the unit would turn back to the corner as soon as the body
/// it rounds starts to walk (plan `2026-11-19-parked-body-aim` D-1, B-145).
fn pursuit_max_scalar(max: i128) -> Result<SimScalar, MovementMathError> {
    i64::try_from(max)
        .map(SimScalar::from_raw)
        .map_err(|_| MovementMathError::Unrepresentable)
}

/// Whether a blocking wall lies within polar-horizon lookahead of `origin`, so a direct chase
/// unwraps its route around the obstacle before wall shadows deflect it.
fn wall_within_horizon(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    entry: MotionEntry,
    origin: SimVec2,
) -> bool {
    let reach = (entry.speed * HORIZON_WALL_SPEED_TICKS)
        .max(entry.policy.radius * HORIZON_WALL_RADIUS_FACTOR)
        .max(TERRAIN_GUARD_HORIZON)
        .saturating_add(entry.policy.terrain_radius())
        .saturating_add(SimScalar::HALF);
    let req = super::contact::contact_request(entry.policy.step_class, origin, reach);
    pathfinder.wall_contact(map, &req, origin).is_some()
}

/// Whether the unit's disc fits at `origin` yet cannot sweep straight to `dest` without touching
/// blocking terrain.
fn first_leg_disc_blocked(
    map: &SimMap,
    pathfinder: &mut Pathfinder,
    request: &PathRequestWithVision<'_>,
    policy: MotionPolicy,
    origin: SimVec2,
    dest: SimVec2,
) -> bool {
    pathfinder.segment_is_passable(map, request, origin, origin)
        && !probe_permits(map, pathfinder, policy, origin, dest)
}

fn parked_on_corner<'n>(
    context: &StepContext<'n>,
    corner: SimVec2,
    rounding: bool,
) -> Option<&'n SteeringObstacle> {
    let (body, policy) = (context.body, context.policy);
    context.neighbours.iter().find(|obstacle| {
        let unyielding = match context.horizon {
            Some(hctx) => {
                is_unpushable_by_obstacle(
                    obstacle,
                    hctx.attacking_at_start,
                    body.owner,
                    body.push_priority,
                ) || (obstacle.owner == body.owner
                    && obstacle.push_priority == body.push_priority
                    && !obstacle.idle)
            }
            None => !obstacle.yields_to(body.owner, body.push_priority),
        };
        (rounding || obstacle.velocity == SimVec2::ZERO)
            && unyielding
            && within_distance(
                obstacle.pos,
                corner,
                i128::from(policy.radius.raw()) + i128::from(obstacle.radius.raw()),
            )
            && context.is_near(obstacle)
    })
}

/// The point a unit steers toward instead of its corner waypoint when a body that will not yield
/// is parked on that corner ([`parked_on_corner`]), or `None` when no body is, the geometry is
/// degenerate, or terrain refuses the step toward it. Positions are world units.
///
/// A corner hugs the obstacle it turns around, so a body parked on it can only be passed on the
/// outside of the turn (plan `2026-11-09-sc2-pathfinding` D-9 A3). The aim is the tangent point,
/// seen from the unit, of the circle around the body of radius `r_body + r_self +`
/// [`WAYPOINT_HANDOFF_MARGIN`]; inside that circle it is a point along the circle's tangent at
/// the unit, one circle radius away.
///
/// Of the two candidates, the first aim is the one further onto the corner's side of the line
/// from the unit to the next waypoint `subsequent`. Before the corner, that line cuts the
/// obstacle and the corner lies between the line and the outside of the turn, so that candidate
/// is on the outside. Its sense round the body is then kept in `sense` (`1` counter-clockwise,
/// `-1` clockwise; [`MovementMemory::corner_round`]) and every later aim takes the candidate of
/// that sense: once the unit is beside the body the line no longer cuts the obstacle, and the
/// side rule would send it back. A held sense also holds the decision to round: while `sense` is
/// set, a body touching the corner keeps the unit rounding it even once it walks (plan
/// `2026-11-19-parked-body-aim` D-1). The route is never written: this is a steering aim.
fn aim_past_parked_body(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    corner: SimVec2,
    subsequent: SimVec2,
    sense: &mut i8,
) -> Result<Option<SimVec2>, MovementMathError> {
    let (body, policy) = (context.body, context.policy);
    let Some(occupant) = parked_on_corner(context, corner, *sense != 0) else {
        return Ok(None);
    };
    let away = direction(body.pos, occupant.pos)?;
    if away == SimVec2::ZERO {
        return Ok(None);
    }
    let reach = policy.radius + occupant.radius + WAYPOINT_HANDOFF_MARGIN;
    let normal = SimVec2::new(-away.y, away.x);
    let gap = distance(body.pos, occupant.pos)?;
    let (base, lateral) = if gap > reach {
        let cosine = reach
            .checked_div(gap)
            .ok_or(MovementMathError::Unrepresentable)?;
        let sine = SimScalar::ONE
            .checked_sub(cosine.saturating_mul(cosine))
            .ok_or(MovementMathError::Unrepresentable)?
            .sqrt()
            .map_err(|_| MovementMathError::Unrepresentable)?;
        let base = checked_vec_add(
            occupant.pos,
            checked_vec_scale(away, reach.saturating_mul(cosine))?,
        )?;
        (base, checked_vec_scale(normal, reach.saturating_mul(sine))?)
    } else {
        (body.pos, checked_vec_scale(normal, reach)?)
    };
    // `normal` turns `away` a quarter counter-clockwise, so `base + lateral` lies
    // counter-clockwise round the body from the unit.
    let counter_clockwise = checked_vec_add(base, lateral)?;
    let clockwise = checked_vec_sub(base, lateral)?;
    if *sense == 0 {
        let along = direction(subsequent, body.pos)?;
        let side = difference_product(along, corner, body.pos, true)?.signum();
        if side == 0 || along == SimVec2::ZERO {
            return Ok(None);
        }
        let onto_corner_side =
            |point: SimVec2| difference_product(along, point, body.pos, true).map(|v| v * side);
        *sense = if onto_corner_side(counter_clockwise)? >= onto_corner_side(clockwise)? {
            1
        } else {
            -1
        };
    }
    let aim = if *sense > 0 {
        counter_clockwise
    } else {
        clockwise
    };
    Ok(probe_permits(context.map, pathfinder, policy, body.pos, aim).then_some(aim))
}

/// Drops leading waypoints the unit no longer needs to touch.
///
/// A corner is a means of reaching the next point. Once that point is in terrain view from here,
/// and the unit is near the corner or already beyond it (in the half-plane past the corner along
/// the next leg), the corner has done its work. Being near is measured in body widths because
/// another unit may stand exactly on the corner. Bodies on the next leg do not keep the corner:
/// they are steering's to avoid, and a unit pushed past its corner must not turn back to it
/// (plan `2026-11-09-sc2-pathfinding` D-9 A2). A corner with a body parked on it is passed only
/// beyond it: until then the unit rounds the body on the outside ([`aim_past_parked_body`]), and
/// heading straight for the next point from beside the body would push it into the gap between
/// the body and the obstacle the corner turns around. A unit already rounding a body at the
/// corner (`MovementMemory::corner_round` set) keeps it while any non-yielding body touches the
/// corner, as [`aim_past_parked_body`] keeps aiming past it: the two must agree, or a held
/// rounding would hand its corner off by distance while still aiming past the body (plan
/// `2026-11-19-parked-body-aim` D-1).
///
/// The view is the step's own: the leg to the next point must pass [`probe_permits`], the
/// centre rule and then the sweep of the disc at the terrain radius, or, for a body that does not
/// fit where it stands, of its clearance there less `WALL_PROBE_SLACK` (2⁻¹⁴ world units; plan
/// `2026-11-11-contact-and-missiles` D-3, R-3). So the hand-off never promises a leg the step
/// would refuse (plan `2026-11-29-wall-clearance` D-1, B-240). A body tangent to a wall at the
/// fixed-point rounding depth, which lies below that slack (that plan's §4.6), keeps a corner
/// whose next leg cuts it; a body really wedged by a spawn, a placement or a push hands off along
/// a leg that does not take it deeper; a body clear of walls is tested at its terrain radius.
fn drop_passed_waypoints(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    actor: &Entity,
    proposal: &mut MotionProposal,
) -> Result<(), MovementMathError> {
    let (map, policy) = (context.map, context.policy);
    let handoff = context
        .speed
        .max(policy.radius + policy.radius + WAYPOINT_HANDOFF_MARGIN);
    while let [first, subsequent, ..] = *proposal.route(actor) {
        let gap = distance(actor.position, first)?;
        let past = gap <= TERRAIN_GUARD_HORIZON
            && checked_dot(
                checked_vec_sub(actor.position, first)?,
                checked_vec_sub(subsequent, first)?,
            )? >= SimScalar::ZERO;
        let near = gap <= handoff
            && parked_on_corner(context, first, proposal.memory.corner_round != 0).is_none();
        if !near && !past {
            break;
        }
        if !probe_permits(map, pathfinder, policy, actor.position, subsequent) {
            break;
        }
        proposal.pass_waypoint(
            actor,
            policy.radius + policy.radius + WAYPOINT_HANDOFF_MARGIN,
        );
    }
    Ok(())
}

/// This tick's own-motion budget for a unit whose effective top speed is `top`, world units per
/// tick, having moved `previous` (world units) on the tick before.
///
/// `StarCraft` II's `Acceleration` (`CUnit`, Normal units per second squared, converted to world
/// units per tick per tick in the catalog) raises speed by at most that much per tick. An
/// `acceleration` at or above the archetype's `max_speed` reaches any speed within one tick,
/// so it is instant, as the game's `1000`; comparing with the archetype's speed rather than the
/// effective one keeps a buffed unit (Stimpack) instant too.
fn accelerated_speed(
    top: SimScalar,
    acceleration: SimScalar,
    archetype_speed: SimScalar,
    previous: SimVec2,
) -> SimScalar {
    if acceleration >= archetype_speed {
        return top;
    }
    top.min(previous.length().saturating_add(acceleration))
}

/// The highest speed from which a unit losing `deceleration` per tick still stops within
/// `remaining` world units: the root `v` of `v² ÷ (2 d) + v ÷ 2 = remaining`, the distance a
/// tick-by-tick braking run from `v` covers. It is at least `remaining` once `remaining` is at
/// most `deceleration`, so the unit always snaps onto its goal (the fixed-point root rounds
/// down, so this floor is applied explicitly).
fn braking_speed(
    remaining: SimScalar,
    deceleration: SimScalar,
) -> Result<SimScalar, MovementMathError> {
    let half = deceleration
        .checked_div(SimScalar::from_i32(2))
        .ok_or(MovementMathError::Unrepresentable)?;
    let root = deceleration
        .checked_mul(remaining)
        .and_then(|product| product.checked_mul(SimScalar::from_i32(2)))
        .and_then(|twice| twice.checked_add(half.checked_mul(half)?))
        .ok_or(MovementMathError::Unrepresentable)?
        .sqrt()
        .map_err(|_| MovementMathError::Unrepresentable)?;
    Ok(root.saturating_sub(half).max(remaining.min(deceleration)))
}

/// Computes the pre-wall-slide desired displacement vector for [`step_toward`].
fn compute_step_velocity(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    horizon_scratch: &mut HorizonScratch,
    proposal: &mut MotionProposal,
    next: SimVec2,
    gap: SimScalar,
    ignored: Option<EntityId>,
) -> Result<(SimVec2, bool, bool), MovementMathError> {
    if let Some(hctx) = context.horizon {
        let (velocity, next_pref) = horizon_step(
            &HorizonInput {
                map: context.map,
                policy: context.policy,
                body: context.body,
                top_speed: hctx.top_speed,
                step_budget: context.speed,
                goal: next,
                gap,
                ignored,
                ignore_far: hctx.ignore_far,
                melee_nudge: hctx.melee_nudge,
                attack_walk: if ignored.is_none() {
                    hctx.attack_walk
                } else {
                    AttackWalkMode::None
                },
                neighbours: context.neighbours,
                attacking_at_start: hctx.attacking_at_start,
                fresh_command_ids: hctx.fresh_command_ids,
                prev_velocity: proposal.velocity,
                order_continuing: hctx.order_continuing,
                side_pref: proposal.memory.side_pref,
            },
            pathfinder,
            horizon_scratch,
            |obstacle| context.admits(obstacle),
        )?;
        proposal.memory.side_pref = next_pref;
        return Ok((velocity, false, false));
    }
    let heading = proposed_heading(context, proposal, next, ignored)?;
    let mut velocity = checked_vec_scale(heading, context.speed)?;
    if context.policy.layer == MovementLayer::Ground {
        velocity = keep_terrain_view(context, pathfinder, next, gap, velocity)?;
    }
    let mut crowded = false;
    if context.intent.is_none() {
        let unblocked = velocity;
        velocity = remove_blocked_velocity(context.body, velocity, context.neighbours)?;
        crowded = velocity != unblocked;
        if let Some(target) = context.surround {
            velocity = surround_walk(context, pathfinder, proposal, next, velocity, target)?;
        }
        if is_waiting(velocity, context.speed) {
            return Ok((SimVec2::ZERO, crowded, true));
        }
    }
    Ok((velocity, crowded, false))
}

/// Whether snapping straight to `next` reverses an ongoing `Horizon` order's previous-tick step.
fn snap_reverses_horizon(
    horizon: Option<HorizonContext<'_>>,
    prev_vel: SimVec2,
    snap_vel: SimVec2,
) -> Result<bool, MovementMathError> {
    let Some(hctx) = horizon.filter(|h| h.order_continuing) else {
        return Ok(false);
    };
    let min_spd = hctx.top_speed / SOLVER_M1_MIN_SPEED_DIV;
    if distance(prev_vel, SimVec2::ZERO)? <= min_spd || distance(snap_vel, SimVec2::ZERO)? < min_spd
    {
        return Ok(false);
    }
    let prev_ang = SimAngle::atan2(prev_vel.y, prev_vel.x);
    let snap_ang = SimAngle::atan2(snap_vel.y, snap_vel.x);
    Ok(prev_ang.diff(snap_ang).unsigned_abs() > HORIZON_REVERSE_SETTLE_ANGLE)
}

/// Takes one step toward `next`, `gap` world units away, avoiding `neighbours`.
///
/// A unit whose admissible step, after bodies that will not yield have taken their share, is
/// shorter than [`WAIT_THRESHOLD`] of its step waits: it neither moves nor turns, keeps its order
/// and plays `Idle`, and tries again next tick (plan `2026-11-09-friendly-blocking` D-1.3). It
/// does not step into the gap and get pushed back out, which vibrated (bug B-103). The same holds
/// for a step that the slide along a wall cuts below that share ([`after_wall_slide`]).
///
/// Returns whether terrain refused the step as planned, so the caller can check its route.
fn step_toward(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    horizon_scratch: &mut HorizonScratch,
    proposal: &mut MotionProposal,
    next: SimVec2,
    gap: SimScalar,
    ignored: Option<EntityId>,
) -> Result<bool, MovementMathError> {
    let StepContext {
        map,
        policy,
        speed,
        body,
        neighbours,
        hull,
        ..
    } = *context;
    let origin = body.pos;
    let blocked_at_snap = context.horizon.is_some_and(|hctx| {
        neighbours.iter().any(|o| {
            o.id != body.id
                && ignored != Some(o.id)
                && is_unpushable_by_obstacle(
                    o,
                    hctx.attacking_at_start,
                    body.owner,
                    body.push_priority,
                )
                && within_distance(next, o.pos, i128::from((body.radius + o.radius).raw()))
        })
    });
    if gap <= speed && !blocked_at_snap && probe_permits(map, pathfinder, policy, origin, next) {
        let snap_vel = checked_vec_sub(next, origin)?;
        if snap_reverses_horizon(context.horizon, proposal.velocity, snap_vel)? {
            proposal.velocity = SimVec2::ZERO;
            proposal.anim = AnimState::Idle;
            return Ok(false);
        }
        proposal.position = next;
        proposal.velocity = snap_vel;
        proposal.anim = AnimState::Walk;
        gate_step_by_facing(hull, origin, proposal);
        return Ok(false);
    }
    let (mut velocity, crowded, wait_now) = compute_step_velocity(
        context,
        pathfinder,
        horizon_scratch,
        proposal,
        next,
        gap,
        ignored,
    )?;
    if wait_now {
        proposal.velocity = SimVec2::ZERO;
        proposal.anim = AnimState::Idle;
        return Ok(false);
    }
    // The probe is the disc's (plan `2026-11-11-contact-and-missiles` D-3, R-3): a step that
    // would press the disc into a wall slides along it instead, or waits on a sliver of slide
    // ([`after_wall_slide`]).
    let mut refused = false;
    if !probe_permits(
        map,
        pathfinder,
        policy,
        origin,
        checked_vec_add(origin, velocity)?,
    ) {
        let slid = slide_along_wall(map, pathfinder, policy, origin, velocity)?;
        match after_wall_slide(velocity, slid, speed, crowded) {
            WallSlide::Step {
                velocity: step,
                refused: cut,
            } => {
                velocity = step;
                refused = cut;
            }
            WallSlide::Wait { refused: cut } => {
                proposal.velocity = SimVec2::ZERO;
                proposal.anim = AnimState::Idle;
                return Ok(cut);
            }
        }
    }
    let wanted = checked_vec_add(origin, velocity)?;
    if let Some(position) = slide_target(map, policy, origin, wanted) {
        proposal.position = position;
        proposal.velocity = velocity;
        if velocity != SimVec2::ZERO {
            proposal.heading = SimAngle::atan2(velocity.y, velocity.x);
        }
        proposal.anim = AnimState::Walk;
    } else {
        proposal.velocity = SimVec2::ZERO;
    }
    gate_step_by_facing(hull, origin, proposal);
    Ok(refused)
}

/// The unit heading of a step toward `next`: legacy steering, or under the solver pipeline the
/// intent of plan `2026-11-20-contact-solver` (I-1 to I-4), whose one-pair side commitment is kept
/// in the proposal's memory.
fn proposed_heading(
    context: &StepContext<'_>,
    proposal: &mut MotionProposal,
    next: SimVec2,
    ignored: Option<EntityId>,
) -> Result<SimVec2, MovementMathError> {
    let Some(horizon_factor) = context.intent else {
        return steer_body(context.body, next, ignored, context.neighbours);
    };
    let decided = intent_heading(
        &IntentInput {
            body: context.body,
            next,
            speed: context.speed,
            ignored,
            neighbours: context.neighbours,
            horizon_factor,
            side: SideMemory {
                partner: proposal.memory.side_partner,
                left: proposal.memory.side_left,
            },
        },
        |obstacle| context.admits(obstacle),
    )?;
    proposal.memory.side_partner = decided.side.partner;
    proposal.memory.side_left = decided.side.left;
    Ok(decided.heading)
}

/// What a step that the disc probe refused becomes after [`slide_along_wall`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WallSlide {
    /// Take the step; it counts as refused when it keeps less than half the step asked for.
    Step {
        /// The step to take, world units per tick: the slide, or the step itself where no slide
        /// is admitted.
        velocity: SimVec2,
        /// Whether the step counts as refused, so the caller looks at its route.
        refused: bool,
    },
    /// Bodies block the step and the slide keeps less than [`WAIT_THRESHOLD`] of the budget:
    /// the unit waits.
    Wait {
        /// Whether the step counts as refused, as for [`WallSlide::Step`].
        refused: bool,
    },
}

/// Decides a refused step `velocity` given its slide along the wall `slid` (`None` when no slide
/// is admitted) and the unit's step budget `speed`, all in world units per tick; `crowded` says
/// whether bodies that will not yield cut the step before the wall did.
///
/// A slide that keeps at least half the step walks along the wall. One that keeps less meets the
/// wall nearly head-on and counts as refused, so the caller looks at its route (the half step at
/// which a blocked attacker starts its surround walk). In a crowd, a slide below the waiting
/// share of the budget is not taken at all: the unit waits, as one blocked by bodies does
/// (friendly-blocking D-1.3, R1), instead of creeping and turning by a sliver every tick
/// (evidence `2026-11-11-contact-and-missiles` §4a). A unit alone at a wall takes even a sliver:
/// it is heading into a corner it must round, and waiting would hold it there for good. A step that cannot slide keeps its velocity and is
/// refused; the centre rule's slide and the settle then complete it.
fn after_wall_slide(
    velocity: SimVec2,
    slid: Option<SimVec2>,
    speed: SimScalar,
    crowded: bool,
) -> WallSlide {
    let Some(slid) = slid else {
        return WallSlide::Step {
            velocity,
            refused: true,
        };
    };
    let half = velocity.length().saturating_mul(SimScalar::HALF);
    let refused = within_distance(slid, SimVec2::ZERO, i128::from(half.raw()));
    if crowded && is_waiting(slid, speed) {
        return WallSlide::Wait { refused };
    }
    WallSlide::Step {
        velocity: slid,
        refused,
    }
}

/// Whether a unit whose step budget is `speed` (world units per tick) and whose admissible step
/// is `velocity` waits this tick: a step no longer than [`WAIT_THRESHOLD`] of the budget.
fn is_waiting(velocity: SimVec2, speed: SimScalar) -> bool {
    let threshold = speed.saturating_mul(WAIT_THRESHOLD);
    within_distance(velocity, SimVec2::ZERO, i128::from(threshold.raw()))
}

/// Walks a blocked attacker round the crowd in its way to `next`, on the side it keeps (the
/// surround walk, plan `2026-11-09-friendly-blocking` D-2, bugs B-104 and B-105).
///
/// The walk starts when the forward part of the admissible step `velocity` is below half the
/// unit's step and a standing friend that will not step aside lies just ahead. The unit then steps
/// across its way to `next` at full speed, on the side chosen when it first walked for this
/// target ([`surround_side`]) and kept in [`MovementMemory::flank_left`] even as the nearest
/// blocker changes or the walk pauses. A side closed by a body or terrain for
/// [`FLANK_REVERSE_TICKS`] is given up for the other once; when that closes too, or the unit has
/// walked one full circle round `next` (D-3; for an attack-move without a target, its scan
/// range), the walk is spent and the unit waits. A walk spent because both sides closed walks
/// again when the side that closed last opens for a whole step ([`closed_side_reopens`]); any
/// spent walk walks again when the unit gains ground ([`note_queued_progress`]) or its target or
/// order changes (plan `2026-11-19-crowd-edge-steering-2` D-2). Only a free straight way in pauses
/// a walk in progress, and the unit then steps forward; the sides tried and the distance walked
/// count for the whole approach to one target, and a walk toward another target, or under a new
/// order, starts afresh. Returns the step to take; zero means wait (friendly-blocking plan
/// Amendment 4 records the changes to D-2 and D-3).
fn surround_walk(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    proposal: &mut MotionProposal,
    next: SimVec2,
    velocity: SimVec2,
    target: Option<EntityId>,
) -> Result<SimVec2, MovementMathError> {
    let StepContext {
        map,
        policy,
        speed,
        body,
        neighbours,
        ..
    } = *context;
    let memory = &mut proposal.memory;
    if memory.flank_target != target {
        end_surround_walk(memory);
        memory.flank_target = target;
    }
    let ahead = direction(next, body.pos)?;
    let half_pace = speed.saturating_mul(SimScalar::HALF);
    let mut forward_free = checked_dot(velocity, ahead)? >= half_pace;
    let mut velocity = velocity;
    if forward_free && memory.flank_active {
        // A walk in progress ends only when the straight way in is open, not when steering finds
        // a step that edges forward and back across the walk. Open means the whole straight step
        // is free, short by at most what contact nudges a standing body (`STANDING_DRIFT`): a
        // walk starts below half a step forward and ends at a full one, so a unit at the crowd's
        // edge, whose straight step is clipped to between the two, keeps walking instead of
        // stepping in and out of contact every tick (friendly-blocking plan Amendment 7). The
        // way must also hold the room the walk's own retreat made, so a walk that stepped back
        // round a body does not end on that room and step straight back into the same contact
        // (plan `2026-11-19-crowd-edge-steering-2` D-1).
        let reach = speed.saturating_add(memory.flank_retreat);
        let straight = remove_blocked_velocity(body, checked_vec_scale(ahead, reach)?, neighbours)?;
        forward_free = admits_whole_step(straight, ahead, reach)?;
    } else if forward_free && memory.flank_walked > SimScalar::ZERO {
        // A unit that has walked round this crowd goes in straight while its walk pauses:
        // steering's step can lead back across the walk, and the next blocked tick sends the unit
        // out along it again, a step reversed every tick.
        velocity = remove_blocked_velocity(body, checked_vec_scale(ahead, speed)?, neighbours)?;
        forward_free = checked_dot(velocity, ahead)? >= half_pace;
    }
    if !forward_free && !memory.flank_active && !friend_blocks_ahead(context, ahead)? {
        return Ok(velocity);
    }
    if forward_free {
        // The unit steps forward. The sides it tried stay tried for this target, so a crowd that
        // opens for a tick and closes again cannot send it back and forth for ever.
        memory.flank_active = false;
        memory.flank_retreat = SimScalar::ZERO;
        memory.flank_blocked_ticks = 0;
        return Ok(velocity);
    }
    if memory.flank_spent {
        // A spent walk waits until the crowd beside it changes: the side that closed against it
        // opens, it gains ground, or its target changes. A boxed-in unit stands (Q0074).
        if !closed_side_reopens(context, pathfinder, memory, ahead, next, target)? {
            return Ok(SimVec2::ZERO);
        }
        end_surround_walk(memory);
    }
    if !memory.flank_active {
        memory.flank_active = true;
        if memory.flank_walked == SimScalar::ZERO && !memory.flank_reversed {
            memory.flank_left = surround_side(body, next, target, neighbours)?;
        }
    }
    let across = across_on_side(ahead, memory.flank_left)?;
    let step = remove_blocked_velocity(body, checked_vec_scale(across, speed)?, neighbours)?;
    let open = !is_waiting(step, speed)
        && probe_permits(
            map,
            pathfinder,
            policy,
            body.pos,
            checked_vec_add(body.pos, step)?,
        );
    if open {
        memory.flank_blocked_ticks = 0;
        memory.flank_walked = memory.flank_walked.saturating_add(step.length());
        memory.flank_retreat = add_retreat(memory.flank_retreat, step, ahead)?;
        // A chase walks at most one circle round its target (D-3). An attack-move without a
        // target walks to bring an enemy ahead into scan; one that has walked its scan range
        // sideways and still sees none would only stretch the line (Amendment 4).
        if memory.flank_walked >= walk_bound(context, next, target)? {
            memory.flank_active = false;
            memory.flank_spent = true;
        }
        return Ok(step);
    }
    memory.flank_blocked_ticks = memory.flank_blocked_ticks.saturating_add(1);
    if memory.flank_blocked_ticks >= FLANK_REVERSE_TICKS {
        memory.flank_blocked_ticks = 0;
        if memory.flank_reversed {
            memory.flank_active = false;
            memory.flank_spent = true;
        } else {
            memory.flank_reversed = true;
            memory.flank_left = !memory.flank_left;
        }
    }
    Ok(SimVec2::ZERO)
}

/// The distance a surround walk toward `next` may walk before it is spent, in world units: one
/// circle round `next` for a chase of `target` (D-3), the unit's scan range for an attack-move
/// without one (friendly-blocking plan Amendment 4).
fn walk_bound(
    context: &StepContext<'_>,
    next: SimVec2,
    target: Option<EntityId>,
) -> Result<SimScalar, MovementMathError> {
    Ok(match target {
        Some(_) => distance(context.body.pos, next)?.saturating_mul(SimScalar::TWO_PI),
        None => context.scan_range,
    })
}

/// The unit vector across the way `ahead` (a unit vector) on the walk's side: left of it when
/// `left` is true.
fn across_on_side(ahead: SimVec2, left: bool) -> Result<SimVec2, MovementMathError> {
    let across = SimVec2::new(-ahead.y, ahead.x);
    if left {
        Ok(across)
    } else {
        checked_vec_sub(SimVec2::ZERO, across)
    }
}

/// Whether the admissible step `step` keeps the whole of a step of `reach` world units along the
/// unit vector `direction`, short by at most what contact nudges a standing body
/// ([`STANDING_DRIFT`]): the test that ends a walk in progress (friendly-blocking plan
/// Amendment 7) and re-arms a spent one ([`closed_side_reopens`]).
fn admits_whole_step(
    step: SimVec2,
    direction: SimVec2,
    reach: SimScalar,
) -> Result<bool, MovementMathError> {
    Ok(checked_dot(step, direction)? >= reach.saturating_sub(STANDING_DRIFT))
}

/// Whether a spent surround walk re-arms because the side that closed last opens (plan
/// `2026-11-19-crowd-edge-steering-2` D-2).
///
/// Only a walk spent by closed sides qualifies: one that walked its bound ([`walk_bound`])
/// re-arms only on ground gained or a new target, since an open side would start the same circle
/// again. The side is the one the walk kept, [`MovementMemory::flank_left`], which is the side
/// that closed last; the other closed earlier and the unit has walked away from it, so it says
/// nothing about the crowd. The side opens when the across step of a whole `speed` keeps all but
/// [`STANDING_DRIFT`] of itself past the bodies ([`admits_whole_step`]) and the terrain permits
/// it: a body eased off a wall or a friend by contact gains slivers, never a whole step, so contact
/// creep does not re-arm the walk.
fn closed_side_reopens(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    memory: &MovementMemory,
    ahead: SimVec2,
    next: SimVec2,
    target: Option<EntityId>,
) -> Result<bool, MovementMathError> {
    let StepContext {
        map,
        policy,
        speed,
        body,
        neighbours,
        ..
    } = *context;
    if memory.flank_walked >= walk_bound(context, next, target)? {
        return Ok(false);
    }
    let across = across_on_side(ahead, memory.flank_left)?;
    let step = remove_blocked_velocity(body, checked_vec_scale(across, speed)?, neighbours)?;
    Ok(admits_whole_step(step, across, speed)?
        && probe_permits(
            map,
            pathfinder,
            policy,
            body.pos,
            checked_vec_add(body.pos, step)?,
        ))
}

/// `retreat` plus the backward part of the walk step `step` along the way in `ahead` (a unit
/// vector), `max(0, -step · ahead)`, in world units; saturating (plan
/// `2026-11-19-crowd-edge-steering-2` D-1.1).
fn add_retreat(
    retreat: SimScalar,
    step: SimVec2,
    ahead: SimVec2,
) -> Result<SimScalar, MovementMathError> {
    let along = checked_dot(step, ahead)?;
    Ok(if along < SimScalar::ZERO {
        retreat.saturating_sub(along)
    } else {
        retreat
    })
}

/// Clears the surround walk for a new target, keeping the side last walked.
fn end_surround_walk(memory: &mut MovementMemory) {
    memory.flank_active = false;
    memory.flank_reversed = false;
    memory.flank_spent = false;
    memory.flank_blocked_ticks = 0;
    memory.flank_walked = SimScalar::ZERO;
    memory.flank_retreat = SimScalar::ZERO;
}

/// Whether a friend of the unit that stands ([`SteeringObstacle::is_standing`]) and will not step aside
/// lies within one step of its edge, on the side toward `ahead` (a unit vector).
fn friend_blocks_ahead(
    context: &StepContext<'_>,
    ahead: SimVec2,
) -> Result<bool, MovementMathError> {
    friend_ahead(context, ahead, SteeringObstacle::is_standing)
}

/// Whether a friend that holds its ground ([`SteeringObstacle::anchored`]: on hold, immobile, or
/// anchored in combat) lies within one step of the unit's edge, on the side toward `ahead`: a
/// tick the unit spends queued behind it is not a stalled tick (plan
/// `2026-11-19-crowd-edge-steering` D-4, Q0089 answered yes).
fn friend_holds_ahead(
    context: &StepContext<'_>,
    ahead: SimVec2,
) -> Result<bool, MovementMathError> {
    friend_ahead(context, ahead, |obstacle| obstacle.anchored)
}

/// Whether a friend that will not step aside for the unit ([`SteeringObstacle::yields_to`]
/// false), anchored, walking or attacking, lies within one step of its edge, on the side toward
/// `ahead` (a unit vector). Under `MovementPipeline::Horizon` allies are not pushed (an attacker
/// is nudged only within its own weapon band), so a tick a chase spends behind such a friend is
/// queued, not stalled (`D-H7g`, plan `2026-11-28-unified-crowd-horizon` Amendment 8, which
/// extends D-4's anchored friends by the owner's contact rules).
fn friend_unyielding_ahead(
    context: &StepContext<'_>,
    ahead: SimVec2,
) -> Result<bool, MovementMathError> {
    friend_ahead(context, ahead, |_| true)
}

/// Whether a friend of the unit for which `holds` is true, and that will not step aside, lies
/// within one step of its edge, on the side toward `ahead` (a unit vector).
fn friend_ahead(
    context: &StepContext<'_>,
    ahead: SimVec2,
    holds: impl Fn(&SteeringObstacle) -> bool,
) -> Result<bool, MovementMathError> {
    let (body, speed) = (context.body, context.speed);
    for obstacle in context.neighbours {
        if obstacle.id == body.id
            || obstacle.owner != body.owner
            || !holds(obstacle)
            || obstacle.yields_to(body.owner, body.push_priority)
        {
            continue;
        }
        let reach = i128::from(body.radius.raw())
            + i128::from(obstacle.radius.raw())
            + i128::from(speed.raw());
        if within_distance(body.pos, obstacle.pos, reach)
            && difference_product(ahead, obstacle.pos, body.pos, false)? > 0
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Undoes a sidestep that would lose sight of `next` across a cliff edge.
///
/// Only the stretch of leg just ahead is compared, which is all a single step can affect.
fn keep_terrain_view(
    context: &StepContext<'_>,
    pathfinder: &mut Pathfinder,
    next: SimVec2,
    gap: SimScalar,
    velocity: SimVec2,
) -> Result<SimVec2, MovementMathError> {
    let (map, origin) = (context.map, context.body.pos);
    let straight = direction(next, origin)?;
    let straight_velocity = checked_vec_scale(straight, context.speed)?;
    if velocity == straight_velocity {
        return Ok(velocity);
    }
    let horizon = checked_vec_add(
        origin,
        checked_vec_scale(straight, gap.min(TERRAIN_GUARD_HORIZON))?,
    )?;
    let stepped = checked_vec_add(origin, velocity)?;
    let loses_view = probe_permits(map, pathfinder, context.policy, origin, stepped)
        && map.ground_segment_is_connected_in(
            context.policy.step_class,
            origin,
            horizon,
            |_, _| true,
        )
        && !map.ground_segment_is_connected_in(
            context.policy.step_class,
            stepped,
            horizon,
            |_, _| true,
        );
    Ok(if loses_view {
        straight_velocity
    } else {
        velocity
    })
}

#[cfg(test)]
mod tests {
    use super::{after_wall_slide, band_cut, hull_allows_step, WallSlide};
    use sim_types::{SimAngle, SimScalar, SimVec2};

    fn raw(x: f64) -> i128 {
        i128::from(SimScalar::from_num(x).raw())
    }

    /// Plan `2026-12-03-slowing-and-no-deceleration` D-2: a glide inside the band is kept whole.
    #[test]
    fn a_glide_inside_the_band_is_kept() -> Result<(), super::MovementMathError> {
        let kept = band_cut(v(7.5, 0.0), v(0.1, 0.0), v(10.0, 0.0), (0, raw(3.0)))?;
        assert_eq!(kept, v(0.1, 0.0));
        Ok(())
    }

    /// D-2: a glide leaving the outer edge stops just inside it.
    #[test]
    fn a_glide_out_of_the_band_stops_on_its_outer_edge() -> Result<(), super::MovementMathError> {
        let centre = v(10.0, 0.0);
        let kept = band_cut(v(7.05, 0.0), v(-0.2, 0.0), centre, (0, raw(3.0)))?;
        let end = SimVec2::new(SimScalar::from_num(7.05) + kept.x, kept.y);
        let separation = i128::from(end.distance(centre).raw());
        assert!(separation <= raw(3.0), "{separation}");
        assert!(kept.x < SimScalar::from_num(-0.0499), "{kept:?}");
        Ok(())
    }

    /// D-2: a tangential glide is cut where it meets the outer circle.
    #[test]
    fn a_tangential_glide_is_cut_on_the_circle() -> Result<(), super::MovementMathError> {
        let centre = v(0.0, 0.0);
        let kept = band_cut(v(2.9, 0.0), v(0.0, 1.0), centre, (0, raw(3.0)))?;
        // √(3² − 2.9²) ≈ 0.7681.
        let y = f64::from(kept.y.to_f32());
        assert!((y - 0.7681).abs() < 1e-3, "{kept:?}");
        Ok(())
    }

    /// D-2: a glide closing on the centre stops on the inner edge of a band with a minimum.
    #[test]
    fn a_glide_stops_on_the_inner_edge() -> Result<(), super::MovementMathError> {
        let centre = v(0.0, 0.0);
        let kept = band_cut(v(2.2, 0.0), v(-0.5, 0.0), centre, (raw(2.0), raw(6.0)))?;
        let x = f64::from(kept.x.to_f32());
        assert!((x + 0.2).abs() < 1e-3, "{kept:?}");
        Ok(())
    }

    /// A zero glide stays zero.
    #[test]
    fn no_glide_is_no_step() -> Result<(), super::MovementMathError> {
        assert_eq!(
            band_cut(v(1.0, 0.0), SimVec2::ZERO, v(0.0, 0.0), (0, raw(3.0)))?,
            SimVec2::ZERO
        );
        Ok(())
    }

    fn v(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// A flat 40 × 40 world with a 3×3 structure at cells (18, 18) and, beside its west face,
    /// two ground units of different collision radii; returns the world, the structure and the
    /// larger unit radius.
    fn structure_and_units(
    ) -> Result<(crate::SimWorld, sim_types::EntityId, SimScalar), Box<dyn std::error::Error>> {
        use sim_types::{MoverType, PlayerId, ShapeKind};
        let map = sim_map::GameMap::new(
            40,
            40,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0x0B_131);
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
        let ground: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|a| a.unit_type_id)
            .take(2)
            .collect();
        let [small, large] = ground[..] else {
            return Err("two ground units".into());
        };
        for (kind, radius) in [(small, 0.375), (large, 0.625)] {
            let arch = world.catalog.get_mut(kind)?;
            arch.collision_radius = SimScalar::from_num(radius);
            arch.default_locomotion.terrain_radius = SimScalar::from_num(radius);
        }
        let structure = world.spawn_structure(structure_type, PlayerId(0), 18, 18)?;
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        world.spawn_unit(small, PlayerId(0), at(17.4, 19.5))?;
        world.spawn_unit(large, PlayerId(1), at(14.0, 19.5))?;
        Ok((world, structure, SimScalar::from_num(0.625)))
    }

    /// Plan `2026-11-18-structure-contact` D-2 B2: after the movement snapshot, the ground
    /// obstacles hold the two units and not the registered structure (whose half-width 1.5
    /// exceeds both unit radii), and the largest ground radius is the larger unit's.
    #[test]
    fn a_registered_structure_is_no_steering_obstacle() -> Result<(), Box<dyn std::error::Error>> {
        let (mut world, structure, largest) = structure_and_units()?;
        let mut entries = Vec::new();
        world.prepare_movement_snapshot(&mut entries);
        assert!(world.drain_diagnostics().next().is_none());
        assert_eq!(entries.len(), 3, "the structure is still validated");
        let ids: Vec<_> = world.movement.obstacles[0].iter().map(|o| o.id).collect();
        assert_eq!(ids.len(), 2, "the two units: {ids:?}");
        assert!(!ids.contains(&structure), "{ids:?}");
        assert_eq!(world.movement.largest_radius[0], largest);
        Ok(())
    }

    /// Review F-2 (plan `2026-11-18-inner-radius` T5): a cast approach's goal outside the map is
    /// moved into the body's terrain-radius domain, so a body of radius 0.5 and terrain radius
    /// 0.3125 is clamped to 0.3125 from each edge, not 0.5.
    #[test]
    fn a_cast_goal_is_clamped_into_the_terrain_radius_domain(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{clamp_into_domain, MotionPolicy, MovementLayer};
        let map = sim_map::GameMap::new(
            20,
            16,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius: SimScalar::from_num(0.5),
            terrain: SimScalar::from_num(0.3125),
            class: sim_types::CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        assert_eq!(
            clamp_into_domain(policy, &map, v(-3.0, 0.1)),
            v(0.3125, 0.3125)
        );
        assert_eq!(
            clamp_into_domain(policy, &map, v(25.0, 30.0)),
            v(20.0 - 0.3125, 16.0 - 0.3125)
        );
        assert_eq!(clamp_into_domain(policy, &map, v(0.4, 9.0)), v(0.4, 9.0));
        Ok(())
    }

    /// A slide along the wall that keeps most of the step is taken and is not refused.
    #[test]
    fn a_slide_keeping_most_of_the_step_walks_along_the_wall() {
        let speed = SimScalar::from_num(0.126);
        let decided = after_wall_slide(v(0.0, 0.126), Some(v(0.1, 0.0)), speed, true);
        assert_eq!(
            decided,
            WallSlide::Step {
                velocity: v(0.1, 0.0),
                refused: false
            }
        );
    }

    /// A slide below half the step but above the waiting share is taken and counts as refused.
    #[test]
    fn a_short_slide_is_taken_and_counts_as_refused() {
        let speed = SimScalar::from_num(0.126);
        let decided = after_wall_slide(v(0.0, 0.126), Some(v(0.03, 0.0)), speed, true);
        assert_eq!(
            decided,
            WallSlide::Step {
                velocity: v(0.03, 0.0),
                refused: true
            }
        );
    }

    /// A slide below one eighth of the budget is not crept along: the unit waits (the queue at
    /// the ramp W wall end, plan `2026-11-11-contact-and-missiles` evidence §4).
    #[test]
    fn a_sliver_of_slide_waits_instead_of_creeping() {
        let speed = SimScalar::from_num(0.126);
        // One eighth of 0.126 is 0.01575; 0.0149 and 0.0105 are the steps the evidence traced.
        for sliver in [0.0149, 0.0105, 0.0001] {
            let decided = after_wall_slide(v(0.0, 0.126), Some(v(sliver, 0.0)), speed, true);
            assert_eq!(decided, WallSlide::Wait { refused: true }, "{sliver}");
        }
        // A step that remove_blocked_velocity already cut short keeps its sliver unrefused.
        let decided = after_wall_slide(v(0.0, 0.02), Some(v(0.0149, 0.0)), speed, true);
        assert_eq!(decided, WallSlide::Wait { refused: false });
        // The share is of the budget: a slower budget walks the slide a faster one waits on.
        let slow = SimScalar::from_num(0.08);
        let decided = after_wall_slide(v(0.0, 0.08), Some(v(0.0149, 0.0)), slow, true);
        assert!(
            matches!(decided, WallSlide::Step { refused: true, .. }),
            "{decided:?}"
        );
    }

    /// A unit alone at a wall takes even a sliver of slide: it must round the corner it heads
    /// into, and waiting would hold it there (a rhino beetle at the ramp W wall end of
    /// `test_live_battle_scenario_dual_ramp_traversal`).
    #[test]
    fn a_sliver_alone_at_a_wall_is_taken() {
        let speed = SimScalar::from_num(0.126);
        let decided = after_wall_slide(v(0.0, 0.126), Some(v(0.0105, 0.0)), speed, false);
        assert_eq!(
            decided,
            WallSlide::Step {
                velocity: v(0.0105, 0.0),
                refused: true
            }
        );
    }

    /// A step with no admitted slide keeps its velocity and is refused.
    #[test]
    fn a_step_without_a_slide_is_refused_unchanged() {
        let speed = SimScalar::from_num(0.126);
        let decided = after_wall_slide(v(0.1, 0.05), None, speed, true);
        assert_eq!(
            decided,
            WallSlide::Step {
                velocity: v(0.1, 0.05),
                refused: true
            }
        );
    }

    /// A friend of radius 0.375 holding its ground at `pos`.
    fn holder(pos: SimVec2) -> crate::steering::SteeringObstacle {
        use sim_types::{EntityId, PlayerId};
        crate::steering::SteeringObstacle {
            owner: PlayerId(0),
            push_priority: 10,
            anchored: true,
            idle: false,
            ..crate::steering::SteeringObstacle::new(
                EntityId(2),
                pos,
                SimScalar::from_num(0.375),
                v(0.0, 0.0),
            )
        }
    }

    /// Runs `probe` on the step context of a unit of radius 0.375 and step 0.126 at (10, 10) on
    /// open ground, chasing entity 99 toward (20, 10), with `neighbours` round it: its way in is
    /// +x and its walk's sides are ±y (left is +y).
    fn on_walk_context<R>(
        neighbours: &[crate::steering::SteeringObstacle],
        probe: impl FnOnce(&super::StepContext<'_>, &mut sim_map::Pathfinder) -> R,
    ) -> Result<R, Box<dyn std::error::Error>> {
        use super::{MotionPolicy, MovementLayer, StepContext};
        use crate::steering::ContactBody;
        use sim_types::{EntityId, PlayerId};
        let map = sim_map::GameMap::new(
            40,
            40,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0x0CE_2D2);
        let radius = SimScalar::from_num(0.375);
        let context = StepContext {
            map: &world.map,
            policy: MotionPolicy {
                layer: MovementLayer::Ground,
                radius,
                terrain: radius,
                class: sim_types::CollisionClass::GROUND,
                route_class: sim_map::TerrainClass::GROUND,
                step_class: sim_map::TerrainClass::GROUND,
                jumps: false,
                creep_reach: None,
            },
            speed: SimScalar::from_num(0.126),
            body: ContactBody {
                id: EntityId(1),
                owner: PlayerId(0),
                push_priority: 10,
                pos: v(10.0, 10.0),
                radius,
            },
            neighbours,
            hull: None,
            surround: Some(Some(EntityId(99))),
            scan_range: SimScalar::from_num(5.5),
            intent: None,
            horizon: None,
            near_margin: SimScalar::from_num(8),
        };
        Ok(probe(&context, &mut world.pathfinder))
    }

    /// A body of radius 0.375 at `pos` with tick-start velocity `velocity`, under an order (not
    /// idle) unless `idle`, so it does not yield to the unit of [`on_walk_context`] unless it is
    /// an idle, standing friend.
    fn corner_body(
        pos: SimVec2,
        velocity: SimVec2,
        idle: bool,
    ) -> crate::steering::SteeringObstacle {
        use sim_types::{EntityId, PlayerId};
        crate::steering::SteeringObstacle {
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle,
            ..crate::steering::SteeringObstacle::new(
                EntityId(2),
                pos,
                SimScalar::from_num(0.375),
                velocity,
            )
        }
    }

    /// Whether `parked_on_corner` finds `body` on the corner (10.6, 10) of the unit of
    /// [`on_walk_context`] (radius 0.375 at (10, 10)), with the unit `rounding` or not.
    fn finds_on_corner(
        body: crate::steering::SteeringObstacle,
        rounding: bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let neighbours = [body];
        on_walk_context(&neighbours, |context, _| {
            super::parked_on_corner(context, v(10.6, 10.0), rounding).is_some()
        })
    }

    /// A walking body on the corner starts no rounding, but keeps one begun (plan
    /// `2026-11-19-parked-body-aim` D-1): the standing test applies only when not `rounding`.
    #[test]
    fn a_walking_body_on_the_corner_is_kept_only_by_a_rounding_begun(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let walking = corner_body(v(10.9, 10.0), v(0.1, 0.0), false);
        assert!(!finds_on_corner(walking, false)?);
        assert!(finds_on_corner(walking, true)?);
        let standing = corner_body(v(10.9, 10.0), v(0.0, 0.0), false);
        assert!(finds_on_corner(standing, false)?);
        assert!(finds_on_corner(standing, true)?);
        Ok(())
    }

    /// An idle, standing friend yields (contact pushes it aside), so it is never rounded.
    #[test]
    fn a_yielding_body_is_never_parked() -> Result<(), Box<dyn std::error::Error>> {
        let idle = corner_body(v(10.9, 10.0), v(0.0, 0.0), true);
        assert!(!finds_on_corner(idle, false)?);
        assert!(!finds_on_corner(idle, true)?);
        Ok(())
    }

    /// A body that does not touch the corner with both radii (0.75) is never parked on it,
    /// standing or walking; a walking one just within that reach keeps a rounding begun.
    #[test]
    fn a_body_off_the_corner_is_never_parked() -> Result<(), Box<dyn std::error::Error>> {
        for velocity in [v(0.0, 0.0), v(0.1, 0.0)] {
            let off = corner_body(v(11.4, 10.0), velocity, false);
            assert!(!finds_on_corner(off, false)?);
            assert!(!finds_on_corner(off, true)?);
        }
        let within = corner_body(v(11.3, 10.0), v(0.1, 0.0), false);
        assert!(finds_on_corner(within, true)?);
        Ok(())
    }

    /// Whether the spent walk of the unit of [`on_walk_context`], having walked `walked` world
    /// units with its kept side -y (`flank_left` false), re-arms on that side; `blocker` is a
    /// friend holding its ground that far below the unit's edge, if any.
    fn reopens(walked: f64, blocker: Option<f64>) -> Result<bool, Box<dyn std::error::Error>> {
        use super::closed_side_reopens;
        use crate::entity::MovementMemory;
        use sim_types::EntityId;
        let neighbours: Vec<_> = blocker
            .map(|gap| holder(v(10.0, 10.0 - 0.75 - gap)))
            .into_iter()
            .collect();
        let memory = MovementMemory {
            flank_spent: true,
            flank_reversed: true,
            flank_left: false,
            flank_walked: SimScalar::from_num(walked),
            flank_target: Some(EntityId(99)),
            ..MovementMemory::default()
        };
        Ok(on_walk_context(&neighbours, |context, pathfinder| {
            closed_side_reopens(
                context,
                pathfinder,
                &memory,
                v(1.0, 0.0),
                v(20.0, 10.0),
                Some(EntityId(99)),
            )
        })??)
    }

    /// One tick of an active surround walk for the unit of [`on_walk_context`], whose steering
    /// step is the whole straight step (so only the walk's end test decides), with a friend
    /// holding its ground `gap` ahead of its edge on its way in and `retreat` world units of
    /// retreat on its walk. Returns the step and the memory after the tick.
    fn walk_tick(
        gap: f64,
        retreat: f64,
    ) -> Result<(SimVec2, crate::entity::MovementMemory), Box<dyn std::error::Error>> {
        use super::{surround_walk, MotionProposal};
        use crate::entity::MovementMemory;
        use sim_types::{AnimState, EntityId};
        let neighbours = [holder(v(10.0 + 0.75 + gap, 10.0))];
        let mut proposal = MotionProposal {
            position: v(10.0, 10.0),
            velocity: v(0.0, 0.0),
            heading: SimAngle::ZERO,
            anim: AnimState::Walk,
            clear_route: false,
            replacement: None,
            remove_prefix: 0,
            pop_order: false,
            retarget: None,
            switched_target: None,
            clear_target: false,
            memory: MovementMemory {
                flank_active: true,
                flank_left: true,
                flank_walked: SimScalar::from_num(0.5),
                flank_retreat: SimScalar::from_num(retreat),
                flank_target: Some(EntityId(99)),
                ..MovementMemory::default()
            },
        };
        let step = on_walk_context(&neighbours, |context, pathfinder| {
            surround_walk(
                context,
                pathfinder,
                &mut proposal,
                v(20.0, 10.0),
                v(0.126, 0.0),
                Some(EntityId(99)),
            )
        })??;
        Ok((step, proposal.memory))
    }

    /// Plan `2026-11-19-crowd-edge-steering-2` D-1.2: with no retreat, a walk in progress ends
    /// exactly when the whole straight step is free less `STANDING_DRIFT` (0.126 - 1/64 =
    /// 0.110 375), as friendly-blocking Amendment 7 has it; with a retreat, the straight way must
    /// also hold the retreat. An ended walk steps straight in and clears its retreat; a walk
    /// that goes on keeps it.
    #[test]
    fn a_walk_ends_only_on_room_beyond_its_retreat() -> Result<(), Box<dyn std::error::Error>> {
        for (gap, retreat, ends) in [
            (0.110, 0.0, false),
            (0.1104, 0.0, true),
            (0.5, 0.0, true),
            (0.1104, 0.05, false),
            (0.160, 0.05, false),
            (0.1604, 0.05, true),
            (0.5, 0.05, true),
        ] {
            let (step, memory) = walk_tick(gap, retreat)?;
            assert_eq!(!memory.flank_active, ends, "gap {gap}, retreat {retreat}");
            if ends {
                assert_eq!(step, v(0.126, 0.0), "gap {gap}: the unit steps straight in");
                assert_eq!(
                    memory.flank_retreat,
                    SimScalar::ZERO,
                    "cleared by the forward step"
                );
            } else {
                assert_eq!(
                    memory.flank_retreat,
                    SimScalar::from_num(retreat),
                    "gap {gap}"
                );
                assert!(
                    step.y > SimScalar::ZERO,
                    "it walks on its left side: {step:?}"
                );
            }
        }
        Ok(())
    }

    /// D-1.1: the retreat sums only the backward parts of the walk's steps along the way in.
    #[test]
    fn the_retreat_sums_only_backward_parts() -> Result<(), Box<dyn std::error::Error>> {
        use super::add_retreat;
        let ahead = v(1.0, 0.0);
        let mut retreat = SimScalar::ZERO;
        for step in [
            v(-0.03, 0.12),
            v(0.05, 0.11),
            v(0.0, -0.126),
            v(-0.02, -0.12),
        ] {
            retreat = add_retreat(retreat, step, ahead)?;
        }
        assert_eq!(
            retreat,
            SimScalar::from_num(0.03).saturating_add(SimScalar::from_num(0.02))
        );
        assert_eq!(
            add_retreat(SimScalar::MAX, v(-1.0, 0.0), ahead)?,
            SimScalar::MAX,
            "saturating"
        );
        Ok(())
    }

    /// D-1.1: the retreat is cleared when the walk ends ([`super::end_surround_walk`]) and by a
    /// new order ([`crate::entity::MovementMemory::restart`]).
    #[test]
    fn the_retreat_is_cleared_by_the_end_of_the_walk_and_a_new_order() {
        use crate::entity::MovementMemory;
        let walking = MovementMemory {
            flank_active: true,
            flank_walked: SimScalar::from_num(1.0),
            flank_retreat: SimScalar::from_num(0.2),
            ..MovementMemory::default()
        };
        let mut ended = walking;
        super::end_surround_walk(&mut ended);
        assert_eq!(ended.flank_retreat, SimScalar::ZERO);
        let mut restarted = walking;
        restarted.restart();
        assert_eq!(restarted.flank_retreat, SimScalar::ZERO);
    }

    /// Plan `2026-11-19-crowd-edge-steering-2` D-2: a walk spent because its sides closed
    /// re-arms when the side it kept frees a whole step; one spent by walking its circle round
    /// the target (2π × 10 world units here) does not, however open its side, since re-arming it
    /// would start the same circle again.
    #[test]
    fn a_walk_spent_by_its_circle_does_not_re_arm_on_an_open_side(
    ) -> Result<(), Box<dyn std::error::Error>> {
        assert!(reopens(1.0, None)?, "closed sides, side now open");
        assert!(!reopens(62.9, None)?, "circle walked (2π × 10 = 62.83)");
        assert!(!reopens(70.0, None)?, "beyond the circle");
        Ok(())
    }

    /// D-2.3: the kept side opens only for a whole step. A friend holding a sliver below the
    /// unit's edge keeps it closed even where the sliver is above the waiting share (prototype
    /// K3's test); room for the whole step less `STANDING_DRIFT` opens it.
    #[test]
    fn a_closed_side_opens_only_for_a_whole_step() -> Result<(), Box<dyn std::error::Error>> {
        // The waiting share is 0.126 / 8 = 0.01575; the whole step less the drift is
        // 0.126 - 1/64 = 0.110 375.
        for sliver in [0.0, 0.01, 0.03, 0.08, 0.11] {
            assert!(!reopens(1.0, Some(sliver))?, "gap {sliver}");
        }
        for room in [0.111, 0.126, 0.5] {
            assert!(reopens(1.0, Some(room))?, "gap {room}");
        }
        Ok(())
    }

    /// The shipped slow hull rate, 20.16° per tick, in binary units.
    const RATE: u16 = 3_670;

    #[test]
    fn a_step_within_the_budget_is_allowed() {
        let heading = SimAngle::from_raw(1_000);
        for offset in [0, 1, RATE - 1, RATE] {
            let left = SimAngle::from_raw(1_000 + offset);
            let right = SimAngle::from_raw(1_000_u16.wrapping_sub(offset));
            assert!(hull_allows_step(heading, left, RATE), "+{offset}");
            assert!(hull_allows_step(heading, right, RATE), "-{offset}");
        }
    }

    #[test]
    fn a_step_beyond_the_budget_is_refused() {
        let heading = SimAngle::ZERO;
        assert!(!hull_allows_step(
            heading,
            SimAngle::from_raw(RATE + 1),
            RATE
        ));
        assert!(!hull_allows_step(
            heading,
            SimAngle::from_raw(0_u16.wrapping_sub(RATE + 1)),
            RATE
        ));
        assert!(!hull_allows_step(heading, SimAngle::DEG_180, RATE));
    }

    #[test]
    fn a_half_turn_budget_allows_any_step() {
        let half = SimAngle::DEG_180.raw();
        for heading in [0_u16, 1, 16_384, 32_767, 32_768, 65_535] {
            let heading = SimAngle::from_raw(heading);
            // Both signs of `diff`: a half turn reads as -32 768, its neighbours as ±32 767.
            for offset in [32_767_u16, 32_768, 32_769] {
                let direction = SimAngle::from_raw(heading.raw().wrapping_add(offset));
                assert!(
                    hull_allows_step(heading, direction, half),
                    "{heading:?} +{offset}"
                );
            }
        }
    }

    /// A 48 × 48 map with twelve seeded 5.0.14 contour structures, and a knowledge mask that
    /// knows each structure cell with even odds (WP-K's property).
    fn partly_known_contours(
        rng: &mut rand_chacha::ChaCha8Rng,
    ) -> Result<(sim_map::GameMap, Vec<bool>), Box<dyn std::error::Error>> {
        use rand::Rng;
        use sim_map::{CellFlags, StructureFootprint};
        use sim_types::{EntityId, FootprintShape};
        const CONTOURS: [(u8, u16, u16); 5] =
            [(5, 10, 6), (3, 6, 2), (3, 6, 3), (2, 4, 2), (2, 2, 1)];
        let mut map = sim_map::GameMap::new(
            48,
            48,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut placed = 0_u32;
        for index in 0..12_u32 {
            let (size, half, chamfer) = CONTOURS[usize::try_from(rng.gen_range::<u32, _>(0..5))?];
            let footprint = StructureFootprint {
                width: size,
                height: size,
                shape: FootprintShape::Box {
                    half_width_q: half,
                    half_height_q: half,
                    chamfer_q: chamfer,
                },
            };
            let cell = (
                rng.gen_range::<u32, _>(2..40),
                rng.gen_range::<u32, _>(2..40),
            );
            if map
                .place_structure(EntityId(9_400 + index), cell, footprint)
                .is_ok()
            {
                placed += 1;
            }
        }
        assert!(placed >= 8, "only {placed} structures placed");
        let known: Vec<bool> = map
            .cells()
            .iter()
            .map(|cell| cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE) && rng.gen_bool(0.5))
            .collect();
        Ok((map, known))
    }

    /// The fresh routes of WP-K's property that the route check refuses for a known defect, by
    /// exact start and goal, in the property's order: three of B-267's.
    fn known_refused_routes() -> [(SimVec2, SimVec2); 3] {
        // B-267: fresh routes whose later legs (not D-K's) the disc predicate refuses under every
        // knowledge. They hold 35 to 49 points on this 48 × 48 map, and are pinned by their exact
        // start and goal until that bug's own fix. Plan `2026-12-16-refine-cycle-closure` (B-289)
        // made two pins legal, and they left this list: B-267's first, (44.4866, 22.4956) ->
        // (17.4828, 35.9049); and B-286's request, (41.3880, 11.5978) ->
        // (35.4715, 41.4276), whose legal-only retry fell back to the first channel's portal
        // midpoints because that channel's refinement cycled to its round bound.
        let raw = |x: i64, y: i64| SimVec2::new(SimScalar::from_raw(x), SimScalar::from_raw(y));
        [
            (
                raw(165_961_874_937, 29_908_200_349),
                raw(156_809_006_416, 155_405_996_787),
            ),
            (
                raw(177_475_525_724, 85_252_047_963),
                raw(129_770_337_317, 191_909_688_107),
            ),
            (
                raw(32_671_990_361, 121_935_450_270),
                raw(38_739_918_424, 7_393_342_959),
            ),
        ]
    }

    /// Plan `2026-12-03-movement-work-on-solver` WP-K (D-K, B-263), the property: a route the
    /// search has just returned passes the route check under the same knowledge, so no check
    /// drops a route the next search would return unchanged. A 48 × 48 map with twelve seeded
    /// 5.0.14 contour structures, each structure cell known with even odds (the knowledge a
    /// partly scouted map gives); seeded starts and goals where a centre may stand, radii 0.375
    /// to 1. Red before D-K, which asked the first leg of the true map: a leg through a structure
    /// the owner had not seen was refused, searched again and handed back.
    #[test]
    fn a_fresh_route_passes_the_route_check_under_its_own_knowledge(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{known_leg_permits, route_is_usable, MotionPolicy, MovementLayer};
        use crate::SimWorld;
        use rand::{Rng, SeedableRng};
        use sim_map::{PathRequestWithVision, Pathfinder};
        let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(0x0B_0263);
        let (map, known) = partly_known_contours(&mut rng)?;
        let mut pathfinder = Pathfinder::new(&map);
        let (mut routes, mut through_unknown) = (0_u32, 0_u32);
        let (mut first_refused, mut refused) = (Vec::new(), Vec::new());
        for _ in 0..600 {
            let (start, goal) = (
                v(
                    rng.gen_range::<f64, _>(1.0..47.0),
                    rng.gen_range::<f64, _>(1.0..47.0),
                ),
                v(
                    rng.gen_range::<f64, _>(1.0..47.0),
                    rng.gen_range::<f64, _>(1.0..47.0),
                ),
            );
            if !SimWorld::is_position_pathable(&map, start, start)
                || !SimWorld::is_position_pathable(&map, goal, goal)
            {
                continue;
            }
            let radius = SimScalar::from_num(rng.gen_range::<f64, _>(0.375..=1.0));
            let policy = MotionPolicy {
                layer: MovementLayer::Ground,
                radius,
                terrain: radius,
                class: sim_types::CollisionClass::GROUND,
                route_class: sim_map::TerrainClass::GROUND,
                step_class: sim_map::TerrainClass::GROUND,
                jumps: false,
                creep_reach: None,
            };
            let request = PathRequestWithVision {
                start,
                goal,
                radius,
                vision: None,
                block_unexplored_ramps: false,
                known_structures: Some(&known),
                class: sim_map::TerrainClass::GROUND,
            };
            let Ok(path) = pathfinder.find_path_with_vision(&map, &request) else {
                continue;
            };
            // The stored route, as `MotionProposal::adopt_route` installs it.
            let route = match path.waypoints.split_first() {
                Some((&first, rest)) if first == start => rest,
                _ => &path.waypoints[..],
            };
            let Some(&first) = route.first() else {
                continue;
            };
            routes += 1;
            if !policy.permits_segment(&map, start, first) {
                through_unknown += 1;
            }
            if !known_leg_permits(&map, &mut pathfinder, &request, policy, start, first) {
                first_refused.push((start, goal, radius));
            }
            if !route_is_usable(&map, &mut pathfinder, &request, policy, start, route) {
                refused.push((start, goal, radius));
            }
        }
        assert!(routes >= 300, "only {routes} routes searched");
        assert!(
            through_unknown >= 10,
            "only {through_unknown} first legs cross an unknown structure"
        );
        assert!(
            first_refused.is_empty(),
            "{} of {routes} fresh first legs refused by the route check, e.g. {:?}",
            first_refused.len(),
            &first_refused[..first_refused.len().min(5)]
        );
        let b265 = known_refused_routes();
        let found: Vec<_> = refused
            .iter()
            .map(|&(start, goal, _)| (start, goal))
            .collect();
        assert_eq!(
            found, b265,
            "fresh routes refused by the route check other than B-267's three: {refused:?}"
        );
        Ok(())
    }

    /// B-374 (plan `2026-12-14-partial-knowledge-navigation` Amendment 2 part 3): a later leg out
    /// of a wedge is held to the route's knowledge, not to the true map. A 24 × 24 flat map with a
    /// known 2 × 2 structure at cells (4, 10) to (5, 11) and an unknown one at (10, 10) to
    /// (11, 11). The route's first waypoint stands 0.3 east of the known structure, where a disc
    /// of radius 0.5 does not fit (wedged); its next leg runs east through the unknown structure.
    /// The true map's rule refuses that leg, and the search, to which the unknown structure is
    /// open ground, could have drawn it, so the route check accepts it. Once the structure is
    /// known the check refuses the leg, as the next search would avoid it.
    #[test]
    fn a_wedged_later_leg_is_held_to_the_routes_knowledge() -> Result<(), Box<dyn std::error::Error>>
    {
        use super::{route_is_usable, MotionPolicy, MovementLayer};
        use sim_map::{PathRequestWithVision, Pathfinder, StructureFootprint};
        use sim_types::EntityId;
        let mut map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        map.place_structure(EntityId(9_501), (4, 10), StructureFootprint::square(2, 2))?;
        map.place_structure(EntityId(9_502), (10, 10), StructureFootprint::square(2, 2))?;
        let cell = |x: u32, y: u32| usize::try_from(y * 24 + x);
        let mut known = vec![false; 24 * 24];
        for (x, y) in [(4, 10), (5, 10), (4, 11), (5, 11)] {
            known[cell(x, y)?] = true;
        }
        let radius = SimScalar::from_num(0.5);
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius,
            terrain: radius,
            class: sim_types::CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        let (wedge, beyond) = (v(6.3, 11.0), v(16.0, 11.0));
        let mut pathfinder = Pathfinder::new(&map);
        let request = |known| PathRequestWithVision {
            start: wedge,
            goal: beyond,
            radius,
            vision: None,
            block_unexplored_ramps: false,
            known_structures: Some(known),
            class: sim_map::TerrainClass::GROUND,
        };
        let partly = request(&known);
        assert!(
            !pathfinder.segment_is_passable(&map, &partly, wedge, wedge),
            "the disc fits at the wedge"
        );
        assert!(
            !policy.permits_segment(&map, wedge, beyond),
            "the true map's rule passes the leg through the unknown structure"
        );
        let route = [wedge, beyond];
        assert!(
            route_is_usable(&map, &mut pathfinder, &partly, policy, wedge, &route),
            "the route check refuses a wedged leg its search could have drawn"
        );
        let mut seen = known.clone();
        for (x, y) in [(10, 10), (11, 10), (10, 11), (11, 11)] {
            seen[cell(x, y)?] = true;
        }
        let all = request(&seen);
        assert!(
            !route_is_usable(&map, &mut pathfinder, &all, policy, wedge, &route),
            "the route check passes a wedged leg through a known structure"
        );
        Ok(())
    }

    /// A flat 32 × 32 world with an armed ground attacker of player 0 touching a player 1 unit
    /// it is swinging at (its current target, in its backswing, so in band of a live target:
    /// `engaged`), its order replaced this tick by `order` (`fresh_command_ids` holds it);
    /// returns whether the tick's steering snapshot marks the attacker `anchored`. Plan
    /// `2026-11-28-unified-crowd-horizon` §14.3, `D-H7i`.
    fn anchored_after_a_fresh(
        order: impl FnOnce(sim_types::EntityId) -> sim_types::UnitOrder,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        use crate::entity::WeaponPhase;
        use sim_types::{MoverType, PlayerId};
        let map = sim_map::GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0x0D71);
        assert!(world
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_horizon());
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None).is_some()
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("an armed ground archetype")?;
        let radius = world.catalog.get(kind)?.collision_radius;
        let at = |x: SimScalar| SimVec2::new(x, SimScalar::from_num(16.0));
        let west = SimScalar::from_num(15.0);
        let attacker = world.spawn_unit(kind, PlayerId(0), at(west))?;
        let target = world.spawn_unit(kind, PlayerId(1), at(west + radius + radius))?;
        let order = order(target);
        let actor = world
            .entities
            .get_mut(&attacker)
            .ok_or("the attacker lives")?;
        actor.current_target = Some(target);
        actor.weapon_phase = WeaponPhase::Backswing {
            target_id: target,
            remaining_ticks: 4,
        };
        actor.order_queue.clear();
        actor.order_queue.push_back(order);
        world.movement.fresh_command_ids = vec![attacker];
        world.prepare_movement_snapshot_for_tests();
        let class = world.motion_entry(attacker)?.policy.class.index();
        let obstacle = world.movement.obstacles[class]
            .iter()
            .find(|o| o.id == attacker)
            .ok_or("the attacker is an obstacle")?;
        Ok(obstacle.anchored)
    }

    /// `D-H7i` (§14.10 test 5.1, the snapshot's half): a friend in its backswing that is given a
    /// `Move` this tick walks this tick, as a move order cancels the backswing in `StarCraft`
    /// II, so the snapshot no longer reads it as a fighter holding ground. Before `D-H7i` it
    /// stayed anchored through the weapon phase, and walkers beside it met it as a wall.
    #[test]
    fn a_fresh_move_order_releases_the_anchor_of_a_firing_friend(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let anchored = anchored_after_a_fresh(|_| sim_types::UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(4.0), SimScalar::from_num(16.0)),
        })?;
        assert!(!anchored);
        Ok(())
    }

    /// `D-H7i` (§14.10 test 5.2): a fresh attack order keeps the anchor, so allies still nudge
    /// an attacking unit only within its band.
    #[test]
    fn a_fresh_attack_order_keeps_the_anchor() -> Result<(), Box<dyn std::error::Error>> {
        let anchored = anchored_after_a_fresh(|target| sim_types::UnitOrder::AttackTarget {
            target,
            origin: sim_types::AttackOrigin::Explicit,
        })?;
        assert!(anchored);
        Ok(())
    }

    /// `D-H7i` (§14.10 test 5.3): a fresh Hold Position anchors through `cannot_be_pushed`;
    /// Hold Position never moves.
    #[test]
    fn hold_position_anchors_through_a_fresh_command() -> Result<(), Box<dyn std::error::Error>> {
        let anchored = anchored_after_a_fresh(|_| sim_types::UnitOrder::HoldPosition)?;
        assert!(anchored);
        Ok(())
    }

    /// A flat 32 × 32 world with a standing ground attacker of player 0 whose queue is an
    /// acquired attack on a player 1 unit 3 world units east, in front of an attack-move east,
    /// naming that unit as its `current_target`, as acquisition leaves an attack-mover it
    /// engaged; returns the world, the attacker and the target.
    fn attack_mover_engaged() -> Result<
        (crate::SimWorld, sim_types::EntityId, sim_types::EntityId),
        Box<dyn std::error::Error>,
    > {
        use sim_types::{MoverType, PlayerId};
        let map = sim_map::GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0xB295);
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None).is_some()
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("an armed ground archetype")?;
        let at = |x: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(16.0));
        let attacker = world.spawn_unit(kind, PlayerId(0), at(10.0))?;
        let target = world.spawn_unit(kind, PlayerId(1), at(13.0))?;
        let actor = world.entities.get_mut(&attacker).ok_or("the attacker")?;
        actor.order_queue.clear();
        actor
            .order_queue
            .push_back(sim_types::UnitOrder::AttackTarget {
                target,
                origin: sim_types::AttackOrigin::Acquired,
            });
        actor
            .order_queue
            .push_back(sim_types::UnitOrder::AttackMove { target: at(30.0) });
        actor.current_target = Some(target);
        actor.velocity = SimVec2::ZERO;
        Ok((world, attacker, target))
    }

    /// B-295: `end_attack` pops the attack and, on commit, the `current_target` it named, so
    /// the attack-move beneath resumes naming no target.
    #[test]
    fn end_attack_clears_the_ended_target() -> Result<(), Box<dyn std::error::Error>> {
        let (world, attacker, _) = attack_mover_engaged()?;
        let policy = world.motion_entry(attacker)?.policy;
        let mut actor = world.entities[&attacker].clone();
        let mut proposal = super::MotionProposal::new(&actor, policy);
        proposal.end_attack();
        proposal.commit(&mut actor, 0);
        assert!(matches!(
            actor.order_queue.front(),
            Some(sim_types::UnitOrder::AttackMove { .. })
        ));
        assert_eq!(actor.order_queue.len(), 1);
        assert_eq!(actor.current_target, None);
        Ok(())
    }

    /// Guard for B-295's fix: a move order that ends on arrival keeps the `current_target` a
    /// weapon that fires outside an attack order tracks while the unit walks; only an ended
    /// attack order takes its target with it.
    #[test]
    fn finishing_a_move_keeps_a_tracked_target() -> Result<(), Box<dyn std::error::Error>> {
        let (world, attacker, target) = attack_mover_engaged()?;
        let policy = world.motion_entry(attacker)?.policy;
        let mut actor = world.entities[&attacker].clone();
        actor.order_queue.clear();
        actor.order_queue.push_back(sim_types::UnitOrder::Move {
            target: actor.position,
        });
        let mut proposal = super::MotionProposal::new(&actor, policy);
        proposal.finish(actor.position);
        proposal.commit(&mut actor, 0);
        assert!(actor.order_queue.is_empty());
        assert_eq!(actor.current_target, Some(target));
        Ok(())
    }

    /// B-295, the unavailable case: an attack-mover standing with its attack on a concealed,
    /// undetected live enemy ended counts as anchored in combat only while it still names that
    /// enemy, which the defect left it doing; once the ended attack takes its target with it,
    /// the unit is not anchored.
    #[test]
    fn an_ended_attack_on_a_concealed_target_does_not_anchor(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (mut world, attacker, target) = attack_mover_engaged()?;
        world.entities.get_mut(&target).ok_or("target")?.is_cloaked = true;
        assert!(!world.is_entity_available_for_combat(sim_types::PlayerId(0), target));
        let policy = world.motion_entry(attacker)?.policy;
        let mut actor = world.entities[&attacker].clone();
        let mut proposal = super::MotionProposal::new(&actor, policy);
        proposal.end_attack();
        proposal.commit(&mut actor, 0);
        actor.velocity = SimVec2::ZERO;
        let mut stale = actor.clone();
        stale.current_target = Some(target);
        assert!(
            world.is_anchored_in_combat(&stale),
            "the stale name B-295 left anchors the unit"
        );
        assert!(!world.is_anchored_in_combat(&actor));
        Ok(())
    }

    /// B-295 under the `Solver` pipeline (plan `2026-11-28-unified-crowd-horizon` §25.6 test 7):
    /// [`crate::SimWorld::engaged`] reads `in_range_of_live_target`, which checks neither the
    /// order nor the velocity, so an attack-mover **walking** inside its weapon's band of the
    /// concealed enemy whose attack ended counts as engaged while it still names that enemy;
    /// once the ended attack takes its target with it, the walker is not engaged.
    #[test]
    fn an_ended_attack_on_a_concealed_target_does_not_engage_a_walker_under_the_solver(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (mut world, attacker, target) = attack_mover_engaged()?;
        let rules = world.catalog.movement_rules();
        world
            .catalog
            .set_movement_rules(rules.with_contact(crate::catalog::ContactRules {
                pipeline: crate::catalog::MovementPipeline::Solver,
                ..rules.contact()
            })?);
        world.entities.get_mut(&target).ok_or("target")?.is_cloaked = true;
        assert!(!world.is_entity_available_for_combat(sim_types::PlayerId(0), target));
        let entry = world.motion_entry(attacker)?;
        let mut actor = world.entities[&attacker].clone();
        // The walker stands midway through its weapon's band of the enemy, on the enemy's row.
        let enemy = &world.entities[&target];
        let band = world
            .pursuit_band(
                entry,
                &actor,
                enemy,
                target,
                sim_types::AttackOrigin::Explicit,
            )?
            .ok_or("a band against the enemy")?;
        let midway = i64::try_from(i128::midpoint(band.min, band.max))?;
        actor.position = SimVec2::new(
            enemy.position.x - SimScalar::from_raw(midway),
            enemy.position.y,
        );
        let mut proposal = super::MotionProposal::new(&actor, entry.policy);
        proposal.end_attack();
        proposal.commit(&mut actor, 0);
        actor.velocity = SimVec2::new(SimScalar::from_num(0.1), SimScalar::ZERO);
        let mut stale = actor.clone();
        stale.current_target = Some(target);
        assert!(
            world.engaged(entry, &stale),
            "the stale name B-295 left engages the walker"
        );
        assert!(!world.engaged(entry, &actor));
        Ok(())
    }

    /// Horizon plan Amendment 36 (D-H18): `pursuit_band` chooses the attacker's weapon against
    /// the target's combat plane, so an attacker armed only against the air has no band against
    /// a ground target (its attack would end) and its air weapon's band once a status lifts the
    /// target into the air plane (control-spells P-11).
    #[test]
    fn the_pursuit_band_reads_a_lifted_targets_combat_plane(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::{air_only_and_ground_kinds, lift_into_air};
        use sim_map::{CliffLevel, GameMap, MapCell};
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 0xD_4818);
        let (air_only, ground) = air_only_and_ground_kinds(&world);
        let target = world.spawn_unit(ground, sim_types::PlayerId(1), SimVec2::from_i32(24, 24))?;
        let attacker =
            world.spawn_unit(air_only, sim_types::PlayerId(0), SimVec2::from_i32(18, 24))?;
        world.prepare_movement_snapshot_for_tests();
        let band = |world: &crate::SimWorld| {
            let entry = world.motion_entry(attacker)?;
            world.pursuit_band(
                entry,
                &world.entities[&attacker],
                &world.entities[&target],
                target,
                sim_types::AttackOrigin::Explicit,
            )
        };
        assert!(
            band(&world)?.is_none(),
            "premise: no weapon against the ground"
        );
        lift_into_air(&mut world, target);
        let lifted = band(&world)?.ok_or("a band against the lifted target")?;
        let arch = world.catalog.get(air_only)?;
        let reach = arch.air_weapon.as_ref().ok_or("an air weapon")?.max_range;
        assert!(
            lifted.max >= i128::from(reach.raw()),
            "the band is the air weapon's reach plus both radii"
        );
        Ok(())
    }

    /// What becomes of an explicit attack, issued at `start`, by a melee ground attacker of player
    /// 1 on a held unit of player 0 walled in by a closed ring of cliff cells (the cells
    /// (11..=15)² but the open (12..=14)², plan `2026-12-11-unreachable-attack-target` §3.1):
    /// the first reachable point a `Retargeted` outcome reported, whether the order ended with
    /// `PursuitAbandoned`, and the attacker's position when it ended. The attacker is the melee
    /// ground archetype of lowest id that may strike the walled unit, its own kind (charter
    /// §3.3).
    fn walled_attack_from(
        start: SimVec2,
    ) -> Result<(Option<SimVec2>, bool, SimVec2), Box<dyn std::error::Error>> {
        use crate::movement::tuning::{REPATH_COOLDOWN_TICKS, STALL_ABANDON_TICKS};
        use crate::movement::RouteOutcomeKind;
        use sim_types::{AttackOrigin, MoverType, PlayerId, UnitOrder};
        let mut map = sim_map::GameMap::new(
            48,
            48,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )?;
        for y in 11..=15 {
            for x in 11..=15 {
                if !((12..=14).contains(&x) && (12..=14).contains(&y)) {
                    map.cell_mut(x, y)?.flags = sim_map::CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        let mut world = crate::test_support::world(map, 0xB360);
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, sim_types::ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| w.melee && w.target_flags.intersects(a.attributes))
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("a melee ground archetype")?;
        let walled = world.spawn_unit(kind, PlayerId(0), v(13.5, 13.5))?;
        let attacker = world.spawn_unit(kind, PlayerId(1), start)?;
        for unit in world.entities.values_mut() {
            unit.hp = SimScalar::from_num(100_000);
            unit.max_hp = unit.hp;
        }
        let command = |player, entity, order| sim_types::PlayerCommand {
            player_id: player,
            entities: vec![entity],
            order,
            queue: false,
        };
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(1),
            commands: vec![command(PlayerId(0), walled, UnitOrder::HoldPosition)],
            state_checksum: None,
        });
        let order = UnitOrder::AttackTarget {
            target: walled,
            origin: AttackOrigin::Explicit,
        };
        let budget = u32::from(STALL_ABANDON_TICKS + REPATH_COOLDOWN_TICKS);
        let mut reachable = None;
        let mut abandoned = false;
        for tick in 2..budget {
            let commands = if tick == 2 {
                vec![command(PlayerId(1), attacker, order.clone())]
            } else {
                Vec::new()
            };
            world.step(&sim_types::TickBundle {
                tick: sim_types::Tick(tick),
                commands,
                state_checksum: None,
            });
            assert!(world.diagnostics().is_empty(), "{:?}", world.diagnostics());
            for outcome in world
                .route_outcomes()
                .iter()
                .filter(|o| o.entity == attacker)
            {
                match outcome.kind {
                    RouteOutcomeKind::Retargeted {
                        reachable: point, ..
                    } => {
                        reachable.get_or_insert(point);
                    }
                    RouteOutcomeKind::PursuitAbandoned { .. } => abandoned = true,
                    _ => {}
                }
            }
            let unit = &world.entities[&attacker];
            if !unit.order_queue.contains(&order) {
                return Ok((reachable, abandoned, unit.position));
            }
        }
        Err("the explicit attack ends within the stall budget".into())
    }

    /// The cell of `point`, in whole cells (the floor of each world coordinate).
    fn cell_of(point: SimVec2) -> (i64, i64) {
        let one = SimScalar::ONE.raw();
        (point.x.raw().div_euclid(one), point.y.raw().div_euclid(one))
    }

    /// B-360, D-2 as restated by Amendment 1 (plan `2026-12-11-unreachable-attack-target`): an
    /// explicit chase has arrived at the nearest reachable point when its route search answers
    /// from inside that point's cell. Issued inside the cell (13, 10) south of the ring, the order
    /// ends at once with `PursuitAbandoned`, reports no walk, and leaves the attacker in that
    /// cell; issued one cell further south, the attacker walks (`Retargeted` to the cell's
    /// centre (13.5, 10.5)) and its order ends once it stands inside that cell.
    #[test]
    fn an_explicit_chase_arrives_inside_the_reachable_cell(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (walked, abandoned, end) = walled_attack_from(v(13.5, 10.4))?;
        assert_eq!(
            walked, None,
            "no walk is reported inside the reachable cell"
        );
        assert!(abandoned, "the order ends with PursuitAbandoned");
        assert_eq!(cell_of(end), (13, 10));
        let (walked, abandoned, end) = walled_attack_from(v(13.5, 9.4))?;
        assert_eq!(walked, Some(v(13.5, 10.5)), "the walk to the cell's centre");
        assert!(abandoned, "the order ends with PursuitAbandoned");
        assert_eq!(
            cell_of(end),
            (13, 10),
            "the order ends inside the reachable cell"
        );
        Ok(())
    }

    /// Steps `world` once at `tick` with player 0's non-queued `order` to `unit`, if any.
    fn step_ordering(
        world: &mut crate::SimWorld,
        tick: u32,
        unit: sim_types::EntityId,
        order: Option<sim_types::UnitOrder>,
    ) {
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(tick),
            commands: order
                .into_iter()
                .map(|order| sim_types::PlayerCommand {
                    player_id: sim_types::PlayerId(0),
                    entities: vec![unit],
                    order,
                    queue: false,
                })
                .collect(),
            state_checksum: None,
        });
    }

    /// A flat 48 × 32 world of the shipped catalog under the `Solver` pipeline.
    fn flat_solver_world() -> Result<crate::SimWorld, Box<dyn std::error::Error>> {
        let map = sim_map::GameMap::new(
            48,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0xB303);
        let rules = world.catalog.movement_rules();
        world
            .catalog
            .set_movement_rules(rules.with_contact(crate::catalog::ContactRules {
                pipeline: crate::catalog::MovementPipeline::Solver,
                ..rules.contact()
            })?);
        Ok(world)
    }

    /// §27.6 test 3's scene under the `Solver` pipeline on a flat 48 × 32 world: the ranged,
    /// armed ground archetype of lowest id (chosen by capability, charter §3.3) of player 0
    /// stands midway through its weapon's band of a holding enemy of its kind, attacks it through
    /// a player's command until its weapon has fired, then takes a non-queued `Move` back a
    /// quarter of the band and walks it for two ticks (past `D-H7i`'s first tick). Both units
    /// have life enough not to die. Returns the world, the walker and the enemy.
    fn moving_back_in_band_under_the_solver() -> Result<
        (crate::SimWorld, sim_types::EntityId, sim_types::EntityId),
        Box<dyn std::error::Error>,
    > {
        use crate::entity::WeaponPhase;
        use sim_types::{AttackOrigin, MoverType, PlayerId, UnitOrder};
        let mut world = flat_solver_world()?;
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| !w.melee && w.target_flags.intersects(a.attributes))
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("a ranged, armed ground archetype")?;
        let row = SimScalar::from_num(16.0);
        let enemy = world.spawn_unit(
            kind,
            PlayerId(1),
            SimVec2::new(SimScalar::from_num(30.0), row),
        )?;
        let walker = world.spawn_unit(
            kind,
            PlayerId(0),
            SimVec2::new(SimScalar::from_num(10.0), row),
        )?;
        let entry = world.motion_entry(walker)?;
        let band = world
            .pursuit_band(
                entry,
                &world.entities[&walker],
                &world.entities[&enemy],
                enemy,
                AttackOrigin::Explicit,
            )?
            .ok_or("a band against the enemy")?;
        let midway = i64::try_from(i128::midpoint(band.min, band.max))?;
        let quarter = i64::try_from((band.max - band.min) / 4)?;
        let enemy_x = world.entities[&enemy].position.x;
        for (id, unit) in &mut world.entities {
            unit.hp = SimScalar::from_num(100_000);
            unit.max_hp = unit.hp;
            if *id == walker {
                unit.position = SimVec2::new(enemy_x - SimScalar::from_raw(midway), row);
            }
        }
        world.step(&sim_types::TickBundle {
            tick: sim_types::Tick(0),
            commands: vec![
                sim_types::PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![walker],
                    order: UnitOrder::AttackTarget {
                        target: enemy,
                        origin: AttackOrigin::Explicit,
                    },
                    queue: false,
                },
                sim_types::PlayerCommand {
                    player_id: PlayerId(1),
                    entities: vec![enemy],
                    order: UnitOrder::HoldPosition,
                    queue: false,
                },
            ],
            state_checksum: None,
        });
        let mut tick = 1;
        while !matches!(world.entities[&walker].weapon_phase, WeaponPhase::Cooldown) {
            assert!(tick < 200, "the walker's weapon fires");
            step_ordering(&mut world, tick, walker, None);
            tick += 1;
        }
        let back = SimVec2::new(enemy_x - SimScalar::from_raw(midway + quarter), row);
        step_ordering(
            &mut world,
            tick,
            walker,
            Some(UnitOrder::Move { target: back }),
        );
        step_ordering(&mut world, tick + 1, walker, None);
        let unit = &world.entities[&walker];
        assert!(
            matches!(unit.order_queue.front(), Some(UnitOrder::Move { .. })),
            "premise: the walker still walks back"
        );
        let distance = i128::from((enemy_x - unit.position.x).raw());
        assert!(
            band.min <= distance && distance <= band.max,
            "premise: the walker is inside its band ({} not in {}..={})",
            distance,
            band.min,
            band.max
        );
        Ok((world, walker, enemy))
    }

    /// B-303 under the `Solver` pipeline (plan `2026-11-28-unified-crowd-horizon` §27.6 test 4):
    /// on the second tick of a move back inside its weapon's band of the enemy whose attack the
    /// move replaced, the walker is not engaged and the tick-start snapshot does not anchor it,
    /// since the replaced attack took its `current_target` with it (`D-B303`). With the name set
    /// by hand, as B-303 left it, the same walker counts as engaged and is anchored.
    #[test]
    fn a_unit_moving_back_in_band_is_not_engaged_under_the_solver(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (mut world, walker, enemy) = moving_back_in_band_under_the_solver()?;
        let entry = world.motion_entry(walker)?;
        let anchored = |world: &mut crate::SimWorld| -> Result<bool, Box<dyn std::error::Error>> {
            world.movement.fresh_command_ids.clear();
            world.prepare_movement_snapshot_for_tests();
            let class = entry.policy.class.index();
            Ok(world.movement.obstacles[class]
                .iter()
                .find(|o| o.id == walker)
                .ok_or("the walker is an obstacle")?
                .anchored)
        };
        let actor = world.entities[&walker].clone();
        assert_eq!(actor.current_target, None, "the move names no target");
        assert!(!world.engaged(entry, &actor));
        assert!(!anchored(&mut world)?);
        world
            .entities
            .get_mut(&walker)
            .ok_or("walker")?
            .current_target = Some(enemy);
        let stale = world.entities[&walker].clone();
        assert!(
            world.engaged(entry, &stale),
            "the stale name B-303 left engages the walker"
        );
        assert!(anchored(&mut world)?, "and the snapshot anchors it");
        Ok(())
    }

    /// The upgrades of `world`'s catalog that change a weapon range of the archetype `slug`
    /// (an archetype-wide `weapon_range_delta`, or a `ModifyWeapon` range or scan delta).
    fn range_upgrades_of(world: &crate::SimWorld, slug: &str) -> Vec<String> {
        use sim_types::UpgradeEffect;
        world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| match effect {
                    UpgradeEffect::ModifyUnitStat {
                        target_slug,
                        weapon_range_delta,
                        ..
                    } => target_slug == slug && *weapon_range_delta != SimScalar::ZERO,
                    UpgradeEffect::ModifyWeapon { target_slug, .. } => target_slug == slug,
                    _ => false,
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect()
    }

    /// Plan `2026-12-10-weapon-and-ability-range-upgrades` P-9 (D-3): for every shipped mobile
    /// archetype, in each of its stances, against a ground and an air target, in every research
    /// state of its range upgrades, acquisition (`entity_weapon_range`), the weapon step
    /// (`resolved_weapon`) and the movement phase's weapon band (`pursuit_band`, less both
    /// radii) read the same range.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "test: one table over archetypes, stances, research states and planes"
    )]
    fn p9_acquisition_the_weapon_step_and_the_band_read_one_range(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::UnitArchetype;
        use crate::weapon_timing::AttackRate;
        use sim_map::{CliffLevel, GameMap, MapCell};
        use sim_types::{MoverType, PlayerId, ShapeKind};
        let fresh = || -> Result<crate::SimWorld, Box<dyn std::error::Error>> {
            let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
            Ok(crate::test_support::world(map, 0x0050_0009))
        };
        let probe = fresh()?;
        let mobile = |plane: MoverType| {
            probe
                .catalog
                .archetypes()
                .find(|arch| {
                    !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                        && arch.default_locomotion.mover_type == plane
                        && arch.default_locomotion.max_speed > SimScalar::ZERO
                })
                .map(|arch| arch.unit_type_id)
                .ok_or("a mobile target of each plane")
        };
        let targets = [mobile(MoverType::Ground)?, mobile(MoverType::Air)?];
        let attackers: Vec<UnitArchetype> = probe
            .catalog
            .archetypes()
            .filter(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
            .cloned()
            .collect();
        let mut compared = 0_usize;
        for arch in &attackers {
            let upgrades = range_upgrades_of(&probe, &arch.slug);
            let stances =
                std::iter::once(None).chain(arch.modes.iter().map(|mode| Some(mode.clone())));
            for stance in stances {
                for researched in 0..(1_u32 << upgrades.len()) {
                    let mut world = fresh()?;
                    for (bit, slug) in upgrades.iter().enumerate() {
                        if researched & (1 << bit) != 0 {
                            world.research_upgrade(PlayerId(0), slug)?;
                        }
                    }
                    let Ok(attacker) =
                        world.spawn_unit(arch.unit_type_id, PlayerId(0), SimVec2::from_i32(20, 32))
                    else {
                        continue;
                    };
                    if let Some(mode) = &stance {
                        let entity = world.entities.get_mut(&attacker).ok_or("spawned")?;
                        entity.active_mode = Some(mode.mode_name.clone());
                        entity.siege_weapon =
                            mode.ground_weapon_override.clone().flatten().map(Box::new);
                        entity.is_sieged = entity.siege_weapon.is_some();
                    }
                    let mut spawned = Vec::new();
                    for (row, kind) in (0..).zip(targets) {
                        let at = SimVec2::from_i32(26, 28 + 8 * row);
                        spawned.push(world.spawn_unit(kind, PlayerId(1), at)?);
                    }
                    world.prepare_movement_snapshot_for_tests();
                    let entry = world.motion_entry(attacker)?;
                    for target in spawned {
                        let actor = &world.entities[&attacker];
                        let enemy = &world.entities[&target];
                        let enemy_arch = world.catalog.get(enemy.unit_type_id)?;
                        let plane = enemy.combat_plane(enemy_arch);
                        let Some(weapon) = arch.weapon_in_stance(plane, actor.stance_weapons(arch))
                        else {
                            continue;
                        };
                        let acquisition = world.entity_weapon_range(actor, weapon, &arch.slug);
                        let step = crate::SimWorld::resolved_weapon(
                            world.weapon_research(),
                            actor,
                            arch,
                            plane,
                            AttackRate::ONE,
                        )
                        .ok_or("the step resolves the weapon acquisition reads")?
                        .max_range;
                        let band = world
                            .pursuit_band(
                                entry,
                                actor,
                                enemy,
                                target,
                                sim_types::AttackOrigin::Explicit,
                            )?
                            .ok_or("a band against a target the weapon reaches")?;
                        let target_policy = super::MotionPolicy::resolve(
                            &world.catalog,
                            &world.map,
                            world.stance_research(),
                            enemy,
                        )?;
                        let radii = i128::from(entry.policy.radius.raw())
                            + i128::from(target_policy.radius.raw());
                        let context = (
                            &arch.slug,
                            stance.as_ref().map(|m| &m.mode_name),
                            researched,
                        );
                        assert_eq!(acquisition, step, "{context:?}");
                        // The scan column (Amendment 1, A1.2): the scan acquisition reads is the
                        // one rule's, never below the stance's own.
                        let (_, scan) = world.acquisition_reach(actor, arch, weapon);
                        assert_eq!(scan, world.effective_scan_range(actor, arch, weapon));
                        assert!(scan >= actor.scan_range(arch), "{context:?}");
                        assert_eq!(
                            band.max - radii,
                            i128::from(acquisition.raw()),
                            "{context:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert!(
            compared > attackers.len(),
            "every armed archetype is compared"
        );
        Ok(())
    }

    /// §56.9 test 20 (rule `D-H26` clause 2, plan `2026-11-28-unified-crowd-horizon` §56.5):
    /// `closing_on_goal` is true on a fall of the remaining route of at least the give-up's own
    /// rate, `STALL_PROGRESS` per `STALL_ABANDON_TICKS` (the least raw fall per tick that meets it),
    /// false one raw unit below and false on a rise. Across a waypoint handoff both ends are
    /// measured on the current route: a unit that has just reached the corner of its route, having
    /// stepped east, while its route now runs north, has barely closed on what remains of it.
    #[test]
    fn closing_on_goal_reads_the_give_ups_own_rate() -> Result<(), Box<dyn std::error::Error>> {
        use super::closing_on_goal;
        use crate::movement::tuning::{STALL_ABANDON_TICKS, STALL_PROGRESS};
        use sim_types::{MoverType, PlayerId};
        let map = sim_map::GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 0xD_4826);
        let kind = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|a| a.unit_type_id)
            .min()
            .ok_or("a mobile ground archetype")?;
        let id = world.spawn_unit(kind, PlayerId(0), v(10.0, 17.0))?;
        let mut actor = world.entities.get(&id).ok_or("the unit lives")?.clone();
        let ticks = i64::from(STALL_ABANDON_TICKS);
        let rate = (STALL_PROGRESS.raw() + ticks - 1) / ticks;
        assert!(rate * ticks >= STALL_PROGRESS.raw() && (rate - 1) * ticks < STALL_PROGRESS.raw());
        // The route after the handoff at the corner (10, 16): one leg north to the goal.
        let goal = v(10.0, 26.0);
        let route = [goal];
        let mut closing = |position: SimVec2, step: (i64, i64)| {
            actor.position = position;
            actor.velocity = SimVec2::new(SimScalar::from_raw(step.0), SimScalar::from_raw(step.1));
            closing_on_goal(&actor, &route, goal)
        };
        assert!(closing(v(10.0, 17.0), (0, rate))?, "a fall of the rate");
        assert!(
            !closing(v(10.0, 17.0), (0, rate - 1))?,
            "one raw unit below the rate"
        );
        assert!(!closing(v(10.0, 17.0), (0, -rate))?, "a rise");
        assert!(!closing(v(10.0, 17.0), (0, 0))?, "no change");
        // At the corner, having stepped east by eight times the rate: on the dropped leg the
        // remaining route fell by the whole step, on the current route by far less than the rate.
        assert!(
            !closing(v(10.0, 16.0), (8 * rate, 0))?,
            "measured on the current route on both sides"
        );
        Ok(())
    }

    /// §56.9 test 21 (rule `D-H26` clause 1, plan `2026-11-28-unified-crowd-horizon` §56.5,
    /// Q0204 (b)): the same neighbours, one walker of [`on_walk_context`] heading +x. A friend
    /// under an order (not anchored, not yielding) stands one step ahead. Under `Horizon` the
    /// attack-move walk is queued with its own step zero, and not with an own step above
    /// `STANDING_DRIFT`, nor as a plain move; under `Solver` (an intent, no `Horizon`) it is
    /// never queued; under `Legacy` it is queued exactly when D-4's `friend_holds_ahead` is
    /// (with this walking friend and with an anchored one in its place).
    #[test]
    fn clause_1_queues_a_waiting_horizon_attack_mover_only(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{friend_holds_ahead, walk_queued};
        use crate::movement::tuning::STANDING_DRIFT;
        let next = v(20.0, 10.0);
        let ahead = v(1.0, 0.0);
        let drift = SimVec2::new(STANDING_DRIFT + SimScalar::from_raw(1), SimScalar::ZERO);
        let walking = [corner_body(v(10.8, 10.0), v(0.0, 0.0), false)];
        let anchored = [holder(v(10.8, 10.0))];
        let walking_cases = on_walk_context(&walking, |context, _| {
            let queued = |horizon, intent_free, attack_moving, own| {
                walk_queued(
                    context,
                    horizon,
                    intent_free,
                    attack_moving,
                    false,
                    own,
                    next,
                )
            };
            Ok::<_, super::MovementMathError>([
                queued(true, false, true, SimVec2::ZERO)?,
                queued(true, false, true, drift)?,
                queued(true, false, false, SimVec2::ZERO)?,
                queued(false, false, true, SimVec2::ZERO)?,
                queued(false, true, true, SimVec2::ZERO)?,
                friend_holds_ahead(context, ahead)?,
            ])
        })??;
        assert_eq!(
            walking_cases,
            [true, false, false, false, false, false],
            "[Horizon waiting, Horizon stepping, Horizon plain move, Solver, Legacy, D-4]"
        );
        let anchored_cases = on_walk_context(&anchored, |context, _| {
            Ok::<_, super::MovementMathError>([
                walk_queued(context, false, true, true, false, SimVec2::ZERO, next)?,
                friend_holds_ahead(context, ahead)?,
            ])
        })??;
        assert_eq!(
            anchored_cases,
            [true, true],
            "[Legacy, D-4] behind an anchored friend"
        );
        Ok(())
    }
}
