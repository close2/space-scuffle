//! The one line that tells a newcomer how workers are sent to mine.
//!
//! # Responsibility
//! Owns [`FirstHint`], which decides whether the line is due and which of its two wordings fits.
//!
//! # How it fits
//! [`match_notices`](super::match_notices) asks it on every refresh and shows its answer under the
//! notices of the match's rules.
//!
//! # Invariants
//! - It reads [`HudModel`] and the presented snapshot's nodes, never the world.
//! - It is due only while the viewer has idle workers and has never sent one to a mineral node. The
//!   first such order settles it for the rest of the match.
//! - A match over a network has none: both players came to play, and nothing may cover the world.

use std::time::Duration;

use sim_types::{OrderPathKind, PlayerView, ResourceKind, ResourceNodeView};

use super::model::HudModel;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::input_bindings::IDLE_WORKER_KEY_LABEL;

/// Match time before the hint may come: long enough that a player who knows the controls has sent
/// the workers out.
pub const FIRST_HINT_DELAY: Duration = Duration::from_secs(8);

/// What the hint asks for next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hint {
    /// No worker is selected.
    SelectWorkers,
    /// A worker is selected.
    SendWorkers,
}

impl Hint {
    /// Appends the hint's words to `line`.
    pub(super) fn write(self, line: &mut String) {
        match self {
            Self::SelectWorkers => {
                line.push_str("Select your workers: press ");
                line.push_str(IDLE_WORKER_KEY_LABEL);
                line.push_str(", or drag a box around them");
            }
            Self::SendWorkers => line.push_str("Right-click a crystal to mine"),
        }
    }
}

/// Whether the viewer has sent a worker to mine in the current match.
#[derive(Debug, Default)]
pub(super) struct FirstHint {
    /// The match `mined` speaks of.
    generation: Option<SessionGeneration>,
    mined: bool,
}

impl FirstHint {
    /// The hint due now in the match `generation`, given what `model` shows and the map's `nodes`.
    pub(super) fn follow(
        &mut self,
        generation: Option<SessionGeneration>,
        model: &HudModel,
        nodes: &[ResourceNodeView],
    ) -> Option<Hint> {
        if self.generation != generation {
            self.generation = generation;
            self.mined = false;
        }
        self.mined = self.mined || sent_to_mine(&model.view, nodes);
        let early = SIM_TICK_PERIOD * model.view.tick.0 < FIRST_HINT_DELAY;
        if self.mined || early || model.idle_workers.line().is_none() {
            return None;
        }
        let worker_selected = model.selected_facts().iter().any(|fact| {
            let commands = model.catalog.archetype(fact.unit_type);
            commands.is_some_and(|commands| commands.harvester)
        });
        Some(if worker_selected {
            Hint::SendWorkers
        } else {
            Hint::SelectWorkers
        })
    }
}

/// Whether a unit of the viewer has an order to gather from a mineral node.
///
/// `view` gives an order's place and not its kind, but only a gather order ends exactly on a
/// mineral node: nothing is built there, and no unit stands there to be followed. Both places are
/// the same fixed-point value converted, so they agree to the bit. A gas node would
/// not do, since the order to build its extractor ends on it as well.
fn sent_to_mine(view: &PlayerView, nodes: &[ResourceNodeView]) -> bool {
    view.order_paths
        .iter()
        .filter(|path| path.kind == OrderPathKind::Other)
        .any(|path| {
            nodes.iter().any(|node| {
                node.kind == ResourceKind::Mineral
                    && node.position.map(f32::to_bits) == path.point.map(f32::to_bits)
            })
        })
}
