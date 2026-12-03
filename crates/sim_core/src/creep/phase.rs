//! The creep phase of the tick (plan `2026-12-02-creep` §3.2) and the setup hook that gives a
//! structure present at the start its full creep (D-3).
//!
//! # Responsibility
//! [`SimWorld::update_creep`] keeps [`super::CreepWorld`] in step with the entities, in this
//! order:
//! 1. **Stop** every source whose structure is gone or whose archetype no longer names its rule
//!    (death, reaping, a cancelled foundation, a morph): its prefix is released and the cells left
//!    without support become a patch.
//! 2. **Grow** every growing source, by entity id.
//! 3. **Recede** every patch that existed before this phase, in creation order.
//! 4. **Add** a source for each structure that names a rule and has none, by entity id: the build
//!    mask while it is under construction, the birth mask once complete; a source in its build
//!    stage whose structure completed this tick takes its birth mask.
//! 5. **Damage** every living structure that carries an `off_creep_damage` and stands off creep
//!    on a tick that ends its period, by entity id (D-9, [`super::effects`]).
//!
//! A source or patch made this tick therefore first grows or recedes on the next tick, so the
//! k-th step of a period `p` falls exactly `⌈k·p⌉` ticks after it was made.
//!
//! # How it fits
//! `SimWorld::step_into` calls [`SimWorld::update_creep`] after production and buffs (so a
//! foundation laid or a structure completed by production is seen the same tick) and before
//! unit tasks. `SimWorld::spawn_structure` calls [`SimWorld::start_creep_source`].
//!
//! # Invariants
//! - Rules are found through each archetype's `capabilities.creep_source` name, never through
//!   an identity (charter §3.3).
//! - A world whose creep rules have no source and that has no live source or patch skips steps
//!   1 to 4: worlds without creep pay one comparison per tick there. The damage step always runs,
//!   since a structure off creep is damaged whether or not creep exists anywhere.
//! - Every failure is reported as a [`SimulationDiagnostic::CreepInvariant`]; none is silent.

use super::{CreepError, CreepStage};
use crate::catalog::UnitCatalog;
use crate::entity::Entity;
use crate::weapon_timing::SimulationDiagnostic;
use crate::world::SimWorld;
use sim_types::{CreepSourceId, EntityId, SimScalar, Tick};

/// The rule `entity`'s archetype names, if any. An archetype missing from the catalog names
/// none (the production phase reports such an entity).
///
/// # Errors
/// [`CreepError::UnknownSource`] when the name is not a rule of the catalog's creep rules.
fn wanted_rule(
    catalog: &UnitCatalog,
    entity: &Entity,
) -> Result<Option<CreepSourceId>, CreepError> {
    let Ok(archetype) = catalog.get(entity.unit_type_id) else {
        return Ok(None);
    };
    let Some(name) = archetype.capabilities.creep_source.as_deref() else {
        return Ok(None);
    };
    catalog
        .creep_rules()
        .source_id(name)
        .map(Some)
        .ok_or_else(|| CreepError::UnknownSource {
            entity: entity.id,
            name: name.to_owned(),
        })
}

/// The grid cell holding `entity`'s position: the cell its masks are offset from.
fn anchor_of(entity: &Entity) -> (u32, u32) {
    let floor = |value: SimScalar| value.max(SimScalar::ZERO).saturating_to_u32();
    (floor(entity.position.x), floor(entity.position.y))
}

impl SimWorld {
    /// The world's creep: the field, the live sources and the receding patches.
    #[must_use]
    pub fn creep(&self) -> &super::CreepWorld {
        &self.creep
    }

    /// The creep phase: stop, grow, recede, add, then off-creep damage (see the module docs).
    pub fn update_creep(&mut self) {
        self.update_creep_field();
        self.apply_off_creep_damage();
    }

    /// Steps 1 to 4 of the phase: stop, grow, recede, add.
    fn update_creep_field(&mut self) {
        if self.creep.is_idle() && self.catalog.creep_rules().sources().is_empty() {
            return;
        }
        let tick = Tick(self.current_tick);
        // Patches the stop step makes this tick first recede on the next.
        let existing_patches = self.creep.patches.len();
        self.stop_gone_creep_sources(tick);
        self.creep
            .grow(self.catalog.creep_rules(), tick, &mut self.tick_diagnostics);
        self.creep.recede(
            self.catalog.creep_rules().decay(),
            existing_patches,
            tick,
            &mut self.tick_diagnostics,
        );
        self.add_creep_sources(tick);
    }

    /// Gives structure `id`, present when the match starts, its source's start mask at once
    /// (D-3). Nothing happens when its archetype names no source. Called by
    /// [`Self::spawn_structure`] after the structure is placed.
    pub(crate) fn start_creep_source(&mut self, id: EntityId) {
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        let tick = Tick(self.current_tick);
        let result = wanted_rule(&self.catalog, entity).and_then(|rule| match rule {
            Some(rule) => self.creep.activate(
                &self.map,
                self.catalog.creep_rules(),
                (id, rule, anchor_of(entity)),
                CreepStage::Start,
            ),
            None => Ok(()),
        });
        if let Err(source) = result {
            self.tick_diagnostics
                .push(SimulationDiagnostic::CreepInvariant { tick, source });
        }
    }

    /// Step 1: stops each source whose structure is gone or no longer names its rule.
    fn stop_gone_creep_sources(&mut self, tick: Tick) {
        let mut index = 0;
        while let Some(state) = self.creep.sources.get(index) {
            let wanted = self
                .entities
                .get(&state.entity)
                .and_then(|entity| wanted_rule(&self.catalog, entity).ok().flatten());
            if wanted == Some(state.rule) {
                index += 1;
                continue;
            }
            let state = self.creep.sources.remove(index);
            if let Err(source) = self.creep.stop(state) {
                self.tick_diagnostics
                    .push(SimulationDiagnostic::CreepInvariant { tick, source });
            }
        }
    }

    /// Step 4: activates each structure that names a rule and has no source, and moves each
    /// source in its build stage whose structure completed to its birth mask.
    fn add_creep_sources(&mut self, tick: Tick) {
        let Self {
            entities,
            creep,
            map,
            catalog,
            tick_diagnostics,
            ..
        } = self;
        for (&id, entity) in entities.iter() {
            let rule = match wanted_rule(catalog, entity) {
                Ok(Some(rule)) => rule,
                Ok(None) => continue,
                Err(source) => {
                    tick_diagnostics.push(SimulationDiagnostic::CreepInvariant { tick, source });
                    continue;
                }
            };
            let under_construction = entity.construction.is_some();
            let stage = match creep.source_of(id) {
                None if under_construction => CreepStage::Build,
                None => CreepStage::Birth,
                Some(state) if state.phase == super::CreepPhase::Build && !under_construction => {
                    CreepStage::Birth
                }
                Some(_) => continue,
            };
            if let Err(source) = creep.activate(
                map,
                catalog.creep_rules(),
                (id, rule, anchor_of(entity)),
                stage,
            ) {
                tick_diagnostics.push(SimulationDiagnostic::CreepInvariant { tick, source });
            }
        }
    }
}
