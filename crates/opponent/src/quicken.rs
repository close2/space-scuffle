//! Energy spent on production: a surge for the busiest producer.
//!
//! # Responsibility
//! [`Quicken`] gives the orders for the abilities `spells` calls a [`Surge`], by one plain rule: a
//! caster with the energy speeds up the producer with the most work left that no surge covers.
//!
//! # How it fits
//! `brain` runs it after the purchases. A surge leaves its caster's orders and queue as they are.
//!
//! # Invariants
//! - Only a strategy that `quickens` runs any of this; a level withholds it unless it says so.
//! - A surge is not cast over one that still runs.

use crate::casting::is_ready;
use crate::sight::Sight;
use crate::spells::{surge_of, Surge};
use crate::turn::Turn;
use sim_core::UnitArchetype;
use sim_types::{EntityId, UnitOrder, UnitTypeId};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// What the opponent remembers of what it sped up.
#[derive(Debug, Clone, Default)]
pub(crate) struct Quicken {
    /// The surge of each own type met so far, if it has one.
    known: BTreeMap<UnitTypeId, Option<Surge>>,
    /// The tick the surge over each structure ends: no view tells the statuses of own units.
    surged: BTreeMap<EntityId, u32>,
}

impl Quicken {
    /// Orders this decision's surges.
    pub fn run(&mut self, turn: &mut Turn<'_, '_>) {
        let sight = turn.sight;
        let now = sight.view.tick.0;
        self.surged.retain(|_, until| *until > now);
        for (unit, archetype) in sight.own() {
            if !unit.completed || !unit.commandable {
                continue;
            }
            let surge = *self
                .known
                .entry(unit.unit_type)
                .or_insert_with(|| surge_of(archetype, sight.catalog().spells()));
            let Some(surge) = surge.filter(|surge| is_ready(sight, unit, surge.ability)) else {
                continue;
            };
            let Some(target) = busiest(sight, &self.surged) else {
                return;
            };
            self.surged.insert(target, now.saturating_add(surge.ticks));
            let order = UnitOrder::CastAbility {
                ability_index: surge.ability,
                target_pos: None,
                target_entity: Some(target),
            };
            turn.cast(unit.entity, order);
        }
    }
}

/// The producer at work with the most ticks left in its queue, no surge over it yet.
fn busiest(sight: Sight<'_>, surged: &BTreeMap<EntityId, u32>) -> Option<EntityId> {
    let view = sight.view;
    let is_at_work = |structure: EntityId| {
        let structure = sight.forces.own_unit(structure);
        structure.is_some_and(|structure| {
            structure.completed
                && !structure.unpowered
                && sight
                    .archetype(structure.unit_type)
                    .is_some_and(UnitArchetype::produces)
        })
    };
    let queues = view.queues.iter().filter(|queue| {
        !queue.exit_blocked
            && !queue.supply_blocked
            && !surged.contains_key(&queue.entity)
            && is_at_work(queue.entity)
    });
    queues
        .map(|queue| {
            let jobs = view.jobs_of(queue).iter();
            let work = jobs.fold(0_u32, |sum, job| sum.saturating_add(job.remaining_ticks));
            (Reverse(work), queue.entity)
        })
        .min()
        .map(|(_, structure)| structure)
}
