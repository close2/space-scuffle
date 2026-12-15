//! The merge of two units into one: the command, the approach, the contact and the forming
//! countdown (plan `2026-12-15-hellbat-archon-battlecruiser` D-4, D-5; 5.0.14 `CAbilMerge`, the
//! templars' Archon Warp).
//!
//! # Responsibility
//! Owns [`SimWorld::admit_merge`], the instant `UnitOrder::Merge` command, and
//! [`SimWorld::update_merges`], the tick's merge phase:
//! - **Command.** With a partner (5.0.14 `WithTarget`) the first selected unit that may merge
//!   with it is paired with it; without one (`SelectedUnits`) the selected units that may merge
//!   are paired by least centre distance, the lower ids first on a tie, and a unit left over
//!   keeps its orders (Q0228 U-65 (a)). Each half of a pair takes an ordinary `Follow` of the
//!   other (queued behind its orders with Shift) and records its partner in
//!   `Entity::merge_with`. No movement rule is added: the pair walk together as followers do
//!   (D-5, S-R4).
//! - **Cancel.** A command that replaces a half's orders clears its `merge_with`
//!   ([`SimWorld::cancel_merge_halves`], called as the command is routed); in the next merge phase
//!   its partner, no longer named back, ends its half too and drops its follow of it.
//! - **Contact.** In the merge phase, after movement, each pair whose halves name each other and
//!   whose bodies touch (centre distance at most the radius sum plus the movement rules'
//!   arrival touch margin, the follow's own rest rule) merges: both leave the world without a
//!   death, releasing their supply, and a unit of the merged archetype appears at their midpoint
//!   (Q0228 U-66 (a)) with full vitals (A6 `VitalStartFactor 1`, U-67 (a)), facing the lower id's
//!   facing, its supply taken in the same commit. It forms for `MergeSpec::ticks`: not completed,
//!   immobile and unpushable, damageable, taking no order, as a unit warping in does; at zero or
//!   below it completes and is an ordinary idle unit. Nothing cancels a forming unit (A6
//!   `Cancelable 0`).
//!
//! # How it fits
//! `economy::admit_game_command` routes the command here; `world::commands` calls
//! [`SimWorld::cancel_merge_halves`] for every routed command; `SimWorld::step_into` runs
//! [`SimWorld::update_merges`] after collisions are resolved and before weapons fire. The merge
//! specs are catalog data checked by `catalog/merges.rs`.
//!
//! # Invariants
//! - The admission writes nothing until every pair is chosen, so a refusal leaves the world as
//!   it was.
//! - Pairs are processed in ascending id order, so the result does not depend on map order.
//! - A merge never changes a player's supply used: validation makes the merged unit's supply
//!   equal the pair's, and the spawn releases the pair's captured supply as it takes its own.
//! - No code names a unit: every rule reads the archetype's `MergeSpec` (charter §3.3).

use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::movement::tuning::ARRIVAL_TOUCH_MARGIN;
use crate::production::ProductionInvariant;
use crate::SimWorld;
use sim_types::{EntityId, FollowKind, MergeSpec, PlayerId, SimScalar, SimVec2, UnitOrder};
use thiserror::Error;

/// A unit's merge state (plan `2026-12-15-hellbat-archon-battlecruiser` D-5), held on the
/// entity. Hashed (schema 94).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeState {
    /// The partner this unit walks to merge with: set on both units of a pair by the merge
    /// command, each naming the other, while each follows the other; cleared when either half's
    /// order is replaced (the pair's mutual cancellation) and when the pair merges.
    pub with: Option<EntityId>,
    /// The exact ticks the merged unit has left to form (5.0.14 `CAbilMerge` `Info` `Time`): set
    /// when a merge creates the unit, on a unit spawned not completed, immobile and unpushable;
    /// counted down once per update and cleared at zero or below, when the unit completes.
    /// While it is set the unit is damageable but neither acts nor takes an order.
    pub remaining: Option<SimScalar>,
}

/// Why a merge command changed nothing (plan `2026-12-15-hellbat-archon-battlecruiser` D-5),
/// wrapped by `GameCommandError::Merge`. Selection refusals (missing, foreign, dead or carried
/// recipients) are the game command's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MergeAdmissionError {
    /// No selected unit may merge now with a partner: none has a merge, none is free (completed,
    /// not morphing, warping, forming or already merging), or none lists another's archetype.
    #[error("no selected unit can merge")]
    NoEligiblePair,
    /// The named partner may not merge with any selected unit.
    #[error("{0:?} cannot merge with the selection")]
    IneligiblePartner(EntityId),
}

impl SimWorld {
    /// Admits `UnitOrder::Merge { partner }` from `player` for `recipients` (D-5): the pairs as the
    /// module docs say, each half given a `Follow` of the other, queued when `queue`.
    ///
    /// # Errors
    /// The selection's own refusals; [`MergeAdmissionError`] when no pair forms; `Invariant` for
    /// corrupt state. A refusal changes nothing.
    pub(crate) fn admit_merge(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        partner: Option<EntityId>,
        queue: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let pairs = match partner {
            Some(partner) => {
                if self.merge_spec_of(player, partner).is_none() {
                    return Err(MergeAdmissionError::IneligiblePartner(partner).into());
                }
                let half = recipients
                    .iter()
                    .copied()
                    .find(|&id| id != partner && self.may_pair(player, id, partner))
                    .ok_or(MergeAdmissionError::IneligiblePartner(partner))?;
                vec![(half.min(partner), half.max(partner))]
            }
            None => self.pair_selection(player, recipients),
        };
        if pairs.is_empty() {
            return Err(MergeAdmissionError::NoEligiblePair.into());
        }
        for &(first, second) in &pairs {
            self.begin_merge_half(player, first, second, queue)?;
            self.begin_merge_half(player, second, first, queue)?;
        }
        Ok(GameCommandReceipt::Accepted {
            recipients: pairs.len() * 2,
        })
    }

    /// The merge spec of `id` when it may start a merge for `player` now: a live, completed unit
    /// of `player`'s, counted on its own supply, neither carried, morphing, warping in, forming
    /// from a merge nor already merging, whose archetype merges.
    fn merge_spec_of(&self, player: PlayerId, id: EntityId) -> Option<&MergeSpec> {
        let entity = self.entities.get(&id)?;
        let free = entity.is_alive()
            && entity.owner == player
            && entity.supply_owner() == player
            && entity.is_completed
            && !entity.is_loaded_in_transport()
            && !entity.is_morphing()
            && !entity.is_warping()
            && entity.merge.remaining.is_none()
            && entity.merge.with.is_none();
        if !free {
            return None;
        }
        self.catalog
            .get(entity.unit_type_id)
            .ok()?
            .capabilities
            .merge
            .as_ref()
    }

    /// Whether `a` and `b` may merge as a pair for `player` now: both free (see
    /// [`Self::merge_spec_of`]), distinct, each listing the other's archetype among its partners,
    /// both naming the same merged archetype.
    fn may_pair(&self, player: PlayerId, a: EntityId, b: EntityId) -> bool {
        if a == b {
            return false;
        }
        let (Some(spec_a), Some(spec_b)) =
            (self.merge_spec_of(player, a), self.merge_spec_of(player, b))
        else {
            return false;
        };
        let slug_of = |id: EntityId| {
            self.entities
                .get(&id)
                .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
                .map(|arch| arch.slug.as_str())
        };
        let (Some(slug_a), Some(slug_b)) = (slug_of(a), slug_of(b)) else {
            return false;
        };
        spec_a.into == spec_b.into
            && spec_a.partners.iter().any(|name| name == slug_b)
            && spec_b.partners.iter().any(|name| name == slug_a)
    }

    /// Pairs the selected units that may merge (Q0228 U-65 (a)): every eligible pair ranked by
    /// centre distance, then the lower id, then the higher; taken greedily while both halves are
    /// free. Each pair is returned lower id first.
    // PERFORMANCE RATIONALE:
    // Why: The least-distance pairing must compare every eligible pair of the selection.
    // What: A sorted list of all eligible pairs, taken greedily; O(n² log n) for n selected
    //       units, once per command.
    // Trade-off: A command of a whole army costs a quadratic sort once, outside the tick's
    //            steady state; a selection is at most a few hundred units.
    fn pair_selection(
        &self,
        player: PlayerId,
        recipients: &[EntityId],
    ) -> Vec<(EntityId, EntityId)> {
        let mut units: Vec<EntityId> = recipients
            .iter()
            .copied()
            .filter(|&id| self.merge_spec_of(player, id).is_some())
            .collect();
        units.sort_unstable();
        units.dedup();
        let mut candidates: Vec<(SimScalar, EntityId, EntityId)> = Vec::new();
        for (index, &a) in units.iter().enumerate() {
            for &b in &units[index + 1..] {
                if !self.may_pair(player, a, b) {
                    continue;
                }
                let (Some(pa), Some(pb)) = (self.entities.get(&a), self.entities.get(&b)) else {
                    continue;
                };
                let offset = pa.position - pb.position;
                let squared = offset
                    .x
                    .saturating_mul(offset.x)
                    .saturating_add(offset.y.saturating_mul(offset.y));
                candidates.push((squared, a, b));
            }
        }
        candidates.sort_unstable();
        let mut taken: Vec<EntityId> = Vec::new();
        let mut pairs = Vec::new();
        for (_, a, b) in candidates {
            if taken.contains(&a) || taken.contains(&b) {
                continue;
            }
            taken.push(a);
            taken.push(b);
            pairs.push((a, b));
        }
        pairs
    }

    /// Gives `half` a `Follow` of `partner` (queued when `queue`) and records the partner.
    ///
    /// # Errors
    /// `Invariant` when the follow's admission refuses a unit this command found free.
    fn begin_merge_half(
        &mut self,
        player: PlayerId,
        half: EntityId,
        partner: EntityId,
        queue: bool,
    ) -> Result<(), GameCommandError> {
        self.issue_follow_prevalidated(player, &[half], partner, FollowKind::Move, queue)
            .map_err(|_| ProductionInvariant::EntityState {
                entity: half,
                reason: "a free merging unit refused its follow",
            })?;
        if let Some(entity) = self.entities.get_mut(&half) {
            entity.merge.with = Some(partner);
        }
        Ok(())
    }

    /// Clears the merge of every recipient of a command whose order replaces the recipient's own
    /// orders (D-5: any new order cancels its half; its partner ends its half in the next merge
    /// phase). A queued order, or one that leaves a unit's orders alone, cancels nothing.
    pub(crate) fn cancel_merge_halves(
        &mut self,
        recipients: &[EntityId],
        order: &UnitOrder,
        queue: bool,
    ) {
        if queue || !Self::replaces_orders(order) {
            return;
        }
        for id in recipients {
            if let Some(entity) = self.entities.get_mut(id) {
                entity.merge.with = None;
            }
        }
    }

    /// Whether a non-queued `order` replaces the orders of the unit it is given to.
    pub(crate) const fn replaces_orders(order: &UnitOrder) -> bool {
        matches!(
            order,
            UnitOrder::Move { .. }
                | UnitOrder::AttackMove { .. }
                | UnitOrder::Follow { .. }
                | UnitOrder::Stop
                | UnitOrder::HoldPosition
                | UnitOrder::AttackTarget { .. }
                | UnitOrder::CastAbility { .. }
                | UnitOrder::SwitchMode { .. }
                | UnitOrder::Build { .. }
                | UnitOrder::Construct { .. }
                | UnitOrder::Harvest { .. }
                | UnitOrder::ReturnCargo
                | UnitOrder::Load { .. }
                | UnitOrder::Morph { .. }
        )
    }

    /// The tick's merge phase (see the module docs): the forming units count down, a half whose
    /// partner no longer names it back ends, and touching pairs merge, in ascending id order.
    pub(crate) fn update_merges(&mut self) {
        let mut ended: Vec<(EntityId, EntityId)> = Vec::new();
        let mut contacts: Vec<(EntityId, EntityId)> = Vec::new();
        let mut any = false;
        for entity in self.entities.values() {
            let Some(partner) = entity.merge.with else {
                any |= entity.merge.remaining.is_some();
                continue;
            };
            any = true;
            let other = self.entities.get(&partner);
            let mutual = other
                .is_some_and(|other| other.is_alive() && other.merge.with == Some(entity.id))
                && entity.is_alive();
            if !mutual {
                ended.push((entity.id, partner));
            } else if entity.id < partner
                && other.is_some_and(|other| self.bodies_touch(entity, other))
            {
                contacts.push((entity.id, partner));
            }
        }
        if !any {
            return;
        }
        self.count_down_forming();
        for (half, partner) in ended {
            self.end_merge_half(half, partner);
        }
        for (first, second) in contacts {
            if let Err(error) = self.merge_pair(first, second) {
                self.report_production_failure(error);
            }
        }
    }

    /// Whether the bodies of `a` and `b` touch: their centres at most their collision radii plus
    /// the arrival touch margin apart, the rule a follower rests by (plan
    /// `2026-11-26-follow-order` D-4).
    fn bodies_touch(&self, a: &crate::entity::Entity, b: &crate::entity::Entity) -> bool {
        let radius = |entity: &crate::entity::Entity| {
            self.catalog
                .get(entity.unit_type_id)
                .map_or(SimScalar::ZERO, |arch| arch.collision_radius)
        };
        let reach = radius(a)
            .saturating_add(radius(b))
            .saturating_add(ARRIVAL_TOUCH_MARGIN);
        let offset = a.position - b.position;
        let squared = offset
            .x
            .saturating_mul(offset.x)
            .saturating_add(offset.y.saturating_mul(offset.y));
        squared <= reach.saturating_mul(reach)
    }

    /// Counts every forming unit down by one tick and completes each that reaches zero or below.
    fn count_down_forming(&mut self) {
        let catalog = &self.catalog;
        for entity in self.entities.values_mut() {
            let Some(remaining) = entity.merge.remaining else {
                continue;
            };
            let left = remaining - SimScalar::ONE;
            if left > SimScalar::ZERO {
                entity.merge.remaining = Some(left);
                continue;
            }
            entity.merge.remaining = None;
            entity.is_completed = true;
            let immobile = catalog
                .get(entity.unit_type_id)
                .is_ok_and(crate::catalog::UnitArchetype::is_immobile_by_default);
            entity.is_immobile = immobile;
            entity.unpushable = immobile;
        }
    }

    /// Ends `half`'s merge: its partner record and its follow of `partner`, wherever it is queued.
    fn end_merge_half(&mut self, half: EntityId, partner: EntityId) {
        let Some(entity) = self.entities.get_mut(&half) else {
            return;
        };
        entity.merge.with = None;
        let follows = |order: &UnitOrder| matches!(order, UnitOrder::Follow { target, .. } if *target == partner);
        let was_front = entity.order_queue.front().is_some_and(follows);
        entity.order_queue.retain(|order| !follows(order));
        if was_front {
            entity.movement.restart();
        }
    }

    /// Merges the touching pair `first` < `second` (D-5 contact): both leave without a death and
    /// the merged unit appears at their midpoint, forming. Atomic: a failure changes nothing.
    ///
    /// # Errors
    /// [`ProductionInvariant`] for a pair or spec that vanished, or an unrepresentable spawn.
    fn merge_pair(&mut self, first: EntityId, second: EntityId) -> Result<(), ProductionInvariant> {
        let state = |reason| ProductionInvariant::EntityState {
            entity: first,
            reason,
        };
        let a = self
            .entities
            .get(&first)
            .ok_or_else(|| state("a merging unit disappeared"))?;
        let b = self
            .entities
            .get(&second)
            .ok_or_else(|| state("a merging partner disappeared"))?;
        let spec = self
            .catalog
            .get(a.unit_type_id)
            .ok()
            .and_then(|arch| arch.capabilities.merge.clone())
            .ok_or_else(|| state("a merging unit's archetype has no merge"))?;
        let into_type = self
            .catalog
            .id_by_slug(&spec.into)
            .ok_or_else(|| state("a merge names no archetype"))?;
        let owner = a.owner;
        let heading = a.heading;
        let midpoint = SimVec2::new(
            (a.position.x + b.position.x) * SimScalar::HALF,
            (a.position.y + b.position.y) * SimScalar::HALF,
        );
        let released = a
            .captured_supply_used
            .checked_add(b.captured_supply_used)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "merge supply",
            })?;
        let mut prepared = self.prepare_spawn(into_type, owner, midpoint, released)?;
        let shields = self
            .catalog
            .get(into_type)
            .map_or(SimScalar::ZERO, |arch| arch.max_shields);
        let unit = &mut prepared.entity;
        unit.heading = heading;
        unit.turret_angle = heading;
        unit.hp = unit.max_hp;
        unit.shields = shields;
        unit.is_completed = false;
        unit.is_immobile = true;
        unit.unpushable = true;
        unit.merge.remaining = Some(spec.ticks);
        // Every fallible step is done: the pair leave without a death and the merged unit takes
        // their place in one commit.
        self.entities.remove(&first);
        self.entities.remove(&second);
        if !self.tracked_targets.is_empty() {
            let entities = &self.entities;
            self.tracked_targets
                .retain_units(|unit| entities.contains_key(&unit));
        }
        let into = self.commit_spawn(prepared);
        self.presentation.record_merge(sim_types::MergedView {
            owner,
            sources: [first, second],
            into,
        });
        Ok(())
    }
}
