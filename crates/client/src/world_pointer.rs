//! The mouse on the world, in the order and at the places the buttons changed.
//!
//! # Responsibility
//! At a few pictures a second a click and the move after it share a frame, and then the window's
//! cursor and `ButtonInput` say only where the cursor went and that some button changed.
//! [`WorldPointer`] holds the frame's ordered [`WindowEvent`]s instead, as [`PointerStep`]s: each
//! press with the place it was made at and whether the world, rather than a panel, lay there.
//! Everything that clicks on the world takes its presses from here.
//!
//! # How it fits
//! [`sample_input_ownership`](crate::input_policy::sample_input_ownership) writes the steps
//! once a frame, because the same test decides who owns the pointer now and who owned it at a
//! press. What egui needs to answer clicks is [`crate::interface_pointer`]'s.
//!
//! # Invariants
//! - Every frame's steps replace the last frame's, so a press nobody acted on is never replayed.
//! - The running cursor starts where the window's cursor stood at the end of the previous frame,
//!   which is where the cursor is until this frame's first `CursorMoved`.
//! - The steps keep their allocation, so a steady frame allocates nothing.

use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::window::WindowEvent;

/// One change of the mouse on the primary window. Places are logical window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerStep {
    /// The cursor moved to this place inside the window.
    Moved(Vec2),
    /// A button went down while the cursor was inside the window.
    Pressed {
        /// The button.
        button: MouseButton,
        /// Where the cursor stood.
        at: Vec2,
        /// Whether the press is the world's: nothing of the interface lies there, and the world
        /// takes input.
        on_world: bool,
    },
    /// A button went up, wherever the cursor was.
    Released(MouseButton),
}

/// This frame's [`PointerStep`]s, oldest first.
#[derive(Resource, Debug, Default)]
pub struct WorldPointer {
    steps: Vec<PointerStep>,
    /// The window's cursor at the end of the previous frame, in logical window pixels.
    last_cursor: Option<Vec2>,
}

impl WorldPointer {
    /// This frame's changes, oldest first.
    #[must_use]
    pub fn steps(&self) -> &[PointerStep] {
        &self.steps
    }

    /// Replaces the steps by those of `events` on `window`, whose size is `size` and whose cursor
    /// now, after the events, is `cursor`, both in logical pixels. `on_world` tells whether a
    /// press at a place is the world's.
    pub(crate) fn read<'a>(
        &mut self,
        events: impl Iterator<Item = &'a WindowEvent>,
        (window, size): (Entity, Vec2),
        cursor: Option<Vec2>,
        on_world: impl Fn(Vec2) -> bool,
    ) {
        self.steps.clear();
        let bounds = Rect::from_corners(Vec2::ZERO, size);
        let mut running = self.last_cursor.or(cursor);
        for event in events {
            match event {
                WindowEvent::CursorMoved(moved) if moved.window == window => {
                    running = Some(moved.position).filter(|at| bounds.contains(*at));
                    self.steps.extend(running.map(PointerStep::Moved));
                }
                WindowEvent::CursorLeft(left) if left.window == window => running = None,
                WindowEvent::MouseButtonInput(input) if input.window == window => {
                    let button = input.button;
                    self.steps.extend(match input.state {
                        ButtonState::Released => Some(PointerStep::Released(button)),
                        ButtonState::Pressed => running.map(|at| PointerStep::Pressed {
                            button,
                            at,
                            on_world: on_world(at),
                        }),
                    });
                }
                _ => {}
            }
        }
        self.last_cursor = cursor;
    }

    /// Drops the steps and the cursor, as without a window.
    pub(crate) fn forget(&mut self) {
        self.steps.clear();
        self.last_cursor = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::mouse::MouseButtonInput;
    use bevy::window::{CursorLeft, CursorMoved};

    const SIZE: Vec2 = Vec2::new(100.0, 50.0);

    fn window() -> Entity {
        Entity::from_raw(7)
    }

    fn moved(window: Entity, x: f32) -> WindowEvent {
        WindowEvent::CursorMoved(CursorMoved {
            window,
            position: Vec2::new(x, 0.0),
            delta: None,
        })
    }

    fn button(window: Entity, state: ButtonState) -> WindowEvent {
        WindowEvent::MouseButtonInput(MouseButtonInput {
            button: MouseButton::Right,
            state,
            window,
        })
    }

    /// The place and owner of each press of `events`, the world lying left of x = 15.
    fn presses(pointer: &mut WorldPointer, events: &[WindowEvent], end: f32) -> Vec<(f32, bool)> {
        let end = Some(Vec2::new(end, 0.0));
        pointer.read(events.iter(), (window(), SIZE), end, |at| at.x < 15.0);
        let steps = pointer.steps().iter();
        steps
            .filter_map(|step| match step {
                PointerStep::Pressed { at, on_world, .. } => Some((at.x, *on_world)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn each_press_has_the_place_and_owner_it_was_made_with() {
        let mut pointer = WorldPointer::default();
        let events = [
            moved(window(), 10.0),
            button(window(), ButtonState::Pressed),
            button(window(), ButtonState::Released),
            moved(window(), 20.0),
            button(window(), ButtonState::Pressed),
            moved(window(), 30.0),
        ];
        assert_eq!(
            presses(&mut pointer, &events, 30.0),
            [(10.0, true), (20.0, false)]
        );
        // Before the next frame's first move, the cursor is where this frame left it.
        let next = [button(window(), ButtonState::Pressed), moved(window(), 5.0)];
        assert_eq!(presses(&mut pointer, &next, 5.0), [(30.0, false)]);
        assert_eq!(presses(&mut pointer, &[], 5.0), [], "nothing is replayed");
    }

    #[test]
    fn presses_outside_the_window_and_on_other_windows_are_left_out() {
        let other = Entity::from_raw(8);
        let events = [
            moved(window(), 10.0),
            moved(other, 12.0),
            button(other, ButtonState::Pressed),
            moved(window(), -4.0),
            button(window(), ButtonState::Pressed),
            moved(window(), 11.0),
            WindowEvent::CursorLeft(CursorLeft { window: window() }),
            button(window(), ButtonState::Pressed),
            button(window(), ButtonState::Released),
        ];
        let mut pointer = WorldPointer::default();
        assert_eq!(presses(&mut pointer, &events, 11.0), []);
        assert_eq!(
            pointer.steps().last(),
            Some(&PointerStep::Released(MouseButton::Right)),
            "a release counts wherever it happens"
        );
    }
}
