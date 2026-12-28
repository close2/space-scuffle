//! Runs the readers of clicks and keys in the order the player made both.
//!
//! # Responsibility
//! At a few pictures a second a key and a click share a frame, and what they mean depends on which
//! came first: a command key arms what the click after it carries out, and a group's key selects
//! whom it orders. Clicks and keys are read by different systems, so [`take_turns`] runs these
//! systems, the schedule [`InputTurn`], once for each turn of the frame's input
//! ([`crate::world_pointer`]).
//!
//! # How it fits
//! ```text
//! InputTurn   collect_pointer_intent    the turn's clicks
//!             collect_key_intent        then its one key: groups, army, Hold, Stop, Escape
//!             select_idle_worker        (HUD)
//!             show_next_base            (HUD)
//!             collect_card_keys         (HUD) the command card
//! ```
//! What a panel is told by egui, a press on the minimap or a click on a card's button, is not part
//! of the order: it acts before the frame's turns. Keys no click depends on (panning, bookmarks,
//! the Alt chords, the alert jump) are read elsewhere from the keyboard's state.
//!
//! # Invariants
//! - Every frame has one turn at least, and more only when something follows a key press in it.
//! - Taking turns allocates nothing.

use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;

use crate::world_pointer::WorldPointer;

/// The systems that act on one turn of the frame's clicks and keys.
#[derive(ScheduleLabel, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputTurn;

/// Runs [`InputTurn`] for each turn of the frame, the first even when nothing happened.
pub fn take_turns(world: &mut World) {
    loop {
        world.run_schedule(InputTurn);
        if !world.resource_mut::<WorldPointer>().next_turn() {
            return;
        }
    }
}
