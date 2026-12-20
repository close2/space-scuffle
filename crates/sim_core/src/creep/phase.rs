//! The creep phase of the tick (plan `2026-12-02-creep` §3.2) and the setup hook that gives a
//! structure present at the start its full creep (D-3).
//!
//! # Responsibility
//! [`SimWorld::update_creep`] keeps [`super::CreepWorld`] in step with the entities, in this
//! order:
//! 1. **Stop** every source whose entity is gone or no longer wants its rule at its anchor
//!    (death, reaping, a cancelled foundation, a morph; for a generating unit also its switch
//!    turned off, a move, a load or ground that is not pathable): its prefix is released and the
//!    cells left without support become a patch.
//! 2. **Grow** every growing source, by entity id; a source waiting out its delay counts a tick.
//! 3. **Recede** every patch that existed before this phase, in creation order.
//! 4. **Add** a source for each entity that wants a rule and has none, by entity id: one that
//!    waits when the rule has a delay, else the build mask while a structure is under
//!    construction and the birth mask otherwise; a waiting source whose delay has elapsed takes
//!    that mask, and a source in its build stage whose structure completed takes its birth mask.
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
//! # Generating units (WP6)
//! A unit whose archetype has `capabilities.creep_generation` wants its rule while its switch
//! is on (`Entity::generating_creep`), it is alive, completed, outside any carrier and not
//! displaced, its own motion of the last movement phase was zero (5.0.14's
//! `CasterIsStationary`), and the cell under it is ground-pathable with no structure or
//! resource on it (`Pathable`). Its anchor is the cell under its position, fixed while the
//! source lives: a unit pushed into another cell stops its source and starts again there. With
//! the Overlord's rule that is 26.79 ticks of waiting, then the 2×2 birth mask, then one cell
//! every 11.25 ticks up to the grown mask; when it stops, its cells recede (CR-7).
//!
//! # Invariants
//! - Rules are found through each archetype's `capabilities.creep_source` or
//!   `capabilities.creep_generation` name, never through an identity (charter §3.3).
//! - A world whose creep rules have no source and that has no live source or patch skips steps
//!   1 to 4: worlds without creep pay one comparison per tick there. The damage step always runs,
//!   since a structure off creep is damaged whether or not creep exists anywhere.
//! - Every failure is reported as a [`SimulationDiagnostic::CreepInvariant`]; none is silent.
//! - Each source carries its archetype's faction, and every claim, stop and removal keeps the
//!   attribution (whose look each cell is drawn with, plan `2026-12-16-per-faction-creep` D-3)
//!   in step; debug builds compare it with its rebuild at the end of steps 1 to 4.

use super::{CreepError, CreepStage};
use crate::catalog::UnitCatalog;
use crate::entity::Entity;
use crate::weapon_timing::SimulationDiagnostic;
use crate::world::SimWorld;
use sim_map::{CellFlags, SimMap};
use sim_types::{CreepSourceId, EntityId, FactionId, SimScalar, SimVec2, Tick};

/// The rule `entity` wants to be a source of now, if any, with its archetype's faction (whose
/// look the creep is drawn with, plan `2026-12-16-per-faction-creep` D-3): its archetype's
/// `creep_source`, or its `creep_generation` source while the unit generates
/// ([`generates_now`]). An archetype missing from the catalog wants none (the production phase
/// reports such an entity).
///
/// # Errors
/// [`CreepError::UnknownSource`] when the name is not a rule of the catalog's creep rules.
fn wanted_rule(
    catalog: &UnitCatalog,
    map: &SimMap,
    entity: &Entity,
) -> Result<Option<(CreepSourceId, FactionId)>, CreepError> {
    let Ok(archetype) = catalog.get(entity.unit_type_id) else {
        return Ok(None);
    };
    let capabilities = &archetype.capabilities;
    let name = match (&capabilities.creep_source, &capabilities.creep_generation) {
        (Some(name), _) => name.as_str(),
        (None, Some(generation)) if generates_now(map, entity) => generation.source.as_str(),
        (None, _) => return Ok(None),
    };
    catalog
        .creep_rules()
        .source_id(name)
        .map(|rule| Some((rule, archetype.faction)))
        .ok_or_else(|| CreepError::UnknownSource {
            entity: entity.id,
            name: name.to_owned(),
        })
}

/// Whether a unit with a generation switch makes creep now (see the module docs): its switch is
/// on, it is alive, completed, outside any carrier and not displaced, its own motion was zero,
/// and the cell under it is ground-pathable with no structure or resource on it.
fn generates_now(map: &SimMap, entity: &Entity) -> bool {
    if !entity.generating_creep
        || !entity.is_alive()
        || !entity.is_completed
        || entity.is_loaded_in_transport()
        || entity.displacement.is_some()
        || entity.own_velocity != SimVec2::ZERO
    {
        return false;
    }
    let (x, y) = anchor_of(entity);
    map.cell(x, y).is_ok_and(|cell| {
        cell.flags.contains(CellFlags::GROUND_PATHABLE)
            && !cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE)
            && !cell.flags.contains(CellFlags::OCCUPIED_BY_RESOURCE)
            && cell.occupying_resource.is_none()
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
        // Plan `2026-12-16-per-faction-creep` D-3: debug builds check the kept attribution
        // against one rebuilt from the sources and patches every tick (release builds skip it).
        debug_assert!(
            self.creep
                .attribution
                .agrees_with(&self.creep.rebuilt_attribution()),
            "tick {}: the creep attribution differs from its rebuild",
            tick.0
        );
    }

    /// Gives structure `id`, present when the match starts, its source's start mask at once
    /// (D-3). Nothing happens when its archetype names no source. Called by
    /// [`Self::spawn_structure`] after the structure is placed.
    pub(crate) fn start_creep_source(&mut self, id: EntityId) {
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        let tick = Tick(self.current_tick);
        let result = wanted_rule(&self.catalog, &self.map, entity).and_then(|rule| match rule {
            Some((rule, faction)) => self.creep.activate(
                &self.map,
                self.catalog.creep_rules(),
                (id, rule, anchor_of(entity), faction),
                CreepStage::Start,
            ),
            None => Ok(()),
        });
        if let Err(source) = result {
            self.tick_diagnostics
                .push(SimulationDiagnostic::CreepInvariant { tick, source });
        }
    }

    /// Step 1: stops each source whose entity is gone, no longer wants its rule, or has left its
    /// anchor cell.
    fn stop_gone_creep_sources(&mut self, tick: Tick) {
        let mut index = 0;
        while let Some(state) = self.creep.sources.get(index) {
            let wanted = self.entities.get(&state.entity).and_then(|entity| {
                wanted_rule(&self.catalog, &self.map, entity)
                    .ok()
                    .flatten()
                    .map(|(rule, _)| rule)
                    .filter(|_| anchor_of(entity) == state.anchor)
            });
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

    /// Step 4: activates each entity that wants a rule and has no source (waiting first when
    /// the rule has a delay), starts each waiting source whose delay has elapsed, and moves each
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
            let (rule, faction) = match wanted_rule(catalog, map, entity) {
                Ok(Some(wanted)) => wanted,
                Ok(None) => continue,
                Err(source) => {
                    tick_diagnostics.push(SimulationDiagnostic::CreepInvariant { tick, source });
                    continue;
                }
            };
            let Some(delay) = catalog.creep_rules().source(rule).map(|r| r.delay_ticks) else {
                tick_diagnostics.push(SimulationDiagnostic::CreepInvariant {
                    tick,
                    source: CreepError::UnknownRule { rule },
                });
                continue;
            };
            let under_construction = entity.construction.is_some();
            let first = if under_construction {
                CreepStage::Build
            } else {
                CreepStage::Birth
            };
            let source = (id, rule, anchor_of(entity), faction);
            let result = match creep.source_of(id).map(|state| state.phase) {
                None if delay > SimScalar::ZERO => {
                    creep.wait(source);
                    Ok(())
                }
                None => creep.activate(map, catalog.creep_rules(), source, first),
                Some(super::CreepPhase::Delay) if creep.delay_elapsed(id, delay) => {
                    creep.activate_after_delay(map, catalog.creep_rules(), source, first)
                }
                Some(super::CreepPhase::Build) if !under_construction => {
                    creep.activate(map, catalog.creep_rules(), source, CreepStage::Birth)
                }
                Some(_) => continue,
            };
            if let Err(source) = result {
                tick_diagnostics.push(SimulationDiagnostic::CreepInvariant { tick, source });
            }
        }
    }
}
