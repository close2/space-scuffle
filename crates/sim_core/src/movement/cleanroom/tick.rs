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
//! 4. the trap back-offs count down, front switches the unit's stance refuses are dropped (the
//!    shipped `DropSwitch` loop), the previous-tick snapshot is rebuilt, and travel orders get
//!    their group spots ([`super::orders::assign_travel`]);
//! 5. per unit in id order, bodies first and then ghosts (units that pass through units, A19-4):
//!    the movement phase's shared checks (`SimWorld::shared_motion`: action lock, anchored
//!    casts, wind-up, task legs, last-seen walks, cast approaches and starts; WP-C7b, A19-2),
//!    then intent ([`super::orders::intent_of`]), route, steer ([`super::steer::steer`]); the
//!    desired velocity passes the body's limits ([`super::locomotion::commit_velocity`]: B-92's
//!    lateral bound, acceleration and deceleration, the `turn_before_move` gate; WP-C6), the
//!    hull turns towards the step at its rate;
//! 6. the casts prepared in step 5 run in ascending id with the shipped success edits
//!    (`SimWorld::attempt_prepared_cast`, A19-5); then every velocity is integrated and the
//!    unit becomes a [`ContactBody`].
//!
//! Route outcomes are pushed with the shipped meanings (A19-9): `Retargeted` on an order's first
//! snapped query or an explicit attack's latched wait, `NoProgress` when a unit stays embedded
//! (B-419).
//!
//! [`resolve_contact`] (the contact phase) runs layers 4 and 5 ([`super::contact::resolve`]) on
//! the bodies, settles the ghosts on the exact terrain, holds creep-bound bodies to creep
//! (A19-7), writes the positions back, sets each velocity to the achieved displacement and counts
//! the stall counters.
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
//! - Every order is classified (WP-C7b): none is reported unsupported. A mover the pipeline
//!   does not build yet (air and cliff-crossing movers before WP-C6b) is reported
//!   ([`CleanroomError::Unsupported`]) every tick and the unit stands; no other pipeline answers.
//! - Movement ends a task's leg, never the task: the economy decides what comes next.

use sim_map::fields::{
    BeliefPassability, HolderStamp, RadiusClass, RadiusClasses, WallDistanceField, WallMask,
};
use sim_map::footprint::PlacedFootprint;
use sim_types::{
    AttackOrigin, CollisionClass, EntityId, PlayerId, SimAngle, SimScalar, SimVec2, Tick, UnitOrder,
};
use std::collections::BTreeMap;

use super::arcs::BlockedArc;
use super::contact::{self, ContactBody, ContactParams};
use super::fixed::{length, milli, mul_toward_zero};
use super::intent::{self, Engagement, SeekKey, SeekOutcome, SeekTarget, SeekUnit};
use super::locomotion::{self as limits, Limits};
use super::memory::{AssignedPlace, CleanroomMemory, CleanroomMode};
use super::neighbours::NeighbourGrid;
use super::orders::{self, Intent, ARRIVAL_SPEED_PAD, PURSUIT_STOP, TRAVEL_STOP};
use super::route::{
    GroupGoal, RouteBudget, RouteLayer, RouteMode, RouteQuery, ROUTE_BUDGET_POINTS,
};
use super::snapshot::{CleanroomSnapshot, SnapshotBody};
use super::steer::{self, SteerOutcome, SteerParams, SteerUnit, Terrain, TravelKind};
use super::CleanroomError;
use crate::catalog::CleanroomRules;
use crate::movement::tuning::ABANDONED_TARGET_TICKS;
use crate::movement::tuning::ARRIVAL_TOUCH_MARGIN;
use crate::movement::{
    MotionPolicy, MovementInvariant, MovementLayer, PreparedCast, RouteOutcome, RouteOutcomeKind,
    SharedMotion, SharedWalk, SharedWalkKind,
};
use crate::world::SimWorld;

/// A holder is stamped into the beliefs this much smaller than its body, so it never closes a
/// gap its own radius leaves open (prototype `r − 0.04`).
pub const HOLDER_STAMP_SHRINK: SimScalar = milli(40);

/// A task leg ends this near its goal (plan Amendment 19, A19-3): one Q16-free step of 1/64
/// world unit, the economy's own contact tolerance.
pub const TASK_LEG_END: SimScalar = SimScalar::from_raw(1 << 26);

/// A unit stalled this many ticks ends its task leg or its walk (A19-3; the stall count of
/// Amendment 17, `YIELD_STALL_TICKS`).
pub const LEG_STALL_TICKS: u16 = 25;

/// A route order of a unit embedded this many ticks in a row ends with
/// `RouteOutcomeKind::NoProgress` (A19-9, B-419): long enough for a stale belief to clear.
pub const EMBEDDED_PATIENCE_TICKS: u16 = 25;

/// The prepared casts of one tick, run after every decision (A19-5).
#[derive(Default)]
struct CastList(Vec<(EntityId, PreparedCast, MovementLayer)>);

impl std::fmt::Debug for CastList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CastList({} casts)", self.0.len())
    }
}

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
    plans: Vec<Plan>,
    pending: Vec<(Decision, Option<CleanroomMemory>)>,
    errors: Vec<CleanroomError>,
    engagement: Engagement,
    /// This tick's number, for the embedded counts.
    tick: u32,
    /// The casts prepared this tick (A19-5).
    casts: CastList,
    /// The ghosts' contact bodies: clamped against terrain, never paired (A19-4).
    ghost_bodies: Vec<ContactBody>,
    /// Creep-bound bodies: (ghost list?, index, position before contact, reach) (A19-7).
    creep_bound: Vec<(bool, usize, SimVec2, SimScalar)>,
    /// Per unit, the last tick its route answered `Embedded` and how many ticks in a row it
    /// has (A19-9, B-419). A function of hashed history like the route layer's progress (A9-6).
    embedded: BTreeMap<EntityId, (u32, u16)>,
    /// Errors of the shared checks, reported as they are.
    invariants: Vec<MovementInvariant>,
    /// Route outcomes of this tick, in decision order (A19-9).
    outcomes: Vec<(EntityId, RouteOutcomeKind)>,
    /// Units whose travel order got its spot this tick: their first query reports a snap.
    fresh: Vec<EntityId>,
}

impl SimWorld {
    /// Grid cells the clean-room pipeline's melee engagement fields have stamped and settled
    /// since the match began (plan `2026-12-20-cleanroom-movement` WP-C7, CR-§8's cost measure);
    /// 0 under every other pipeline. Diagnostics and benchmarks read it; nothing in the
    /// simulation does.
    #[must_use]
    pub fn cleanroom_engagement_work(&self) -> u64 {
        self.movement.cleanroom.engagement.work()
    }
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
    count_down(world, rules);
    drop_refused_switches(world);
    snapshot.rebuild(world)?;
    ws.grid
        .rebuild(snapshot.bodies().iter().map(|b| b.position));
    if let (Some(route), Some(walls)) = (ws.route.as_ref(), ws.walls.as_ref()) {
        ws.engagement
            .maintain(world, snapshot, route, &walls.field)?;
    }
    let Some(classes) = ws.route.as_ref().map(|r| r.classes().clone()) else {
        return Ok(());
    };
    ws.fresh.clear();
    if let Some(walls) = ws.walls.as_ref() {
        ws.fresh =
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
    // Ghosts (A19-4) decide after every body, in ascending id; no body's decision reads them.
    let mut pending = std::mem::take(&mut ws.pending);
    pending.clear();
    let ghosts = snapshot.bodies().len();
    for index in 0..ghosts + snapshot.ghosts().len() {
        let (body, ghost) = match index.checked_sub(ghosts) {
            None => (snapshot.bodies().get(index), false),
            Some(g) => (snapshot.ghosts().get(g), true),
        };
        let Some(&body) = body else {
            break;
        };
        pending.push(decide(world, ws, &classes, snapshot.bodies(), body, ghost));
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
            let before = world.entities.get(&plan.id).map(|e| e.cleanroom.mode);
            if before.is_some_and(|m| {
                (m == CleanroomMode::Attack) != (plan.mode == CleanroomMode::Attack)
            }) {
                ws.engagement.mark_dirty();
            }
            finish_memory(world, plan.id, &mut memory, &plan);
        }
        ws.plans.push(plan);
    }
    ws.pending = pending;
    run_casts(world, ws);
    ws.ghost_bodies.clear();
    ws.creep_bound.clear();
    let mut plans = std::mem::take(&mut ws.plans);
    for plan in &plans {
        integrate(world, ws, plan);
    }
    plans.clear();
    ws.plans = plans;
    Ok(())
}

/// The per-tick countdowns at the start of the tick: trap back-offs, the abandoned target's
/// grace (as the other pipelines' movement phase counts it) and the retarget clock, which
/// restarts at the rules' period when it reaches zero (CR-§3.2; the shared acquisition read it
/// this tick before the movement phase).
fn count_down(world: &mut SimWorld, rules: CleanroomRules) {
    let period = rules.retarget_period_ticks();
    for entity in world.entities.values_mut() {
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

/// Pops every front switch the shipped phase would drop before deciding (its `DropSwitch`
/// loop, A19-2 item 2; [`SimWorld::drops_front_switch`]), in id order, before any unit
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
/// moves (A19-5): the shipped order, casts after every walker's decision, with the shipped
/// success edits ([`SimWorld::attempt_prepared_cast`]).
fn run_casts(world: &mut SimWorld, ws: &mut CleanroomWorkspace) {
    let mut casts = std::mem::take(&mut ws.casts.0);
    casts.sort_by_key(|(id, _, _)| *id);
    for (id, cast, layer) in casts.drain(..) {
        let Some(origin) = world.entities.get(&id).map(|e| e.position) else {
            continue;
        };
        world.attempt_prepared_cast(&cast, origin, layer);
    }
    ws.casts.0 = casts;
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
    /// The target a melee unit's place belongs to: its attack order takes it (CR-§3.2).
    retarget: Option<EntityId>,
    /// The engagement field a field-guided unit steers by.
    field: Option<SeekKey>,
    /// `velocity` is a glide the shared checks settled (a wind-up or cast-start glide, A19-2):
    /// committed as it is, past no locomotion limit.
    direct: bool,
    /// The facing a standing caster turns towards (A19-5).
    heading: Option<SimAngle>,
    /// The shared walk this plan carries out, if any: its end edits the order on arrival.
    walk: Option<SharedWalkKind>,
    /// The route order ends with `NoProgress` (embedded too long, A19-9) or, for a task, its
    /// leg ends (stalled or unreachable, A19-3).
    end_order: bool,
    /// The unit is a ghost (A19-4): clamped against terrain, in no contact pair.
    ghost: bool,
    /// The unit's tick-start position, world units: its `pos_at_tick_start` (a cast may move it
    /// before integration).
    origin: SimVec2,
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
    /// Its front order is an explicit attack (a player's, not an acquisition's).
    explicit: bool,
    /// It is a ghost (A19-4).
    ghost: bool,
}

/// Layers 2, 1 and 3 for one unit; errors are recorded and the unit stands. The movement
/// phase's shared checks come first (A19-2): an action-locked unit stands with its memory
/// untouched; an anchored unit casts, turns or stands; a wind-up holds or glides a unit its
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
        direct: false,
        heading: None,
        walk: None,
        end_order: false,
        ghost,
        origin: body.position,
    };
    let shared = match world.shared_motion(body.id) {
        Ok(shared) => shared,
        Err(invariant) => {
            ws.invariants.push(invariant);
            return (Decision::Done(stand), None);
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
        SharedMotion::Stand { heading } => {
            return (Decision::Done(Plan { heading, ..stand }), own());
        }
        SharedMotion::Glide { to, heading } => {
            return (Decision::Done(glide_plan(stand, to, heading)), own());
        }
        SharedMotion::Cast { cast, glide } => {
            let layer = world
                .entities
                .get(&body.id)
                .and_then(|e| world.catalog.get(e.unit_type_id).ok().map(|a| (e, a)))
                .map_or(MovementLayer::Ground, |(e, a)| {
                    MovementLayer::from_mover(e.locomotion(a).mover_type)
                });
            ws.casts.0.push((body.id, *cast, layer));
            let plan = glide.map_or(stand, |to| glide_plan(stand, to, None));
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
    let unit = match unit_of(world, classes, body) {
        Ok(unit) => Unit { ghost, ..unit },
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
    let intent = orders::intent_of(world, body.id);
    if !matches!(intent, Intent::Pursue { .. }) {
        memory.place = None;
    }
    let walk = match shared {
        SharedMotion::Walk(walk) => Some(walk),
        _ => None,
    };
    let result = order_decision(world, ws, (&unit, &mut memory), bodies, walk, intent);
    let decision = result.unwrap_or_else(|error| {
        ws.errors.push(error);
        Decision::Done(stand)
    });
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
        (_, decision) => decision,
    };
    (decision, Some(memory))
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
        return walk_to(ws, unit, memory, walk);
    }
    match intent {
        Intent::Task { goal: Some(goal) } => {
            let walk = SharedWalk {
                point: goal,
                brake_short: Some(SimScalar::ZERO),
                kind: SharedWalkKind::TaskLeg,
            };
            walk_to(ws, unit, memory, walk)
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
            reach,
        } => pursue(world, ws, unit, memory, (target, position, reach)),
        Intent::Follow { target } => follow(world, ws, unit, bodies, target),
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
/// [`LEG_STALL_TICKS`] stalled; a last-seen walk ends as a move does; a cast approach never
/// ends here (the cast starts once the shared checks find it in reach).
fn walk_to(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    walk: SharedWalk,
) -> Result<Decision, CleanroomError> {
    let answer = final_approach(
        route_to(ws, unit, walk.point, None, |_| {})?,
        unit,
        walk.point,
    );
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
    let embedded = answer.mode == RouteMode::Embedded;
    let stalled = memory.blocked > LEG_STALL_TICKS;
    let (end, stop) = match walk.kind {
        SharedWalkKind::TaskLeg => (answer.remaining <= TASK_LEG_END, SimScalar::ZERO),
        SharedWalkKind::LastSeen => (answer.remaining <= TRAVEL_STOP, TRAVEL_STOP),
        SharedWalkKind::CastApproach => (false, walk.brake_short.unwrap_or(SimScalar::ZERO)),
    };
    if end {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    if stalled && !embedded && walk.kind != SharedWalkKind::CastApproach {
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
    Ok(Decision::Steer(steer_unit, base))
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
fn final_approach(
    answer: super::route::RouteAnswer,
    unit: &Unit,
    goal: SimVec2,
) -> super::route::RouteAnswer {
    let rounding = answer.snapped && length(answer.goal - goal) <= LATTICE_SNAP_SLACK;
    if !rounding || answer.remaining > FINAL_APPROACH {
        return answer;
    }
    let delta = goal - unit.body.position;
    super::route::RouteAnswer {
        direction: delta.normalize_or_zero(),
        remaining: length(delta),
        goal,
        snapped: false,
        mode: RouteMode::Straight,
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

/// A route query; `members` visits the group members' positions if the query starts a field
/// ([`RouteLayer::route_with_members`]).
fn route_to(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    goal: SimVec2,
    group_goal: Option<SimVec2>,
    members: impl FnOnce(&mut dyn FnMut(SimVec2)),
) -> Result<super::route::RouteAnswer, CleanroomError> {
    let route = ws.route.as_mut().ok_or(CleanroomError::MissingRules)?;
    let query = RouteQuery {
        position: unit.body.position,
        class: unit.class,
        goal,
        group: group_goal.map(|goal| GroupGoal { goal, members: &[] }),
    };
    Ok(route.route_with_members(unit.body.owner.0, &query, members)?)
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
    let group = memory.group;
    let answer = route_to(ws, unit, goal, Some(target), |push| {
        group_positions(world, unit, group, push);
    })?;
    let base = stand_plan(unit);
    // A19-9: the first query of an order whose goal the component snap moved tells the player
    // (`Retargeted`), as the shipped route search does.
    if answer.snapped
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
    if answer.remaining <= TRAVEL_STOP {
        return Ok(Decision::Done(Plan {
            arrived: true,
            ..base
        }));
    }
    let stalled = if answer.snapped { 12 } else { 25 };
    let embedded = answer.mode == RouteMode::Embedded;
    if memory.blocked > stalled && answer.remaining < arrival && !embedded {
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

/// Visits the positions of the unit's route group members of its radius class (the channel
/// search's targets) in member order, or its own position alone if there are none.
fn group_positions(world: &SimWorld, unit: &Unit, group: u32, push: &mut dyn FnMut(SimVec2)) {
    let mut any = false;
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
    (target, position, reach): (EntityId, SimVec2, SimScalar),
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let anchored = memory.mode == CleanroomMode::Attack;
    let slack = if anchored {
        orders::RANGE_SLACK_ANCHORED
    } else {
        orders::RANGE_SLACK_APPROACH
    };
    let in_range = length(position - unit.body.position) <= reach + slack;
    let weapon = intent::weapon_of(world, unit.body.id);
    if weapon.is_some_and(|(_, melee)| melee) && !(in_range && anchored) {
        let range = weapon.map_or(SimScalar::ZERO, |(r, _)| r);
        return seek(world, ws, unit, memory, (target, position, reach), range);
    }
    if in_range {
        return Ok(Decision::Done(Plan {
            mode: CleanroomMode::Attack,
            anchor: Some(position),
            ..base
        }));
    }
    approach(ws, unit, memory, target, position, false)
}

/// Route toward `target` (a ranged pursuit, or a melee unit queueing without a place): wait
/// latched at the nearest reachable point.
fn approach(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    target: EntityId,
    position: SimVec2,
    no_detour: bool,
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let answer = route_to(ws, unit, position, None, |_| {})?;
    if embedded_too_long(ws, unit, answer.mode) {
        return Ok(Decision::Done(Plan {
            end_order: true,
            ..base
        }));
    }
    if answer.remaining <= PURSUIT_STOP && answer.mode != RouteMode::Embedded {
        // A19-9: an explicit attack that starts its latched wait at the nearest reachable point
        // tells the player once (plan `2026-12-11-unreachable-attack-target` D-1).
        if !memory.latched_wait && unit.explicit {
            ws.outcomes.push((
                unit.body.id,
                RouteOutcomeKind::Retargeted {
                    requested: position,
                    reachable: unit.body.position,
                },
            ));
        }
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
        no_detour,
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    Ok(Decision::Steer(steer_unit, Plan { no_detour, ..base }))
}

/// A melee unit's decision from its engagement field ([`intent::seek`]).
fn seek(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    (target, position, reach): (EntityId, SimVec2, SimScalar),
    range: SimScalar,
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let explicit = matches!(
        world
            .entities
            .get(&unit.body.id)
            .and_then(|e| e.order_queue.front()),
        Some(UnitOrder::AttackTarget {
            origin: AttackOrigin::Explicit,
            ..
        })
    );
    let unit_type = world
        .entities
        .get(&unit.body.id)
        .map(|e| e.unit_type_id)
        .ok_or(CleanroomError::MissingArchetype(unit.body.id))?;
    let seek_unit = SeekUnit {
        body: unit.body,
        unit_type,
        range,
        max_speed: unit.max_speed,
        previous: memory.mode,
        blocked: memory.blocked,
    };
    let seek_target = SeekTarget {
        id: target,
        position,
        radius: reach - unit.body.radius - range,
        explicit,
    };
    match intent::seek(&mut ws.engagement, world, &seek_unit, &seek_target)? {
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
            if place_target.is_none() {
                memory.place = None;
            }
            Ok(Decision::Done(Plan {
                mode: CleanroomMode::Wait,
                retarget: place_target,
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
                ..steer_unit(unit)
            };
            memory.intent_direction = direction;
            memory.want_speed = want;
            let plan = Plan {
                retarget: Some(place_target),
                field: Some(key),
                ..base
            };
            Ok(Decision::Steer(steer_unit, plan))
        }
        SeekOutcome::Queue => {
            memory.place = None;
            approach(ws, unit, memory, target, position, true)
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
    let answer = route_to(ws, unit, target_at, None, |_| {})?;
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
        retarget: None,
        field: None,
        direct: false,
        heading: None,
        walk: None,
        end_order: false,
        ghost: unit.ghost,
        origin: unit.body.position,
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
        field_guided: false,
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
    let leash = world.catalog.movement_rules().acquire_leash_radius();
    let Some(entity) = world.entities.get_mut(&id) else {
        return;
    };
    if let Some(target) = plan.retarget {
        take_place_target(entity, target);
    }
    if end_leashed_chase(entity, leash) {
        memory.place = None;
    }
    // Stop ends at once: the unit stands with no order, as under the other pipelines.
    if matches!(entity.order_queue.front(), Some(UnitOrder::Stop)) {
        entity.order_queue.pop_front();
    }
    apply_follow(entity, plan.follow);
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
        }
        memory.arrived = true;
        memory.blocked = 0;
        memory.travel = None;
    }
    entity.cleanroom = *memory;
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

/// Ends the front route order of a unit that made no progress (A19-9, B-419: embedded too long;
/// the outcome was pushed by the decision), an attack whose target is gone (B-429), or the leg
/// of a task that stalled or could not be reached (A19-3): a task keeps its order and loses its
/// leg; any other order is dropped, an attack with its `current_target`.
fn end_route_order(entity: &mut crate::Entity, memory: &mut CleanroomMemory) {
    memory.blocked = 0;
    memory.travel = None;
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
/// it began; CR-§3.2 "Auto-acquired chases end 21 units from where they began"): the order is
/// dropped, the target is left alone for a while, as the other pipelines' pursuit does.
/// Returns whether it ended.
fn end_leashed_chase(entity: &mut crate::Entity, leash: SimScalar) -> bool {
    let Some(&UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Acquired,
    }) = entity.order_queue.front()
    else {
        entity.movement.leash_origin = None;
        return false;
    };
    let start = *entity.movement.leash_origin.get_or_insert(entity.position);
    if length(entity.position - start) <= leash {
        return false;
    }
    entity.order_queue.pop_front();
    entity.current_target = None;
    entity.weapon_target = None;
    entity.movement.leash_origin = None;
    entity.movement.abandoned_target = Some(target);
    entity.movement.abandoned_ticks = ABANDONED_TARGET_TICKS;
    true
}

/// Passes the plan's velocity through the body's limits, turns the hull, integrates and records
/// the contact body. A unit not moving stands at once (its plan's velocity is zero; prototype
/// `locomote()` and the Rust `MotionProposal::finish`).
fn integrate(world: &mut SimWorld, ws: &mut CleanroomWorkspace, plan: &Plan) {
    let committed = if plan.direct {
        limits::Committed {
            velocity: plan.velocity,
            facing: plan.heading,
        }
    } else if plan.mode == CleanroomMode::Move && plan.velocity != SimVec2::ZERO {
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
            facing: plan.heading,
        }
    };
    let Some(entity) = world.entities.get_mut(&plan.id) else {
        return;
    };
    let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
        return;
    };
    // A cast this tick may have moved the unit already; its tick-start position stays where it
    // stood (the shipped success edit), and contact starts from where it is now.
    let previous = entity.position;
    entity.pos_at_tick_start = plan.origin;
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
    // A19-7: a creep-bound body's contact correction is held to creep (`hold_to_creep`).
    let creep_reach = arch
        .capabilities
        .larva_body
        .filter(|body| body.requires_creep)
        .map(|body| arch.collision_radius + body.creep_radius_bonus);
    let list = if plan.ghost {
        &mut ws.ghost_bodies
    } else {
        &mut ws.bodies
    };
    if let Some(reach) = creep_reach {
        ws.creep_bound
            .push((plan.ghost, list.len(), entity.position, reach));
    }
    list.push(ContactBody {
        id: plan.id,
        owner: entity.owner,
        class: plan.class,
        position: entity.position,
        previous,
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

/// A19-4: a ghost meets no unit; only terrain stops it. Its whole contact is terrain, so it is
/// settled on the exact terrain the shipped walk uses (`movement::contact::settle_on_terrain`:
/// the footprint outlines and cliff edges at the body's terrain radius) rather than on the
/// route lattice's wall field. That keeps a harvester on its mining walk free to touch the
/// node or depot it walks to, as the economy's contact test asks (`economy::touches`, a
/// tolerance of one Q16 step), which the lattice field's rounding at convex corners refuses
/// (B-428). A refused move keeps the body at its integrated start.
fn settle_ghosts(
    world: &mut SimWorld,
    ghosts: &mut [ContactBody],
    invariants: &mut Vec<MovementInvariant>,
) {
    for body in ghosts.iter_mut() {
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
            Ok(end) => body.position = end.unwrap_or(body.previous),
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
    settle_ghosts(world, &mut ws.ghost_bodies, &mut ws.invariants);
    let creep = world.creep.field();
    for &(ghost, index, from, reach) in &ws.creep_bound {
        let list = if ghost {
            &mut ws.ghost_bodies
        } else {
            &mut ws.bodies
        };
        if let Some(body) = list.get_mut(index) {
            body.position =
                crate::larva::hold_to_creep(creep, from, body.position, reach).unwrap_or(from);
        }
    }
    for body in ws.bodies.iter().chain(&ws.ghost_bodies) {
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

#[cfg(test)]
mod tests {
    use super::*;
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
            arrived: false,
        };
        Ok(Unit {
            body,
            class: RadiusClass::from_terrain_radius(SimScalar::HALF)?,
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
}
