//! The lines that tell a newcomer how workers are sent to mine, and what brings more larvae.
//!
//! # Responsibility
//! Owns [`FirstHint`], which decides which line is due, if any.
//!
//! # How it fits
//! [`match_notices`](super::match_notices) asks it on every refresh and shows its answer under the
//! notices of the match's rules.
//!
//! # Invariants
//! - It reads [`HudModel`] and the presented snapshot, never the world.
//! - The line on mining is due only while the viewer has idle workers and has never sent one to a mineral node. The
//!   first such order settles it for the rest of the match.
//! - The line on larvae comes once a match, when a player with no larva left could pay for two more
//!   halls, and never to one who has injected larvae.
//! - A match over a network has none: both players came to play, and nothing may cover the world.

use std::time::Duration;

use sim_types::{
    OrderPathKind, PlayerView, RenderSnapshot, ResourceKind, ResourceNodeView, UnitTypeId,
};

use super::catalog::CommandCatalog;
use super::model::HudModel;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::input_bindings::IDLE_WORKER_KEY_LABEL;

/// Match time before the hint may come: long enough that a player who knows the controls has sent
/// the workers out.
pub const FIRST_HINT_DELAY: Duration = Duration::from_secs(8);

/// How long the line on larvae stays, in seconds of real time.
pub const LARVA_HINT_SECONDS: f32 = 15.0;

/// What the hint asks for next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hint {
    /// No worker is selected.
    SelectWorkers,
    /// A worker is selected.
    SendWorkers,
    /// No larva is left; this is the type of a hall that spawns them.
    MoreLarvae(UnitTypeId),
}

impl Hint {
    /// Appends the hint's words, with names from `catalog`, to `line`.
    pub(super) fn write(self, line: &mut String, catalog: &CommandCatalog) {
        match self {
            Self::SelectWorkers => {
                line.push_str("Select your workers: press ");
                line.push_str(IDLE_WORKER_KEY_LABEL);
                line.push_str(", or drag a box around them");
            }
            Self::SendWorkers => line.push_str("Right-click a crystal to mine"),
            Self::MoreLarvae(hall) => {
                let larva = catalog.archetype(hall).and_then(|hall| hall.larva.as_ref());
                line.push_str(larva.map_or("", |words| words.hint.as_str()));
            }
        }
    }
}

/// What the viewer has done and been told in the current match.
#[derive(Debug, Default)]
pub(super) struct FirstHint {
    /// The match the rest speaks of.
    generation: Option<SessionGeneration>,
    /// Whether a worker was sent to mine.
    mined: bool,
    /// Whether an inject was queued.
    injected: bool,
    /// The hall the line on larvae names and when the line goes, in seconds since the app started;
    /// kept when it is gone.
    larvae: Option<(UnitTypeId, f32)>,
}

impl FirstHint {
    /// The hint due now in the match `generation`, given what `model` and `frame` show at
    /// `now`, seconds since the app started.
    pub(super) fn follow(
        &mut self,
        generation: Option<SessionGeneration>,
        model: &HudModel,
        frame: &RenderSnapshot,
        now: f32,
    ) -> Option<Hint> {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Self::default()
            };
        }
        self.mining(model, &frame.resource_nodes)
            .or_else(|| self.larvae(model, frame, now))
    }

    /// The line on mining, if it is due.
    fn mining(&mut self, model: &HudModel, nodes: &[ResourceNodeView]) -> Option<Hint> {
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

    /// The line on larvae, if it is due.
    fn larvae(&mut self, model: &HudModel, frame: &RenderSnapshot, now: f32) -> Option<Hint> {
        let spawners = &model.view.larva_spawners;
        self.injected = self.injected || spawners.iter().any(|spawner| spawner.injects > 0);
        if self.injected {
            return None;
        }
        if self.larvae.is_none() && spawners.iter().all(|spawner| spawner.larva == 0) {
            let first = spawners.first()?.entity;
            let index = frame
                .bubbles
                .binary_search_by_key(&first, |bubble| bubble.entity_id)
                .ok()?;
            let hall = frame.bubbles[index].unit_type;
            let words = model.catalog.archetype(hall)?.larva.as_ref()?;
            if model.view.status.minerals >= words.hall_minerals.saturating_mul(2) {
                self.larvae = Some((hall, now + LARVA_HINT_SECONDS));
            }
        }
        self.larvae
            .filter(|(_, until)| now < *until)
            .map(|(hall, _)| Hint::MoreLarvae(hall))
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
