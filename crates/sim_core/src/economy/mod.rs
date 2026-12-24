//! Unit tasks: the orders a unit carries out over many ticks at a place.
//!
//! `Harvest`, `ReturnCargo`, `Build`, `Construct`, `Load` and `UnloadAll` all have the same
//! shape: walk somewhere, do something there, perhaps repeat. This module owns that shape.
//!
//! # How a task runs
//! Tick phase 2b, [`SimWorld::update_unit_tasks`], looks at each unit whose front order is a
//! task and decides what it does this tick. To move, the task stores a goal in
//! [`UnitTask::goal`], and the ordinary movement phase walks there exactly as it would walk a
//! `Move` order. The difference is what arrival means: movement ends the *leg*, not the order,
//! and the task decides what comes next. So a task never pathfinds or steers for itself.
//!
//! # Command admission
//! Every command here is checked completely before anything changes, and answers with one
//! [`GameCommandOutcome`] per command. Mixed selections are normal: units that cannot take
//! the order are left alone, provided one can.
//!
//! # Invariants
//! - A unit that cannot finish a task ends it with a [`TaskEvent`] saying why; no task can
//!   spin forever, since legs that end out of reach are bounded by [`MAX_TASK_LEGS`].
//! - Outcomes and events are derived output, excluded from checksums and never read back.
//! - Task iteration follows entity ID order, so simultaneous workers resolve identically on
//!   every peer.
//! - No task step reads another unit's claim on a resource: the claims of a tick are resolved
//!   after every step, in a key of hashed state (`harvest`, plan
//!   `2026-11-23-harvest-occupancy` D-2), so iteration order never decides who gathers.

mod harvest;
pub mod lines;

pub use lines::ResourceLines;

use crate::entity::UnitTask;
use crate::movement::contact::contact_request;
use crate::movement::math::squared_distance;
use crate::production::construction::BuildRejection;
use crate::production::{ProductionAdmissionError, ProductionInvariant};
use crate::scenario::ring_perimeter;
use crate::transport::TransportAdmissionError;
use crate::{Entity, SimWorld, UnitArchetype};
use sim_map::{CellFlags, PlacedFootprint, PlacedStructure};
use sim_types::{
    AnimState, BuildSite, EntityId, PlayerCommand, PlayerId, PlayerSlot, ResourceKind,
    ResourceNodeId, SimScalar, SimVec2, Tick, UnitOrder,
};
use thiserror::Error;

/// Times a task may set off for a place before it concludes the place cannot be reached.
pub(crate) const MAX_TASK_LEGS: u8 = 3;

/// How far beyond its own radius a unit can build, construct or board something, in world
/// units. Harvesting does not use it: a worker gathers and delivers on contact (plan
/// `2026-11-20-resource-footprints` D-7).
const TASK_REACH: SimScalar = SimScalar::from_raw(3 << 30);

/// A command that cannot be carried out, or corrupt state found while admitting it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GameCommandError {
    /// The match has ended; the world no longer takes commands.
    #[error("the match is over")]
    MatchOver,
    /// This player has been defeated and no longer commands anything.
    #[error("{0:?} has been defeated")]
    PlayerDefeated(PlayerId),
    /// The order is not one this command path handles.
    #[error("order is not supported here")]
    UnsupportedOrder,
    /// Player slot is outside the world's supported slots.
    #[error("unknown player {0:?}")]
    InvalidPlayer(PlayerId),
    /// No entity was selected.
    #[error("select at least one unit")]
    EmptySelection,
    /// A selected entity does not exist.
    #[error("selected entity {0:?} does not exist")]
    MissingRecipient(EntityId),
    /// A selected entity is not owned by the issuing player.
    #[error("selected entity {0:?} is not owned by this player")]
    ForeignRecipient(EntityId),
    /// A selected entity is destroyed.
    #[error("selected entity {0:?} is destroyed")]
    DeadRecipient(EntityId),
    /// A selected entity is inside a carrier.
    #[error("selected entity {0:?} is carried")]
    LoadedRecipient(EntityId),
    /// A selected entity is inside a structure, gathering (plan `2026-11-24-hidden-harvesters`
    /// D-8, Q0108's default): no order reaches it until it comes out.
    #[error("selected entity {0:?} is inside a structure")]
    HousedRecipient(EntityId),
    /// Every selected entity is unselectable (`UnitArchetype::selectable`; plan
    /// `2026-11-28-carrier-interceptors` D-8): a command naming only such units, a hangar's
    /// members, is refused; one naming others too reaches the others.
    #[error("selected entity {0:?} cannot be selected")]
    UnselectableRecipient(EntityId),
    /// The order's target cannot be the target of a player's order
    /// (`UnitArchetype::order_targetable`; D-8): an attack, follow, load or targeted cast at a
    /// hangar's member.
    #[error("entity {0:?} cannot be the target of an order")]
    UntargetableTarget(EntityId),
    /// A structure cannot be started; see the reason.
    #[error(transparent)]
    Build(#[from] BuildRejection),
    /// Nothing selected can raise this structure.
    #[error("no selected unit can build this")]
    NoCapableBuilder,
    /// The entity is not an unfinished foundation of this player.
    #[error("{0:?} is not one of your foundations")]
    NotAFoundation(EntityId),
    /// The foundation raises itself, so no builder can work it (plan
    /// `2026-12-10-faction-construction` D-5: a released or consumed builder's, or an ability's).
    #[error("{0:?} raises itself")]
    RaisesItself(EntityId),
    /// The foundation's row may not be cancelled (plan `2026-12-09-nydus-network` D-8; 5.0.14
    /// `Cancelable 0`, the Nydus Worm's emergence).
    #[error("{0:?} cannot be cancelled")]
    NotCancelable(EntityId),
    /// Nothing selected can gather.
    #[error("no selected unit can harvest")]
    NoCapableHarvester,
    /// No resource node has this identifier.
    #[error("unknown resource node {0:?}")]
    UnknownResourceNode(ResourceNodeId),
    /// The node has nothing left.
    #[error("resource node {0:?} is exhausted")]
    ResourceExhausted(ResourceNodeId),
    /// A gas node is harvested only through this player's own live extractor over it: a
    /// completed one yields, and a worker sent to one under construction waits beside it until
    /// it completes (plan `2026-12-03-worker-to-unfinished-extractor` D-1).
    #[error("resource node {0:?} needs your extractor")]
    ExtractorRequired(ResourceNodeId),
    /// Nothing selected is carrying cargo.
    #[error("no selected unit carries cargo")]
    NoCargo,
    /// Cancelling a queued job addresses exactly one structure.
    #[error("select exactly one structure to cancel a queued job")]
    SingleRecipientRequired,
    /// The structure's queue has no job at this position.
    #[error("{producer:?} has no queued job {job_index}")]
    NoSuchJob {
        /// Selected structure.
        producer: EntityId,
        /// Requested queue position.
        job_index: u32,
    },
    /// The entity is no carrier, or cannot carry what was asked.
    #[error("{0:?} cannot carry this")]
    NotACarrier(EntityId),
    /// Not one passenger would fit (a `Load` for more than fits takes those that do): too few
    /// free slots, or, when the slots fit, too few free places under the carrier's passenger
    /// count (`max_cargo_count`; plan `2026-12-07-transport-unload-cadence` D-2), in which case
    /// `free` and `needed` count passengers.
    #[error("{carrier:?} has {free} free slots, {needed} are needed")]
    CarrierFull {
        /// Requested carrier.
        carrier: EntityId,
        /// Slots (or passenger places) still free.
        free: u32,
        /// Slots (or passengers) all of the selection needs.
        needed: u32,
    },
    /// A passenger is larger than the carrier takes (5.0.14 `MaxCargoSize`; plan
    /// `2026-12-07-transport-unload-cadence` D-2).
    #[error("{passenger:?} fills {size} slots; {carrier:?} takes passengers of at most {max}")]
    PassengerTooLarge {
        /// Requested carrier.
        carrier: EntityId,
        /// The passenger refused.
        passenger: EntityId,
        /// Slots the passenger fills.
        size: u32,
        /// The carrier's largest passenger, in slots.
        max: u32,
    },
    /// The passenger is no cargo at all: its archetype authors `cargo_size` 0 (5.0.14 sets no
    /// `CargoSize` on its counterpart), so no carrier takes it (plan `2026-12-09-bunker-garrison`
    /// D-2, B-64). Checked after the passenger list and before the size rule.
    #[error("{passenger:?} cannot board {carrier:?} or any carrier")]
    NotCargo {
        /// Requested carrier.
        carrier: EntityId,
        /// The passenger refused.
        passenger: EntityId,
    },
    /// The carrier takes only the archetypes its passenger list names, and this passenger's is
    /// not one (5.0.14's `CValidatorUnitType` load validator; plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A5).
    #[error("{carrier:?} does not take {passenger:?} aboard")]
    PassengerNotAccepted {
        /// Requested carrier.
        carrier: EntityId,
        /// The passenger refused.
        passenger: EntityId,
    },
    /// The carrier holds nobody to unload.
    #[error("no selected carrier holds passengers")]
    NothingToUnload,
    /// Nothing selected is a structure, finished or under construction, that has a rally, so
    /// nothing can rally.
    #[error("no selected structure can set a rally")]
    NoCapableProducer,
    /// A rally point must lie on the map (world units).
    #[error("rally point {0:?} lies outside the map")]
    RallyOutsideMap(SimVec2),
    /// A rally unit must exist and be alive; it may be any player's (plan `2026-11-25-rallies`
    /// D-6).
    #[error("{0:?} cannot be a rally target")]
    InvalidRallyTarget(EntityId),
    /// Selected structures can rally, but none has a rally slot that takes this target (plan
    /// `2026-11-25-rallies` D-3): the named slot does not exist or refuses the target, or no
    /// slot takes it from a right click.
    #[error("no selected structure has a rally slot that takes this target")]
    NoRallySlotTakes,
    /// Shift appends a rally waypoint only while the route holds fewer than the structure's
    /// `max_waypoints` (plan `2026-11-25-rallies` D-3, B-215): every selected structure whose
    /// slot takes the target already holds a full route.
    #[error("every selected structure's rally holds its most waypoints")]
    RallyWaypointsFull,
    /// A hangar command changed nothing; see the reason (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-6).
    #[error(transparent)]
    Hangar(#[from] crate::hangar::HangarRejection),
    /// A creep generation switch changed nothing; see the reason (plan `2026-12-02-creep` WP6).
    #[error(transparent)]
    CreepGeneration(#[from] crate::creep::CreepGenerationRejection),
    /// An autocast switch changed nothing (plan `2026-12-07-autocast-toggle` D-6).
    #[error(transparent)]
    Autocast(#[from] crate::world::autocast::AutocastRejection),
    /// A Cancel reached no unit that channels a cancelable ability (plan
    /// `2026-12-08-control-spells` D-3).
    #[error("no selected unit channels a cancelable ability")]
    NoCancelableChannel,
    /// A mode switch, or a cast naming a mode toggle, changed nothing (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1).
    #[error(transparent)]
    ModeSwitch(#[from] crate::world::mode_switch::ModeRejection),
    /// A morph or morph cancel changed nothing (plan `2026-12-02-morphs-larva-warpin-power`
    /// D-5, D-6).
    #[error(transparent)]
    Morph(#[from] crate::production::MorphAdmissionError),
    /// An Attack, Stop or Stim command named only garrison carriers that pass it to their
    /// passengers, and no passenger took it: none aboard, or none able to (an attack no
    /// passenger's usable weapon can make, a Stim no passenger has unlocked or can pay for;
    /// plan `2026-12-09-bunker-garrison` D-6). Names the first such carrier.
    #[error("no passenger of {0:?} can do that")]
    NoCapablePassenger(EntityId),
    /// A command other than a morph cancel (or, for a unit that may walk while morphing, a move
    /// or a stop) named only morphing units (plan `2026-12-02-morphs-larva-warpin-power` D-5).
    #[error("selected entity {0:?} is morphing")]
    MorphingRecipient(EntityId),
    /// A warp-in changed nothing (plan `2026-12-02-morphs-larva-warpin-power` D-13).
    #[error(transparent)]
    WarpIn(#[from] crate::production::WarpInAdmissionError),
    /// A command named only units warping in, which take no order (plan D-13).
    #[error("selected entity {0:?} is warping in")]
    WarpingRecipient(EntityId),
    /// A command named only units forming from a merge, which take no order (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5).
    #[error("selected entity {0:?} is still forming from a merge")]
    FormingRecipient(EntityId),
    /// A merge command changed nothing (plan `2026-12-15-hellbat-archon-battlecruiser` D-5).
    #[error(transparent)]
    Merge(#[from] crate::world::merge::MergeAdmissionError),
    /// A command other than a morph or a morph cancel named only units whose orders reach them
    /// only to morph (`ArchetypeCapabilities::morph_orders_only`, B-298: 5.0.14's larva, which
    /// takes no order but `LarvaTrain`).
    #[error("selected entity {0:?} takes no order but its morphs")]
    MorphOrdersOnlyRecipient(EntityId),
    /// A command named only units a status makes uncommandable (5.0.14 `StateFlags
    /// Uncommandable`, Graviton Beam's target; plan `2026-12-08-control-spells` D-6).
    #[error("selected entity {0:?} cannot be commanded now")]
    Uncommandable(EntityId),
    /// A transport, morph, warp-in, construction, training or research command named only
    /// units a status keeps from it (`StatusSpec::suppress_transport` and `suppress_morph`,
    /// Neural Parasite's target; plan `2026-12-08-control-spells` D-7), or a load named a
    /// carrier a status keeps from loading.
    #[error("entity {0:?} cannot do that while a status holds it")]
    SuppressedOrder(EntityId),
    /// A command named only structures that are salvaging, which take no order (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-1; 5.0.14 `DisableAbils`).
    #[error("selected entity {0:?} is salvaging")]
    Salvaging(EntityId),
    /// A Salvage was ordered only to structures that carry passengers (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-1; 5.0.14 `HasNoCargo`, error `NotWhileOccupied`).
    #[error("{0:?} cannot do that while occupied")]
    CarrierOccupied(EntityId),
    /// The transport lifecycle refused the operation.
    #[error(transparent)]
    Transport(#[from] TransportAdmissionError),
    /// A production refusal surfaced through this path.
    #[error(transparent)]
    Production(#[from] ProductionAdmissionError),
    /// Authoritative state is malformed; consumers must stop and report the diagnostic.
    #[error(transparent)]
    Invariant(#[from] ProductionInvariant),
}

/// What an accepted command did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameCommandReceipt {
    /// This many units took the order. Nothing has been paid or done yet.
    Accepted {
        /// Units that took the order.
        recipients: usize,
    },
    /// A cancellation returned these resources.
    Refunded {
        /// Minerals returned.
        minerals: u32,
        /// Gas returned.
        gas: u32,
    },
    /// The player gave the match up and is out of it.
    Surrendered,
}

/// Result of one command, correlated to its position in the tick bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCommandOutcome {
    /// Tick the command was processed in.
    pub tick: Tick,
    /// Index in the exact `TickBundle.commands` processed in that tick.
    pub command_index: usize,
    /// Issuing player.
    pub player: PlayerId,
    /// Receipt or reason. An ordinary rejection does not stop the simulation.
    pub result: Result<GameCommandReceipt, GameCommandError>,
}

/// Why a unit of the builder's own player keeps its place on a construction site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteKeeper {
    /// It holds its position.
    OnHold,
    /// It is burrowed, or about to be, and cannot move there.
    Burrowed,
    /// It is in another stance, or about to be, in which it cannot move.
    Sieged,
}

/// Where a unit's task was, for the report that it could not get there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskPlace {
    /// A resource node, or the extractor over it.
    Resource(ResourceKind),
    /// The structure or unit named: a depot, a carrier, or a passenger to pick up.
    Entity(EntityId),
    /// The site of a structure to start or go on with.
    Site,
    /// The point at which to set passengers down.
    UnloadPoint,
}

/// How a unit task ended, or a milestone in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskEventKind {
    /// The unit cannot do what its order asks: only direct order injection, or a harvest of a
    /// resource kind the catalog has no harvest for, can cause this.
    NotCapable,
    /// The unit could not get to where the task is.
    Unreachable(TaskPlace),
    /// This node and every usable node of its kind nearby have run out.
    ResourceExhausted,
    /// The order's node does not exist.
    UnknownResourceNode,
    /// The extractor over a gas node was lost.
    ExtractorLost,
    /// No completed depot remains; cargo stays on the unit.
    NoDepot,
    /// The structure could no longer be started when its builder arrived.
    BuildAbandoned(BuildRejection),
    /// Bodies stayed on the site until the builder's patience ran out.
    SiteObstructed,
    /// One of the owner's own units stands on the site by the player's will: it is not sent away,
    /// and the builder did not wait.
    SiteKept(SiteKeeper),
    /// The builder died with building orders whose foundations it had not laid. One event
    /// covers them all; [`TaskEvent::build`] is the first of them in its queue.
    BuilderLost {
        /// How many building orders it held besides that first one.
        further: u16,
    },
    /// The builder became the foundation it laid, and the building orders queued behind that one
    /// are gone with it. One event covers them all; [`TaskEvent::build`] is the first of them.
    BuilderConsumed {
        /// How many building orders were lost besides that first one.
        further: u16,
    },
    /// A cast that was to lay a structure arrived without the energy it costs.
    CastEnergy {
        /// Energy the cast costs, rounded down.
        required: u32,
        /// Energy the caster had, rounded down.
        available: u32,
    },
    /// A cast that was to lay a structure arrived, and the caster could not cast it for a reason
    /// that is neither its energy nor the site: a cooldown, spent charges or the caster's state.
    CastRefused,
    /// The foundation is gone.
    FoundationLost,
    /// The named foundation finished.
    StructureCompleted {
        /// The building that just became usable.
        foundation: EntityId,
    },
    /// The carrier is gone, or stopped being able to take this unit.
    CarrierUnavailable,
    /// No legal ground around the carrier remained for its passengers.
    NoUnloadSpace,
}

/// One unit's task event during a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEvent {
    /// Executed tick that produced this event.
    pub tick: Tick,
    /// Unit concerned. It may be gone by the time a consumer reads this event.
    pub entity: EntityId,
    /// Player the unit belonged to when the event happened, so a consumer can filter by viewer.
    pub owner: PlayerId,
    /// What happened.
    pub kind: TaskEventKind,
    /// The building order this event ended without a building, if it ended one.
    pub build: Option<BuildSite>,
}

/// Retained buffers and derived output of the task phase; excluded from checksums.
// PERFORMANCE RATIONALE:
// Why: The claims on resources are made and resolved every tick a worker waits at a node, and
//      fresh vectors would allocate on each of those ticks.
// What: The claims, the per-node tally and the waiting claimants are retained buffers, cleared
//      and refilled in place; none is read across ticks. So are the gatherers whose housing died
//      (plan `2026-11-24-hidden-harvesters` D-5) and the builders hidden in a fallen foundation
//      (plan `2026-12-10-faction-construction` D-4), unchangeable while entities are iterated.
// Trade-off: They keep their high-water capacity (the most claims of a tick, the map's node
//      count, the most gatherers or builders released at once) for the world's lifetime.
#[derive(Default)]
pub(crate) struct EconomyWorkspace {
    pub outcomes: Vec<GameCommandOutcome>,
    pub events: Vec<TaskEvent>,
    pub passengers: Vec<EntityId>,
    ids: Vec<EntityId>,
    /// This tick's claims on resources (plan `2026-11-23-harvest-occupancy` D-2); cleared
    /// every tick, never hashed.
    claims: Vec<harvest::Claim>,
    /// Per node of the map, its occupancy, claim and assigned count on a tick with claims.
    tally: Vec<harvest::NodeTally>,
    /// The claimants of a tick that were not granted their node.
    waiting: Vec<harvest::Claim>,
    /// The gatherers whose housing structure is dead or gone, in entity-ID order (plan
    /// `2026-11-24-hidden-harvesters` D-5); cleared every reap, never hashed.
    released: Vec<EntityId>,
    /// The units hidden inside a foundation that is dead or gone, in entity-ID order (plan
    /// `2026-12-10-faction-construction` D-4); cleared every reap, never hashed.
    pub(crate) consumed: Vec<EntityId>,
    /// The structures completed during this tick's task phase, in completion order (plan
    /// `2026-12-03-worker-to-unfinished-extractor` D-2): an extractor listed here is still a
    /// pending site, not a gather site, until the phase ends. Cleared at the start and the end
    /// of every task phase, so no other phase and no restored world reads it; never hashed.
    pub(crate) completed_this_phase: Vec<EntityId>,
}

/// A rectangle of grid cells, a building's or a resource node's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Footprint {
    /// Minimum X cell.
    pub left: u32,
    /// Minimum Y cell.
    pub bottom: u32,
    /// Width in cells.
    pub width: u32,
    /// Height in cells.
    pub height: u32,
}

impl Footprint {
    /// The cells of a placed footprint.
    pub(crate) fn of_placed(placed: &PlacedFootprint) -> Self {
        Self {
            left: placed.top_left.0,
            bottom: placed.top_left.1,
            width: u32::from(placed.width),
            height: u32::from(placed.height),
        }
    }

    pub(crate) fn of_structure(placed: &PlacedStructure) -> Self {
        Self {
            left: placed.top_left.0,
            bottom: placed.top_left.1,
            width: u32::from(placed.width),
            height: u32::from(placed.height),
        }
    }

    pub(crate) const fn cell(cell: (u32, u32)) -> Self {
        Self {
            left: cell.0,
            bottom: cell.1,
            width: 1,
            height: 1,
        }
    }

    pub(crate) const fn contains_cell(self, cell: (u32, u32)) -> bool {
        cell.0 >= self.left
            && cell.0 - self.left < self.width
            && cell.1 >= self.bottom
            && cell.1 - self.bottom < self.height
    }

    pub(crate) fn centre(self) -> SimVec2 {
        let centre = |start: u32, extent: u32| {
            SimScalar::from_num(start) + SimScalar::from_num(extent) * SimScalar::HALF
        };
        SimVec2::new(
            centre(self.left, self.width),
            centre(self.bottom, self.height),
        )
    }

    /// Whether `point` (world units) lies inside the rectangle or on its edge: where its
    /// [`Self::gap`] is zero. A builder that lays its foundation from the site's centre has
    /// arrived once its own centre is inside (plan `2026-12-10-faction-construction` D-4).
    pub(crate) fn contains(self, point: SimVec2) -> bool {
        let axis = |value: SimScalar, start: u32, extent: u32| {
            let raw = i128::from(value.raw());
            (i128::from(start) << 32) <= raw
                && raw <= (i128::from(start) + i128::from(extent)) << 32
        };
        axis(point.x, self.left, self.width) && axis(point.y, self.bottom, self.height)
    }

    /// Distance from `point` to the rectangle in world units; zero inside it.
    pub(crate) fn gap(self, point: SimVec2) -> Option<SimScalar> {
        let axis = |value: SimScalar, start: u32, extent: u32| {
            let low = i128::from(start) << 32;
            let high = (i128::from(start) + i128::from(extent)) << 32;
            let raw = i128::from(value.raw());
            (low - raw).max(raw - high).max(0)
        };
        let dx = i64::try_from(axis(point.x, self.left, self.width)).ok()?;
        let dy = i64::try_from(axis(point.y, self.bottom, self.height)).ok()?;
        crate::movement::checked_distance(
            SimVec2::ZERO,
            SimVec2::new(SimScalar::from_raw(dx), SimScalar::from_raw(dy)),
        )
    }
}

/// Where a walk to some footprint stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Approach {
    /// The unit can work on the footprint from where it stands.
    Arrived,
    /// A leg is under way.
    Walking,
    /// Legs keep ending out of reach, or the footprint has no walkable edge.
    Unreachable,
}

impl SimWorld {
    /// Results of this tick's economy, construction, transport and refused commands.
    /// Derived output: cleared at the start of every tick and never read by the simulation.
    #[must_use]
    pub fn game_command_outcomes(&self) -> &[GameCommandOutcome] {
        &self.economy.outcomes
    }

    /// Drains command results without discarding the buffer's capacity.
    pub fn drain_game_command_outcomes(&mut self) -> std::vec::Drain<'_, GameCommandOutcome> {
        self.economy.outcomes.drain(..)
    }

    /// Unit task events of the latest tick; derived output, cleared at the start of every tick.
    #[must_use]
    pub fn task_events(&self) -> &[TaskEvent] {
        &self.economy.events
    }

    /// Drains task events without discarding the buffer's capacity.
    ///
    /// Derived output, like [`Self::drain_game_command_outcomes`]: no checksum sees it.
    pub fn drain_task_events(&mut self) -> std::vec::Drain<'_, TaskEvent> {
        self.economy.events.drain(..)
    }

    pub(crate) fn clear_economy_outcomes(&mut self) {
        self.economy.outcomes.clear();
        self.economy.events.clear();
    }

    /// Admits one economy, construction, cancellation, transport, rally or hangar command.
    pub(crate) fn admit_game_command(
        &mut self,
        cmd: &PlayerCommand,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        let (player, recipients) = (cmd.player_id, cmd.entities.as_slice());
        match cmd.order {
            UnitOrder::Build { .. } => self.admit_build(player, recipients, &cmd.order, cmd.queue),
            UnitOrder::Construct { foundation } => {
                self.admit_construct(player, recipients, foundation, cmd.queue)
            }
            UnitOrder::CancelConstruction => self.cancel_foundations(player, recipients),
            UnitOrder::Harvest { target } => {
                self.admit_harvest(player, recipients, target, cmd.queue)
            }
            UnitOrder::ReturnCargo => self.admit_return_cargo(player, recipients, cmd.queue),
            UnitOrder::CancelProduction { job_index } => {
                self.admit_cancel_production(player, recipients, job_index)
            }
            UnitOrder::Load { carrier } => self.admit_load(player, recipients, carrier, cmd.queue),
            UnitOrder::UnloadAll => self.admit_unload(player, recipients, None, cmd.queue),
            UnitOrder::UnloadAt { target } => {
                self.admit_unload(player, recipients, Some(target), cmd.queue)
            }
            UnitOrder::LoadUnit { passenger } => {
                self.admit_load_unit(player, recipients, passenger, cmd.queue)
            }
            UnitOrder::LoadAll => self.admit_load_all(player, recipients, cmd.queue),
            UnitOrder::SetRally { target, slot } => {
                self.admit_set_rally(player, recipients, target, slot, cmd.queue)
            }
            UnitOrder::HangarBuild
            | UnitOrder::HangarCancelLast
            | UnitOrder::SetHangarAutoBuild { .. } => {
                self.admit_hangar_command(player, recipients, &cmd.order)
            }
            UnitOrder::SetCreepGeneration { on } => {
                self.admit_creep_generation(player, recipients, on)
            }
            UnitOrder::Morph { into } => self.admit_morph(player, recipients, into),
            UnitOrder::CancelMorph => self.cancel_morphs(player, recipients),
            UnitOrder::WarpIn { product, point } => {
                self.admit_warp_in(player, recipients, product, point)
            }
            UnitOrder::SetAutocast { ability, on } => {
                self.admit_autocast_command(player, recipients, ability, on)
            }
            UnitOrder::CancelChannel => self.admit_cancel_channel(player, recipients),
            UnitOrder::Merge { partner } => {
                self.admit_merge(player, recipients, partner, cmd.queue)
            }
            _ => Err(GameCommandError::UnsupportedOrder),
        }
    }

    fn admit_cancel_production(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        job_index: u32,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let &[producer] = recipients else {
            return Err(GameCommandError::SingleRecipientRequired);
        };
        let cancelled = self.cancel_production_job(producer, job_index)?.ok_or(
            GameCommandError::NoSuchJob {
                producer,
                job_index,
            },
        )?;
        Ok(GameCommandReceipt::Refunded {
            minerals: cancelled.refund_minerals,
            gas: cancelled.refund_gas,
        })
    }

    /// Refuses a selection unless every member exists, is alive, is owned and is in the world.
    ///
    /// Returns the player's slot, proven here, for callers that then touch per-player state.
    pub(crate) fn validate_selection(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
    ) -> Result<PlayerSlot, GameCommandError> {
        let Some(slot) = player.slot() else {
            return Err(GameCommandError::InvalidPlayer(player));
        };
        if recipients.is_empty() {
            return Err(GameCommandError::EmptySelection);
        }
        for &id in recipients {
            let entity = self
                .entities
                .get(&id)
                .ok_or(GameCommandError::MissingRecipient(id))?;
            if entity.owner != player {
                return Err(GameCommandError::ForeignRecipient(id));
            }
            if !entity.is_alive() {
                return Err(GameCommandError::DeadRecipient(id));
            }
            if entity.is_loaded_in_transport() {
                return Err(GameCommandError::LoadedRecipient(id));
            }
        }
        Ok(slot)
    }

    /// The selected unit whose archetype `capable` accepts to work at `site`: first one that
    /// already raises `foundation`, if the order is about one, then one with no building to raise
    /// or to start, then one that has; the nearest among equals, lowest ID on a tie. So a second
    /// building ordered with the same workers selected is not started by the builder of the first.
    pub(crate) fn nearest_recipient(
        &self,
        recipients: &[EntityId],
        site: Footprint,
        foundation: Option<EntityId>,
        capable: impl Fn(&UnitArchetype) -> bool,
    ) -> Option<EntityId> {
        let engagement = |entity: &Entity| {
            if foundation.is_some() && entity.foundation_in_hand() == foundation {
                0_u8
            } else if entity.has_building_ordered() {
                2
            } else {
                1
            }
        };
        recipients
            .iter()
            .filter_map(|&id| {
                let entity = self.entities.get(&id)?;
                let arch = self.catalog.get(entity.unit_type_id).ok()?;
                (capable(arch) && entity.settled_stance_goes_to_work(arch)).then_some((
                    engagement(entity),
                    site.gap(entity.position)?,
                    id,
                ))
            })
            .min()
            .map(|(_, _, id)| id)
    }

    /// Gives `id` an admitted task order.
    pub(crate) fn commit_task_order(
        &mut self,
        id: EntityId,
        order: UnitOrder,
        queue: bool,
    ) -> Result<(), GameCommandError> {
        let entity = self
            .entities
            .get_mut(&id)
            .ok_or(GameCommandError::MissingRecipient(id))?;
        match entity.issue_order(order, queue) {
            Ok(true) => Ok(()),
            Ok(false) => Err(GameCommandError::LoadedRecipient(id)),
            Err(_) => Err(ProductionInvariant::EntityState {
                entity: id,
                reason: "task order refused by entity admission",
            }
            .into()),
        }
    }

    /// Gives `id` an admitted order of worker's work: `Build`, `Construct`, `Harvest` or
    /// `ReturnCargo`. A builder raising a foundation finishes it first: the order takes the place
    /// of what was queued behind the construction, not of the construction itself, which would
    /// stand unfinished with its builder beside it. `Stop`, `Move` and every other order still
    /// call the builder away at once.
    pub(crate) fn commit_work_order(
        &mut self,
        id: EntityId,
        order: UnitOrder,
        queue: bool,
    ) -> Result<(), GameCommandError> {
        let in_hand = self
            .entities
            .get(&id)
            .and_then(Entity::foundation_in_hand)
            .filter(|foundation| {
                self.entities
                    .get(foundation)
                    .is_some_and(|site| site.is_alive() && site.construction.is_some())
            });
        let Some(foundation) = in_hand.filter(|_| !queue) else {
            return self.commit_task_order(id, order, queue);
        };
        if let Some(builder) = self.entities.get_mut(&id) {
            builder.order_queue.truncate(1);
        }
        if order == (UnitOrder::Construct { foundation }) {
            return Ok(());
        }
        self.commit_task_order(id, order, true)
    }

    /// Phase 2b: every unit whose front order is a task acts on it.
    ///
    /// Direct phase callers must establish `validate_transport_links` beforehand;
    /// normal `step_into` establishes this precondition once for its phase sequence.
    // PERFORMANCE RATIONALE:
    // Why: Tasks mutate the world, so they cannot run while iterating `entities`.
    // What: Collect the working units into one retained ID list per tick.
    // Trade-off: An O(N) scan per tick, with no allocation after the population high-water mark.
    pub fn update_unit_tasks(&mut self) {
        self.economy.completed_this_phase.clear();
        let mut ids = std::mem::take(&mut self.economy.ids);
        ids.clear();
        ids.extend(
            self.entities
                .values()
                .filter(|e| e.is_alive() && !e.is_loaded_in_transport() && e.has_task_order())
                .map(|e| e.id),
        );
        for &id in &ids {
            let order = self
                .entities
                .get(&id)
                .and_then(|actor| actor.order_queue.front().cloned());
            match order {
                Some(UnitOrder::Harvest { target }) => self.step_harvest(id, target),
                Some(UnitOrder::ReturnCargo) => self.step_return_cargo(id),
                Some(UnitOrder::Build {
                    structure_type,
                    cell_x,
                    cell_y,
                }) => self.step_build(id, structure_type, cell_x, cell_y),
                Some(UnitOrder::Construct { foundation }) => self.step_construct(id, foundation),
                Some(UnitOrder::Load { carrier }) => self.step_load(id, carrier),
                Some(UnitOrder::UnloadAll) => self.step_unload(id),
                Some(UnitOrder::UnloadAt { target }) => self.step_unload_at(id, target),
                Some(UnitOrder::LoadUnit { passenger }) => self.step_load_unit(id, passenger),
                Some(UnitOrder::LoadAll) => self.step_load_all(id),
                _ => {}
            }
        }
        self.settle_boarding_waits(&ids);
        self.economy.ids = ids;
        self.resolve_resource_claims();
        self.economy.completed_this_phase.clear();
    }

    /// The radius of `actor`, in world units.
    fn body_radius(&self, actor: &Entity) -> Option<SimScalar> {
        self.catalog
            .get(actor.unit_type_id)
            .ok()
            .map(|arch| arch.collision_radius)
    }

    /// Whether `actor` can work on `site` from where it stands.
    fn within_reach(&self, actor: &Entity, site: Footprint) -> bool {
        let Some(radius) = self.body_radius(actor) else {
            return false;
        };
        site.gap(actor.position)
            .is_some_and(|gap| gap <= radius + TASK_REACH)
    }

    /// Whether `actor`'s body touches `shape`: the distance from its centre to the shape is at
    /// most its collision radius, decided exactly on the Q16 grid as `capsule_meets` decides it
    /// (plan `2026-11-20-resource-footprints` D-7).
    fn touches(&self, actor: &Entity, shape: &PlacedFootprint) -> bool {
        let Some(radius) = self.body_radius(actor) else {
            return false;
        };
        // `capsule_meets` asks for strictly less than its radius; one Q16 step more makes it
        // "at most".
        let at_most = radius + SimScalar::from_raw(1 << 16);
        shape.capsule_meets(actor.position, actor.position, at_most)
    }

    /// Where a worker walks to touch `shape` (D-7): the walkable cell beside `site` nearest the
    /// worker, drawn in to the unit's terrain radius from the point of `shape` nearest that cell
    /// ([`contact_point`]). The terrain radius is at most the collision radius (a catalog
    /// invariant), so a leg that ends at its goal touches the shape.
    ///
    /// The goal must be a place the body can stand at, or the leg ends short of it and may not
    /// touch. A corner cell of the ring with a blocked neighbour (two mineral fields in one row,
    /// a field against a cliff) draws in to a point nearer that neighbour than the terrain
    /// radius, so the choice is the nearest cell whose point the body fits at; when it fits at
    /// none, the nearest cell, and the legs run out (`MAX_TASK_LEGS`).
    fn contact_goal(
        &mut self,
        id: EntityId,
        site: Footprint,
        shape: &PlacedFootprint,
    ) -> Option<SimVec2> {
        let actor = self.entities.get(&id)?;
        let arch = self.catalog.get(actor.unit_type_id).ok()?;
        let (from, terrain) = (actor.position, actor.locomotion(arch).terrain_radius);
        let nearest = contact_point(shape, self.approach_edge(from, site)?, terrain);
        if self.body_fits(id, terrain, nearest) {
            return Some(nearest);
        }
        let mut best = None;
        for (x, y) in ring_cells(site)? {
            if !self.cell_is_walkable(x, y) {
                continue;
            }
            let ring = Footprint::cell((x, y)).centre();
            let key = squared_distance(from, ring);
            if best.is_some_and(|(found, _): (_, SimVec2)| key >= found) {
                continue;
            }
            let point = contact_point(shape, ring, terrain);
            if self.body_fits(id, terrain, point) {
                best = Some((key, point));
            }
        }
        Some(best.map_or(nearest, |(_, point)| point))
    }

    /// Whether the body of `id`, a disc of its terrain radius `terrain` (world units), can stand
    /// at `point`: the fit test of its steps, against true terrain and every structure and
    /// resource node. `true` for an air body and on a map without a mesh, which have no such
    /// test.
    fn body_fits(&mut self, id: EntityId, terrain: SimScalar, point: SimVec2) -> bool {
        let Some(class) = self.step_class(id) else {
            return true;
        };
        if self.pathfinder.navmesh().is_none() {
            return true;
        }
        let request = contact_request(class, point, terrain);
        self.pathfinder
            .segment_is_passable(&self.map, &request, point, point)
    }

    /// Walks `id` until its body touches `shape`, whose cells are `site` (D-7): a harvest leg to
    /// a node or an extractor, or a delivery leg to a depot.
    pub(crate) fn approach_shape(
        &mut self,
        id: EntityId,
        site: Footprint,
        shape: &PlacedFootprint,
    ) -> Approach {
        let Some(actor) = self.entities.get(&id) else {
            return Approach::Unreachable;
        };
        if self.touches(actor, shape) {
            self.halt_task(id);
            return Approach::Arrived;
        }
        if actor.task.goal.is_some() {
            return Approach::Walking;
        }
        if actor.task.legs >= MAX_TASK_LEGS {
            return Approach::Unreachable;
        }
        match self.contact_goal(id, site, shape) {
            Some(point) => {
                self.set_task_goal(id, point);
                Approach::Walking
            }
            None => Approach::Unreachable,
        }
    }

    /// Whether a ground unit can stand at the middle of this cell.
    pub(crate) fn cell_is_walkable(&self, x: u32, y: u32) -> bool {
        self.map.cell(x, y).is_ok_and(|cell| {
            // An open footprint is walkable (plan `2026-12-15-swarm-playable` D-8).
            cell.flags.contains(CellFlags::GROUND_PATHABLE) && !self.map.structure_blocks_cell(cell)
        })
    }

    /// Where to walk to reach a one-cell target such as a resource node's cell or an unload
    /// cell: the middle of that cell when it is free, else [`Self::approach_edge`].
    pub(crate) fn approach_cell(&self, from: SimVec2, site: Footprint) -> Option<SimVec2> {
        if site.width == 1 && site.height == 1 && self.cell_is_walkable(site.left, site.bottom) {
            return Some(site.centre());
        }
        self.approach_edge(from, site)
    }

    /// The walkable point nearest `from` on the ring of cells around `site`: where a worker
    /// stands to build on the site, and where it goes to get off it (plan
    /// `2026-11-18-contour-footprints` D-9). Never a point of the site itself, even for a
    /// one-cell site, so a builder is never sent onto the cell it is about to occupy.
    pub(crate) fn approach_edge(&self, from: SimVec2, site: Footprint) -> Option<SimVec2> {
        let mut best = None;
        for (x, y) in ring_cells(site)? {
            if !self.cell_is_walkable(x, y) {
                continue;
            }
            let point = Footprint::cell((x, y)).centre();
            let key = squared_distance(from, point);
            if best.is_none_or(|(nearest, _)| key < nearest) {
                best = Some((key, point));
            }
        }
        best.map(|(_, point)| point)
    }

    /// Stops `id` and forgets its leg: it is where it needs to be.
    pub(crate) fn halt_task(&mut self, id: EntityId) {
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.task.goal = None;
            actor.task.legs = 0;
            actor.velocity = SimVec2::ZERO;
        }
    }

    /// Sets `id` off toward `goal` on a fresh leg.
    pub(crate) fn set_task_goal(&mut self, id: EntityId, goal: SimVec2) {
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.task.goal = Some(goal);
            actor.task.legs = actor.task.legs.saturating_add(1);
            actor.movement.restart();
        }
    }

    /// Walks `id` to the edge of `site`, reporting how that stands this tick. `goal` chooses the
    /// point walked to: [`Self::approach_cell`] for harvest targets, [`Self::approach_edge`]
    /// for construction sites.
    pub(crate) fn approach_footprint(
        &mut self,
        id: EntityId,
        site: Footprint,
        goal: fn(&Self, SimVec2, Footprint) -> Option<SimVec2>,
    ) -> Approach {
        let Some(actor) = self.entities.get(&id) else {
            return Approach::Unreachable;
        };
        if self.within_reach(actor, site) {
            self.halt_task(id);
            return Approach::Arrived;
        }
        if actor.task.goal.is_some() {
            return Approach::Walking;
        }
        if actor.task.legs >= MAX_TASK_LEGS {
            return Approach::Unreachable;
        }
        match goal(self, actor.position, site) {
            Some(point) => {
                self.set_task_goal(id, point);
                Approach::Walking
            }
            None => Approach::Unreachable,
        }
    }

    /// Ends the front task order of `id`, reporting `kind` if there is something to report.
    ///
    /// An unregistered `id` has no order to end and no owner to tell, so it reports nothing.
    pub(crate) fn end_task(&mut self, id: EntityId, kind: Option<TaskEventKind>) {
        let Some(actor) = self.entities.get_mut(&id) else {
            return;
        };
        let ended = actor.order_queue.pop_front();
        actor.abandon_task_leg();
        actor.velocity = SimVec2::ZERO;
        actor.movement.restart();
        actor.current_anim = AnimState::Idle;
        if let Some(kind) = kind {
            self.raise_task_event(id, kind, ended.as_ref().and_then(BuildSite::of_order));
        }
    }

    /// Ends the front task order of `id` without stopping it (plan
    /// `2026-12-07-transport-unload-cadence` D-4): the order is popped and its leg forgotten, but
    /// velocity and animation are left alone, so a unit in motion glides on by its deceleration
    /// (B-39) or takes up the order queued behind. Reports nothing.
    pub(crate) fn finish_task_gliding(&mut self, id: EntityId) {
        if let Some(actor) = self.entities.get_mut(&id) {
            actor.order_queue.pop_front();
            actor.abandon_task_leg();
            actor.movement.restart();
        }
    }

    /// Raises a [`TaskEvent`] of `kind` for `id` on this tick, without touching its orders; a
    /// unit that no longer exists raises nothing.
    pub(crate) fn report_task_event(&mut self, id: EntityId, kind: TaskEventKind) {
        self.raise_task_event(id, kind, None);
    }

    /// Reports the orders to place a structure that die with `id`, which is about to leave the
    /// world dead; a unit holding none raises nothing.
    pub(crate) fn report_lost_builder(&mut self, id: EntityId) {
        self.report_unraised_orders(id, 0, |further| TaskEventKind::BuilderLost { further });
    }

    /// Reports the orders to place a structure queued behind the one builder `id` is carrying out
    /// by becoming its foundation; call it while the queue still holds them.
    pub(crate) fn report_consumed_builder(&mut self, id: EntityId) {
        self.report_unraised_orders(id, 1, |further| TaskEventKind::BuilderConsumed { further });
    }

    /// Raises one event of `kind`, given how many orders follow the first, for the orders of
    /// `id` past the first `skip` that are to place a structure ([`Self::planned_site`]).
    fn report_unraised_orders(
        &mut self,
        id: EntityId,
        skip: usize,
        kind: fn(u16) -> TaskEventKind,
    ) {
        let Some(actor) = self.entities.get(&id) else {
            return;
        };
        let mut sites = actor
            .order_queue
            .iter()
            .skip(skip)
            .filter_map(|order| self.planned_site(id, order));
        let Some(first) = sites.next() else {
            return;
        };
        let further = u16::try_from(sites.count()).unwrap_or(u16::MAX);
        self.raise_task_event(id, kind(further), Some(first));
    }

    /// [`Self::report_task_event`], naming the building order the event ended.
    pub(crate) fn raise_task_event(
        &mut self,
        id: EntityId,
        kind: TaskEventKind,
        build: Option<BuildSite>,
    ) {
        let Some(owner) = self.entities.get(&id).map(|actor| actor.owner) else {
            return;
        };
        self.economy.events.push(TaskEvent {
            tick: Tick(self.current_tick),
            entity: id,
            owner,
            kind,
            build,
        });
    }

    /// Replaces the front task order of `id` with `order`, starting it from a clean leg. The
    /// orders queued behind it are kept, and still wait for the replacement to end (plan
    /// `2026-12-03-harvest-yields-to-queued-orders` D-1: a harvest moving on to another node
    /// yields only at that trip's delivery).
    pub(crate) fn replace_task_order(&mut self, id: EntityId, order: UnitOrder) {
        if let Some(actor) = self.entities.get_mut(&id) {
            // Task orders only: a route order inserted here would bypass the ordinal count of
            // route groups (plan `2026-11-10-group-routing`, D-1).
            debug_assert!(!crate::entity::is_route_order(&order));
            actor.order_queue.pop_front();
            actor.order_queue.push_front(order);
            actor.abandon_task_leg();
            actor.movement.restart();
        }
    }
}

/// A task record with its leg cleared, keeping only what outlives orders.
pub(crate) const fn fresh_leg(task: UnitTask) -> UnitTask {
    UnitTask {
        goal: None,
        legs: 0,
        gather_ticks: 0,
        return_ticks: 0,
        wait_ticks: 0,
        depot: None,
        last_node: task.last_node,
        housed_in: None,
    }
}

/// The cells of the ring around `site` that lie on the grid's non-negative side, in
/// [`ring_perimeter`]'s order. `None` when the site's bounds do not fit the perimeter's `i32`.
fn ring_cells(site: Footprint) -> Option<impl Iterator<Item = (u32, u32)>> {
    let bound = |value: u32| i32::try_from(value).ok();
    let left = bound(site.left)?;
    let bottom = bound(site.bottom)?;
    let right = bound(site.left + site.width)?;
    let top = bound(site.bottom + site.height)?;
    Some(
        ring_perimeter(left - 1, right, bottom - 1, top)
            .filter_map(|(x, y)| Some((u32::try_from(x).ok()?, u32::try_from(y).ok()?))),
    )
}

/// The point at `terrain` world units from `shape` on the side of `ring`, a point outside it:
/// where a body of that terrain radius stands nearest `ring` while touching the shape. `ring`
/// itself when it lies on the outline.
fn contact_point(shape: &PlacedFootprint, ring: SimVec2, terrain: SimScalar) -> SimVec2 {
    let nearest = shape.nearest_outline_point(ring);
    let away = (ring - nearest).normalize_or_zero();
    if away == SimVec2::ZERO {
        return ring;
    }
    // One Q16 step beyond the terrain radius: a body exactly at its terrain radius from an
    // obstacle touches it, and the route's fit test asks for strictly more.
    nearest + away * (terrain + SimScalar::from_raw(1 << 16))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    const SITE: Footprint = Footprint {
        left: 4,
        bottom: 6,
        width: 3,
        height: 2,
    };

    #[test]
    fn gap_is_zero_on_and_inside_the_rectangle() {
        for inside in [point(4.0, 6.0), point(5.5, 7.0), point(7.0, 8.0)] {
            assert_eq!(SITE.gap(inside), Some(SimScalar::ZERO));
        }
    }

    #[test]
    fn gap_measures_to_the_nearest_edge_or_corner() {
        assert_eq!(SITE.gap(point(2.0, 7.0)), Some(SimScalar::from_num(2)));
        assert_eq!(SITE.gap(point(5.0, 9.5)), Some(SimScalar::from_num(1.5)));
        assert_eq!(SITE.gap(point(10.0, 12.0)), Some(SimScalar::from_num(5)));
    }

    #[test]
    fn point_containment_is_where_the_gap_is_zero() {
        for inside in [
            point(4.0, 6.0),
            point(5.5, 7.0),
            point(7.0, 8.0),
            point(4.0, 8.0),
        ] {
            assert!(SITE.contains(inside), "{inside:?}");
        }
        for outside in [
            point(3.99, 7.0),
            point(7.01, 7.0),
            point(5.0, 5.99),
            point(5.0, 8.01),
        ] {
            assert!(!SITE.contains(outside), "{outside:?}");
            assert!(SITE.gap(outside).is_some_and(|gap| gap > SimScalar::ZERO));
        }
    }

    #[test]
    fn cell_containment_excludes_the_far_edges() {
        assert!(SITE.contains_cell((4, 6)));
        assert!(SITE.contains_cell((6, 7)));
        assert!(!SITE.contains_cell((7, 7)));
        assert!(!SITE.contains_cell((6, 8)));
        assert!(!SITE.contains_cell((3, 6)));
    }

    #[test]
    fn centre_lies_in_the_middle_of_the_cells() {
        assert_eq!(SITE.centre(), point(5.5, 7.0));
        assert_eq!(Footprint::cell((2, 3)).centre(), point(2.5, 3.5));
    }
}
