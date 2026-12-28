//! Atomic capability-driven training, research, construction and supply accounting.
//!
//! Authored catalogs authorize products. Commands pay minerals and gas at admission. Only the
//! job in production holds supply (plan `2026-11-23-production-queue` D-1, D-2; 5.0.14
//! `WaitForFood`): a job admitted to an empty queue starts at once and takes its supply with its
//! price, refused if the supply is not there; a job admitted behind others holds none and takes
//! it when it reaches the front, waiting there, its countdown not started, while it does not fit.
//! A module beside a structure adds lines to its queue ([`lines`]): the jobs after the front one
//! that have a line start and count down with it.
//! Completion transfers the running job's supply into a registered entity, or into a researched
//! upgrade. Cancelling a queued job returns exactly what it holds.
//! Logical failures occur before authoritative writes. Scratch/output buffers are
//! derived, reusable and excluded from checksums; clients must consume outcomes.

pub mod construction;
mod consumed;
mod exits;
mod larva;
mod lifecycle;
mod lines;
mod morph;
mod placed;
mod rally;
mod rally_slots;
mod research;
mod site_clear;
mod warp;

use crate::upgrades::UpgradeId;
use crate::{Entity, PlayerResources, SimWorld, SpatialHashGrid, UnitArchetype, SPATIAL_CELL_SIZE};
use sim_types::Supply;
use sim_types::{
    EntityId, OptionLock, PerPlayer, PlayerId, PlayerSlot, ShapeKind, SimScalar, SimVec2, Tick,
    UnitTypeId,
};
use thiserror::Error;

pub use morph::{MorphAdmissionError, MorphProgress};
pub(crate) use warp::{step_warp, WarpStep};
pub use warp::{WarpCharge, WarpInAdmissionError, WarpProgress};

/// Standard effective supply limit; provider totals retain values above this cap.
pub const STANDARD_SUPPLY_CAP: Supply = Supply::whole(200);

/// What a queued job delivers when its countdown ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionItem {
    /// A mobile unit of this archetype, emerging at a free exit.
    Unit(UnitTypeId),
    /// This catalog upgrade, applied to the owner.
    Research(UpgradeId),
    /// The producing structure itself becomes this archetype (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-6): admitted only at the back of the queue,
    /// with nothing admitted behind it.
    Morph(UnitTypeId),
}

/// A job a cancel removed from a queue, and what the cancel returned: all of the payment, except
/// a running morph's, of which its spec's share (plan `2026-12-02-morphs-larva-warpin-power`
/// D-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CancelledJob {
    /// The removed job.
    pub job: ProductionJob,
    /// Minerals returned.
    pub refund_minerals: u32,
    /// Gas returned.
    pub refund_gas: u32,
}

/// Accepted FIFO job with a lossless 25 Hz countdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionJob {
    /// Catalog identity selected at admission.
    pub item: ProductionItem,
    /// Remaining production updates; zero means ready, possibly awaiting an exit.
    pub remaining_ticks: u32,
    /// Countdown length at admission, the denominator of published progress.
    pub total_ticks: u32,
    /// Supply this job holds now: the product's supply cost while it is in production, 0 while
    /// it waits; research jobs hold 0 always (plan `2026-11-23-production-queue` D-1).
    pub reserved_supply: Supply,
    /// Whether this job is running, from the update in which it starts (at admission to an empty
    /// queue, or when it reaches one of the queue's lines and counts down) until it leaves the
    /// queue (plan `2026-11-23-production-queue` D-1). Running jobs stand at the front of the
    /// queue, at most one for each line. A job whose line is lost with its module waits again,
    /// with the ticks it still needs.
    pub in_production: bool,
    /// Minerals taken at admission, which cancelling returns.
    pub paid_minerals: u32,
    /// Gas taken at admission, which cancelling returns.
    pub paid_gas: u32,
}

impl ProductionJob {
    /// Whether the job is done and leaves the queue as soon as it can: at once, or when a unit
    /// finds a free exit.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.in_production && self.remaining_ticks == 0
    }
}

/// Corrupt state or unrepresentable arithmetic, never an ordinary player rejection.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProductionInvariant {
    /// A malformed carrier relation invalidates an independently requested operation.
    #[error(transparent)]
    Transport(#[from] crate::transport::TransportInvariant),
    /// An existing entity references an invalid player slot.
    #[error("invalid lifecycle player {player:?}")]
    InvalidPlayer {
        /// Invalid owner.
        player: PlayerId,
    },
    /// A registered entity's catalog identity cannot be resolved.
    #[error("entity {entity:?} references missing catalog identity {unit_type:?}")]
    MissingArchetype {
        /// Existing entity.
        entity: EntityId,
        /// Missing identity.
        unit_type: UnitTypeId,
    },
    /// A mutable definition violates the operation's representation contract.
    #[error("invalid production definition {unit_type:?}: {field}")]
    InvalidDefinition {
        /// Affected definition.
        unit_type: UnitTypeId,
        /// Failed field or contract.
        field: &'static str,
    },
    /// A checked integer operation cannot represent its result.
    #[error("production arithmetic overflow: {operation}")]
    Arithmetic {
        /// Operation in simulation units.
        operation: &'static str,
    },
    /// The public economy differs from registered captured contributions.
    #[error("supply ledger mismatch for {player:?}")]
    LedgerMismatch {
        /// Affected player.
        player: PlayerId,
    },
    /// Allocation cannot preserve a representable next-ID counter.
    #[error("entity ID allocator exhausted")]
    IdExhausted,
    /// Allocation would replace a registered entity or foundation.
    #[error("entity ID {entity:?} is already registered")]
    IdCollision {
        /// Conflicting candidate.
        entity: EntityId,
    },
    /// A producer, queue or foundation no longer satisfies its lifecycle contract.
    #[error("entity {entity:?}: {reason}")]
    EntityState {
        /// Affected entity.
        entity: EntityId,
        /// Invariant failure.
        reason: &'static str,
    },
}

/// Normal command rejection or explicit authoritative corruption.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProductionAdmissionError {
    /// Carried actors cannot acquire paid world-space production jobs.
    #[error("production recipient {0:?} is carried")]
    LoadedRecipient(EntityId),
    /// Player slot is outside the world's supported slots.
    #[error("unknown player {0:?}")]
    InvalidPlayer(PlayerId),
    /// Requested product is not present in the selected catalog.
    #[error("unknown production product {0:?}")]
    UnknownProduct(UnitTypeId),
    /// No entity was selected.
    #[error("select a producer")]
    EmptySelection,
    /// A selected entity does not exist.
    #[error("selected entity {0:?} does not exist")]
    MissingRecipient(EntityId),
    /// A selected entity is not owned by the issuing player.
    #[error("selected entity {0:?} is not owned by this player")]
    ForeignRecipient(EntityId),
    /// Dead selections cannot issue production commands.
    #[error("selected entity {0:?} is destroyed")]
    DeadRecipient(EntityId),
    /// None of the valid selections is completed and permits this product.
    #[error("no selected completed producer permits this product")]
    NoEligibleProducer,
    /// Every selected producer that permits this product is a power user standing unpowered
    /// (plan `2026-12-02-morphs-larva-warpin-power` D-12); the first such producer.
    #[error("producer {0:?} is unpowered")]
    Unpowered(EntityId),
    /// Dome morph/construction is not mobile training.
    #[error("product {0:?} requires a different production workflow")]
    UnsupportedProductionWorkflow(UnitTypeId),
    /// An actual completed, alive owned prerequisite structure is absent.
    #[error("missing prerequisite structure {0:?}")]
    MissingPrerequisite(UnitTypeId),
    /// Minerals are insufficient; no resource is charged.
    #[error("insufficient minerals: need {required}, have {available}")]
    Minerals {
        /// Required minerals.
        required: u32,
        /// Current minerals.
        available: u32,
    },
    /// Gas is insufficient; no resource is charged.
    #[error("insufficient gas: need {required}, have {available}")]
    Gas {
        /// Required gas.
        required: u32,
        /// Current gas.
        available: u32,
    },
    /// A job admitted to an idle producer starts at once, and its supply would exceed capacity.
    #[error("insufficient supply: used {used}, requested {required}, capacity {capacity}")]
    Supply {
        /// Registered usage and reservations.
        used: Supply,
        /// New reservation.
        required: Supply,
        /// Effective capacity.
        capacity: Supply,
    },
    /// Requested upgrade is not present in the selected catalog.
    #[error("unknown upgrade {0}")]
    UnknownUpgrade(UpgradeId),
    /// None of the valid selections is a completed structure researching this upgrade.
    #[error("no selected completed structure researches upgrade {0}")]
    NoEligibleResearcher(UpgradeId),
    /// The player already owns this upgrade; researching it again would double its effects.
    #[error("upgrade {0} is already researched")]
    UpgradeAlreadyResearched(UpgradeId),
    /// The player already has this upgrade in some queue.
    #[error("upgrade {0} is already being researched")]
    UpgradeAlreadyQueued(UpgradeId),
    /// A tiered upgrade needs its preceding tier first.
    #[error("upgrade {0} requires its preceding tier")]
    UpgradeTierLocked(UpgradeId),
    /// The selection holds a spawner whose larva hatch into the product, but no completed,
    /// living one has a standing larva (plan `2026-12-02-morphs-larva-warpin-power` D-9); the
    /// first such spawner.
    #[error("spawner {0:?} has no larva")]
    NoLarva(EntityId),
    /// The larva's morph into the product was refused (plan D-9: the egg is the larva's morph).
    #[error(transparent)]
    Larva(MorphAdmissionError),
    /// Corrupt authoritative state; consumers must stop/report the diagnostic.
    #[error(transparent)]
    Invariant(#[from] ProductionInvariant),
}

/// Evidence of exactly one committed training admission.
///
/// For a larva product (plan `2026-12-02-morphs-larva-warpin-power` D-9) no queue holds a job:
/// `producer` is the larva that became the egg, and `job` describes the egg's morph (its whole
/// ticks, the supply it holds and what it paid).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionReceipt {
    /// Deterministically selected producer.
    pub producer: EntityId,
    /// Exact job appended after payment and reservation.
    pub job: ProductionJob,
}

/// Derived result of a Produce command, in input-vector order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductionOutcome {
    /// Tick in which input was processed.
    pub tick: Tick,
    /// Command's index in the authoritative bundle.
    pub command_index: usize,
    /// Issuing player.
    pub player: PlayerId,
    /// Admission receipt or reason; ordinary rejections do not stop simulation.
    pub result: Result<ProductionReceipt, ProductionAdmissionError>,
}

/// Current nonfatal obstruction observed for a ready producer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionBlock {
    /// No cell of the map can take this product: ring 0 has no connected free cell and no outer
    /// ring a free cell on the producer's level (plan `2026-11-23-production-queue` D-9).
    ExitObstructed {
        /// Waiting producer.
        producer: EntityId,
    },
    /// The first job that is not running has a line but has not started because its supply does not fit (plan
    /// `2026-11-23-production-queue` D-2; 5.0.14 `WaitForFood`); its countdown waits.
    SupplyWait {
        /// Waiting producer.
        producer: EntityId,
    },
}

pub(crate) struct ProductionWorkspace {
    pub outcomes: Vec<ProductionOutcome>,
    pub blocks: Vec<ProductionBlock>,
    pub ready: Vec<EntityId>,
    pub occupancy: SpatialHashGrid,
    pub neighbors: Vec<EntityId>,
    pub max_radius: SimScalar,
    /// The exit search's candidate cells of one ring, `(squared distance to the rally point,
    /// clockwise index, x, y)`: retained, so a search allocates only on growth (D-9 rule 7).
    pub exit_order: Vec<(i128, u32, i64, i64)>,
    /// Map cells the latest exit search examined; derived, for the bound of D-9 rule 4.
    pub exit_cells_visited: u32,
    /// The self-driven work of one production phase (plan `2026-12-02-creep` D-10 and plan
    /// `2026-12-02-morphs-larva-warpin-power` D-11, D-13), boxed.
    pub self_driven: Box<SelfDriven>,
}

// PERFORMANCE RATIONALE:
// Why: `SimWorld` is held by value, two at a time, in stack arrays of tests and harnesses, and
//      every scratch list added inline to the production workspace grows it past their bound.
// What: The phase's self-driven scratch lists live in one boxed struct.
// Trade-off: One indirection per production phase to reach them, and one allocation per world.

/// Scratch lists of the work a production phase notes and then runs by itself, each refilled by
/// every phase and never hashed.
#[derive(Debug, Default)]
pub(crate) struct SelfDriven {
    /// The foundations that raise themselves this tick, in entity order (plan
    /// `2026-12-02-creep` D-10); scratch, refilled by every production phase, never hashed.
    pub raising: Vec<EntityId>,
    /// The units that cast an automatic ability this tick, with its index, in entity order
    /// (plan `2026-12-02-creep` D-10); scratch, refilled by every production phase, never
    /// hashed.
    pub automatic: Vec<(EntityId, u8)>,
    /// The structures that start an automatic morph this tick, with the target, in entity order
    /// (plan `2026-12-02-morphs-larva-warpin-power` D-11); scratch, refilled by every production
    /// phase, never hashed.
    pub auto_morphs: Vec<(EntityId, UnitTypeId)>,
    /// The units settled in a mode whose leave switch is on this tick, with the switch's index,
    /// in entity order (plan `2026-12-12-sc2-mechanic-gaps` D-4); scratch, refilled by every
    /// production phase, never hashed.
    pub auto_leaves: Vec<(EntityId, u8)>,
    /// The structures whose salvage ran out this tick, in entity order (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-1); scratch, refilled by every production phase, never
    /// hashed.
    pub salvaged: Vec<EntityId>,
    /// The salvages completed this tick (D-1, §5), published by `SimWorld::salvages`; cleared
    /// at the start of every tick, never hashed.
    pub salvage_records: Vec<crate::world::salvage::SalvageRecord>,
    /// The warping units whose field was lost this tick, in entity order (plan D-13); scratch,
    /// refilled by every production phase, never hashed.
    pub lost_warps: Vec<EntityId>,
    /// The eggs whose morph ended this tick, in entity order (plan D-9); scratch, refilled by
    /// every production phase, never hashed.
    pub hatching: Vec<EntityId>,
    /// The structures whose footprint opens this tick, in entity order (plan
    /// `2026-12-15-swarm-playable` D-8); scratch, refilled by every production phase, never
    /// hashed.
    pub opening: Vec<EntityId>,
    /// The modules that add production lines and the structures they serve ([`lines`]);
    /// rebuilt at the start of every tick, never hashed.
    pub extra_lines: lines::ExtraLines,
}

impl ProductionWorkspace {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            outcomes: Vec::new(),
            blocks: Vec::new(),
            ready: Vec::new(),
            occupancy: SpatialHashGrid::new(width as usize, height as usize, SPATIAL_CELL_SIZE),
            neighbors: Vec::new(),
            max_radius: SimScalar::ZERO,
            exit_order: Vec::new(),
            exit_cells_visited: 0,
            self_driven: Box::default(),
        }
    }
}

/// An admitted job: its receipt, the owner's slot (proven during admission) and the economy
/// after payment, committed together by `commit_job`.
type AdmittedJob = (ProductionReceipt, PlayerSlot, PlayerResources);

pub(crate) struct PreparedSpawn {
    pub entity: Entity,
    pub entity_shape: ShapeKind,
    pub radius: SimScalar,
    next_id: u32,
    /// The owner's slot, proven while preparing, so the commit writes without a lookup.
    slot: PlayerSlot,
    economy: PlayerResources,
}

impl SimWorld {
    /// Checks registered captured supply, including dead entities awaiting reap.
    /// Public direct mutation must preserve this invariant; no silent reconciliation occurs.
    ///
    /// # Errors
    /// Returns typed player, ledger or arithmetic corruption.
    pub fn validate_supply_ledger(&self) -> Result<(), ProductionInvariant> {
        let mut used = PerPlayer::<u64>::default();
        let mut provided = PerPlayer::<u64>::default();
        // A controlled unit's supply stays with the player who pays for it (plan
        // `2026-12-08-control-spells` D-7, V-4).
        for entity in self.entities.values() {
            let Some(index) = entity.supply_owner().slot() else {
                return Err(ProductionInvariant::InvalidPlayer {
                    player: entity.supply_owner(),
                });
            };
            used[index] = used[index]
                .checked_add(u64::from(entity.captured_supply_used.halves()))
                .ok_or(ProductionInvariant::Arithmetic {
                    operation: "registered supply total",
                })?;
            provided[index] = provided[index]
                .checked_add(u64::from(entity.captured_supply_provided.halves()))
                .ok_or(ProductionInvariant::Arithmetic {
                    operation: "provider total",
                })?;
            if !entity.is_completed && !entity.captured_supply_provided.is_zero() {
                return Err(ProductionInvariant::EntityState {
                    entity: entity.id,
                    reason: "incomplete entity retains completed provider contribution",
                });
            }
            for job in &entity.production_queue {
                used[index] = used[index]
                    .checked_add(u64::from(job.reserved_supply.halves()))
                    .ok_or(ProductionInvariant::Arithmetic {
                        operation: "queued supply total",
                    })?;
            }
            // A unit morph's supply increment, held until the morph ends (plan
            // `2026-12-02-morphs-larva-warpin-power` D-7).
            if let Some(morph) = &entity.morph {
                used[index] = used[index]
                    .checked_add(u64::from(morph.supply_delta.halves()))
                    .ok_or(ProductionInvariant::Arithmetic {
                        operation: "morph supply total",
                    })?;
            }
        }
        for (slot, resources) in self.player_resources.enumerate() {
            if used[slot] != u64::from(resources.supply_used.halves())
                || provided[slot] != u64::from(resources.supply_provided_total.halves())
                || resources.supply_max != resources.supply_provided_total.min(STANDARD_SUPPLY_CAP)
            {
                return Err(ProductionInvariant::LedgerMismatch { player: slot.id() });
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_spawn(
        &self,
        unit_type: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
        reserved: Supply,
    ) -> Result<PreparedSpawn, ProductionInvariant> {
        self.prepare_spawn_after(None, unit_type, owner, pos, reserved)
    }

    /// [`Self::prepare_spawn`] of a unit that follows `previous` in one atomic batch (a hatching
    /// pair, plan `2026-12-05-half-unit-supply` D-6): it takes the id after `previous` and is
    /// prepared against the economy `previous` leaves, so committing both in order is exact.
    /// `previous` must be the same owner's.
    pub(crate) fn prepare_spawn_after(
        &self,
        previous: Option<&PreparedSpawn>,
        unit_type: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
        reserved: Supply,
    ) -> Result<PreparedSpawn, ProductionInvariant> {
        let Some(slot) = owner.slot() else {
            return Err(ProductionInvariant::InvalidPlayer { player: owner });
        };
        if previous.is_some_and(|previous| previous.slot != slot) {
            return Err(ProductionInvariant::InvalidPlayer { player: owner });
        }
        let resources = previous.map_or(&self.player_resources[slot], |p| &p.economy);
        let next_entity_id = previous.map_or(self.next_entity_id, |p| p.next_id);
        let id = EntityId(next_entity_id);
        let arch =
            self.catalog
                .get(unit_type)
                .map_err(|_| ProductionInvariant::MissingArchetype {
                    entity: id,
                    unit_type,
                })?;
        let next_id = next_entity_id
            .checked_add(1)
            .ok_or(ProductionInvariant::IdExhausted)?;
        if self.entities.contains_key(&id) || self.map.structures().contains_key(&id) {
            return Err(ProductionInvariant::IdCollision { entity: id });
        }
        let hp_delta = self.player_upgrades[slot]
            .unit_stat_modifiers
            .get(&arch.slug)
            .map_or(SimScalar::ZERO, |m| m.max_hp_delta);
        let hp = arch
            .max_hp
            .raw()
            .checked_add(hp_delta.raw())
            .filter(|hp| *hp > 0)
            .ok_or(ProductionInvariant::InvalidDefinition {
                unit_type,
                field: "effective max_hp",
            })?;
        if arch.collision_radius <= SimScalar::ZERO {
            return Err(ProductionInvariant::InvalidDefinition {
                unit_type,
                field: "collision_radius",
            });
        }
        let mut economy = *resources;
        economy.supply_used = economy
            .supply_used
            .checked_sub(reserved)
            .and_then(|value| value.checked_add(arch.supply_cost))
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "spawn supply transfer",
            })?;
        economy.supply_provided_total = economy
            .supply_provided_total
            .checked_add(arch.supply_provided)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "spawn provider total",
            })?;
        economy.supply_max = economy.supply_provided_total.min(STANDARD_SUPPLY_CAP);
        let mut entity = Entity::from_archetype(id, owner, pos, arch);
        entity.max_hp = SimScalar::from_raw(hp);
        entity.hp = entity.max_hp;
        self.stock_hangar(&mut entity, arch)?;
        Ok(PreparedSpawn {
            entity,
            entity_shape: arch.shape,
            radius: arch.collision_radius,
            next_id,
            slot,
            economy,
        })
    }

    /// Docks a new hangar unit's free start members at their full vitals for its owner (plan
    /// `2026-11-28-carrier-interceptors` D-3); a unit without a hangar is left as it is.
    ///
    /// # Errors
    /// [`ProductionInvariant::MissingArchetype`] when the hangar's member is not in the catalog.
    fn stock_hangar(
        &self,
        entity: &mut Entity,
        arch: &UnitArchetype,
    ) -> Result<(), ProductionInvariant> {
        let (Some(spec), Some(state)) = (arch.capabilities.hangar, entity.hangar.as_mut()) else {
            return Ok(());
        };
        let member =
            self.catalog
                .get(spec.member)
                .map_err(|_| ProductionInvariant::MissingArchetype {
                    entity: entity.id,
                    unit_type: spec.member,
                })?;
        let full = self.full_member(entity.owner, member);
        state
            .docked
            .extend(std::iter::repeat_n(full, usize::from(spec.start_count)));
        Ok(())
    }

    pub(crate) fn commit_spawn(&mut self, prepared: PreparedSpawn) -> EntityId {
        let id = prepared.entity.id;
        self.player_resources[prepared.slot] = prepared.economy;
        self.next_entity_id = prepared.next_id;
        self.entities.insert(id, prepared.entity);
        id
    }

    /// Admits one job to the first completed selected producer whose authored list permits it.
    /// All selections must exist, be alive and owned. A job admitted to an empty queue starts at
    /// once and takes its supply; one behind others takes it when it reaches the front (D-2).
    ///
    /// # Errors
    /// Rejections preserve authoritative state. Corruption additionally emits a fatal diagnostic.
    pub fn try_queue_production(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        if let Err(source) = self.validate_transport_links() {
            let error = ProductionInvariant::Transport(source);
            self.report_production_failure(error.clone());
            return Err(error.into());
        }
        self.queue_production_prevalidated(player, recipients, product)
    }

    // Public wrapper or normal tick validated relations; admission forbids passenger work.
    pub(crate) fn queue_production_prevalidated(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        // A larva product is a spawner's larva's morph, never a queue job (plan
        // `2026-12-02-morphs-larva-warpin-power` D-9).
        if let Some(result) = self.admit_larva_product(player, recipients, product) {
            return result;
        }
        let admitted = self.prepare_admission(player, recipients, product);
        self.commit_job(admitted)
    }

    fn prepare_admission(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Result<AdmittedJob, ProductionAdmissionError> {
        let Some(slot) = player.slot() else {
            return Err(ProductionAdmissionError::InvalidPlayer(player));
        };
        let resources = &self.player_resources[slot];
        let arch = self
            .catalog
            .get(product)
            .map_err(|_| ProductionAdmissionError::UnknownProduct(product))?;
        if matches!(arch.shape, ShapeKind::BuildingDome { .. }) {
            return Err(ProductionAdmissionError::UnsupportedProductionWorkflow(
                product,
            ));
        }
        let producer = self
            .select_producer(player, recipients, |source| {
                let mut permits = false;
                for slug in &source.trains_units {
                    let target = self.catalog.get_by_slug(slug).ok_or(
                        ProductionInvariant::InvalidDefinition {
                            unit_type: source.unit_type_id,
                            field: "trains_units reference",
                        },
                    )?;
                    permits |= target.unit_type_id == product;
                }
                Ok(permits)
            })?
            .ok_or(ProductionAdmissionError::NoEligibleProducer)?;
        self.validate_supply_ledger()?;
        let source = self
            .entities
            .get(&producer)
            .ok_or(ProductionInvariant::EntityState {
                entity: producer,
                reason: "selected producer disappeared during preparation",
            })?;
        // A job admitted to an empty queue starts at once (D-2).
        let job = ProductionJob {
            item: ProductionItem::Unit(product),
            remaining_ticks: arch.build_time_ticks,
            total_ticks: arch.build_time_ticks,
            // Only the job in production holds supply (D-1); one behind others pays its price
            // and is not checked against supply (D-2).
            reserved_supply: if source.production_queue.is_empty() {
                arch.supply_cost
            } else {
                Supply::ZERO
            },
            in_production: source.production_queue.is_empty(),
            paid_minerals: arch.mineral_cost,
            paid_gas: arch.gas_cost,
        };
        lifecycle::validate_job_source(
            &self.catalog,
            &self.upgrade_catalog,
            &self.map,
            source,
            &job,
        )?;
        if let Some(missing) =
            self.missing_prerequisite(player, product, &arch.requires_structures)?
        {
            return Err(ProductionAdmissionError::MissingPrerequisite(missing));
        }
        let economy = Self::charge_job(resources, &job)?;
        Ok((ProductionReceipt { producer, job }, slot, economy))
    }

    /// Validates every selected recipient and returns the first completed, powered one `permits`
    /// accepts.
    ///
    /// All selections must exist, be alive, owned and in the world, so one bad identity refuses
    /// the whole command whichever position it holds in the selection. When every completed
    /// recipient `permits` accepts is unpowered (plan `2026-12-02-morphs-larva-warpin-power`
    /// D-12), the command is refused naming the first of them.
    fn select_producer(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
        permits: impl Fn(&UnitArchetype) -> Result<bool, ProductionInvariant>,
    ) -> Result<Option<EntityId>, ProductionAdmissionError> {
        if recipients.is_empty() {
            return Err(ProductionAdmissionError::EmptySelection);
        }
        let mut chosen = None;
        let mut unpowered = None;
        for id in recipients {
            let entity = self
                .entities
                .get(id)
                .ok_or(ProductionAdmissionError::MissingRecipient(*id))?;
            if entity.is_loaded_in_transport() {
                return Err(ProductionAdmissionError::LoadedRecipient(*id));
            }
            if entity.owner != player {
                return Err(ProductionAdmissionError::ForeignRecipient(*id));
            }
            if !entity.is_alive() {
                return Err(ProductionAdmissionError::DeadRecipient(*id));
            }
            let source = self.catalog.get(entity.unit_type_id).map_err(|_| {
                ProductionInvariant::MissingArchetype {
                    entity: *id,
                    unit_type: entity.unit_type_id,
                }
            })?;
            let permitted = permits(source)?;
            // A queue whose last job is a morph admits nothing behind it (plan
            // `2026-12-02-morphs-larva-warpin-power` D-6).
            let open = !matches!(
                entity.production_queue.back(),
                Some(ProductionJob {
                    item: ProductionItem::Morph(_),
                    ..
                })
            );
            if chosen.is_none() && entity.is_completed && permitted && open {
                if self.is_unpowered(*id) {
                    unpowered = unpowered.or(Some(*id));
                } else {
                    chosen = Some(*id);
                }
            }
        }
        match (chosen, unpowered) {
            (None, Some(first)) => Err(ProductionAdmissionError::Unpowered(first)),
            _ => Ok(chosen),
        }
    }

    /// The first of `slugs` for which `player` has no completed structure, if any. A structure
    /// meets a requirement of its own type and of every type that morphs into it
    /// ([`crate::UnitCatalog::meets_requirement`]).
    pub(crate) fn missing_prerequisite(
        &self,
        player: PlayerId,
        subject: UnitTypeId,
        slugs: &[String],
    ) -> Result<Option<UnitTypeId>, ProductionInvariant> {
        for (index, slug) in slugs.iter().enumerate() {
            let required =
                self.catalog
                    .get_by_slug(slug)
                    .ok_or(ProductionInvariant::InvalidDefinition {
                        unit_type: subject,
                        field: "requires_structures reference",
                    })?;
            if slugs[..index].iter().any(|prior| {
                self.catalog
                    .get_by_slug(prior)
                    .is_some_and(|a| a.unit_type_id == required.unit_type_id)
            }) {
                return Err(ProductionInvariant::InvalidDefinition {
                    unit_type: subject,
                    field: "duplicate prerequisite reference",
                });
            }
            if !matches!(required.shape, ShapeKind::BuildingDome { .. }) {
                return Err(ProductionInvariant::InvalidDefinition {
                    unit_type: subject,
                    field: "prerequisite is not a structure",
                });
            }
            let mut found = false;
            for entity in self.entities.values().filter(|e| {
                e.owner == player && e.is_alive() && e.is_completed && !e.is_loaded_in_transport()
            }) {
                self.catalog.get(entity.unit_type_id).map_err(|_| {
                    ProductionInvariant::MissingArchetype {
                        entity: entity.id,
                        unit_type: entity.unit_type_id,
                    }
                })?;
                // A morphed structure meets its source's requirements (5.0.14 tech aliases).
                found |= self
                    .catalog
                    .meets_requirement(entity.unit_type_id, required.unit_type_id)
                    && self.map.structures().contains_key(&entity.id);
            }
            if !found {
                return Ok(Some(required.unit_type_id));
            }
        }
        Ok(None)
    }

    /// The first of `slugs` that no type of `completed` meets, as a lock.
    ///
    /// The set-based form of [`Self::missing_prerequisite`], for a caller judging many subjects
    /// at once; a type meets a requirement as [`crate::UnitCatalog::meets_requirement`] says. References were checked when the catalog loaded, so
    /// a name that does not resolve is left for admission to report as an invariant failure.
    pub(crate) fn prerequisite_lock(
        &self,
        slugs: &[String],
        completed: &[UnitTypeId],
    ) -> Option<OptionLock> {
        slugs.iter().find_map(|slug| {
            let required = self.catalog.get_by_slug(slug)?.unit_type_id;
            // A morphed structure meets its source's requirements (5.0.14 tech aliases).
            (!completed
                .iter()
                .any(|&owned| self.catalog.meets_requirement(owned, required)))
            .then_some(OptionLock::MissingStructure(required))
        })
    }

    /// The player's economy after paying for `job`, or the shortage that refuses it. Supply is
    /// checked only for the supply the job takes now, which a job behind others does not.
    fn charge_job(
        resources: &PlayerResources,
        job: &ProductionJob,
    ) -> Result<PlayerResources, ProductionAdmissionError> {
        if resources.minerals < job.paid_minerals {
            return Err(ProductionAdmissionError::Minerals {
                required: job.paid_minerals,
                available: resources.minerals,
            });
        }
        if resources.gas < job.paid_gas {
            return Err(ProductionAdmissionError::Gas {
                required: job.paid_gas,
                available: resources.gas,
            });
        }
        let used = resources
            .supply_used
            .checked_add(job.reserved_supply)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "enqueue supply",
            })?;
        if !job.reserved_supply.is_zero() && used > resources.supply_max {
            return Err(ProductionAdmissionError::Supply {
                used: resources.supply_used,
                required: job.reserved_supply,
                capacity: resources.supply_max,
            });
        }
        let mut economy = *resources;
        economy.minerals -= job.paid_minerals;
        economy.gas -= job.paid_gas;
        economy.supply_used = used;
        Ok(economy)
    }

    /// Commits an admitted job and its payment together.
    fn commit_job(
        &mut self,
        admitted: Result<AdmittedJob, ProductionAdmissionError>,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        match admitted {
            Ok((receipt, slot, economy)) => {
                // Exclusive world access preserves the validated recipient through commit.
                let Some(producer) = self.entities.get_mut(&receipt.producer) else {
                    let error = ProductionInvariant::EntityState {
                        entity: receipt.producer,
                        reason: "validated recipient disappeared before admission commit",
                    };
                    self.report_production_failure(error.clone());
                    return Err(error.into());
                };
                producer.production_queue.push_back(receipt.job);
                self.player_resources[slot] = economy;
                Ok(receipt)
            }
            Err(error) => {
                if let ProductionAdmissionError::Invariant(source) = &error {
                    self.report_production_failure(source.clone());
                }
                Err(error)
            }
        }
    }

    /// Derived command outcomes; callers consume once or inspect until the next full tick.
    #[must_use]
    pub fn production_outcomes(&self) -> &[ProductionOutcome] {
        &self.production.outcomes
    }
    /// Drains command evidence while retaining buffer capacity.
    pub fn drain_production_outcomes(&mut self) -> std::vec::Drain<'_, ProductionOutcome> {
        self.production.outcomes.drain(..)
    }
    /// Current ready-producer obstructions, regenerated each production phase.
    #[must_use]
    pub fn production_blocks(&self) -> &[ProductionBlock] {
        &self.production.blocks
    }
    pub(crate) fn report_production_failure(&mut self, source: ProductionInvariant) {
        self.tick_diagnostics
            .push(crate::SimulationDiagnostic::ProductionInvariant {
                tick: Tick(self.current_tick),
                source,
            });
    }
}
