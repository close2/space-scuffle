//! The autocast switch command (plan `2026-12-07-autocast-toggle` D-2, D-6; B-94; `StarCraft` II
//! 5.0.14's right click on an autocast button): `UnitOrder::SetAutocast { ability, on }`.
//!
//! # Responsibility
//! Admits the switch for a selection and sets, on every selected completed unit whose archetype
//! declares the autocast `ability`, that autocast's bit of `Entity::autocast` to `on`, answering
//! with a [`GameCommandReceipt`] or a typed [`AutocastRejection`].
//!
//! # How it fits
//! The command is an instant game command: `route_command` sends it to the economy's
//! `admit_game_command`, which calls [`SimWorld::admit_autocast_command`] after the shared checks
//! of the match state and the selection. It never enters an order queue, cancels no order and
//! ignores Shift, as `SetHangarAutoBuild` and `SetCreepGeneration` do. Commands are processed
//! before production and upkeep (where the automatic morph is noted) and before the attack
//! dashes are triggered, so a switch given for tick T acts on tick T. Research is not checked:
//! the switch is the unit's state, and the client locks the card's entry until the research.
//!
//! # Invariants
//! - Recipients are visited in ascending entity id, each once, so a command acts identically on
//!   every peer whatever order its selection lists; each write touches only that recipient's
//!   own switch word.
//! - A command changes nothing unless at least one completed recipient declares the autocast;
//!   then the receipt counts every such recipient, including those already in the asked state
//!   (the command carries the target state, so it is idempotent).
//! - Units are chosen by the autocast's key, a capability kind, never by identity (charter §3.3).

use crate::economy::{GameCommandError, GameCommandReceipt};
use crate::SimWorld;
use sim_types::{AutocastKey, EntityId, PlayerId};
use thiserror::Error;

/// Why an autocast switch changed nothing (plan `2026-12-07-autocast-toggle` D-6), wrapped by
/// [`GameCommandError::Autocast`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AutocastRejection {
    /// No completed selected unit declares the autocast.
    #[error("no selected unit has that autocast")]
    NoAutocast,
}

impl SimWorld {
    /// Admits an autocast switch of `player` for `recipients` and sets each completed selected
    /// unit's `key` switch to `on`, in ascending id (plan `2026-12-07-autocast-toggle` D-6).
    /// Recipients whose archetype does not declare `key`, and unfinished ones, are skipped.
    ///
    /// # Errors
    /// The selection's own refusals (`InvalidPlayer`, `EmptySelection`, `MissingRecipient`,
    /// `ForeignRecipient`, `DeadRecipient`, `LoadedRecipient`);
    /// [`AutocastRejection::NoAutocast`] when no completed recipient declares `key`.
    // PERFORMANCE RATIONALE:
    // Why: Recipients must act in entity id order, each once, but the selection is borrowed from
    //      the tick bundle in the order the player listed it.
    // What: The ids are copied into one sorted, deduplicated list per command.
    // Trade-off: One small allocation per switch command, a player action and never a per-tick
    //            path, instead of a quadratic scan of the selection for each next id.
    pub(crate) fn admit_autocast_command(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        key: AutocastKey,
        on: bool,
    ) -> Result<GameCommandReceipt, GameCommandError> {
        self.validate_selection(player, recipients)?;
        let mut ids = recipients.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut taken = 0_usize;
        for id in ids {
            let Some(index) = self.autocast_index_of(id, key) else {
                continue;
            };
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.autocast = entity.autocast.with(index, on);
                taken += 1;
            }
        }
        if taken > 0 {
            Ok(GameCommandReceipt::Accepted { recipients: taken })
        } else {
            Err(GameCommandError::Autocast(AutocastRejection::NoAutocast))
        }
    }

    /// The switch bit of `key` on the completed unit `id`, if its archetype declares it.
    fn autocast_index_of(&self, id: EntityId, key: AutocastKey) -> Option<usize> {
        let entity = self.entities.get(&id)?;
        if !entity.is_completed {
            return None;
        }
        let archetype = self.catalog.get(entity.unit_type_id).ok()?;
        self.catalog.autocast_index(archetype, key)
    }
}
