//! What a click on a square of the panel's grid makes of the selection.
//!
//! # Responsibility
//! Owns [`Square`], what a square stands for, and [`SquareClicks`], which turns the clicks on the
//! grid into selections:
//!
//! | click | square of a unit | square of a kind |
//! |---|---|---|
//! | plain | the unit alone | the kind out of the selection |
//! | double, or with Ctrl | its kind out of the selection | the same |
//! | with Shift | takes the unit out | takes the kind out |
//! | with Shift and Ctrl | takes its kind out | takes the kind out |
//!
//! # How it fits
//! [`selection_panel`](super::selection_panel) records the square and the place of a click in the
//! [`HudIntent`](super::actions::HudIntent), and
//! [`apply_hud_intent`](super::actions::apply_hud_intent) passes them on.
//!
//! # Invariants
//! - A plain click acts at once, so the second click of a double click no longer meets the grid it
//!   began on, but one unit's bars and queue. It is therefore known by its time and place alone, and
//!   takes the kind out of the selection the first click ended.
//! - The time is real time and the limits are those of a double click in the world.
//! - Nothing here runs without a click.

use std::time::Duration;

use bevy_egui::egui::Pos2;
use sim_types::{BubbleRenderInstance, EntityId, PlayerId, UnitTypeId};

use super::model::HudModel;
use crate::battle_input::army_select::{DOUBLE_CLICK_PIXELS, DOUBLE_CLICK_TIME};
use crate::battle_selection::BattleSelection;

/// What a square of the grid stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Square {
    /// One selected unit.
    Unit(EntityId),
    /// Every selected unit of a kind.
    Kind(UnitTypeId),
}

/// One click on the panel's selection.
#[derive(Debug, Clone, Copy)]
pub(super) struct PanelClick {
    /// Its place, in egui points.
    pub place: Pos2,
    /// The square there, if any.
    pub square: Option<Square>,
    /// Real time since start-up.
    pub now: Duration,
    /// Whether Shift is held.
    pub shift: bool,
    /// Whether Ctrl is held.
    pub control: bool,
}

/// The last plain click on a square, which a second one may follow.
#[derive(Debug, Default)]
pub struct SquareClicks {
    last: Option<(Duration, Pos2)>,
    /// The units of the clicked kind that were selected then.
    of_kind: Vec<EntityId>,
}

impl SquareClicks {
    /// Whether `click` is the second of a double click. Forgets the first.
    fn is_second(&mut self, click: &PanelClick) -> bool {
        self.last.take().is_some_and(|(before, place)| {
            !click.shift
                && click.now.saturating_sub(before) <= DOUBLE_CLICK_TIME
                && click.place.distance(place) <= DOUBLE_CLICK_PIXELS
        })
    }

    /// Carries out `click` of the player `viewer` on the squares of `model`, of whose units
    /// `bubbles` (sorted by entity) are presented. Returns whether it meant the selection.
    pub(super) fn apply(
        &mut self,
        click: &PanelClick,
        (model, viewer): (&HudModel, PlayerId),
        bubbles: &[BubbleRenderInstance],
        selection: &mut BattleSelection,
    ) -> bool {
        if self.is_second(click) {
            // One that died since the first click is not selected any more, so nothing else would
            // take it out again.
            let is_there = |id: &EntityId| {
                let index = bubbles.binary_search_by_key(id, |bubble| bubble.entity_id);
                index.is_ok_and(|index| bubbles[index].owner == viewer && !bubbles[index].housed)
            };
            selection.clear();
            selection.extend(self.of_kind.iter().copied().filter(is_there));
            return true;
        }
        let Some(square) = click.square else {
            return false;
        };
        let facts = model.selected_facts();
        let type_of = |id: EntityId| {
            let index = facts.binary_search_by_key(&id, |fact| fact.id).ok()?;
            Some(facts[index].unit_type)
        };
        let kind = match square {
            Square::Unit(id) => type_of(id),
            Square::Kind(kind) => Some(kind),
        };
        if !click.shift && !click.control {
            self.last = Some((click.now, click.place));
            self.of_kind.clear();
            let of_kind = facts.iter().filter(|fact| Some(fact.unit_type) == kind);
            self.of_kind.extend(of_kind.map(|fact| fact.id));
        }
        match square {
            Square::Unit(id) if !click.control && click.shift => {
                selection.toggle_conjoined(id, Some(&model.view));
            }
            Square::Unit(id) if !click.control => {
                selection.select_conjoined(id, Some(&model.view));
            }
            _ => selection.keep(|id| (type_of(id) == kind) != click.shift),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_click_is_soon_and_near_and_without_shift() {
        let at = |millis, x, shift| PanelClick {
            place: Pos2::new(x, 0.0),
            square: None,
            now: Duration::from_millis(millis),
            shift,
            control: false,
        };
        let second = |click: PanelClick| {
            let mut clicks = SquareClicks {
                last: Some((Duration::from_millis(1000), Pos2::ZERO)),
                of_kind: Vec::new(),
            };
            let is_second = clicks.is_second(&click);
            assert!(!clicks.is_second(&click), "a third click is a first again");
            is_second
        };
        assert!(second(at(1400, 8.0, false)));
        assert!(!second(at(1401, 0.0, false)), "late");
        assert!(!second(at(1100, 9.0, false)), "on another square");
        assert!(!second(at(1100, 0.0, true)), "Shift takes one more out");
    }
}
