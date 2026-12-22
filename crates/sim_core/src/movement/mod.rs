//! Authored movement layers, atomic order admission and destination placement.
//!
//! Ground and conservative cliff movers share terrain navigation; Air only uses
//! map bounds and other Air colliders. A body meets terrain, structures and the map edge at its
//! terrain radius (`StarCraft` II `min(InnerRadius, Radius)`) and other bodies at its collision
//! radius; for Air the two are equal. Policies are derived from the
//! current catalog, never duplicated in authoritative state. Outcomes and scratch
//! buffers are derived evidence: consumers must drain outcomes after each tick and
//! surface invariant diagnostics before advancing an unhealthy match.

pub mod cleanroom;
pub mod cliff_jump;
pub(crate) mod collision;
pub(crate) mod concave;
pub(crate) mod contact;
mod flee;
pub(crate) mod frontier;
pub(crate) mod geometry;
mod grid;
pub mod groups;
pub(crate) mod horizon;
pub(crate) mod intent;
mod locomotion;
pub(crate) mod math;
mod ring;
pub mod solver;
mod strafe;
mod structure_reach;
pub(crate) mod tuning;
pub(crate) use locomotion::braking_speed;
pub(crate) use locomotion::shared_gates::{SharedMotion, SharedWalk, SharedWalkKind};
pub(crate) use locomotion::PreparedCast;
pub use math::MovementMathError;

use crate::world::stance_motion::StanceResearch;
use crate::world::switch_clock::{switch_clock, SwitchClock};
use crate::{Entity, SimWorld, SimulationDiagnostic, SteeringObstacle, UnitCatalog};
use sim_map::{GameMap, TerrainClass};
use sim_types::{
    AttackCommand, AttackOrigin, EntityId, FollowKind, MoverType, PerPlayer, PlayerId, SimScalar,
    SimVec2, Tick, UnitOrder,
};
use thiserror::Error;

/// Collision/navigation domain derived from the authored mover capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementLayer {
    /// Ground and specialized cliff variants whose traversal capability is unresolved.
    Ground,
    /// Flight inside the current map rectangle; ground obstacles do not apply.
    Air,
}

impl MovementLayer {
    /// Classifies a mover without changing weapon targetability or vision semantics.
    #[must_use]
    pub const fn from_mover(mover: MoverType) -> Self {
        match mover {
            MoverType::Air => Self::Air,
            MoverType::Ground | MoverType::CliffJumper | MoverType::CliffWalker => Self::Ground,
        }
    }
}

pub use sim_types::CollisionClass;

/// Corruption or arithmetic that cannot be represented, distinct from player error.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MovementInvariant {
    /// A malformed carrier relation invalidates independently requested world operations.
    #[error(transparent)]
    Transport(crate::transport::TransportInvariant),
    /// The clean-room pipeline (plan `2026-12-20-cleanroom-movement`) failed or reached a layer
    /// not built yet; the phase moved no unit.
    #[error(transparent)]
    Cleanroom(#[from] cleanroom::CleanroomError),
    /// Malformed buff/payment admission suppressed the operation before commit.
    #[error("entity {entity:?} admission: {source}")]
    Admission {
        /// Actor whose requested mutation was rejected.
        entity: EntityId,
        /// Exact typed rate/cost failure.
        source: crate::entity::EntityAdmissionError,
    },
    /// Checked movement operation failed before its authoritative commit.
    #[error("movement entity {entity:?}, {operation}: {source}")]
    Arithmetic {
        /// Actor whose current operation was suppressed.
        entity: EntityId,
        /// Stable phase or admission name.
        operation: &'static str,
        /// Typed numeric or input failure.
        source: MovementMathError,
    },
    /// Typed collision arithmetic failure for a particular actor pair.
    #[error("movement entity {entity:?}: {source}")]
    PushGeometry {
        /// First actor in deterministic pair order.
        entity: EntityId,
        /// Exact checked geometry error.
        source: crate::steering::PushGeometryError,
    },
    /// An existing actor's catalog definition cannot be resolved.
    #[error("movement entity {0:?} references a missing archetype")]
    MissingArchetype(EntityId),
    /// A mutable definition or actor state violates the movement contract.
    #[error("movement entity {entity:?}: {reason}")]
    InvalidState {
        /// Existing actor whose displacement is suppressed.
        entity: EntityId,
        /// Failed invariant, expressed in simulation units.
        reason: &'static str,
    },
    /// A cast that lays a structure (plan `2026-12-02-creep` D-10) met corrupt production state:
    /// the caster's player, the structure's archetype or the foundation's spawn.
    #[error("cast by entity {entity:?} could not lay its structure: {source}")]
    Production {
        /// The caster.
        entity: EntityId,
        /// The production invariant that failed.
        source: crate::production::ProductionInvariant,
    },
}

/// Ordinary Move/AttackMove rejection or an explicitly diagnosed invariant failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MovementAdmissionError {
    /// Carried actors cannot accept world-space movement intent.
    #[error("movement recipient {0:?} is carried")]
    LoadedRecipient(EntityId),
    /// Unsupported player slot.
    #[error("invalid movement player {0:?}")]
    InvalidPlayer(PlayerId),
    /// No selected actors.
    #[error("select at least one movement recipient")]
    EmptySelection,
    /// Selected actor does not exist.
    #[error("movement recipient {0:?} does not exist")]
    MissingRecipient(EntityId),
    /// Selected actor is owned by another player.
    #[error("movement recipient {0:?} is not owned by this player")]
    ForeignRecipient(EntityId),
    /// Selected actor is destroyed.
    #[error("movement recipient {0:?} is destroyed")]
    DeadRecipient(EntityId),
    /// The destination cannot contain this actor's terrain radius
    /// ([`crate::catalog::UnitArchetype::terrain_radius`]) inside the map.
    #[error("movement destination lies outside the terrain-radius map domain of {0:?}")]
    OutsideDomain(EntityId),
    /// This API only admits `Move`, `AttackMove` and `Follow` orders.
    #[error("movement admission requires Move, AttackMove or Follow")]
    UnsupportedOrder,
    /// The unit a follow names does not exist (plan `2026-11-26-follow-order` D-2).
    #[error("follow target {0:?} does not exist")]
    FollowTargetMissing(EntityId),
    /// The unit a follow names is destroyed.
    #[error("follow target {0:?} is destroyed")]
    FollowTargetDead(EntityId),
    /// The unit a follow names is carried in a transport or housed in a structure.
    #[error("follow target {0:?} is carried or housed")]
    FollowTargetAway(EntityId),
    /// The unit a follow names is a structure, immobile by its archetype: a structure is no body
    /// (B-131), so a move on one stays a point move.
    #[error("follow target {0:?} is a structure")]
    FollowTargetImmobile(EntityId),
    /// Authoritative state is malformed; also emitted through diagnostics.
    #[error(transparent)]
    Invariant(#[from] MovementInvariant),
}

/// Accepted scheduling intent, not proof that recipients reached their destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovementReceipt {
    /// Number of distinct recipients whose orders were committed.
    pub recipient_count: usize,
}

/// One command-level result correlated to the original tick bundle command index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementOutcome {
    /// Incremented execution tick, matching production outcome semantics.
    pub tick: Tick,
    /// Index in the exact `TickBundle.commands` processed in this tick.
    pub command_index: usize,
    /// Issuing player; retained on invalid-player rejection.
    pub player: PlayerId,
    /// Atomic selection result. Normal rejection is nonfatal.
    pub result: Result<MovementReceipt, MovementAdmissionError>,
}

/// What became of a unit's route, for callers that must show or react to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteOutcomeKind {
    /// The destination cannot be reached, so the order now ends at the nearest point that can. Two
    /// orders produce it: a move to an unreachable point, which walks there and ends, and an
    /// explicit attack on a target that no route brings within weapon reach, which walks there
    /// and ends unless the target comes within reach on the way (plan
    /// `2026-12-11-unreachable-attack-target` D-1); `requested` is then the target's position.
    Retargeted {
        /// Destination in the order as issued, in world units.
        requested: SimVec2,
        /// Nearest reachable point the unit walks to instead, in world units.
        reachable: SimVec2,
    },
    /// No point closer to the destination is reachable from here; the order ended.
    Unreachable,
    /// The unit stopped getting closer for too long; the order ended where it stands.
    NoProgress,
    /// An attack order ended because its target has no route the unit may take.
    PursuitAbandoned {
        /// The target given up on.
        target: EntityId,
    },
    /// A chase that would have been given up walks to the point where it touches its target
    /// structure's shape instead (plan `2026-12-11-melee-reach-to-small-structures` D-1 to D-3,
    /// B-348): the route search ended at a cell centre outside the weapon band, or found nothing
    /// nearer than the chaser's own cell beside the structure. Diagnostic, never hashed.
    ReachedStructureContact {
        /// The structure chased.
        target: EntityId,
        /// The contact point the route now ends at, in world units.
        point: SimVec2,
    },
    /// The unit stood where no ground unit may (a structure was placed on it, a builder came out of
    /// a cancelled one on a resource node) and was set on the nearest ground it fits on, before
    /// anyone moved. Its order goes on.
    Relocated {
        /// Where it stood, in world units.
        from: SimVec2,
        /// Where it was set, in world units.
        to: SimVec2,
    },
    /// The unit stands where no ground unit may and there is no ground it fits on: it stays where
    /// it is until some opens. Reported on the first such tick.
    Stranded,
    /// A route group member ran the restricted search for its group's lane (plan
    /// `2026-11-10-group-routing`, D-4 step 5): its own route was in another lane.
    GroupLane {
        /// The member's group.
        group: groups::RouteGroupId,
        /// Length of the member's own shortest route, in world units.
        own_length: SimScalar,
        /// Length of the shortest route in the group's lane, in world units; `None` when the
        /// lane admits no route for the member.
        lane_length: Option<SimScalar>,
        /// Whether the member walks the lane route (it is within the tolerance).
        adopted: bool,
    },
}

/// One unit's route event during a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteOutcome {
    /// Executed tick that produced this event.
    pub tick: Tick,
    /// Unit concerned.
    pub entity: EntityId,
    /// What happened.
    pub kind: RouteOutcomeKind,
}

/// Exact destination placement rejection; no nearest-free substitution is performed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DisplacementAdmissionError {
    /// Foundation relocation requires an atomic map-placement workflow.
    #[error("registered foundation {0:?} cannot be teleported or unloaded")]
    RegisteredFoundation(EntityId),
    /// Requested actor is absent.
    #[error("placement actor {0:?} does not exist")]
    MissingEntity(EntityId),
    /// A destroyed actor cannot be placed.
    #[error("placement actor {0:?} is destroyed")]
    DeadEntity(EntityId),
    /// The actor's terrain radius crosses a map boundary.
    #[error("placement for {0:?} crosses map bounds")]
    OutsideDomain(EntityId),
    /// Ground footprint contains disconnected terrain or occupied structure cells.
    #[error("placement for {0:?} has a blocked ground footprint")]
    Terrain(EntityId),
    /// A living unit in the same collision layer occupies the requested circle. Never a
    /// registered structure: structures refuse a point through their footprint, as `Terrain`
    /// (plan `2026-11-18-structure-contact`, B-131).
    #[error("placement is occupied by {0:?}")]
    Occupied(EntityId),
    /// Invalid live definitions; callers must report this as corruption.
    #[error(transparent)]
    Invariant(#[from] MovementInvariant),
}

/// One ring scanned this tick (P8): its target, the walker radius and ring radius it was scanned
/// for, and the span of its tagged intervals.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RingCacheEntry {
    key: (EntityId, SimScalar, SimScalar),
    span: (usize, usize),
}

#[derive(Default)]
pub(crate) struct MovementWorkspace {
    pub outcomes: Vec<MovementOutcome>,
    /// Faults met while advancing this tick's cliff jumps, reported once the advance ends
    /// ([`SimWorld::advance_cliff_jumps`]); retained so steady state allocates nothing.
    jump_faults: Vec<MovementInvariant>,
    pub route_outcomes: Vec<RouteOutcome>,
    pub path_searches: u64,
    /// Steering obstacles, one list per collision class ([`CollisionClass::index`]); sized to
    /// the catalog's [`UnitCatalog::collision_class_count`] at the first movement phase and kept,
    /// so steady state allocates nothing.
    pub obstacles: Vec<Vec<SteeringObstacle>>,
    /// One body grid per collision class, sized as [`Self::obstacles`].
    grids: Vec<grid::BodyGrid>,
    /// The largest collision radius per collision class this tick, sized as [`Self::obstacles`].
    largest_radius: Vec<SimScalar>,
    neighbours: Vec<SteeringObstacle>,
    recipients: Vec<EntityId>,
    entries: Vec<locomotion::MotionEntry>,
    /// Whether `entries` came from this tick's movement phase and may serve collision.
    entries_are_fresh: bool,
    bodies: Vec<collision::CollisionBody>,
    pushes: Vec<collision::BodyPush>,
    collision_grid: grid::BodyGrid,
    /// The legacy collision pass's largest radius per collision class ([`largest_by_class`]).
    class_largest: Vec<SimScalar>,
    pair_scratch: Vec<usize>,
    /// The contact solver's retained buffers (plan `2026-11-20-contact-solver` C-1).
    pub(crate) solver: solver::ContactSolver,
    /// Averaged iterations the contact solver ran in the latest collision phase, C-3′'s extension
    /// included; 0 under the legacy pipeline. Derived output for the cost report and the probe
    /// counter of plan `2026-11-26-friend-crowd-overlap`: never read by the simulation, never
    /// hashed.
    contact_iterations: u16,
    /// Pair-list rebuilds of the contact solver in the latest collision phase (Verlet rule).
    /// Derived output for the cost report, like [`Self::contact_iterations`].
    contact_rebuilds: u8,
    /// Contact corrections cut back or dropped in the latest collision phase to keep a
    /// creep-bound body within reach of creep (plan `2026-12-15-swarm-playable` D-9). Derived
    /// output for tests and the plan's counters: never read by the simulation, never hashed.
    contact_creep_holds: u32,
    phase_ids: Vec<EntityId>,
    pursuits: Vec<(locomotion::MotionEntry, EntityId, AttackOrigin)>,
    /// Each movement actor's position and last displacement when the phase began, sorted by
    /// entity id (plan `2026-11-20-contact-solver` Amendment 7 and WP5: the ring rule and, under
    /// the solver pipeline, the pursuit read it).
    tick_start: Vec<(EntityId, SimVec2, SimVec2)>,
    /// The ring rule's blocked arcs, cleared per chase (Amendment 7, item 2).
    ring_intervals: Vec<concave::ArcInterval>,
    /// Overflow segment buffer for [`concave::FreeArcList::subtract_intervals`].
    arc_scratch: Vec<(u32, u32)>,
    /// Retained entity-id buffer for `frontier.rs` spillover candidate scans.
    frontier_ids: Vec<EntityId>,
    /// Retained per-tick target ring cache entries for `frontier.rs` (`WP7`).
    frontier_ring_cache: Vec<frontier::FrontierRingCacheEntry>,
    frontier_ring_used: usize,
    /// Retained tagged body intervals for `frontier_ring_cache`.
    frontier_ring_bodies: Vec<frontier::CachedRingBody>,
    /// Retained located terrain intervals for `frontier_ring_cache` (`D-H7f` rule 1).
    frontier_ring_terrain: Vec<concave::ArcInterval>,
    /// This tick's carved bearing arcs (`D-H7f` rule 2), each with its `frontier_ring_cache` slot.
    frontier_ring_carves: Vec<(usize, frontier::CarvedArc)>,
    /// This tick's pocket verdicts (`D-H7h` clauses 2 and 3), each keyed by its
    /// `frontier_ring_cache` slot, free arc and sealing body.
    frontier_pocket_verdicts: Vec<frontier::PocketVerdict>,
    /// Per body interval of `ring_intervals` built by the frontier: the index in this tick's
    /// steering list of the settled friend that cast it, or `None` (`D-H7h`).
    ring_body_tags: Vec<Option<usize>>,
    /// Retained scratch buffers for `horizon.rs` polar-horizon steering.
    horizon_scratch: horizon::HorizonScratch,
    /// Entities whose non-queued orders were freshly replaced by player commands this tick.
    pub(crate) fresh_command_ids: Vec<EntityId>,
    /// P8 (plan Amendment 11): this tick's rings already scanned, the first `ring_cache_used`
    /// of them, each with its span of `ring_tagged`.
    ring_cache: Vec<RingCacheEntry>,
    ring_cache_used: usize,
    /// The blocking intervals of the rings scanned this tick, each tagged with its body.
    ring_tagged: Vec<(EntityId, Result<concave::ArcInterval, MovementMathError>)>,
    /// Whether the ring interval cache is switched off ([`SimWorld::set_ring_interval_cache`]);
    /// only the test that proves the cache exact does so.
    ring_cache_disabled: bool,
    casts: Vec<(locomotion::MotionEntry, PreparedCast)>,
    reach_cache: Option<locomotion::ReachCache>,
    /// Each actor's committed proposal velocity of the latest movement phase, by entity id once
    /// the phase ends (plan `2026-11-19-crowd-edge-steering` D-5). Derived output for the
    /// reversal meter: never read by the simulation, never hashed, snapshotted or replayed.
    proposed_steps: Vec<(EntityId, SimVec2)>,
    /// Per player: knowledge of the map changed, so every route is looked at this tick.
    pub recheck_routes: PerPlayer<bool>,
    seen_nav_version: u32,
    /// The determinism probe of plan `2026-11-27-gated-movement` (R-13, H-3): the offset by which
    /// the movement phase rotates the order it visits its actors in, and the collision phase the
    /// order it fills the contact solver in ([`SimWorld::set_movement_order_rotation`]). 0, the
    /// shipped order, in every world no probe touched. Never hashed, snapshotted or replayed.
    order_rotation: u32,
    /// `Horizon` only (plan `2026-11-28-unified-crowd-horizon` WP6): the units attacking at the
    /// tick's start, whose attack target stood in their weapon band in the tick-start snapshot,
    /// sorted by id; built once per tick by the movement phase before any body moves. Each carries
    /// its target and weapon band ([`AttackBand`]), by which the contact solver keeps it in band.
    attacking_at_start: Vec<(EntityId, AttackBand)>,
    /// The clean-room pipeline's previous-tick snapshot (plan `2026-12-20-cleanroom-movement`
    /// D-3), rebuilt at the start of its movement phase and retained, so steady state allocates
    /// nothing. Empty under the other pipelines. Not hashed: a function of hashed state.
    pub(crate) cleanroom_snapshot: cleanroom::snapshot::CleanroomSnapshot,
    /// The clean-room pipeline's workspace (plan `2026-12-20-cleanroom-movement` WP-C5): the
    /// route layer and true walls, built lazily on the first `Cleanroom` tick so other pipelines
    /// pay nothing, and the per-tick scratch. Not hashed (`cleanroom::tick`, A9-6).
    pub(crate) cleanroom: cleanroom::tick::CleanroomWorkspace,
}

/// An attacking unit's target and weapon band at the tick's start (`Horizon` only, plan
/// `2026-11-28-unified-crowd-horizon` WP6): the centre distances, world units, between which its
/// weapon reaches that target, both radii included, as the pursuit measures them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AttackBand {
    /// The unit's attack target.
    pub target: EntityId,
    /// The nearest centre distance the weapon reaches, world units; zero when it has no minimum.
    pub min: SimScalar,
    /// The farthest centre distance the weapon reaches, world units.
    pub max: SimScalar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MotionPolicy {
    pub layer: MovementLayer,
    /// The body's size against other bodies (`collision_radius`), in world units.
    pub radius: SimScalar,
    /// The body's disc against terrain, structures and the map edge (`terrain_radius`), in world
    /// units; `0 < terrain_radius <= radius`. Read through [`Self::terrain_radius`].
    pub terrain: SimScalar,
    /// Which bodies this one touches (plan `2026-11-25-collision-classes` D-1, resolved by
    /// [`collision_class_of`]): two bodies steer around, push and block each other only when
    /// their classes touch ([`CollisionClass::touches`]). Terrain still follows [`Self::layer`].
    pub class: CollisionClass,
    /// The terrain class the body's routes are searched in (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-4): its cliff traversal's step for a cliff walker
    /// or jumper ([`cliff_traversal_of`]), else [`TerrainClass::GROUND`]. Read by route searches,
    /// route checks and the reach cache.
    pub route_class: TerrainClass,
    /// The terrain class the body's steps are clamped in (D-4): the walker's step, and ground
    /// for every other body, a jumper included (it crosses only by jumping). Read by every
    /// terrain test of a step, a contact, a placement and the origin invariant.
    pub step_class: TerrainClass,
    /// Whether the body is a cliff jumper in a stance that crosses cliffs (D-5, D-6): its jump
    /// spec is its archetype's `cliff_traversal.jump`, read where a jump begins. A flag, not the
    /// spec, keeps this copied policy small.
    pub jumps: bool,
    /// For a creep-bound body (a larva body with `requires_creep`, 5.0.14 `Mover Creep`; plan
    /// `2026-12-15-swarm-playable` D-9), its reach of creep in world units: its collision radius
    /// plus the body's radius bonus, the death test's. A contact correction must end with creep
    /// within it ([`crate::larva::hold_to_creep`]). `None` for every other body. Derived from
    /// the archetype's capability, never from its identity.
    pub creep_reach: Option<SimScalar>,
}

impl MotionPolicy {
    /// The policy of `entity` on `map`, its archetype read from `catalog` and its stance's
    /// researched class from `research` (plan `2026-12-08-zerg-burrow` D-4).
    pub fn resolve(
        catalog: &UnitCatalog,
        map: &GameMap,
        research: StanceResearch<'_>,
        entity: &Entity,
    ) -> Result<Self, MovementInvariant> {
        let arch = catalog
            .get(entity.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(entity.id))?;
        let radius = arch.collision_radius;
        if radius <= SimScalar::ZERO
            || i128::from(radius.raw()) * 2 > (i128::from(map.width().min(map.height())) << 32)
        {
            return Err(MovementInvariant::InvalidState {
                entity: entity.id,
                reason: "collision radius must be positive and fit inside the map",
            });
        }
        let terrain = entity.locomotion(arch).terrain_radius;
        if terrain <= SimScalar::ZERO || terrain > radius {
            return Err(MovementInvariant::InvalidState {
                entity: entity.id,
                reason: "terrain radius must be positive and at most the collision radius",
            });
        }
        let layer = MovementLayer::from_mover(entity.locomotion(arch).mover_type);
        // Terrain does not touch an air body, and its domain (`contains`) reads the terrain
        // radius, so an air body's must be its collision radius (plan D-2).
        if layer == MovementLayer::Air && terrain != radius {
            return Err(MovementInvariant::InvalidState {
                entity: entity.id,
                reason: "an air body's terrain radius must equal its collision radius",
            });
        }
        let class = collision_class_of((catalog, research), entity, arch, layer);
        if class.index() >= catalog.collision_class_count() {
            return Err(MovementInvariant::InvalidState {
                entity: entity.id,
                reason: "collision class lies outside the catalog's classes",
            });
        }
        let traversal = cliff_traversal_of(entity, arch, layer);
        let (route_class, step_class) = terrain_classes_for(traversal);
        let jumps = traversal.is_some_and(|spec| spec.is_jumper());
        let creep_reach = arch
            .capabilities
            .larva_body
            .filter(|body| body.requires_creep)
            .map(|body| radius + body.creep_radius_bonus);
        Ok(Self {
            layer,
            radius,
            terrain,
            class,
            route_class,
            step_class,
            jumps,
            creep_reach,
        })
    }

    /// The radius of the body's disc against terrain, structures and the map edge, in world
    /// units (plan `2026-11-11-contact-and-missiles` D-1, plan `2026-11-18-inner-radius` D-5):
    /// the archetype's `terrain_radius`, `StarCraft` II's `min(InnerRadius, Radius)`. Bodies
    /// meet each other at [`Self::radius`].
    pub const fn terrain_radius(self) -> SimScalar {
        self.terrain
    }

    pub fn validate_origin(self, map: &GameMap, actor: &Entity) -> Result<(), MovementInvariant> {
        if !self.contains(map, actor.position) {
            return Err(MovementInvariant::InvalidState {
                entity: actor.id,
                reason: "actor is outside its current terrain-radius movement domain",
            });
        }
        if self.layer == MovementLayer::Ground
            && !SimWorld::is_position_pathable_in(
                map,
                self.step_class,
                actor.position,
                actor.position,
            )
        {
            return Err(MovementInvariant::InvalidState {
                entity: actor.id,
                reason: "Ground actor's current center is not traversable terrain",
            });
        }
        Ok(())
    }

    /// Whether the body's terrain disc at `point` lies inside the map: the map edge is a wall,
    /// so the domain uses the same radius as the routes and the contact rule (plan
    /// `2026-11-18-inner-radius` D-7).
    pub fn contains(self, map: &GameMap, point: SimVec2) -> bool {
        let r = i128::from(self.terrain_radius().raw());
        let x = i128::from(point.x.raw());
        let y = i128::from(point.y.raw());
        x - r >= 0
            && y - r >= 0
            && x + r <= (i128::from(map.width()) << 32)
            && y + r <= (i128::from(map.height()) << 32)
    }

    pub fn permits_segment(self, map: &GameMap, start: SimVec2, end: SimVec2) -> bool {
        if !self.contains(map, end) {
            return false;
        }
        match self.layer {
            MovementLayer::Air => self.contains(map, start),
            MovementLayer::Ground => {
                SimWorld::is_position_pathable_in(map, self.step_class, start, end)
            }
        }
    }
}

/// The `(route class, step class)` of a ground body moving with cliff traversal `traversal`
/// (plan `2026-12-10-cliff-walkers-and-jumpers` D-4): both its step for a walker; its step and
/// ground for a jumper, which crosses only by jumping; ground and ground without a traversal.
fn terrain_classes_for(
    traversal: Option<sim_types::CliffTraversalSpec>,
) -> (TerrainClass, TerrainClass) {
    match traversal {
        None => (TerrainClass::GROUND, TerrainClass::GROUND),
        Some(spec) => {
            let route = TerrainClass::with_step(spec.max_level_step);
            (
                route,
                if spec.is_jumper() {
                    TerrainClass::GROUND
                } else {
                    route
                },
            )
        }
    }
}

/// The cliff traversal `entity` (archetype `arch`, movement layer `layer`) moves with now (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-1, D-4): its archetype's
/// [`sim_types::ArchetypeCapabilities::cliff_traversal`] while it is a ground body in a stance
/// with no locomotion of its own, `None` otherwise. Catalog validation puts the spec on a cliff
/// mover's default stance only and refuses a mode whose locomotion is a cliff mover, so a mode
/// that authors its own locomotion moves as that locomotion says, without the spec. Read from
/// data, never from a unit identity or a `MoverType`.
pub(crate) fn cliff_traversal_of(
    entity: &Entity,
    arch: &crate::UnitArchetype,
    layer: MovementLayer,
) -> Option<sim_types::CliffTraversalSpec> {
    let own_locomotion = entity
        .active_mode
        .as_deref()
        .and_then(|mode| arch.get_mode(mode))
        .is_some_and(|mode| mode.locomotion.is_some());
    (layer == MovementLayer::Ground && !own_locomotion)
        .then_some(arch.capabilities.cliff_traversal)
        .flatten()
}

/// The collision class of `entity` (archetype `arch`, movement layer `layer`), resolved in the
/// order of plan `2026-11-25-collision-classes` D-2, after the class its owner's research gives
/// its stance (plan `2026-12-08-zerg-burrow` D-4, read from `research` with the class names of
/// `catalog`), for the stance [`body_stance`] names:
/// 0. the researched class of that stance, when a completed `ModifyModeMotion` sets one;
/// 1. that stance's authored class, when the mode authors one;
/// 2. else [`CollisionClass::BURROWED`] when that stance is burrowed (B-93);
/// 3. else its archetype's authored class;
/// 4. else [`CollisionClass::GROUND`] or [`CollisionClass::AIR`] by the stance's layer.
///
/// The stance is the one the unit is in (as [`Entity::is_burrowed`] reads it), except that a
/// unit channelling a switch past its `Collide` tick already has the class of the stance the
/// switch leads to (plan `2026-12-14-morph-sections` D-1, 5.0.14's `Collide` section; Q0069).
/// Only the class changes there: `layer` and everything else keep the stance the unit is in.
///
/// With no class authored anywhere this is the class the movement code always had: ground 0,
/// air 1, burrowed 2.
pub(crate) fn collision_class_of(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
    arch: &crate::UnitArchetype,
    layer: MovementLayer,
) -> CollisionClass {
    match body_stance(entity, arch, research) {
        BodyStance::Settled => stance_class(
            (catalog, research),
            entity,
            arch,
            (active_stance(entity, arch), layer),
        ),
        BodyStance::Collided(stance) => {
            let layer = MovementLayer::from_mover(arch.locomotion_in(stance).mover_type);
            stance_class((catalog, research), entity, arch, (stance, layer))
        }
    }
}

/// Which stance's collision class a body has ([`body_stance`]).
enum BodyStance<'a> {
    /// The stance the unit is in.
    Settled,
    /// The stance its running switch leads to (`None`: the default stance), whose `Collide`
    /// tick the channel has reached.
    Collided(Option<&'a sim_types::UnitModeSpec>),
}

/// Whether `entity`'s body (archetype `arch`) has the class of its own stance or, past its
/// running switch's `Collide` tick (read on the switch clock, timed by `research`), the class of
/// the stance the switch leads to (plan `2026-12-14-morph-sections` D-1).
fn body_stance<'a>(
    entity: &Entity,
    arch: &'a crate::UnitArchetype,
    research: StanceResearch<'_>,
) -> BodyStance<'a> {
    switch_clock(entity, arch, research)
        .filter(SwitchClock::collided)
        .map_or(BodyStance::Settled, |clock| {
            BodyStance::Collided(clock.destination())
        })
}

/// The mode `entity` (of archetype `arch`) is in, `None` for its default stance.
fn active_stance<'a>(
    entity: &Entity,
    arch: &'a crate::UnitArchetype,
) -> Option<&'a sim_types::UnitModeSpec> {
    entity
        .active_mode
        .as_deref()
        .and_then(|mode| arch.get_mode(mode))
}

/// The collision class a unit `entity` of archetype `arch` has in `stance` (`None`: the default
/// stance) on `layer`: steps 0 to 4 of [`collision_class_of`], the research override of
/// `entity`'s owner first. The one rule for a settled stance and for the stance a switch leads
/// to (plan `2026-12-14-morph-sections` D-1).
pub(crate) fn stance_class(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
    arch: &crate::UnitArchetype,
    (stance, layer): (Option<&sim_types::UnitModeSpec>, MovementLayer),
) -> CollisionClass {
    research
        .class_override_in(catalog, entity.owner, arch, stance)
        .unwrap_or_else(|| authored_stance_class(arch, stance, layer))
}

/// The collision class of `entity` (archetype `arch`, movement layer `layer`) by its stance's
/// data alone, steps 1 to 4 of [`collision_class_of`] for the stance it is in: what a mode
/// transition changes, so the transition knows whether to reset the unit's movement memory
/// (plan `2026-12-08-zerg-burrow` D-5).
pub(crate) fn authored_collision_class(
    entity: &Entity,
    arch: &crate::UnitArchetype,
    layer: MovementLayer,
) -> CollisionClass {
    authored_stance_class(arch, active_stance(entity, arch), layer)
}

/// Steps 1 to 4 of [`collision_class_of`] for `stance` (`None`: the default stance) of `arch`
/// on `layer`: the stance's authored class, else burrowed, else the archetype's, else by layer.
/// Catalog data only; catalog validation reads it to know whether a switch changes the class.
pub(crate) fn authored_stance_class(
    arch: &crate::UnitArchetype,
    stance: Option<&sim_types::UnitModeSpec>,
    layer: MovementLayer,
) -> CollisionClass {
    if let Some(class) = stance.and_then(|mode| mode.collision_class) {
        return class;
    }
    if stance.is_some_and(|mode| mode.burrowed) {
        return CollisionClass::BURROWED;
    }
    arch.collision_class.unwrap_or(match layer {
        MovementLayer::Ground => CollisionClass::GROUND,
        MovementLayer::Air => CollisionClass::AIR,
    })
}

/// Fills `largest` with the largest radius of each collision class among `bodies`, indexed by
/// [`CollisionClass::index`]: one entry per class up to the largest index met, `0` for a class
/// with no body. The pair reach of both contact pipelines reads it.
// PERFORMANCE RATIONALE:
// Why: The pair search runs every tick over every body; a fresh table per call would allocate.
// What: The caller keeps the `Vec` between ticks; it is cleared and grown only to the largest
// class index met, so steady state reuses its capacity.
// Trade-off: A table owned by the caller instead of a local array, for no allocation per tick.
pub(crate) fn largest_by_class(
    largest: &mut Vec<SimScalar>,
    bodies: impl IntoIterator<Item = (CollisionClass, SimScalar)>,
) {
    largest.clear();
    for (class, radius) in bodies {
        let index = class.index();
        if index >= largest.len() {
            largest.resize(index + 1, SimScalar::ZERO);
        }
        largest[index] = largest[index].max(radius);
    }
}

/// The index at which a visit of `len` items rotated by `offset` places starts: `offset mod
/// len`, 0 for an empty list ([`SimWorld::set_movement_order_rotation`]).
pub(crate) fn rotation_start(offset: u32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    usize::try_from(offset).map_or(0, |offset| offset % len)
}

/// `items` visited from [`rotation_start`] to the end and then from the start, each once: the
/// order of the determinism probe ([`SimWorld::set_movement_order_rotation`]). Offset 0 visits
/// `items` in order.
pub(crate) fn rotated<T>(items: &[T], offset: u32) -> impl Iterator<Item = &T> {
    let (wrapped, first) = items.split_at(rotation_start(offset, items.len()));
    first.iter().chain(wrapped)
}

/// Exact circle overlap without overflow even for extreme signed setup coordinates.
pub(crate) fn circles_overlap(a: SimVec2, ar: SimScalar, b: SimVec2, br: SimScalar) -> bool {
    let dx = (i128::from(a.x.raw()) - i128::from(b.x.raw())).unsigned_abs();
    let dy = (i128::from(a.y.raw()) - i128::from(b.y.raw())).unsigned_abs();
    let sum = (i128::from(ar.raw()) + i128::from(br.raw())).unsigned_abs();
    dx < sum && dy < sum && dx * dx < sum * sum - dy * dy
}

impl SimWorld {
    /// Switches the ring interval cache of the solver pipeline (plan `2026-11-20-contact-solver`
    /// Amendment 11, P8) on or off. It is on in every world; the cache is exact, so the switch
    /// changes no result, and it exists for the test that proves that.
    pub fn set_ring_interval_cache(&mut self, enabled: bool) {
        self.movement.ring_cache_disabled = !enabled;
    }

    /// Rotates the order in which the movement phase visits its actors, and the collision phase
    /// fills the contact solver, by `offset` places, every tick from now on: the determinism
    /// probe of plan `2026-11-27-gated-movement` (R-13, the harness's permutation mode, H-3).
    ///
    /// The entity ids, and so every id-based tie-break, stay as they are; only the processing
    /// order inside a tick changes, so a world that plays differently under two offsets depends
    /// on that order. Offset 0 is the shipped order, and a world on which this was never called
    /// plays exactly as one set to 0. The offset is not part of the world's state: it is never
    /// hashed, snapshotted or replayed, and nothing resets it. No production path calls this.
    pub fn set_movement_order_rotation(&mut self, offset: u32) {
        self.movement.order_rotation = offset;
    }

    /// The offset of [`Self::set_movement_order_rotation`]; 0 unless a probe set it.
    #[must_use]
    pub fn movement_order_rotation(&self) -> u32 {
        self.movement.order_rotation
    }

    /// The target and weapon band of `id` when it was attacking at the tick's start under the
    /// `Horizon` pipeline (`None` otherwise, and under every other pipeline).
    pub(crate) fn attack_band_at_tick_start(&self, id: EntityId) -> Option<AttackBand> {
        let attacking = &self.movement.attacking_at_start;
        attacking
            .binary_search_by_key(&id, |&(entity, _)| entity)
            .ok()
            .map(|index| attacking[index].1)
    }

    /// Returns command-level movement results since the latest tick clear/drain.
    #[must_use]
    pub fn movement_outcomes(&self) -> &[MovementOutcome] {
        &self.movement.outcomes
    }

    /// Drains outcomes without discarding capacity. Consume after every tick before
    /// catch-up advances again; indices belong to that exact tick's input bundle.
    pub fn drain_movement_outcomes(&mut self) -> std::vec::Drain<'_, MovementOutcome> {
        self.movement.outcomes.drain(..)
    }

    /// Route events of the latest tick. Derived output, excluded from checksums and never
    /// consulted by the simulation; cleared at the start of every tick.
    #[must_use]
    pub fn route_outcomes(&self) -> &[RouteOutcome] {
        &self.movement.route_outcomes
    }

    /// The step `id` proposed in the latest movement phase, world units per tick: the velocity of
    /// its committed motion proposal, before collision corrected it (plan
    /// `2026-11-19-crowd-edge-steering` D-5). `None` when `id` took no part in that phase, or
    /// its action was a cast rather than a motion. Derived output, excluded from checksums and
    /// never consulted by the simulation, like [`Self::route_outcomes`].
    #[must_use]
    pub fn proposed_step(&self, id: EntityId) -> Option<SimVec2> {
        let steps = &self.movement.proposed_steps;
        steps
            .binary_search_by_key(&id, |&(entity, _)| entity)
            .ok()
            .map(|index| steps[index].1)
    }

    /// Averaged iterations the contact solver ran in the latest collision phase (plan
    /// `2026-11-20-contact-solver` C-1, the early stop), C-3′'s extension past the catalog's
    /// `contact.iterations` included (plan `2026-11-26-friend-crowd-overlap` §4.1); 0 under the
    /// legacy pipeline. Derived output for the cost report and the trace's extension counters,
    /// excluded from checksums and never consulted by the simulation.
    #[must_use]
    pub fn contact_iterations(&self) -> u16 {
        self.movement.contact_iterations
    }

    /// Contact corrections cut back or dropped in the latest collision phase to keep a
    /// creep-bound body within reach of creep (plan `2026-12-15-swarm-playable` D-9, B-282).
    /// Derived output, excluded from checksums and never consulted by the simulation.
    #[must_use]
    pub fn contact_creep_holds(&self) -> u32 {
        self.movement.contact_creep_holds
    }

    /// Pair-list rebuilds of the contact solver in the latest collision phase (plan
    /// `2026-11-20-contact-solver` Amendment 1, the Verlet rule); 0 under the legacy pipeline.
    /// Derived output for the cost report, excluded from checksums.
    #[must_use]
    pub fn contact_rebuilds(&self) -> u8 {
        self.movement.contact_rebuilds
    }

    /// Total pathfinder searches this world has run. Derived output for tests and benchmarks.
    #[must_use]
    pub fn path_search_count(&self) -> u64 {
        self.movement.path_searches
    }

    pub(crate) fn report_movement_invariant(&mut self, source: MovementInvariant) {
        self.tick_diagnostics
            .push(SimulationDiagnostic::MovementInvariant {
                tick: Tick(self.current_tick),
                source,
            });
    }

    /// Atomically admits one `Move`, `AttackMove` or `Follow` order for all unique selected actors; a
    /// `Follow` is admitted by its own rule (plan `2026-11-26-follow-order` D-2): a live,
    /// uncarried, unhoused target that is no structure, taken by the mobile members other than the
    /// target, and for `AcquireMove` by those with an A command.
    /// An `AttackMove` reaches only the actors that are mobile in their settled stance and
    /// whose settled stance has an A command; the others are filtered out of the selection
    /// rather than refusing it, and a command left with no recipient is admitted and changes
    /// nothing (plan `2026-11-24-attack-orders` D-9). A non-queued `Move` is filtered the same
    /// way to the actors mobile in their settled stance (plan `2026-11-23-stance-checked-orders`
    /// Amendment 1, B-176).
    /// Queuing preserves existing orders; replacement preserves normal weapon interruption.
    /// Destination coordinates are world units, validated against each actual radius.
    ///
    /// # Errors
    /// Rejects the entire selection before mutation on invalid recipients or domain.
    /// Malformed live definitions additionally emit a fatal simulation diagnostic.
    pub fn try_issue_movement(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) -> Result<MovementReceipt, MovementAdmissionError> {
        if let Err(source) = self.validate_transport_links() {
            let error = MovementInvariant::Transport(source);
            self.report_movement_invariant(error.clone());
            return Err(error.into());
        }
        self.admit_movement_order(player, recipients, order, queue)
    }

    /// Admits a move, an attack-move or a follow after the transport links were validated: a
    /// `Follow` by [`Self::issue_follow_prevalidated`], every other order by
    /// [`Self::issue_movement_prevalidated`].
    pub(crate) fn admit_movement_order(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) -> Result<MovementReceipt, MovementAdmissionError> {
        match *order {
            UnitOrder::Follow { target, kind } => {
                self.issue_follow_prevalidated(player, recipients, target, kind, queue)
            }
            _ => self.issue_movement_prevalidated(player, recipients, order, queue),
        }
    }

    /// Atomically admits one `Follow` order on `target` for all unique selected actors (plan
    /// `2026-11-26-follow-order` D-2). The selection is checked as for a move; the target must
    /// be a live, uncarried, unhoused unit of any owner that is not a structure. The takers are
    /// the recipients that are mobile in their settled stance, other than the target itself,
    /// and, for [`FollowKind::AcquireMove`], whose settled stance has an A command; the others are
    /// filtered out, as an `AttackMove` filters its takers, and a command with no taker is
    /// admitted and changes nothing. A follow is no route order: it forms no route group.
    ///
    /// # Errors
    /// Rejects the entire selection before mutation on an invalid player, recipient or target.
    pub(crate) fn issue_follow_prevalidated(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        target: EntityId,
        kind: FollowKind,
        queue: bool,
    ) -> Result<MovementReceipt, MovementAdmissionError> {
        let prepared = self.validate_follow_order(player, recipients, target);
        if let Err(MovementAdmissionError::Invariant(ref error)) = prepared {
            self.report_movement_invariant(error.clone());
        }
        prepared?;
        // PERFORMANCE RATIONALE:
        // Why: Repeated prefix searches make large selections quadratic.
        // What: Reuse the movement admission's sorted, deduplicated ID buffer.
        // Trade-off: Capacity grows at selection high-water marks, as for a move.
        self.movement.recipients.clear();
        self.movement.recipients.extend_from_slice(recipients);
        self.movement.recipients.sort_unstable();
        self.movement.recipients.dedup();
        let (catalog, entities) = (&self.catalog, &self.entities);
        let research = StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
        // Validation resolved every recipient's archetype; a lookup that fails here would have
        // refused the command before any mutation.
        self.movement.recipients.retain(|id| {
            *id != target
                && entities.get(id).is_some_and(|entity| {
                    takes_follow((catalog, research), entity, kind).unwrap_or(false)
                })
        });
        let receipt = MovementReceipt {
            recipient_count: self.movement.recipients.len(),
        };
        for id in &self.movement.recipients {
            // Exclusive preparation verified every identity; no intervening world mutation.
            if let Some(entity) = self.entities.get_mut(id) {
                entity.commit_follow_order(target, kind, queue);
            }
        }
        if !queue {
            self.movement
                .fresh_command_ids
                .extend_from_slice(&self.movement.recipients);
        }
        Ok(receipt)
    }

    /// Checks a follow's player, selection and target (D-2), without mutating anything.
    fn validate_follow_order(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
        target: EntityId,
    ) -> Result<(), MovementAdmissionError> {
        if player.slot().is_none() {
            return Err(MovementAdmissionError::InvalidPlayer(player));
        }
        if recipients.is_empty() {
            return Err(MovementAdmissionError::EmptySelection);
        }
        for id in recipients {
            let entity = self
                .entities
                .get(id)
                .ok_or(MovementAdmissionError::MissingRecipient(*id))?;
            if entity.owner != player {
                return Err(MovementAdmissionError::ForeignRecipient(*id));
            }
            if !entity.is_alive() {
                return Err(MovementAdmissionError::DeadRecipient(*id));
            }
            if entity.is_loaded_in_transport() {
                return Err(MovementAdmissionError::LoadedRecipient(*id));
            }
            takes_follow(
                (&self.catalog, self.stance_research()),
                entity,
                FollowKind::Move,
            )?;
        }
        let followed = self
            .entities
            .get(&target)
            .ok_or(MovementAdmissionError::FollowTargetMissing(target))?;
        if !followed.is_alive() {
            return Err(MovementAdmissionError::FollowTargetDead(target));
        }
        if followed.is_hidden() {
            return Err(MovementAdmissionError::FollowTargetAway(target));
        }
        let archetype = self
            .catalog
            .get(followed.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(target))?;
        if archetype.is_immobile_by_default() {
            return Err(MovementAdmissionError::FollowTargetImmobile(target));
        }
        Ok(())
    }

    // Called after a public wrapper/tick validates the graph. Movement changes no links.
    pub(crate) fn issue_movement_prevalidated(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) -> Result<MovementReceipt, MovementAdmissionError> {
        let prepared = self.validate_movement_order(player, recipients, order, queue);
        if let Err(MovementAdmissionError::Invariant(ref error)) = prepared {
            self.report_movement_invariant(error.clone());
        }
        prepared?;
        // PERFORMANCE RATIONALE:
        // Why: Repeated prefix searches make large selections quadratic.
        // What: Retain one sorted/deduplicated ID buffer for O(N log N) commits.
        // Trade-off: Capacity grows at selection high-water marks; validation still
        // follows input order so the first rejection remains stable and meaningful.
        self.movement.recipients.clear();
        self.movement.recipients.extend_from_slice(recipients);
        self.movement.recipients.sort_unstable();
        self.movement.recipients.dedup();
        let (catalog, entities) = (&self.catalog, &self.entities);
        let research = StanceResearch::new(&self.player_upgrades, &self.upgrade_catalog);
        let attack_move = matches!(order, UnitOrder::AttackMove { .. });
        // Validation resolved every recipient's archetype; a lookup that fails here would have
        // refused the command before any mutation. An attack-move reaches the units of D-9, a
        // move the units of [`takes_move_order`].
        self.movement.recipients.retain(|id| {
            entities.get(id).is_some_and(|entity| {
                if attack_move {
                    takes_attack_move((catalog, research), entity).unwrap_or(false)
                } else {
                    takes_move_order((catalog, research), entity, queue).unwrap_or(false)
                }
            })
        });
        let receipt = MovementReceipt {
            recipient_count: self.movement.recipients.len(),
        };
        for id in &self.movement.recipients {
            // Exclusive preparation verified every identity; no intervening world mutation.
            if let Some(entity) = self.entities.get_mut(id) {
                if let UnitOrder::Move { target } | UnitOrder::AttackMove { target } = order {
                    entity.commit_movement_order(
                        *target,
                        matches!(order, UnitOrder::AttackMove { .. }),
                        queue,
                    );
                }
            }
        }
        let recipients = std::mem::take(&mut self.movement.recipients);
        if !queue {
            self.movement
                .fresh_command_ids
                .extend_from_slice(&recipients);
        }
        self.form_route_group(player, &recipients, order);
        self.movement.recipients = recipients;
        Ok(receipt)
    }

    fn validate_movement_order(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) -> Result<(), MovementAdmissionError> {
        if player.slot().is_none() {
            return Err(MovementAdmissionError::InvalidPlayer(player));
        }
        let target = match order {
            UnitOrder::Move { target } | UnitOrder::AttackMove { target } => *target,
            _ => return Err(MovementAdmissionError::UnsupportedOrder),
        };
        if recipients.is_empty() {
            return Err(MovementAdmissionError::EmptySelection);
        }
        for id in recipients {
            let entity = self
                .entities
                .get(id)
                .ok_or(MovementAdmissionError::MissingRecipient(*id))?;
            if entity.owner != player {
                return Err(MovementAdmissionError::ForeignRecipient(*id));
            }
            if !entity.is_alive() {
                return Err(MovementAdmissionError::DeadRecipient(*id));
            }
            if entity.is_loaded_in_transport() {
                return Err(MovementAdmissionError::LoadedRecipient(*id));
            }
            let context = (&self.catalog, self.stance_research());
            let takes = if matches!(order, UnitOrder::AttackMove { .. }) {
                takes_attack_move(context, entity)?
            } else {
                takes_move_order(context, entity, queue)?
            };
            if !takes {
                // Filtered out of the selection (D-9, B-176), so its domain is not asked.
                continue;
            }
            let policy =
                MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), entity)?;
            if !policy.contains(&self.map, target) {
                return Err(MovementAdmissionError::OutsideDomain(*id));
            }
        }
        Ok(())
    }

    /// Validates an exact teleport/unload endpoint, without mutating any actor fields.
    /// Ground uses conservative square terrain clearance; live occupancy uses circles of the
    /// bodies whose collision class the unit's touches (plan `2026-11-25-collision-classes`
    /// D-3, R-6). Intervening terrain is irrelevant for teleport placement.
    ///
    /// # Errors
    /// Returns a typed destination rejection or malformed live-state invariant.
    pub fn validate_displacement_destination(
        &self,
        id: EntityId,
        point: SimVec2,
    ) -> Result<(), DisplacementAdmissionError> {
        self.validate_transport_links()
            .map_err(MovementInvariant::Transport)?;
        self.validate_displacement_destination_prevalidated(id, point)
    }

    // Blink and unload already validated ownership; placement does not change links.
    pub(crate) fn validate_displacement_destination_prevalidated(
        &self,
        id: EntityId,
        point: SimVec2,
    ) -> Result<(), DisplacementAdmissionError> {
        self.validate_placement_terrain(id, point)?;
        self.validate_placement_unoccupied(id, point)
    }

    /// Validates `point` for `id`'s movement layer against terrain and structure footprints
    /// only, ignoring every other unit: the placement of an effect that sets
    /// `PlacementIgnoreBlockers` (`StarCraft` II `CEffectCreateUnit`; Abduct's landing point,
    /// plan `2026-11-10-spellcaster-mechanics` D-8). Structures block through the map's
    /// footprint cells; the overlap of units is resolved afterwards by separation.
    ///
    /// # Errors
    /// Returns a typed destination rejection or malformed live-state invariant.
    pub(crate) fn validate_placement_terrain(
        &self,
        id: EntityId,
        point: SimVec2,
    ) -> Result<(), DisplacementAdmissionError> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(DisplacementAdmissionError::MissingEntity(id))?;
        if !actor.is_alive() {
            return Err(DisplacementAdmissionError::DeadEntity(id));
        }
        if self.map.structures().contains_key(&id) {
            return Err(DisplacementAdmissionError::RegisteredFoundation(id));
        }
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor)?;
        if !policy.contains(&self.map, point) {
            return Err(DisplacementAdmissionError::OutsideDomain(id));
        }
        if policy.layer == MovementLayer::Ground
            && !geometry::ground_footprint_connected(
                &self.map,
                policy.step_class,
                point,
                point,
                policy.terrain_radius(),
                None,
            )
        {
            return Err(DisplacementAdmissionError::Terrain(id));
        }
        Ok(())
    }

    /// The collision class unit `id` has now (plan `2026-11-25-collision-classes` D-2 and D-3,
    /// R-8): the class the movement phase resolves for it, so diagnostics count as touching
    /// exactly the pairs movement does. `None` when no entity has `id` or its archetype is not in
    /// the catalog. Read-only; derived from the catalog and the active mode, never stored.
    #[must_use]
    pub fn collision_class(&self, id: EntityId) -> Option<CollisionClass> {
        let entity = self.entities.get(&id)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        Some(collision_class_of(
            (&self.catalog, self.stance_research()),
            entity,
            arch,
            MovementLayer::from_mover(entity.locomotion(arch).mover_type),
        ))
    }

    /// The terrain class unit `id`'s steps are clamped in now (plan
    /// `2026-12-10-cliff-walkers-and-jumpers` D-4): its cliff traversal's step for a cliff
    /// walker, [`TerrainClass::GROUND`] for every other ground body, a jumper included. `None`
    /// when no entity has `id`, its archetype is not in the catalog, or it is an air body.
    /// Read-only and derived, as [`Self::collision_class`].
    #[must_use]
    pub fn step_class(&self, id: EntityId) -> Option<TerrainClass> {
        self.terrain_classes(id).map(|(_, step)| step)
    }

    /// The terrain class unit `id`'s routes are searched in now (D-4): its cliff traversal's
    /// step for a cliff walker or jumper, [`TerrainClass::GROUND`] for every other ground body.
    /// `None` as for [`Self::step_class`].
    #[must_use]
    pub fn route_class(&self, id: EntityId) -> Option<TerrainClass> {
        self.terrain_classes(id).map(|(route, _)| route)
    }

    /// `(route class, step class)` of unit `id`, `None` for an absent, uncatalogued or air body.
    fn terrain_classes(&self, id: EntityId) -> Option<(TerrainClass, TerrainClass)> {
        let entity = self.entities.get(&id)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let layer = MovementLayer::from_mover(entity.locomotion(arch).mover_type);
        if layer != MovementLayer::Ground {
            return None;
        }
        Some(terrain_classes_for(cliff_traversal_of(entity, arch, layer)))
    }

    /// Validates that no other live unit of a collision class `id`'s touches overlaps `point`, each at its
    /// collision radius. A hidden unit (cargo, or a harvester inside its structure; plan
    /// `2026-11-24-hidden-harvesters` D-11) takes no room. A registered structure is not a body (plan
    /// `2026-11-18-structure-contact` D-2 B3, B-131): its footprint has already judged `point` at
    /// the terrain radius in [`Self::validate_placement_terrain`], so it is skipped here.
    fn validate_placement_unoccupied(
        &self,
        id: EntityId,
        point: SimVec2,
    ) -> Result<(), DisplacementAdmissionError> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(DisplacementAdmissionError::MissingEntity(id))?;
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor)?;
        // An airborne cliff jumper takes no room (plan `2026-12-10-cliff-walkers-and-jumpers`
        // U-32).
        for other in self.entities.values().filter(|e| {
            e.id != id
                && e.is_alive()
                && !e.is_hidden()
                && !e.is_cliff_jumping()
                && !self.map.structures().contains_key(&e.id)
        }) {
            let other_policy =
                MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), other)?;
            if policy.class.touches(other_policy.class)
                && circles_overlap(point, policy.radius, other.position, other_policy.radius)
            {
                return Err(DisplacementAdmissionError::Occupied(other.id));
            }
        }
        Ok(())
    }
}

/// Whether an `AttackMove` reaches `entity` under `ToSelection` (5.0.14 `core`
/// AbilData:127-129; plan `2026-11-24-attack-orders` D-9, B-176's `AttackMove` half): the unit
/// is mobile in the stance it is in or is switching to
/// ([`Entity::immobile_after_channel`] is false, and rule M of plan `2026-12-08-zerg-burrow`
/// D-5 does not anchor it, [`takes_move`]), and that stance has an A command
/// ([`Entity::settled_attack_command`] is not [`AttackCommand::None`]). Movement admission
/// filters the others out of the selection instead of refusing the command.
///
/// # Errors
/// [`MovementInvariant::MissingArchetype`] when `entity`'s archetype is not in `catalog`.
fn takes_attack_move(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
) -> Result<bool, MovementInvariant> {
    let archetype = catalog
        .get(entity.unit_type_id)
        .map_err(|_| MovementInvariant::MissingArchetype(entity.id))?;
    Ok(!entity.immobile_after_channel(archetype)
        && !SimWorld::settled_stance_cannot_move(research, catalog, entity, archetype)
        && entity.settled_attack_command(archetype) != AttackCommand::None)
}

/// Whether a `Move` reaches `entity`: every unit but one whose settled stance rule M anchors
/// (plan `2026-12-08-zerg-burrow` D-5: a stance that may move at a researched speed of zero,
/// 5.0.14's burrowed Roach before Tunneling Claws, whose `move` does nothing). Movement admission
/// filters such a unit out of the selection instead of refusing the command.
///
/// # Errors
/// [`MovementInvariant::MissingArchetype`] when `entity`'s archetype is not in `catalog`.
fn takes_move(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
) -> Result<bool, MovementInvariant> {
    let archetype = catalog
        .get(entity.unit_type_id)
        .map_err(|_| MovementInvariant::MissingArchetype(entity.id))?;
    Ok(!SimWorld::settled_stance_cannot_move(
        research, catalog, entity, archetype,
    ))
}

/// Whether a `Move` given with `queue` reaches `entity` (plan `2026-11-23-stance-checked-orders`
/// Amendment 1, B-176's `Move` half): [`takes_move`] admits it, and a non-queued `Move` also
/// needs a unit that is mobile in the stance it is in or is switching to
/// ([`Entity::immobile_after_channel`] is false), since 5.0.14 gives an anchored stance no `move`
/// (`liberty` UnitData:5172–5174, the sieged tank). A queued `Move` keeps today's admission, the
/// recorded deviation B-96 (owner Q0225 (b)). Movement admission filters the others out of the
/// selection instead of refusing the command.
///
/// # Errors
/// [`MovementInvariant::MissingArchetype`] when `entity`'s archetype is not in `catalog`.
fn takes_move_order(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
    queue: bool,
) -> Result<bool, MovementInvariant> {
    if !takes_move((catalog, research), entity)? {
        return Ok(false);
    }
    if queue {
        return Ok(true);
    }
    let archetype = catalog
        .get(entity.unit_type_id)
        .map_err(|_| MovementInvariant::MissingArchetype(entity.id))?;
    Ok(!entity.immobile_after_channel(archetype))
}

/// Whether `entity` takes a follow of `kind` (plan `2026-11-26-follow-order` D-2): it is mobile in
/// its settled stance, and for [`FollowKind::AcquireMove`] that stance has an A command, as an
/// `AttackMove` requires ([`takes_attack_move`]).
fn takes_follow(
    (catalog, research): (&UnitCatalog, StanceResearch<'_>),
    entity: &Entity,
    kind: FollowKind,
) -> Result<bool, MovementInvariant> {
    let archetype = catalog
        .get(entity.unit_type_id)
        .map_err(|_| MovementInvariant::MissingArchetype(entity.id))?;
    Ok(match kind {
        FollowKind::Move => {
            !entity.immobile_after_channel(archetype) && takes_move((catalog, research), entity)?
        }
        FollowKind::AcquireMove => takes_attack_move((catalog, research), entity)?,
    })
}

/// Euclidean distance in raw Q32.32, widening before squaring. The squared
/// intermediate is Q64.64 and never narrows to `SimScalar`. If its u128 sum or
/// final i64 root does not fit, the final distance itself cannot be represented.
#[must_use]
pub fn checked_distance(a: SimVec2, b: SimVec2) -> Option<SimScalar> {
    let x = (i128::from(a.x.raw()) - i128::from(b.x.raw())).unsigned_abs();
    let y = (i128::from(a.y.raw()) - i128::from(b.y.raw())).unsigned_abs();
    let squared = x.checked_mul(x)?.checked_add(y.checked_mul(y)?)?;
    let root = integer_sqrt(squared);
    i64::try_from(root).ok().map(SimScalar::from_raw)
}

/// The floor of the square root of `value`: the largest `r` with `r² ≤ value`.
// PERFORMANCE RATIONALE:
// Why: Every contact pair, steering normal and distance takes one root; a Newton loop on u128
// spends five to seven 128-bit software divisions per root (plan `2026-11-20-contact-solver`
// Amendment 3, item 1).
// What: Below 2^64 the 64-bit integer root. Above, the root of the top 64 bits gives the high
// bits exactly (`⌊√⌊v / 4^k⌋⌋ = ⌊√v / 2^k⌋`), one 64-bit division of the remainder by twice
// that root gives the low bits to within one, and squaring corrects the last unit. The floor
// root is unique, so the result equals the Newton loop's bit for bit (tested against it).
// Trade-off: Three paths instead of one loop, for about half the time and no more instructions.
pub(crate) fn integer_sqrt(value: u128) -> u128 {
    if let Ok(small) = u64::try_from(value) {
        return u128::from(small.isqrt());
    }
    let bits = 128 - value.leading_zeros();
    let shift = (bits - 64).div_ceil(2);
    let top = u64::try_from(value >> (2 * shift)).unwrap_or(u64::MAX);
    let high = u128::from(top.isqrt()) << shift;
    // high ≤ ⌊√value⌋ < 2^64, so its square does not exceed `value` and fits.
    let rest = value - high * high;
    let mut root = match (u64::try_from(rest), u64::try_from(2 * high)) {
        (Ok(rest), Ok(twice)) => high + u128::from(rest / twice),
        _ => low_bits_by_squares(value, high, shift),
    };
    while root.checked_mul(root).is_none_or(|square| square > value) {
        root -= 1;
    }
    while (root + 1)
        .checked_mul(root + 1)
        .is_some_and(|square| square <= value)
    {
        root += 1;
    }
    root
}

/// Completes the root `high` of `value`, exact in all but its `shift` low bits, one bit at a
/// time from the top: the wide fallback of [`integer_sqrt`].
fn low_bits_by_squares(value: u128, high: u128, shift: u32) -> u128 {
    let mut root = high;
    for bit in (0..shift).rev() {
        // The root of a u128 is below 2^64, so the candidate's square fits.
        let candidate = root | (1_u128 << bit);
        if candidate * candidate <= value {
            root = candidate;
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The determinism probe's rotation (plan `2026-11-27-gated-movement` `WP0a`): offset 0 starts
    /// at the first item, an offset wraps round the list, and an empty list starts at 0.
    #[test]
    fn rotation_start_is_the_offset_modulo_the_length() {
        assert_eq!(rotation_start(0, 5), 0);
        assert_eq!(rotation_start(3, 5), 3);
        assert_eq!(rotation_start(7, 5), 2);
        assert_eq!(rotation_start(u32::MAX, 1), 0);
        assert_eq!(rotation_start(9, 0), 0);
    }

    /// A rotated visit sees every item once, in order from the offset, wrapping round.
    #[test]
    fn a_rotated_visit_sees_every_item_once_from_the_offset() {
        let items = [10, 11, 12, 13];
        let visit = |offset| rotated(&items, offset).copied().collect::<Vec<_>>();
        assert_eq!(visit(0), vec![10, 11, 12, 13]);
        assert_eq!(visit(1), vec![11, 12, 13, 10]);
        assert_eq!(visit(6), vec![12, 13, 10, 11]);
        assert_eq!(rotated::<u8>(&[], 3).count(), 0);
    }

    /// Review F-1 (plan `2026-11-18-inner-radius` D-2): an air archetype built past the loader
    /// with a terrain radius other than its collision radius is a movement invariant; its domain
    /// reads the terrain radius, so it must be the radius the air body has.
    #[test]
    fn an_air_body_with_a_smaller_terrain_radius_is_an_invariant(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 47);
        let kind = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Air && !a.is_immobile_by_default()
            })
            .map(|a| a.unit_type_id)
            .ok_or("Air actor")?;
        let id = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        let radius = world.catalog.get(kind)?.collision_radius;
        let resolve = |world: &SimWorld| {
            MotionPolicy::resolve(
                &world.catalog,
                &world.map,
                world.stance_research(),
                &world.entities[&id],
            )
        };
        assert_eq!(resolve(&world)?.terrain_radius(), radius);
        world
            .catalog
            .get_mut(kind)?
            .default_locomotion
            .terrain_radius = SimScalar::from_raw(radius.raw() / 2);
        assert!(matches!(
            resolve(&world),
            Err(MovementInvariant::InvalidState {
                reason: "an air body's terrain radius must equal its collision radius",
                ..
            })
        ));
        Ok(())
    }

    /// T-12 (plan `2026-11-18-inner-radius` D-2): an archetype built past the loader with a
    /// terrain radius above its collision radius, or not positive, is a movement invariant; one
    /// at or below it resolves to a policy that reports it.
    #[test]
    fn a_terrain_radius_above_the_collision_radius_is_an_invariant(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::world(map, 46);
        let kind = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground && !a.is_immobile_by_default()
            })
            .map(|a| a.unit_type_id)
            .ok_or("Ground actor")?;
        let id = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(10, 10))?;
        let radius = world.catalog.get(kind)?.collision_radius;
        let half = SimScalar::from_raw(radius.raw() / 2);
        for (terrain, valid) in [
            (radius, true),
            (half, true),
            (radius + SimScalar::from_raw(1), false),
            (SimScalar::ZERO, false),
            (-half, false),
        ] {
            world
                .catalog
                .get_mut(kind)?
                .default_locomotion
                .terrain_radius = terrain;
            let resolved = MotionPolicy::resolve(
                &world.catalog,
                &world.map,
                world.stance_research(),
                &world.entities[&id],
            );
            if valid {
                let policy = resolved.map_err(|e| format!("{terrain:?}: {e}"))?;
                assert_eq!(policy.terrain_radius(), terrain);
                assert_eq!(policy.radius, radius);
            } else {
                assert!(
                    matches!(
                        resolved,
                        Err(MovementInvariant::InvalidState {
                            reason:
                                "terrain radius must be positive and at most the collision radius",
                            ..
                        })
                    ),
                    "{terrain:?}"
                );
            }
        }
        Ok(())
    }
    #[test]
    fn retained_movement_workspaces_keep_capacity_after_population_warmup(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(
            32,
            32,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let mut world = crate::test_support::horizon_world(map, 45);
        let ground = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground && !a.is_immobile_by_default()
            })
            .map(|a| a.unit_type_id)
            .ok_or("Ground actor")?;
        let air = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Air && !a.is_immobile_by_default()
            })
            .map(|a| a.unit_type_id)
            .ok_or("Air actor")?;
        let mut ids = Vec::new();
        for index in 0..32 {
            ids.push(world.spawn_unit(
                if index % 2 == 0 { ground } else { air },
                PlayerId(0),
                SimVec2::new(
                    SimScalar::from_num(8 + index % 4),
                    SimScalar::from_num(8 + index / 4),
                ),
            )?);
        }
        let order = UnitOrder::Move {
            target: SimVec2::new(SimScalar::from_num(24), SimScalar::from_num(24)),
        };
        world.try_issue_movement(PlayerId(0), &ids, &order, false)?;
        world.step_movement_and_steering();
        let capacities = (
            world.movement.obstacles[0].capacity(),
            world.movement.obstacles[1].capacity(),
            world.movement.recipients.capacity(),
        );
        for _ in 0..8 {
            world.try_issue_movement(PlayerId(0), &ids, &order, false)?;
            world.step_movement_and_steering();
            assert_eq!(
                (
                    world.movement.obstacles[0].capacity(),
                    world.movement.obstacles[1].capacity(),
                    world.movement.recipients.capacity()
                ),
                capacities
            );
        }
        assert_eq!(world.diagnostics(), []);
        Ok(())
    }

    /// Plan `2026-11-19-crowd-edge-steering` D-5 and §8: `proposed_step` returns each actor's
    /// committed proposal of the latest movement phase, `None` for a body that took no part in
    /// it, and reading it changes nothing a checksum sees.
    #[test]
    fn the_proposed_step_is_the_committed_proposal_and_is_not_state(
    ) -> Result<(), Box<dyn std::error::Error>> {
        type Built = (SimWorld, [EntityId; 3]);
        let build = || -> Result<Built, Box<dyn std::error::Error>> {
            let map = GameMap::new(
                32,
                32,
                sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
            )?;
            let mut world = crate::test_support::horizon_world(map, 44);
            let kind = world
                .catalog
                .archetypes()
                .find(|a| {
                    a.default_locomotion.mover_type == MoverType::Ground
                        && !a.is_immobile_by_default()
                        && a.default_locomotion.max_speed > SimScalar::ZERO
                })
                .map(|a| a.unit_type_id)
                .ok_or("Ground actor")?;
            let walker = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(8, 8))?;
            let stander = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(20, 20))?;
            let dead = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(8, 20))?;
            world.entities.get_mut(&dead).ok_or("dead")?.hp = SimScalar::ZERO;
            let order = UnitOrder::Move {
                target: SimVec2::from_i32(24, 8),
            };
            world.try_issue_movement(PlayerId(0), &[walker], &order, false)?;
            world.step_movement_and_steering();
            Ok((world, [walker, stander, dead]))
        };
        let (world, [walker, stander, dead]) = build()?;
        let (twin, _) = build()?;
        assert_eq!(world.diagnostics(), []);
        // Before collision runs, the achieved velocity is the committed proposal's.
        let walked = world.entities[&walker].velocity;
        assert!(walked.x > SimScalar::ZERO, "{walked:?}");
        assert_eq!(world.proposed_step(walker), Some(walked));
        assert_eq!(world.proposed_step(stander), Some(SimVec2::ZERO));
        assert_eq!(world.proposed_step(dead), None);
        assert_eq!(world.proposed_step(EntityId(9_999)), None);
        // One world was read and its twin not: their state is the same.
        assert_eq!(world.compute_checksum(), twin.compute_checksum());
        Ok(())
    }

    #[test]
    fn wide_distance_keeps_representable_results_and_rejects_only_final_overflow() {
        let origin = SimVec2::ZERO;
        let point = SimVec2::new(SimScalar::from_num(30_000), SimScalar::from_num(40_000));
        assert_eq!(
            checked_distance(origin, point),
            Some(SimScalar::from_num(50_000))
        );
        let max = SimVec2::new(SimScalar::from_raw(i64::MAX), SimScalar::ZERO);
        assert_eq!(
            checked_distance(origin, max),
            Some(SimScalar::from_raw(i64::MAX))
        );
        let min = SimVec2::new(SimScalar::from_raw(i64::MIN), SimScalar::ZERO);
        assert_eq!(checked_distance(min, max), None);
        assert_eq!(integer_sqrt(u128::MAX), u128::from(u64::MAX));
    }

    /// The Newton loop the root replaced (plan `2026-11-20-contact-solver` Amendment 3, item 1):
    /// the oracle of [`integer_sqrt_equals_the_newton_root_bit_for_bit`].
    fn newton_sqrt(value: u128) -> u128 {
        if value == 0 {
            return 0;
        }
        let mut x = 1_u128 << (128 - value.leading_zeros()).div_ceil(2);
        loop {
            let next = u128::midpoint(x, value / x);
            if next >= x {
                return x;
            }
            x = next;
        }
    }

    /// The faster root is the floor root at every magnitude, at perfect squares and on both
    /// sides of them, so no movement result changes with it.
    #[test]
    fn integer_sqrt_equals_the_newton_root_bit_for_bit() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for index in 0..200_000_u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let wide = (u128::from(state) << 64) | u128::from(state.rotate_left(29));
            let value = wide >> (index % 128);
            assert_eq!(integer_sqrt(value), newton_sqrt(value), "value {value}");
        }
        for root in [
            1_u128,
            3,
            (1 << 32) - 1,
            1 << 32,
            (1 << 40) + 7,
            (1 << 63) + 5,
        ] {
            for square in [root * root - 1, root * root, root * root + 1] {
                assert_eq!(integer_sqrt(square), newton_sqrt(square), "value {square}");
            }
        }
        let top = (1_u128 << 64) - 1;
        for value in [
            0,
            1,
            2,
            1 << 64,
            (1 << 64) - 1,
            (1 << 64) + 1,
            top * top,
            u128::MAX,
        ] {
            assert_eq!(integer_sqrt(value), newton_sqrt(value), "value {value}");
        }
    }
}
