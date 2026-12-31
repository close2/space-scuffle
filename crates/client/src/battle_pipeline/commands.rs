//! Retains player intent until the sole tick owner executes it. Recipients and
//! local sequence identities are captured at submission; execution revalidates
//! those same actors rather than silently substituting a later UI selection.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write;

use bevy::prelude::Resource;
use lockstep::{SubmitError, Turn};
use sim_core::production::WarpInAdmissionError;
use sim_core::upgrades::OVERCLOCK_ABILITY_SLUG;
use sim_core::{movement::MovementLayer, Entity, SimWorld, UnitArchetype, MAX_QUEUED_ORDERS};
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, AttackCommand, Attribute, EntityId,
    FilterAlliance, FollowKind, HealedVital, PlayerCommand, PlayerId, SimScalar, SimVec2,
    SiteRefusal, StructureRule, Tick, TickBundle, UnitOrder, UnitTypeId,
};

use crate::battle_input::context_order::SmartPlan;
use crate::sound::cues::{Cue, Cues};

/// Successful session-commit identity, independent of ticks and recycled entity IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionGeneration(u64);

impl SessionGeneration {
    /// Returns the first committed session identity.
    pub const FIRST: Self = Self(1);

    /// Returns a distinct replacement identity before any scene mutation.
    /// # Errors
    /// Exhaustion rejects replacement instead of aliasing an earlier session.
    pub fn next(self) -> Result<Self, SubmissionError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(SubmissionError::GenerationExhausted)
    }

    /// Returns the numeric identity for diagnostics and capture manifests.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Client-local ordered submission identity; never authoritative simulation state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubmissionSequence(pub u64);

/// Explicit intent admission/revalidation failure, separate from simulation outcomes.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SubmissionError {
    /// No successful loaded-session commit is available for controls.
    #[error("battle session is not ready")]
    NotReady,
    /// Local identity space cannot wrap safely.
    #[error("battle session generation exhausted")]
    GenerationExhausted,
    /// Local submission identity space cannot wrap safely.
    #[error("battle command submission sequence exhausted")]
    SequenceExhausted,
    /// A queued request must belong to the current committed session.
    #[error("command belongs to a replaced battle session")]
    StaleGeneration,
    /// The current client queue intentionally exposes only implemented controls.
    #[error("this order is not exposed by the battle command queue")]
    UnsupportedOrder,
    /// Unsupported/nonparticipant simulation owner.
    #[error("invalid command player {0:?}")]
    InvalidPlayer(PlayerId),
    /// No selected or capable recipients.
    #[error("no eligible recipients for this order")]
    EmptySelection,
    /// Selected entity disappeared before execution.
    #[error("command recipient {0:?} no longer exists")]
    MissingRecipient(EntityId),
    /// Ownership cannot be inferred from a prior selection.
    #[error("command recipient {0:?} is owned by another player")]
    ForeignRecipient(EntityId),
    /// A dead, transported or (for every order but cancelling) unfinished recipient.
    #[error("command recipient {0:?} is unavailable")]
    UnavailableRecipient(EntityId),
    /// Required authored mechanic is absent or currently inapplicable.
    #[error("command recipient {0:?} lacks the required active capability")]
    Capability(EntityId),
    /// A live actor's missing catalog definition is a fatal session invariant.
    #[error("command recipient {0:?} has no valid catalog definition")]
    MissingArchetype(EntityId),
    /// A direct attack needs a live, exposed hostile target.
    #[error("attack target {0:?} is unavailable or friendly")]
    InvalidTarget(EntityId),
    /// The pointer found neither a target nor walkable ground to send units to.
    #[error("no walkable ground at the order destination")]
    NoDestination,
    /// The match has ended, so nothing further can be ordered. Looking around still works.
    #[error("the match is over")]
    MatchOver,
    /// A unit holds [`MAX_QUEUED_ORDERS`] orders, so one queued behind them is left out. Told
    /// once until it has room again; the simulation leaves the order out by itself.
    #[error("a unit's order queue is full")]
    OrderQueueFull,
    /// This player was defeated in a match that continues without them.
    #[error("{0:?} has been defeated")]
    PlayerDefeated(PlayerId),
    /// A `Build` names an identity the loaded catalog does not hold.
    #[error("structure {0:?} is not in the catalog")]
    InvalidStructure(UnitTypeId),
    /// The site cannot take the structure, by what the player knows. No entity is named.
    #[error("the site was refused: {0:?}")]
    SiteRefused(SiteRefusal),
    /// A key pressed a disabled command card entry. Holds the sentence its tooltip shows.
    #[error("the card entry is locked: {0}")]
    CardLocked(String),
    /// A cast that needs a unit was aimed where the viewer sees none.
    #[error("no unit to cast on there")]
    NoCastTarget,
    /// The same for a cast that takes structures alone.
    #[error("no structure to cast on there")]
    NoCastStructure,
    /// No selected caster would take the cast at that target now: the target is invalid,
    /// unseen or refused by the ability's filter.
    #[error("no selected unit can cast that there")]
    CastRefused,
    /// The network match cannot take the order to the other player.
    #[error("the order cannot be sent: {0}")]
    Undeliverable(SubmitError),
    /// A healer was aimed at an own unit that misses nothing.
    #[error("the unit is already at full health")]
    AlreadyWhole,
    /// A healer of shields was aimed at an own unit whose shields miss nothing.
    #[error("the unit's shields are already full")]
    ShieldsFull,
    /// A healer of shields was aimed at an own unit that has none.
    #[error("the unit has no shields")]
    NoShields,
    /// A healer of living units was aimed at an own unit or building that is none.
    #[error("the target is no living unit")]
    NotLiving,
    /// A healer of machines was aimed at an own unit that is none.
    #[error("the target is no machine")]
    NotMachine,
    /// Every caster is a building that cannot reach the target.
    #[error("the target is too far away")]
    CastTooFar,
    /// Every caster is a building without power.
    #[error("the building has no power")]
    CastUnpowered,
    /// Every caster lacks the energy, spent since the cast was armed.
    #[error("not enough energy")]
    CastEnergy,
    /// The player lacks the minerals of the structure the cast lays.
    #[error("not enough minerals (need {required}, have {available})")]
    CastMinerals {
        /// The structure's mineral price.
        required: u32,
        /// The player's minerals.
        available: u32,
    },
    /// The player lacks the gas of the structure the cast lays.
    #[error("not enough gas (need {required}, have {available})")]
    CastGas {
        /// The structure's gas price.
        required: u32,
        /// The player's gas.
        available: u32,
    },
    /// An ability for own units alone was aimed at another player's.
    #[error("only an own unit or building takes it")]
    CastNotOwn,
    /// An ability for finished units was aimed at an own one still under construction.
    #[error("the target is not finished yet")]
    CastUnfinished,
    /// An ability that speeds production up was aimed at an own unit or building that has none.
    #[error("the target trains and researches nothing")]
    CastOnIdleKind,
    /// A warp-in was clicked where the player knows the admission would refuse it: the
    /// admission's own reason.
    #[error("the warp-in was refused: {0}")]
    WarpInRefused(WarpInAdmissionError),
}

impl SubmissionError {
    /// Distinguishes corrupt client/world identities from ordinary player rejection.
    #[must_use]
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::GenerationExhausted | Self::SequenceExhausted | Self::MissingArchetype(_)
        )
    }
}

/// Which way a mode command switches: the simulation's own direction (plan
/// `2026-12-08-liberator-defender-viking-landing` D-1), re-exported where the card and the
/// command mode have always named it.
pub use sim_types::ModeDirection;

/// What a targeted effect-tree ability aims at (plan `2026-11-10-spellcaster-mechanics` D-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CastTarget {
    /// A point on the ground: `AbilityTargetKind::TargetPosition`.
    Point,
    /// A unit: `AbilityTargetKind::TargetEntity`.
    Unit,
    /// No target: an `AbilityTargetKind::InstantSelf` effect tree, cast at once on each caster
    /// (plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    Instant,
}

/// Names one targeted cast of the catalog by the first archetype that declares it.
///
/// The ability's `name` at `ability_index` of `holder` is the cast's identity: every archetype
/// whose first cast ability of that name and target kind ([`cast_ability_index`]) is in the
/// selection takes part, whatever its own index. The key holds no string, so a command mode
/// that carries it stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CastKey {
    /// The archetype the catalog first found the ability on.
    pub holder: UnitTypeId,
    /// Index of the ability in `holder`'s `abilities`.
    pub ability_index: u8,
}

impl CastKey {
    /// The ability this key names in `world`'s catalog, with its target, if it is a targeted
    /// effect-tree ability there.
    #[must_use]
    pub fn ability(self, world: &SimWorld) -> Option<(&AbilitySpec, CastTarget)> {
        let ability = world
            .catalog
            .get(self.holder)
            .ok()?
            .abilities
            .get(usize::from(self.ability_index))?;
        cast_of_ability(ability).map(|target| (ability, target))
    }
}

/// Names the switch into one zoned mode by the first archetype that declares it (plan
/// `2026-12-08-liberator-defender-viking-landing` D-3, C-2): the mode its `ToggleMode` ability at
/// `ability_index` of `holder` switches. The key holds no string, so a command mode that carries
/// it stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ZoneKey {
    /// The archetype the card found the switch on.
    pub holder: UnitTypeId,
    /// Index of the switch in `holder`'s `abilities`.
    pub ability_index: u8,
}

impl ZoneKey {
    /// The zoned mode this key names in `world`'s catalog: its name and its zone, if the
    /// holder's ability there switches a mode with a zone.
    #[must_use]
    pub fn mode(self, world: &SimWorld) -> Option<(&str, &sim_types::ModeZoneSpec)> {
        let archetype = world.catalog.get(self.holder).ok()?;
        let ability = archetype.abilities.get(usize::from(self.ability_index))?;
        let name = mode_of_ability(archetype, ability)?;
        let zone = archetype.get_mode(name)?.zone.as_ref()?;
        Some((name, zone))
    }
}

/// One cast as the player aimed it, for [`BattleCommandQueue::submit_cast`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastOrder {
    /// The cast.
    pub key: CastKey,
    /// The point aimed at, in world units, for a point cast.
    pub target_pos: Option<SimVec2>,
    /// The unit aimed at, for a unit cast.
    pub target_entity: Option<EntityId>,
    /// Whether Shift queues it after the casters' current orders.
    pub queued: bool,
}

/// What a pending mode switch must still hold when its tick takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingMode {
    /// The direction the player pressed.
    direction: ModeDirection,
}

struct PendingCommand {
    generation: SessionGeneration,
    sequence: SubmissionSequence,
    command: PlayerCommand,
    /// `Some` for a mode switch, which revalidates by direction ([`validate_mode_switch`]).
    mode: Option<PendingMode>,
}

/// Revalidation evidence for an intent omitted from an actual execution bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedSubmission {
    /// Session originally targeted by this request.
    pub generation: SessionGeneration,
    /// Local identity correlating the request with its original UI/controller action.
    pub sequence: SubmissionSequence,
    /// Intended owner, retained even when recipients changed ownership.
    pub player: PlayerId,
    /// Exact client rejection; no authoritative success receipt is fabricated.
    pub reason: SubmissionError,
}

/// What the interface sounds like when `order` is admitted; `None` for one that sends nobody anywhere.
const fn order_cue(order: &UnitOrder) -> Option<Cue> {
    match order {
        UnitOrder::Move { .. }
        | UnitOrder::Harvest { .. }
        | UnitOrder::ReturnCargo
        | UnitOrder::Construct { .. }
        | UnitOrder::Load { .. }
        | UnitOrder::LoadUnit { .. }
        | UnitOrder::UnloadAt { .. }
        | UnitOrder::SetRally { .. }
        | UnitOrder::Follow {
            kind: FollowKind::Move,
            ..
        } => Some(Cue::OrderMove),
        UnitOrder::AttackMove { .. }
        | UnitOrder::AttackTarget { .. }
        | UnitOrder::Follow {
            kind: FollowKind::AcquireMove,
            ..
        } => Some(Cue::OrderAttack),
        UnitOrder::Build { .. } | UnitOrder::WarpIn { .. } => Some(Cue::Place),
        _ => None,
    }
}

/// Whether a unit carries `order` out itself. The others switch or cancel something, are for what a
/// structure makes, or name no unit.
const fn is_unit_order(order: &UnitOrder) -> bool {
    !matches!(
        order,
        UnitOrder::Idle
            | UnitOrder::Produce { .. }
            | UnitOrder::Research { .. }
            | UnitOrder::CancelConstruction
            | UnitOrder::CancelProduction { .. }
            | UnitOrder::CancelMorph
            | UnitOrder::CancelChannel
            | UnitOrder::SetRally { .. }
            | UnitOrder::HangarBuild
            | UnitOrder::HangarCancelLast
            | UnitOrder::SetHangarAutoBuild { .. }
            | UnitOrder::SetCreepGeneration { .. }
            | UnitOrder::SetAutocast { .. }
            | UnitOrder::WarpIn { .. }
            | UnitOrder::Surrender
    )
}

/// Persistent pending commands and cached human-readable submission status.
#[derive(Resource, Default)]
pub struct BattleCommandQueue {
    generation: Option<SessionGeneration>,
    next_sequence: u64,
    pending: VecDeque<PendingCommand>,
    /// How many commands at the front of `pending` a network match has taken: they are under way
    /// to their tick and can no longer be refused here. Always 0 without one.
    sent: usize,
    status: String,
    /// How many submissions [`Self::reject`] has recorded this session.
    refusals: u64,
    latest_refusal: Option<SubmissionError>,
    /// The orders admitted that have a sound of the interface.
    cues: Cues,
    /// How many orders to units were admitted.
    unit_orders: u64,
    /// The units whose full queue the player has been told of.
    full_queues: BTreeSet<EntityId>,
}

impl BattleCommandQueue {
    /// Commits a new session identity and discards only replaced-session intent.
    /// # Errors
    /// Rejects a reused or older identity without discarding pending intent.
    pub fn activate(&mut self, generation: SessionGeneration) -> Result<(), SubmissionError> {
        if self.generation.is_some_and(|current| generation <= current) {
            return Err(SubmissionError::StaleGeneration);
        }
        self.generation = Some(generation);
        self.pending.clear();
        self.sent = 0;
        self.status.clear();
        self.refusals = 0;
        self.latest_refusal = None;
        self.full_queues.clear();
        Ok(())
    }

    /// Returns the successfully committed identity, or None before readiness.
    #[must_use]
    pub fn generation(&self) -> Option<SessionGeneration> {
        self.generation
    }

    /// Inspects captured requests in FIFO order without mutating or consuming them, in a network
    /// match those under way to their tick too.
    pub fn pending_commands(&self) -> impl Iterator<Item = (SubmissionSequence, &PlayerCommand)> {
        self.pending
            .iter()
            .map(|pending| (pending.sequence, &pending.command))
    }

    /// The orders admitted so far that have a sound of the interface.
    #[must_use]
    pub const fn cues(&self) -> &Cues {
        &self.cues
    }

    /// How many orders were admitted that a unit carries out itself, and answers.
    #[must_use]
    pub const fn unit_orders(&self) -> u64 {
        self.unit_orders
    }

    /// Returns the pending count without consuming intent on paused/no-tick frames.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Returns retained status text; it changes only on submissions/execution.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Notes that the key of a button was pressed and did what the button does, so that it sounds as
    /// the mouse on that button.
    pub fn note_press(&mut self) {
        self.cues.give(Cue::Click);
    }

    /// Records an immediate UI/controller rejection without changing the simulation.
    pub fn reject(&mut self, error: &SubmissionError) {
        self.write_rejection_status(error);
        self.refusals = self.refusals.saturating_add(1);
        self.latest_refusal = Some(error.clone());
    }

    /// The latest refusal of [`Self::reject`], with a serial that changes on each one.
    ///
    /// [`Self::status`] cannot tell a consumer this: it also reports routine progress, and a
    /// later submission overwrites it. Revalidation failures are not included, because they are
    /// reported per player as [`RejectedSubmission`] records.
    #[must_use]
    pub fn latest_refusal(&self) -> Option<(u64, &SubmissionError)> {
        self.latest_refusal
            .as_ref()
            .map(|error| (self.refusals, error))
    }

    fn write_rejection_status(&mut self, error: &SubmissionError) {
        self.status.clear();
        super::status::write_submission_rejection(&mut self.status, error);
    }

    /// Captures a complete command in FIFO order without advancing the world.
    /// # Errors
    /// Rejects absent session, invalid recipients/capabilities or identity exhaustion.
    pub fn submit(
        &mut self,
        world: &SimWorld,
        command: PlayerCommand,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        validate(world, &command)?;
        self.capture(world, generation, command, None)
    }

    /// Whether `player` can give the match up now: it goes on, they are still in it, and no
    /// surrender of theirs waits for its tick.
    #[must_use]
    pub fn can_surrender(&self, world: &SimWorld, player: PlayerId) -> bool {
        accepts_orders(world, player).is_ok() && self.pending_surrender(player).is_none()
    }

    /// The surrender of `player` that still waits for its tick.
    pub(crate) fn pending_surrender(&self, player: PlayerId) -> Option<SubmissionSequence> {
        self.pending_commands()
            .find(|(_, command)| {
                command.player_id == player && command.order == UnitOrder::Surrender
            })
            .map(|(sequence, _)| sequence)
    }

    /// Gives the match up for `player`, on the next tick. While one surrender waits, another call
    /// adds none and returns the waiting one.
    /// # Errors
    /// The typed errors of [`Self::submit`], such as a match that is over.
    pub fn submit_surrender(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
    ) -> Result<SubmissionSequence, SubmissionError> {
        if let Some(waiting) = self.pending_surrender(player) {
            return Ok(waiting);
        }
        self.submit(
            world,
            PlayerCommand {
                player_id: player,
                entities: Vec::new(),
                order: UnitOrder::Surrender,
                queue: false,
            },
        )
    }

    /// Appends one admitted command in FIFO order and reports the queue.
    fn capture(
        &mut self,
        world: &SimWorld,
        generation: SessionGeneration,
        command: PlayerCommand,
        mode: Option<PendingMode>,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let next = self
            .next_sequence
            .checked_add(1)
            .ok_or(SubmissionError::SequenceExhausted)?;
        let sequence = SubmissionSequence(next);
        let order = &command.order;
        self.unit_orders += u64::from(is_unit_order(order));
        if let Some(cue) = order_cue(order) {
            self.cues.give(cue);
        }
        let newly_full = self.note_full_queues(world, &command);
        self.pending.push_back(PendingCommand {
            generation,
            sequence,
            command,
            mode,
        });
        self.next_sequence = next;
        self.status.clear();
        super::status::write_order_count(&mut self.status, self.pending.len(), "queued");
        if newly_full {
            self.reject(&SubmissionError::OrderQueueFull);
        }
        Ok(sequence)
    }

    /// Whether `command` gives a unit an order that it has no room for and whose player has not
    /// been told of that yet. An order that is not queued empties the queue.
    fn note_full_queues(&mut self, world: &SimWorld, command: &PlayerCommand) -> bool {
        let mut news = false;
        for &id in &command.entities {
            let queued = world.entities.get(&id).map(|unit| unit.order_queue.len());
            if command.queue && queued.is_some_and(|orders| orders >= MAX_QUEUED_ORDERS) {
                news |= self.full_queues.insert(id);
            } else {
                self.full_queues.remove(&id);
            }
        }
        news
    }

    /// Sends the switch of `mode_name` in `direction` to every member of `selection` that can
    /// make it now, one command per distinct ability index, in ascending index order. With the
    /// direction comes `target`, the point, world units, a zoned mode is entered on, and `None`
    /// for every other switch
    /// (plan `2026-12-08-liberator-defender-viking-landing` D-1, D-3).
    ///
    /// A member is a recipient when the player may still give orders, it is owned, alive,
    /// finished and not carried, its archetype has a mode ability for `mode_name` (the first,
    /// by index), and the simulation would take the order
    /// ([`SimWorld::switch_order_admission`]: the settled stance suits `direction`, and the
    /// switch is cast now or after a running channel; a switch Shift queues behind other orders
    /// is judged when it reaches the front). Each command carries its direction
    /// (`UnitOrder::SwitchMode`), and [`Self::prepare_tick`] checks it again against the tick's
    /// world.
    /// Returns the sequence of the last command. Allocation belongs to the user action.
    /// # Errors
    /// [`SubmissionError::EmptySelection`] if no member qualifies, a closed match, a missing
    /// archetype, or identity exhaustion.
    pub fn submit_mode_switch(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        selection: &[EntityId],
        mode_name: &str,
        (direction, target): (ModeDirection, Option<SimVec2>),
        queued: bool,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        accepts_orders(world, player)?;
        if player.slot().is_none() {
            return Err(SubmissionError::InvalidPlayer(player));
        }
        // (ability index, recipients), kept sorted by index.
        let mut groups: Vec<(u8, Vec<EntityId>)> = Vec::new();
        for id in selection {
            let Some(entity) = world.entities.get(id).filter(|entity| {
                entity.owner == player && can_receive_order(entity, &UnitOrder::Idle)
            }) else {
                continue;
            };
            let archetype = world
                .catalog
                .get(entity.unit_type_id)
                .map_err(|_| SubmissionError::MissingArchetype(*id))?;
            let Some(index) = mode_ability_index(archetype, mode_name) else {
                continue;
            };
            if !can_switch(world, entity, index, (direction, target), queued) {
                continue;
            }
            match groups.binary_search_by_key(&index, |(group, _)| *group) {
                Ok(at) => groups[at].1.push(*id),
                Err(at) => groups.insert(at, (index, vec![*id])),
            }
        }
        let mut last = Err(SubmissionError::EmptySelection);
        for (ability_index, entities) in groups {
            let command = PlayerCommand {
                player_id: player,
                entities,
                order: UnitOrder::SwitchMode {
                    ability_index,
                    direction,
                    target,
                },
                queue: queued,
            };
            last = Ok(self.capture(world, generation, command, Some(PendingMode { direction }))?);
        }
        last
    }

    /// Sends the cast `key` names, at `target_pos` (world units) or on `target_entity`, to every
    /// member of `selection` that would take it now, one command per distinct ability index, in
    /// ascending index order.
    ///
    /// A member takes part when it is owned, alive, finished and not carried, its archetype's
    /// first cast ability of the key's name and target kind is at that index
    /// ([`cast_ability_index`]), and the simulation would accept the order
    /// ([`SimWorld::would_accept_cast_order`]: unlock, cooldown, energy, target). Range is not
    /// asked: the caster walks into range. The whole capable group is sent, and the simulation
    /// picks the one caster of a non-queued single-caster ability. Returns the sequence of the
    /// last command. Allocation belongs to the user action.
    /// # Errors
    /// [`SubmissionError::CastRefused`] if a member has the ability but none would take the
    /// cast, [`SubmissionError::EmptySelection`] if no member has it, a closed match, a missing
    /// archetype or identity exhaustion.
    pub fn submit_cast(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        selection: &[EntityId],
        cast: CastOrder,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        accepts_orders(world, player)?;
        if player.slot().is_none() {
            return Err(SubmissionError::InvalidPlayer(player));
        }
        let (ability, target) = cast
            .key
            .ability(world)
            .ok_or(SubmissionError::UnsupportedOrder)?;
        // (ability index, recipients), kept sorted by index.
        let mut groups: Vec<(u8, Vec<EntityId>)> = Vec::new();
        let mut holders = false;
        for id in selection {
            let Some(entity) = world.entities.get(id).filter(|entity| {
                entity.owner == player && can_receive_order(entity, &UnitOrder::Idle)
            }) else {
                continue;
            };
            let archetype = world
                .catalog
                .get(entity.unit_type_id)
                .map_err(|_| SubmissionError::MissingArchetype(*id))?;
            let Some(index) = cast_ability_index(archetype, &ability.name, target) else {
                continue;
            };
            holders = true;
            if !world.would_accept_cast_order(*id, index, cast.target_pos, cast.target_entity) {
                continue;
            }
            match groups.binary_search_by_key(&index, |(group, _)| *group) {
                Ok(at) => groups[at].1.push(*id),
                Err(at) => groups.insert(at, (index, vec![*id])),
            }
        }
        let mut last = Err(if holders {
            refused_cast(world, player, selection, ability, cast.target_entity)
        } else {
            SubmissionError::EmptySelection
        });
        for (ability_index, entities) in groups {
            let command = PlayerCommand {
                player_id: player,
                entities,
                order: UnitOrder::CastAbility {
                    ability_index,
                    target_pos: cast.target_pos,
                    target_entity: cast.target_entity,
                },
                queue: cast.queued,
            };
            validate(world, &command)?;
            last = Ok(self.capture(world, generation, command, None)?);
        }
        last
    }

    /// Selects current owned capable actors for the existing roster-level controls.
    /// Selection allocation belongs to a new user action, not frame synchronization.
    /// # Errors
    /// Returns typed errors for unsupported controls, missing definitions or no actors.
    pub fn submit_roster_order(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        order: UnitOrder,
        queued: bool,
    ) -> Result<SubmissionSequence, SubmissionError> {
        accepts_orders(world, player)?;
        let subject = order_subject(world, player, &order)?;
        let mut recipients = Vec::new();
        for entity in world
            .entities
            .values()
            .filter(|e| e.owner == player && can_receive_order(e, &order))
        {
            let archetype = world
                .catalog
                .get(entity.unit_type_id)
                .map_err(|_| SubmissionError::MissingArchetype(entity.id))?;
            if can_execute(world, entity, archetype, &order, subject) {
                recipients.push(entity.id);
            }
        }
        self.submit(
            world,
            PlayerCommand {
                player_id: player,
                entities: recipients,
                order,
                queue: queued,
            },
        )
    }

    /// Sends `order` to the members of `selection` that can carry it out.
    ///
    /// `selection` is client state and may name units that died, changed owner or lack the
    /// capability, so those are left out here rather than rejecting the whole group. Allocation
    /// belongs to the user action, not to frame synchronization.
    /// # Errors
    /// Returns [`SubmissionError::EmptySelection`] if no member can carry out `order`, or the
    /// other typed errors of [`Self::submit`].
    pub fn submit_selection(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        selection: &[EntityId],
        order: UnitOrder,
        queued: bool,
    ) -> Result<SubmissionSequence, SubmissionError> {
        accepts_orders(world, player)?;
        let subject = order_subject(world, player, &order)?;
        let mut recipients = Vec::with_capacity(selection.len());
        for id in selection {
            let Some(entity) = world
                .entities
                .get(id)
                .filter(|entity| entity.owner == player && can_receive_order(entity, &order))
            else {
                continue;
            };
            let archetype = world
                .catalog
                .get(entity.unit_type_id)
                .map_err(|_| SubmissionError::MissingArchetype(*id))?;
            if can_execute(world, entity, archetype, &order, subject) {
                recipients.push(*id);
            }
        }
        self.submit(
            world,
            PlayerCommand {
                player_id: player,
                entities: recipients,
                order,
                queue: queued,
            },
        )
    }

    /// Sends an A-click on the unit `target` (plan `2026-11-24-attack-orders` D-5): an
    /// `AttackTarget` to the members of `selection` that can attack it ([`Entity::can_attack`],
    /// whoever owns it), and a `Follow` of kind `AcquireMove` to every other member with an A
    /// command except `target` itself; when `target` is a structure, which cannot be followed,
    /// those members get an `AttackMove` to `point`, the ground under it, instead. A command is
    /// left out when it has no recipient; all go into the same tick with disjoint recipients.
    ///
    /// A member with Scan Move follows the target and fights on the way, as 5.0.14's
    /// `AcquireMove` aimed at a unit does (plan `2026-11-26-follow-order` D-10, B-187); so does a
    /// member with Attack that cannot attack the target, by the owner's answer to Q0119 (b),
    /// which replaces Q0105's attack-move to the point for a unit target, so a mixed army stays
    /// together. An own target is attacked, by Q0104's default (B-175). Every command is checked
    /// before any is queued, so a refusal leaves the queue as it was. Returns
    /// the sequence of the last command queued. Allocation belongs to the user action.
    /// # Errors
    /// [`SubmissionError::EmptySelection`] if no member can take either order,
    /// [`SubmissionError::InvalidTarget`] if `target` is not available for combat, or the other
    /// typed errors of [`Self::submit`].
    pub fn submit_attack_on_unit(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        selection: &[EntityId],
        target: EntityId,
        point: SimVec2,
        queued: bool,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        accepts_orders(world, player)?;
        let attack = UnitOrder::attack(target);
        let walk = UnitOrder::AttackMove { target: point };
        let follow = UnitOrder::Follow {
            target,
            kind: FollowKind::AcquireMove,
        };
        let subject = order_subject(world, player, &attack)?;
        let followable = subject.is_some_and(|archetype| !archetype.is_immobile_by_default());
        let mut attackers = Vec::with_capacity(selection.len());
        let mut followers = Vec::with_capacity(selection.len());
        let mut walkers = Vec::with_capacity(selection.len());
        for id in selection {
            let Some(entity) = world
                .entities
                .get(id)
                .filter(|entity| entity.owner == player && can_receive_order(entity, &attack))
            else {
                continue;
            };
            let archetype = world
                .catalog
                .get(entity.unit_type_id)
                .map_err(|_| SubmissionError::MissingArchetype(*id))?;
            if can_execute(world, entity, archetype, &attack, subject) {
                attackers.push(*id);
            } else if followable && can_execute(world, entity, archetype, &follow, None) {
                followers.push(*id);
            } else if !followable
                && *id != target
                && can_execute(world, entity, archetype, &walk, None)
            {
                walkers.push(*id);
            }
        }
        let commands =
            [(attackers, attack), (followers, follow), (walkers, walk)].map(|(entities, order)| {
                PlayerCommand {
                    player_id: player,
                    entities,
                    order,
                    queue: queued,
                }
            });
        if commands.iter().all(|command| command.entities.is_empty()) {
            return Err(SubmissionError::EmptySelection);
        }
        for command in commands
            .iter()
            .filter(|command| !command.entities.is_empty())
        {
            validate(world, command)?;
        }
        let mut last = None;
        for command in commands {
            if !command.entities.is_empty() {
                last = Some(self.capture(world, generation, command, None)?);
            }
        }
        last.ok_or(SubmissionError::EmptySelection)
    }

    /// Sends a right click's [`SmartPlan`] (plan `2026-12-01-rallies-and-smart-command` D-3): one
    /// command per entry, each to the entry's recipients, all in the same tick, in plan order and
    /// with disjoint recipients. `queued` (Shift) applies to every entry.
    ///
    /// The shape of [`Self::submit_attack_on_unit`]: the match must still take orders, every
    /// command is validated before any is captured, so a refusal (a member that died after the
    /// plan was built, say) leaves the queue as it was, and the sequence of the last command is
    /// returned. Allocation belongs to the user action.
    /// # Errors
    /// [`SubmissionError::EmptySelection`] for a plan without entries, or the other typed errors
    /// of [`Self::submit`] for the first entry that is refused.
    pub fn submit_smart(
        &mut self,
        world: &SimWorld,
        player: PlayerId,
        plan: &SmartPlan,
        queued: bool,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        accepts_orders(world, player)?;
        if plan.orders.is_empty() {
            return Err(SubmissionError::EmptySelection);
        }
        let commands: Vec<PlayerCommand> = plan
            .orders
            .iter()
            .map(|entry| PlayerCommand {
                player_id: player,
                entities: entry.recipients.clone(),
                order: entry.order.clone(),
                queue: queued,
            })
            .collect();
        for command in &commands {
            validate(world, command)?;
        }
        let mut last = None;
        for command in commands {
            last = Some(self.capture(world, generation, command, None)?);
        }
        last.ok_or(SubmissionError::EmptySelection)
    }

    /// Prepares one exact pre-step bundle, retaining scratch allocation for later ticks.
    /// `sequences[index]` correlates each authoritative command outcome with submission.
    /// Rejections are appended to caller-owned evidence before another tick can clear it.
    /// # Errors
    /// An uncommitted session or fatal catalog invariant rejects preparation before
    /// dequeuing intent. Ordinary queued errors become rejection evidence.
    pub fn prepare_tick(
        &mut self,
        world: &SimWorld,
        bundle: &mut TickBundle,
        sequences: &mut Vec<SubmissionSequence>,
        rejected: &mut Vec<RejectedSubmission>,
    ) -> Result<(), SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        let previous_rejections = rejected.len();
        // Preserve the entire pending batch when a corrupted live definition makes
        // execution unsafe; ordinary actor/capability changes remain per-order rejections.
        for pending in &self.pending {
            if let Err(error) = validate_pending(world, pending) {
                if error.is_fatal() {
                    return Err(error);
                }
            }
        }
        bundle.tick = Tick(world.current_tick);
        bundle.state_checksum = None;
        bundle.commands.clear();
        sequences.clear();
        while let Some(mut pending) = self.pending.pop_front() {
            retain_casters(world, &mut pending.command);
            let result = if pending.generation == generation {
                validate_pending(world, &pending)
            } else {
                Err(SubmissionError::StaleGeneration)
            };
            if let Err(reason) = result {
                self.write_rejection_status(&reason);
                rejected.push(RejectedSubmission {
                    generation: pending.generation,
                    sequence: pending.sequence,
                    player: pending.command.player_id,
                    reason,
                });
            } else {
                sequences.push(pending.sequence);
                bundle.commands.push(pending.command);
            }
        }
        self.write_execution_status(bundle.commands.len(), &rejected[previous_rejections..]);
        Ok(())
    }

    /// Reports a tick's `taken` commands, with those `rejected` instead; keeps the status when
    /// none was taken.
    fn write_execution_status(&mut self, taken: usize, rejected: &[RejectedSubmission]) {
        if taken == 0 {
            return;
        }
        self.status.clear();
        super::status::write_order_count(&mut self.status, taken, "submitted");
        if let Some(last) = rejected.last() {
            let _ = write!(
                self.status,
                "; {} rejected: {}",
                rejected.len(),
                super::status::submission_reason(&last.reason)
            );
        }
    }

    /// Hands every command not yet under way to `send`, a network match, in FIFO order.
    ///
    /// They were checked when they were given. Their tick must not check them again on this side
    /// alone, so a command `send` takes is answered by the simulation. One it refuses is appended
    /// to `rejected`.
    /// # Errors
    /// [`SubmissionError::NotReady`] without a committed session, which changes nothing.
    pub(super) fn send_pending(
        &mut self,
        rejected: &mut Vec<RejectedSubmission>,
        mut send: impl FnMut(PlayerCommand) -> Result<(), SubmitError>,
    ) -> Result<(), SubmissionError> {
        let generation = self.generation.ok_or(SubmissionError::NotReady)?;
        while let Some(pending) = self.pending.get(self.sent) {
            let Err(error) = send(pending.command.clone()) else {
                self.sent += 1;
                continue;
            };
            let reason = match error {
                SubmitError::NotPlaying => SubmissionError::MatchOver,
                other => SubmissionError::Undeliverable(other),
            };
            self.write_rejection_status(&reason);
            if let Some(pending) = self.pending.remove(self.sent) {
                rejected.push(RejectedSubmission {
                    generation,
                    sequence: pending.sequence,
                    player: pending.command.player_id,
                    reason,
                });
            }
        }
        Ok(())
    }

    /// Takes the `count` commands under way the longest, whose tick has come, and puts their
    /// identities into `sequences`, in the order given.
    /// # Errors
    /// Fewer are under way: the number there are. Nothing is taken then.
    pub(super) fn take_sent(
        &mut self,
        count: usize,
        sequences: &mut Vec<SubmissionSequence>,
    ) -> Result<(), usize> {
        self.sent = self.sent.checked_sub(count).ok_or(self.sent)?;
        sequences.clear();
        sequences.extend(self.pending.drain(..count).map(|pending| pending.sequence));
        self.write_execution_status(count, &[]);
        Ok(())
    }
}

/// Whether any member of `selection` could carry out `order` right now.
///
/// The question [`BattleCommandQueue::submit_selection`] answers member by member, for input that
/// must choose what a gesture means before it submits anything.
#[must_use]
pub fn any_recipient(
    world: &SimWorld,
    player: PlayerId,
    selection: &[EntityId],
    order: &UnitOrder,
) -> bool {
    let Ok(subject) = order_subject(world, player, order) else {
        return false;
    };
    selection
        .iter()
        .any(|id| takes(world, player, *id, order, subject))
}

/// Whether `member` could carry out `order` for `player` right now: it is `player`'s, in play to
/// hear the order ([`can_receive_order`]) and able to execute it ([`can_execute`]). `subject`
/// comes from [`order_subject`] for the same order.
///
/// The one member rule of [`any_recipient`], [`BattleCommandQueue::submit_selection`] and the
/// right click's per-member plan (plan `2026-12-01-rallies-and-smart-command` D-1), so a plan
/// never names a member the queue would refuse.
pub(crate) fn takes(
    world: &SimWorld,
    player: PlayerId,
    member: EntityId,
    order: &UnitOrder,
    subject: Option<&UnitArchetype>,
) -> bool {
    world
        .entities
        .get(&member)
        .filter(|entity| entity.owner == player && can_receive_order(entity, order))
        .is_some_and(|entity| {
            world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|archetype| can_execute(world, entity, archetype, order, subject))
                // A garrison carrier takes an Attack, Stop or Stim that it passes to a passenger
                // able to carry it out, the simulation's own rule (plan
                // `2026-12-09-bunker-garrison` D-6, D-12).
                || world.cargo_takes_order(player, member, order)
        })
}

/// Whether any member of `selection` could take an attack on some unit: a completed unit of
/// `player` whose settled stance has Attack ([`Entity::settled_attack_command`]). Unlike
/// [`any_recipient`] it names no target, for the A mode, whose click may yet aim at a unit
/// (plans `2026-11-23-stance-checked-orders` D-6 and `2026-11-24-attack-orders` D-4).
#[must_use]
pub fn any_attacker(world: &SimWorld, player: PlayerId, selection: &[EntityId]) -> bool {
    let order = UnitOrder::attack(EntityId(0));
    selection.iter().any(|id| {
        world
            .entities
            .get(id)
            .filter(|entity| entity.owner == player && can_receive_order(entity, &order))
            .is_some_and(|entity| {
                world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|archetype| {
                        entity.settled_attack_command(archetype) == AttackCommand::Attack
                    })
                    // A garrison carrier whose cargo can attack (plan
                    // `2026-12-09-bunker-garrison` D-12).
                    || world.cargo_is_armed(player, entity.id)
            })
    })
}

/// Why no holder of the unit ability `ability` in `selection` takes it at `target`: none has the
/// energy; the player cannot pay for the structure it lays; the ability's filter admits own, finished or producing units alone and the target is
/// not one, or a healer mends living units or machines alone; an own unit a healer would mend if it missed anything is already at full health or
/// shields, or has no shields; the casters are buildings without power or out of reach.
/// Anything else is refused without a reason.
fn refused_cast(
    world: &SimWorld,
    player: PlayerId,
    selection: &[EntityId],
    ability: &AbilitySpec,
    target: Option<EntityId>,
) -> SubmissionError {
    let poor = |entity: &Entity| {
        entity.owner != player
            || entity.energy < ability.energy_cost
            || !world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|holder| holder.abilities.iter().any(|a| a.name == ability.name))
    };
    if selection
        .iter()
        .filter_map(|id| world.entities.get(id))
        .all(poor)
    {
        return SubmissionError::CastEnergy;
    }
    if let Some(reason) = refused_payment(world, player, ability) {
        return reason;
    }
    if let Some(reason) = refused_by_filter(world, player, ability, target) {
        return reason;
    }
    let whole = ability.effect.healer().is_some_and(|healer| {
        healer.vital == HealedVital::Life
            && target
                .and_then(|id| world.entities.get(&id))
                .filter(|unit| unit.owner == player && unit.is_alive() && unit.is_completed)
                .is_some_and(|unit| unit.hp >= unit.max_hp)
    });
    if whole {
        return SubmissionError::AlreadyWhole;
    }
    refused_shields(world, ability, target)
        .or_else(|| refused_building_caster(world, player, selection, ability, target))
        .unwrap_or(SubmissionError::CastRefused)
}

/// What `player` lacks of the price of the structure `ability` lays, minerals first as the
/// simulation asks them.
fn refused_payment(
    world: &SimWorld,
    player: PlayerId,
    ability: &AbilitySpec,
) -> Option<SubmissionError> {
    let AbilityEffectSpec::PlaceStructure(spec) = &ability.effect else {
        return None;
    };
    let structure = world.catalog.get_by_slug(&spec.structure)?;
    let bank = world.player_resources.get(player)?;
    if bank.minerals < structure.mineral_cost {
        return Some(SubmissionError::CastMinerals {
            required: structure.mineral_cost,
            available: bank.minerals,
        });
    }
    (bank.gas < structure.gas_cost).then_some(SubmissionError::CastGas {
        required: structure.gas_cost,
        available: bank.gas,
    })
}

/// Why a healer of shields, `ability`, restores nothing on the own unit `target`: it has no
/// shields or they are full.
fn refused_shields(
    world: &SimWorld,
    ability: &AbilitySpec,
    target: Option<EntityId>,
) -> Option<SubmissionError> {
    let healer = ability.effect.healer()?;
    if healer.vital != HealedVital::Shields {
        return None;
    }
    let unit = world.entities.get(&target?)?;
    let max = world.catalog.get(unit.unit_type_id).ok()?.max_shields;
    if max <= SimScalar::ZERO {
        Some(SubmissionError::NoShields)
    } else {
        (unit.shields >= max).then_some(SubmissionError::ShieldsFull)
    }
}

/// Why no holder of `ability` in `selection` casts it at the unit `target` when all of them are
/// buildings: none has power, or none reaches it (edge to edge, world units).
fn refused_building_caster(
    world: &SimWorld,
    player: PlayerId,
    selection: &[EntityId],
    ability: &AbilitySpec,
    target: Option<EntityId>,
) -> Option<SubmissionError> {
    let unit = world.entities.get(&target?)?;
    let radius = world.catalog.get(unit.unit_type_id).ok()?.collision_radius;
    let (mut casters, mut powered) = (0_usize, 0_usize);
    for id in selection {
        let Some(caster) = world.entities.get(id).filter(|e| e.owner == player) else {
            continue;
        };
        let Ok(archetype) = world.catalog.get(caster.unit_type_id) else {
            continue;
        };
        if !archetype.abilities.iter().any(|a| a.name == ability.name) {
            continue;
        }
        if !archetype.is_immobile_by_default() {
            return None;
        }
        casters += 1;
        if world.is_unpowered(*id) {
            continue;
        }
        powered += 1;
        let reach = ability
            .cast_range
            .saturating_add(archetype.collision_radius)
            .saturating_add(radius);
        if caster.position.distance(unit.position) <= reach {
            return None;
        }
    }
    if casters == 0 {
        None
    } else if powered == 0 {
        Some(SubmissionError::CastUnpowered)
    } else {
        Some(SubmissionError::CastTooFar)
    }
}

/// The clause of `ability`'s target filter that refuses `target` and can be told to the player:
/// whose it is, whether it is finished, whether it produces, whether it is of the kind a healer
/// mends. Another player's unit tells no more
/// than its owner.
fn refused_by_filter(
    world: &SimWorld,
    player: PlayerId,
    ability: &AbilitySpec,
    target: Option<EntityId>,
) -> Option<SubmissionError> {
    let filter = ability.target_filter.as_ref()?;
    let unit = world.entities.get(&target?)?;
    let own_only = matches!(
        filter.alliance,
        FilterAlliance::Friendly | FilterAlliance::FriendlyButSelf
    );
    if unit.owner != player {
        return own_only.then_some(SubmissionError::CastNotOwn);
    }
    let archetype = world.catalog.get(unit.unit_type_id).ok()?;
    let missing = filter
        .with_attributes
        .iter()
        .find(|attribute| !archetype.attributes.contains(attribute.flag()));
    if let (Some(attribute), Some(_)) = (missing, ability.effect.healer()) {
        return Some(match attribute {
            Attribute::Biological => SubmissionError::NotLiving,
            Attribute::Mechanical => SubmissionError::NotMachine,
            _ => SubmissionError::CastRefused,
        });
    }
    if filter.produces && !archetype.produces() {
        Some(SubmissionError::CastOnIdleKind)
    } else if filter.completed_only && !unit.is_completed {
        Some(SubmissionError::CastUnfinished)
    } else {
        None
    }
}

/// Refuses every order once the match has ended or `player` has been defeated.
///
/// This is the simulation's own rule, checked here so a closed match answers at submission
/// instead of queueing commands the world will only refuse.
fn accepts_orders(world: &SimWorld, player: PlayerId) -> Result<(), SubmissionError> {
    if world.match_state.result.is_over() {
        return Err(SubmissionError::MatchOver);
    }
    if world.match_state.is_defeated(player) {
        return Err(SubmissionError::PlayerDefeated(player));
    }
    Ok(())
}

/// Whether `archetype` carries any weapon in its default stance: `UnitArchetype::stance_armed`
/// for no mode, which admission and the card read through the settled stance
/// (`Entity::settled_armed`, plan `2026-11-23-stance-checked-orders` D-3).
#[must_use]
pub const fn is_armed(archetype: &UnitArchetype) -> bool {
    archetype.weapon.is_some()
        || archetype.ground_weapon.is_some()
        || archetype.air_weapon.is_some()
}

/// Whether `entity`, of `archetype`, can overclock now. The one rule admission and the
/// inspector share.
///
/// The archetype must declare an overclock that speeds its attacks, the unit must have more life
/// than it costs ([`Entity::can_pay_overclock`], the simulation's own rule), and its owner must have unlocked the ability, which is the simulation's
/// own test in [`SimWorld::is_ability_unlocked`]. A unit failing any of these would receive the
/// order and silently do nothing.
#[must_use]
pub fn can_overclock(world: &SimWorld, entity: &Entity, archetype: &UnitArchetype) -> bool {
    archetype.overclock.is_some_and(|spec| {
        entity.can_pay_overclock(&spec) && spec.attack_rate_multiplier > SimScalar::ZERO
    }) && world.is_ability_unlocked(archetype, entity.owner, OVERCLOCK_ABILITY_SLUG)
}

/// Whether `entity`, of `archetype`, may board `carrier` (the mobility test aside): a ground
/// unit other than the carrier whose spec, if it has one, admits the unit's type, faction and
/// attributes (`TransportSpec::admits`, plan `2026-12-09-bunker-garrison` D-10, D-12).
fn may_board(
    world: &SimWorld,
    entity: &Entity,
    archetype: &UnitArchetype,
    carrier: EntityId,
) -> bool {
    entity.id != carrier
        && MovementLayer::from_mover(entity.locomotion(archetype).mover_type)
            == MovementLayer::Ground
        && world
            .entities
            .get(&carrier)
            .and_then(|carrier| world.catalog.get(carrier.unit_type_id).ok())
            .and_then(|carrier| carrier.capabilities.transport.as_ref())
            .is_none_or(|spec| {
                spec.admits(
                    archetype.unit_type_id,
                    archetype.faction,
                    archetype.attributes,
                )
            })
}

/// Whether `entity`, of `archetype`, walks in the stance it is in or is switching to (its
/// settled stance, `Entity::settled_mode`).
///
/// A unit leaving an anchoring mode counts as mobile: the simulation keeps a move given during
/// the channel and walks when it ends (plan `2026-11-09-client-mode-commands` D-7). A settled
/// stance that rule M anchors (plan `2026-12-08-zerg-burrow` D-5,
/// [`SimWorld::stance_cannot_move`]: it may move, yet its owner's research leaves it a speed of
/// zero) does not walk, and one with a locomotion of its own that rule M leaves free does: its
/// researched speed is positive, whatever its authored speed (the burrowed Roach analogue under
/// Tunneling Claws). Any other stance walks when the archetype's default locomotion has a
/// positive speed.
fn mobile_when_settled(world: &SimWorld, entity: &Entity, archetype: &UnitArchetype) -> bool {
    if entity.immobile_after_channel(archetype) || world.stance_cannot_move(entity, archetype) {
        return false;
    }
    entity
        .settled_mode(archetype)
        .is_some_and(|mode| mode.locomotion.is_some())
        || archetype.default_locomotion.max_speed > SimScalar::ZERO
}

/// Whether `entity` has what `order` asks for. `subject` comes from [`order_subject`].
fn capable(
    world: &SimWorld,
    entity: &Entity,
    archetype: &UnitArchetype,
    order: &UnitOrder,
    subject: Option<&UnitArchetype>,
) -> bool {
    let mobile = mobile_when_settled(world, entity, archetype);
    // The A command of the stance the unit is in or is switching to, as Stop, Hold and the mode
    // entries ask (plans `2026-11-23-stance-checked-orders` D-4 and `2026-11-24-attack-orders`
    // D-4).
    let attack = entity.settled_attack_command(archetype);
    match order {
        // Stop and Hold Position follow the settled stance's data (plan
        // `2026-11-23-anchored-commands` D-3): a unit has Stop when its StarCraft II unit type
        // carries `stop`, and Hold Position when it carries `move`, whose `HoldPos` command it is
        // (`core` AbilData:552-554, :1362, :1371). The sieged tank has Stop only (`liberty`
        // UnitData:5172-5174); the card reads the same rule. A stance rule M anchors takes no
        // Stop (5.0.14 gates the burrowed Roach's on Tunneling Claws; plan
        // `2026-12-08-zerg-burrow` D-5, the simulation's `takes_order`).
        UnitOrder::Stop => {
            entity.settled_stance_orders(archetype).stop
                && !world.stance_cannot_move(entity, archetype)
        }
        UnitOrder::HoldPosition => entity.settled_stance_orders(archetype).hold_position,
        // Walking orders address movable actors only.
        UnitOrder::Move { .. } | UnitOrder::Idle => mobile,
        // An attack on a point goes to every mobile member whose settled stance has an A command:
        // Attack, or the `move` ability's Scan Move that 5.0.14 puts in every unarmed mobile
        // unit's Attack slot (`liberty` UnitData:5485-5486; `ToSelection`, `core`
        // AbilData:555-557). An anchored unit's attack on a point is refused (Q0098). An attack
        // on a unit needs Attack (the sieged tank, the Lurker analogue unburrowed or burrowed,
        // the armed structures; `liberty` UnitData:5172-5174, :793-796, :11083-11084, `voidmulti`
        // UnitData:974); `can_execute` adds the target check (plan `2026-11-24-attack-orders`
        // D-4).
        UnitOrder::AttackMove { .. } => mobile && attack != AttackCommand::None,
        UnitOrder::AttackTarget { .. } => attack == AttackCommand::Attack,
        // A follow goes to every mobile member other than the unit followed, and a Scan Move on a
        // unit (`AcquireMove`) to those whose settled stance has an A command: the simulation's
        // admission (plan `2026-11-26-follow-order` D-2, D-10).
        UnitOrder::Follow { target, kind } => {
            mobile
                && entity.id != *target
                && (*kind == FollowKind::Move || attack != AttackCommand::None)
        }
        UnitOrder::UseStim => can_overclock(world, entity, archetype),
        // Production and research authorize the entire group/product transaction in sim_core.
        // Client admission does not fabricate a receipt or preempt its typed outcome.
        UnitOrder::Produce { .. } | UnitOrder::Research { .. } => true,
        UnitOrder::Harvest { .. } => archetype.capabilities.harvester.is_some(),
        UnitOrder::ReturnCargo => entity.cargo.is_some(),
        UnitOrder::Build { .. } | UnitOrder::Construct { .. } => {
            subject.is_some_and(|structure| archetype.can_raise(structure))
        }
        UnitOrder::CancelConstruction => entity.construction.is_some(),
        UnitOrder::CancelProduction { .. } => !entity.production_queue.is_empty(),
        // A boarding needs a carrier whose spec admits the unit's type, faction and attributes
        // (`TransportSpec::admits`, plan `2026-12-09-bunker-garrison` D-10, D-12), so a unit the
        // carrier refuses takes the right click's next row instead.
        UnitOrder::Load { carrier } => mobile && may_board(world, entity, archetype, *carrier),
        // Both unload orders go to every selected carrier (plan
        // `2026-12-07-transport-unload-cadence` D-8); whether it holds passengers is the
        // simulation's typed answer.
        UnitOrder::UnloadAll | UnitOrder::UnloadAt { .. } => {
            archetype.capabilities.transport.is_some()
        }
        // Load All goes to every selected carrier with a Load All radius (plan
        // `2026-12-07-transport-unload-cadence` Amendment 1, D-A6).
        UnitOrder::LoadAll => archetype
            .capabilities
            .transport
            .as_ref()
            .is_some_and(|spec| spec.load_all_radius.is_some()),
        // A transport's pickup of a unit (5.0.14 `CAbilTransport` `AllowSmartCmd 1`; plan
        // `2026-12-03-movement-work-on-solver` WP-T1): a carrier other than the unit; whether
        // the unit boards and fits is the simulation's typed answer. A structure carrier takes
        // it too, and the unit walks in (plan `2026-12-09-bunker-garrison` D-7, B-335; the
        // Bunker card's Load). A carrier without a smart load (`AllowSmartCmd 0`) takes no
        // pickup (Amendment 1, D-A5).
        UnitOrder::LoadUnit { passenger } => {
            entity.id != *passenger
                && archetype
                    .capabilities
                    .transport
                    .as_ref()
                    .is_some_and(|spec| spec.smart_load)
        }
        // The hangar commands go to every selected hangar unit (plan
        // `2026-12-01-death-spawns-and-hangar-commands` D-6); whether its hangar has room, a
        // build to cancel or a switch is the simulation's typed answer.
        UnitOrder::HangarBuild
        | UnitOrder::HangarCancelLast
        | UnitOrder::SetHangarAutoBuild { .. } => archetype.capabilities.hangar.is_some(),
        // The creep generation switch goes to every selected unit that has one (plan
        // `2026-12-02-creep` WP6); whether it may be turned on is the simulation's typed answer.
        UnitOrder::SetCreepGeneration { .. } => archetype.capabilities.creep_generation.is_some(),
        // A morph goes to every selected unit or structure with a morph into the target, of
        // which the simulation morphs one (plan `2026-12-02-morphs-larva-warpin-power` D-5,
        // Amendment 1); a cancel to every one that can morph. Whether one is free, and whether a
        // cancel finds a morph, is the simulation's typed answer.
        UnitOrder::Morph { into } => world.catalog.morph_spec(archetype, *into).is_some(),
        UnitOrder::CancelMorph => entity.is_morphing() || !archetype.capabilities.morphs.is_empty(),
        // A warp-in goes to every selected gate that warps the product in, of which the
        // simulation uses one (plan `2026-12-02-morphs-larva-warpin-power` D-13); which gate is
        // ready, and whether the point takes the unit, is the simulation's typed answer.
        UnitOrder::WarpIn { product, .. } => archetype
            .capabilities
            .warp_train
            .as_ref()
            .is_some_and(|spec| spec.product(*product).is_some()),
        // The autocast switch goes to every selected unit that declares the autocast (plan
        // `2026-12-07-autocast-toggle` D-6); the simulation switches the completed ones.
        UnitOrder::SetAutocast { ability, .. } => {
            world.catalog.autocast_index(archetype, *ability).is_some()
        }
        // The Cancel of a spell channel goes to every selected unit that channels (plan
        // `2026-12-08-control-spells` D-3); whether its channel is cancelable is the
        // simulation's typed answer.
        UnitOrder::CancelChannel => entity.channel.is_some(),
        // A merge goes to every selected unit that merges (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-5); the pairing is the simulation's.
        UnitOrder::Merge { .. } => archetype.capabilities.merge.is_some(),
        // The simulation's rule (`SimWorld::rally_ability_of`): a structure, finished or under
        // construction, that trains units (plan `2026-11-23-production-queue` D-3) or authors a
        // rally (plan `2026-12-09-nydus-network` D-5) has one. A named slot needs that slot (plan `2026-11-25-rallies` D-8): its authored slots, or
        // the default ability's one slot when it authors none.
        UnitOrder::SetRally { slot, .. } => {
            (!archetype.trains_units.is_empty() || archetype.rally.is_some())
                && slot.is_none_or(|slot| {
                    usize::from(slot)
                        < archetype
                            .rally
                            .as_ref()
                            .map_or(1, |rally| rally.slots.len())
                })
        }
        // A mode switch is sent and checked again at its tick only by `submit_mode_switch` (plan
        // `2026-11-09-client-mode-commands` D-4; plan
        // `2026-12-08-liberator-defender-viking-landing` D-1). A surrender is the player's, not a
        // unit's.
        UnitOrder::SwitchMode { .. } | UnitOrder::Surrender => false,
        // Only a targeted effect-tree cast (plan `2026-11-10-spellcaster-mechanics` D-10). A
        // mode toggle is never cast; other abilities have no command yet (B-69).
        UnitOrder::CastAbility {
            ability_index,
            target_pos,
            target_entity,
        } => {
            archetype
                .abilities
                .get(usize::from(*ability_index))
                .and_then(cast_of_ability)
                .is_some()
                && world.would_accept_cast_order(
                    entity.id,
                    *ability_index,
                    *target_pos,
                    *target_entity,
                )
        }
    }
}

/// Whether `entity` is in play to hear `order`. Only cancelling and setting a rally reach an
/// unfinished foundation, and no order reaches a hidden unit: one carried in a transport, inside a structure while it
/// gathers (plan `2026-11-24-hidden-harvesters` D-10, Q0108's default (a)) or inside the
/// foundation it became (plan `2026-12-10-faction-construction` D-11).
fn can_receive_order(entity: &Entity, order: &UnitOrder) -> bool {
    entity.is_alive()
        && !entity.is_hidden()
        && (entity.is_completed
            || matches!(
                order,
                UnitOrder::CancelConstruction | UnitOrder::SetRally { .. }
            ))
}

/// Whether `entity` can carry out `order`. `subject` comes from [`order_subject`].
fn can_execute(
    world: &SimWorld,
    entity: &Entity,
    archetype: &UnitArchetype,
    order: &UnitOrder,
    subject: Option<&UnitArchetype>,
) -> bool {
    // An attack on a unit follows the simulation's own rule, `Entity::can_attack`: the settled
    // stance's weapon reaches the target, which is another unit, whoever owns it (plan
    // `2026-11-24-attack-orders` D-2, B-175).
    let reaches_target = match *order {
        UnitOrder::AttackTarget { target, .. } => subject.is_some_and(|target_archetype| {
            world
                .entities
                .get(&target)
                .is_some_and(|target| entity.can_attack(archetype, target, target_archetype))
        }),
        _ => true,
    };
    // A unit that takes only morph orders hears nothing else (B-298): the simulation's rule
    // (`ArchetypeCapabilities::morph_orders_only`), checked here so the order is refused at
    // submission and the selection's other members still take it.
    let heard = !archetype.capabilities.morph_orders_only
        || matches!(order, UnitOrder::Morph { .. } | UnitOrder::CancelMorph);
    heard && reaches_target && capable(world, entity, archetype, order, subject)
}

/// The archetype an order is aimed at: an attack's target, or the structure of `Build` or
/// `Construct`. Every other order has no subject.
/// # Errors
/// [`SubmissionError::InvalidTarget`] when the aimed-at entity is gone, not available for combat
/// or (for `Construct`) not a live foundation of `player`'s; [`SubmissionError::InvalidStructure`]
/// or [`SubmissionError::MissingArchetype`] when its archetype is not in the catalog.
pub(crate) fn order_subject<'w>(
    world: &'w SimWorld,
    player: PlayerId,
    order: &UnitOrder,
) -> Result<Option<&'w UnitArchetype>, SubmissionError> {
    let (aimed_at, entity) = match *order {
        // Any unit available for combat, one's own included: 5.0.14's attack command has no
        // alliance filter (`core` AbilData:117-119; plan `2026-11-24-attack-orders` D-4, B-175).
        // The right click never builds an attack on an own unit (`friendly_rows`).
        UnitOrder::AttackTarget { target, .. } => (
            target,
            world
                .entities
                .get(&target)
                .filter(|_| world.is_entity_available_for_combat(player, target)),
        ),
        UnitOrder::Construct { foundation } => (
            foundation,
            world
                .entities
                .get(&foundation)
                .filter(|entity| entity.owner == player && entity.is_alive()),
        ),
        UnitOrder::Build { structure_type, .. } => {
            return world
                .catalog
                .get(structure_type)
                .map(Some)
                .map_err(|_| SubmissionError::InvalidStructure(structure_type));
        }
        UnitOrder::Idle
        | UnitOrder::Move { .. }
        | UnitOrder::AttackMove { .. }
        | UnitOrder::HoldPosition
        | UnitOrder::Stop
        | UnitOrder::UseStim
        | UnitOrder::Produce { .. }
        | UnitOrder::Harvest { .. }
        | UnitOrder::ReturnCargo
        | UnitOrder::CastAbility { .. }
        | UnitOrder::SwitchMode { .. }
        | UnitOrder::CancelConstruction
        | UnitOrder::Research { .. }
        | UnitOrder::CancelProduction { .. }
        | UnitOrder::Load { .. }
        | UnitOrder::UnloadAll
        | UnitOrder::UnloadAt { .. }
        | UnitOrder::LoadAll
        | UnitOrder::SetRally { .. }
        | UnitOrder::Follow { .. }
        | UnitOrder::HangarBuild
        | UnitOrder::HangarCancelLast
        | UnitOrder::SetHangarAutoBuild { .. }
        | UnitOrder::SetCreepGeneration { .. }
        | UnitOrder::Morph { .. }
        | UnitOrder::CancelMorph
        | UnitOrder::WarpIn { .. }
        | UnitOrder::SetAutocast { .. }
        | UnitOrder::CancelChannel
        | UnitOrder::Merge { .. }
        | UnitOrder::Surrender
        | UnitOrder::LoadUnit { .. } => return Ok(None),
    };
    let entity = entity.ok_or(SubmissionError::InvalidTarget(aimed_at))?;
    world
        .catalog
        .get(entity.unit_type_id)
        .map(Some)
        .map_err(|_| SubmissionError::MissingArchetype(aimed_at))
}

/// The mode `ability` of `archetype` toggles, if it is a mode ability a player commands: a
/// `ToggleMode` ability whose `SwitchMode` effect names one of the archetype's own modes and
/// that the unit does not cast by itself (an automatic ability has no command; plan
/// `2026-12-02-creep` D-10). The one rule the command card and admission share; it reads
/// mechanics, never a name.
#[must_use]
pub fn mode_of_ability<'a>(archetype: &UnitArchetype, ability: &'a AbilitySpec) -> Option<&'a str> {
    match (&ability.target_kind, &ability.effect) {
        (AbilityTargetKind::ToggleMode, AbilityEffectSpec::SwitchMode { mode_name })
            if archetype.get_mode(mode_name).is_some() && !ability.usage.automatic =>
        {
            Some(mode_name.as_str())
        }
        _ => None,
    }
}

/// Index of `archetype`'s first mode ability for `mode_name`, if it has one.
#[must_use]
pub fn mode_ability_index(archetype: &UnitArchetype, mode_name: &str) -> Option<u8> {
    archetype
        .abilities
        .iter()
        .position(|ability| mode_of_ability(archetype, ability) == Some(mode_name))
        .and_then(|index| u8::try_from(index).ok())
}

/// What `ability` aims at, if it is a cast the card offers: a `TargetPosition` or `TargetEntity`
/// ability whose effect is `AbilityEffectSpec::Effect`, a `TargetPosition` ability that lays a
/// structure (`AbilityEffectSpec::PlaceStructure`, plan `2026-12-02-creep` D-10) or teleports
/// (`AbilityEffectSpec::BlinkTeleport`), or an `InstantSelf` effect tree, which aims at nothing
/// ([`CastTarget::Instant`]; plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5), as
/// does an `InstantSelf` detonation or salvage (plan `2026-12-12-sc2-mechanic-gaps` D-11,
/// evidence V-8: the Baneling's Explode, the Bunker's and Sensor Tower's Salvage). The one rule
/// the command card, the command modes and admission share; it reads mechanics, never a name.
#[must_use]
pub const fn cast_of_ability(ability: &AbilitySpec) -> Option<CastTarget> {
    match (&ability.target_kind, &ability.effect) {
        (
            AbilityTargetKind::TargetPosition,
            AbilityEffectSpec::Effect(_) | AbilityEffectSpec::PlaceStructure(_),
        ) => Some(CastTarget::Point),
        // A healer is cast on a unit too (plan `2026-12-16-heal-and-repair` D-10).
        (
            AbilityTargetKind::TargetEntity,
            AbilityEffectSpec::Effect(_) | AbilityEffectSpec::Healer(_),
        ) => Some(CastTarget::Unit),
        (
            AbilityTargetKind::InstantSelf,
            AbilityEffectSpec::Effect(_)
            | AbilityEffectSpec::Detonate
            | AbilityEffectSpec::Salvage(_),
        ) => Some(CastTarget::Instant),
        (AbilityTargetKind::TargetPosition, AbilityEffectSpec::BlinkTeleport { .. }) => {
            Some(CastTarget::Point)
        }
        _ => None,
    }
}

/// Index of `archetype`'s first targeted effect-tree ability called `name` that aims at
/// `target`, if it has one.
#[must_use]
pub fn cast_ability_index(archetype: &UnitArchetype, name: &str, target: CastTarget) -> Option<u8> {
    archetype
        .abilities
        .iter()
        .position(|ability| ability.name == name && cast_of_ability(ability) == Some(target))
        .and_then(|index| u8::try_from(index).ok())
}

/// The refusal of the unit cast `key` where the viewer sees nothing to cast on: it names what the
/// ability's filter admits.
#[must_use]
pub fn no_target_for(world: &SimWorld, key: CastKey) -> SubmissionError {
    let filter = key
        .ability(world)
        .and_then(|(ability, _)| ability.target_filter.as_ref());
    if filter.is_some_and(|filter| filter.structures == StructureRule::Only) {
        SubmissionError::NoCastStructure
    } else {
        SubmissionError::NoCastTarget
    }
}

/// Whether a member of `selection` owned by `player` is in play and holds the cast `key` names.
///
/// Whether it could cast now is not asked: that needs the target, which the click gives. The
/// question [`CommandMode::reconcile`](crate::battle_input::command_mode::CommandMode::reconcile)
/// asks on every frame, without allocating.
#[must_use]
pub fn any_caster(
    world: &SimWorld,
    player: PlayerId,
    selection: &[EntityId],
    key: CastKey,
) -> bool {
    let Some((ability, target)) = key.ability(world) else {
        return false;
    };
    selection.iter().any(|id| {
        world
            .entities
            .get(id)
            .filter(|entity| entity.owner == player && can_receive_order(entity, &UnitOrder::Idle))
            .and_then(|entity| world.catalog.get(entity.unit_type_id).ok())
            .is_some_and(|archetype| cast_ability_index(archetype, &ability.name, target).is_some())
    })
}

/// Whether a member of `selection` owned by `owner` would enter the zoned mode `key` names on a
/// point (its own position stands in for the point: any point on the map is taken, and the unit
/// walks into reach), as [`BattleCommandQueue::submit_mode_switch`] would send it (plan
/// `2026-12-08-liberator-defender-viking-landing` C-2).
#[must_use]
pub fn any_zoner(world: &SimWorld, owner: PlayerId, selection: &[EntityId], key: ZoneKey) -> bool {
    let Some((mode_name, _)) = key.mode(world) else {
        return false;
    };
    selection.iter().any(|id| {
        world
            .entities
            .get(id)
            .filter(|entity| entity.owner == owner && can_receive_order(entity, &UnitOrder::Idle))
            .and_then(|entity| {
                let archetype = world.catalog.get(entity.unit_type_id).ok()?;
                let index = mode_ability_index(archetype, mode_name)?;
                Some(can_switch(
                    world,
                    entity,
                    index,
                    (ModeDirection::Enter, Some(entity.position)),
                    false,
                ))
            })
            .unwrap_or(false)
    })
}

/// Leaves out of a pending targeted cast the recipients that would no longer take it.
///
/// An earlier cast of the group may have spent a member's energy or started its cooldown
/// between submission and this tick; the others still cast. The command fails at
/// [`validate`] only when none is left. A mode switch, and every other order, is untouched.
fn retain_casters(world: &SimWorld, command: &mut PlayerCommand) {
    let UnitOrder::CastAbility {
        ability_index,
        target_pos,
        target_entity,
    } = command.order
    else {
        return;
    };
    command
        .entities
        .retain(|id| world.would_accept_cast_order(*id, ability_index, target_pos, target_entity));
}

/// Leaves out of both players' commands the recipients that can no longer take them, because they
/// died, changed owner, went aboard or cast something else while the order travelled (plan
/// `2026-12-22-lockstep-multiplayer` D-7).
///
/// Both machines call this on their equal worlds before the tick, so nothing here may depend on
/// who the local player is. A command left without recipients stays, and the simulation refuses
/// it.
pub(super) fn retain_present_recipients(world: &SimWorld, turn: &mut Turn) {
    turn.retain_recipients(|player, id| {
        world
            .entities
            .get(&id)
            .is_some_and(|unit| unit.owner == player && unit.is_alive() && !unit.is_hidden())
    });
    for command in &mut turn.bundle.commands {
        retain_casters(world, command);
    }
}

/// Whether `entity` would take a switch of the mode of its ability at `ability_index` in
/// `direction`, given with `queued` (Shift): the simulation's own order admission
/// ([`SimWorld::switch_order_admission`], plan `2026-12-08-liberator-defender-viking-landing`
/// D-1), so the card cannot drift from the tick.
fn can_switch(
    world: &SimWorld,
    entity: &Entity,
    ability_index: u8,
    (direction, target): (ModeDirection, Option<SimVec2>),
    queued: bool,
) -> bool {
    world.switch_order_admission(entity.id, ability_index, direction, target, queued) == Ok(true)
}

/// Revalidates a pending command against the world of the tick that will execute it.
fn validate_pending(world: &SimWorld, pending: &PendingCommand) -> Result<(), SubmissionError> {
    match pending.mode {
        Some(PendingMode { direction }) => validate_mode_switch(world, &pending.command, direction),
        None => validate(world, &pending.command),
    }
}

/// Repeats the member test of [`BattleCommandQueue::submit_mode_switch`] for every listed
/// entity, the mode recovered from the recipient's ability at the command's index. Fails the
/// whole command on the first that no longer qualifies, as [`validate`] does, so a unit whose
/// earlier switch completed meanwhile is not toggled back.
fn validate_mode_switch(
    world: &SimWorld,
    command: &PlayerCommand,
    direction: ModeDirection,
) -> Result<(), SubmissionError> {
    accepts_orders(world, command.player_id)?;
    let UnitOrder::SwitchMode {
        ability_index,
        target,
        ..
    } = command.order
    else {
        return Err(SubmissionError::UnsupportedOrder);
    };
    if command.player_id.slot().is_none() {
        return Err(SubmissionError::InvalidPlayer(command.player_id));
    }
    if command.entities.is_empty() {
        return Err(SubmissionError::EmptySelection);
    }
    for id in &command.entities {
        let entity = world
            .entities
            .get(id)
            .ok_or(SubmissionError::MissingRecipient(*id))?;
        if entity.owner != command.player_id {
            return Err(SubmissionError::ForeignRecipient(*id));
        }
        if !can_receive_order(entity, &command.order) {
            return Err(SubmissionError::UnavailableRecipient(*id));
        }
        let archetype = world
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| SubmissionError::MissingArchetype(*id))?;
        let qualifies = archetype
            .abilities
            .get(usize::from(ability_index))
            .and_then(|ability| mode_of_ability(archetype, ability))
            .is_some_and(|mode_name| {
                mode_ability_index(archetype, mode_name) == Some(ability_index)
                    && can_switch(
                        world,
                        entity,
                        ability_index,
                        (direction, target),
                        command.queue,
                    )
            });
        if !qualifies {
            return Err(SubmissionError::Capability(*id));
        }
    }
    Ok(())
}

fn validate(world: &SimWorld, command: &PlayerCommand) -> Result<(), SubmissionError> {
    accepts_orders(world, command.player_id)?;
    if command.player_id.slot().is_none() {
        return Err(SubmissionError::InvalidPlayer(command.player_id));
    }
    if command.entities.is_empty() {
        // A surrender is the player's own and names no unit; every other order needs one.
        return match command.order {
            UnitOrder::Surrender => Ok(()),
            _ => Err(SubmissionError::EmptySelection),
        };
    }
    let subject = order_subject(world, command.player_id, &command.order)?;
    for id in &command.entities {
        let entity = world
            .entities
            .get(id)
            .ok_or(SubmissionError::MissingRecipient(*id))?;
        if entity.owner != command.player_id {
            return Err(SubmissionError::ForeignRecipient(*id));
        }
        if !can_receive_order(entity, &command.order) {
            return Err(SubmissionError::UnavailableRecipient(*id));
        }
        let archetype = world
            .catalog
            .get(entity.unit_type_id)
            .map_err(|_| SubmissionError::MissingArchetype(*id))?;
        if !can_execute(world, entity, archetype, &command.order, subject) {
            return Err(SubmissionError::Capability(*id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
