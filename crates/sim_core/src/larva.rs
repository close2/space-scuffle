//! Larva: the hatchery's spawn timers, the Queen's injects and the larva's own life (plan
//! `2026-12-02-morphs-larva-warpin-power` D-8, D-10, D-14, §11; `StarCraft` II 5.0.14
//! `SpawnLarva`, `QueenSpawnLarvaTimer`, `LarvaWander`, `DeathOffCreep`).
//!
//! # Responsibility
//! Owns the hashed larva state and the larva phase:
//! - [`LarvaState`], on every entity whose archetype spawns larva (a [`sim_types::LarvaSpec`]):
//!   the natural spawn's accumulator, the queued injects, the larva waiting for release with the
//!   release accumulator, and the structure's standing larva in spawn order.
//! - [`LarvaLink`], on every larva (and on the egg a larva became): the structure that spawned it,
//!   where it was spawned (the wander's leash centre) and the wander's accumulator.
//! - The larva phase ([`SimWorld::update_larva`]): each completed spawner, in `EntityId` order,
//!   forgets larva that no longer stand, runs its natural spawn (one larva each period while
//!   fewer than the cap stand; the accumulator stands while the cap is reached), counts its front
//!   inject down (at expiry its larva wait for release, and the next queued inject starts after
//!   the stack gap), and releases one waiting larva each release period while fewer than the
//!   limit stand (one that would pass the limit is lost). Then every larva body, in `EntityId`
//!   order, dies off creep and wanders ([`wander`]).
//! - The inject effect ([`SimWorld::queue_larva_inject`]) and the setup spawn
//!   ([`SimWorld::spawn_larva`]).
//!
//! Eggs are morphs of the larva (the larva row's morphs with a hatch range): their admission and
//! hatching live in `crate::production` with the other morphs.
//!
//! # How it fits
//! `SimWorld::step_into` runs the phase after production and creep and before unit tasks (plan
//! §5: "larva spawn and release after production, before movement"), so a larva spawned or
//! told to wander moves in the same tick's movement phase, and the off-creep test reads the
//! tick's final creep. Larva are created through the production spawn transaction and placed by
//! the shared placement search (`SimWorld::spawn_place`); their walks are ordinary `Move` orders
//! admitted by movement admission, so no steering rule names a larva. Only the wander draws from
//! the world's generator, and only for larva (plan §5).
//!
//! # Invariants
//! - Accumulators are exact: one tick is added (or taken) per tick, and a period's excess carries
//!   into the next, as the statuses do.
//! - A spawner's list holds the larva it spawned, in spawn order, until the larva dies or becomes
//!   an egg; it is pruned at the start of the spawner's step, so a pruned list is exactly the
//!   spawner's standing larva.
//! - Nothing here names a unit or a structure: every rule reads the specs on the archetypes
//!   (charter §3.3).

mod wander;

pub(crate) use wander::hold_to_creep;

use crate::base_side::BaseSide;
use crate::production::ProductionInvariant;
use crate::world::spawns::SpawnOccupancy;
use crate::SimWorld;
use sim_types::{EntityId, SimScalar, SimVec2, UnitTypeId};

/// One inject queued on a spawner (5.0.14 `QueenSpawnLarvaTimer` and, for every inject behind
/// the running one, a `QueenSpawnLarvaHiddenStack` stack; plan D-10). Hashed with the spawner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedInject {
    /// Larva released when the inject expires.
    pub count: u8,
    /// Exact ticks left: counted down only while the inject is the front one; it expires on
    /// the update that brings it to zero or below, and the excess carries into the next.
    pub remaining: SimScalar,
}

/// A larva spawner's state (plan `2026-12-02-morphs-larva-warpin-power` D-8, D-10), on every
/// entity whose archetype has a [`sim_types::LarvaSpec`]. Hashed with the entity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LarvaState {
    /// Exact ticks accumulated towards the next natural spawn; it stands while the cap is
    /// reached.
    pub spawn_progress: SimScalar,
    /// The queued injects, the running one first.
    pub injects: Vec<QueuedInject>,
    /// Larva waiting to be released after an inject expired.
    pub pending_release: u16,
    /// Exact ticks accumulated towards the next release; zero while nothing waits.
    pub release_progress: SimScalar,
    /// The spawner's larva, in spawn order; pruned of larva that no longer stand at the start
    /// of each of the spawner's steps.
    pub larva: Vec<EntityId>,
}

/// A larva's link to its spawner (plan D-8, D-14), on every larva and on the egg a larva
/// became. Hashed with the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LarvaLink {
    /// The structure that spawned the larva; it may since have died (its larva stay, D-8).
    pub spawner: EntityId,
    /// Where the larva was spawned: the centre of its wander's leash, world units.
    pub anchor: SimVec2,
    /// Exact ticks left until the larva's next wander draw.
    pub wander_remaining: SimScalar,
}

/// What one larva phase did, for benchmarks and diagnostics; derived, never hashed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LarvaPhaseStats {
    /// Spawners stepped.
    pub spawners: u32,
    /// Larva bodies stepped.
    pub bodies: u32,
    /// Larva spawned by the natural timer.
    pub spawned: u32,
    /// Larva released after an inject.
    pub released: u32,
    /// Released larva lost to the limit.
    pub lost: u32,
    /// Larva that started a wander walk.
    pub walked: u32,
    /// Larva that died off creep.
    pub died_off_creep: u32,
}

/// The larva phase's retained scratch lists and its statistics; never hashed.
#[derive(Debug, Default)]
pub(crate) struct LarvaScratch {
    /// The spawners of this phase, in entity order.
    spawners: Vec<EntityId>,
    /// The larva bodies of this phase, in entity order.
    bodies: Vec<EntityId>,
    /// What the latest phase did.
    stats: LarvaPhaseStats,
}

/// What one spawner's timers decided on one tick.
#[derive(Debug, Clone, Copy, Default)]
struct SpawnerStep {
    /// A natural spawn is due.
    natural: bool,
    /// A release is due.
    release: bool,
}

impl LarvaState {
    /// Advances the timers by one tick with `standing` larva standing (plan D-8, D-10): the
    /// natural accumulator while fewer than `cap` stand, the front inject, and the release
    /// accumulator while larva wait. The natural spawn alone runs at the spawner's production
    /// `rate` (5.0.14 `RateMultiplierArray` `Spawn`): an inject is a behaviour's own duration.
    fn advance(
        &mut self,
        spec: &sim_types::LarvaSpec,
        standing: usize,
        rate: SimScalar,
    ) -> SpawnerStep {
        let mut step = SpawnerStep::default();
        if standing < usize::from(spec.natural_cap) {
            self.spawn_progress += rate;
            if self.spawn_progress >= spec.period_ticks {
                self.spawn_progress -= spec.period_ticks;
                step.natural = true;
            }
        }
        if let Some(front) = self.injects.first_mut() {
            front.remaining -= SimScalar::ONE;
            if front.remaining <= SimScalar::ZERO {
                let expired = self.injects.remove(0);
                self.pending_release = self
                    .pending_release
                    .saturating_add(u16::from(expired.count));
                // The excess carries into the next inject, which starts now.
                if let Some(next) = self.injects.first_mut() {
                    next.remaining += expired.remaining;
                }
            }
        }
        if self.pending_release > 0 {
            self.release_progress += SimScalar::ONE;
            if self.release_progress >= spec.release_ticks {
                self.release_progress -= spec.release_ticks;
                self.pending_release -= 1;
                step.release = true;
            }
        } else {
            self.release_progress = SimScalar::ZERO;
        }
        step
    }

    /// Queues an inject of `count` larva after `delay` exact ticks; behind a running inject it
    /// waits `gap` ticks more (plan D-10).
    pub(crate) fn queue_inject(&mut self, count: u8, delay: SimScalar, gap: SimScalar) {
        let remaining = if self.injects.is_empty() {
            delay
        } else {
            delay + gap
        };
        self.injects.push(QueuedInject { count, remaining });
    }
}

impl SimWorld {
    /// The larva phase (plan D-8, D-10, D-14): every completed spawner's timers and spawns, then
    /// every larva body's creep test and wander, each in `EntityId` order.
    pub(crate) fn update_larva(&mut self) {
        self.larva_scratch.stats = LarvaPhaseStats::default();
        if !self.catalog.has_larva() {
            return;
        }
        self.step_spawners();
        self.step_larva_bodies();
    }

    /// What the latest larva phase did (derived; never hashed).
    #[must_use]
    pub const fn larva_phase_stats(&self) -> LarvaPhaseStats {
        self.larva_scratch.stats
    }

    // PERFORMANCE RATIONALE:
    // Why: Each spawner's step needs the whole world (it prunes against other entities and
    //      spawns larva), so the walk cannot hold the entity map borrowed.
    // What: The spawner ids are gathered into a retained list in one pass, then stepped by id.
    // Trade-off: One pass over the entity map per tick and a list that grows to its high-water
    //            mark, instead of a registry of spawners that every spawn and death would keep.
    fn step_spawners(&mut self) {
        let mut spawners = std::mem::take(&mut self.larva_scratch.spawners);
        spawners.clear();
        spawners.extend(
            self.entities
                .values()
                .filter(|e| e.larva.is_some() && e.is_alive() && e.is_completed)
                .map(|e| e.id),
        );
        for &spawner in &spawners {
            if let Err(error) = self.step_spawner(spawner) {
                self.report_production_failure(error);
            }
        }
        self.larva_scratch.stats.spawners = u32::try_from(spawners.len()).unwrap_or(u32::MAX);
        self.larva_scratch.spawners = spawners;
    }

    /// One spawner's step: prune, advance the timers, spawn what is due.
    fn step_spawner(&mut self, spawner: EntityId) -> Result<(), ProductionInvariant> {
        let Some((larva_type, limit)) = self.spawner_spec(spawner)? else {
            return Ok(());
        };
        let standing = self.prune_larva(spawner, larva_type);
        let catalog = &self.catalog;
        let Some(entity) = self.entities.get_mut(&spawner) else {
            return Ok(());
        };
        let rate = entity.status_modifiers().production_rate_factor;
        let (Some(state), Ok(arch)) = (entity.larva.as_mut(), catalog.get(entity.unit_type_id))
        else {
            return Ok(());
        };
        let Some(spec) = arch.capabilities.larva.as_ref() else {
            return Ok(());
        };
        let step = state.advance(spec, standing, rate);
        if step.natural && self.spawn_larva_now(spawner)?.is_some() {
            self.larva_scratch.stats.spawned += 1;
        }
        if step.release {
            let standing = self.standing_count(spawner);
            if standing < usize::from(limit) && self.spawn_larva_now(spawner)?.is_some() {
                self.larva_scratch.stats.released += 1;
            } else {
                self.larva_scratch.stats.lost += 1;
            }
        }
        Ok(())
    }

    /// The larva type and limit of `spawner`'s archetype, or `None` when it spawns none (an
    /// archetype switch to a row without the capability keeps no state).
    fn spawner_spec(
        &self,
        spawner: EntityId,
    ) -> Result<Option<(UnitTypeId, u8)>, ProductionInvariant> {
        let Some(entity) = self.entities.get(&spawner) else {
            return Ok(None);
        };
        let arch = self.catalog.get(entity.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: spawner,
                unit_type: entity.unit_type_id,
            }
        })?;
        Ok(arch
            .capabilities
            .larva
            .as_ref()
            .map(|spec| (spec.larva, spec.limit)))
    }

    /// Drops from `spawner`'s list every larva that no longer stands (dead, gone, an egg, or no
    /// longer a larva of `larva_type` linked to it) and returns how many stand.
    fn prune_larva(&mut self, spawner: EntityId, larva_type: UnitTypeId) -> usize {
        let Some(mut list) = self
            .entities
            .get_mut(&spawner)
            .and_then(|e| e.larva.as_mut())
            .map(|state| std::mem::take(&mut state.larva))
        else {
            return 0;
        };
        list.retain(|&id| self.is_standing_larva(id, spawner, larva_type));
        let standing = list.len();
        if let Some(state) = self
            .entities
            .get_mut(&spawner)
            .and_then(|e| e.larva.as_mut())
        {
            state.larva = list;
        }
        standing
    }

    /// Whether `id` is a living, unmorphing larva of `larva_type` linked to `spawner`.
    fn is_standing_larva(&self, id: EntityId, spawner: EntityId, larva_type: UnitTypeId) -> bool {
        self.entities.get(&id).is_some_and(|larva| {
            larva.is_alive()
                && !larva.is_morphing()
                && larva.unit_type_id == larva_type
                && larva.larva_of.is_some_and(|link| link.spawner == spawner)
        })
    }

    /// How many larva of `spawner`'s list stand now (the list may hold larva that became eggs
    /// earlier in the same tick).
    pub(crate) fn standing_count(&self, spawner: EntityId) -> usize {
        let Some((entity, Ok(arch))) = self
            .entities
            .get(&spawner)
            .map(|e| (e, self.catalog.get(e.unit_type_id)))
        else {
            return 0;
        };
        let (Some(state), Some(spec)) = (entity.larva.as_ref(), arch.capabilities.larva.as_ref())
        else {
            return 0;
        };
        state
            .larva
            .iter()
            .filter(|&&id| self.is_standing_larva(id, spawner, spec.larva))
            .count()
    }

    /// The lowest-id standing larva of `spawner`, if any (plan D-9).
    pub(crate) fn lowest_standing_larva(&self, spawner: EntityId) -> Option<EntityId> {
        let entity = self.entities.get(&spawner)?;
        let spec = self
            .catalog
            .get(entity.unit_type_id)
            .ok()?
            .capabilities
            .larva
            .as_ref()?;
        entity
            .larva
            .as_ref()?
            .larva
            .iter()
            .copied()
            .filter(|&id| self.is_standing_larva(id, spawner, spec.larva))
            .min()
    }

    /// Spawns one larva of the completed, living spawner `spawner` now, at its spawn point for
    /// the count standing (or the first free place within its slop), as a setup step: a match
    /// that starts with larva, a test or a benchmark. Nothing is spawned beyond the spawner's
    /// limit. Returns the new larva, or `None` when `spawner` is no completed living spawner,
    /// stands at its limit, or no place within the slop takes a larva.
    ///
    /// # Errors
    /// A [`ProductionInvariant`] for corrupt state (a missing archetype, an exhausted id
    /// allocator); nothing is spawned.
    pub fn spawn_larva(
        &mut self,
        spawner: EntityId,
    ) -> Result<Option<EntityId>, ProductionInvariant> {
        let Some((_, limit)) = self.spawner_spec(spawner)? else {
            return Ok(None);
        };
        let live = self
            .entities
            .get(&spawner)
            .is_some_and(|e| e.is_alive() && e.is_completed);
        if !live || self.standing_count(spawner) >= usize::from(limit) {
            return Ok(None);
        }
        self.spawn_larva_now(spawner)
    }

    /// Spawns one larva of `spawner` at its spawn point for the count standing, or at the first
    /// free place within its slop; `None` when no place takes one.
    fn spawn_larva_now(
        &mut self,
        spawner: EntityId,
    ) -> Result<Option<EntityId>, ProductionInvariant> {
        let standing = self.standing_count(spawner);
        let Some(entity) = self.entities.get(&spawner) else {
            return Ok(None);
        };
        let (owner, centre) = (entity.owner, entity.position);
        let arch = self.catalog.get(entity.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: spawner,
                unit_type: entity.unit_type_id,
            }
        })?;
        let Some(spec) = arch.capabilities.larva.as_ref() else {
            return Ok(None);
        };
        let (larva_type, slop) = (spec.larva, spec.spawn_slop);
        // The game's larva always lie south. Here they lie across the hall from the minerals, as
        // on its maps whose mineral lines avoid them, so neither corner of a map is favoured.
        let side = BaseSide::of_resources(&self.map, centre).opposite();
        let point = centre + side.turn(spec.spawn_point(standing));
        let body = self
            .catalog
            .get(larva_type)
            .map_err(|_| ProductionInvariant::MissingArchetype {
                entity: spawner,
                unit_type: larva_type,
            })?
            .capabilities
            .larva_body
            .ok_or(ProductionInvariant::InvalidDefinition {
                unit_type: larva_type,
                field: "capabilities.larva_body",
            })?;
        let mut prepared = self.prepare_spawn(larva_type, owner, point, sim_types::Supply::ZERO)?;
        let mut occupancy = SpawnOccupancy::default();
        let place = self.spawn_place_from(side, &mut occupancy, &prepared.entity, point, slop)?;
        let Some(place) = place else {
            return Ok(None);
        };
        prepared.entity.position = place;
        prepared.entity.pos_at_tick_start = place;
        prepared.entity.larva_of = Some(LarvaLink {
            spawner,
            anchor: place,
            wander_remaining: body.wander_delay_ticks,
        });
        let id = self.commit_placed_spawn(&occupancy, prepared);
        if let Some(state) = self
            .entities
            .get_mut(&spawner)
            .and_then(|e| e.larva.as_mut())
        {
            state.larva.push(id);
        }
        Ok(Some(id))
    }

    /// Queues an inject of `count` larva after `delay` ticks on `target` (the effect node
    /// `QueueLarvaInject`; plan D-10). The node's validator admits only completed spawners; any
    /// other target is left as it is.
    pub(crate) fn queue_larva_inject(
        &mut self,
        target: EntityId,
        count: u8,
        delay: SimScalar,
        gap: SimScalar,
    ) {
        if let Some(state) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.larva.as_mut())
        {
            state.queue_inject(count, delay, gap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LarvaState, QueuedInject};
    use sim_types::{LarvaSpec, SimScalar, SimVec2, UnitTypeId};

    fn spec() -> LarvaSpec {
        LarvaSpec {
            larva: UnitTypeId(1),
            natural_cap: 3,
            period_ticks: SimScalar::from_num(2.5),
            limit: 5,
            release_ticks: SimScalar::from_num(1.5),
            spawn_points: vec![SimVec2::ZERO],
            spawn_slop: SimScalar::ONE,
        }
    }

    /// The natural accumulator runs below the cap, carries its excess, and stands at the cap.
    #[test]
    fn the_natural_timer_carries_and_stands_at_the_cap() {
        let spec = spec();
        let mut state = LarvaState::default();
        let due: Vec<bool> = (0..6)
            .map(|_| state.advance(&spec, 0, SimScalar::ONE).natural)
            .collect();
        assert_eq!(due, [false, false, true, false, true, false]);
        let before = state.spawn_progress;
        assert!(!state.advance(&spec, 3, SimScalar::ONE).natural);
        // At a production rate of 1.5 a fresh timer gains half a tick more.
        let mut boosted = LarvaState::default();
        boosted.advance(&spec, 0, SimScalar::from_num(1.5));
        assert_eq!(boosted.spawn_progress, SimScalar::from_num(1.5));
        assert_eq!(state.spawn_progress, before, "the timer stands at the cap");
    }

    /// The front inject counts down alone; at expiry its larva wait and the next starts with the
    /// carried excess; releases come one per release period.
    #[test]
    fn injects_run_back_to_back_and_release_one_per_period() {
        let spec = spec();
        let mut state = LarvaState::default();
        state.queue_inject(2, SimScalar::from_num(1.5), SimScalar::from_num(0.25));
        state.queue_inject(1, SimScalar::from_num(1.5), SimScalar::from_num(0.25));
        assert_eq!(
            state.injects[1],
            QueuedInject {
                count: 1,
                remaining: SimScalar::from_num(1.75)
            }
        );
        let releases: Vec<bool> = (0..8)
            .map(|_| state.advance(&spec, 3, SimScalar::ONE).release)
            .collect();
        // The first inject expires on update 2 (1.5 - 2 = -0.5) and the second, starting at
        // 1.75 - 0.5 = 1.25, on update 4; the release accumulator runs from update 2 and fires
        // on updates 3 (2 >= 1.5), 4 (0.5 + 1 = 1.5) and 6 (0 + 2 >= 1.5), then rests.
        assert_eq!(
            releases,
            [false, false, true, true, false, true, false, false]
        );
        assert_eq!(state.pending_release, 0);
        assert_eq!(state.injects, []);
        assert_eq!(state.release_progress, SimScalar::ZERO);
    }
}
