//! What is wrong at home: which enemies are in the base, and whether they do harm.
//!
//! # Responsibility
//! [`Alarm`] keeps the enemies near own structures that have been in sight long enough for this
//! player to answer them, and the last time a worker or structure was hurt.
//!
//! # How it fits
//! `brain` looks once at the start of a decision; `militia` and `army` answer what is found.
//!
//! # Invariants
//! - Only what the player's views show counts. Harm is read off the player's own units.

use crate::forces::threats;
use crate::script::{is_fighter, Strategy};
use crate::sight::Sight;
use sim_types::{EntityId, SeenUnitView, SimScalar};
use std::collections::BTreeMap;

/// What the opponent remembers of trouble at home.
#[derive(Debug, Clone, Default)]
pub(crate) struct Alarm {
    /// The threats in sight, each with the tick it was first seen.
    noticed: BTreeMap<EntityId, u32>,
    /// The threats this player has had time to answer.
    threats: Vec<SeenUnitView>,
    /// Hit points and shields of each worker and structure at the last decision.
    vitality: BTreeMap<EntityId, SimScalar>,
    /// The last tick on which some of them had fallen.
    harmed: Option<u32>,
}

impl Alarm {
    /// Takes in what is in sight now.
    pub fn look(&mut self, sight: Sight<'_>, strategy: &Strategy) {
        let now = sight.view.tick.0;
        self.threats = threats(sight, strategy);
        let first_seen = |unit: &SeenUnitView| self.noticed.get(&unit.entity).copied();
        self.noticed = self
            .threats
            .iter()
            .map(|unit| (unit.entity, first_seen(unit).unwrap_or(now)))
            .collect();
        let noticed = &self.noticed;
        self.threats.retain(|unit| {
            let since = noticed.get(&unit.entity).copied().unwrap_or(now);
            now.saturating_sub(since) >= strategy.reaction_ticks
        });
        let vitality: BTreeMap<EntityId, SimScalar> = sight
            .own()
            .filter(|(_, archetype)| !is_fighter(archetype))
            .map(|(unit, _)| (unit.entity, unit.vitality))
            .collect();
        let is_hurt = vitality.iter().any(|(entity, left)| {
            let before = self.vitality.get(entity);
            before.is_some_and(|before| left < before)
        });
        if is_hurt {
            self.harmed = Some(now);
        }
        self.vitality = vitality;
    }

    /// The enemies near an own structure that have been in sight for the strategy's
    /// `reaction_ticks`, armed or not.
    pub fn threats(&self) -> &[SeenUnitView] {
        &self.threats
    }

    /// Whether a worker or structure was hurt within `window` ticks before `now`.
    pub fn is_harmed(&self, now: u32, window: u32) -> bool {
        self.harmed
            .is_some_and(|tick| now.saturating_sub(tick) <= window)
    }
}
