//! The mouse on the world and the keys around it, in the order the player used them.
//!
//! # Responsibility
//! At a few pictures a second a click and the move after it share a frame, and then the window's
//! cursor and `ButtonInput` say only where the cursor went and that some button changed.
//! [`WorldPointer`] holds the frame's ordered [`WindowEvent`]s instead, as [`InputStep`]s: each
//! press with the place on the world it was made at, unless a panel lay there, and each change
//! with the modifier keys held at that moment. Everything that clicks or scrolls on the world, and
//! every key whose effect a click can meet, is taken from here.
//!
//! # Turns
//! Clicks and keys are read by different systems, so the battle input runs them once per *turn*
//! ([`take_turns`](crate::battle_input::turns::take_turns)): a turn is the steps up to and with the
//! next key press. Within it the mouse acts first and the key last, which is their true order.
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

use std::ops::Range;

use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::window::WindowEvent;

use crate::camera::wheel_lines;
use crate::input_bindings::{ALT_MODIFIERS, CONTROL_MODIFIERS, SHIFT_MODIFIERS};

/// The modifier keys held at one moment, one bit for each of [`Self::KEYS`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldModifiers(u8);

impl HeldModifiers {
    /// Shift's, Ctrl's and Alt's two keys; the place of a key is its bit.
    const KEYS: [[KeyCode; 2]; 3] = [SHIFT_MODIFIERS, CONTROL_MODIFIERS, ALT_MODIFIERS];

    /// The modifiers `keyboard` says are held.
    fn of(keyboard: &ButtonInput<KeyCode>) -> Self {
        let mut held = Self::default();
        for &key in Self::KEYS.iter().flatten() {
            held.note(key, keyboard.pressed(key));
        }
        held
    }

    /// Notes that `key` went down or up. Returns `false` when it is no modifier.
    fn note(&mut self, key: KeyCode, pressed: bool) -> bool {
        let Some(place) = Self::KEYS.iter().flatten().position(|known| *known == key) else {
            return false;
        };
        let bit = 1 << place;
        self.0 = if pressed { self.0 | bit } else { self.0 & !bit };
        true
    }

    /// Whether a Shift key is held.
    #[must_use]
    pub const fn shift(self) -> bool {
        self.0 & 0b00_0011 != 0
    }

    /// Whether a Ctrl key is held.
    #[must_use]
    pub const fn control(self) -> bool {
        self.0 & 0b00_1100 != 0
    }

    /// Whether an Alt key is held.
    #[must_use]
    pub const fn alt(self) -> bool {
        self.0 & 0b11_0000 != 0
    }
}

/// One change of the mouse or the keyboard on the primary window, with the modifiers held then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputStep {
    /// What changed.
    pub change: PointerStep,
    /// The modifiers held once it had changed.
    pub held: HeldModifiers,
}

/// What an [`InputStep`] changed. Places are logical window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerStep {
    /// The cursor moved to this place inside the window.
    Moved(Vec2),
    /// A button went down.
    Pressed {
        /// The button.
        button: MouseButton,
        /// Where the cursor stood, if the press is the world's: inside the window, with nothing of
        /// the interface there, while the world takes input.
        on_world: Option<Vec2>,
    },
    /// A button went up, wherever the cursor was.
    Released(MouseButton),
    /// The wheel turned by this many lines while the cursor was on the world.
    Scrolled(f32),
    /// A key that is no modifier went down. Repeats of a held key are left out.
    KeyPressed(KeyCode),
    /// A modifier key went down or up; [`InputStep::held`] says what is held now.
    Modifier,
}

/// This frame's [`InputStep`]s, oldest first, and the turn that is acted on.
#[derive(Resource, Debug, Default)]
pub struct WorldPointer {
    steps: Vec<InputStep>,
    /// The steps of the current turn.
    turn: Range<usize>,
    /// The window's cursor at the end of the previous frame, in logical window pixels.
    last_cursor: Option<Vec2>,
    /// The modifiers held at the end of the previous frame.
    held: HeldModifiers,
}

impl WorldPointer {
    /// The whole frame's changes, oldest first.
    #[must_use]
    pub fn steps(&self) -> &[InputStep] {
        &self.steps
    }

    /// The changes of the current turn, oldest first.
    #[must_use]
    pub fn turn(&self) -> &[InputStep] {
        self.steps.get(self.turn.clone()).unwrap_or_default()
    }

    /// The key pressed at the end of the current turn, with the modifiers held then.
    #[must_use]
    pub fn key(&self) -> Option<(KeyCode, HeldModifiers)> {
        match self.turn().last()? {
            InputStep {
                change: PointerStep::KeyPressed(key),
                held,
            } => Some((*key, *held)),
            _ => None,
        }
    }

    /// Goes on to the next turn. Returns `false` when the frame has no more steps.
    pub(crate) fn next_turn(&mut self) -> bool {
        self.start_turn(self.turn.end);
        !self.turn.is_empty()
    }

    /// Makes the current turn the one that begins at step `start`.
    fn start_turn(&mut self, start: usize) {
        let rest = self.steps.get(start..).unwrap_or_default();
        let key = rest
            .iter()
            .position(|step| matches!(step.change, PointerStep::KeyPressed(_)));
        self.turn = start..start + key.map_or(rest.len(), |place| place + 1);
    }

    /// Replaces the steps by those of `events` on `window`, whose size is `size` and whose cursor
    /// now, after the events, is `cursor`, both in logical pixels, and begins the first turn.
    /// `keyboard` is the keyboard after the events. `on_world` tells whether a press at a place is
    /// the world's.
    pub(crate) fn read<'a>(
        &mut self,
        events: impl Iterator<Item = &'a WindowEvent>,
        (window, size): (Entity, Vec2),
        cursor: Option<Vec2>,
        keyboard: &ButtonInput<KeyCode>,
        on_world: impl Fn(Vec2) -> bool,
    ) {
        self.steps.clear();
        let bounds = Rect::from_corners(Vec2::ZERO, size);
        let mut running = self.last_cursor.or(cursor);
        for event in events {
            let change = match event {
                WindowEvent::CursorMoved(moved) if moved.window == window => {
                    running = Some(moved.position).filter(|at| bounds.contains(*at));
                    running.map(PointerStep::Moved)
                }
                WindowEvent::CursorLeft(left) if left.window == window => {
                    running = None;
                    None
                }
                WindowEvent::MouseButtonInput(input) if input.window == window => {
                    let button = input.button;
                    Some(match input.state {
                        ButtonState::Released => PointerStep::Released(button),
                        ButtonState::Pressed => PointerStep::Pressed {
                            button,
                            on_world: running.filter(|at| on_world(*at)),
                        },
                    })
                }
                WindowEvent::MouseWheel(wheel) if wheel.window == window => running
                    .filter(|at| on_world(*at))
                    .map(|_| PointerStep::Scrolled(wheel_lines(wheel.y, wheel.unit))),
                WindowEvent::KeyboardInput(input) if input.window == window => {
                    let pressed = input.state.is_pressed();
                    if self.held.note(input.key_code, pressed) {
                        Some(PointerStep::Modifier)
                    } else {
                        (pressed && !input.repeat)
                            .then_some(PointerStep::KeyPressed(input.key_code))
                    }
                }
                _ => None,
            };
            let held = self.held;
            self.steps
                .extend(change.map(|change| InputStep { change, held }));
        }
        self.last_cursor = cursor;
        // The keyboard's state is authoritative again after the events, which also recovers from
        // a release that went to another window.
        self.held = HeldModifiers::of(keyboard);
        self.start_turn(0);
    }

    /// Drops the steps, the cursor and the modifiers, as without a window.
    pub(crate) fn forget(&mut self) {
        self.steps.clear();
        self.turn = 0..0;
        self.last_cursor = None;
        self.held = HeldModifiers::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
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

    fn key(key_code: KeyCode, state: ButtonState, repeat: bool) -> WindowEvent {
        WindowEvent::KeyboardInput(KeyboardInput {
            key_code,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state,
            repeat,
            window: window(),
        })
    }

    /// Where on the world each press of `events` was made, the world lying left of x = 15.
    fn presses(pointer: &mut WorldPointer, events: &[WindowEvent], end: f32) -> Vec<Option<f32>> {
        let end = Some(Vec2::new(end, 0.0));
        let keyboard = ButtonInput::default();
        pointer.read(events.iter(), (window(), SIZE), end, &keyboard, |at| {
            at.x < 15.0
        });
        let steps = pointer.steps().iter();
        steps
            .filter_map(|step| match step.change {
                PointerStep::Pressed { on_world, .. } => Some(on_world.map(|at| at.x)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn each_press_has_the_place_on_the_world_it_was_made_at() {
        let mut pointer = WorldPointer::default();
        let events = [
            moved(window(), 10.0),
            button(window(), ButtonState::Pressed),
            button(window(), ButtonState::Released),
            moved(window(), 20.0),
            button(window(), ButtonState::Pressed),
            moved(window(), 30.0),
        ];
        assert_eq!(presses(&mut pointer, &events, 30.0), [Some(10.0), None]);
        // Before the next frame's first move, the cursor is where this frame left it.
        let next = [button(window(), ButtonState::Pressed), moved(window(), 5.0)];
        assert_eq!(presses(&mut pointer, &next, 5.0), [None]);
        assert_eq!(presses(&mut pointer, &next, 30.0), [Some(5.0)]);
        assert_eq!(presses(&mut pointer, &[], 5.0), [], "nothing is replayed");
    }

    #[test]
    fn presses_outside_the_window_are_not_the_worlds_and_other_windows_are_left_out() {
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
        assert_eq!(presses(&mut pointer, &events, 11.0), [None, None]);
        assert_eq!(
            pointer.steps().last().map(|step| step.change),
            Some(PointerStep::Released(MouseButton::Right)),
            "a release counts wherever it happens"
        );
    }

    #[test]
    fn a_turn_ends_with_a_key_and_every_step_has_the_modifiers_held_then() {
        use ButtonState::{Pressed, Released};
        let events = [
            moved(window(), 10.0),
            key(KeyCode::ShiftLeft, Pressed, false),
            key(KeyCode::ShiftRight, Pressed, false),
            key(KeyCode::ShiftLeft, Released, false),
            button(window(), Pressed),
            key(KeyCode::KeyQ, Pressed, false),
            key(KeyCode::KeyQ, Pressed, true),
            key(KeyCode::ShiftRight, Released, false),
            button(window(), Pressed),
            key(KeyCode::ControlLeft, Pressed, false),
            key(KeyCode::KeyE, Pressed, false),
            key(KeyCode::KeyR, Pressed, false),
        ];
        let mut pointer = WorldPointer::default();
        presses(&mut pointer, &events, 10.0);
        let mut turns = Vec::new();
        loop {
            // The turn's button presses, by whether Shift was held, and its key with Ctrl.
            let clicks: Vec<bool> = pointer
                .turn()
                .iter()
                .filter(|step| matches!(step.change, PointerStep::Pressed { .. }))
                .map(|step| step.held.shift())
                .collect();
            let key = pointer.key().map(|(key, held)| (key, held.control()));
            turns.push((clicks, key));
            if !pointer.next_turn() {
                break;
            }
        }
        assert_eq!(
            turns,
            [
                (vec![true], Some((KeyCode::KeyQ, false))),
                (vec![false], Some((KeyCode::KeyE, true))),
                (vec![], Some((KeyCode::KeyR, true))),
            ]
        );
        assert_eq!(pointer.turn(), [], "the frame's turns are over");
        // The keyboard says that Ctrl is up again, though no release arrived.
        presses(&mut pointer, &[button(window(), Pressed)], 10.0);
        assert!(!pointer.turn()[0].held.control());
        assert_eq!(pointer.key(), None);
    }
}
