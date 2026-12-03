//! Every right press of a frame, each at the cursor position it was made at.
//!
//! # Responsibility
//! At a low frame rate two right presses (typically Shift-right-clicks laying a path) can arrive
//! within one rendered frame. `ButtonInput::just_pressed` reports them as one, and the window's
//! cursor holds only the frame's last position, so one order would be issued where two were
//! given. This module reads the frame's ordered [`WindowEvent`]s instead, as
//! [`crate::camera_drag`] does: a `CursorMoved` of the primary window moves a running cursor, and
//! each right `MouseButtonInput` press is reported at the running cursor (plan
//! `2026-12-03-harvest-yields-to-queued-orders` D-7).
//!
//! # How it fits
//! [`RightPresses`] is a system parameter of
//! [`collect_pointer_intent`](super::collect_pointer_intent). The handler decides per frame
//! whether presses may order at all (pointer ownership, a selection, orders open) and issues one
//! order per reported press; this module knows nothing of orders.
//!
//! # Invariants
//! - Every frame's events are consumed, whether or not they are acted on, so a press never
//!   carries over into a later frame.
//! - The running cursor starts where the window's cursor stood at the end of the previous frame,
//!   which is where the cursor is until this frame's first `CursorMoved`.
//! - Nothing is collected: each press is reported as it is read, so a frame allocates nothing.

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::window::WindowEvent;

/// This frame's window events and the cursor where the previous frame left it.
#[derive(SystemParam)]
pub struct RightPresses<'w, 's> {
    /// The frame's window events, in the order the window backend delivered them.
    events: EventReader<'w, 's, WindowEvent>,
    /// The primary window's cursor at the end of the previous frame, in window coordinates.
    last_cursor: Local<'s, Option<Vec2>>,
}

impl RightPresses<'_, '_> {
    /// Reports each right press of the frame on `window` to `each`, at the window position the
    /// cursor stood at when it was pressed; a press while the cursor is outside the window is
    /// not reported. `cursor` is the window's cursor now, at the end of the frame's events.
    pub(crate) fn read(&mut self, window: Entity, cursor: Option<Vec2>, each: impl FnMut(Vec2)) {
        let start = (*self.last_cursor).or(cursor);
        fold_right_presses(self.events.read(), window, start, each);
        *self.last_cursor = cursor;
    }

    /// Consumes the frame's events without reporting a press, remembering `cursor`, the window's
    /// cursor now (none without a window).
    pub(crate) fn skip(&mut self, cursor: Option<Vec2>) {
        self.events.clear();
        *self.last_cursor = cursor;
    }
}

/// Folds `events` in order: a `CursorMoved` of `window` moves the running cursor, which starts at
/// `start`; a `CursorLeft` of `window` clears it; each right-button press on `window` calls
/// `each` with the running cursor, if there is one. Returns the running cursor after the last
/// event. Positions are window coordinates.
pub(crate) fn fold_right_presses<'a>(
    events: impl Iterator<Item = &'a WindowEvent>,
    window: Entity,
    start: Option<Vec2>,
    mut each: impl FnMut(Vec2),
) -> Option<Vec2> {
    events.fold(start, |running, event| match event {
        WindowEvent::CursorMoved(moved) if moved.window == window => Some(moved.position),
        WindowEvent::CursorLeft(left) if left.window == window => None,
        WindowEvent::MouseButtonInput(input)
            if input.window == window
                && input.button == MouseButton::Right
                && input.state == ButtonState::Pressed =>
        {
            if let Some(position) = running {
                each(position);
            }
            running
        }
        _ => running,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::mouse::MouseButtonInput;
    use bevy::window::{CursorLeft, CursorMoved};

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

    fn button(window: Entity, button: MouseButton, state: ButtonState) -> WindowEvent {
        WindowEvent::MouseButtonInput(MouseButtonInput {
            button,
            state,
            window,
        })
    }

    fn presses(events: &[WindowEvent], start: Option<Vec2>) -> (Vec<f32>, Option<Vec2>) {
        let mut seen = Vec::new();
        let end = fold_right_presses(events.iter(), window(), start, |p| seen.push(p.x));
        (seen, end)
    }

    #[test]
    fn each_press_is_reported_at_the_cursor_it_was_made_at() {
        let events = [
            moved(window(), 10.0),
            button(window(), MouseButton::Right, ButtonState::Pressed),
            button(window(), MouseButton::Right, ButtonState::Released),
            moved(window(), 20.0),
            button(window(), MouseButton::Right, ButtonState::Pressed),
            moved(window(), 30.0),
        ];
        assert_eq!(
            presses(&events, None),
            (vec![10.0, 20.0], Some(Vec2::new(30.0, 0.0)))
        );
    }

    #[test]
    fn a_press_before_any_move_uses_the_previous_frames_cursor() {
        let events = [button(window(), MouseButton::Right, ButtonState::Pressed)];
        assert_eq!(presses(&events, Some(Vec2::new(5.0, 0.0))).0, vec![5.0]);
        assert_eq!(presses(&events, None).0, Vec::<f32>::new());
    }

    #[test]
    fn other_buttons_releases_and_windows_are_ignored() {
        let other = Entity::from_raw(8);
        let events = [
            moved(window(), 10.0),
            button(window(), MouseButton::Left, ButtonState::Pressed),
            button(window(), MouseButton::Right, ButtonState::Released),
            moved(other, 99.0),
            button(other, MouseButton::Right, ButtonState::Pressed),
            button(window(), MouseButton::Right, ButtonState::Pressed),
        ];
        assert_eq!(presses(&events, None).0, vec![10.0]);
    }

    #[test]
    fn a_press_after_the_cursor_left_is_not_reported() {
        let events = [
            moved(window(), 10.0),
            WindowEvent::CursorLeft(CursorLeft { window: window() }),
            button(window(), MouseButton::Right, ButtonState::Pressed),
        ];
        assert_eq!(presses(&events, None), (Vec::new(), None));
    }
}
