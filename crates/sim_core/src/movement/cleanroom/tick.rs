//! The clean-room pipeline's tick: its workspace and the two hooks the world's movement and
//! contact phases call under `MovementPipeline::Cleanroom` (plan
//! `2026-12-20-cleanroom-movement` WP-C5, Amendment 9 A9-6, Amendment 10).
//!
//! # Responsibility
//! [`step`] (the movement phase) runs, in this order:
//! 1. route-group upkeep (the groups formed at admission, `movement::groups`);
//! 2. the workspace's lazy build: the [`RouteLayer`] (each player's belief on the map's terrain
//!    and resource nodes, labels and portal graphs per radius class) and the true walls' wall
//!    distance (terrain, nodes and every ground-blocking structure), rebuilt when the map's cells
//!    change;
//! 3. the beliefs: every player's known structures from `known_blocked_cells`, in (player,
//!    structure id) order, and the Hold Position bodies, so a reveal is applied before any unit
//!    thinks (plan §4.2 hard part 3); then the route layer's budgeted work ([`RouteLayer::tick`]);
//! 4. the trap back-offs count down, the previous-tick snapshot is rebuilt, and travel orders
//!    get their group spots ([`super::orders::assign_travel`]);
//! 5. per unit in id order: intent ([`super::orders::intent_of`]), route, steer
//!    ([`super::steer::steer`]); the desired velocity passes the body's limits
//!    ([`super::locomotion::commit_velocity`]: B-92's lateral bound, acceleration and
//!    deceleration, the `turn_before_move` gate; WP-C6), the hull turns towards the step at its
//!    rate, the velocity is integrated and the unit becomes a [`ContactBody`].
//!
//! [`resolve_contact`] (the contact phase) runs layers 4 and 5 ([`super::contact::resolve`]) on
//! those bodies, writes the positions back, sets each velocity to the achieved displacement and
//! counts the stall counters.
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
//! - An order or mover the pipeline does not build yet is reported
//!   ([`CleanroomError::Unsupported`]) every tick and the unit stands; no other pipeline answers.

use sim_map::fields::{
    BeliefPassability, HolderStamp, RadiusClass, RadiusClasses, WallDistanceField, WallMask,
};
use sim_map::footprint::PlacedFootprint;
use sim_types::{CollisionClass, EntityId, PlayerId, SimAngle, SimScalar, SimVec2, UnitOrder};

use super::arcs::BlockedArc;
use super::contact::{self, ContactBody, ContactParams};
use super::fixed::{length, milli, mul_toward_zero};
use super::locomotion::{self as limits, Limits};
use super::memory::{CleanroomMemory, CleanroomMode};
use super::neighbours::NeighbourGrid;
use super::orders::{self, Intent, ARRIVAL_SPEED_PAD, PURSUIT_STOP, TRAVEL_STOP};
use super::route::{GroupGoal, RouteBudget, RouteLayer, RouteQuery, ROUTE_BUDGET_POINTS};
use super::snapshot::{CleanroomSnapshot, SnapshotBody};
use super::steer::{self, SteerOutcome, SteerParams, SteerUnit, TravelKind};
use super::CleanroomError;
use crate::catalog::CleanroomRules;
use crate::movement::tuning::ARRIVAL_TOUCH_MARGIN;
use crate::movement::{MotionPolicy, MovementLayer};
use crate::world::SimWorld;

/// A holder is stamped into the beliefs this much smaller than its body, so it never closes a
/// gap its own radius leaves open (prototype `r − 0.04`).
pub const HOLDER_STAMP_SHRINK: SimScalar = milli(40);

/// The true walls' wall distance and the map revision it was built for.
#[derive(Debug)]
struct TrueWalls {
    revision: u64,
    field: WallDistanceField,
}

/// The pipeline's retained state between ticks (module documentation: not hashed).
#[derive(Debug, Default)]
pub(crate) struct CleanroomWorkspace {
    route: Option<RouteLayer>,
    walls: Option<TrueWalls>,
    grid: NeighbourGrid,
    neighbours: Vec<SnapshotBody>,
    scratch: Vec<u32>,
    arcs: Vec<BlockedArc>,
    bodies: Vec<ContactBody>,
    members: Vec<SimVec2>,
    plans: Vec<Plan>,
    pending: Vec<(Decision, Option<CleanroomMemory>)>,
    errors: Vec<CleanroomError>,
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
        }
        Decision::Steer(unit, _) => {
            body.mode = CleanroomMode::Move;
            body.intent_direction = unit.direction;
            body.want_speed = unit.want;
            body.arrived = false;
        }
    }
}

/// The movement hook (module documentation, steps 1–5).
///
/// # Errors
/// [`CleanroomError::MissingRules`], a route or field error of the workspace build. Errors of
/// single units are reported as diagnostics and the unit stands.
pub(crate) fn step(world: &mut SimWorld) -> Result<(), CleanroomError> {
    let rules = world
        .catalog
        .movement_rules()
        .cleanroom()
        .ok_or(CleanroomError::MissingRules)?;
    world.reconcile_route_groups();
    let mut ws = std::mem::take(&mut world.movement.cleanroom);
    let mut snapshot = std::mem::take(&mut world.movement.cleanroom_snapshot);
    let result = step_with(world, &mut ws, &mut snapshot, rules);
    world.movement.cleanroom_snapshot = snapshot;
    for error in ws.errors.drain(..) {
        world.report_movement_invariant(error.into());
    }
    world.movement.cleanroom = ws;
    result
}

fn step_with(
    world: &mut SimWorld,
    ws: &mut CleanroomWorkspace,
    snapshot: &mut CleanroomSnapshot,
    rules: CleanroomRules,
) -> Result<(), CleanroomError> {
    prepare(world, ws)?;
    feed_beliefs(world, ws)?;
    let route = ws.route.as_mut().ok_or(CleanroomError::MissingRules)?;
    route.tick()?;
    for entity in world.entities.values_mut() {
        entity.cleanroom.trap.ticks_left = entity.cleanroom.trap.ticks_left.saturating_sub(1);
    }
    snapshot.rebuild(world)?;
    ws.grid
        .rebuild(snapshot.bodies().iter().map(|b| b.position));
    let Some(classes) = ws.route.as_ref().map(|r| r.classes().clone()) else {
        return Ok(());
    };
    if let Some(walls) = ws.walls.as_ref() {
        orders::assign_travel(world, &walls.field, |w, id| clearance_of(w, &classes, id))?;
    }
    ws.bodies.clear();
    ws.plans.clear();
    let params = SteerParams {
        look_ahead: rules.look_ahead(),
        moving_overlap_permille: rules.moving_overlap_permille(),
    };
    // Every unit decides before any moves, so a decision reads tick-start positions only. As in
    // the prototype (every `think()` before any `steer()`), intent and route run for every unit
    // first, and steering then reads its neighbours' intent of this tick (mode, direction,
    // want-speed, arrival) with their tick-start positions: still independent of visit order.
    let mut pending = std::mem::take(&mut ws.pending);
    pending.clear();
    for index in 0..snapshot.bodies().len() {
        let Some(&body) = snapshot.bodies().get(index) else {
            break;
        };
        pending.push(decide(world, ws, &classes, snapshot.bodies(), body));
    }
    for (body, (decision, _)) in snapshot.bodies_mut().iter_mut().zip(&pending) {
        publish_intent(body, decision);
    }
    for (decision, memory) in pending.drain(..) {
        let (plan, memory) = match (decision, memory) {
            (Decision::Steer(unit, base), Some(mut memory)) => {
                let steered = run_steer(ws, snapshot, params, &unit, &mut memory, base);
                let plan = steered.unwrap_or_else(|error| {
                    ws.errors.push(error);
                    base
                });
                (plan, Some(memory))
            }
            (Decision::Steer(_, base), None) => (base, None),
            (Decision::Done(plan), memory) => (plan, memory),
        };
        if let Some(mut memory) = memory {
            finish_memory(world, plan.id, &mut memory, &plan);
        }
        ws.plans.push(plan);
    }
    ws.pending = pending;
    let mut plans = std::mem::take(&mut ws.plans);
    for plan in &plans {
        integrate(world, ws, plan);
    }
    plans.clear();
    ws.plans = plans;
    Ok(())
}

/// Builds the route layer once and the true walls whenever the map's cells changed.
fn prepare(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let revision = world.map.cell_revision();
    if ws.walls.as_ref().is_none_or(|w| w.revision != revision) {
        let mask = WallMask::from_map(&world.map).map_err(super::route::RouteError::from)?;
        ws.walls = Some(TrueWalls {
            revision,
            field: WallDistanceField::build(&mask),
        });
    }
    if ws.route.is_some() {
        return Ok(());
    }
    let mut terrain = WallMask::terrain(&world.map).map_err(super::route::RouteError::from)?;
    for node in world.map.resources() {
        if let Some(placed) = node.placed {
            terrain.stamp_footprint(&placed.footprint);
        }
    }
    let classes = RadiusClasses::from_radii(ground_terrain_radii(world))
        .map_err(super::route::RouteError::from)?;
    let players = world
        .entities
        .values()
        .map(|e| e.owner.0)
        .max()
        .map_or(1, |p| p.saturating_add(1));
    let budget = RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS);
    ws.route = Some(RouteLayer::new(&terrain, classes, players, budget)?);
    Ok(())
}

/// Every terrain radius a moving ground body of the catalog can have, in every stance (D-5′).
fn ground_terrain_radii(world: &SimWorld) -> Vec<SimScalar> {
    let mut radii = Vec::new();
    for arch in world.catalog.archetypes() {
        let stances = std::iter::once(arch.default_locomotion())
            .chain(arch.modes.iter().filter_map(|m| m.locomotion.as_ref()));
        for loco in stances {
            let ground = MovementLayer::from_mover(loco.mover_type) == MovementLayer::Ground;
            if ground && loco.max_speed > SimScalar::ZERO {
                radii.push(loco.terrain_radius);
            }
        }
    }
    radii
}

/// The beliefs (module documentation, step 3): known structures per player in structure-id
/// order, then every player's holders.
fn feed_beliefs(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let Some(route) = ws.route.as_mut() else {
        return Ok(());
    };
    let holders: Vec<HolderStamp> = world
        .entities
        .values()
        .filter(|e| e.is_alive() && matches!(e.order_queue.front(), Some(UnitOrder::HoldPosition)))
        .filter_map(|e| {
            let arch = world.catalog.get(e.unit_type_id).ok()?;
            Some(HolderStamp {
                id: e.id,
                centre: e.position,
                radius: (arch.collision_radius - HOLDER_STAMP_SHRINK).max(SimScalar::ZERO),
            })
        })
        .collect();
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
            belief.set_holders(holders.iter().copied());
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

/// A unit's body radius and terrain clearance (1/64 world units, its radius class).
fn clearance_of(
    world: &SimWorld,
    classes: &RadiusClasses,
    id: EntityId,
) -> Option<(SimScalar, i32)> {
    let entity = world.entities.get(&id)?;
    let arch = world.catalog.get(entity.unit_type_id).ok()?;
    let class = classes.class_of(entity.locomotion(arch).terrain_radius)?;
    Some((arch.collision_radius, class.clearance()))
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
    class: RadiusClass,
    max_speed: SimScalar,
    /// The stance's braking rate when it does not stop within one tick (world units per tick
    /// squared); `None` = it does.
    braking: Option<SimScalar>,
    memory: CleanroomMemory,
    ordinal: u32,
}

/// Layers 2, 1 and 3 for one unit; errors are recorded and the unit stands.
fn decide(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    classes: &RadiusClasses,
    bodies: &[SnapshotBody],
    body: SnapshotBody,
) -> (Decision, Option<CleanroomMemory>) {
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
    };
    // A body whose stance cannot move (researched speed 0: an immobile unit) only stands; it
    // needs no route class and contact never moves it (`immovable`).
    if !body.mobile {
        return (Decision::Done(stand), Some(CleanroomMemory::default()));
    }
    let unit = match unit_of(world, classes, body) {
        Ok(unit) => unit,
        Err(error) => {
            ws.errors.push(error);
            return (Decision::Done(stand), None);
        }
    };
    let stand = Plan {
        clearance: unit.class.clearance(),
        ..stand
    };
    let mut memory = unit.memory;
    let result = match orders::intent_of(world, body.id) {
        Intent::Stand | Intent::Hold => Ok(Decision::Done(stand)),
        Intent::Unsupported(work_package) => Err(CleanroomError::Unsupported {
            entity: body.id,
            what: "order",
            work_package,
        }),
        Intent::Travel { kind, target } => travel(world, ws, &unit, &mut memory, kind, target),
        Intent::Pursue {
            target,
            position,
            reach,
        } => pursue(ws, &unit, &mut memory, target, position, reach),
        Intent::Follow { target } => follow(world, ws, &unit, bodies, target),
    };
    let decision = result.unwrap_or_else(|error| {
        ws.errors.push(error);
        Decision::Done(stand)
    });
    (decision, Some(memory))
}

/// The unit record of `body`, or an error for a mover the pipeline does not build yet.
fn unit_of(
    world: &SimWorld,
    classes: &RadiusClasses,
    body: SnapshotBody,
) -> Result<Unit, CleanroomError> {
    let entity = world
        .entities
        .get(&body.id)
        .ok_or(CleanroomError::MissingArchetype(body.id))?;
    let policy = MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity)
        .map_err(|_| CleanroomError::MissingArchetype(body.id))?;
    if policy.layer != MovementLayer::Ground || !policy.route_class.is_ground() {
        return Err(CleanroomError::Unsupported {
            entity: body.id,
            what: "air or cliff-crossing mover",
            work_package: "WP-C6b",
        });
    }
    let class = classes
        .class_of(policy.terrain)
        .ok_or(CleanroomError::NoRadiusClass(body.id))?;
    let arch = world
        .catalog
        .get(entity.unit_type_id)
        .map_err(|_| CleanroomError::MissingArchetype(body.id))?;
    let stance = world
        .stance_research()
        .entity_motion(&world.catalog, entity, arch)?;
    Ok(Unit {
        body,
        class,
        max_speed: body.max_speed,
        braking: (stance.deceleration < stance.stance_speed).then_some(stance.deceleration),
        memory: entity.cleanroom,
        ordinal: entity.active_route_ordinal(),
    })
}

/// A route query and the want-speed toward a stopping distance.
fn route_to(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    goal: SimVec2,
    group_goal: Option<SimVec2>,
) -> Result<super::route::RouteAnswer, CleanroomError> {
    let route = ws.route.as_mut().ok_or(CleanroomError::MissingRules)?;
    let query = RouteQuery {
        position: unit.body.position,
        class: unit.class,
        goal,
        group: group_goal.map(|goal| GroupGoal {
            goal,
            members: ws.members.as_slice(),
        }),
    };
    Ok(route.route(unit.body.owner.0, &query)?)
}

/// The speed a unit asks for `remaining` world units from its goal, which it stops `stop` short
/// of: its top speed, the prototype's arrival pad, and, for a stance that does not stop within
/// a tick, the speed its deceleration still stops from in the distance left (the Rust braking
/// rule, `braking_speed`; plan Amendment 12 (a): braking enters the desired speed).
fn want_speed(
    unit: &Unit,
    remaining: SimScalar,
    stop: SimScalar,
) -> Result<SimScalar, CleanroomError> {
    let want = unit.max_speed.min(remaining - stop + ARRIVAL_SPEED_PAD);
    let Some(deceleration) = unit.braking else {
        return Ok(want);
    };
    let left = (remaining - stop).max(SimScalar::ZERO);
    Ok(want.min(crate::movement::braking_speed(left, deceleration)?))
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
    group_positions(world, ws, unit, memory.group);
    let answer = route_to(ws, unit, goal, Some(target))?;
    let base = stand_plan(unit);
    if answer.remaining <= TRAVEL_STOP {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    let stalled = if answer.snapped { 12 } else { 25 };
    if memory.blocked > stalled && answer.remaining < arrival {
        return Ok(Decision::Done(Plan {
            arrived: true,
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
        target: None,
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    Ok(Decision::Steer(steer_unit, base))
}

/// The positions of the unit's route group members of its radius class (the channel search's
/// targets), or its own position alone.
fn group_positions(world: &SimWorld, ws: &mut CleanroomWorkspace, unit: &Unit, group: u32) {
    ws.members.clear();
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
                    .is_ok_and(|a| entity.locomotion(a).terrain_radius == unit.class.radius());
                if same {
                    ws.members.push(entity.position);
                }
            }
        }
    }
    if ws.members.is_empty() {
        ws.members.push(unit.body.position);
    }
}

/// Pursue a target to weapon range (prototype `pursue()` for a ranged unit; steering follows
/// in phase two).
fn pursue(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    target: EntityId,
    position: SimVec2,
    reach: SimScalar,
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let slack = if memory.mode == CleanroomMode::Attack {
        orders::RANGE_SLACK_ANCHORED
    } else {
        orders::RANGE_SLACK_APPROACH
    };
    if length(position - unit.body.position) <= reach + slack {
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Attack,
            anchor: Some(position),
            ..base
        }));
    }
    ws.members.clear();
    let answer = route_to(ws, unit, position, None)?;
    if answer.remaining <= PURSUIT_STOP {
        memory.latched_wait = true;
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Wait,
            ..base
        }));
    }
    memory.latched_wait = false;
    let want = want_speed(unit, answer.remaining, PURSUIT_STOP)?;
    let steer_unit = SteerUnit {
        direction: answer.direction,
        want,
        remaining: answer.remaining,
        kind: TravelKind::Pursuit,
        goal: position,
        target: Some(target),
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    Ok(Decision::Steer(steer_unit, base))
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
    unit: &Unit,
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
    ws.members.clear();
    let answer = route_to(ws, unit, target_at, None)?;
    if answer.remaining <= TRAVEL_STOP {
        return Ok(rest(target_at));
    }
    let want = want_speed(unit, answer.remaining, TRAVEL_STOP)?;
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
        clearance: unit.class.clearance(),
        arrived: false,
        follow: FollowEdit::Keep,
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
        clearance: unit.class.clearance(),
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
        ordinal: unit.ordinal,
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
    let reach = steer::scan_radius(unit.radius, params);
    ws.grid.query(unit.position, reach, &mut ws.scratch);
    ws.neighbours.clear();
    for &index in &ws.scratch {
        if let Some(&body) = snapshot.bodies().get(index as usize) {
            ws.neighbours.push(body);
        }
    }
    let walls = &ws.walls.as_ref().ok_or(CleanroomError::MissingRules)?.field;
    let outcome = steer::steer(unit, memory, &ws.neighbours, walls, params, &mut ws.arcs)?;
    Ok(match outcome {
        SteerOutcome::Move(velocity) => Plan {
            velocity,
            mode: CleanroomMode::Move,
            moving: unit.want > SimScalar::ZERO,
            no_detour: unit.no_detour,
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
fn finish_memory(world: &mut SimWorld, id: EntityId, memory: &mut CleanroomMemory, plan: &Plan) {
    memory.mode = plan.mode;
    if plan.mode != CleanroomMode::Move {
        memory.side = None;
        memory.side_ticks_left = 0;
        memory.episode = None;
        memory.intent_direction = SimVec2::ZERO;
        memory.want_speed = SimScalar::ZERO;
    }
    if plan.mode != CleanroomMode::Wait {
        memory.latched_wait = false;
    }
    let Some(entity) = world.entities.get_mut(&id) else {
        return;
    };
    // Stop ends at once: the unit stands with no order, as under the other pipelines.
    if matches!(entity.order_queue.front(), Some(UnitOrder::Stop)) {
        entity.order_queue.pop_front();
    }
    apply_follow(entity, plan.follow);
    if plan.arrived {
        if matches!(
            entity.order_queue.front(),
            Some(UnitOrder::Move { .. } | UnitOrder::AttackMove { .. })
        ) {
            entity.order_queue.pop_front();
        }
        memory.arrived = true;
        memory.blocked = 0;
        memory.travel = None;
    }
    entity.cleanroom = *memory;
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

/// Passes the plan's velocity through the body's limits, turns the hull, integrates and records
/// the contact body. A unit not moving stands at once (its plan's velocity is zero; prototype
/// `locomote()` and the Rust `MotionProposal::finish`).
fn integrate(world: &mut SimWorld, ws: &mut CleanroomWorkspace, plan: &Plan) {
    let committed = if plan.mode == CleanroomMode::Move && plan.velocity != SimVec2::ZERO {
        let previous = world
            .entities
            .get(&plan.id)
            .map_or(SimVec2::ZERO, |e| e.own_velocity);
        let heading = world
            .entities
            .get(&plan.id)
            .map_or(SimAngle::ZERO, |e| e.heading);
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
            facing: None,
        }
    };
    let Some(entity) = world.entities.get_mut(&plan.id) else {
        return;
    };
    let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
        return;
    };
    entity.pos_at_tick_start = entity.position;
    entity.own_velocity = committed.velocity;
    entity.position += committed.velocity;
    if let Some(facing) = committed.facing {
        // A unit its own motion translates turns at its moving rate; one that stands to turn
        // (`turn_before_move`) keeps the stationary budget the phase started with (plan
        // `2026-11-05-turn-before-move` D-10, as `MotionProposal::commit`).
        if committed.velocity != SimVec2::ZERO {
            entity.hull_turn_budget = entity.locomotion(arch).turn_rate.raw();
        }
        entity.turn_hull_towards(facing);
    }
    let class = ws
        .route
        .as_ref()
        .and_then(|r| r.classes().class_of(entity.locomotion(arch).terrain_radius));
    ws.bodies.push(ContactBody {
        id: plan.id,
        owner: entity.owner,
        class: plan.class,
        position: entity.position,
        previous: entity.pos_at_tick_start,
        radius: arch.collision_radius,
        clearance: class.map_or(plan.clearance, RadiusClass::clearance),
        push_priority: arch.push_priority,
        hold: plan.hold,
        mode: plan.mode,
        moving: plan.moving,
        no_detour: plan.no_detour,
        anchor: plan.anchor,
        wall_hit: false,
    });
}

/// The contact hook: layers 4 and 5 on the bodies [`step`] recorded, then velocities and stall
/// counters.
///
/// # Errors
/// [`CleanroomError::MissingRules`], or an arithmetic error of the contact layer.
pub(crate) fn resolve_contact(world: &mut SimWorld) -> Result<(), CleanroomError> {
    let rules = world
        .catalog
        .movement_rules()
        .cleanroom()
        .ok_or(CleanroomError::MissingRules)?;
    let mut ws = std::mem::take(&mut world.movement.cleanroom);
    let result = contact_with(world, &mut ws, rules);
    ws.bodies.clear();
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
    };
    let Some(walls) = ws.walls.as_ref() else {
        return Ok(());
    };
    contact::resolve(
        &mut ws.bodies,
        &mut ws.grid,
        &walls.field,
        params,
        &mut ws.scratch,
    )?;
    for body in &ws.bodies {
        let Some(entity) = world.entities.get_mut(&body.id) else {
            continue;
        };
        entity.position = body.position;
        entity.velocity = body.position - entity.pos_at_tick_start;
        let memory = &mut entity.cleanroom;
        let slow = mul_toward_zero(memory.want_speed, milli(250))?;
        if memory.mode == CleanroomMode::Move && length(entity.velocity) < slow {
            memory.blocked = memory.blocked.saturating_add(1);
        } else {
            memory.blocked = memory.blocked.saturating_sub(2);
        }
    }
    Ok(())
}
