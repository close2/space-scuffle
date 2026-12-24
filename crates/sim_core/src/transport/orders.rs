//! Player load and unload orders over the sole-carrier transaction.
//!
//! The lifecycle in the parent module knows nothing of range or capacity. These orders add
//! both, driven by the carrier's [`TransportSpec`] (5.0.14 `CAbilTransport`; plan
//! `2026-12-07-transport-unload-cadence` D-1, D-2).
//!
//! # Rules
//! - `Load` goes to the passengers, who walk to the carrier and board within the carrier's
//!   `load_range` of its edge (`Range`), standing as near it as the ground lets them when it
//!   hangs over a structure or a chasm.
//! - A mobile carrier under a move, an attack-move or a follow stops for the passengers of a
//!   `Load` given after that order and goes on with it once they are aboard
//!   ([`Entity::awaits_passengers`]). It also goes on once none of them can come any nearer:
//!   they follow it, and give up (`Unreachable`) only when it has come to rest out of their
//!   reach. A later order of the carrier's own ends its wait.
//! - Only ground units board. A passenger fills its archetype's `cargo_size` slots (5.0.14
//!   `CargoSize`; plan `2026-12-09-bunker-garrison` D-2, B-64); one of size 0 is no cargo and
//!   every carrier refuses it (`NotCargo`, checked after the passenger list, before the size).
//!   Free slots (`cargo_space`), the passenger count (`max_cargo_count`) and the passenger's
//!   size (`max_cargo_size`) are checked at admission and again at the door.
//! - A `Load` for more than fits takes the passengers nearest the carrier and leaves the others
//!   their orders; only those aboard take room then, so a passenger that walks up to a carrier
//!   filled meanwhile has its order ended at the door.
//! - `UnloadAll` goes to the carrier and starts an unload here ([`Entity::unload_here`]): the
//!   carrier sets its passengers down where it is, one per `unload_period_ticks`
//!   (`UnloadPeriod`), in load order, each on the legal point nearest the carrier within
//!   `max_unload_range`, whatever order it holds, so a later `Move` drops them along its path
//!   (plan `2026-12-07-transport-unload-cadence` D-3 to D-6, B-65; Amendment 1 D-A1, D-A2,
//!   B-314). `Stop`, an `UnloadAt`, a load order involving the carrier or emptying ends it.
//! - `UnloadAt` (Unload All At) sends the carrier to a point and sets passengers down, one per
//!   period, from the first tick the point is within its `max_unload_range` of its edge, so the
//!   first drops fall while it still moves; it holds at the point until empty.
//! - The period is the carrier's own countdown (`Entity::unload_cooldown`), which outlives the
//!   order: re-issuing an unload does not reset it.
//! - A passenger with no ground is skipped for the next. A carrier in reach that finds ground
//!   for nobody keeps trying for [`UNLOAD_PATIENCE_TICKS`], then gives up with the rest aboard.
//! - `LoadUnit` is the carrier's side of `Load` (`StarCraft` II 5.0.14 `CAbilTransport`
//!   `AllowSmartCmd 1`; plan `2026-12-03-movement-work-on-solver` WP-T1, B-247): it goes to
//!   the selection's completed, mobile carriers with room for the passenger, and each pursues
//!   the passenger as a task, which the movement phase walks to the task's goal like any other.
//!   The passenger keeps its own orders until it boards. The same reach and capacity rules
//!   apply at the door, and the pickup ends once the passenger is gone, dead, carried or no
//!   longer fits.

use super::{TransportAdmissionError, TransportInvariant};
use crate::economy::{
    Approach, Footprint, GameCommandError, GameCommandReceipt, TaskEventKind, TaskPlace,
};
use crate::movement::math::{squared_distance, within_distance};
use crate::movement::{checked_distance, MovementLayer};
use crate::scenario::ring_perimeter;
use crate::{Entity, SimWorld, UnitArchetype, UnloadHere};
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, TransportSpec, UnitOrder};

/// How far, in world units, a pursued unit may move from a pursuer's task goal before the goal
/// is re-aimed at it: a mover's goal-staleness tolerance (B-67 (ii)), not a load range (plan
/// `2026-12-07-transport-unload-cadence` D-2).
const PURSUIT_REAIM_GAP: SimScalar = SimScalar::ONE;

/// Ticks in reach a carrier keeps looking for ground to set a passenger on before it gives up
/// with the rest aboard (unsourced, kept from before plan `2026-12-07-transport-unload-cadence`;
/// its D-6 and D-r3 count it only in reach).
const UNLOAD_PATIENCE_TICKS: u16 = 50;

impl SimWorld {
    /// The effective transport ability of `carrier`, or `None` if it is no carrier: its
    /// archetype's spec plus the slots and places of every
    /// [`sim_types::UpgradeEffect::ModifyTransport`] its owner has completed that targets the
    /// archetype (plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A9). Every reader
    /// (admission, the door, the view) goes through it.
    pub(crate) fn transport_spec(&self, carrier: EntityId) -> Option<TransportSpec> {
        let entity = self.entities.get(&carrier)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        self.effective_transport(arch, entity.owner)
    }

    /// `arch`'s transport as `owner`'s upgrades make it (D-A9), or `None` if it has none.
    fn effective_transport(&self, arch: &UnitArchetype, owner: PlayerId) -> Option<TransportSpec> {
        let mut spec = arch.capabilities.transport.clone()?;
        let completed = &Self::upgrades_of(&self.player_upgrades, owner).completed_upgrade_slugs;
        for unlock in self.upgrade_catalog.transport_deltas(&arch.slug) {
            if completed.contains(&unlock.upgrade_slug) {
                spec.cargo_space = spec.cargo_space.saturating_add(unlock.cargo_space_delta);
                spec.max_cargo_count = spec
                    .max_cargo_count
                    .saturating_add(unlock.max_cargo_count_delta);
            }
        }
        Some(spec)
    }

    /// Whether carrier `carrier`'s passengers would all fit `target`'s transport, as its owner's
    /// upgrades make it: a morph into `target` keeps them (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A10). False when `target` carries
    /// nobody.
    pub(crate) fn target_holds_cargo(&self, carrier: EntityId, target: &UnitArchetype) -> bool {
        let Some(owner) = self.entities.get(&carrier).map(|entity| entity.owner) else {
            return false;
        };
        let Some(spec) = self.effective_transport(target, owner) else {
            return false;
        };
        let fits_each = self.hold_passengers(carrier).all(|entity| {
            self.spec_admits(&spec, entity.id)
                && self.passenger_slots(entity.id) <= spec.max_cargo_size
        });
        fits_each
            && self.carrier_slots_used(carrier) <= spec.cargo_space
            && self.carrier_passenger_count(carrier) <= spec.max_cargo_count
    }

    /// Whether `carrier` has a queued morph into an archetype that carries nobody: it then
    /// takes nobody aboard, so the morph never completes with passengers it cannot hold (D-A10).
    fn morph_blocks_boarding(&self, carrier: EntityId) -> bool {
        self.entities.get(&carrier).is_some_and(|entity| {
            entity.production_queue.iter().any(|job| match job.item {
                crate::production::ProductionItem::Morph(into) => self
                    .catalog
                    .get(into)
                    .is_ok_and(|target| target.capabilities.transport.is_none()),
                _ => false,
            })
        })
    }

    /// Passengers registered aboard `carrier`'s hold, dead ones awaiting reap included (plan
    /// `2026-12-09-nydus-network` D-2: every exit of a shared hold counts the whole hold).
    pub(crate) fn carrier_passenger_count(&self, carrier: EntityId) -> u32 {
        let count = self.hold_passengers(carrier).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The free slots and free passenger places of `carrier`'s hold under `spec`: what those
    /// aboard leave. A passenger still on its way takes neither.
    fn free_room(&self, carrier: EntityId, spec: &TransportSpec) -> (u32, u32) {
        (
            spec.cargo_space
                .saturating_sub(self.carrier_slots_used(carrier)),
            spec.max_cargo_count
                .saturating_sub(self.carrier_passenger_count(carrier)),
        )
    }

    /// Why `carrier` cannot take `count` more passengers filling `slots` slots, if it cannot:
    /// [`GameCommandError::CarrierFull`] with the free and needed slots, or, when the slots fit
    /// but the passenger count (`max_cargo_count`) does not, with the free and needed places.
    fn room_refusal(
        &self,
        carrier: EntityId,
        spec: &TransportSpec,
        count: u32,
        slots: u32,
    ) -> Option<GameCommandError> {
        let (free, places) = self.free_room(carrier, spec);
        if slots > free {
            return Some(GameCommandError::CarrierFull {
                carrier,
                free,
                needed: slots,
            });
        }
        (count > places).then_some(GameCommandError::CarrierFull {
            carrier,
            free: places,
            needed: count,
        })
    }

    /// The `passengers` that `carrier`, centred at `centre` (world units), has room for now:
    /// nearest first, ties by ascending id, each taken while its slots and one place are free.
    /// One too big for what is left is passed over, and a smaller one behind it is taken.
    ///
    /// # Errors
    /// [`GameCommandError::CarrierFull`] when not one of them fits, with the room all of them
    /// would need.
    fn passengers_that_fit(
        &self,
        carrier: EntityId,
        centre: SimVec2,
        spec: &TransportSpec,
        mut passengers: Vec<EntityId>,
    ) -> Result<Vec<EntityId>, GameCommandError> {
        let needed = passengers.iter().map(|&id| self.passenger_slots(id)).sum();
        let heads = u32::try_from(passengers.len()).unwrap_or(u32::MAX);
        let refusal = self.room_refusal(carrier, spec, heads, needed);
        passengers.sort_by_cached_key(|&id| {
            let from = self.entities.get(&id).map(|entity| entity.position);
            (from.map(|from| squared_distance(centre, from)), id)
        });
        let (mut free_slots, mut free_places) = self.free_room(carrier, spec);
        passengers.retain(|&id| {
            let slots = self.passenger_slots(id);
            let fits = free_places > 0 && slots <= free_slots;
            if fits {
                free_slots -= slots;
                free_places -= 1;
            }
            fits
        });
        match refusal {
            Some(refusal) if passengers.is_empty() => Err(refusal),
            _ => Ok(passengers),
        }
    }

    /// [`GameCommandError::PassengerTooLarge`] if `passenger` fills more slots than `carrier`'s
    /// largest passenger (`max_cargo_size`).
    fn size_refusal(
        &self,
        carrier: EntityId,
        spec: &TransportSpec,
        passenger: EntityId,
    ) -> Option<GameCommandError> {
        let size = self.passenger_slots(passenger);
        (size > spec.max_cargo_size).then_some(GameCommandError::PassengerTooLarge {
            carrier,
            passenger,
            size,
            max: spec.max_cargo_size,
        })
    }

    /// Whether `spec` admits `passenger` by its archetype, faction and attributes
    /// ([`TransportSpec::admits`]; plan `2026-12-09-bunker-garrison` D-1, D-10). False for an
    /// entity or archetype that does not exist.
    pub(crate) fn spec_admits(&self, spec: &TransportSpec, passenger: EntityId) -> bool {
        self.entities
            .get(&passenger)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .is_some_and(|arch| spec.admits(arch.unit_type_id, arch.faction, arch.attributes))
    }

    /// [`GameCommandError::PassengerNotAccepted`] if `carrier`'s spec does not admit
    /// `passenger` by its archetype (plan `2026-12-07-transport-unload-cadence` Amendment 1,
    /// D-A5), faction or attributes (plan `2026-12-09-bunker-garrison` D-10).
    fn type_refusal(
        &self,
        carrier: EntityId,
        spec: &TransportSpec,
        passenger: EntityId,
    ) -> Option<GameCommandError> {
        self.entities.get(&passenger)?;
        (!self.spec_admits(spec, passenger))
            .then_some(GameCommandError::PassengerNotAccepted { carrier, passenger })
    }

    /// [`GameCommandError::NotCargo`] if `passenger` fills no slot: its archetype authors
    /// `cargo_size` 0, so no carrier takes it (plan `2026-12-09-bunker-garrison` D-2).
    fn cargo_refusal(&self, carrier: EntityId, passenger: EntityId) -> Option<GameCommandError> {
        (self.passenger_slots(passenger) == 0)
            .then_some(GameCommandError::NotCargo { carrier, passenger })
    }

    /// Why `passenger` may not board `carrier` whatever its room, in this order: its archetype
    /// is not on the passenger list, it is no cargo, or it is too large.
    fn passenger_refusal(
        &self,
        carrier: EntityId,
        spec: &TransportSpec,
        passenger: EntityId,
    ) -> Option<GameCommandError> {
        self.type_refusal(carrier, spec, passenger)
            .or_else(|| self.cargo_refusal(carrier, passenger))
            .or_else(|| self.size_refusal(carrier, spec, passenger))
    }

    /// Slots `passenger` fills: its archetype's `cargo_size` (5.0.14 `CargoSize`; plan
    /// `2026-12-09-bunker-garrison` D-2, B-64). 0 for an archetype that is no cargo, and for an
    /// entity or archetype that does not exist, which is no cargo either.
    fn passenger_slots(&self, passenger: EntityId) -> u32 {
        self.entities
            .get(&passenger)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .map_or(0, |arch| arch.cargo_size)
    }

    /// Slots of `carrier`'s hold already taken (plan `2026-12-09-nydus-network` D-2).
    pub(crate) fn carrier_slots_used(&self, carrier: EntityId) -> u32 {
        self.hold_passengers(carrier)
            .map(|entity| self.passenger_slots(entity.id))
            .sum()
    }

    /// Whether this entity walks on the ground above it and may therefore board: it is not
    /// immobile, walks on the ground layer and is not burrowed (plan `2026-12-08-zerg-burrow`
    /// D-9: 5.0.14's burrowed unit types cannot be loaded, whether or not they move).
    fn can_board(&self, id: EntityId) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            !entity.is_immobile
                && self.catalog.get(entity.unit_type_id).is_ok_and(|arch| {
                    MovementLayer::from_mover(entity.locomotion(arch).mover_type)
                        == MovementLayer::Ground
                        && !entity.is_burrowed(arch)
                })
        })
    }

    /// Admits `Load`: the boarding units of the selection that `carrier` has room for
    /// ([`Self::passengers_that_fit`]) walk to it; the others keep their orders. The receipt
    /// counts those that walk.
    pub(crate) fn admit_load(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        carrier: EntityId,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let target = self
            .entities
            .get(&carrier)
            .ok_or(TransportAdmissionError::MissingEntity(carrier))?;
        if target.owner != player {
            return Err(GameCommandError::ForeignRecipient(carrier));
        }
        if !target.is_alive() {
            return Err(TransportAdmissionError::DeadEntity(carrier).into());
        }
        if target.is_loaded_in_transport() {
            return Err(TransportAdmissionError::AlreadyLoaded(carrier).into());
        }
        if !target.is_completed {
            return Err(TransportAdmissionError::IncompleteEntity(carrier).into());
        }
        // A carrier a status keeps from transporting takes nobody aboard (plan
        // `2026-12-08-control-spells` D-7).
        if target.status_modifiers().suppress_transport {
            return Err(GameCommandError::SuppressedOrder(carrier));
        }
        // A salvaging structure takes nobody aboard (plan `2026-12-12-sc2-mechanic-gaps` D-1).
        if target.is_salvaging() {
            return Err(GameCommandError::Salvaging(carrier));
        }
        let spec = self
            .transport_spec(carrier)
            .ok_or(GameCommandError::NotACarrier(carrier))?;
        let mut passengers: Vec<EntityId> = recipients
            .iter()
            .copied()
            .filter(|&id| id != carrier && self.can_board(id))
            .collect();
        passengers.sort_unstable();
        passengers.dedup();
        // A passenger too large for the carrier, or of a type it does not take, is left out like
        // one that cannot board; the command is refused for that reason only when nobody else is
        // left (Amendment 1, D-A5).
        let mut too_large = None;
        passengers.retain(|&id| match self.passenger_refusal(carrier, &spec, id) {
            Some(refusal) => {
                too_large.get_or_insert(refusal);
                false
            }
            None => true,
        });
        if passengers.is_empty() {
            return Err(too_large.unwrap_or(GameCommandError::NotACarrier(carrier)));
        }
        let centre = target.position;
        let passengers = self.passengers_that_fit(carrier, centre, &spec, passengers)?;
        let count = passengers.len();
        for id in passengers {
            self.commit_task_order(id, UnitOrder::Load { carrier }, queue)?;
        }
        self.end_unload_here(carrier);
        if !queue && self.carrier_moves(carrier) {
            if let Some(entity) = self.entities.get_mut(&carrier) {
                entity.awaits_passengers = true;
            }
        }
        Ok(GameCommandReceipt::Accepted { recipients: count })
    }

    /// Admits `LoadUnit`: every selected carrier that can take `passenger` sets off for it.
    ///
    /// The passenger must be a live, uncarried, completed walker of `player`'s outside any
    /// structure, carrying nobody itself: the passenger `admit_load` would accept. A selected
    /// carrier takes the order when it is completed, mobile or a structure, admits the passenger
    /// and has room for its slots; other members are left alone. Mobile carriers that take it
    /// set off for the passenger. When only structure carriers take it, the passenger is given a
    /// non-queued `Load` to the first of them in id order and walks to it, as Load All's call-in
    /// sends it (plan `2026-12-09-bunker-garrison` D-7, B-335); the receipt then counts one.
    /// With no carrier that takes it, the first selected carrier's reason is the refusal.
    ///
    /// # Errors
    /// The selection's own refusals (`validate_selection`); `NotACarrier` naming the first
    /// recipient when nothing selected carries; the passenger's typed transport refusal
    /// (`MissingEntity`, `DifferentOwners`, `DeadEntity`, `IncompleteEntity`, `AlreadyLoaded`,
    /// `HasPassengers`, `SameEntity` when the passenger is the only carrier);
    /// `UntargetableTarget` for a unit inside a structure; `NotACarrier` naming the carrier for
    /// a passenger that does not walk or an immobile carrier that is no structure;
    /// `PassengerNotAccepted`, `NotCargo` or `PassengerTooLarge` for a passenger the carrier
    /// does not admit; `IncompleteEntity` for an
    /// unfinished carrier; `CarrierFull` for one without room.
    pub(crate) fn admit_load_unit(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        passenger: EntityId,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut carriers: Vec<EntityId> = recipients
            .iter()
            .copied()
            .filter(|&id| self.transport_spec(id).is_some())
            .collect();
        carriers.sort_unstable();
        carriers.dedup();
        if carriers.is_empty() {
            let named = recipients.first().copied().unwrap_or(passenger);
            return Err(GameCommandError::NotACarrier(named));
        }
        carriers.retain(|&id| id != passenger);
        let first = *carriers
            .first()
            .ok_or(TransportAdmissionError::SameEntity(passenger))?;
        self.validate_pickup_passenger(player, first, passenger)?;
        let mut refusal = None;
        carriers.retain(|&id| match self.pickup_refusal(id, passenger) {
            Some(reason) => {
                refusal.get_or_insert(reason);
                false
            }
            None => true,
        });
        if carriers.is_empty() {
            return Err(refusal.unwrap_or(GameCommandError::NotACarrier(first)));
        }
        if !carriers.iter().any(|&id| self.carrier_moves(id)) {
            // Only structure carriers took it: the passenger walks to the first, as Load All's
            // call-in sends it (plan `2026-12-09-bunker-garrison` D-7, B-335).
            let carrier = carriers.first().copied().unwrap_or(first);
            self.commit_task_order(passenger, UnitOrder::Load { carrier }, false)?;
            return Ok(GameCommandReceipt::Accepted { recipients: 1 });
        }
        carriers.retain(|&id| self.carrier_moves(id));
        let count = carriers.len();
        for id in carriers {
            self.commit_task_order(id, UnitOrder::LoadUnit { passenger }, queue)?;
            self.end_unload_here(id);
        }
        Ok(GameCommandReceipt::Accepted { recipients: count })
    }

    /// Whether `carrier` can move to pick a passenger up: it is no immobile unit and it moves at
    /// a positive speed in the stance it is in (`SimWorld::stance_speed_positive`). A structure
    /// carrier cannot; its passengers walk to it (D-7).
    fn carrier_moves(&self, carrier: EntityId) -> bool {
        self.entities.get(&carrier).is_some_and(|entity| {
            !entity.is_immobile
                && self
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|arch| self.stance_speed_positive(entity, arch))
        })
    }

    /// Ends `carrier`'s unload here, if any: a load order involving it was admitted, so it
    /// never drops a unit it is picking up (plan `2026-12-07-transport-unload-cadence`
    /// Amendment 1, D-A2 rule 4; Q0195 U-4). An exit of a shared hold keeps its stream: its
    /// boarding bound already keeps newcomers aboard, and 5.0.14 keeps loading and unloading a
    /// hold independent (plan `2026-12-09-nydus-network` D-4; Q0205 U-17).
    fn end_unload_here(&mut self, carrier: EntityId) {
        if self
            .transport_spec(carrier)
            .is_some_and(|spec| spec.hold.is_some())
        {
            return;
        }
        if let Some(entity) = self.entities.get_mut(&carrier) {
            entity.unload_here = None;
        }
    }

    /// Refuses `passenger` as the unit a pickup by `player`'s `carrier` is for, unless
    /// `admit_load` would let it board.
    fn validate_pickup_passenger(
        &self,
        player: PlayerId,
        carrier: EntityId,
        passenger: EntityId,
    ) -> Result<(), GameCommandError> {
        let target = self
            .entities
            .get(&passenger)
            .ok_or(TransportAdmissionError::MissingEntity(passenger))?;
        if target.owner != player {
            return Err(TransportAdmissionError::DifferentOwners { passenger, carrier }.into());
        }
        if !target.is_alive() {
            return Err(TransportAdmissionError::DeadEntity(passenger).into());
        }
        if target.is_loaded_in_transport() {
            return Err(TransportAdmissionError::AlreadyLoaded(passenger).into());
        }
        if target.is_housed() || target.is_inside_foundation() {
            return Err(GameCommandError::UntargetableTarget(passenger));
        }
        if !target.is_completed {
            return Err(TransportAdmissionError::IncompleteEntity(passenger).into());
        }
        if self.has_transport_passengers_prevalidated(passenger) {
            return Err(TransportAdmissionError::HasPassengers(passenger).into());
        }
        if !self.can_board(passenger) {
            return Err(GameCommandError::NotACarrier(carrier));
        }
        Ok(())
    }

    /// Why the selected `carrier` cannot take `passenger` now, if it cannot: it is unfinished,
    /// it is an immobile unit that is no structure, the passenger is not admitted or too large
    /// for it, or it lacks room for the passenger's slots or one more passenger. A structure
    /// carrier is admitted: the passenger walks to it (plan `2026-12-09-bunker-garrison` D-7).
    fn pickup_refusal(&self, carrier: EntityId, passenger: EntityId) -> Option<GameCommandError> {
        let entity = self.entities.get(&carrier)?;
        if !entity.is_completed {
            return Some(TransportAdmissionError::IncompleteEntity(carrier).into());
        }
        let structure = self
            .catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| matches!(arch.shape, sim_types::ShapeKind::BuildingDome { .. }));
        if !structure && !self.carrier_moves(carrier) {
            return Some(GameCommandError::NotACarrier(carrier));
        }
        let spec = self.transport_spec(carrier)?;
        self.passenger_refusal(carrier, &spec, passenger)
            .or_else(|| self.room_refusal(carrier, &spec, 1, self.passenger_slots(passenger)))
    }

    /// Admits `LoadAll` (plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A6) for every
    /// selected completed carrier with a Load All radius; admission ends its unload here (D-A2
    /// rule 4). The carrier picks its passengers when the order reaches the front of its queue.
    ///
    /// # Errors
    /// The selection's own refusals; `NotACarrier` naming the first recipient when no selected
    /// carrier has Load All.
    pub(crate) fn admit_load_all(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut carriers: Vec<EntityId> = recipients
            .iter()
            .copied()
            .filter(|&id| {
                self.entities
                    .get(&id)
                    .is_some_and(|entity| entity.is_completed)
                    && self
                        .transport_spec(id)
                        .is_some_and(|spec| spec.load_all_radius.is_some())
            })
            .collect();
        carriers.sort_unstable();
        carriers.dedup();
        if carriers.is_empty() {
            let named = recipients.first().copied().unwrap_or(EntityId(0));
            return Err(GameCommandError::NotACarrier(named));
        }
        let count = carriers.len();
        for id in carriers {
            self.commit_task_order(id, UnitOrder::LoadAll, queue)?;
            self.end_unload_here(id);
        }
        Ok(GameCommandReceipt::Accepted { recipients: count })
    }

    /// One tick of a `LoadAll` order at the front of carrier `id`'s queue (D-A6): the owner's
    /// live, completed walkers within the Load All radius (the gap between edges) that the
    /// carrier takes are called in, nearest centre first, ties by ascending id, while their
    /// slots fit the free room and the free places; each is given a non-queued `Load` toward the
    /// carrier. A unit already holding a `Load` to this carrier counts as called and keeps its
    /// order. The order then ends at once, with nothing reported.
    // PERFORMANCE RATIONALE:
    // Why: Choosing the nearest needs every unit in the radius compared, and calling them in
    //      mutates the world, which cannot happen while scanning it.
    // What: One pass over the entities fills a retained buffer of (squared distance, id)
    //       candidates, sorted once.
    // Trade-off: An O(N) scan and an O(k log k) sort per Load All order, which a player gives
    //            rarely; no allocation once the buffer has grown.
    pub(crate) fn step_load_all(&mut self, id: EntityId) {
        let Some((spec, radius)) = self
            .transport_spec(id)
            .and_then(|spec| spec.load_all_radius.map(|radius| (spec, radius)))
        else {
            self.end_task(id, Some(TaskEventKind::NotCapable));
            return;
        };
        let Some((owner, centre, carrier_radius)) = self.entities.get(&id).and_then(|carrier| {
            let arch = self.catalog.get(carrier.unit_type_id).ok()?;
            Some((carrier.owner, carrier.position, arch.collision_radius))
        }) else {
            return;
        };
        let (mut free_slots, mut free_places) = self.free_room(id, &spec);
        let mut candidates = std::mem::take(&mut self.transport.load_all_candidates);
        candidates.clear();
        for entity in self.entities.values() {
            if entity.owner != owner || entity.id == id {
                continue;
            }
            if matches!(entity.order_queue.front(), Some(UnitOrder::Load { carrier }) if *carrier == id)
            {
                // Already on its way: it holds room and keeps its order.
                let slots = self.passenger_slots(entity.id);
                free_slots = free_slots.saturating_sub(slots);
                free_places = free_places.saturating_sub(1);
                continue;
            }
            if !self.may_answer_load_all(entity, id, &spec) {
                continue;
            }
            let reach = self
                .catalog
                .get(entity.unit_type_id)
                .map_or(SimScalar::ZERO, |arch| arch.collision_radius)
                .saturating_add(carrier_radius)
                .saturating_add(radius);
            if within_distance(centre, entity.position, i128::from(reach.raw())) {
                candidates.push((squared_distance(centre, entity.position), entity.id));
            }
        }
        candidates.sort_unstable();
        for &(_, passenger) in &candidates {
            let slots = self.passenger_slots(passenger);
            if free_places == 0 || slots > free_slots {
                continue;
            }
            if self
                .commit_task_order(passenger, UnitOrder::Load { carrier: id }, false)
                .is_ok()
            {
                free_slots -= slots;
                free_places -= 1;
            }
        }
        candidates.clear();
        self.transport.load_all_candidates = candidates;
        self.finish_task_gliding(id);
    }

    /// Whether `entity` may be called in by carrier `carrier`'s Load All: alive, completed,
    /// outside any carrier and structure, a walker that may board, carrying nobody, of a type
    /// the carrier takes and not too large for it.
    fn may_answer_load_all(
        &self,
        entity: &Entity,
        carrier: EntityId,
        spec: &TransportSpec,
    ) -> bool {
        entity.is_alive()
            && entity.is_completed
            && !entity.is_loaded_in_transport()
            && !entity.is_housed()
            && !entity.is_inside_foundation()
            && !super::passenger_busy(entity)
            && self.can_board(entity.id)
            && !self.has_transport_passengers_prevalidated(entity.id)
            && self.passenger_refusal(carrier, spec, entity.id).is_none()
    }

    /// Admits `UnloadAll` (`at` is `None`) or `UnloadAt { target }` for every selected carrier
    /// holding passengers (plan `2026-12-07-transport-unload-cadence` D-4). An air carrier's
    /// target is moved into its domain ([`Self::clamp_into_map`]); a ground carrier walks to the
    /// target's free cell when it steps the order ([`Self::pursuit_goal`]). An unfinished
    /// carrier, which holds cargo only as an emerging exit of a shared hold, is left out; when
    /// it is all that holds any, the refusal is `IncompleteEntity` (plan
    /// `2026-12-09-nydus-network` D-2, D-10).
    pub(crate) fn admit_unload(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        at: Option<SimVec2>,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut count = 0;
        let mut incomplete = None;
        for &id in recipients {
            if !self.has_transport_passengers_prevalidated(id) {
                continue;
            }
            if self
                .entities
                .get(&id)
                .is_some_and(|carrier| !carrier.is_completed)
            {
                incomplete.get_or_insert(id);
                continue;
            }
            let order = match at {
                None => UnitOrder::UnloadAll,
                Some(target) => UnitOrder::UnloadAt {
                    target: self.unload_target_for(id, target),
                },
            };
            self.commit_task_order(id, order, queue)?;
            count += 1;
        }
        if count == 0 {
            return Err(incomplete.map_or(GameCommandError::NothingToUnload, |id| {
                TransportAdmissionError::IncompleteEntity(id).into()
            }));
        }
        Ok(GameCommandReceipt::Accepted { recipients: count })
    }

    /// `target` as carrier `id` unloads at it: moved into the domain of an air carrier, as is
    /// for a ground one.
    fn unload_target_for(&self, id: EntityId, target: SimVec2) -> SimVec2 {
        self.entities
            .get(&id)
            .and_then(|entity| {
                let arch = self.catalog.get(entity.unit_type_id).ok()?;
                Some(*entity.locomotion(arch))
            })
            .filter(|motion| MovementLayer::from_mover(motion.mover_type) == MovementLayer::Air)
            .map_or(target, |motion| {
                self.clamp_into_map(target, motion.terrain_radius)
            })
    }

    /// One tick of a `Load` order at the front of `id`'s queue.
    pub(crate) fn step_load(&mut self, id: EntityId, carrier: EntityId) {
        let Some(actor) = self.entities.get(&id) else {
            return;
        };
        let target = self
            .entities
            .get(&carrier)
            .filter(|target| target.is_alive() && target.owner == actor.owner);
        let (Some(target), Some(spec)) = (target, self.transport_spec(carrier)) else {
            self.end_task(id, Some(TaskEventKind::CarrierUnavailable));
            return;
        };
        if !self.within_boarding_reach(actor, target, spec.load_range) {
            if let Some(placed) = self.map.structures().get(&carrier) {
                // A structure carrier is walked to like a depot, until the body touches its
                // contour, which is within the boarding reach (Amendment 1, D-A4).
                let (site, shape) = (Footprint::of_structure(placed), placed.footprint());
                match self.approach_shape(id, site, &shape) {
                    Approach::Arrived => {}
                    Approach::Walking => return,
                    Approach::Unreachable => {
                        let place = TaskPlace::Entity(carrier);
                        self.end_task(id, Some(TaskEventKind::Unreachable(place)));
                        return;
                    }
                }
            } else {
                let to = target.position;
                if !self.passenger_stays_put(id, carrier) {
                    self.pursue_unit(id, carrier, to);
                }
                return;
            }
        }
        self.halt_task(id);
        if self.door_refusal(carrier, &spec, id) {
            self.end_task(id, Some(TaskEventKind::CarrierUnavailable));
            return;
        }
        if !self.door_open(carrier) {
            // The door's period runs: the passenger keeps its order and waits at the door
            // (plan `2026-12-09-nydus-network` D-3).
            return;
        }
        self.board_at_the_door(id, id, carrier);
    }

    /// Whether passenger `id`, out of `carrier`'s reach, stands where it is this tick because it
    /// can come no nearer while the carrier waits for others. When the carrier is under way
    /// instead, the passenger's spent legs are forgotten: it failed to reach a place the carrier
    /// has left, or will leave. Only a carrier at rest lets the pursuit run out of legs.
    fn passenger_stays_put(&mut self, id: EntityId, carrier: EntityId) -> bool {
        if !self.entities.get(&id).is_some_and(out_of_legs) {
            return false;
        }
        let Some(target) = self.entities.get(&carrier) else {
            return false;
        };
        if target.waits_for_passengers() {
            return true;
        }
        if target.order_walks() || target.own_velocity != SimVec2::ZERO {
            if let Some(passenger) = self.entities.get_mut(&id) {
                passenger.task.legs = 0;
            }
        }
        false
    }

    /// Ends the wait ([`Entity::awaits_passengers`]) of every carrier nobody comes to any more:
    /// each passenger under a `Load` toward it is aboard, has another order, cannot move or has
    /// no way left to try. `tasked` are the units that began the task phase under a task order.
    pub(crate) fn settle_boarding_waits(&mut self, tasked: &[EntityId]) {
        let waiting = self.entities.values().filter(|e| e.awaits_passengers);
        let deserted: Vec<EntityId> = waiting
            .map(|carrier| carrier.id)
            .filter(|&carrier| !tasked.iter().any(|&id| self.comes_aboard(id, carrier)))
            .collect();
        for id in deserted {
            if let Some(carrier) = self.entities.get_mut(&id) {
                carrier.awaits_passengers = false;
            }
        }
    }

    /// Whether `id` is on its way to board `carrier`, with a leg under way or left to try.
    fn comes_aboard(&self, id: EntityId, carrier: EntityId) -> bool {
        self.entities.get(&id).is_some_and(|entity| {
            entity.is_alive()
                && !entity.is_loaded_in_transport()
                && matches!(
                    entity.order_queue.front(),
                    Some(UnitOrder::Load { carrier: to }) if *to == carrier
                )
                && !out_of_legs(entity)
                && self
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|arch| self.stance_speed_positive(entity, arch))
        })
    }

    /// Whether `carrier` may take a passenger aboard this tick: its load period has run out
    /// (`Entity::load_cooldown` is 0; plan `2026-12-09-nydus-network` D-3).
    fn door_open(&self, carrier: EntityId) -> bool {
        self.entities
            .get(&carrier)
            .is_some_and(|entity| entity.load_cooldown == 0)
    }

    /// One tick of a `LoadUnit` order at the front of carrier `id`'s queue (plan
    /// `2026-12-03-movement-work-on-solver` WP-T1): the mirror of [`Self::step_load`], with
    /// the carrier pursuing the passenger.
    ///
    /// The order ends, with nothing reported, once the passenger is gone, dead, another
    /// player's or carried (by this carrier or another). It ends with
    /// [`TaskEventKind::CarrierUnavailable`] once the passenger no longer fits, checked every
    /// tick, so a carrier filled on the way stops (rallies plan S6, "remove the move
    /// command"). While the passenger is inside a structure the carrier keeps its leg and
    /// waits for it.
    pub(crate) fn step_load_unit(&mut self, id: EntityId, passenger: EntityId) {
        let Some(actor) = self.entities.get(&id) else {
            return;
        };
        let Some(spec) = self.transport_spec(id) else {
            self.end_task(id, Some(TaskEventKind::NotCapable));
            return;
        };
        let target = self.entities.get(&passenger).filter(|target| {
            target.is_alive() && target.owner == actor.owner && !target.is_loaded_in_transport()
        });
        let Some(target) = target else {
            self.end_task(id, None);
            return;
        };
        if self.door_refusal(id, &spec, passenger) {
            self.end_task(id, Some(TaskEventKind::CarrierUnavailable));
            return;
        }
        if target.is_housed() || target.is_inside_foundation() {
            return;
        }
        if !self.within_boarding_reach(actor, target, spec.load_range) {
            let to = target.position;
            self.pursue_unit(id, passenger, to);
            return;
        }
        self.halt_task(id);
        if !self.door_open(id) {
            return;
        }
        if self.board_at_the_door(id, passenger, id) {
            self.end_task(id, None);
        }
    }

    /// Whether `passenger` no longer fits `carrier` at the door: of a type it does not take, too
    /// large, or no room for its slots or for one more passenger.
    fn door_refusal(&self, carrier: EntityId, spec: &TransportSpec, passenger: EntityId) -> bool {
        self.morph_blocks_boarding(carrier)
            || self.passenger_refusal(carrier, spec, passenger).is_some()
            || self
                .room_refusal(carrier, spec, 1, self.passenger_slots(passenger))
                .is_some()
    }

    /// Whether the edges of `a` and `b` are at most `load_range` (world units, the carrier's
    /// `TransportSpec::load_range`) apart.
    fn within_boarding_reach(&self, a: &Entity, b: &Entity, load_range: SimScalar) -> bool {
        let radii = self
            .catalog
            .get(a.unit_type_id)
            .ok()
            .zip(self.catalog.get(b.unit_type_id).ok())
            .map_or(SimScalar::ZERO, |(a, b)| {
                a.collision_radius + b.collision_radius
            });
        checked_distance(a.position, b.position).is_some_and(|gap| gap <= radii + load_range)
    }

    /// Loads `passenger` into `carrier` once they meet, for the task of `actor` (one of the
    /// two); true if it boarded, which starts the carrier's load period (`load_period_ticks`;
    /// plan `2026-12-09-nydus-network` D-3). A refusal ends `actor`'s task with
    /// [`TaskEventKind::CarrierUnavailable`], and a corrupt relation is also diagnosed, except
    /// for a passenger in a cliff jump: the task waits for its landing.
    fn board_at_the_door(
        &mut self,
        actor: EntityId,
        passenger: EntityId,
        carrier: EntityId,
    ) -> bool {
        match self.load_transport_prevalidated(passenger, carrier) {
            Ok(_) => {
                let period = self
                    .transport_spec(carrier)
                    .map_or(0, |spec| spec.load_period_ticks);
                if let Some(entity) = self.entities.get_mut(&carrier) {
                    entity.load_cooldown = period;
                }
                true
            }
            // A jumping passenger boards once it lands: the task waits (plan
            // `2026-12-10-cliff-walkers-and-jumpers` Amendment 1 C-4, U-30).
            Err(TransportAdmissionError::InCliffJump(_)) => false,
            Err(TransportAdmissionError::Invariant(source)) => {
                self.report_transport_invariant(source);
                self.end_task(actor, Some(TaskEventKind::CarrierUnavailable));
                false
            }
            Err(_) => {
                self.end_task(actor, Some(TaskEventKind::CarrierUnavailable));
                false
            }
        }
    }

    /// Keeps a pursuing unit's task goal on `target`, which may have moved, now at `target_at`: a
    /// walking passenger's on its carrier, a carrier's on the passenger it picks up. The goal
    /// is re-aimed only once the target is more than [`PURSUIT_REAIM_GAP`] from it.
    fn pursue_unit(&mut self, id: EntityId, target: EntityId, target_at: SimVec2) {
        let unreachable = TaskEventKind::Unreachable(TaskPlace::Entity(target));
        let Some(actor) = self.entities.get(&id) else {
            return;
        };
        let stale = actor.task.goal.is_none_or(|goal| {
            checked_distance(goal, target_at).is_none_or(|gap| gap > PURSUIT_REAIM_GAP)
        });
        if !stale {
            return;
        }
        if out_of_legs(actor) {
            self.end_task(id, Some(unreachable));
            return;
        }
        let was_walking = actor.task.goal.is_some();
        match self.pursuit_goal(actor, target_at) {
            Some(goal) => {
                self.set_task_goal(id, goal);
                if was_walking {
                    // Following a moving unit is one journey, not a failed attempt.
                    if let Some(actor) = self.entities.get_mut(&id) {
                        actor.task.legs = actor.task.legs.saturating_sub(1);
                    }
                }
            }
            None => self.end_task(id, Some(unreachable)),
        }
    }

    /// Where `actor` goes to reach a unit at `target_at`. A flyer aims at the point itself,
    /// moved into its domain; a walker aims at the middle of the point's cell, or, where nobody
    /// can stand there (a structure, a chasm), at the point: the route then ends at the point
    /// nearest it that this walker can reach.
    fn pursuit_goal(&self, actor: &Entity, target_at: SimVec2) -> Option<SimVec2> {
        let arch = self.catalog.get(actor.unit_type_id).ok()?;
        if MovementLayer::from_mover(actor.locomotion(arch).mover_type) == MovementLayer::Air {
            return Some(self.clamp_into_map(target_at, actor.locomotion(arch).terrain_radius));
        }
        let (x, y) = self.map.world_to_cell(target_at).ok()?;
        if self.cell_is_walkable(x, y) {
            return Some(Footprint::cell((x, y)).centre());
        }
        Some(target_at)
    }

    /// `point` moved, per axis, to at least `radius` (world units) inside the map's edges: the
    /// domain of a body of that terrain radius, which the movement phase keeps every body in.
    /// A map narrower than the body's diameter puts it on the middle line.
    fn clamp_into_map(&self, point: SimVec2, radius: SimScalar) -> SimVec2 {
        let clamp = |value: SimScalar, extent: u32| {
            let high = SimScalar::from_num(extent).saturating_sub(radius);
            if high < radius {
                SimScalar::from_num(extent).saturating_mul(SimScalar::HALF)
            } else {
                value.clamp(radius, high)
            }
        };
        SimVec2::new(
            clamp(point.x, self.map.width()),
            clamp(point.y, self.map.height()),
        )
    }

    /// One tick of an `UnloadAll` order at the front of `id`'s queue: unload here (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A2). The order sets the carrier's
    /// [`Entity::unload_here`] and ends at once without stopping it
    /// ([`Self::finish_task_gliding`]): the drops are carrier state, which
    /// [`Self::step_unload_here`] steps whatever order the carrier takes up next, so a later
    /// `Move` does not end them. A carrier with nobody aboard is left as it was.
    pub(crate) fn step_unload(&mut self, id: EntityId) {
        let Some(spec) = self.transport_spec(id) else {
            self.end_task(id, Some(TaskEventKind::NotCapable));
            return;
        };
        if self.has_transport_passengers_prevalidated(id) {
            self.start_unload_here(id, &spec);
        }
        self.finish_task_gliding(id);
    }

    /// Starts, or re-issues, carrier `id`'s unload here (plan `2026-12-09-nydus-network` D-4).
    /// The stream takes the passengers aboard now: its bound is the world's next boarding place,
    /// so a unit boarding later stays aboard; a re-issued stream raises the bound to take them
    /// too (Q0205 U-19). A new stream's first drop waits the spec's
    /// `initial_unload_delay_ticks` (`InitialUnloadDelay`), or the period still running if
    /// longer; a re-issued one keeps its countdown, which outlives orders.
    fn start_unload_here(&mut self, id: EntityId, spec: &TransportSpec) {
        let bound = self.next_boarding_seq;
        let Some(carrier) = self.entities.get_mut(&id) else {
            return;
        };
        if carrier.unload_here.is_none() {
            carrier.unload_cooldown = carrier.unload_cooldown.max(spec.initial_unload_delay_ticks);
        }
        carrier.unload_here = Some(UnloadHere {
            idle_ticks: 0,
            boarded_before: bound,
        });
    }

    /// One tick of an `UnloadAt { target }` order at the front of `id`'s queue: Unload All At
    /// (plan `2026-12-07-transport-unload-cadence` D-4). The carrier flies (or walks) to
    /// `target` and sets passengers down from the first tick the point is within its unload
    /// reach, so the first drops fall while it still moves; it holds at the point until empty.
    /// It takes over from an unload here, which it ends (Amendment 1, D-A2 rule 3); the
    /// carrier's countdown keeps the period.
    pub(crate) fn step_unload_at(&mut self, id: EntityId, target: SimVec2) {
        let unreachable = TaskEventKind::Unreachable(TaskPlace::UnloadPoint);
        if let Some(carrier) = self.entities.get_mut(&id) {
            carrier.unload_here = None;
        }
        let Some(spec) = self.transport_spec(id) else {
            self.end_task(id, Some(TaskEventKind::NotCapable));
            return;
        };
        if spec.initial_unload_delay_ticks > 0 && !self.carrier_moves(id) {
            // A structure with an initial delay is in reach of the point on the order's first
            // tick or never; in reach, Unload All At sets down exactly what Unload All does,
            // around the structure, so it hands over to the unload here, which takes the delay
            // (plan `2026-12-09-nydus-network` D-4; validation lets only a structure have one).
            match self.approach_unload_point(id, &spec, target) {
                Some(true) => {
                    if self.has_transport_passengers_prevalidated(id) {
                        self.start_unload_here(id, &spec);
                    }
                    self.finish_task_gliding(id);
                }
                Some(false) => {}
                None => self.end_task(id, Some(unreachable)),
            }
            return;
        }
        let mut passengers = std::mem::take(&mut self.economy.passengers);
        self.collect_passengers_in_load_order(id, &mut passengers);
        let outcome = self.unload_step(id, &spec, Some(target), &passengers);
        let left = passengers.len();
        self.economy.passengers = passengers;
        match outcome {
            UnloadStep::Dropped(landed) if landed >= left => self.finish_task_gliding(id),
            UnloadStep::Dropped(_) => {
                if let Some(carrier) = self.entities.get_mut(&id) {
                    carrier.task.wait_ticks = 0;
                }
            }
            UnloadStep::Empty => self.finish_task_gliding(id),
            UnloadStep::Waiting => {}
            UnloadStep::NoGround => {
                let waited = self.entities.get_mut(&id).map_or(u16::MAX, |carrier| {
                    carrier.task.wait_ticks = carrier.task.wait_ticks.saturating_add(1);
                    carrier.task.wait_ticks
                });
                if waited > UNLOAD_PATIENCE_TICKS {
                    self.end_task(id, Some(TaskEventKind::NoUnloadSpace));
                }
            }
            UnloadStep::Unreachable => self.end_task(id, Some(unreachable)),
        }
    }

    /// The task phase's unload-here pass (plan `2026-12-07-transport-unload-cadence`
    /// Amendment 1, D-A2): every carrier with [`Entity::unload_here`] set, in ascending id, sets
    /// passengers down at its own position, one per period, whatever order it holds. It runs
    /// right after the unit tasks and before movement.
    // PERFORMANCE RATIONALE:
    // Why: A drop mutates the world, so the flagged carriers cannot be stepped while scanning.
    // What: Collect their ids into one retained buffer, and their passengers into another.
    // Trade-off: An O(N) scan per tick for a flag no benchmark scenario sets, with no allocation
    //            once the buffers have grown.
    pub(crate) fn step_unload_here(&mut self) {
        let mut carriers = std::mem::take(&mut self.transport.unloading);
        carriers.clear();
        carriers.extend(
            self.entities
                .values()
                .filter(|entity| entity.unload_here.is_some())
                .map(|entity| entity.id),
        );
        for &id in &carriers {
            self.step_one_unload_here(id);
        }
        carriers.clear();
        self.transport.unloading = carriers;
    }

    /// One tick of carrier `id`'s unload here: one drop at most while the period runs (all
    /// with ground at once for a period of 0, D-A8). It ends once the hold is empty, or, after
    /// [`UNLOAD_PATIENCE_TICKS`] ticks at rest with ground for nobody, with
    /// [`TaskEventKind::NoUnloadSpace`] and the rest aboard. A moving carrier never gives up.
    fn step_one_unload_here(&mut self, id: EntityId) {
        let Some(spec) = self.transport_spec(id) else {
            if let Some(carrier) = self.entities.get_mut(&id) {
                carrier.unload_here = None;
            }
            return;
        };
        let bound = self
            .entities
            .get(&id)
            .and_then(|carrier| carrier.unload_here)
            .map_or(0, |state| state.boarded_before);
        let mut passengers = std::mem::take(&mut self.economy.passengers);
        self.collect_passengers_in_load_order(id, &mut passengers);
        // Only the cargo aboard when the stream started, or was last re-issued, leaves (plan
        // `2026-12-09-nydus-network` D-4); when none of it is left the stream ends.
        passengers.retain(|passenger| {
            self.entities
                .get(passenger)
                .is_some_and(|entity| entity.boarding_seq < bound)
        });
        let outcome = self.unload_step(id, &spec, None, &passengers);
        let left = passengers.len();
        self.economy.passengers = passengers;
        let Some(carrier) = self.entities.get_mut(&id) else {
            return;
        };
        let at_rest = carrier.velocity == SimVec2::ZERO && !carrier.order_walks();
        let Some(state) = carrier.unload_here.as_mut() else {
            return;
        };
        if !at_rest {
            state.idle_ticks = 0;
        }
        match outcome {
            UnloadStep::Dropped(landed) if landed >= left => carrier.unload_here = None,
            UnloadStep::Empty => carrier.unload_here = None,
            UnloadStep::Dropped(_) => state.idle_ticks = 0,
            UnloadStep::NoGround if at_rest => {
                state.idle_ticks = state.idle_ticks.saturating_add(1);
                if state.idle_ticks > UNLOAD_PATIENCE_TICKS {
                    carrier.unload_here = None;
                    self.report_task_event(id, TaskEventKind::NoUnloadSpace);
                }
            }
            UnloadStep::NoGround | UnloadStep::Waiting | UnloadStep::Unreachable => {}
        }
    }

    /// Fills `out` with the living passengers aboard `carrier`'s hold in load order: ascending
    /// [`Entity::boarding_seq`], first aboard first out (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A1), ties (none in a valid world)
    /// by id. For an exit of a shared hold, whichever exit they entered by (plan
    /// `2026-12-09-nydus-network` D-2; 5.0.14's hold is one queue).
    pub(crate) fn collect_passengers_in_load_order(
        &self,
        carrier: EntityId,
        out: &mut Vec<EntityId>,
    ) {
        out.clear();
        out.extend(
            self.hold_passengers(carrier)
                .filter(|entity| entity.is_alive())
                .map(|entity| entity.id),
        );
        out.sort_unstable_by_key(|id| {
            (
                self.entities
                    .get(id)
                    .map_or(u64::MAX, |entity| entity.boarding_seq),
                *id,
            )
        });
    }

    /// What one step of an unload order did for carrier `id`, with `passengers` aboard in
    /// load order: approach `target` (an `UnloadAt`), then, in reach and with the period
    /// elapsed, set down one passenger.
    fn unload_step(
        &mut self,
        id: EntityId,
        spec: &TransportSpec,
        target: Option<SimVec2>,
        passengers: &[EntityId],
    ) -> UnloadStep {
        if passengers.is_empty() {
            return UnloadStep::Empty;
        }
        if let Some(point) = target {
            match self.approach_unload_point(id, spec, point) {
                None => return UnloadStep::Unreachable,
                Some(false) => return UnloadStep::Waiting,
                Some(true) => {}
            }
        }
        let ready = self
            .entities
            .get(&id)
            .is_some_and(|carrier| carrier.unload_cooldown == 0);
        if !ready {
            return UnloadStep::Waiting;
        }
        if spec.unload_period_ticks == 0 {
            // Period 0: everyone with ground in one step, each placed after the previous one
            // is committed; the countdown is not touched (Amendment 1, D-A8).
            let landed = passengers
                .iter()
                .filter(|&&passenger| self.set_passenger_down(id, spec, passenger))
                .count();
            return if landed == 0 {
                UnloadStep::NoGround
            } else {
                UnloadStep::Dropped(landed)
            };
        }
        if self.set_one_passenger_down(id, spec, passengers) {
            if let Some(carrier) = self.entities.get_mut(&id) {
                carrier.unload_cooldown = spec.unload_period_ticks;
            }
            UnloadStep::Dropped(1)
        } else {
            UnloadStep::NoGround
        }
    }

    /// Keeps carrier `id` on its way to the unload point `point` (D-4 steps 1, 2 and 4):
    /// `Some(true)` when the point is within its unload reach (`max_unload_range` from its
    /// edge), `Some(false)` while it is still out of reach and on its way, `None` when it can
    /// never get there (immobile out of reach, or out of task legs).
    ///
    /// A mobile carrier with no task goal sets one at the point, unless the walk it already
    /// took ended in reach: then it holds there until empty. The walk brakes into the point
    /// itself (`walking_goal`'s task arm); arrival clears the goal.
    fn approach_unload_point(
        &mut self,
        id: EntityId,
        spec: &TransportSpec,
        point: SimVec2,
    ) -> Option<bool> {
        let actor = self.entities.get(&id)?;
        let arch = self.catalog.get(actor.unit_type_id).ok()?;
        let reach = spec.max_unload_range.saturating_add(arch.collision_radius);
        let in_reach = within_distance(actor.position, point, i128::from(reach.raw()));
        let mobile = !actor.is_immobile && self.stance_speed_positive(actor, arch);
        if !mobile {
            return in_reach.then_some(true);
        }
        let walked = actor.task.legs > 0;
        if actor.task.goal.is_some() || actor.position == point || (in_reach && walked) {
            return Some(in_reach);
        }
        if actor.task.legs >= crate::economy::MAX_TASK_LEGS {
            return in_reach.then_some(true);
        }
        let goal = self.pursuit_goal(actor, point)?;
        self.set_task_goal(id, goal);
        Some(in_reach)
    }

    /// Sets down the first of `passengers` (load order) that has ground near carrier `id`
    /// (D-A1, D-6); true if one landed. A passenger without ground is skipped for the next.
    fn set_one_passenger_down(
        &mut self,
        carrier: EntityId,
        spec: &TransportSpec,
        passengers: &[EntityId],
    ) -> bool {
        passengers
            .iter()
            .any(|&passenger| self.set_passenger_down(carrier, spec, passenger))
    }

    /// Sets `passenger` down on the legal point nearest carrier `carrier` within the carrier's
    /// edge bound (D-A7); true if it landed. An invariant failure is reported and counts as no
    /// ground.
    fn set_passenger_down(
        &mut self,
        carrier: EntityId,
        spec: &TransportSpec,
        passenger: EntityId,
    ) -> bool {
        let Some((centre, bound)) = self.landing_bound(carrier, spec) else {
            return false;
        };
        let Some(spot) = self.unload_spot(passenger, centre, bound) else {
            return false;
        };
        match self.unload_through_prevalidated(passenger, carrier, spot) {
            Ok(_) => true,
            Err(TransportAdmissionError::Invariant(source)) => {
                self.report_transport_invariant(source);
                false
            }
            Err(_) => false,
        }
    }

    /// Sets down the cargo of every dead carrier whose transport has no `CargoDeath`, before the
    /// reap forms its death groups (plan `2026-12-07-transport-unload-cadence` Amendment 1,
    /// D-A10): dead carriers in ascending id, each one's living passengers in load order, each
    /// on the legal point nearest the carrier within its edge bound (D-A7), placed after the
    /// previous one is committed. A dead structure's footprint stays registered until the reap,
    /// so its passengers land around it. A passenger with no ground dies with the carrier
    /// (Q0195 U-8).
    // PERFORMANCE RATIONALE:
    // Why: Releasing mutates entities, so neither the dead carriers nor their passengers can be
    //      set down while scanning for them.
    // What: Collect the carriers, then each one's passengers, into retained buffers.
    // Trade-off: An O(N) scan per reap for a carrier dying with cargo, rare; no allocation once
    //            the buffers have grown.
    pub(super) fn release_cargo_of_dead_carriers(&mut self) {
        let mut carriers = std::mem::take(&mut self.transport.unloading);
        carriers.clear();
        carriers.extend(
            self.entities
                .values()
                .filter(|entity| !entity.is_alive() && !entity.is_loaded_in_transport())
                .filter(|entity| {
                    self.catalog
                        .get(entity.unit_type_id)
                        .ok()
                        .and_then(|arch| arch.capabilities.transport.as_ref())
                        .is_some_and(|spec| !spec.cargo_death)
                })
                .map(|entity| entity.id),
        );
        let mut passengers = std::mem::take(&mut self.economy.passengers);
        for &carrier in &carriers {
            let Some(spec) = self.transport_spec(carrier) else {
                continue;
            };
            self.collect_passengers_in_load_order(carrier, &mut passengers);
            for &passenger in &passengers {
                self.release_passenger(carrier, &spec, passenger);
            }
        }
        passengers.clear();
        self.economy.passengers = passengers;
        carriers.clear();
        self.transport.unloading = carriers;
    }

    /// Sets the living `passenger` of the dead `carrier` down on the legal point nearest it
    /// within its edge bound, if there is one; an invariant failure is reported.
    fn release_passenger(&mut self, carrier: EntityId, spec: &TransportSpec, passenger: EntityId) {
        let Some((centre, bound)) = self.landing_bound(carrier, spec) else {
            return;
        };
        let Some(spot) = self.unload_spot(passenger, centre, bound) else {
            return;
        };
        if let Err(TransportAdmissionError::Invariant(source)) =
            self.commit_unload(passenger, carrier, spot)
        {
            self.report_transport_invariant(source);
        }
    }

    /// The centre of carrier `carrier` and how far from it a passenger may land: its
    /// `max_unload_range` from the carrier's edge, so plus its radius (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A7; 5.0.14's edge convention, as
    /// the unload reach of `UnloadAt` already is).
    pub(super) fn landing_bound(
        &self,
        carrier: EntityId,
        spec: &TransportSpec,
    ) -> Option<(SimVec2, SimScalar)> {
        let entity = self.entities.get(&carrier)?;
        let radius = self.catalog.get(entity.unit_type_id).ok()?.collision_radius;
        Some((
            entity.position,
            spec.max_unload_range.saturating_add(radius),
        ))
    }

    /// The legal point for `passenger` nearest `centre` (the carrier's position, world units)
    /// within `range` of it (D-5; `range` is the edge bound of Amendment 1, D-A7): `centre` itself if legal, otherwise the nearest legal cell
    /// centre within `range`, ties in ring order ([`ring_perimeter`]) over rings 0 to
    /// ⌈`range`⌉. Legal is what `validate_displacement_destination_prevalidated` accepts.
    // PERFORMANCE RATIONALE:
    // Why: The nearest legal point needs every candidate within reach compared, and a drop
    //      happens at most once per carrier per unload period.
    // What: One pass over the rings keeps the best candidate so far and validates only a cell
    //      nearer than it, with no list built or sorted.
    // Trade-off: At most (2⌈r⌉ + 1)² cells visited, r the edge bound of D-A7: 81 for the
    //      Medivac analogue (3.75), 121 for the Overlord's transport form (4.0) and 169 for a
    //      2.75-radius structure (5.75), once per drop or per passenger of a period-0 drop,
    //      instead of a sorted candidate list that would allocate.
    pub(crate) fn unload_spot(
        &self,
        passenger: EntityId,
        centre: SimVec2,
        range: SimScalar,
    ) -> Option<SimVec2> {
        if self
            .validate_displacement_destination_prevalidated(passenger, centre)
            .is_ok()
        {
            return Some(centre);
        }
        let (x, y) = self.map.world_to_cell(centre).ok()?;
        let (x, y) = (i32::try_from(x).ok()?, i32::try_from(y).ok()?);
        let rings =
            i32::try_from(range.raw().saturating_add(SimScalar::ONE.raw() - 1) >> 32).ok()?;
        let limit = i128::from(range.raw());
        let mut best: Option<((u128, u128), SimVec2)> = None;
        for ring in 0..=rings {
            for (cx, cy) in ring_perimeter(x - ring, x + ring, y - ring, y + ring) {
                let (Ok(cx), Ok(cy)) = (u32::try_from(cx), u32::try_from(cy)) else {
                    continue;
                };
                let spot = Footprint::cell((cx, cy)).centre();
                if !within_distance(centre, spot, limit) {
                    continue;
                }
                let key = squared_distance(centre, spot);
                if best.is_some_and(|(nearest, _)| nearest <= key) {
                    continue;
                }
                if self
                    .validate_displacement_destination_prevalidated(passenger, spot)
                    .is_ok()
                {
                    best = Some((key, spot));
                }
            }
        }
        best.map(|(_, spot)| spot)
    }
}

/// Whether `actor` stands without a task leg and has none left to try.
fn out_of_legs(actor: &Entity) -> bool {
    actor.task.goal.is_none() && actor.task.legs >= crate::economy::MAX_TASK_LEGS
}

/// What one step of an unload order did (plan `2026-12-07-transport-unload-cadence` D-4 to D-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnloadStep {
    /// Nobody is aboard: the order ends.
    Empty,
    /// This many passengers landed (one, or for a period of 0 all with ground), which starts
    /// the period.
    Dropped(usize),
    /// Out of reach on the way, or within the period: nothing to count.
    Waiting,
    /// In reach with the period elapsed, but no passenger had ground: a tick of patience.
    NoGround,
    /// The carrier can never reach the point.
    Unreachable,
}

impl From<TransportInvariant> for GameCommandError {
    fn from(source: TransportInvariant) -> Self {
        Self::Transport(source.into())
    }
}

#[cfg(test)]
mod tests {
    use crate::economy::GameCommandError;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{EntityId, MoverType, PlayerId, SimScalar, SimVec2, TransportSpec};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped archetypes that walk: the units that could ever board.
    fn walkers(world: &crate::SimWorld) -> Vec<sim_types::UnitTypeId> {
        world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && !a.is_immobile_by_default()
                    && a.capabilities.transport.is_none()
            })
            .map(|a| a.unit_type_id)
            .collect()
    }

    /// Plan `2026-12-09-bunker-garrison` P-2, D-2 (B-64): a passenger fills exactly its
    /// archetype's `cargo_size` slots, whatever its supply cost, for every shipped walker.
    #[test]
    fn passenger_slots_are_the_archetypes_cargo_size() -> TestResult {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 5);
        let kinds = walkers(&world);
        assert!(!kinds.is_empty(), "the shipped catalog has walkers");
        for (index, kind) in kinds.into_iter().enumerate() {
            let column = f32::from(u8::try_from(index % 12)?);
            let row = f32::from(u8::try_from(index / 12)?);
            let id = world.spawn_unit(kind, PlayerId(0), v(4.0 + 4.0 * column, 4.0 + 4.0 * row))?;
            let size = world.catalog.get(kind)?.cargo_size;
            assert_eq!(world.passenger_slots(id), size, "{kind:?}");
        }
        assert_eq!(
            world.passenger_slots(EntityId(u32::MAX)),
            0,
            "a missing entity"
        );
        Ok(())
    }

    /// Plan `2026-12-09-bunker-garrison` P-2, D-2: a walker of `cargo_size` 0 is refused
    /// `NotCargo` by every carrier, after the passenger list (a carrier whose list leaves it out
    /// says `PassengerNotAccepted`) and before the size rule (a carrier whose largest passenger is
    /// smaller than every size still says `NotCargo`); one of size 1 or more passes the rule.
    #[test]
    fn a_unit_of_cargo_size_zero_is_not_cargo() -> TestResult {
        let (mut world, carrier, aboard, spec) = loaded_carrier(v(12.0, 12.0))?;
        let kinds = walkers(&world);
        let not_cargo = kinds
            .iter()
            .copied()
            .find(|&kind| world.catalog.get(kind).is_ok_and(|a| a.cargo_size == 0))
            .ok_or("the shipped catalog has a walker that is no cargo")?;
        let stranger = world.spawn_unit(not_cargo, PlayerId(0), v(6.0, 6.0))?;
        assert_eq!(
            world.passenger_refusal(carrier, &spec, stranger),
            Some(GameCommandError::NotCargo {
                carrier,
                passenger: stranger
            })
        );
        assert_eq!(world.passenger_refusal(carrier, &spec, aboard), None);
        let mut tiny = spec.clone();
        tiny.max_cargo_size = 0;
        assert_eq!(
            world.passenger_refusal(carrier, &tiny, stranger),
            Some(GameCommandError::NotCargo {
                carrier,
                passenger: stranger
            }),
            "the cargo rule comes before the size rule"
        );
        let other = kinds
            .iter()
            .copied()
            .find(|&kind| kind != not_cargo)
            .ok_or("a second walker")?;
        let mut listed = spec;
        listed.passenger_types = std::sync::Arc::from([other]);
        assert_eq!(
            world.passenger_refusal(carrier, &listed, stranger),
            Some(GameCommandError::PassengerNotAccepted {
                carrier,
                passenger: stranger
            }),
            "the passenger list comes before the cargo rule"
        );
        Ok(())
    }

    fn v(x: f32, y: f32) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// A point is moved per axis to the radius inside each edge, a point inside stays, and a
    /// map narrower than the body puts it on the middle line.
    #[test]
    fn clamp_into_map_keeps_a_body_inside_every_edge() -> TestResult {
        let map = GameMap::new(20, 3, MapCell::default_ground(CliffLevel(0)))?;
        let world = crate::test_support::world(map, 5);
        let radius = SimScalar::from_num(2);
        assert_eq!(world.clamp_into_map(v(-3.0, 1.0), radius), v(2.0, 1.5));
        assert_eq!(world.clamp_into_map(v(25.0, 1.0), radius), v(18.0, 1.5));
        let one = SimScalar::ONE;
        assert_eq!(world.clamp_into_map(v(7.25, 1.0), one), v(7.25, 1.0));
        assert_eq!(world.clamp_into_map(v(19.5, 2.5), one), v(19.0, 2.0));
        Ok(())
    }

    /// A world with an air carrier at `carrier_at` holding one walker; the carrier, the walker
    /// and the spec.
    fn loaded_carrier(
        carrier_at: SimVec2,
    ) -> Result<(crate::SimWorld, EntityId, EntityId, TransportSpec), Box<dyn std::error::Error>>
    {
        let map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 5);
        let find = |world: &crate::SimWorld, wanted: &dyn Fn(&crate::UnitArchetype) -> bool| {
            world
                .catalog
                .archetypes()
                .find(|a| wanted(a))
                .map(|a| a.unit_type_id)
                .ok_or("the shipped catalog has the role")
        };
        let carrier_type = find(&world, &|a| {
            a.capabilities.transport.is_some() && a.default_locomotion.mover_type == MoverType::Air
        })?;
        let walker_type = find(&world, &|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.default_locomotion.max_speed > SimScalar::ZERO
                && !a.is_immobile_by_default()
                && a.capabilities.transport.is_none()
                && a.collision_radius <= SimScalar::HALF
        })?;
        let carrier = world.spawn_unit(carrier_type, PlayerId(0), carrier_at)?;
        let walker = world.spawn_unit(walker_type, PlayerId(0), v(2.5, 2.5))?;
        world.try_load_unit_into_transport(walker, carrier)?;
        let spec = world.transport_spec(carrier).ok_or("a spec")?;
        Ok((world, carrier, walker, spec))
    }

    /// Plan `2026-12-07-transport-unload-cadence` P-5, D-5: on open ground the spot is the
    /// carrier's own position, even off a cell centre.
    #[test]
    fn unload_spot_is_the_carriers_position_on_open_ground() -> TestResult {
        let centre = v(10.9, 10.2);
        let (world, _, walker, spec) = loaded_carrier(centre)?;
        assert_eq!(
            world.unload_spot(walker, centre, spec.max_unload_range),
            Some(centre)
        );
        Ok(())
    }

    /// Plan P-5, D-5: with the carrier's position taken, the spot is the nearest legal cell
    /// centre, not the first legal one of the ring order; and a reach too short for any legal
    /// centre finds none.
    #[test]
    fn unload_spot_is_the_nearest_legal_cell_centre() -> TestResult {
        let centre = v(10.9, 10.5);
        let (mut world, _, walker, spec) = loaded_carrier(centre)?;
        let kind = world.entities[&walker].unit_type_id;
        world.spawn_unit(kind, PlayerId(0), centre)?;
        let spot = world
            .unload_spot(walker, centre, spec.max_unload_range)
            .ok_or("a spot")?;
        // (10.5, 10.5) and (11.5, 10.5) overlap the body at the centre; the next nearest are
        // (10.5, 9.5) and (10.5, 11.5), 1.077 away, nearer than any corner of the ring (1.166).
        assert!(
            spot == v(10.5, 9.5) || spot == v(10.5, 11.5),
            "the nearest legal centre: {spot:?}"
        );
        let short = SimScalar::from_num(1);
        assert_eq!(world.unload_spot(walker, centre, short), None);
        Ok(())
    }

    /// A flyer's pursuit goal is the target's point clamped into its domain; a walker's is the
    /// target's free cell centre, never the raw point.
    #[test]
    fn pursuit_goal_depends_on_the_pursuer_layer() -> TestResult {
        let map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 5);
        let kind = |world: &crate::SimWorld, mover| {
            world
                .catalog
                .archetypes()
                .find(|a| {
                    a.default_locomotion.mover_type == mover
                        && a.default_locomotion.max_speed > SimScalar::ZERO
                })
                .map(|a| (a.unit_type_id, a.default_locomotion.terrain_radius))
                .ok_or("the shipped catalog has a mobile unit of each layer")
        };
        let (flyer, terrain) = kind(&world, MoverType::Air)?;
        let (walker, _) = kind(&world, MoverType::Ground)?;
        let flyer = world.spawn_unit(flyer, PlayerId(0), v(12.0, 12.0))?;
        let walker = world.spawn_unit(walker, PlayerId(0), v(14.0, 12.0))?;
        let edge = v(0.25, 6.7);
        let flown = world.pursuit_goal(&world.entities[&flyer], edge);
        assert_eq!(flown, Some(SimVec2::new(terrain, edge.y)));
        let walked = world.pursuit_goal(&world.entities[&walker], edge);
        assert_eq!(walked, Some(v(0.5, 6.5)));
        Ok(())
    }
}
