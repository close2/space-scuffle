//! The clean-room pipeline's tick: its workspace and the two hooks the world's movement and
//! contact phases call under `MovementPipeline::Cleanroom` (plan
//! `2026-12-20-cleanroom-movement` WP-C5, Amendment 9 A9-6, Amendment 10).
//!
//! # Responsibility
//! [`step`] (the movement phase) runs, in this order:
//! 1. route-group upkeep (the groups formed at admission, `movement::groups`), and every cliff
//!    jump advanced in entity order (`SimWorld::advance_cliff_jumps`, plan Amendment 18, A18-5);
//! 2. the workspace's lazy build: the ground [`RouteLayer`] (each player's belief on the map's
//!    terrain and resource nodes, labels and portal graphs per radius class) and the true walls'
//!    wall distance (terrain, nodes and every ground-blocking structure), rebuilt when the map's
//!    cells change; and, the first tick a cliff walker or jumper lives, the route layer of its
//!    route terrain class (`WallMask::terrain_for`) and the true walls of its step class
//!    (A18-4);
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
//! those bodies, once per movement layer (the ground partition with each body's step-class walls,
//! then the air partition in the map rectangle; A18-2), writes the positions back, sets each
//! velocity to the achieved displacement and counts the stall counters.
//!
//! # Air and cliff-crossing bodies (plan Amendment 18)
//! An air body takes no route (straight at its goal clamped into the map shrunk by its radius),
//! steers on open terrain, seeks no melee engagement field, and its travel spot takes no wall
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
//! - An order the pipeline does not build yet is reported ([`CleanroomError::Unsupported`])
//!   every tick and the unit stands; no other pipeline answers.
//! - No air–ground pair is ever corrected: no collision class spans both layers.

use sim_map::fields::{
    BeliefPassability, HolderStamp, RadiusClass, RadiusClasses, WallDistanceField, WallMask,
};
use sim_map::footprint::PlacedFootprint;
use sim_map::TerrainClass;
use sim_types::{
    AttackOrigin, CliffJumpSpec, CollisionClass, EntityId, PlayerId, SimAngle, SimScalar, SimVec2,
    UnitOrder,
};

use super::arcs::BlockedArc;
use super::contact::{self, ContactBody, ContactParams, ContactTerrain};
use super::fixed::{length, milli, mul_toward_zero};
use super::intent::{self, Engagement, SeekKey, SeekOutcome, SeekTarget, SeekUnit};
use super::locomotion::{self as limits, Limits};
use super::memory::{AssignedPlace, CleanroomMemory, CleanroomMode};
use super::neighbours::NeighbourGrid;
use super::orders::{self, Intent, ARRIVAL_SPEED_PAD, PURSUIT_STOP, TRAVEL_STOP};
use super::route::{
    GroupGoal, RouteAnswer, RouteBudget, RouteLayer, RouteMode, RouteQuery, ROUTE_BUDGET_POINTS,
};
use super::snapshot::{CleanroomSnapshot, SnapshotBody};
use super::steer::{self, SteerOutcome, SteerParams, SteerUnit, Terrain, TravelKind};
use super::CleanroomError;
use crate::catalog::CleanroomRules;
use crate::movement::tuning::ABANDONED_TARGET_TICKS;
use crate::movement::tuning::ARRIVAL_TOUCH_MARGIN;
use crate::movement::{cliff_jump, MotionPolicy, MovementLayer};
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
/// where the shipped landing rule admits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LandingKey {
    spec: CliffJumpSpec,
    terrain_radius: SimScalar,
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
    cliff_routes: Vec<(RouteKey, RouteLayer)>,
    cliff_walls: Vec<(TerrainClass, TrueWalls)>,
    /// Whether the catalog has a cliff mover at all; read once.
    cliff_catalog: Option<bool>,
    /// The map's width and height, world units (the air bodies' domain).
    domain: (SimScalar, SimScalar),
    grid: NeighbourGrid,
    neighbours: Vec<SnapshotBody>,
    scratch: Vec<u32>,
    arcs: Vec<BlockedArc>,
    bodies: Vec<ContactBody>,
    plans: Vec<Plan>,
    pending: Vec<(Decision, Option<CleanroomMemory>)>,
    errors: Vec<CleanroomError>,
    engagement: Engagement,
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
    // Cliff jumps advance in entity order before anyone decides (plan Amendment 18, A18-5,
    // as the shipped movement phase advances them before anyone walks); an airborne jumper is
    // no snapshot body.
    world.advance_cliff_jumps();
    prepare(world, ws)?;
    feed_beliefs(world, ws)?;
    let route = ws.route.as_mut().ok_or(CleanroomError::MissingRules)?;
    route.tick()?;
    for (_, layer) in &mut ws.cliff_routes {
        layer.tick()?;
    }
    count_down(world, rules);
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
    if let Some(walls) = ws.walls.as_ref() {
        orders::assign_travel(world, &walls.field, |w, id| spot_clearance(w, &classes, id))?;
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

/// Builds the route layer once and the true walls whenever the map's cells changed.
fn prepare(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let revision = world.map.cell_revision();
    ws.domain = (
        SimScalar::from_num(world.map.width()),
        SimScalar::from_num(world.map.height()),
    );
    if ws.walls.as_ref().is_none_or(|w| w.revision != revision) {
        ws.walls = Some(true_walls(world, TerrainClass::GROUND, revision)?);
    }
    for (class, walls) in &mut ws.cliff_walls {
        if walls.revision != revision {
            *walls = true_walls(world, *class, revision)?;
        }
    }
    if ws.route.is_none() {
        let classes = RadiusClasses::from_radii(ground_terrain_radii(world))
            .map_err(super::route::RouteError::from)?;
        let terrain = WallMask::terrain(&world.map).map_err(super::route::RouteError::from)?;
        ws.route = Some(route_layer(world, terrain, classes)?);
    }
    prepare_cliff_layers(world, ws, revision)
}

/// The true walls of `class` (terrain for the class, every ground-blocking structure and
/// standing resource node) at map revision `revision`.
fn true_walls(
    world: &SimWorld,
    class: TerrainClass,
    revision: u64,
) -> Result<TrueWalls, CleanroomError> {
    let mask = WallMask::from_map_for(&world.map, class).map_err(super::route::RouteError::from)?;
    Ok(TrueWalls {
        revision,
        field: WallDistanceField::build(&mask),
    })
}

/// A route layer on the terrain walls `terrain` with the map's resource nodes, for the radius
/// classes `classes` and every player slot present.
fn route_layer(
    world: &SimWorld,
    mut terrain: WallMask,
    classes: RadiusClasses,
) -> Result<RouteLayer, CleanroomError> {
    for node in world.map.resources() {
        if let Some(placed) = node.placed {
            terrain.stamp_footprint(&placed.footprint);
        }
    }
    let players = world
        .entities
        .values()
        .map(|e| e.owner.0)
        .max()
        .map_or(1, |p| p.saturating_add(1));
    let budget = RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS);
    Ok(RouteLayer::new(&terrain, classes, players, budget)?)
}

/// Builds the route layer of every non-ground route class and the walls of every non-ground
/// step class that a living unit now has and the workspace lacks (plan Amendment 18, A18-4;
/// the workspace field's performance rationale).
fn prepare_cliff_layers(
    world: &SimWorld,
    ws: &mut CleanroomWorkspace,
    revision: u64,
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
        if !route.is_ground() && !ws.cliff_routes.iter().any(|(k, _)| *k == key) {
            ws.cliff_routes
                .push((key, cliff_route_layer(world, policy, key)?));
        }
        if !step.is_ground() && !ws.cliff_walls.iter().any(|(c, _)| *c == step) {
            ws.cliff_walls
                .push((step, true_walls(world, step, revision)?));
        }
    }
    Ok(())
}

/// The route layer of the non-ground route key `key`, first built for a body of motion policy
/// `policy`. A walker's layer routes on the class's terrain with the radii of every cliff mover
/// of the class (A18-4). A jumper's layer has its one terrain radius, and walls each cliff seam
/// whose canonical crossing the shipped landing rule refuses either way (Amendment 22 (c),
/// B-426).
fn cliff_route_layer(
    world: &SimWorld,
    policy: MotionPolicy,
    key: RouteKey,
) -> Result<RouteLayer, CleanroomError> {
    let map_error = |e| CleanroomError::from(super::route::RouteError::from(e));
    let Some(landing) = key.landing else {
        let classes = RadiusClasses::from_radii(cliff_terrain_radii(world, key.class))
            .map_err(super::route::RouteError::from)?;
        let terrain = WallMask::terrain_for(&world.map, key.class).map_err(map_error)?;
        return route_layer(world, terrain, classes);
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
    route_layer(world, terrain, classes)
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

/// The beliefs (module documentation, step 3): known structures per player in structure-id
/// order, then every player's holders.
fn feed_beliefs(world: &SimWorld, ws: &mut CleanroomWorkspace) -> Result<(), CleanroomError> {
    let holders: Vec<HolderStamp> = world
        .entities
        .values()
        .filter(|e| e.is_alive() && matches!(e.order_queue.front(), Some(UnitOrder::HoldPosition)))
        .filter_map(|e| {
            let arch = world.catalog.get(e.unit_type_id).ok()?;
            // An air holder blocks no ground route: the layers are independent (A18-2).
            if MovementLayer::from_mover(e.locomotion(arch).mover_type) == MovementLayer::Air {
                return None;
            }
            Some(HolderStamp {
                id: e.id,
                centre: e.position,
                radius: (arch.collision_radius - HOLDER_STAMP_SHRINK).max(SimScalar::ZERO),
            })
        })
        .collect();
    let layers = ws
        .route
        .iter_mut()
        .chain(ws.cliff_routes.iter_mut().map(|(_, layer)| layer));
    for route in layers {
        feed_layer(world, route, &holders)?;
    }
    Ok(())
}

/// One route layer's beliefs: every player's known structures, then the holders.
fn feed_layer(
    world: &SimWorld,
    route: &mut RouteLayer,
    holders: &[HolderStamp],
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
    /// The contact terrain of its layer and step class ([`AIR_TERRAIN`], [`GROUND_TERRAIN`] or a
    /// cliff walker's walls).
    terrain: u8,
    /// A cliff jumper that travels or pursues: the route's look-ahead point its jump may start
    /// toward this tick (A18-5).
    jump_toward: Option<SimVec2>,
    /// A strafing pursuer's pass memory after this tick ([`crate::movement::strafe`]).
    strafe: Option<StrafeMemory>,
}

/// The part of `MovementMemory` a strafe pass changes: its exit and progress measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StrafeMemory {
    exit: Option<SimVec2>,
    progress_best: Option<SimScalar>,
    stalled_ticks: u16,
}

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
    max_speed: SimScalar,
    /// The stance's braking rate when it does not stop within one tick (world units per tick
    /// squared); `None` = it does.
    braking: Option<SimScalar>,
    memory: CleanroomMemory,
    ordinal: u32,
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
        retarget: None,
        field: None,
        terrain: GROUND_TERRAIN,
        jump_toward: None,
        strafe: None,
    };
    let policy = world.entities.get(&body.id).and_then(|entity| {
        MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), entity).ok()
    });
    let stand = Plan {
        terrain: policy.map_or(GROUND_TERRAIN, |p| terrain_of(ws, p)),
        ..stand
    };
    // A body whose stance cannot move (researched speed 0: an immobile unit) only stands; it
    // needs no route class and contact never moves it (`immovable`).
    if !body.mobile {
        return (Decision::Done(stand), Some(CleanroomMemory::default()));
    }
    let unit = match unit_of(world, ws, classes, body, policy) {
        Ok(unit) => unit,
        Err(error) => {
            ws.errors.push(error);
            return (Decision::Done(stand), None);
        }
    };
    let stand = Plan {
        clearance: unit.clearance(),
        ..stand
    };
    let mut memory = unit.memory;
    let intent = orders::intent_of(world, body.id);
    if !matches!(intent, Intent::Pursue { .. }) {
        memory.place = None;
    }
    let result = match intent {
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
        } => pursue(world, ws, &unit, &mut memory, (target, position, reach)),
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
        max_speed: body.max_speed,
        braking: (stance.deceleration < stance.stance_speed).then_some(stance.deceleration),
        memory: entity.cleanroom,
        ordinal: entity.active_route_ordinal(),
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
        let index = ws.cliff_routes.iter().position(|(k, _)| *k == key)?;
        let (_, layer) = ws.cliff_routes.get(index)?;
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

/// The route answer for `unit` toward `goal` (layer 1). An air body has no route (A18-2): the
/// goal is clamped into its domain and the direction is straight at it, the remaining distance
/// Euclidean. A ground body asks its route layer, following `group_goal`'s field if given;
/// `members` visits the group members' positions if the query starts a field
/// ([`RouteLayer::route_with_members`]).
fn route_to(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    goal: SimVec2,
    group_goal: Option<SimVec2>,
    members: impl FnOnce(&mut dyn FnMut(SimVec2)),
) -> Result<RouteAnswer, CleanroomError> {
    let (route, class) = match unit.layer {
        Layer::Air => return Ok(air_route(ws, unit, goal)),
        Layer::Ground {
            route: None, class, ..
        } => (
            ws.route.as_mut().ok_or(CleanroomError::MissingRules)?,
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
                .ok_or(CleanroomError::MissingRules)?
                .1,
            class,
        ),
    };
    let query = RouteQuery {
        position: unit.body.position,
        class,
        goal,
        group: group_goal.map(|goal| GroupGoal { goal, members: &[] }),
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
    Ok(Decision::Steer(steer_unit, with_jump(base, unit, &answer)))
}

/// A travelling or pursuing cliff jumper's plan carries the route's look-ahead point, toward
/// which its jump may begin this tick (A18-5).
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
    (target, position, reach): (EntityId, SimVec2, SimScalar),
) -> Result<Decision, CleanroomError> {
    let base = stand_plan(unit);
    let anchored = memory.mode == CleanroomMode::Attack;
    let slack = if anchored {
        orders::RANGE_SLACK_ANCHORED
    } else {
        orders::RANGE_SLACK_APPROACH
    };
    if let Some(strafe) = strafe_pass(world, unit, target, position)? {
        return strafe_run(ws, unit, memory, target, strafe);
    }
    let in_range = length(position - unit.body.position) <= reach + slack;
    let weapon = intent::weapon_of(world, unit.body.id);
    // No flyer seeks a melee engagement field, whose grid is stamped from ground belief (A18-2);
    // a melee flyer pursues directly.
    if weapon.is_some_and(|(_, melee)| melee) && !(in_range && anchored) && !unit.is_air() {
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
        no_detour,
        ..steer_unit(unit)
    };
    memory.intent_direction = answer.direction;
    memory.want_speed = want;
    let plan = with_jump(Plan { no_detour, ..base }, unit, &answer);
    Ok(Decision::Steer(steer_unit, plan))
}

/// The goal of a strafing pursuer this tick and its pass memory after it (the shared
/// [`crate::movement::strafe`] rule, B-229), or `None` when the weapon against `target` has no
/// strafe. Reads tick-start positions only; the memory is written back with the decision.
fn strafe_pass(
    world: &SimWorld,
    unit: &Unit,
    target: EntityId,
    target_at: SimVec2,
) -> Result<Option<(SimVec2, StrafeMemory)>, CleanroomError> {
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
    Ok(Some((
        goal,
        StrafeMemory {
            exit: memory.strafe_exit,
            progress_best: memory.progress_best,
            stalled_ticks: memory.stalled_ticks,
        },
    )))
}

/// A strafing pursuer flies its pass's goal at top speed and never anchors (A18-2; the shared
/// pass rule, plan `2026-12-03-movement-work-on-solver` D-S2).
fn strafe_run(
    ws: &mut CleanroomWorkspace,
    unit: &Unit,
    memory: &mut CleanroomMemory,
    target: EntityId,
    (goal, strafe): (SimVec2, StrafeMemory),
) -> Result<Decision, CleanroomError> {
    let base = Plan {
        strafe: Some(strafe),
        ..stand_plan(unit)
    };
    let answer = route_to(ws, unit, goal, None, |_| {})?;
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
        clearance: unit.clearance(),
        arrived: false,
        follow: FollowEdit::Keep,
        retarget: None,
        field: None,
        terrain: unit.terrain,
        jump_toward: None,
        strafe: None,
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
    let walls = match base.terrain {
        AIR_TERRAIN => None,
        GROUND_TERRAIN => Some(&ws.walls.as_ref().ok_or(CleanroomError::MissingRules)?.field),
        cliff => Some(
            &ws.cliff_walls
                .get(usize::from(cliff - GROUND_TERRAIN - 1))
                .ok_or(CleanroomError::MissingRules)?
                .1
                .field,
        ),
    };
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
    if let Some(strafe) = plan.strafe {
        entity.movement.strafe_exit = strafe.exit;
        entity.movement.progress_best = strafe.progress_best;
        entity.movement.stalled_ticks = strafe.stalled_ticks;
    }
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
    // A jumper that left the ground this tick is no body until it lands (A18-5).
    if !entity.takes_part_in_movement() {
        return;
    }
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
        terrain: plan.terrain,
    });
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
        contact::resolve(partition, &mut ws.grid, &terrains, params, &mut ws.scratch)?;
    }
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
