//! Mouse clicks on the interface at any frame rate.
//!
//! # Responsibility
//! egui resolves the pointer once a frame, and two things then lose clicks on every button when
//! frames are long. [`InterfacePointerPlugin`] corrects both for the whole interface:
//! - egui takes a press held for more than 0.8 s for no click, and a few long frames between
//!   press and release take that long. The limit is lifted: a press released on the widget it
//!   began on is a click. A press that moved more than egui's `max_click_dist` is still a drag.
//! - `bevy_egui` 0.33 hands egui every cursor move of a frame ahead of its button changes, so a
//!   press and release followed by a move within one frame happen where the cursor went. Here the
//!   changes keep the order the window backend delivered them in, and what follows a click waits
//!   for the next frame, because egui finds the widget under the pointer once a frame.
//!
//! # How it fits
//! The plugin turns off `bevy_egui`'s two readers of the window's cursor and mouse buttons and
//! feeds its [`EguiInputEvent`]s instead, from the ordered [`WindowEvent`]s. It serves window
//! contexts only; the client draws no egui into an image. Clicks on the world do not pass here:
//! they are [`crate::world_pointer`]'s.
//!
//! # Invariants
//! - No change is dropped or reordered; a waiting one is given on a later frame.
//! - A frame in which the pointer only moves, or presses and holds, reaches egui at once.

use std::collections::VecDeque;

use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::window::WindowEvent;
use bevy_egui::input::{EguiContextPointerPosition, EguiInputEvent, ModifierKeysState};
use bevy_egui::{
    egui, EguiContext, EguiContextSettings, EguiGlobalSettings, EguiInputSet, EguiPreUpdateSet,
};

/// Makes every egui button answer a click also when the picture is slow. It may be added before
/// or after `EguiPlugin`.
pub struct InterfacePointerPlugin;

impl Plugin for InterfacePointerPlugin {
    fn build(&self, app: &mut App) {
        let mut settings = app.world_mut().get_resource_or_init::<EguiGlobalSettings>();
        let readers = &mut settings.input_system_settings;
        readers.run_write_window_pointer_moved_events_system = false;
        readers.run_write_pointer_button_events_system = false;
        app.init_resource::<ModifierKeysState>()
            .init_resource::<WaitingPointer>()
            .add_event::<EguiInputEvent>()
            .add_event::<WindowEvent>()
            .add_systems(
                PreUpdate,
                (
                    lift_click_time_limit
                        .after(EguiPreUpdateSet::InitContexts)
                        .before(EguiPreUpdateSet::ProcessInput),
                    feed_pointer
                        .in_set(EguiPreUpdateSet::ProcessInput)
                        .in_set(EguiInputSet::FocusContext),
                ),
            );
    }
}

/// Lets a press of any length be a click in each context as it appears.
fn lift_click_time_limit(mut contexts: Query<'_, '_, &mut EguiContext, Added<EguiContext>>) {
    for mut context in &mut contexts {
        context
            .get_mut()
            .options_mut(|options| options.input_options.max_click_duration = f64::INFINITY);
    }
}

/// One change of the mouse, as the window delivered it.
#[derive(Debug, Clone, Copy)]
enum PointerChange {
    /// The cursor moved to this place, in logical window pixels.
    Moved(Vec2),
    /// A button went down or up, with the modifier keys held then.
    Button(egui::PointerButton, ButtonState, egui::Modifiers),
}

/// The changes egui has not had yet, oldest first, each with its window.
#[derive(Resource, Default)]
struct WaitingPointer(VecDeque<(Entity, PointerChange)>);

impl WaitingPointer {
    /// Gives this frame's changes to `give`: all that wait, up to the first move after a button
    /// change, or the first press after a release, which would be a second click.
    fn next_frame(&mut self, mut give: impl FnMut(Entity, PointerChange)) {
        let (mut button_given, mut released) = (false, false);
        while let Some(&(window, change)) = self.0.front() {
            let waits = match change {
                PointerChange::Moved(_) => button_given,
                PointerChange::Button(_, ButtonState::Pressed, _) => released,
                PointerChange::Button(_, ButtonState::Released, _) => false,
            };
            if waits {
                return;
            }
            if let PointerChange::Button(_, state, _) = change {
                button_given = true;
                released |= state == ButtonState::Released;
            }
            self.0.pop_front();
            give(window, change);
        }
    }
}

/// What a context says about the pointer, and the place it last saw it.
type PointerContext = (
    &'static EguiContextSettings,
    &'static mut EguiContextPointerPosition,
);

/// The contexts that are drawn into a window.
type WindowContexts = (With<EguiContext>, With<Window>);

/// Queues the frame's cursor moves and button changes, and hands egui those of this frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn feed_pointer(
    mut events: EventReader<'_, '_, WindowEvent>,
    modifiers: Res<'_, ModifierKeysState>,
    mut waiting: ResMut<'_, WaitingPointer>,
    mut contexts: Query<'_, '_, PointerContext, WindowContexts>,
    mut inputs: EventWriter<'_, EguiInputEvent>,
) {
    let modifiers = modifiers.to_egui_modifiers();
    for event in events.read() {
        match event {
            WindowEvent::CursorMoved(moved) => {
                let change = PointerChange::Moved(moved.position);
                waiting.0.push_back((moved.window, change));
            }
            WindowEvent::MouseButtonInput(input) => {
                if let Some(button) = egui_button(input.button) {
                    let change = PointerChange::Button(button, input.state, modifiers);
                    waiting.0.push_back((input.window, change));
                }
            }
            _ => {}
        }
    }
    waiting.next_frame(|window, change| {
        let Ok((settings, mut pointer)) = contexts.get_mut(window) else {
            return;
        };
        let event = match change {
            PointerChange::Moved(position) => {
                let position = position / settings.scale_factor;
                pointer.position = egui::pos2(position.x, position.y);
                egui::Event::PointerMoved(pointer.position)
            }
            PointerChange::Button(button, state, modifiers) => egui::Event::PointerButton {
                pos: pointer.position,
                button,
                pressed: state.is_pressed(),
                modifiers,
            },
        };
        inputs.send(EguiInputEvent {
            context: window,
            event,
        });
    });
}

/// egui's name for `button`, if it has one.
fn egui_button(button: MouseButton) -> Option<egui::PointerButton> {
    match button {
        MouseButton::Left => Some(egui::PointerButton::Primary),
        MouseButton::Right => Some(egui::PointerButton::Secondary),
        MouseButton::Middle => Some(egui::PointerButton::Middle),
        MouseButton::Back => Some(egui::PointerButton::Extra1),
        MouseButton::Forward => Some(egui::PointerButton::Extra2),
        MouseButton::Other(_) => None,
    }
}
