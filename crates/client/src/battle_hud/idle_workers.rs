//! The viewer's workers that have nothing to do, and the button and key that lead to them.
//!
//! # Responsibility
//! Owns [`IdleWorkers`], the list with its cached caption, and [`select_idle_worker`], which
//! selects the next of them and centres the camera on it.
//!
//! # How it fits
//! [`HudModel`] holds the list and refreshes it with the rest of what it reads from the world. The
//! resource bar shows the caption as a button while any worker is idle, and the click travels in
//! [`HudIntent`] like every other one.
//!
//! # Invariants
//! - Idle is [`Entity::is_idle`](sim_core::entity::Entity::is_idle): no order, or a finished one. A
//!   worker inside a carrier or a foundation is not listed.
//! - Repeated presses walk the list in ID order and start over at its end.
//! - A refresh that finds the same number of workers rewrites no text, and none allocates once warm.

use std::fmt::Write;

use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerId};

use super::actions::HudIntent;
use super::catalog::CommandCatalog;
use super::model::HudModel;
use crate::battle_input::controls_open;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_selection::BattleSelection;
use crate::camera_drag::CameraDragState;
use crate::input_bindings::{
    any_pressed, ALT_MODIFIERS, CONTROL_MODIFIERS, IDLE_WORKER_KEY, IDLE_WORKER_KEY_LABEL,
};
use crate::input_policy::InputOwnership;
use crate::lab_ui::LabState;

/// The viewer's idle workers, as of the latest refresh.
#[derive(Debug, Default)]
pub struct IdleWorkers {
    ids: Vec<EntityId>,
    line: String,
    written: usize,
}

impl IdleWorkers {
    /// Collects the idle workers of `viewer` in `world`.
    pub(super) fn refresh(&mut self, world: &SimWorld, viewer: PlayerId, catalog: &CommandCatalog) {
        self.ids.clear();
        let idle = world.entities.values().filter(|unit| {
            unit.owner == viewer
                && unit.is_idle()
                && !unit.is_hidden()
                && catalog
                    .archetype(unit.unit_type_id)
                    .is_some_and(|archetype| archetype.harvester)
        });
        self.ids.extend(idle.map(|unit| unit.id));
        self.ids.sort_unstable();
        if self.written != self.ids.len() {
            self.written = self.ids.len();
            self.line.clear();
            let count = self.ids.len();
            let _ = write!(
                self.line,
                "Idle workers: {count}  ({IDLE_WORKER_KEY_LABEL})"
            );
        }
    }

    /// The button's caption, or `None` while every worker is busy.
    #[must_use]
    pub fn line(&self) -> Option<&str> {
        (!self.ids.is_empty()).then_some(self.line.as_str())
    }

    /// The worker after the first of `selected` in the list, or the first one.
    #[must_use]
    pub fn next(&self, selected: &[EntityId]) -> Option<EntityId> {
        let after = selected.first().map_or(0, |current| {
            self.ids.partition_point(|candidate| candidate <= current)
        });
        self.ids.get(after).or(self.ids.first()).copied()
    }

    /// The buffers a refresh reuses, as `(name, address, capacity in elements)`, for the
    /// steady-state tests.
    pub(super) fn retained_buffers(&self) -> [(&'static str, usize, usize); 2] {
        [
            (
                "hud.idle.ids",
                self.ids.as_ptr().addr(),
                self.ids.capacity(),
            ),
            (
                "hud.idle.line",
                self.line.as_ptr().addr(),
                self.line.capacity(),
            ),
        ]
    }
}

/// Selects the next idle worker and centres the camera on it, on a click on the button or a press
/// of [`IDLE_WORKER_KEY`].
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes each system parameter by value"
)]
pub fn select_idle_worker(
    mut events: EventReader<'_, '_, KeyboardInput>,
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    mut intent: ResMut<'_, HudIntent>,
    ownership: Res<'_, InputOwnership>,
    lab: Res<'_, LabState>,
    model: Res<'_, HudModel>,
    session: Res<'_, BattleSession>,
    mut selection: ResMut<'_, BattleSelection>,
    mut cameras: Query<'_, '_, &mut crate::RtsCamera>,
    mut drag: ResMut<'_, CameraDragState>,
) {
    let clicked = std::mem::take(&mut intent.idle_worker);
    let chord =
        any_pressed(&keyboard, &CONTROL_MODIFIERS) || any_pressed(&keyboard, &ALT_MODIFIERS);
    let typed = events
        .read()
        .filter(|event| {
            event.key_code == IDLE_WORKER_KEY && event.state.is_pressed() && !event.repeat
        })
        .count()
        > 0;
    let pressed = clicked || (typed && !chord && ownership.keyboard);
    if !pressed || model.viewer.is_none() || !controls_open(&lab, &session) {
        return;
    }
    let bubbles = session.frames.presented().bubbles.as_slice();
    let found = model.idle_workers.next(selection.ids()).and_then(|id| {
        let index = bubbles.binary_search_by_key(&id, |bubble| bubble.entity_id);
        index.ok().and_then(|index| bubbles.get(index))
    });
    let Some(worker) = found else {
        return;
    };
    selection.select_only(worker.entity_id);
    for mut camera in &mut cameras {
        camera.target = Vec2::new(worker.world_pos[0], worker.world_pos[1]);
    }
    drag.interrupt();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_walk_the_idle_workers_and_start_over() {
        let idle = IdleWorkers {
            ids: vec![EntityId(3), EntityId(5), EntityId(9)],
            ..IdleWorkers::default()
        };
        assert_eq!(idle.next(&[]), Some(EntityId(3)));
        assert_eq!(idle.next(&[EntityId(3)]), Some(EntityId(5)));
        assert_eq!(idle.next(&[EntityId(4)]), Some(EntityId(5)));
        assert_eq!(idle.next(&[EntityId(9)]), Some(EntityId(3)));
        assert_eq!(IdleWorkers::default().next(&[EntityId(3)]), None);
        assert_eq!(IdleWorkers::default().line(), None);
    }
}
