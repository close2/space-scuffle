//! The creep generation switch (plan `2026-12-02-creep` WP6; `StarCraft` II 5.0.14
//! `GenerateCreep`, `liberty` AbilData:3639–3646): `UnitOrder::SetCreepGeneration { on }`.
//!
//! # Responsibility
//! Admits the switch for a selection and sets `Entity::generating_creep` on every selected unit
//! whose archetype has `capabilities.creep_generation`, answering with a
//! [`GameCommandReceipt`] or a typed [`CreepGenerationRejection`]. Turning it on needs a
//! completed, living structure of the owner among the switch's `requires_any_structure` (5.0.14's
//! `On` button requires `HaveLair`); turning it off needs nothing.
//!
//! # How it fits
//! The command is an instant game command: `route_command` sends it to the economy's
//! `admit_game_command`, which calls [`SimWorld::admit_creep_generation`]. It never enters an
//! order queue, cancels no order and ignores Shift (5.0.14's `Transient` toggle). The creep
//! phase (`super::phase`) reads the switch on the same tick and makes the unit a source while
//! it stays still over ground-pathable cells. The requirement gates only the command: a unit
//! whose switch is on keeps generating after the required structure is lost, as the behaviour
//! keeps running once granted in 5.0.14 (the requirement sits on the `On` button only).
//!
//! # Invariants
//! - Recipients are visited in ascending entity id, each once, so a command acts identically
//!   on every peer whatever order its selection lists.
//! - A command changes nothing unless at least one unit takes it; then the receipt counts the
//!   units that took it (a unit already in the asked state takes it too), and a refusal names
//!   the first recipient's reason in id order.
//! - Units are chosen by capability, never by identity (charter §3.3).

use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::SimWorld;
use sim_types::{CreepGenerationSpec, EntityId, PlayerId, UnitTypeId};
use thiserror::Error;

/// Why a creep generation switch changed nothing (plan `2026-12-02-creep` WP6), wrapped by
/// [`GameCommandError::CreepGeneration`]. For a selection of several units it is the reason of
/// the first in entity id order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CreepGenerationRejection {
    /// Nothing selected has a creep generation switch.
    #[error("no selected unit can generate creep")]
    NoSwitch,
    /// The switch may be turned on only while the owner has a completed structure of one of
    /// the archetype's required types; this is the first of them.
    #[error("generating creep needs a completed {0:?}")]
    MissingStructure(UnitTypeId),
}

impl SimWorld {
    /// Admits a creep generation switch of `player` for `recipients` and sets each selected
    /// unit's switch to `on`, in ascending id (plan `2026-12-02-creep` WP6). Recipients without
    /// a switch are skipped.
    ///
    /// # Errors
    /// The selection's own refusals (`InvalidPlayer`, `EmptySelection`, `MissingRecipient`,
    /// `ForeignRecipient`, `DeadRecipient`, `LoadedRecipient`);
    /// [`CreepGenerationRejection::NoSwitch`] when no recipient has a switch; otherwise, when
    /// no unit took the command, the first one's [`CreepGenerationRejection`].
    // PERFORMANCE RATIONALE:
    // Why: Recipients must act in entity id order, each once, but the selection is borrowed from
    //      the tick bundle in the order the player listed it.
    // What: The ids are copied into one sorted, deduplicated list per command.
    // Trade-off: One small allocation per switch command, a player action and never a per-tick
    //            path, instead of a quadratic scan of the selection for each next id.
    pub(crate) fn admit_creep_generation(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        on: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut ids = recipients.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut taken = 0_usize;
        let mut first_refusal = None;
        for id in ids {
            let Some(spec) = self.creep_generation_of(id) else {
                continue;
            };
            let missing = if on {
                self.missing_generation_structure(player, &spec)
            } else {
                None
            };
            if let Some(required) = missing {
                first_refusal.get_or_insert(CreepGenerationRejection::MissingStructure(required));
                continue;
            }
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.generating_creep = on;
                taken += 1;
            }
        }
        if taken > 0 {
            return Ok(GameCommandReceipt::Accepted { recipients: taken });
        }
        Err(GameCommandError::CreepGeneration(
            first_refusal.unwrap_or(CreepGenerationRejection::NoSwitch),
        ))
    }

    /// The generation switch of the completed unit `id`, if its archetype has one.
    fn creep_generation_of(&self, id: EntityId) -> Option<CreepGenerationSpec> {
        let entity = self.entities.get(&id)?;
        if !entity.is_completed {
            return None;
        }
        self.catalog
            .get(entity.unit_type_id)
            .ok()?
            .capabilities
            .creep_generation
            .clone()
    }

    /// The first structure `spec` requires when `player` has a completed, living one of none
    /// of them outside any carrier; `None` when the requirement is met. Slugs the catalog lacks
    /// are ignored (loading refuses them), so a requirement naming none it knows is met.
    pub(crate) fn missing_generation_structure(
        &self,
        player: PlayerId,
        spec: &CreepGenerationSpec,
    ) -> Option<UnitTypeId> {
        let required = || {
            spec.requires_any_structure
                .iter()
                .filter_map(|slug| self.catalog.get_by_slug(slug))
                .map(|arch| arch.unit_type_id)
        };
        let first = required().next()?;
        let met = required().any(|unit_type| {
            self.entities.values().any(|entity| {
                entity.owner == player
                    && entity.unit_type_id == unit_type
                    && entity.is_alive()
                    && entity.is_completed
                    && !entity.is_loaded_in_transport()
            })
        });
        (!met).then_some(first)
    }
}
