//! The clean-room pipeline's tick: its workspace and the two hooks the world's movement and
//! contact phases call (plan
//! `2026-12-20-cleanroom-movement` WP-C5, Amendment 9 A9-6, Amendment 10).
//!
//! # Responsibility
//! [`step`] (the movement phase) runs, in this order:
//! 1. route-group upkeep (the groups formed at admission, `movement::groups`);
//! 2. the workspace's lazy build: the ground [`RouteLayer`] (each player's belief on the map's
//!    terrain and resource nodes, labels and portal graphs per radius class) and the true walls'
//!    wall distance (terrain, nodes and every ground-blocking structure), rebuilt when the map's
//!    cells change; and, the first tick a cliff walker or jumper lives, the route layer of its
//!    route terrain class (`WallMask::terrain_for`) and the true walls of its step class
//!    (A18-4);
//! 3. the beliefs: every player's known structures from `known_blocked_cells`, in (player,
//!    structure id) order, and the Hold Position bodies, so a reveal is applied before any unit
//!    thinks (plan §4.2 hard part 3); then the route layer's budgeted work ([`RouteLayer::tick`]);
//! 4. a unit standing where no ground unit may is set on the nearest ground it fits on
//!    ([`relocate_misplaced`]), so no later step meets one; the trap back-offs count down, front
//!    switches the unit's stance refuses are dropped ([`SimWorld::drops_front_switch`]), the
//!    previous-tick snapshot is rebuilt, every cliff jump
//!    advances in entity order (`SimWorld::advance_cliff_jumps`, plan Amendment 18, A18-5), and
//!    travel orders get their group spots ([`super::orders::assign_travel`]);
//! 5. per unit in id order, bodies first and then ghosts (units that pass through units, A19-4):
//!    the movement phase's shared checks (`SimWorld::shared_motion`: action lock, anchored
//!    casts, wind-up, task legs, last-seen walks, cast approaches and starts; WP-C7b, A19-2),
//!    then intent ([`super::orders::intent_of`]), route, steer ([`super::steer::steer`]); the
//!    desired velocity passes the body's limits ([`super::locomotion::commit_velocity`]: B-92's
//!    lateral bound, acceleration and deceleration, the `turn_before_move` gate; WP-C6), the
//!    hull turns towards the step at its rate;
//!    then the idle friends in the movers' way step aside and those that did walk back
//!    ([`super::give_way`]);
//! 6. the casts prepared in step 5 run in ascending id with their success edits
//!    (`SimWorld::attempt_prepared_cast`, A19-5); then every velocity is integrated and the
//!    unit becomes a [`ContactBody`].
//!
//! Route outcomes are pushed as follows (A19-9): `Retargeted` on an order's first
//! snapped query or an explicit attack's way to an unreachable target, `NoProgress` when a unit stays embedded
//! (B-419) or its `Move` brings it no nearer for ten seconds ([`super::patience`]).
//!
//! [`resolve_contact`] (the contact phase) runs layers 4 and 5 ([`super::contact::resolve`]) on
//! those bodies, once per movement layer (the ground partition with each body's step-class walls,
//! then the air partition in the map rectangle; A18-2), settles the ghosts on the exact terrain,
//! holds creep-bound bodies to creep (A19-7), writes the positions back, sets each velocity to
//! the achieved displacement and counts the stall counters.
//!
//! # Air and cliff-crossing bodies (plan Amendment 18)
//! An air body takes no route (straight at its goal clamped into the map shrunk by its radius),
//! steers on open terrain and round no neighbour (owner answer Q0267: a moving flyer has no
//! contact rules; idle friendly flyers spread out in the contact layer), seeks no melee
//! engagement field, and its travel spot takes no wall
//! test; a strafing pursuer flies the shared strafe pass and never anchors. A cliff walker routes
//! and steps in its step class; a jumper routes in its step class, steps as ground, and a
//! travelling or pursuing jumper asks `SimWorld::try_begin_cliff_jump_toward` with its route's
//! look-ahead point after the decisions; one that leaves the ground is no contact body until it
//! lands. The class of every rule is read from `MotionPolicy`, never from a unit identity.
//!
//! # The workspace is not hashed (A9-6)
//! The route layer and the true walls are a cache of hashed state (map, known cells, holders,
//! orders) plus build progress (which fields are ready). The progress changes results ("not
//! ready → straight"), so it must be identical on every peer: it is, because it is a function of
//! the hashed history from the match's start, advanced once per tick from a budget in work units.
//! `SimWorld` is never cloned or loaded mid-match (replays restart from the scenario), so no
//! peer ever holds the state without its history; the checksum covers every input. Were a
//! mid-match load added, it would have to rebuild the layer by replaying or hash the progress.
//!
//! # Invariants
//! - Units decide in ascending id from the previous tick's snapshot; contact and clamp run in
//!   ascending id. No float, no clock, no randomness.
//! - Every order is classified (WP-C7b) and every mover is built (WP-C6b).
//! - No air–ground pair is ever corrected: no collision class spans both layers.
//! - Movement ends a task's leg, never the task: the economy decides what comes next.

use sim_map::fields::{
    sphere_trace, BeliefPassability, HolderStamp, RadiusClass, RadiusClasses, Trace,
    WallDistanceField, WallMask,
};
use sim_map::footprint::PlacedFootprint;
use sim_map::TerrainClass;
use sim_types::{
    AnimState, AttackOrigin, CliffJumpSpec, CollisionClass, EntityId, PlayerId, SimAngle,
    SimScalar, SimVec2, Tick, UnitOrder,
};
use std::collections::BTreeMap;

use super::arcs::BlockedArc;
use super::barred::{break_touched, Barred};
use super::barrier;
use super::contact::{self, ContactBody, ContactParams, ContactTerrain};
use super::crossing::CrossingParams;
use super::fixed::{
    length, milli, mul_toward_zero, normalize_or_fallback, scale, shorter_than, CleanroomMathError,
};
use super::give_way::{brings_nearer, way_back, Asker, GiveWayParams, GiveWayPass, WayBack};
use super::intent::{self, Engagement, SeekKey, SeekOutcome, SeekTarget, SeekUnit};
use super::locomotion::{self as limits, Limits};
use super::memory::{AssignedPlace, CleanroomMemory, CleanroomMode, GiveWay, Progress, Standing};
use super::neighbours::NeighbourGrid;
use super::openings::Duty;
use super::orders::{self, Intent, WeaponBand, ARRIVAL_SPEED_PAD, PURSUIT_STOP, TRAVEL_STOP};
use super::route::{
    GroupGoal, RouteAnswer, RouteBudget, RouteLayer, RouteMode, RouteQuery, ROUTE_BUDGET_POINTS,
};
use super::snapshot::{free_to_step, CleanroomSnapshot, SnapshotBody};
use super::steer::{self, SteerOutcome, SteerParams, SteerUnit, Terrain, TravelKind};
use super::CleanroomError;
use crate::catalog::CleanroomRules;
use crate::entity::WeaponPhase;
use crate::movement::tuning::ABANDONED_TARGET_TICKS;
use crate::movement::tuning::ARRIVAL_TOUCH_MARGIN;
use crate::movement::{
    cliff_jump, collision_class_of, MotionPolicy, MovementInvariant, MovementLayer, PreparedCast,
    RouteOutcome, RouteOutcomeKind, SharedMotion, SharedWalk, SharedWalkKind,
};
use crate::world::SimWorld;

/// A task leg ends this near its goal (plan Amendment 19, A19-3): one Q16-free step of 1/64
/// world unit, the economy's own contact tolerance.
pub const TASK_LEG_END: SimScalar = SimScalar::from_raw(1 << 26);

/// A unit stalled this many ticks ends its task leg or its walk (A19-3; the stall count of
/// Amendment 17, `YIELD_STALL_TICKS`).
pub const LEG_STALL_TICKS: u16 = 25;

/// The stall counter counts no further: twice the largest threshold it is compared with
/// ([`LEG_STALL_TICKS`], `steer::YIELD_STALL_TICKS`), so a unit that gets free is soon taken for
/// a free one.
pub const STALL_CAP: u16 = 2 * LEG_STALL_TICKS;

/// A route order of a unit embedded this many ticks in a row ends with
/// `RouteOutcomeKind::NoProgress` (A19-9, B-419): long enough for a stale belief to clear.
pub const EMBEDDED_PATIENCE_TICKS: u16 = 25;

/// A creep-bound body whose contact correction is held to creep (A19-7).
#[derive(Debug, Clone, Copy)]
struct CreepBound {
    /// Its body is in the ghost list.
    ghost: bool,
    /// Its body is in the air partition.
    air: bool,
    id: EntityId,
    /// Its position before contact, world units.
    from: SimVec2,
    /// How far off creep its body may reach, world units.
    reach: SimScalar,
}

/// The map's cell and footprint revisions (`GameMap::cell_revision`, `footprint_revision`).
type MapRevision = (u64, u64);

/// The true walls' wall distance and the map revision it was built for.
#[derive(Debug)]
struct TrueWalls {
    revision: MapRevision,
    // PERFORMANCE RATIONALE:
    // Why: Finding the terrain's walls reads every cell and its neighbours, and a foundation or a
    // mined-out node, in the longest ticks of a match, changes none of them.
    // What: Keep them until the map's cell revision moves, and stamp only what stands on them.
    // Trade-off: One more bit per lattice point and terrain class.
    /// The terrain walls of the class at that cell revision, with nothing standing on them.
    terrain: WallMask,
    /// The walls `field` was built from: what the next revision is compared with.
    mask: WallMask,
    field: WallDistanceField,
}

/// The contact terrain index of an air body: the map rectangle (plan Amendment 18, A18-2).
const AIR_TERRAIN: u8 = 0;

/// The contact terrain index of a ground body of the ground step class; a cliff walker's step
/// class `cliff_walls[i]` is `GROUND_TERRAIN + 1 + i`.
const GROUND_TERRAIN: u8 = 1;

/// What a non-ground route layer is built for (plan Amendment 18, A18-4; Amendment 22 (c)): a
/// route class, and for a cliff jumper its landing, since its layer walls the cliff seams it
/// could not land beyond ([`crate::movement::cliff_jump::seam_lands_both_ways`]). A walker's
/// layer has no landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RouteKey {
    class: TerrainClass,
    landing: Option<LandingKey>,
}

/// A cliff jumper's landing: its jump spec and its terrain radius (world units), which decide
/// where the landing rule admits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LandingKey {
    spec: CliffJumpSpec,
    terrain_radius: SimScalar,
}

/// The route layer of one [`RouteKey`].
#[derive(Debug)]
struct CliffRoute {
    key: RouteKey,
    layer: RouteLayer,
    /// The class's terrain walls without the resource nodes.
    terrain: WallMask,
    /// The collision class of the movers it was built for: only holders that touch it are walls.
    movers: CollisionClass,
}

impl RouteKey {
    /// The key of a ground body with motion policy `policy` whose archetype's jump spec is
    /// `jump`: a landing only while the body jumps ([`MotionPolicy::jumps`]).
    fn of(policy: MotionPolicy, jump: Option<CliffJumpSpec>) -> Self {
        Self {
            class: policy.route_class,
            landing: jump.filter(|_| policy.jumps).map(|spec| LandingKey {
                spec,
                terrain_radius: policy.terrain_radius(),
            }),
        }
    }
}

/// The pipeline's retained state between ticks (module documentation: not hashed).
#[derive(Debug, Default)]
pub(crate) struct CleanroomWorkspace {
    route: Option<RouteLayer>,
    walls: Option<TrueWalls>,
    // PERFORMANCE RATIONALE:
    // Why: A cliff walker or jumper routes on a terrain with fewer walls than ground's, and a
    // walker steps and is clamped on its own walls (plan Amendment 18, A18-4, A18-8), but most
    // matches hold no such body.
    // What: One route layer per non-ground route class and one true-wall field per non-ground
    // step class, each built the first tick a unit of that class exists and kept (rebuilt with
    // the map's cells like the ground walls), in creation order.
    // Trade-off: A match with walkers pays one more route layer and wall field per class for the
    // rest of the match; a match without pays one catalog scan per tick (`cliff_catalog`).
    // A cliff jumper's layer is keyed by its landing too (`RouteKey`, Amendment 22 (c)): one
    // more layer per distinct jumper (jump spec, terrain radius) present.
    cliff_routes: Vec<CliffRoute>,
    cliff_walls: Vec<(TerrainClass, TrueWalls)>,
    /// Whether the catalog has a cliff mover at all; read once.
    cliff_catalog: Option<bool>,
    /// The map's width and height, world units (the air bodies' domain).
    domain: (SimScalar, SimScalar),
    grid: NeighbourGrid,
    neighbours: Vec<SnapshotBody>,
    scratch: Vec<u32>,
    /// The contact layer's per-body spread requests of idle flyers (Q0267), retained.
    pushes: Vec<SimVec2>,
    /// The idle friends stepping aside this tick.
    give_way: GiveWayPass,
    arcs: Vec<BlockedArc>,
    bodies: Vec<ContactBody>,
    plans: Vec<Plan>,
    pending: Vec<(Decision, Option<CleanroomMemory>)>,
    errors: Vec<CleanroomError>,
    engagement: Engagement,
    /// What the ranged units near a target do that are not in range yet, this tick.
    ring_duties: BTreeMap<EntityId, Duty>,
    /// The bodies on Hold Position the routes lead round this tick, ascending id.
    holders: Vec<Holder>,
    /// The barriers standing and the bodies they meet.
    barred: Barred,
    /// This tick's number, for the embedded counts.
    tick: u32,
    /// The casts prepared this tick (A19-5).
    casts: Vec<(EntityId, PreparedCast)>,
    /// The ghosts' contact bodies: clamped against terrain, never paired (A19-4).
    ghost_bodies: Vec<ContactBody>,
    /// Creep-bound bodies (A19-7).
    creep_bound: Vec<CreepBound>,
    /// How many resource nodes stood when the route layers last took their terrain.
    standing_nodes: usize,
    /// The bodies on a task leg this tick, in ascending id (`settle_task_legs`).
    task_legs: Vec<EntityId>,
    /// Per unit, the last tick its route answered `Embedded` and how many ticks in a row it
    /// has (A19-9, B-419). A function of hashed history like the route layer's progress (A9-6).
    embedded: BTreeMap<EntityId, (u32, u16)>,
    /// Errors of the shared checks, reported as they are.
    invariants: Vec<MovementInvariant>,
    /// Route outcomes of this tick, in decision order (A19-9).
    outcomes: Vec<(EntityId, RouteOutcomeKind)>,
    /// Units whose travel order got its spot this tick: their first query reports a snap.
    fresh: Vec<EntityId>,
    /// Units on ground no unit may stand on with no legal ground to go to, ascending id: they
    /// stand this tick, whatever their order.
    stranded: Vec<EntityId>,
}

impl SimWorld {
    /// Grid cells the clean-room pipeline's melee engagement fields have stamped and settled
    /// since the match began (plan `2026-12-20-cleanroom-movement` WP-C7, CR-§8's cost measure).
    /// Diagnostics and benchmarks read it; nothing in the
    /// simulation does.
    #[must_use]
    pub fn cleanroom_engagement_work(&self) -> u64 {
        self.movement.cleanroom.engagement.work()
    }
}

/// Builds the workspace of `world` ahead of its first tick ([`SimWorld::prepare_movement`]).
///
/// It is the build [`step`] begins with, on the state before the tick instead of the one its
/// earlier phases leave. What those change is brought up to date as between any two ticks: walls by
/// the map's revisions, mined-out nodes by their count, and new players and cliff movers by presence.
pub(crate) fn prepare_ahead(world: &mut SimWorld) -> Result<(), CleanroomError> {
    let mut ws = std::mem::take(&mut world.movement.cleanroom);
    let result = prepare(world, &mut ws).and_then(|()| foresee_beliefs(world, &mut ws));
    world.movement.cleanroom = ws;
    result
}

/// Works out the routes that follow from what every player will know on the first tick, as far as it
/// can be told: its own structures.
fn foresee_beliefs(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let width = world.map.width() as usize;
    for player in 0..players_present(world) {
        let mut known = vec![false; width * world.map.height() as usize];
        for structure in world.map.ground_blocking_structures() {
            let owner = world.entities.get(&structure.id).map(|entity| entity.owner);
            if owner != Some(PlayerId(player)) {
                continue;
            }
            for (x, y) in cells_of(&structure.footprint()) {
                if let Some(cell) = known.get_mut(y as usize * width + x as usize) {
                    *cell = true;
                }
            }
        }
        let layers = ws.route.iter_mut();
        for route in layers.chain(ws.cliff_routes.iter_mut().map(|route| &mut route.layer)) {
            route.foresee_belief(player, |belief| {
                update_one_belief(belief, world, &known, width);
            })?;
        }
    }
    Ok(())
}

/// What phase one of a unit's decision (intent and route) left for phase two.
#[derive(Debug, Clone, Copy)]
enum Decision {
    /// Final: the unit stands, waits, anchors or arrived.
    Done(Plan),
    /// It moves: steer with these inputs; the plan to fall back to on an error.
    Steer(SteerUnit, Plan),
}

/// Writes a unit's intent of this tick into its snapshot body for its neighbours' steering.
fn publish_intent(body: &mut SnapshotBody, decision: &Decision) {
    match decision {
        Decision::Done(plan) => {
            body.mode = plan.mode;
            body.intent_direction = SimVec2::ZERO;
            body.want_speed = SimScalar::ZERO;
            body.arrived |= plan.arrived;
            body.gives_way &= stands_free(plan);
        }
        Decision::Steer(unit, _) => {
            body.queues = unit.no_detour && body.mode == CleanroomMode::Wait;
            body.mode = CleanroomMode::Move;
            body.intent_direction = unit.direction;
            body.want_speed = unit.want;
            body.arrived = false;
            body.gives_way = false;
        }
    }
}

/// Whether a unit that carries out `plan` only stands on the ground, or coasts to a stand there,
/// and is free to step aside.
fn stands_free(plan: &Plan) -> bool {
    plan.mode == CleanroomMode::Idle
        && plan.terrain != AIR_TERRAIN
        && plan.heading.is_none()
        && !(plan.hold || plan.ghost || plan.faulted || plan.end_order)
}

/// The part of `step` the standing unit of `plan` can take without walking into a wall: all of
/// it, else its part along the wall, else none (a wall behind it: contact pushes it as far as
/// there is room).
fn clear_step(
    plan: &Plan,
    step: SimVec2,
    walls: Option<&WallDistanceField>,
) -> Result<SimVec2, CleanroomMathError> {
    let Some(walls) = walls else {
        return Ok(step);
    };
    // A unit in a gap it fits exactly is measured a rounding step inside the walls already.
    let floor = plan.clearance.min(walls.sample(plan.origin)) - 1;
    let clear = |step: SimVec2| walls.sample(plan.origin + step) >= floor;
    if clear(step) {
        return Ok(step);
    }
    let (gx, gy) = walls.gradient(plan.origin + step);
    let Ok(away) = SimVec2::from_i32(gx, gy).normalize() else {
        return Ok(SimVec2::ZERO);
    };
    let along = SimVec2::new(-away.y, away.x);
    let slide = scale(along, step.dot(along))?;
    Ok(if clear(slide) { slide } else { SimVec2::ZERO })
}

/// Whether unit `id` turns before it moves: such a unit steps aside without turning its hull, as
/// it is pushed.
fn turns_in_place(world: &SimWorld, id: EntityId) -> bool {
    world.entities.get(&id).is_some_and(|entity| {
        world
            .catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| entity.locomotion(arch).turn_before_move)
    })
}

/// Idle friends step aside for the units that are about to touch them ([`super::give_way`]):
/// their standing plan becomes a step, committed as it is. Those that made way and are asked no
/// longer walk back, and every unit's give-way state moves on by a tick. `ws.plans` is in index
/// order: the snapshot's bodies, then the ghosts.
fn make_room(
    world: &mut SimWorld,
    ws: &mut CleanroomWorkspace,
    snapshot: &CleanroomSnapshot,
    rules: CleanroomRules,
) {
    let params = GiveWayParams {
        side: rules.give_way_side(),
        chain: rules.give_way_chain(),
        patience: rules.give_way_ticks(),
        rest: rules.give_way_rest_ticks(),
        quiet: rules.give_way_quiet_ticks(),
    };
    let bodies = snapshot.bodies();
    ws.give_way.clear();
    for (body, plan) in bodies.iter().zip(&ws.plans) {
        let walks = plan.mode == CleanroomMode::Move && !plan.direct && !plan.no_detour;
        if walks && plan.terrain != AIR_TERRAIN && plan.velocity != SimVec2::ZERO {
            ws.give_way.push_mover(Asker {
                owner: body.owner,
                class: body.class,
                position: body.position,
                radius: body.radius,
                velocity: plan.velocity,
                group: body.group,
                stops_in: plan.stops_in,
                walks_up_to: plan.walks_up_to,
                hands_on: false,
            });
        }
    }
    match ws.give_way.run(bodies, &ws.grid, params) {
        Ok(steps) => {
            for &(index, velocity) in steps {
                let Some(plan) = ws.plans.get_mut(index as usize) else {
                    continue;
                };
                let step = walls_of(ws.walls.as_ref(), &ws.cliff_walls, plan.terrain)
                    .and_then(|walls| Ok(clear_step(plan, velocity, walls)?));
                match step {
                    Ok(step) => take_step(world, plan, step),
                    Err(error) => ws.errors.push(error),
                }
            }
        }
        Err(error) => ws.errors.push(error.into()),
    }
    for (index, body) in bodies.iter().enumerate() {
        let state = match (world.entities.get(&body.id), ws.plans.get(index)) {
            (Some(entity), _) if ws.give_way.gave(index) => {
                let state = entity.cleanroom.give_way;
                state.after(true, body.position, params)
            }
            (Some(entity), Some(plan)) if free_to_step(entity) && stands_free(plan) => {
                let state = entity.cleanroom.give_way;
                let mut state = state.after(false, body.position, params);
                if was_nudged(entity, state) && beside_a_friend_making_way(ws, bodies, body) {
                    state = state.nudged(body.position - entity.velocity);
                }
                if state.returns(params) {
                    walk_back(world, ws, bodies, (index, state))
                } else {
                    state
                }
            }
            _ => GiveWay::default(),
        };
        if let Some(entity) = world.entities.get_mut(&body.id) {
            entity.cleanroom.give_way = state;
        }
    }
}

/// Whether `entity`, which stood on its place, was pushed off it last tick.
fn was_nudged(entity: &crate::Entity, state: GiveWay) -> bool {
    state.post.is_none() && entity.velocity != SimVec2::ZERO && entity.own_velocity == SimVec2::ZERO
}

/// Whether `body` touches a friend that makes way: that is what pushed it, and not, say, a group
/// that settles where it arrived or a friend that walks back.
fn beside_a_friend_making_way(
    ws: &mut CleanroomWorkspace,
    bodies: &[SnapshotBody],
    body: &SnapshotBody,
) -> bool {
    let reach = |other: &SnapshotBody| other.radius + body.radius + TOUCHING;
    let makes_way =
        |other: &&SnapshotBody| other.owner == body.owner && other.makes_way && other.id != body.id;
    let Some(widest) = bodies.iter().filter(makes_way).map(reach).max() else {
        return false;
    };
    ws.grid.query(body.position, widest, &mut ws.scratch);
    let near = ws.scratch.iter().filter_map(|&i| bodies.get(i as usize));
    near.filter(makes_way)
        .any(|other| shorter_than(other.position - body.position, reach(other)))
}

/// How far apart two bodies still count as touching, world units: contact has just parted them.
const TOUCHING: SimScalar = milli(100);

/// Walks the free friend `index`, which nobody asked for room this tick, on towards its post: its
/// standing plan becomes a step. Returns its state after the tick.
fn walk_back(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    bodies: &[SnapshotBody],
    (index, state): (usize, GiveWay),
) -> GiveWay {
    let Some(plan) = ws.plans.get_mut(index) else {
        return state;
    };
    let way = way_back((index, state), bodies, &ws.grid, &mut ws.scratch)
        .map_err(CleanroomError::from)
        .and_then(|way| {
            let WayBack::Step(step) = way else {
                return Ok(way);
            };
            let walls = walls_of(ws.walls.as_ref(), &ws.cliff_walls, plan.terrain)?;
            let step = clear_step(plan, step, walls)?;
            let nearer = state
                .post
                .is_some_and(|post| brings_nearer(step, post - plan.origin));
            Ok(if nearer {
                WayBack::Step(step)
            } else {
                WayBack::Blocked
            })
        });
    match way {
        Ok(way) => {
            if let WayBack::Step(step) = way {
                take_step(world, plan, step);
            }
            state.after_way_back(way)
        }
        Err(error) => {
            ws.errors.push(error);
            GiveWay::default()
        }
    }
}

/// Makes the standing `plan` a step, committed as it is, along which the unit faces.
fn take_step(world: &SimWorld, plan: &mut Plan, step: SimVec2) {
    plan.velocity = step;
    plan.direct = true;
    plan.heading = (step != SimVec2::ZERO && !turns_in_place(world, plan.id))
        .then(|| SimAngle::atan2(step.y, step.x));
}

/// The movement hook (module documentation, steps 1–5).
///
/// # Errors
/// [`CleanroomError::MissingLayer`], a route or field error of the workspace build. Errors of
/// single units are reported as diagnostics and the unit is left as it is.
pub(crate) fn step(world: &mut SimWorld) -> Result<(), CleanroomError> {
    let rules = world.catalog.movement_rules().cleanroom();
    world.reconcile_route_groups();
    let mut ws = std::mem::take(&mut world.movement.cleanroom);
    let mut snapshot = std::mem::take(&mut world.movement.cleanroom_snapshot);
    ws.tick = world.current_tick;
    let result = step_with(world, &mut ws, &mut snapshot, rules);
    world.movement.cleanroom_snapshot = snapshot;
    for error in ws.errors.drain(..) {
        world.report_movement_invariant(error.into());
    }
    for invariant in ws.invariants.drain(..) {
        world.report_movement_invariant(invariant);
    }
    let tick = Tick(world.current_tick);
    for (entity, kind) in ws.outcomes.drain(..) {
        world
            .movement
            .route_outcomes
            .push(RouteOutcome { tick, entity, kind });
    }
    world.movement.cleanroom = ws;
    result
}

/// Every unit's decision of this tick, with each body's intent published into the snapshot, and
/// the index of the body the visit began with. The list is in visit order, from that body round,
/// in the workspace's `pending` buffer, taken: the caller drains it and puts it back.
fn decide_all(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    snapshot: &mut CleanroomSnapshot,
    classes: &RadiusClasses,
) -> (Vec<(Decision, Option<CleanroomMemory>)>, usize) {
    // Every unit decides before any moves, so a decision reads tick-start positions only. As in
    // the prototype (every `think()` before any `steer()`), intent and route run for every unit
    // first, and steering then reads its neighbours' intent of this tick (mode, direction,
    // want-speed, arrival) with their tick-start positions: still independent of visit order.
    // Ghosts (A19-4) decide after every body, in ascending id; no body's decision reads them.
    let mut pending = std::mem::take(&mut ws.pending);
    pending.clear();
    let ghosts = snapshot.bodies().len();
    let units = ghosts + snapshot.ghosts().len();
    // The determinism probe's order: from `first` to the end, then from the start.
    let first = usize::try_from(world.movement_order_rotation()).map_or(0, |o| o % units.max(1));
    for index in (first..units).chain(0..first) {
        let (body, ghost) = match index.checked_sub(ghosts) {
            None => (snapshot.bodies().get(index), false),
            Some(g) => (snapshot.ghosts().get(g), true),
        };
        let Some(&body) = body else {
            break;
        };
        pending.push(decide(world, ws, classes, snapshot.bodies(), body, ghost));
    }
    pending.rotate_right(first);
    for (body, (decision, _)) in snapshot.bodies_mut().iter_mut().zip(&pending) {
        publish_intent(body, decision);
    }
    pending.rotate_left(first);
    (pending, first)
}

fn step_with(
    world: &mut SimWorld,
    ws: &mut CleanroomWorkspace,
    snapshot: &mut CleanroomSnapshot,
    rules: CleanroomRules,
) -> Result<(), CleanroomError> {
    prepare(world, ws)?;
    feed_beliefs(world, ws)?;
    let route = ws.route.as_mut().ok_or(CleanroomError::MissingLayer)?;
    route.tick()?;
    for route in &mut ws.cliff_routes {
        route.layer.tick()?;
    }
    relocate_misplaced(world, ws);
    count_down(world, rules);
    drop_refused_switches(world);
    snapshot.rebuild(world, &mut ws.errors);
    // Cliff jumps advance in entity order before anyone decides (plan Amendment 18, A18-5) but
    // after the snapshot: a jumper airborne at the start of the tick is no snapshot body, so on
    // the tick its post-land hold ends it still stands and walks from the next one.
    world.advance_cliff_jumps();
    ws.grid
        .rebuild(snapshot.bodies().iter().map(|b| b.position));
    ws.barred.refresh(world);
    ws.engagement.set_barriers(ws.barred.barriers());
    if let (Some(route), Some(walls)) = (ws.route.as_ref(), ws.walls.as_ref()) {
        ws.engagement
            .maintain(world, snapshot, route, &walls.field)?;
    }
    let Some(classes) = ws.route.as_ref().map(|r| r.classes().clone()) else {
        return Ok(());
    };
    ws.fresh.clear();
    if let Some(walls) = ws.walls.as_ref() {
        ws.ring_duties = intent::ring_duties(world, snapshot, &classes, &walls.field)?;
        ws.fresh =
            orders::assign_travel(world, &walls.field, |w, id| spot_clearance(w, &classes, id))?;
    }
    ws.bodies.clear();
    ws.plans.clear();
    let params = SteerParams {
        look_ahead: rules.look_ahead(),
        moving_overlap_permille: rules.moving_overlap_permille(),
        crossing: crossing_params(rules),
    };
    let (mut pending, first) = decide_all(world, ws, snapshot, &classes);
    for (decision, memory) in pending.drain(..) {
        let (plan, memory) = match (decision, memory) {
            (Decision::Steer(unit, base), Some(mut memory)) => {
                let steered = run_steer(ws, snapshot, params, &unit, &mut memory, base);
                let plan = match steered {
                    Ok(plan) => steered_stop(world, ws, plan),
                    Err(error) => {
                        ws.errors.push(error);
                        base
                    }
                };
                (plan, Some(memory))
            }
            (Decision::Steer(_, base), None) => (base, None),
            // A decision that does not steer yields to nobody (plan Amendment 23 (b)).
            (Decision::Done(plan), memory) => (
                plan,
                memory.map(|memory| CleanroomMemory {
                    yielding: None,
                    ..memory
                }),
            ),
        };
        let plan = begin_jump(world, plan);
        if let Some(mut memory) = memory {
            let before = world.entities.get(&plan.id).map(|e| e.cleanroom.mode);
            if before.is_some_and(|m| {
                (m == CleanroomMode::Attack) != (plan.mode == CleanroomMode::Attack)
            }) {
                ws.engagement.mark_dirty();
            }
            if let Some(target) = finish_memory(world, plan.id, &mut memory, &plan) {
                ws.outcomes
                    .push((plan.id, RouteOutcomeKind::PursuitAbandoned { target }));
            }
        }
        ws.plans.push(plan);
    }
    ws.pending = pending;
    ws.plans.rotate_right(first);
    make_room(world, ws, snapshot, rules);
    run_casts(world, ws);
    ws.ghost_bodies.clear();
    ws.creep_bound.clear();
    ws.task_legs.clear();
    let mut plans = std::mem::take(&mut ws.plans);
    for plan in &plans {
        integrate(world, ws, plan);
    }
    plans.clear();
    ws.plans = plans;
    Ok(())
}

/// The per-tick countdowns at the start of the tick: trap back-offs, the abandoned target's
/// grace and the retarget clock, which
/// restarts at the rules' period when it reaches zero (CR-§3.2; the shared acquisition read it
/// this tick before the movement phase). A unit that takes no part (aboard a transport, in a
/// gas extractor) is at rest: it does not resume the motion it entered with when it is back.
fn count_down(world: &mut SimWorld, rules: CleanroomRules) {
    let period = rules.retarget_period_ticks();
    for entity in world.entities.values_mut() {
        if !entity.takes_part_in_movement() {
            entity.own_velocity = SimVec2::ZERO;
            entity.cleanroom.mode = CleanroomMode::Idle;
            entity.cleanroom.intent_direction = SimVec2::ZERO;
            entity.cleanroom.want_speed = SimScalar::ZERO;
        }
        let memory = &mut entity.cleanroom;
        memory.trap.ticks_left = memory.trap.ticks_left.saturating_sub(1);
        memory.retarget_ticks = match memory.retarget_ticks {
            0 => period.saturating_sub(1),
            n => n - 1,
        };
        let movement = &mut entity.movement;
        movement.abandoned_ticks = movement.abandoned_ticks.saturating_sub(1);
        if movement.abandoned_ticks == 0 {
            movement.abandoned_target = None;
        }
    }
}

/// Steps along the wall gradient [`relocate_misplaced`] tries before it searches cell by cell.
const RELOCATION_STEPS: u32 = 8;

/// Sets every ground unit whose centre stands where no ground unit may on the nearest ground it
/// fits on, in ascending id. The contact phase never leaves a unit in such a place
/// ([`refuse_crossings`]), but other phases may: a structure is placed on the unit, or a builder
/// comes out of its cancelled one on top of a gas node. The unit is walked out along the wall
/// gradient, or if that ends nowhere legal set on the nearest legal cell centre. One bad place
/// is no fault of the tick: it is reported as an outcome of the unit, and a unit with no ground
/// to go to stands until some opens.
fn relocate_misplaced(world: &mut SimWorld, ws: &mut CleanroomWorkspace) {
    let known = std::mem::take(&mut ws.stranded);
    let mut misplaced: Vec<(EntityId, MotionPolicy)> = Vec::new();
    for entity in world.entities.values() {
        if !entity.takes_part_in_movement()
            || entity.is_immobile
            || world.map.structures().contains_key(&entity.id)
        {
            continue;
        }
        // A unit without a policy is reported where it decides.
        let policy =
            MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity);
        if let Ok(policy) = policy {
            if policy.validate_origin(&world.map, entity).is_err() {
                misplaced.push((entity.id, policy));
            }
        }
    }
    for (id, policy) in misplaced {
        let Some(from) = world.entities.get(&id).map(|e| e.position) else {
            continue;
        };
        let walls = match terrain_of(ws, policy) {
            AIR_TERRAIN => None,
            GROUND_TERRAIN => ws.walls.as_ref(),
            cliff => ws
                .cliff_walls
                .get(usize::from(cliff - GROUND_TERRAIN - 1))
                .map(|(_, walls)| walls),
        };
        let kind = if let Some(to) = legal_ground_near(world, id, policy, walls, from) {
            if let Some(entity) = world.entities.get_mut(&id) {
                entity.teleport_to(to);
            }
            RouteOutcomeKind::Relocated { from, to }
        } else {
            ws.stranded.push(id);
            if known.binary_search(&id).is_ok() {
                continue;
            }
            RouteOutcomeKind::Stranded
        };
        ws.outcomes.push((id, kind));
    }
}

/// The legal ground for `id` nearest to `from`, world units: see [`relocate_misplaced`].
fn legal_ground_near(
    world: &SimWorld,
    id: EntityId,
    policy: MotionPolicy,
    walls: Option<&TrueWalls>,
    from: SimVec2,
) -> Option<SimVec2> {
    let radius = policy.terrain_radius();
    let (width, height) = (
        SimScalar::from_num(world.map.width()),
        SimScalar::from_num(world.map.height()),
    );
    let inside = contact::clamp_into_rectangle(from, radius, width, height);
    let legal =
        |at: SimVec2| policy.contains(&world.map, at) && policy.permits_segment(&world.map, at, at);
    let walked = walls.and_then(|walls| {
        let clearance = RadiusClass::from_terrain_radius(radius).ok()?.clearance();
        // Straight up where the gradient is zero: any fixed way will do.
        let way = SimVec2::Y_AXIS;
        let out = walls
            .field
            .project_out(inside, clearance, inside, way, RELOCATION_STEPS);
        (out.cleared && legal(out.position)).then_some(out.position)
    });
    walked
        .or_else(|| legal(inside).then_some(inside))
        .or_else(|| world.unload_spot(id, inside, width.max(height)))
}

/// Pops every front switch the unit's stance refuses (A19-2 item 2;
/// [`SimWorld::drops_front_switch`]), in id order, before any unit
/// decides: each drop shortens the queue, so the loop ends.
fn drop_refused_switches(world: &mut SimWorld) {
    let ids: Vec<EntityId> = world
        .entities
        .values()
        .filter(|e| {
            e.takes_part_in_movement()
                && matches!(e.order_queue.front(), Some(UnitOrder::SwitchMode { .. }))
        })
        .map(|e| e.id)
        .collect();
    for id in ids {
        while world.drops_front_switch(id) {
            if let Some(entity) = world.entities.get_mut(&id) {
                entity.order_queue.pop_front();
            }
        }
    }
}

/// Runs this tick's prepared casts in ascending id after every decision and before any unit
/// moves (A19-5), with their success edits ([`SimWorld::attempt_prepared_cast`]).
fn run_casts(world: &mut SimWorld, ws: &mut CleanroomWorkspace) {
    let mut casts = std::mem::take(&mut ws.casts);
    casts.sort_by_key(|(id, _)| *id);
    for (id, cast) in casts.drain(..) {
        let Some(origin) = world.entities.get(&id).map(|e| e.position) else {
            continue;
        };
        world.attempt_prepared_cast(&cast, origin);
    }
    ws.casts = casts;
}

/// Builds the route layer once and the true walls whenever the map's cells or what stands on it
/// changed.
fn prepare(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let revision = (world.map.cell_revision(), world.map.footprint_revision());
    ws.domain = (
        SimScalar::from_num(world.map.width()),
        SimScalar::from_num(world.map.height()),
    );
    match ws.walls.as_mut() {
        Some(walls) => walls.follow(world, TerrainClass::GROUND, revision)?,
        None => ws.walls = Some(TrueWalls::build(world, TerrainClass::GROUND, revision)?),
    }
    for (class, walls) in &mut ws.cliff_walls {
        walls.follow(world, *class, revision)?;
    }
    let running = ws.route.is_some();
    if !running {
        let classes = RadiusClasses::from_radii(world.catalog.ground_terrain_radii())
            .map_err(super::route::RouteError::from)?;
        let terrain = WallMask::terrain(&world.map).map_err(super::route::RouteError::from)?;
        ws.route = Some(route_layer(world, terrain, classes, false));
        ws.standing_nodes = standing_nodes(world);
    }
    open_mined_out_nodes(world, ws)?;
    prepare_cliff_layers(world, ws, revision, running)?;
    let players = players_present(world);
    let layers = ws.route.iter_mut();
    for layer in layers.chain(ws.cliff_routes.iter_mut().map(|route| &mut route.layer)) {
        layer.ensure_players(players)?;
    }
    Ok(())
}

/// How many of the map's resource nodes stand.
fn standing_nodes(world: &SimWorld) -> usize {
    let nodes = world.map.resources().iter();
    nodes.filter(|node| node.placed.is_some()).count()
}

/// Gives every route layer its terrain anew when resource nodes were mined out: the ground they
/// stood on opens for every player, who knows the nodes as it knows the terrain.
fn open_mined_out_nodes(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
) -> Result<(), CleanroomError> {
    let standing = standing_nodes(world);
    if standing == ws.standing_nodes {
        return Ok(());
    }
    ws.standing_nodes = standing;
    if let (Some(route), Some(walls)) = (ws.route.as_mut(), ws.walls.as_ref()) {
        route.set_terrain(with_nodes(world, walls.terrain.clone()))?;
    }
    for route in &mut ws.cliff_routes {
        let terrain = with_nodes(world, route.terrain.clone());
        route.layer.set_terrain(terrain)?;
    }
    Ok(())
}

/// `terrain` with the shape of every standing resource node.
fn with_nodes(world: &SimWorld, mut terrain: WallMask) -> WallMask {
    for node in world.map.resources() {
        if let Some(placed) = node.placed {
            terrain.stamp_footprint(&placed.footprint);
        }
    }
    terrain
}

impl TrueWalls {
    /// The true walls of `class` (terrain for the class, every ground-blocking structure and
    /// standing resource node) at map revision `revision`.
    fn build(
        world: &SimWorld,
        class: TerrainClass,
        revision: MapRevision,
    ) -> Result<Self, CleanroomError> {
        let terrain =
            WallMask::terrain_for(&world.map, class).map_err(super::route::RouteError::from)?;
        let mut mask = terrain.clone();
        mask.stamp_standing(&world.map);
        Ok(Self {
            revision,
            terrain,
            field: WallDistanceField::build(&mask),
            mask,
        })
    }

    /// Brings the walls up to map revision `revision`, rebuilding the field round what changed.
    fn follow(
        &mut self,
        world: &SimWorld,
        class: TerrainClass,
        revision: MapRevision,
    ) -> Result<(), CleanroomError> {
        if self.revision == revision {
            return Ok(());
        }
        if self.revision.0 != revision.0 {
            self.terrain =
                WallMask::terrain_for(&world.map, class).map_err(super::route::RouteError::from)?;
        }
        let mut mask = self.terrain.clone();
        mask.stamp_standing(&world.map);
        self.field
            .rebuild_changed((&self.mask, &[]), (&mask, &[]), 0)
            .map_err(super::route::RouteError::from)?;
        self.mask = mask;
        self.revision = revision;
        Ok(())
    }
}

/// A route layer on the terrain walls `terrain` with the map's resource nodes, for the radius
/// classes `classes` and every player slot present; `running` once the match is under way.
fn route_layer(
    world: &SimWorld,
    terrain: WallMask,
    classes: RadiusClasses,
    running: bool,
) -> RouteLayer {
    let budget = RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS);
    let terrain = with_nodes(world, terrain);
    let players = players_present(world);
    // A match begins with its graphs searched. The first cliff mover of a running match must not
    // hold it up: its layer's graphs are searched from the budget of the next ticks.
    if running {
        RouteLayer::deferred(&terrain, classes, players, budget)
    } else {
        RouteLayer::new(&terrain, classes, players, budget)
    }
}

/// The player slots that need routes: one more than the highest slot owning an entity, at
/// least 1. A neutral owner has no slot.
fn players_present(world: &SimWorld) -> u8 {
    world
        .entities
        .values()
        .filter_map(|e| e.owner.slot())
        .map(|slot| slot.id().0)
        .max()
        .map_or(1, |p| p.saturating_add(1))
}

/// Builds the route layer of every non-ground route class and the walls of every non-ground
/// step class that a living unit now has and the workspace lacks (plan Amendment 18, A18-4;
/// the workspace field's performance rationale).
fn prepare_cliff_layers(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    revision: MapRevision,
    running: bool,
) -> Result<(), CleanroomError> {
    let any = *ws.cliff_catalog.get_or_insert_with(|| {
        world
            .catalog
            .archetypes()
            .any(|a| a.capabilities.cliff_traversal.is_some())
    });
    if !any {
        return Ok(());
    }
    for entity in world.entities.values().filter(|e| e.is_alive()) {
        let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
            continue;
        };
        if arch.capabilities.cliff_traversal.is_none() {
            continue;
        }
        let Ok(policy) =
            MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity)
        else {
            continue;
        };
        let (route, step) = (policy.route_class, policy.step_class);
        let key = RouteKey::of(
            policy,
            arch.capabilities.cliff_traversal.and_then(|t| t.jump),
        );
        if !route.is_ground() && !ws.cliff_routes.iter().any(|route| route.key == key) {
            let movers = class_of(world, entity, arch);
            ws.cliff_routes
                .push(cliff_route_layer(world, policy, (key, movers), running)?);
        }
        if !step.is_ground() && !ws.cliff_walls.iter().any(|(c, _)| *c == step) {
            ws.cliff_walls
                .push((step, TrueWalls::build(world, step, revision)?));
        }
    }
    Ok(())
}

/// The route layer of the non-ground route key `key`, first built for a body of motion policy
/// `policy`. A walker's layer routes on the class's terrain with the radii of every cliff mover
/// of the class (A18-4). A jumper's layer has its one terrain radius, and walls each cliff seam
/// whose canonical crossing the landing rule refuses either way (Amendment 22 (c),
/// B-426).
fn cliff_route_layer(
    world: &SimWorld,
    policy: MotionPolicy,
    (key, movers): (RouteKey, CollisionClass),
    running: bool,
) -> Result<CliffRoute, CleanroomError> {
    let map_error = |e| CleanroomError::from(super::route::RouteError::from(e));
    let Some(landing) = key.landing else {
        let classes = RadiusClasses::from_radii(cliff_terrain_radii(world, key.class))
            .map_err(super::route::RouteError::from)?;
        let terrain = WallMask::terrain_for(&world.map, key.class).map_err(map_error)?;
        return Ok(cliff_route(
            world,
            (key, movers),
            (terrain, classes),
            running,
        ));
    };
    let mut fault = None;
    let terrain = WallMask::terrain_for_with(&world.map, key.class, |seam| {
        cliff_jump::seam_lands_both_ways(&world.map, policy, &landing.spec, seam).unwrap_or_else(
            |error| {
                fault.get_or_insert(error);
                false
            },
        )
    })
    .map_err(map_error)?;
    if let Some(error) = fault {
        return Err(error.into());
    }
    let classes = RadiusClasses::from_radii(vec![landing.terrain_radius])
        .map_err(super::route::RouteError::from)?;
    Ok(cliff_route(
        world,
        (key, movers),
        (terrain, classes),
        running,
    ))
}

/// The route of `key` on the class terrain `terrain`.
fn cliff_route(
    world: &SimWorld,
    (key, movers): (RouteKey, CollisionClass),
    (terrain, classes): (WallMask, RadiusClasses),
    running: bool,
) -> CliffRoute {
    CliffRoute {
        key,
        layer: route_layer(world, terrain.clone(), classes, running),
        terrain,
        movers,
    }
}

/// Every terrain radius a moving ground body of the catalog routes with in route class `class`:
/// the default stances whose cliff traversal steps `class.max_cliff_step` (catalog validation
/// puts the traversal on the default stance only; D-5′ per terrain class, plan A18-4).
fn cliff_terrain_radii(world: &SimWorld, class: TerrainClass) -> Vec<SimScalar> {
    world
        .catalog
        .archetypes()
        .filter(|a| {
            a.capabilities
                .cliff_traversal
                .is_some_and(|t| TerrainClass::with_step(t.max_level_step) == class)
        })
        .map(crate::UnitArchetype::default_locomotion)
        .filter(|l| {
            MovementLayer::from_mover(l.mover_type) == MovementLayer::Ground
                && l.max_speed > SimScalar::ZERO
        })
        .map(|l| l.terrain_radius)
        .collect()
}

/// A body on Hold Position that routes lead round ([`feed_beliefs`]).
#[derive(Debug, Clone, Copy)]
struct Holder {
    stamp: HolderStamp,
    owner: PlayerId,
    /// Its collision class: a cliff movers' layer walls it only if their class touches it.
    class: CollisionClass,
    /// Whether it is burrowed, under the feet of every mover of the ground layer.
    underground: bool,
    /// The players that know it, one bit per slot.
    known_to: u32,
}

impl Holder {
    /// Whether `player`'s routes lead round it: on the layer of the cliff movers of class
    /// `movers`, or on the ground layer (`None`). The ground layer serves ground movers of every
    /// collision class, so it walls every holder on the surface, also one that some of them
    /// would pass under.
    fn routed_by(&self, player: PlayerId, movers: Option<CollisionClass>) -> bool {
        let met = movers.map_or(!self.underground, |movers| self.class.touches(movers));
        met && self.known_to & player_bit(player.0) != 0
    }
}

/// The bit of player slot `slot` in [`Holder::known_to`]; none for the neutral player.
fn player_bit(slot: u8) -> u32 {
    1_u32.checked_shl(u32::from(slot)).unwrap_or(0)
}

/// The beliefs (module documentation, step 3): known structures per player in structure-id
/// order, then the holders each player knows. A holder is known to its owner and to every player
/// it is shown to; it is a wall only once it stands (a glide would move it every tick), and never
/// while it passes through units.
fn feed_beliefs(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let players = u8::try_from(world.known_blocked_cells.as_slice().len()).unwrap_or(u8::MAX);
    let known_to = |e: &crate::Entity| {
        (0..players)
            .filter(|&player| {
                e.owner == PlayerId(player)
                    || SimWorld::shown_to(&world.map, &world.vision_maps, PlayerId(player), e)
            })
            .fold(0, |known, player| known | player_bit(player))
    };
    ws.holders.clear();
    ws.holders.extend(
        world
            .entities
            .values()
            .filter(|e| {
                matches!(e.order_queue.front(), Some(UnitOrder::HoldPosition))
                    && e.takes_part_in_movement()
                    && e.own_velocity == SimVec2::ZERO
                    && !e.passes_through_units()
            })
            .filter_map(|e| {
                let arch = world.catalog.get(e.unit_type_id).ok()?;
                // An air holder blocks no ground route: the layers are independent (A18-2).
                let layer = MovementLayer::from_mover(e.locomotion(arch).mover_type);
                if layer == MovementLayer::Air {
                    return None;
                }
                let class = class_of(world, e, arch);
                let stamp = HolderStamp {
                    id: e.id,
                    centre: e.position,
                    // The body itself (B-441): the route measures the exact distance to it.
                    radius: arch.collision_radius.max(SimScalar::ZERO),
                };
                Some(Holder {
                    stamp,
                    owner: e.owner,
                    class,
                    underground: class == CollisionClass::BURROWED || e.is_burrowed(arch),
                    known_to: known_to(e),
                })
            }),
    );
    if let Some(route) = ws.route.as_mut() {
        feed_layer(world, route, &ws.holders, None)?;
    }
    for route in &mut ws.cliff_routes {
        feed_layer(world, &mut route.layer, &ws.holders, Some(route.movers))?;
    }
    Ok(())
}

/// The collision class of `entity` (of archetype `arch`) as the movement layer resolves it.
fn class_of(
    world: &SimWorld,
    entity: &crate::Entity,
    arch: &crate::UnitArchetype,
) -> CollisionClass {
    let layer = MovementLayer::from_mover(entity.locomotion(arch).mover_type);
    let research = world.stance_research();
    collision_class_of((&world.catalog, research), entity, arch, layer)
}

/// The beliefs of one route layer (`movers` as in [`Holder::routed_by`]): every player's known
/// structures, then the holders it knows that the layer walls.
fn feed_layer(
    world: &SimWorld,
    route: &mut RouteLayer,
    holders: &[Holder],
    movers: Option<CollisionClass>,
) -> Result<(), CleanroomError> {
    let width = world.map.width() as usize;
    let players = u8::try_from(world.known_blocked_cells.as_slice().len()).unwrap_or(u8::MAX);
    for player in 0..players {
        if route.belief(player).is_err() {
            break;
        }
        let known = world
            .known_blocked_cells
            .get(PlayerId(player))
            .map(Vec::as_slice);
        route.update_belief(player, |belief| {
            update_one_belief(belief, world, known.unwrap_or(&[]), width);
            let routed = holders
                .iter()
                .filter(|h| h.routed_by(PlayerId(player), movers));
            belief.set_holders(routed.map(|h| h.stamp));
        })?;
    }
    Ok(())
}

/// One player's known structures: a ground-blocking structure is believed in while any of its
/// cells is remembered blocked; a believed structure no longer on the map is forgotten once
/// none of its cells is.
fn update_one_belief(
    belief: &mut BeliefPassability,
    world: &SimWorld,
    known: &[bool],
    width: usize,
) {
    let is_known = |x: u32, y: u32| {
        known
            .get(y as usize * width + x as usize)
            .copied()
            .unwrap_or(false)
    };
    let mut gone: Vec<EntityId> = Vec::new();
    for (id, footprint) in belief.structures() {
        let on_map = world
            .map
            .structures()
            .get(&id)
            .is_some_and(sim_map::PlacedStructure::blocks_ground);
        if !on_map && !cells_of(footprint).any(|(x, y)| is_known(x, y)) {
            gone.push(id);
        }
    }
    for id in gone {
        belief.forget_structure(id);
    }
    for structure in world.map.ground_blocking_structures() {
        let footprint = structure.footprint();
        if cells_of(&footprint).any(|(x, y)| is_known(x, y)) {
            belief.reveal_structure(structure.id, footprint);
        } else {
            belief.forget_structure(structure.id);
        }
    }
}

/// The cells a footprint covers.
fn cells_of(footprint: &PlacedFootprint) -> impl Iterator<Item = (u32, u32)> {
    let (left, top) = footprint.top_left;
    let (w, h) = (u32::from(footprint.width), u32::from(footprint.height));
    (top..top + h).flat_map(move |y| (left..left + w).map(move |x| (x, y)))
}

/// A unit's body radius and terrain clearance for its travel spot (1/64 world units, its radius
/// class); `None` as the clearance for an air body, whose spot takes no wall test (A18-2).
fn spot_clearance(
    world: &SimWorld,
    classes: &RadiusClasses,
    id: EntityId,
) -> Option<(SimScalar, Option<i32>)> {
    let entity = world.entities.get(&id)?;
    let arch = world.catalog.get(entity.unit_type_id).ok()?;
    let loco = entity.locomotion(arch);
    if MovementLayer::from_mover(loco.mover_type) == MovementLayer::Air {
        return Some((arch.collision_radius, None));
    }
    let class = classes.class_of(loco.terrain_radius)?;
    Some((arch.collision_radius, Some(class.clearance())))
}

/// One unit's decision this tick.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent outputs of one decision, read by the contact body"
)]
#[derive(Debug, Clone, Copy)]
struct Plan {
    id: EntityId,
    class: CollisionClass,
    velocity: SimVec2,
    mode: CleanroomMode,
    moving: bool,
    no_detour: bool,
    anchor: Option<SimVec2>,
    hold: bool,
    clearance: i32,
    arrived: bool,
    follow: FollowEdit,
    /// The target a melee unit's place belongs to: its attack order takes it (CR-§3.2).
    retarget: Option<EntityId>,
    /// The engagement field a field-guided unit steers by.
    field: Option<SeekKey>,
    /// The route layer it steers by, as [`Holder::routed_by`] takes it: the class of a cliff
    /// movers' layer, or `None` for the ground layer.
    routed: Option<CollisionClass>,
    /// The contact terrain of its layer and step class ([`AIR_TERRAIN`], [`GROUND_TERRAIN`] or a
    /// cliff walker's walls).
    terrain: u8,
    /// A cliff jumper that travels or pursues: the route's look-ahead point its jump may start
    /// toward this tick (A18-5).
    jump_toward: Option<SimVec2>,
    /// A strafing pursuer's pass memory after this tick ([`crate::movement::strafe`]).
    strafe: Option<StrafeExit>,
    /// `velocity` is a glide the shared checks settled (a wind-up or cast-start glide, A19-2):
    /// committed as it is, past no locomotion limit.
    direct: bool,
    /// The facing a standing caster turns towards (A19-5).
    heading: Option<SimAngle>,
    /// The shared walk this plan carries out, if any: its end edits the order on arrival.
    walk: Option<SharedWalkKind>,
    /// The route order ends with `NoProgress` (embedded too long, A19-9, or no nearer its goal for
    /// too long) or, for a task, its leg ends (stalled or unreachable, A19-3).
    end_order: bool,
    /// The attack on this target is given up: it cannot be reached.
    abandon: Option<EntityId>,
    /// The unit is a ghost (A19-4): clamped against terrain, in no contact pair.
    ghost: bool,
    /// The decision failed and was reported: the unit is left exactly as it is.
    faulted: bool,
    /// The unit's tick-start position, world units: its `pos_at_tick_start` (a cast may move it
    /// before integration).
    origin: SimVec2,
    /// A committed healer the shared checks hold in reach of its target: it restores this tick
    /// and shows its `Attack` clip when its archetype shows one (plan `2026-12-16-heal-and-repair`
    /// D-10, B-440).
    restoring: bool,
    /// The body a pursuit, a follow or a cast's approach walks up to: where it stands, world
    /// units. It is not asked to give way to the unit that comes to it.
    walks_up_to: Option<SimVec2>,
    /// The way a unit that travels to a point has left, world units along its route: a friend it
    /// cannot reach before it stops is not asked to give way.
    stops_in: Option<SimScalar>,
}

/// `MovementMemory::strafe_exit` after a strafing pursuer's tick, `None` between passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StrafeExit(Option<SimVec2>);

/// How a unit's body moves through the layers (plan Amendment 18, A18-2).
#[derive(Debug, Clone, Copy)]
enum Layer {
    /// No route, open steering, the air contact partition and the rectangle clamp.
    Air,
    /// A route layer (`None` = ground's, `Some(i)` = `cliff_routes[i]`) with the unit's radius
    /// class in it, and the jump flag of a cliff jumper.
    Ground {
        route: Option<usize>,
        class: RadiusClass,
        jumps: bool,
    },
}

/// What a follow decision does to the follower's order and rest (plan `2026-11-26-follow-order`
/// D-4, D-5), applied when the decision is written back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FollowEdit {
    /// No follow, or nothing changes.
    Keep,
    /// The follower rests, anchored where the target stood (world units); with an order queued
    /// behind the follow, the follow ends instead (D-5).
    Rest(SimVec2),
    /// The follower walks again: its rest ends.
    Resume,
    /// The target is gone or lost: the follow ends.
    End,
}

/// What every decision reads about the unit.
#[derive(Debug, Clone, Copy)]
struct Unit {
    body: SnapshotBody,
    layer: Layer,
    /// The contact terrain index of its layer and step class.
    terrain: u8,
    /// [`Plan::routed`].
    routed: Option<CollisionClass>,
    max_speed: SimScalar,
    /// The stance's braking rate when it does not stop within one tick (world units per tick
    /// squared); `None` = it does.
    braking: Option<SimScalar>,
    memory: CleanroomMemory,
    ordinal: u32,
    /// Its front order is an explicit attack (a player's, not an acquisition's).
    explicit: bool,
    /// It is a ghost (A19-4).
    ghost: bool,
}

impl Unit {
    /// Its terrain clearance, 1/64 world units (0 for an air body, which has no walls).
    const fn clearance(&self) -> i32 {
        match self.layer {
            Layer::Air => 0,
            Layer::Ground { class, .. } => class.clearance(),
        }
    }

    const fn is_air(&self) -> bool {
        matches!(self.layer, Layer::Air)
    }
}

/// Layers 2, 1 and 3 for one unit; errors are recorded and the unit stands. The movement
/// phase's shared checks come first (A19-2): an action-locked unit stands and keeps its
/// memory; an anchored unit casts, turns or stands; a wind-up holds or glides a unit its
/// order would move; a task leg, a lost target's last-seen walk and a cast's approach walk to
/// the point the shared rules chose. Only then does the order decide by the clean-room rules.
fn decide(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    classes: &RadiusClasses,
    bodies: &[SnapshotBody],
    body: SnapshotBody,
    ghost: bool,
) -> (Decision, Option<CleanroomMemory>) {
    let (stand, policy) = initial_plan(world, ws, body, ghost);
    let faulted = Decision::Done(Plan {
        faulted: true,
        ..stand
    });
    let shared = match shared_checks(world, ws, body.id) {
        Ok(shared) => shared,
        Err(invariant) => {
            ws.invariants.push(invariant);
            return (faulted, None);
        }
    };
    let own = || {
        world.entities.get(&body.id).map(|e| CleanroomMemory {
            place: None,
            ..e.cleanroom
        })
    };
    let wind_up = match shared {
        SharedMotion::Locked | SharedMotion::DropSwitch => return (Decision::Done(stand), None),
        // A committed healer the shared checks stand or glide is in reach and restores (its
        // approach is a shared walk, B-440).
        SharedMotion::Stand { heading } => {
            let restoring = heals(world, body.id);
            return (
                Decision::Done(Plan {
                    heading,
                    restoring,
                    ..stand
                }),
                own(),
            );
        }
        SharedMotion::Glide { to, heading } => {
            let restoring = heals(world, body.id);
            let plan = glide_plan(stand, to, heading);
            return (Decision::Done(Plan { restoring, ..plan }), own());
        }
        SharedMotion::Cast {
            cast,
            glide,
            heading,
        } => {
            ws.casts.push((body.id, cast));
            let plan = glide.map_or(stand, |to| glide_plan(stand, to, heading));
            return (Decision::Done(plan), own());
        }
        SharedMotion::WindUp { target, glide } => {
            let at = world.entities.get(&target).map(|e| e.position);
            Some((at, glide))
        }
        SharedMotion::Walk(_) | SharedMotion::Order => None,
    };
    // A body whose stance cannot move (researched speed 0: an immobile unit) only stands; it
    // needs no route class and contact never moves it (`immovable`).
    if !body.mobile {
        return (Decision::Done(stand), Some(CleanroomMemory::default()));
    }
    let unit = match unit_of(world, ws, classes, body, policy) {
        Ok(unit) => Unit { ghost, ..unit },
        Err(error) => {
            ws.errors.push(error);
            return (faulted, None);
        }
    };
    let mut memory = unit.memory;
    let intent = match orders::intent_of(world, body.id) {
        Ok(intent) => intent,
        Err(error) => {
            ws.errors.push(error.into());
            return (faulted, None);
        }
    };
    if !matches!(intent, Intent::Pursue { .. }) {
        memory.place = None;
        memory.latched_wait = false;
    }
    let walk = match shared {
        SharedMotion::Walk(walk) => Some(walk),
        _ => None,
    };
    let result = order_decision(world, ws, (&unit, &mut memory), bodies, walk, intent);
    let decision = match result {
        Ok(decision) => decision,
        Err(error) => {
            ws.errors.push(error);
            return (faulted, None);
        }
    };
    let decision = match (wind_up, decision) {
        // A wind-up stops only a unit its order would move (A19-2 item 3): a unit anchored in
        // range keeps its anchor and mode through the swing. A unit stopped by its swing is an
        // attacker too: anchored on the swing's target, a hard body to its friends.
        (Some((at, glide)), Decision::Steer(_, base)) => {
            let base = Plan {
                mode: CleanroomMode::Attack,
                anchor: at,
                moving: false,
                ..base
            };
            Decision::Done(glide.map_or(base, |to| glide_plan(base, to, None)))
        }
        // An attacker in range glides on through its `Slowing` swing.
        (Some((_, Some(to))), Decision::Done(plan)) => Decision::Done(glide_plan(plan, to, None)),
        (None, Decision::Done(plan)) => Decision::Done(stopping_plan(world, ws, &unit, plan)),
        (_, decision) => decision,
    };
    (decision, Some(memory))
}

/// The movement phase's shared checks for `id` ([`SimWorld::shared_motion`]); a unit stranded on
/// ground no unit may stand on ([`relocate_misplaced`]) is held like an action-locked one.
fn shared_checks(
    world: &SimWorld,
    ws: &CleanroomWorkspace,
    id: EntityId,
) -> Result<SharedMotion, MovementInvariant> {
    if ws.stranded.binary_search(&id).is_ok() {
        return Ok(SharedMotion::Locked);
    }
    world.shared_motion(id)
}

/// `plan`, which stops the unit, with the glide its deceleration leaves it
/// (`SimWorld::stopping_glide`): inside its weapon's band for an attacker, a coast for a unit
/// whose order ended or waits. A unit that arrived, or a follower come to rest, braked into its
/// goal and rests there.
fn stopping_plan(world: &SimWorld, ws: &mut CleanroomWorkspace, unit: &Unit, plan: Plan) -> Plan {
    let rested = plan.arrived || matches!(plan.follow, FollowEdit::Rest(_));
    if unit.braking.is_none() || rested || plan.direct {
        return plan;
    }
    let attacking = (plan.mode == CleanroomMode::Attack)
        .then(|| {
            plan.retarget
                .or_else(|| intent::attack_target(world, unit.body.id))
        })
        .flatten();
    match world.stopping_glide(unit.body.id, attacking) {
        Ok(glide) => glide.map_or(plan, |to| glide_plan(plan, to, plan.heading)),
        Err(invariant) => {
            ws.invariants.push(invariant);
            plan
        }
    }
}

/// `plan`, as steering left it, with the glide of a unit that steering stops (it waits behind a
/// body, for a friend or in a trap, is boxed in, or finds its goal's area filled): a stance that
/// does not stop within a tick coasts to rest at its deceleration, as at every other stop.
fn steered_stop(world: &SimWorld, ws: &mut CleanroomWorkspace, plan: Plan) -> Plan {
    let coasts = plan.velocity == SimVec2::ZERO
        && plan.jump_toward.is_none()
        && world
            .entities
            .get(&plan.id)
            .is_some_and(|e| e.own_velocity != SimVec2::ZERO);
    if !coasts {
        return plan;
    }
    match world.stopping_glide(plan.id, None) {
        Ok(glide) => glide.map_or(plan, |to| glide_plan(plan, to, plan.heading)),
        Err(invariant) => {
            ws.invariants.push(invariant);
            plan
        }
    }
}

/// The standing plan every decision starts from, with the contact terrain of the unit's layer
/// and step class, and the unit's motion policy (`None` when its archetype cannot be resolved).
fn initial_plan(
    world: &SimWorld,
    ws: &CleanroomWorkspace,
    body: SnapshotBody,
    ghost: bool,
) -> (Plan, Option<MotionPolicy>) {
    let stand = Plan {
        id: body.id,
        class: body.class,
        velocity: SimVec2::ZERO,
        mode: CleanroomMode::Idle,
        moving: false,
        no_detour: false,
        anchor: None,
        hold: body.immovable,
        clearance: 0,
        arrived: false,
        follow: FollowEdit::Keep,
        retarget: None,
        field: None,
        terrain: GROUND_TERRAIN,
        routed: None,
        jump_toward: None,
        strafe: None,
        direct: false,
        heading: None,
        walk: None,
        end_order: false,
        ghost,
        origin: body.position,
        restoring: false,
        walks_up_to: None,
        stops_in: None,
        faulted: false,
        abandon: None,
    };
    let policy = world.entities.get(&body.id).and_then(|entity| {
        MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity).ok()
    });
    let stand = Plan {
        terrain: policy.map_or(GROUND_TERRAIN, |p| terrain_of(ws, p)),
        ..stand
    };
    (stand, policy)
}

/// The decision of the front order once no shared check settled the unit: a shared walk, else
/// the clean-room rules of its intent (a task leg, travel, pursuit, follow, or stand).
fn order_decision(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    (unit, memory): (&Unit, &mut CleanroomMemory),
    bodies: &[SnapshotBody],
    walk: Option<SharedWalk>,
    intent: Intent,
) -> Result<Decision, CleanroomError> {
    if let Some(walk) = walk {
        return walk_to(world, ws, unit, memory, walk);
    }
    match intent {
        Intent::Task { goal: Some(goal) } => {
            let walk = SharedWalk {
                point: goal,
                brake_short: Some(SimScalar::ZERO),
                kind: SharedWalkKind::TaskLeg,
            };
            walk_to(world, ws, unit, memory, walk)
        }
        Intent::Stand | Intent::Hold | Intent::Task { goal: None } | Intent::Cast => {
            Ok(Decision::Done(stand_plan(unit)))
        }
        Intent::TargetGone => Ok(Decision::Done(Plan {
            end_order: true,
            ..stand_plan(unit)
        })),
        Intent::Travel { kind, target } => travel(world, ws, unit, memory, kind, target),
        Intent::Pursue {
            target,
            position,
            band,
        } => pursue(world, ws, unit, memory, (target, position, band)),
        Intent::Follow { target } => follow(world, ws, (unit, memory), bodies, target),
    }
}

/// A plan that commits a glide the shared checks settled (A19-2): from the unit's tick-start
/// position to `to`, world units, past no locomotion limit; the hull asks for `heading`.
fn glide_plan(base: Plan, to: SimVec2, heading: Option<SimAngle>) -> Plan {
    Plan {
        velocity: to - base.origin,
        direct: true,
        heading,
        ..base
    }
}

/// Walks a unit to a point the shared rules chose (A19-3, A19-5, A19-8): alone, with no group
/// spot or arrival area, braking `brake_short` short of it (to rest at it for a task leg or a
/// last-seen walk; into a cast's reach, or not at all, for a cast approach). A task leg ends
/// within [`TASK_LEG_END`] of its goal, at the snapped point of an unreachable goal, or after
/// [`LEG_STALL_TICKS`] stalled; a last-seen walk ends as a move does; a cast approach ends when
/// the cast starts, which the shared checks decide once it is in reach, or here, as an attack on
/// an unreachable target does ([`approach`]), at the nearest reachable point or stalled before it.
fn walk_to(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    walk: SharedWalk,
) -> Result<Decision, CleanroomError> {
    let short = match walk.kind {
        SharedWalkKind::CastApproach => walk.brake_short.unwrap_or(SimScalar::ZERO),
        SharedWalkKind::TaskLeg | SharedWalkKind::LastSeen => SimScalar::ZERO,
    };
    let answer = match straight_short_of(ws, unit, walk.point, short) {
        Some(answer) => answer,
        None => final_approach(
            match walk.kind {
                SharedWalkKind::CastApproach => route_to_unit(ws, unit, walk.point)?,
                _ => route_to(ws, unit, Goal::fixed(walk.point), |_| {})?,
            },
            unit,
            walk.point,
        ),
    };
    let base = Plan {
        walk: Some(walk.kind),
        ..stand_plan(unit)
    };
    if embedded_too_long(ws, unit, answer.mode) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    let routed = !matches!(answer.mode, RouteMode::Embedded | RouteMode::NotReady);
    wait_out_barriers(ws, unit, memory, answer, walk.point);
    let stalled = memory.blocked > LEG_STALL_TICKS;
    // Out of reach from every point the unit can walk to: a cast in reach of the nearest one would
    // have begun on the way to it.
    let unreachable = walk.kind == SharedWalkKind::CastApproach && answer.snapped && routed;
    if unreachable && (stalled || answer.remaining <= TRAVEL_STOP) {
        return Ok(Decision::Done(end_cast(world, ws, base)));
    }
    let (end, stop) = match walk.kind {
        SharedWalkKind::CastApproach if unreachable => (false, SimScalar::ZERO),
        SharedWalkKind::TaskLeg => (answer.remaining <= TASK_LEG_END, SimScalar::ZERO),
        SharedWalkKind::LastSeen => (answer.remaining <= TRAVEL_STOP, TRAVEL_STOP),
        // A caster that stops within a tick runs at full speed into its reach.
        SharedWalkKind::CastApproach => {
            let brakes = walk.brake_short.filter(|_| unit.braking.is_some());
            (false, brakes.unwrap_or(SimScalar::ZERO))
        }
    };
    if end {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    if stalled && routed && walk.kind != SharedWalkKind::CastApproach {
        return Ok(Decision::Done(Plan {
            arrived: walk.kind == SharedWalkKind::LastSeen,
            end_order: walk.kind == SharedWalkKind::TaskLeg,
            ..base
        }));
    }
    if answer.remaining <= stop {
        return Ok(Decision::Done(base));
    }
    let want = want_speed(unit, answer.remaining, stop)?;
    let kind = match walk.kind {
        SharedWalkKind::LastSeen => TravelKind::Move,
        SharedWalkKind::TaskLeg | SharedWalkKind::CastApproach => TravelKind::Follow,
    };
    let steer_unit = SteerUnit {
        direction: answer.direction,
        want,
        remaining: answer.remaining,
        kind,
        goal: answer.goal,
        snapped: answer.snapped,
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    // A cliff jumper on a shared walk jumps as it does on a travel or pursuit (A18-5).
    Ok(Decision::Steer(steer_unit, with_jump(base, unit, &answer)))
}

/// `plan`, which stands at the nearest reachable point to a cast's target, ending that cast: its
/// target is left alone for a while, so a healer's autocast does not pick it again at once, and
/// the orders behind the cast go on. A cast at a point ends with `NoProgress`.
fn end_cast(world: &SimWorld, ws: &mut CleanroomWorkspace, plan: Plan) -> Plan {
    let front = world
        .entities
        .get(&plan.id)
        .and_then(|e| e.order_queue.front());
    if let Some(&UnitOrder::CastAbility {
        target_entity: Some(target),
        ..
    }) = front
    {
        return Plan {
            abandon: Some(target),
            ..plan
        };
    }
    ws.outcomes.push((plan.id, RouteOutcomeKind::NoProgress));
    Plan {
        end_order: true,
        ..plan
    }
}

/// How far the route's snap may move a shared walk's goal and still count as the lattice's
/// rounding rather than an unreachable goal (B-428): one diagonal of the route lattice's quarter
/// cell, rounded up to 3/8 world unit.
pub const LATTICE_SNAP_SLACK: SimScalar = milli(375);

/// The distance from a goal within [`LATTICE_SNAP_SLACK`] of its snapped point at which the walk
/// leaves the route and heads straight for the true goal (B-428), world units.
pub const FINAL_APPROACH: SimScalar = SimScalar::ONE;

/// B-428: the route's passable set is a lattice of quarter cells, so a goal the economy puts
/// exactly one terrain radius from a structure (`contact_goal`) or on an off-lattice point near
/// terrain has no passable lattice point at it and is snapped up to a lattice diagonal short.
/// The shipped walk reaches such a goal; so does this one: when the snap moved the goal by at
/// most [`LATTICE_SNAP_SLACK`] and the unit is within [`FINAL_APPROACH`] of the snapped point,
/// it heads straight for the true goal (contact's clamp keeps its disc out of the wall), and
/// the answer counts as unsnapped. A farther snap is an unreachable goal and is kept.
fn final_approach(answer: RouteAnswer, unit: &Unit, goal: SimVec2) -> RouteAnswer {
    let rounding = answer.snapped && length(answer.goal - goal) <= LATTICE_SNAP_SLACK;
    if !rounding || answer.remaining > FINAL_APPROACH {
        return answer;
    }
    let delta = goal - unit.body.position;
    RouteAnswer {
        direction: delta.normalize_or_zero(),
        remaining: length(delta),
        goal,
        snapped: false,
        mode: RouteMode::Straight,
        toward: goal,
    }
}

/// Counts a route answer for B-419 (A19-9): whether `unit` has now been embedded (its route
/// found no passable start) for more than [`EMBEDDED_PATIENCE_TICKS`] ticks in a row; its
/// route order then ends with `NoProgress`, reported once.
fn embedded_too_long(ws: &mut CleanroomWorkspace, unit: &Unit, mode: RouteMode) -> bool {
    let id = unit.body.id;
    if mode != RouteMode::Embedded {
        ws.embedded.remove(&id);
        return false;
    }
    let tick = ws.tick;
    let entry = ws.embedded.entry(id).or_insert((tick, 0));
    let count = if entry.0.wrapping_add(1) == tick || entry.0 == tick {
        entry.1.saturating_add(u16::from(entry.0 != tick))
    } else {
        1
    };
    *entry = (tick, count.max(1));
    if count > EMBEDDED_PATIENCE_TICKS {
        ws.embedded.remove(&id);
        ws.outcomes.push((id, RouteOutcomeKind::NoProgress));
        return true;
    }
    false
}

/// The unit record of `body`, or an error for a mover the pipeline does not build yet.
fn unit_of(
    world: &SimWorld,
    ws: &CleanroomWorkspace,
    classes: &RadiusClasses,
    body: SnapshotBody,
    policy: Option<MotionPolicy>,
) -> Result<Unit, CleanroomError> {
    let entity = world
        .entities
        .get(&body.id)
        .ok_or(CleanroomError::MissingArchetype(body.id))?;
    let policy = policy.ok_or(CleanroomError::MissingArchetype(body.id))?;
    let arch = world
        .catalog
        .get(entity.unit_type_id)
        .map_err(|_| CleanroomError::MissingArchetype(body.id))?;
    let jump = arch.capabilities.cliff_traversal.and_then(|t| t.jump);
    let layer =
        layer_of(ws, classes, policy, jump).ok_or(CleanroomError::NoRadiusClass(body.id))?;
    let stance = world
        .stance_research()
        .entity_motion(&world.catalog, entity, arch)?;
    Ok(Unit {
        body,
        layer,
        terrain: terrain_of(ws, policy),
        routed: match layer {
            Layer::Air => Some(CollisionClass::AIR),
            Layer::Ground { route, .. } => route
                .and_then(|index| ws.cliff_routes.get(index))
                .map(|route| route.movers),
        },
        max_speed: body.max_speed,
        braking: (stance.deceleration < stance.stance_speed).then_some(stance.deceleration),
        memory: entity.cleanroom,
        ordinal: entity.active_route_ordinal(),
        explicit: matches!(
            entity.order_queue.front(),
            Some(UnitOrder::AttackTarget {
                origin: AttackOrigin::Explicit,
                ..
            })
        ),
        ghost: false,
    })
}

/// The layer of a body with motion policy `policy` (A18-2): air, or the route layer of its
/// route class with its radius class there; `None` when its terrain radius is in no class.
fn layer_of(
    ws: &CleanroomWorkspace,
    classes: &RadiusClasses,
    policy: MotionPolicy,
    jump: Option<CliffJumpSpec>,
) -> Option<Layer> {
    if policy.layer == MovementLayer::Air {
        return Some(Layer::Air);
    }
    let (route, class) = if policy.route_class.is_ground() {
        (None, classes.class_of(policy.terrain)?)
    } else {
        let key = RouteKey::of(policy, jump);
        let index = ws.cliff_routes.iter().position(|r| r.key == key)?;
        let layer = &ws.cliff_routes.get(index)?.layer;
        (Some(index), layer.classes().class_of(policy.terrain)?)
    };
    Some(Layer::Ground {
        route,
        class,
        jumps: policy.jumps,
    })
}

/// The contact terrain index of a body with motion policy `policy`: the rectangle for air, the
/// walls of its step class for ground (ground's if a cliff walker's walls are not built, which
/// [`prepare_cliff_layers`] rules out for every living unit).
fn terrain_of(ws: &CleanroomWorkspace, policy: MotionPolicy) -> u8 {
    if policy.layer == MovementLayer::Air {
        return AIR_TERRAIN;
    }
    if policy.step_class.is_ground() {
        return GROUND_TERRAIN;
    }
    ws.cliff_walls
        .iter()
        .position(|(c, _)| *c == policy.step_class)
        .and_then(|i| u8::try_from(i).ok())
        .map_or(GROUND_TERRAIN, |i| GROUND_TERRAIN.saturating_add(1 + i))
}

/// Where a unit asks its route to (layer 1).
#[derive(Debug, Clone, Copy)]
struct Goal {
    /// The point, world units.
    at: SimVec2,
    /// The goal of the unit's group, whose field it follows, if any.
    group: Option<SimVec2>,
    /// Whether the point is where another unit stands now ([`RouteQuery::moving`]).
    moving: bool,
}

impl Goal {
    /// A point that stays where it is, for a unit alone.
    const fn fixed(at: SimVec2) -> Self {
        Self {
            at,
            group: None,
            moving: false,
        }
    }
}

/// The route answer for `unit` toward another unit at `at`, which may move.
fn route_to_unit(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    at: SimVec2,
) -> Result<RouteAnswer, CleanroomError> {
    let goal = Goal {
        moving: true,
        ..Goal::fixed(at)
    };
    route_to(ws, unit, goal, |_| {})
}

/// The route answer for `unit` toward `goal` (layer 1). An air body has no route (A18-2): the
/// goal is clamped into its domain and the direction is straight at it, the remaining distance
/// Euclidean. A ground body asks its route layer, following its group goal's field if given;
/// `members` visits the group members' positions if the query starts a field
/// ([`RouteLayer::route_with_members`]).
fn route_to(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    goal: Goal,
    members: impl FnOnce(&mut dyn FnMut(SimVec2)),
) -> Result<RouteAnswer, CleanroomError> {
    let (route, class) = match unit.layer {
        Layer::Air => return Ok(air_route(ws, unit, goal.at)),
        Layer::Ground {
            route: None, class, ..
        } => (
            ws.route.as_mut().ok_or(CleanroomError::MissingLayer)?,
            class,
        ),
        Layer::Ground {
            route: Some(index),
            class,
            ..
        } => (
            &mut ws
                .cliff_routes
                .get_mut(index)
                .ok_or(CleanroomError::MissingLayer)?
                .layer,
            class,
        ),
    };
    let query = RouteQuery {
        position: unit.body.position,
        class,
        goal: goal.at,
        group: goal.group.map(|goal| GroupGoal { goal, members: &[] }),
        moving: goal.moving,
    };
    Ok(route.route_with_members(unit.body.owner.0, &query, members)?)
}

/// An air body's route: straight at the goal clamped into the map shrunk by its radius
/// (`contact::clamp_into_rectangle`, the rule of the shared `clamp_into_domain`).
fn air_route(ws: &CleanroomWorkspace, unit: &Unit, goal: SimVec2) -> RouteAnswer {
    let (width, height) = ws.domain;
    let goal = contact::clamp_into_rectangle(goal, unit.body.radius, width, height);
    let delta = goal - unit.body.position;
    let remaining = length(delta);
    RouteAnswer {
        direction: delta.normalize_or_zero(),
        remaining,
        goal,
        snapped: false,
        mode: if remaining == SimScalar::ZERO {
            RouteMode::Stopped
        } else {
            RouteMode::Straight
        },
        toward: goal,
    }
}

/// The shortest distance a braking unit still plans to cover before its stop, world units.
const LAST_STEP: SimScalar = milli(5);

/// The speed a unit asks for `remaining` world units from its goal, which it stops `stop` short
/// of: its top speed, the prototype's arrival pad, and, for a stance that does not stop within
/// a tick, the speed its deceleration still stops from in the distance left (the Rust braking
/// rule, `braking_speed`; plan Amendment 12 (a): braking enters the desired speed). The braking
/// speed ends at [`LAST_STEP`], not at zero: a unit that lands
/// a rounding error short of its stop would otherwise ask for no speed and never arrive.
fn want_speed(
    unit: &Unit,
    remaining: SimScalar,
    stop: SimScalar,
) -> Result<SimScalar, CleanroomError> {
    let want = unit.max_speed.min(remaining - stop + ARRIVAL_SPEED_PAD);
    let Some(deceleration) = unit.braking else {
        return Ok(want);
    };
    let left = (remaining - stop).max(LAST_STEP);
    Ok(want.min(crate::movement::braking_speed(left, deceleration)?))
}

/// Forgets the stall of a unit whose way to `goal` a barrier shuts: it is not stuck, the way opens
/// when the barrier ends, so neither its order nor its task's leg may end for standing there.
fn wait_out_barriers(
    ws: &CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    answer: RouteAnswer,
    goal: SimVec2,
) {
    let body = (unit.body.id, unit.body.radius);
    let from = unit.body.position;
    if ws.barred.in_the_way(body, from, answer.direction, goal) {
        memory.blocked = 0;
    }
}

/// Travel to the unit's spot (prototype `think()` move branch and `goTo()`; steering follows in
/// phase two).
fn travel(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    kind: TravelKind,
    target: SimVec2,
) -> Result<Decision, CleanroomError> {
    let travel = memory.travel.filter(|t| t.ordinal == unit.ordinal);
    let goal = travel.map_or(target, |t| t.spot);
    let arrival = travel.map_or(SimScalar::ONE, |t| t.arrival);
    let group = memory.group;
    let of_group = Goal {
        group: Some(target),
        ..Goal::fixed(goal)
    };
    let answer = route_to(ws, unit, of_group, |push| {
        group_positions(world, unit, group, push);
    })?;
    let base = stand_plan(unit);
    // Friends that shut the way may open it again: a `Move` waits behind them, as long as its
    // patience lasts, and does not arrive there.
    let shut = kind == TravelKind::Move && shut_by_friends(ws, unit, goal, &answer)?;
    // A19-9: the first query of an order whose goal the component snap moved tells the player
    // (`Retargeted`).
    if answer.snapped
        && !shut
        && answer.mode != RouteMode::Embedded
        && ws.fresh.binary_search(&unit.body.id).is_ok()
    {
        ws.outcomes.push((
            unit.body.id,
            RouteOutcomeKind::Retargeted {
                requested: target,
                reachable: answer.goal,
            },
        ));
    }
    if embedded_too_long(ws, unit, answer.mode) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    if answer.remaining <= TRAVEL_STOP && !shut {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    wait_out_barriers(ws, unit, memory, answer, goal);
    let stalled = if answer.snapped { 12 } else { 25 };
    // Without a route yet the distance is as the crow flies, through any wall between.
    let routed = !matches!(answer.mode, RouteMode::Embedded | RouteMode::NotReady);
    if memory.blocked > stalled && answer.remaining < arrival && routed && !shut {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    // A way that ends short of its goal goes on to it as the crow flies.
    let left = answer.remaining + length(goal - answer.goal);
    // A barrier on the way ends by itself: the ticks a unit, or the queue behind it, waits for that
    // count no more against its patience than those it is stunned.
    let body = (unit.body.id, unit.body.radius);
    let barred = ws.barred.on_the_way(body, unit.body.position, goal, left);
    if kind == TravelKind::Move && routed && !barred && out_of_patience(ws, unit, memory, left) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    if answer.remaining <= TRAVEL_STOP {
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Wait,
            ..base
        }));
    }
    let want = want_speed(unit, answer.remaining, TRAVEL_STOP)?;
    let steer_unit = SteerUnit {
        direction: answer.direction,
        want,
        remaining: answer.remaining,
        kind,
        goal,
        spot: goal != target,
        snapped: answer.snapped,
        arrival,
        group: memory.group,
        sent_to: Some(target),
        target: None,
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    Ok(Decision::Steer(steer_unit, with_jump(base, unit, &answer)))
}

/// Counts a tick of `unit`'s `Move` with `left` world units of its way left: whether it has
/// now come no nearer for longer than its patience ([`super::patience`]); its order then ends with
/// `NoProgress`, reported once.
fn out_of_patience(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    left: SimScalar,
) -> bool {
    let progress = Progress::after(memory.progress, left);
    memory.progress = Some(progress);
    if progress.is_exhausted() {
        // Its way ends here: the rest of its group, held up like it, does not ask it for room. (It
        // would step aside for nothing and then walk back into the press: the plugged gap of
        // `crowd_edge_tests.rs`.)
        memory.arrived = true;
        ws.outcomes
            .push((unit.body.id, RouteOutcomeKind::NoProgress));
    }
    progress.is_exhausted()
}

/// Whether friends on Hold Position shut `unit`'s way to `goal`: its route ends short of the goal,
/// at a point beside such a friend that stands on the goal's side, and the unit would fit where it
/// is going. (A goal under a friend's body is no shut way: the unit arrives beside it.)
fn shut_by_friends(
    ws: &CleanroomWorkspace,
    unit: &Unit,
    goal: SimVec2,
    answer: &RouteAnswer,
) -> Result<bool, CleanroomError> {
    let Layer::Ground { route, class, .. } = unit.layer else {
        return Ok(false);
    };
    if !answer.snapped {
        return Ok(false);
    }
    let layer = match route {
        None => ws.route.as_ref(),
        Some(index) => ws.cliff_routes.get(index).map(|route| &route.layer),
    }
    .ok_or(CleanroomError::MissingLayer)?;
    let labels = layer.components(unit.body.owner.0, class)?;
    if labels.component(labels.grid().lattice().nearest_point(goal)) == 0 {
        return Ok(false);
    }
    let end = answer.goal;
    Ok(ws.holders.iter().any(|holder| {
        let to_holder = holder.stamp.centre - end;
        let beside = unit.body.radius + holder.stamp.radius + BESIDE_HOLDER;
        holder.owner == unit.body.owner
            && holder.routed_by(unit.body.owner, unit.routed)
            && to_holder.dot(goal - end) > SimScalar::ZERO
            && length(to_holder) <= beside
    }))
}

/// How far from a holder's edge, beyond touching, a way it shuts may end, world units: the route's
/// lattice is a quarter of a unit fine, so the last point before the holder lies up to two steps off.
const BESIDE_HOLDER: SimScalar = milli(500);

/// A travelling, pursuing or shared-walking cliff jumper's plan carries the route's look-ahead
/// point, toward which its jump may begin this tick (A18-5).
fn with_jump(plan: Plan, unit: &Unit, answer: &RouteAnswer) -> Plan {
    let jumps = matches!(unit.layer, Layer::Ground { jumps: true, .. });
    Plan {
        jump_toward: (jumps && answer.mode != RouteMode::Stopped).then_some(answer.toward),
        ..plan
    }
}

/// Visits the positions of the unit's route group members of its radius class (the channel
/// search's targets) in member order, or its own position alone if there are none.
fn group_positions(world: &SimWorld, unit: &Unit, group: u32, push: &mut dyn FnMut(SimVec2)) {
    let mut any = false;
    let unit_radius = match unit.layer {
        Layer::Ground { class, .. } => Some(class.radius()),
        Layer::Air => None,
    };
    let found = world
        .route_groups()
        .iter()
        .find(|g| g.id.0 == group && group != 0);
    if let Some(group) = found {
        for &(id, _) in &group.members {
            if let Some(entity) = world.entities.get(&id).filter(|e| e.is_alive()) {
                let same = world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|a| Some(entity.locomotion(a).terrain_radius) == unit_radius);
                if same {
                    push(entity.position);
                    any = true;
                }
            }
        }
    }
    if !any {
        push(unit.body.position);
    }
}

/// Pursue a target to weapon range (prototype `pursue()`; steering follows in phase two). A
/// melee unit that is not already anchored in range seeks a place in its engagement field.
fn pursue(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    (target, position, band): (EntityId, SimVec2, WeaponBand),
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let anchored = memory.mode == CleanroomMode::Attack;
    // The in-range test is the weapon's own band (B-443), so a unit stops on the first tick on
    // which its weapon can start.
    if let Some(strafe) = strafe_pass(world, unit, target, position)? {
        return strafe_run(ws, unit, memory, target, strafe);
    }
    let separation = length(position - unit.body.position);
    let in_range = (band.nearest..=band.reach).contains(&separation);
    // No flyer seeks a melee engagement field, whose grid is stamped from ground belief (A18-2);
    // a melee flyer pursues directly.
    if band.melee && !(in_range && anchored) && !unit.is_air() {
        return seek(world, ws, unit, memory, (target, position, band));
    }
    if in_range {
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Attack,
            anchor: Some(position),
            ..base
        }));
    }
    // A ranged unit without an opening on its firing ring stands behind those that fire.
    let stands = ws.ring_duties.get(&unit.body.id) == Some(&Duty::Stand);
    approach(world, ws, unit, memory, (target, position, band), stands)
}

/// Route toward `target` (a ranged pursuit, or a melee unit queueing without a place). A target
/// no way leads into reach of is given up ([`give_up`]): an acquired one at once, so an
/// attack-move passes it by; an explicit one at the nearest reachable point (B-360's rule, plan
/// `2026-12-11-unreachable-attack-target` D-1), which the player is told of once
/// (`Retargeted`, A19-9), or behind the friends that already stand there.
fn approach(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    (target, position, band): (EntityId, SimVec2, WeaponBand),
    no_detour: bool,
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let answer = match straight_short_of(ws, unit, position, band.reach) {
        Some(answer) => answer,
        None => route_to_unit(ws, unit, position)?,
    };
    if embedded_too_long(ws, unit, answer.mode) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    wait_out_barriers(ws, unit, memory, answer, position);
    let embedded = answer.mode == RouteMode::Embedded;
    let unreachable = answer.snapped && !embedded && length(answer.goal - position) > band.reach;
    let mut stop = PURSUIT_STOP;
    if unreachable {
        // The clamp may hold a body a few 1/64 units off a snapped point beside a wall.
        stop = TRAVEL_STOP;
        if !unit.explicit {
            return give_up(world, ws, unit, memory, target);
        }
        if !memory.latched_wait {
            ws.outcomes.push((
                unit.body.id,
                RouteOutcomeKind::Retargeted {
                    requested: position,
                    reachable: answer.goal,
                },
            ));
        }
        // A tick spent waiting behind a friend counts as a stalled one (the contact phase takes
        // two off for every unit that does not move).
        if memory.mode == CleanroomMode::Wait && answer.remaining <= intent::QUEUE_KEPT {
            memory.blocked = memory.blocked.saturating_add(3);
        }
        if memory.blocked > LEG_STALL_TICKS {
            return give_up(world, ws, unit, memory, target);
        }
    }
    memory.latched_wait = unreachable;
    if answer.remaining <= stop && !embedded {
        if unreachable {
            return give_up(world, ws, unit, memory, target);
        }
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Wait,
            ..base
        }));
    }
    let mut want = want_speed(unit, answer.remaining, stop)?;
    let way = match ws.ring_duties.get(&unit.body.id) {
        Some(Duty::Go(way)) if answer.mode == RouteMode::Straight => Some(way),
        _ => None,
    };
    let (direction, remaining, goal) =
        way.map_or((answer.direction, answer.remaining, position), |way| {
            want = want.min(way.leg.max(LAST_STEP));
            let offset = way.toward - unit.body.position;
            (
                normalize_or_fallback(offset, unit.body.id.0),
                way.remaining,
                way.place,
            )
        });
    let steer_unit = SteerUnit {
        direction,
        want,
        remaining,
        kind: TravelKind::Pursuit,
        goal,
        target: Some(target),
        no_detour,
        ..steer_unit(unit)
    };
    memory.intent_direction = direction;
    memory.want_speed = want;
    let heading = no_detour.then(|| heading_to(world, unit, target)).flatten();
    let queued = Plan {
        no_detour,
        heading,
        ..base
    };
    let plan = with_jump(queued, unit, &answer);
    Ok(Decision::Steer(steer_unit, plan))
}

/// The direction from `unit` to its enemy `target`: a unit that waits for a place faces it. (One
/// that walks turns to its step.)
fn heading_to(world: &SimWorld, unit: &Unit, target: EntityId) -> Option<SimAngle> {
    let offset = world.entities.get(&target)?.position - unit.body.position;
    (offset != SimVec2::ZERO).then(|| SimAngle::atan2(offset.y, offset.x))
}

/// Gives up the attack on `target` and goes on with the travel order behind it on the same tick
/// (an attack-mover among several enemies it cannot reach would otherwise stand, acquiring one
/// after the other); a unit with no such order stands.
fn give_up(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    target: EntityId,
) -> Result<Decision, CleanroomError> {
    memory.latched_wait = false;
    let next = world
        .entities
        .get(&unit.body.id)
        .and_then(|e| e.order_queue.get(1));
    let decision = match next {
        Some(&UnitOrder::AttackMove { target: goal }) => {
            travel(world, ws, unit, memory, TravelKind::AttackMove, goal)?
        }
        Some(&UnitOrder::Move { target: goal }) => {
            travel(world, ws, unit, memory, TravelKind::Move, goal)?
        }
        _ => Decision::Done(stand_plan(unit)),
    };
    let abandoning = |plan: Plan| Plan {
        abandon: Some(target),
        ..plan
    };
    Ok(match decision {
        Decision::Done(plan) => Decision::Done(abandoning(plan)),
        Decision::Steer(steer, plan) => Decision::Steer(steer, abandoning(plan)),
    })
}

/// The straight way of `unit` towards `goal`, when its disc fits, on its player's belief, all the
/// way to `short` world units before it; `None` when it stands that near already or the way is
/// not clear. For a goal the unit need not reach (a target of its weapon, a cast or a follow):
/// it may be no ground a disc fits on (a structure, a unit on Hold Position), and the route's
/// snapped goal then lies beside it, off the line.
fn straight_short_of(
    ws: &CleanroomWorkspace,
    unit: &Unit,
    goal: SimVec2,
    short: SimScalar,
) -> Option<RouteAnswer> {
    let Layer::Ground { route, class, .. } = unit.layer else {
        return None;
    };
    let layer = match route {
        None => ws.route.as_ref()?,
        Some(index) => &ws.cliff_routes.get(index)?.layer,
    };
    let walls = layer.walls(unit.body.owner.0).ok()?;
    let from = unit.body.position;
    let delta = goal - from;
    let remaining = length(delta);
    if remaining <= short {
        return None;
    }
    let direction = delta.normalize_or_zero();
    let near = from + direction * (remaining - short);
    (sphere_trace(walls, from, near, class.clearance()) == Trace::Clear).then_some(RouteAnswer {
        direction,
        remaining,
        goal,
        snapped: false,
        mode: RouteMode::Straight,
        toward: goal,
    })
}

/// The goal of a strafing pursuer this tick and its pass memory after it (the shared
/// [`crate::movement::strafe`] rule, B-229), or `None` when the weapon against `target` has no
/// strafe. Reads tick-start positions only; the memory is written back with the decision.
fn strafe_pass(
    world: &SimWorld,
    unit: &Unit,
    target: EntityId,
    target_at: SimVec2,
) -> Result<Option<(SimVec2, StrafeExit)>, CleanroomError> {
    let id = unit.body.id;
    let (Some(actor), Some(other)) = (world.entities.get(&id), world.entities.get(&target)) else {
        return Ok(None);
    };
    let Some((spec, target_radius)) = world
        .strafe_against(id, actor, other)
        .map_err(|_| CleanroomError::MissingArchetype(id))?
    else {
        return Ok(None);
    };
    let tick = crate::movement::strafe::StrafeTick {
        position: unit.body.position,
        heading: actor.heading,
        radius: unit.body.radius,
        target_at,
        target_radius,
        step: unit.max_speed,
    };
    let mut memory = actor.movement;
    let (width, height) = (
        SimScalar::from_num(world.map.width()),
        SimScalar::from_num(world.map.height()),
    );
    let radius = unit.body.radius;
    let goal = crate::movement::strafe::strafe_goal(spec, tick, &mut memory, |point| {
        contact::clamp_into_rectangle(point, radius, width, height)
    })?;
    Ok(Some((goal, StrafeExit(memory.strafe_exit))))
}

/// A strafing pursuer flies its pass's goal at top speed and never anchors (A18-2; the shared
/// pass rule, plan `2026-12-03-movement-work-on-solver` D-S2).
fn strafe_run(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    target: EntityId,
    (goal, strafe): (SimVec2, StrafeExit),
) -> Result<Decision, CleanroomError> {
    let base = Plan {
        strafe: Some(strafe),
        ..stand_plan(unit)
    };
    let answer = route_to(ws, unit, Goal::fixed(goal), |_| {})?;
    if answer.remaining == SimScalar::ZERO {
        return Ok(Decision::Done(base));
    }
    let want = unit.max_speed;
    let steer_unit = SteerUnit {
        direction: answer.direction,
        want,
        remaining: answer.remaining,
        kind: TravelKind::Pursuit,
        goal: answer.goal,
        target: Some(target),
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    Ok(Decision::Steer(steer_unit, with_jump(base, unit, &answer)))
}

/// What a unit without a striking place does whatever the reason it has none: it strikes a target
/// its weapon already reaches (one across a cliff's edge has no place on this side); else it
/// queues, which walks it straight at its target as far as no body stands in its way, so a unit
/// with an open way to its target never stands and watches it. One with a standing place waits
/// there, unless a cliff or a wall keeps the target from it (the field knows terrain only inside
/// its window): then it walks its route.
fn past_terrain(
    ws: &CleanroomWorkspace,
    unit: &Unit,
    (target, position, band): (EntityId, SimVec2, WeaponBand),
    sought: SeekOutcome,
) -> SeekOutcome {
    let in_reach = length(position - unit.body.position) <= band.reach;
    // A standing row behind the front one is a place to wait in, not to strike from.
    let standing = match &sought {
        SeekOutcome::Walk { place, .. } => place.1 > 0,
        SeekOutcome::Wait { .. } => true,
        SeekOutcome::Anchor(_) | SeekOutcome::Queue => false,
    };
    if sought == SeekOutcome::Queue && in_reach {
        SeekOutcome::Anchor(target)
    } else if standing && !in_reach && straight_short_of(ws, unit, position, band.reach).is_none() {
        SeekOutcome::Queue
    } else {
        sought
    }
}

/// A melee unit's decision from its engagement field ([`intent::seek`]).
fn seek(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    (target, position, band): (EntityId, SimVec2, WeaponBand),
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let entity = world.entities.get(&unit.body.id);
    let explicit = matches!(
        entity.and_then(|e| e.order_queue.front()),
        Some(UnitOrder::AttackTarget {
            origin: AttackOrigin::Explicit,
            ..
        })
    );
    // A25-3 (B-435): while the leash's abandonment of a target lasts, the unit seeks round its
    // own target only, so no field hands it a place on the target it gave up.
    let abandoning = entity.is_some_and(|e| e.movement.abandoned_target.is_some());
    // The shared field of acquired targets holds units only (`intent::field_targets`): a
    // structure is none, so its attackers share a field round it.
    let structure = world.map.structures().contains_key(&target);
    let unit_type = world
        .entities
        .get(&unit.body.id)
        .map(|e| e.unit_type_id)
        .ok_or(CleanroomError::MissingArchetype(unit.body.id))?;
    let seek_unit = SeekUnit {
        body: unit.body,
        unit_type,
        range: band.range,
        max_speed: unit.max_speed,
        previous: memory.mode,
        blocked: memory.blocked,
    };
    let seek_target = SeekTarget {
        id: target,
        radius: band.reach - unit.body.radius - band.range,
        own_field: explicit || abandoning || structure,
    };
    let sought = intent::seek(&mut ws.engagement, world, &seek_unit, &seek_target)?;
    let outcome = past_terrain(ws, unit, (target, position, band), sought);
    match outcome {
        SeekOutcome::Anchor(place_target) => {
            let at = world
                .entities
                .get(&place_target)
                .map_or(position, |e| e.position);
            Ok(Decision::Done(Plan {
                mode: CleanroomMode::Attack,
                anchor: Some(at),
                retarget: Some(place_target),
                ..base
            }))
        }
        SeekOutcome::Wait {
            target: place_target,
            reset_stall,
        } => {
            if reset_stall {
                memory.blocked = 0;
            }
            Ok(Decision::Done(Plan {
                mode: CleanroomMode::Wait,
                retarget: Some(place_target),
                heading: heading_to(world, unit, place_target),
                ..base
            }))
        }
        SeekOutcome::Walk {
            target: place_target,
            direction,
            remaining,
            goal,
            key,
            place,
        } => {
            memory.place = Some(AssignedPlace {
                target: place_target,
                index: place.0,
                row: place.1,
            });
            let want = want_speed(unit, remaining, SimScalar::ZERO)?;
            let steer_unit = SteerUnit {
                direction,
                want,
                remaining,
                kind: TravelKind::Pursuit,
                goal,
                target: Some(place_target),
                field_guided: true,
                to_stand: place.1 > 0,
                ..steer_unit(unit)
            };
            memory.intent_direction = direction;
            memory.want_speed = want;
            let plan = Plan {
                retarget: Some(place_target),
                field: Some(key),
                heading: heading_to(world, unit, place_target),
                ..base
            };
            Ok(Decision::Steer(steer_unit, plan))
        }
        SeekOutcome::Queue => {
            memory.place = None;
            approach(world, ws, unit, memory, (target, position, band), true)
        }
    }
}

/// How far round a follower the bodies it may join the rest of are looked for, beyond its own
/// radius (prototype `r + 2.2`; it covers the largest catalog radius plus the touch margin).
const FOLLOW_JOIN_SCAN: SimScalar = milli(2200);

/// Follow `target` (WP-C6; plan Amendment 11 (b) item 5 and (c), the Rust follow order of plan
/// `2026-11-26-follow-order` D-3 to D-5): the follow ends when the target is gone, hidden, or
/// another player's unit the follower's player does not see; a rest is kept while the target
/// stands within `follow_range_slop` of its anchor; the follower comes to rest when it touches
/// the target (both radii plus `ARRIVAL_TOUCH_MARGIN`) or a follower of its collision class
/// resting on the same target (inheriting the lowest id's anchor), or when its route reaches
/// the nearest reachable point; otherwise it travels to the target's tick-start position, no
/// group, no spot. Fog's last-seen walk (D-5, B-195) is WP-C7's with the attack order's.
fn follow(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    (unit, memory): (&Unit, &mut CleanroomMemory),
    bodies: &[SnapshotBody],
    target: EntityId,
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let end = Decision::Done(Plan {
        follow: FollowEdit::End,
        ..base
    });
    let entity = world
        .entities
        .get(&unit.body.id)
        .ok_or(CleanroomError::MissingArchetype(unit.body.id))?;
    let Some(followed) = world.followable(target) else {
        return Ok(end);
    };
    if world.never_seen(entity, followed) {
        return Ok(end);
    }
    let rest = |anchor| {
        Decision::Done(Plan {
            follow: FollowEdit::Rest(anchor),
            ..base
        })
    };
    let target_at = followed.position;
    if let Some(anchor) = entity.movement.follow_rest {
        let slop = world.catalog.movement_rules().follow_range_slop();
        if length(target_at - anchor) <= slop {
            return Ok(rest(anchor));
        }
    }
    let target_radius = world
        .catalog
        .get(followed.unit_type_id)
        .map_err(|_| CleanroomError::MissingArchetype(target))?
        .collision_radius;
    let touch = unit.body.radius + target_radius + ARRIVAL_TOUCH_MARGIN;
    if length(target_at - unit.body.position) <= touch {
        return Ok(rest(target_at));
    }
    if let Some(anchor) = joined_rest(world, ws, unit, bodies, target) {
        return Ok(rest(anchor));
    }
    let answer = match straight_short_of(ws, unit, target_at, touch) {
        Some(answer) => answer,
        None => route_to_unit(ws, unit, target_at)?,
    };
    if embedded_too_long(ws, unit, answer.mode) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    if answer.remaining <= TRAVEL_STOP {
        return Ok(rest(target_at));
    }
    let want = want_speed(unit, answer.remaining, TRAVEL_STOP)?;
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    let steer_unit = SteerUnit {
        direction: answer.direction,
        want,
        remaining: answer.remaining,
        kind: TravelKind::Follow,
        goal: target_at,
        snapped: answer.snapped,
        ..steer_unit(unit)
    };
    Ok(Decision::Steer(
        steer_unit,
        Plan {
            follow: FollowEdit::Resume,
            ..base
        },
    ))
}

/// The anchor of the rest `unit` joins (plan `2026-11-26-follow-order` D-4 rule 2): a tick-start
/// body of its collision class that rests on `target` ([`SimWorld::resting_on`]) and that it
/// touches within the arrival margin; the lowest id's when several.
fn joined_rest(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    bodies: &[SnapshotBody],
    target: EntityId,
) -> Option<SimVec2> {
    ws.grid.query(
        unit.body.position,
        unit.body.radius + FOLLOW_JOIN_SCAN,
        &mut ws.scratch,
    );
    let mut joined: Option<(EntityId, SimVec2)> = None;
    for &index in &ws.scratch {
        let Some(other) = bodies.get(index as usize) else {
            continue;
        };
        if other.id == unit.body.id || other.class != unit.body.class {
            continue;
        }
        let reach = unit.body.radius + other.radius + ARRIVAL_TOUCH_MARGIN;
        if length(other.position - unit.body.position) > reach {
            continue;
        }
        let rest = world
            .entities
            .get(&other.id)
            .and_then(|e| world.resting_on(e))
            .filter(|rest| rest.target == target);
        if let Some(rest) = rest {
            if joined.is_none_or(|(id, _)| other.id < id) {
                joined = Some((other.id, rest.anchor));
            }
        }
    }
    joined.map(|(_, anchor)| anchor)
}

fn stand_plan(unit: &Unit) -> Plan {
    Plan {
        id: unit.body.id,
        class: unit.body.class,
        velocity: SimVec2::ZERO,
        mode: CleanroomMode::Idle,
        moving: false,
        no_detour: false,
        anchor: None,
        hold: unit.body.immovable,
        clearance: unit.clearance(),
        arrived: false,
        follow: FollowEdit::Keep,
        retarget: None,
        field: None,
        terrain: unit.terrain,
        routed: unit.routed,
        jump_toward: None,
        strafe: None,
        direct: false,
        heading: None,
        walk: None,
        end_order: false,
        ghost: unit.ghost,
        origin: unit.body.position,
        restoring: false,
        walks_up_to: None,
        stops_in: None,
        faulted: false,
        abandon: None,
    }
}

/// The steering inputs every travel shares; callers set the route's answer.
fn steer_unit(unit: &Unit) -> SteerUnit {
    SteerUnit {
        id: unit.body.id,
        owner: unit.body.owner,
        class: unit.body.class,
        position: unit.body.position,
        radius: unit.body.radius,
        push_priority: unit.body.push_priority,
        clearance: unit.clearance(),
        max_speed: unit.max_speed,
        direction: SimVec2::X_AXIS,
        want: SimScalar::ZERO,
        remaining: SimScalar::ZERO,
        no_detour: false,
        target: None,
        kind: TravelKind::Move,
        goal: unit.body.position,
        spot: false,
        snapped: false,
        arrival: SimScalar::ONE,
        group: 0,
        sent_to: None,
        ordinal: unit.ordinal,
        field_guided: false,
        to_stand: false,
    }
}

/// The true walls of the contact terrain `terrain` (`Plan::terrain`); `None` for the air.
fn walls_of<'a>(
    ground: Option<&'a TrueWalls>,
    cliffs: &'a [(TerrainClass, TrueWalls)],
    terrain: u8,
) -> Result<Option<&'a WallDistanceField>, CleanroomError> {
    let walls = match terrain {
        AIR_TERRAIN => return Ok(None),
        GROUND_TERRAIN => ground,
        cliff => cliffs
            .get(usize::from(cliff - GROUND_TERRAIN - 1))
            .map(|(_, walls)| walls),
    };
    let walls = walls.ok_or(CleanroomError::MissingLayer)?;
    Ok(Some(&walls.field))
}

/// The rules of crossing ways out of the catalog's.
fn crossing_params(rules: CleanroomRules) -> CrossingParams {
    CrossingParams {
        least_angle: rules.crossing_least_angle(),
        ahead: rules.crossing_ahead(),
        least_ticks: SimScalar::from_i32(i32::from(rules.crossing_least_ticks())),
        lean: rules.crossing_lean(),
    }
}

/// Finds the neighbours, runs layer 3 and turns its outcome into a plan.
fn run_steer(
    ws: &mut CleanroomWorkspace,
    snapshot: &CleanroomSnapshot,
    params: SteerParams,
    unit: &SteerUnit,
    memory: &mut CleanroomMemory,
    base: Plan,
) -> Result<Plan, CleanroomError> {
    ws.neighbours.clear();
    // Owner answer Q0267: a moving flyer has no contact rules, so it steers round nobody.
    if base.terrain != AIR_TERRAIN {
        let reach = steer::scan_radius(unit.radius, params);
        ws.grid.query(unit.position, reach, &mut ws.scratch);
        for &index in &ws.scratch {
            if let Some(&body) = snapshot.bodies().get(index as usize) {
                let routed = |h: &Holder| h.routed_by(unit.owner, base.routed);
                let known = body.holding
                    && ws
                        .holders
                        .binary_search_by_key(&body.id, |h| h.stamp.id)
                        .is_ok_and(|i| ws.holders.get(i).is_some_and(routed));
                // Steering leaves holders to the route, but one the route does not know (unseen, or
                // still gliding) is a hard body in the way like any other.
                ws.neighbours.push(if body.holding && !known {
                    SnapshotBody {
                        holding: false,
                        mode: CleanroomMode::Attack,
                        ..body
                    }
                } else {
                    body
                });
            }
        }
        ws.barred.add_neighbours(unit, &mut ws.neighbours);
    }
    let walls = walls_of(ws.walls.as_ref(), &ws.cliff_walls, base.terrain)?;
    let terrain = Terrain {
        walls,
        field: base
            .field
            .and_then(|key| ws.engagement.field_for(&key, unit.id)),
    };
    let outcome = steer::steer(unit, memory, &ws.neighbours, terrain, params, &mut ws.arcs)?;
    Ok(match outcome {
        SteerOutcome::Move(velocity) => Plan {
            velocity,
            mode: CleanroomMode::Move,
            moving: unit.want > SimScalar::ZERO,
            no_detour: unit.no_detour,
            walks_up_to: matches!(unit.kind, TravelKind::Pursuit | TravelKind::Follow)
                .then_some(unit.goal),
            stops_in: matches!(unit.kind, TravelKind::Move | TravelKind::AttackMove)
                .then_some(unit.remaining),
            ..base
        },
        SteerOutcome::Arrive => Plan {
            arrived: true,
            ..base
        },
        SteerOutcome::Wait => Plan {
            mode: CleanroomMode::Wait,
            ..base
        },
    })
}

/// Writes the decision into the unit's memory and ends an arrived order.
/// Returns the target of an attack it gave up: leashed, or unreachable.
fn finish_memory(
    world: &mut SimWorld,
    id: EntityId,
    memory: &mut CleanroomMemory,
    plan: &Plan,
) -> Option<EntityId> {
    memory.mode = plan.mode;
    if plan.mode != CleanroomMode::Move {
        memory.side = None;
        memory.side_ticks_left = 0;
        memory.episode = None;
        memory.intent_direction = SimVec2::ZERO;
        memory.want_speed = SimScalar::ZERO;
    }
    let leash = world.catalog.movement_rules().acquire_leash_radius();
    if plan.end_order {
        // A cast that was to place a structure and cannot be walked into range says so.
        world.report_unreached_placement(id);
    }
    let entity = world.entities.get_mut(&id)?;
    if let Some(target) = plan.retarget {
        take_place_target(entity, target);
    }
    let mut abandoned = end_leashed_chase(entity, leash);
    if let Some(target) = plan.abandon.filter(|_| abandoned.is_none()) {
        abandon_attack(entity, target);
        abandoned = Some(target);
    }
    if abandoned.is_some() {
        memory.place = None;
    }
    // Stop ends at once: the unit stands with no order.
    if matches!(entity.order_queue.front(), Some(UnitOrder::Stop)) {
        entity.order_queue.pop_front();
    }
    apply_follow(entity, plan.follow);
    if let Some(StrafeExit(exit)) = plan.strafe {
        entity.movement.strafe_exit = exit;
    }
    if plan.end_order {
        end_route_order(entity, memory);
    } else if plan.arrived && plan.walk.is_some() {
        end_walk(entity, memory, plan.walk);
    } else if plan.arrived {
        if matches!(
            entity.order_queue.front(),
            Some(UnitOrder::Move { .. } | UnitOrder::AttackMove { .. })
        ) {
            entity.order_queue.pop_front();
            memory.arrived = true;
        }
        memory.blocked = 0;
        memory.travel = None;
        memory.progress = None;
    }
    entity.cleanroom = *memory;
    abandoned
}

/// Ends a shared walk that arrived (A19-3, A19-8): a task leg clears `task.goal` (movement ends
/// a task's leg, never the task: the economy decides what comes next, as the shipped
/// `MotionProposal::commit` does); a last-seen walk ends its attack or follow order, which
/// takes its `current_target` along (B-195, B-295). A cast approach never arrives.
fn end_walk(
    entity: &mut crate::Entity,
    memory: &mut CleanroomMemory,
    walk: Option<SharedWalkKind>,
) {
    memory.blocked = 0;
    match walk {
        Some(SharedWalkKind::TaskLeg) => {
            if entity.has_task_order() {
                entity.task.goal = None;
            }
        }
        Some(SharedWalkKind::LastSeen) => match entity.order_queue.front() {
            Some(UnitOrder::AttackTarget { .. }) => {
                entity.order_queue.pop_front();
                entity.current_target = None;
                entity.movement.restart();
            }
            Some(UnitOrder::Follow { .. }) => {
                entity.order_queue.pop_front();
                entity.movement.restart();
            }
            _ => {}
        },
        Some(SharedWalkKind::CastApproach) | None => {}
    }
}

/// Ends the front route order of a unit that made no progress (A19-9, B-419: embedded too long, or
/// a `Move` out of patience;
/// the outcome was pushed by the decision), an attack whose target is gone (B-429), or the leg
/// of a task that stalled or could not be reached (A19-3): a task keeps its order and loses its
/// leg; any other order is dropped, an attack with its `current_target`.
fn end_route_order(entity: &mut crate::Entity, memory: &mut CleanroomMemory) {
    memory.blocked = 0;
    memory.travel = None;
    memory.progress = None;
    if entity.has_task_order() {
        entity.task.goal = None;
        return;
    }
    if let Some(UnitOrder::AttackTarget { .. }) = entity.order_queue.pop_front() {
        entity.current_target = None;
    }
    entity.movement.restart();
}

/// The locomotion limits of `id` this tick: its stance's acceleration and deceleration with
/// the owner's research (`None` where instant, at or above the stance's speed, as
/// `MotionEntry` reads them), its lateral rate and hull rate.
fn limits_of(world: &SimWorld, id: EntityId) -> Result<Limits, CleanroomError> {
    let entity = world
        .entities
        .get(&id)
        .ok_or(CleanroomError::MissingArchetype(id))?;
    let arch = world
        .catalog
        .get(entity.unit_type_id)
        .map_err(|_| CleanroomError::MissingArchetype(id))?;
    let stance = world
        .stance_research()
        .entity_motion(&world.catalog, entity, arch)?;
    let loco = entity.locomotion(arch);
    Ok(Limits {
        acceleration: (stance.acceleration < stance.stance_speed).then_some(stance.acceleration),
        deceleration: (stance.deceleration < stance.stance_speed).then_some(stance.deceleration),
        lateral: loco.lateral_acceleration,
        turn_rate: loco.turn_rate.raw(),
        turn_before_move: loco.turn_before_move,
    })
}

/// Applies a follow decision to the follower's order and rest (D-4, D-5): a rest with an order
/// queued behind the follow ends it, as an ended follow does; the movement memory starts afresh
/// then, as the Rust follow's `end_follow`.
fn apply_follow(entity: &mut crate::Entity, edit: FollowEdit) {
    let follows = matches!(entity.order_queue.front(), Some(UnitOrder::Follow { .. }));
    match edit {
        FollowEdit::Keep => {}
        FollowEdit::Resume => entity.movement.follow_rest = None,
        FollowEdit::Rest(anchor) if entity.order_queue.len() <= 1 => {
            entity.movement.follow_rest = Some(anchor);
        }
        FollowEdit::Rest(_) | FollowEdit::End => {
            if follows {
                entity.order_queue.pop_front();
            }
            entity.movement.restart();
        }
    }
}

/// A melee unit's attack order takes the target its place belongs to (CR-§3.2: "a melee unit's
/// actual target is the one its assigned place belongs to"); the order's origin is kept.
fn take_place_target(entity: &mut crate::Entity, target: EntityId) {
    if let Some(UnitOrder::AttackTarget { target: held, .. }) = entity.order_queue.front_mut() {
        if *held != target {
            *held = target;
            entity.weapon_target = None;
        }
        entity.current_target = Some(target);
    }
}

/// Ends an acquired chase that went beyond the leash (`pursuit.acquire_leash_radius` from where
/// it began; CR-§3.2 "Auto-acquired chases end 21 units from where they began") and returns the
/// target it leaves alone.
fn end_leashed_chase(entity: &mut crate::Entity, leash: SimScalar) -> Option<EntityId> {
    let Some(&UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Acquired,
    }) = entity.order_queue.front()
    else {
        entity.movement.leash_origin = None;
        return None;
    };
    let start = *entity.movement.leash_origin.get_or_insert(entity.position);
    if length(entity.position - start) <= leash {
        return None;
    }
    abandon_attack(entity, target);
    Some(target)
}

/// Drops the front attack on `target` and leaves the target alone for a while, as the other
/// pipelines' pursuit does: acquisition passes over it, so an attack-move goes on.
fn abandon_attack(entity: &mut crate::Entity, target: EntityId) {
    entity.order_queue.pop_front();
    entity.current_target = None;
    entity.weapon_target = None;
    entity.movement.leash_origin = None;
    entity.movement.abandoned_target = Some(target);
    entity.movement.abandoned_ticks = ABANDONED_TARGET_TICKS;
}

/// Passes the plan's velocity through the body's limits, turns the hull, integrates and records
/// the contact body. A unit not moving stands at once (its plan's velocity is zero; prototype
/// `locomote()` and the Rust `MotionProposal::finish`).
fn integrate(world: &mut SimWorld, ws: &mut CleanroomWorkspace, plan: &Plan) {
    if plan.faulted {
        return;
    }
    let committed = if plan.direct {
        limits::Committed {
            velocity: plan.velocity,
            facing: plan.heading,
        }
    } else if plan.mode == CleanroomMode::Move && plan.velocity != SimVec2::ZERO {
        let (previous, heading) = world
            .entities
            .get(&plan.id)
            .map_or((SimVec2::ZERO, SimAngle::ZERO), |e| {
                (e.own_velocity, e.heading)
            });
        limits_of(world, plan.id)
            .and_then(|l| {
                Ok(limits::commit_velocity(
                    previous,
                    plan.velocity,
                    heading,
                    l,
                )?)
            })
            .unwrap_or_else(|error| {
                ws.errors.push(error);
                limits::Committed {
                    velocity: SimVec2::ZERO,
                    facing: None,
                }
            })
    } else {
        limits::Committed {
            velocity: SimVec2::ZERO,
            facing: plan.heading,
        }
    };
    let tick = world.current_tick;
    let hull = hull_rules(world.catalog.movement_rules().cleanroom());
    let Some(entity) = world.entities.get_mut(&plan.id) else {
        return;
    };
    // A jumper that left the ground this tick is no body until it lands (A18-5).
    if !entity.takes_part_in_movement() {
        return;
    }
    let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
        return;
    };
    // A cast this tick may have moved the unit already; its tick-start position stays where it
    // stood (the success edit), and contact starts from where it is now.
    let previous = entity.position;
    let moved = commit_own_motion(entity, arch, plan, committed, hull);
    ws.errors.extend(moved.err().map(CleanroomError::from));
    let class = ws
        .route
        .as_ref()
        .and_then(|r| r.classes().class_of(entity.locomotion(arch).terrain_radius));
    // A19-7: a creep-bound body's contact correction is held to creep (`hold_to_creep`).
    let creep_reach = arch
        .capabilities
        .larva_body
        .filter(|body| body.requires_creep)
        .map(|body| arch.collision_radius + body.creep_radius_bonus);
    let arrived = entity.cleanroom.arrival(entity.position, plan.moving, tick);
    let list = if plan.ghost {
        &mut ws.ghost_bodies
    } else {
        &mut ws.bodies
    };
    if let Some(reach) = creep_reach {
        ws.creep_bound.push(CreepBound {
            ghost: plan.ghost,
            air: plan.terrain == AIR_TERRAIN,
            id: plan.id,
            from: entity.position,
            reach,
        });
    }
    if plan.walk == Some(SharedWalkKind::TaskLeg) && !plan.ghost {
        ws.task_legs.push(plan.id);
    }
    list.push(ContactBody {
        id: plan.id,
        owner: entity.owner,
        class: plan.class,
        position: entity.position,
        // Contact returns an immovable body to `previous`: where its own glide to rest ended.
        previous: if plan.hold { entity.position } else { previous },
        radius: arch.collision_radius,
        separation: arch.separation_radius,
        clearance: class.map_or(plan.clearance, RadiusClass::clearance),
        push_priority: arch.push_priority,
        hold: plan.hold,
        mode: plan.mode,
        moving: plan.moving,
        no_detour: plan.no_detour,
        anchor: plan.anchor,
        wall_hit: false,
        enemy_hit: false,
        terrain: plan.terrain,
        arrived,
        // The contact phase asks once every body has moved: this tick's casts count.
        barred: None,
        barrier_hit: false,
    });
}

/// The hull's part of `rules`.
fn hull_rules(rules: CleanroomRules) -> limits::HullRules {
    limits::HullRules {
        way: rules.hull_turn_way(),
        slack: rules.hull_slack().0,
        waiting: rules.waiting_turn(),
    }
}

/// Applies `committed`, the unit's own motion of this tick, to `entity` (of archetype `arch`):
/// its tick-start position, own velocity, position, clip ([`clip_after_motion`]) and hull turn
/// under the rules `hull`.
fn commit_own_motion(
    entity: &mut crate::Entity,
    arch: &crate::catalog::UnitArchetype,
    plan: &Plan,
    committed: limits::Committed,
    hull: limits::HullRules,
) -> Result<(), CleanroomMathError> {
    entity.pos_at_tick_start = plan.origin;
    entity.own_velocity = committed.velocity;
    entity.position += committed.velocity;
    let swinging = matches!(
        entity.weapon_phase,
        WeaponPhase::Windup { .. } | WeaponPhase::Backswing { .. }
    );
    // A unit gliding to its stop in reach of its target strikes; one that walks on does not.
    let strikes =
        swinging && (committed.velocity == SimVec2::ZERO || plan.mode == CleanroomMode::Attack);
    entity.current_anim = clip_after_motion(
        entity.current_anim,
        committed.velocity,
        strikes || (plan.restoring && arch.shows_attack_while_healing()),
    );
    if let Some(facing) = committed.facing {
        // A unit its own motion translates turns at its moving rate; one that stands to turn
        // (`turn_before_move`) keeps the stationary budget the phase started with (plan
        // `2026-11-05-turn-before-move` D-10, as `MotionProposal::commit`).
        if committed.velocity != SimVec2::ZERO {
            entity.hull_turn_budget = entity.locomotion(arch).turn_rate.raw();
        }
        // A flyer banks, a harvester turns at once, and one that turns before it moves has its
        // own rule; every other hull follows its way calmly.
        let calm =
            !entity.locomotion(arch).turn_before_move && !plan.ghost && plan.terrain != AIR_TERRAIN;
        let left = entity.heading.diff(facing).unsigned_abs();
        let waits = matches!(plan.mode, CleanroomMode::Wait | CleanroomMode::Move);
        let most = if !calm {
            u16::MAX
        } else if committed.velocity != SimVec2::ZERO {
            limits::walking_turn(
                left,
                length(committed.velocity),
                arch.collision_radius,
                hull,
            )?
        } else if waits {
            limits::waiting_turn(left, hull)
        } else {
            u16::MAX
        };
        // What the calm leaves of the budget stays for the weapon, which turns the hull at its
        // full rate to a target in reach on this same tick.
        let budget = entity.hull_turn_budget;
        entity.hull_turn_budget = budget.min(most);
        let kept = budget - entity.hull_turn_budget;
        entity.turn_hull_towards(facing);
        entity.hull_turn_budget += kept;
    }
    Ok(())
}

/// Whether `id`'s front order is its committed healing (`Entity::heals_by_front_order`).
fn heals(world: &SimWorld, id: EntityId) -> bool {
    world
        .entities
        .get(&id)
        .is_some_and(crate::Entity::heals_by_front_order)
}

/// The clip a unit shows after its own motion this tick (B-440): `Attack` while its weapon swings in reach of its target, or while it
/// restores in reach and its archetype shows that clip (`acts`); else `Walk` while its own
/// committed velocity moves it; and on standing a `Walk` or an ended `Attack` falls back to
/// `Idle`. Any other clip (a builder's `Cast` or
/// `Constructing`) is kept: its own phase owns it. A contact push is not the unit's own motion.
fn clip_after_motion(current: AnimState, own_velocity: SimVec2, acts: bool) -> AnimState {
    if acts {
        AnimState::Attack
    } else if own_velocity != SimVec2::ZERO {
        AnimState::Walk
    } else if matches!(current, AnimState::Walk | AnimState::Attack) {
        AnimState::Idle
    } else {
        current
    }
}

/// Begins the cliff jump a travelling or pursuing jumper's plan asks for, toward its route's
/// look-ahead point (A18-5, [`SimWorld::try_begin_cliff_jump_toward`]); a unit that jumps stands
/// this tick and is integrated into no contact body. A fault is reported and the unit walks.
fn begin_jump(world: &mut SimWorld, plan: Plan) -> Plan {
    let Some(toward) = plan.jump_toward else {
        return plan;
    };
    let policy = world.entities.get(&plan.id).and_then(|entity| {
        MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity).ok()
    });
    let Some(policy) = policy else {
        return plan;
    };
    match world.try_begin_cliff_jump_toward(plan.id, policy, toward) {
        Ok(true) => Plan {
            velocity: SimVec2::ZERO,
            moving: false,
            ..plan
        },
        Ok(false) => plan,
        Err(error) => {
            world.report_movement_invariant(error);
            plan
        }
    }
}

/// A19-4: a ghost meets no unit; only terrain stops it. Its whole contact is terrain, so it is
/// settled on the exact terrain (`movement::contact::settle_on_terrain`:
/// the footprint outlines and cliff edges at the body's terrain radius) rather than on the
/// route lattice's wall field. That keeps a harvester on its mining walk free to touch the
/// node or depot it walks to, as the economy's contact test asks (`economy::touches`, a
/// tolerance of one Q16 step), which the lattice field's rounding at convex corners refuses
/// (B-428). A refused move keeps the body at its integrated start.
fn settle_ghosts<'a>(
    world: &mut SimWorld,
    ghosts: impl Iterator<Item = &'a mut ContactBody>,
    invariants: &mut Vec<MovementInvariant>,
) {
    for body in ghosts {
        let Some(entity) = world.entities.get(&body.id) else {
            continue;
        };
        let policy = match MotionPolicy::resolve(
            &world.catalog,
            &world.map,
            world.stance_research(),
            entity,
        ) {
            Ok(policy) => policy,
            Err(invariant) => {
                invariants.push(invariant);
                body.position = body.previous;
                continue;
            }
        };
        let tick_start = entity.pos_at_tick_start;
        match crate::movement::contact::settle_on_terrain(
            &world.map,
            &mut world.pathfinder,
            policy,
            tick_start,
            body.previous,
            body.position,
        ) {
            // The settle rule measures the disc's depth and leaves the way there to its callers.
            Ok(end) => {
                body.position = end
                    .filter(|&end| policy.permits_segment(&world.map, body.previous, end))
                    .unwrap_or(body.previous);
            }
            Err(source) => {
                invariants.push(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "clean-room ghost terrain contact",
                    source,
                });
                body.position = body.previous;
            }
        }
    }
}

/// A unit on a task leg whose body the wall clamp held back this tick takes its own step on the
/// exact terrain instead, as a ghost does ([`settle_ghosts`]): the leg ends touching a structure
/// (a passenger boarding a bunker, a builder at a chamfered foundation), and the contact test of
/// the phase that set it asks for the exact outline, which the lattice clamp keeps a body up to a
/// few 1/64 units off beside a 45° side. Where the exact terrain refuses the step altogether (the
/// tip of an outline grazed on the way past it), the clamp's own way round stands.
fn settle_task_legs(world: &mut SimWorld, ws: &mut CleanroomWorkspace) {
    let legs = &ws.task_legs;
    let held = ws.bodies.iter_mut().filter(|body| {
        // The step a barrier refused is no matter of the outline's exactness.
        let walled = body.wall_hit && !body.barrier_hit && !body.hold;
        walled && legs.binary_search(&body.id).is_ok()
    });
    let held = held.filter_map(|body| {
        let entity = world.entities.get(&body.id)?;
        let clamped = body.position;
        body.position = body.previous + entity.own_velocity;
        Some((body, clamped))
    });
    let mut held: Vec<(&mut ContactBody, SimVec2)> = held.collect();
    let bodies = held.iter_mut().map(|(body, _)| &mut **body);
    settle_ghosts(world, bodies, &mut ws.invariants);
    for (body, clamped) in held {
        if body.position == body.previous {
            body.position = clamped;
        }
    }
}

/// Refuses a body's move whose straight way leads its centre where no unit of its step class may
/// walk: over a cliff it does not step, or into or through a structure, a resource node or a
/// blocked cell. The clamp brings a body out of the *nearest* wall in a bounded number of steps:
/// a body on a cliff's edge may come out on the far side, and one that a crowd pushed deep into a
/// building (a mining crew that stops all at once stands in one spot) not at all. Such a body
/// stays where it was this tick, and the others make room round it.
fn refuse_crossings(world: &SimWorld, ws: &mut CleanroomWorkspace) {
    for body in ws.bodies.iter_mut().filter(|b| b.terrain != AIR_TERRAIN) {
        let class = usize::from(body.terrain)
            .checked_sub(usize::from(GROUND_TERRAIN) + 1)
            .and_then(|index| ws.cliff_walls.get(index))
            .map_or(TerrainClass::GROUND, |(class, _)| *class);
        let walks =
            SimWorld::is_position_pathable_in(&world.map, class, body.previous, body.position);
        if body.position != body.previous && !walks {
            body.position = body.previous;
        }
    }
}

/// Reads the barriers that stand now that every unit moved and this tick's casts ran, marks the
/// bodies they meet, and ends those a body breaks by touching them.
fn meet_barriers(world: &mut SimWorld, ws: &mut CleanroomWorkspace) {
    ws.barred.refresh(world);
    if ws.barred.barriers().is_empty() {
        return;
    }
    for body in ws.bodies.iter_mut().chain(&mut ws.ghost_bodies) {
        body.barred = ws.barred.attributes_of(body.id);
    }
    break_touched(world, &mut ws.barred, (&ws.bodies, &ws.ghost_bodies));
}

/// The barriers' last word: a body whose move would still end deeper inside one than it began
/// (a wall or a crowd left it no room on the edge) stays where it was.
fn refuse_barriers(ws: &mut CleanroomWorkspace) {
    let barriers = ws.barred.barriers();
    if barriers.is_empty() {
        return;
    }
    for body in ws.bodies.iter_mut().chain(&mut ws.ghost_bodies) {
        let refused = body
            .barred_body()
            .is_some_and(|b| barrier::refuses(barriers, &b, body.previous, body.position));
        if refused {
            body.position = body.previous;
        }
    }
}

/// The contact hook: layers 4 and 5 on the bodies [`step`] recorded, then velocities and stall
/// counters.
///
/// # Errors
/// [`CleanroomError::MissingLayer`], or an arithmetic error of the contact layer.
pub(crate) fn resolve_contact(world: &mut SimWorld) -> Result<(), CleanroomError> {
    let rules = world.catalog.movement_rules().cleanroom();
    let mut ws = std::mem::take(&mut world.movement.cleanroom);
    let result = contact_with(world, &mut ws, rules);
    ws.bodies.clear();
    ws.ghost_bodies.clear();
    ws.creep_bound.clear();
    for invariant in ws.invariants.drain(..) {
        world.report_movement_invariant(invariant);
    }
    world.movement.cleanroom = ws;
    result
}

fn contact_with(
    world: &mut SimWorld,
    ws: &mut CleanroomWorkspace,
    rules: CleanroomRules,
) -> Result<(), CleanroomError> {
    let params = ContactParams {
        moving_overlap_permille: rules.moving_overlap_permille(),
        anchored_slide_mobility_permille: rules.anchored_slide_mobility_permille(),
        anchored_slide_per_tick: rules.anchored_slide_per_tick(),
        air_spread_per_tick: rules.air_idle_spread_per_tick(),
    };
    meet_barriers(world, ws);
    let Some(walls) = ws.walls.as_ref() else {
        return Ok(());
    };
    let (width, height) = ws.domain;
    let mut terrains = vec![
        ContactTerrain::Rectangle { width, height },
        ContactTerrain::Walls(&walls.field),
    ];
    terrains.extend(
        ws.cliff_walls
            .iter()
            .map(|(_, walls)| ContactTerrain::Walls(&walls.field)),
    );
    // Layers 4 and 5 run once per partition, ground then air, each in ascending id: no
    // collision class spans both layers, so this equals one joint pass (contact module docs).
    ws.bodies
        .sort_by_key(|body| (body.terrain == AIR_TERRAIN, body.id));
    let split = ws
        .bodies
        .partition_point(|body| body.terrain != AIR_TERRAIN);
    let (ground, air) = ws.bodies.split_at_mut(split);
    for partition in [ground, air] {
        contact::resolve(
            partition,
            &mut ws.grid,
            (&terrains, ws.barred.barriers()),
            params,
            &mut ws.scratch,
            &mut ws.pushes,
        )?;
    }
    for ghost in &mut ws.ghost_bodies {
        ghost.leave_barriers(ws.barred.barriers())?;
    }
    settle_ghosts(world, ws.ghost_bodies.iter_mut(), &mut ws.invariants);
    settle_task_legs(world, ws);
    refuse_crossings(world, ws);
    let creep = world.creep.field();
    let mut creep_holds = 0;
    for bound in &ws.creep_bound {
        // The bodies are in ascending (air, id) order after the partition sort, the ghosts in
        // ascending id (they decide in that order): a binary search finds each.
        let body = if bound.ghost {
            ws.ghost_bodies
                .binary_search_by_key(&bound.id, |b| b.id)
                .ok()
                .and_then(|i| ws.ghost_bodies.get_mut(i))
        } else {
            ws.bodies
                .binary_search_by_key(&(bound.air, bound.id), |b| (b.terrain == AIR_TERRAIN, b.id))
                .ok()
                .and_then(|i| ws.bodies.get_mut(i))
        };
        if let Some(body) = body {
            let held = crate::larva::hold_to_creep(creep, bound.from, body.position, bound.reach)
                .unwrap_or(bound.from);
            creep_holds += u32::from(held != body.position);
            body.position = held;
        }
    }
    world.movement.contact_creep_holds = creep_holds;
    refuse_barriers(ws);
    let tick = world.current_tick;
    let bodies = ws.bodies.iter().map(|body| (body, false));
    let ghosts = ws.ghost_bodies.iter().map(|body| (body, true));
    for (body, ghost) in bodies.chain(ghosts) {
        let Some(entity) = world.entities.get_mut(&body.id) else {
            continue;
        };
        entity.position = body.position;
        entity.velocity = body.position - entity.pos_at_tick_start;
        let memory = &mut entity.cleanroom;
        memory.standing = (!ghost).then(|| Standing {
            at: body.position,
            since: memory.arrival(body.position, body.moving, tick),
        });
        let slow = mul_toward_zero(memory.want_speed, milli(250))?;
        // The mode of this tick's plan: a stunned unit keeps `Move` in its memory, but it does
        // not try to walk, so it does not stall.
        if body.mode == CleanroomMode::Move && length(entity.velocity) < slow {
            memory.blocked = memory.blocked.saturating_add(1).min(STALL_CAP);
        } else {
            memory.blocked = memory.blocked.saturating_sub(2);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clip_follows_the_units_own_motion_and_its_action_in_reach() {
        let step = SimVec2::new(milli(100), SimScalar::ZERO);
        let still = SimVec2::ZERO;
        for (shown, motion, acts, expected) in [
            // Its own motion walks, whatever it showed.
            (AnimState::Idle, step, false, AnimState::Walk),
            (AnimState::Attack, step, false, AnimState::Walk),
            // Standing ends a walk, and an ended swing or restore falls back to Idle.
            (AnimState::Walk, still, false, AnimState::Idle),
            (AnimState::Attack, still, false, AnimState::Idle),
            // A swing or a restore in reach shows Attack, standing or gliding to a stop.
            (AnimState::Walk, still, true, AnimState::Attack),
            (AnimState::Walk, step, true, AnimState::Attack),
            // Another phase's clip is its own.
            (
                AnimState::Constructing,
                still,
                false,
                AnimState::Constructing,
            ),
            (AnimState::Cast, still, false, AnimState::Cast),
        ] {
            assert_eq!(
                clip_after_motion(shown, motion, acts),
                expected,
                "{shown:?} {motion:?} {acts}"
            );
        }
    }
    use crate::movement::cleanroom::route::RouteAnswer;

    fn unit_at(position: SimVec2) -> Result<Unit, Box<dyn std::error::Error>> {
        let body = SnapshotBody {
            id: EntityId(7),
            owner: PlayerId(0),
            class: CollisionClass::GROUND,
            position,
            velocity: SimVec2::ZERO,
            radius: SimScalar::HALF,
            push_priority: 0,
            immovable: false,
            mode: CleanroomMode::Idle,
            intent_direction: SimVec2::ZERO,
            want_speed: SimScalar::ZERO,
            max_speed: SimScalar::ONE,
            mobile: true,
            holding: false,
            blocked: 0,
            trapped: false,
            trap_ticks_left: 0,
            group: 0,
            sent_to: None,
            arrived: false,
            gives_way: false,
            off_post: SimVec2::ZERO,
            makes_way: false,
            held_up: false,
            hurries: true,
            last_step: SimVec2::ZERO,
            queues: false,
        };
        Ok(Unit {
            body,
            layer: Layer::Ground {
                route: None,
                class: RadiusClass::from_terrain_radius(SimScalar::HALF)?,
                jumps: false,
            },
            terrain: GROUND_TERRAIN,
            routed: None,
            max_speed: SimScalar::ONE,
            braking: None,
            memory: CleanroomMemory::default(),
            ordinal: 0,
            explicit: false,
            ghost: false,
        })
    }

    fn answer(goal: SimVec2, remaining: SimScalar, snapped: bool) -> RouteAnswer {
        RouteAnswer {
            direction: SimVec2::X_AXIS,
            remaining,
            goal,
            snapped,
            mode: RouteMode::Field,
            toward: goal,
        }
    }

    /// B-419 (A19-9): the embedded count runs over consecutive ticks only, and ends the order
    /// with one `NoProgress` once it passes the patience.
    #[test]
    fn an_embedded_unit_is_reported_after_its_patience() -> Result<(), Box<dyn std::error::Error>> {
        let unit = unit_at(SimVec2::from_i32(5, 5))?;
        let mut ws = CleanroomWorkspace::default();
        for tick in 1..=u32::from(EMBEDDED_PATIENCE_TICKS) {
            ws.tick = tick;
            assert!(!embedded_too_long(&mut ws, &unit, RouteMode::Embedded));
        }
        // A gap restarts the count.
        ws.tick = u32::from(EMBEDDED_PATIENCE_TICKS) + 2;
        assert!(!embedded_too_long(&mut ws, &unit, RouteMode::Embedded));
        assert_eq!(ws.embedded.get(&unit.body.id).map(|e| e.1), Some(1));
        // A free answer forgets it.
        assert!(!embedded_too_long(&mut ws, &unit, RouteMode::Straight));
        assert!(ws.embedded.is_empty());
        for tick in 100..=100 + u32::from(EMBEDDED_PATIENCE_TICKS) {
            ws.tick = tick;
            let ended = embedded_too_long(&mut ws, &unit, RouteMode::Embedded);
            assert_eq!(ended, tick == 100 + u32::from(EMBEDDED_PATIENCE_TICKS));
        }
        assert_eq!(
            ws.outcomes,
            vec![(unit.body.id, RouteOutcomeKind::NoProgress)]
        );
        Ok(())
    }

    /// B-428: a goal the lattice snap moved by at most the slack is walked straight once the
    /// unit is within the final approach of the snapped point; a farther snap, or a unit still
    /// far away, keeps the route's answer.
    #[test]
    fn a_goal_rounded_by_the_lattice_is_walked_exactly() -> Result<(), Box<dyn std::error::Error>> {
        let goal = SimVec2::new(SimScalar::from_num(20.03), SimScalar::from_num(21.03));
        let snapped = SimVec2::new(SimScalar::from_num(19.75), SimScalar::from_num(21));
        let near = unit_at(SimVec2::new(
            SimScalar::from_num(19.5),
            SimScalar::from_num(21),
        ))?;
        let straight = final_approach(
            answer(snapped, SimScalar::from_num(0.25), true),
            &near,
            goal,
        );
        assert_eq!(straight.goal, goal);
        assert!(!straight.snapped);
        assert_eq!(straight.mode, RouteMode::Straight);
        assert_eq!(straight.remaining, length(goal - near.body.position));
        let far = unit_at(SimVec2::from_i32(10, 21))?;
        let kept = final_approach(answer(snapped, SimScalar::from_num(9.75), true), &far, goal);
        assert_eq!(kept.goal, snapped);
        let unreachable = SimVec2::from_i32(15, 21);
        let kept = final_approach(
            answer(unreachable, SimScalar::from_num(0.25), true),
            &near,
            goal,
        );
        assert!(kept.snapped);
        assert_eq!(kept.goal, unreachable);
        Ok(())
    }

    /// The true walls and the route layer's terrain follow the map from the terrain walls they
    /// keep: after every change of what stands on it, and after an edit of its cells, they equal
    /// walls built whole, in two worlds of different terrain that take turns.
    #[test]
    fn walls_from_the_kept_terrain_equal_whole_walls() -> Result<(), Box<dyn std::error::Error>> {
        use sim_map::{CliffLevel, GameMap, MapCell, ResourceKind, ResourceNode};
        type Change = fn(&mut GameMap, sim_map::StructureFootprint) -> sim_map::Result<()>;
        let check = |world: &SimWorld, ws: &mut CleanroomWorkspace, what: &str| {
            prepare(world, ws)?;
            let mask = WallMask::from_map(&world.map)?;
            let walls = ws.walls.as_ref().ok_or("no walls")?;
            assert!(walls.mask == mask, "{what}: the mask");
            assert!(
                walls.field == WallDistanceField::build(&mask),
                "{what}: the field"
            );
            let known = with_nodes(world, WallMask::terrain(&world.map)?);
            let route = ws.route.as_ref().ok_or("no route layer")?;
            assert!(
                *route.walls(0)? == WallDistanceField::build(&known),
                "{what}: the route's walls"
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let mut worlds = Vec::new();
        for side in [4, 7] {
            let node = |cell: (u32, u32)| ResourceNode {
                pos: SimVec2::ZERO,
                kind: ResourceKind::Mineral,
                remaining: 5,
                cell,
                placed: None,
            };
            let mut cells = vec![MapCell::default_ground(CliffLevel(1)); 32 * 32];
            for (x, y) in (3..3 + side).flat_map(|x| (3..3 + side).map(move |y| (x, y))) {
                cells[y * 32 + x].cliff_level = CliffLevel(2);
            }
            let nodes = vec![node((20, 6)), node((20, 9))];
            let map = GameMap::from_cells(32, 32, cells, nodes, Vec::new())?;
            let world = crate::test_support::world(map, 1);
            worlds.push((world, CleanroomWorkspace::default()));
        }
        let site = sim_map::StructureFootprint::square(3, 3);
        let changes: [(&str, Change); 6] = [
            ("the start", |_, _| Ok(())),
            ("a foundation", |map, site| {
                map.place_structure(EntityId(900), (12, 4), site)
            }),
            ("a node mined out", |map, _| {
                map.remove_resource_footprint(sim_types::ResourceNodeId(0))
            }),
            ("a footprint opened", |map, _| {
                map.open_structure_footprint(EntityId(900)).map(|_| ())
            }),
            ("a structure gone", |map, _| {
                map.remove_structure(EntityId(900)).map(|_| ())
            }),
            ("a structure on an edited cell", |map, site| {
                map.cell_mut(14, 20)?.cliff_level = CliffLevel(2);
                map.place_structure(EntityId(901), (18, 18), site)
            }),
        ];
        for (what, change) in changes {
            for (world, _) in &mut worlds {
                change(&mut world.map, site)?;
            }
            // The route layer takes its terrain when nodes go, not when cells are edited, which
            // no match does.
            for (world, ws) in &mut worlds {
                if world.map.cell_revision() == 0 {
                    check(world, ws, what)?;
                } else {
                    prepare(world, ws)?;
                    let walls = ws.walls.as_ref().ok_or("no walls")?;
                    assert!(walls.mask == WallMask::from_map(&world.map)?, "{what}");
                }
            }
        }
        Ok(())
    }
}
