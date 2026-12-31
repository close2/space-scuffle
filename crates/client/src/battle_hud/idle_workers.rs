//! The viewer's workers that have nothing to do, and the button and key that lead to them.
//!
//! # Responsibility
//! Owns [`IdleWorkers`], the list with its cached caption, and [`select_idle_worker`], which
//! selects the next of them and shows it: with the whole base if it stands at one, else in the
//! middle of the view. With Ctrl it selects all of them and leaves the view where it is.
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
//! - A press selects from the list as of the latest tick, so a worker sent back to work since an
//!   earlier press is not selected again.
//! - A refresh that finds the same number of workers rewrites no text, and none allocates once warm.

use std::fmt::Write;

use bevy::prelude::*;
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerId};

use super::actions::HudIntent;
use super::base_view::BaseView;
use super::catalog::CommandCatalog;
use super::model::HudModel;
use crate::battle_input::controls_open;
use crate::battle_selection::BattleSelection;
use crate::input_bindings::{
    any_pressed, CONTROL_MODIFIERS, IDLE_WORKER_KEY, IDLE_WORKER_KEY_LABEL,
};
use crate::input_policy::InputOwnership;
use crate::lab_ui::LabState;
use crate::world_pointer::WorldPointer;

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

    /// Every idle worker, sorted by ID.
    #[must_use]
    pub fn ids(&self) -> &[EntityId] {
        &self.ids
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

/// Selects the next idle worker and shows it, on a click on the button or a press of
/// [`IDLE_WORKER_KEY`]. A worker at the field of an own hall is shown with both, so that the panels
/// do not hide what it can mine; any other, or one that does not fit in with them, is centred.
/// With one of the [`CONTROL_MODIFIERS`] held, the click or the press selects every idle worker
/// instead, and the view stays.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes each system parameter by value"
)]
pub fn select_idle_worker(
    (pointer, keyboard): (Res<'_, WorldPointer>, Res<'_, ButtonInput<KeyCode>>),
    mut intent: ResMut<'_, HudIntent>,
    ownership: Res<'_, InputOwnership>,
    lab: Res<'_, LabState>,
    model: Res<'_, HudModel>,
    mut view: BaseView<'_, '_>,
    mut selection: ResMut<'_, BattleSelection>,
) {
    // Each says whether it asks for all of them.
    let clicked =
        std::mem::take(&mut intent.idle_worker).then(|| any_pressed(&keyboard, &CONTROL_MODIFIERS));
    let typed = pointer
        .key()
        .filter(|(key, held)| *key == IDLE_WORKER_KEY && !held.alt() && ownership.keyboard)
        .map(|(_, held)| held.control());
    let (Some(all), Some(viewer)) = (clicked.or(typed), model.viewer) else {
        return;
    };
    if !controls_open(&lab, &view.session) {
        return;
    }
    if all {
        let ids = model.idle_workers.ids();
        if !ids.is_empty() {
            selection.clear();
            selection.extend(ids.iter().copied());
        }
        return;
    }
    let bubbles = view.session.frames.presented().bubbles.as_slice();
    let found = model.idle_workers.next(selection.ids()).and_then(|id| {
        let index = bubbles.binary_search_by_key(&id, |bubble| bubble.entity_id);
        index.ok().and_then(|index| bubbles.get(index))
    });
    let Some(worker) = found else {
        return;
    };
    let (id, [x, y, _]) = (worker.entity_id, worker.world_pos);
    selection.select_only(id);
    if !view.show_at_base(viewer, id) {
        view.centre(Vec2::new(x, y));
    }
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
