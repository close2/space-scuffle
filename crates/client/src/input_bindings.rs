//! The single table of keys the game client reads while the world owns the keyboard.
//!
//! # Responsibility
//! Names every camera and battle key in one place, so a new binding is checked against all the
//! others. [`crate::camera`] and [`crate::battle_input`] read these constants and spell no key of
//! their own.
//!
//! # Invariants
//! - No key appears in two entries of [`ACTION_KEYS`]; a unit test enforces this. WASD pans the
//!   camera, which is why Hold and Stop do not use the `StarCraft` II `H` and `S` pair verbatim:
//!   `S` belongs to panning, so Stop uses [`STOP_KEY`].
//! - [`COMMAND_CARD_KEYS`] belong to card positions, never to a unit, so what a key does depends
//!   only on what the card shows there.
//! - Modifiers change what a key does but are not actions of their own.
//!
//! The map editor has its own tool shortcuts and is deliberately outside this table.

use bevy::prelude::*;

/// Pans the camera toward the top of the screen.
pub const PAN_FORWARD_KEYS: [KeyCode; 2] = [KeyCode::KeyW, KeyCode::ArrowUp];

/// Pans the camera toward the bottom of the screen.
pub const PAN_BACK_KEYS: [KeyCode; 2] = [KeyCode::KeyS, KeyCode::ArrowDown];

/// Pans the camera toward the left of the screen.
pub const PAN_LEFT_KEYS: [KeyCode; 2] = [KeyCode::KeyA, KeyCode::ArrowLeft];

/// Pans the camera toward the right of the screen.
pub const PAN_RIGHT_KEYS: [KeyCode; 2] = [KeyCode::KeyD, KeyCode::ArrowRight];

/// Recalls a camera bookmark; with the modifiers of [`KeyboardSystem::stores_camera_place`] held,
/// saves it.
pub const CAMERA_BOOKMARK_KEYS: [KeyCode; 4] = [KeyCode::F1, KeyCode::F2, KeyCode::F3, KeyCode::F4];

/// The kind of system whose keyboard the client reads. As a resource it stands in for the system
/// the client was built for.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardSystem {
    /// macOS, which keeps Ctrl with F1 to F4 for itself.
    Mac,
    /// Windows and Linux.
    WindowsOrLinux,
}

impl KeyboardSystem {
    /// The system this client was built for.
    pub const BUILT_FOR: Self = if cfg!(target_os = "macos") {
        Self::Mac
    } else {
        Self::WindowsOrLinux
    };

    /// Whether the held modifiers make one of the [`CAMERA_BOOKMARK_KEYS`] save the place in view.
    /// Ctrl does everywhere. Shift does on a Mac only: elsewhere players hold it to queue orders
    /// and press these keys meanwhile to look at where the next order goes. Alt is not free, as
    /// Alt+F4 closes the window.
    #[must_use]
    pub fn stores_camera_place(self, keyboard: &ButtonInput<KeyCode>) -> bool {
        any_pressed(keyboard, &CONTROL_MODIFIERS)
            || self == Self::Mac && any_pressed(keyboard, &SHIFT_MODIFIERS)
    }

    /// How [`PLAYER_CONTROLS`] names storing a camera place and looking at it.
    #[must_use]
    pub const fn camera_place_control(self) -> &'static str {
        match self {
            Self::Mac => "Shift + F1–F4, then F1–F4",
            Self::WindowsOrLinux => "Ctrl + F1–F4, then F1–F4",
        }
    }
}

/// Selects the player's whole army. `StarCraft` II's `F2` holds a camera bookmark here, so this is
/// the next function key free.
pub const ARMY_KEY: KeyCode = KeyCode::F5;

/// Orders the selected units to hold position.
pub const HOLD_POSITION_KEY: KeyCode = KeyCode::KeyH;

/// Orders the selected units to stop.
pub const STOP_KEY: KeyCode = KeyCode::KeyX;

/// Opens the structure list of the selected workers. The one key of the fixed Build entry,
/// whatever the faction and the rest of the selection. `B` is a card position, as is every other
/// letter near it; `U` is the one letter nothing else uses.
pub const BUILD_KEY: KeyCode = KeyCode::KeyU;

/// Cancels the selected constructions. The three cancel keys are no card position's, so a key that
/// trains, builds or casts never cancels.
pub const CANCEL_BUILD_KEY: KeyCode = KeyCode::KeyO;

/// Cancels the selection's morphs.
pub const CANCEL_MORPH_KEY: KeyCode = KeyCode::KeyP;

/// Ends the selection's cancelable spell channels.
pub const CANCEL_CHANNEL_KEY: KeyCode = KeyCode::KeyM;

/// Sets the rally point of the selected structures: the key of each rally slot, the units' first and
/// a hall's workers' second. Every letter has another meaning on some card, so these are the two keys
/// beside [`CANCEL_CHANNEL_KEY`], which no card position and no other entry uses.
pub const RALLY_KEYS: [KeyCode; 2] = [KeyCode::Comma, KeyCode::Period];

/// Leaves a command mode or goes back one card page.
pub const CANCEL_KEY: KeyCode = KeyCode::Escape;

/// Number of command card positions.
pub const COMMAND_CARD_SLOTS: usize = 15;

/// Key of each command card position, in reading order. A position's key never depends on the unit.
pub const COMMAND_CARD_KEYS: [KeyCode; COMMAND_CARD_SLOTS] = [
    KeyCode::KeyQ,
    KeyCode::KeyE,
    KeyCode::KeyR,
    KeyCode::KeyT,
    KeyCode::KeyY,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyZ,
    KeyCode::KeyC,
    KeyCode::KeyV,
    KeyCode::KeyB,
    KeyCode::KeyN,
];

/// The letter of each [`COMMAND_CARD_KEYS`] entry, as a button shows it.
pub const COMMAND_CARD_KEY_LABELS: [&str; COMMAND_CARD_SLOTS] = [
    "Q", "E", "R", "T", "Y", "F", "G", "J", "K", "L", "Z", "C", "V", "B", "N",
];

/// The letter of [`STOP_KEY`], as a button shows it.
pub const STOP_KEY_LABEL: &str = "X";

/// The letter of [`HOLD_POSITION_KEY`], as a button shows it.
pub const HOLD_POSITION_KEY_LABEL: &str = "H";

/// The letter of [`BUILD_KEY`], as a button shows it.
pub const BUILD_KEY_LABEL: &str = "U";

/// The letter of [`CANCEL_BUILD_KEY`], as a button shows it.
pub const CANCEL_BUILD_KEY_LABEL: &str = "O";

/// The letter of [`CANCEL_MORPH_KEY`], as a button shows it.
pub const CANCEL_MORPH_KEY_LABEL: &str = "P";

/// The letter of [`CANCEL_CHANNEL_KEY`], as a button shows it.
pub const CANCEL_CHANNEL_KEY_LABEL: &str = "M";

/// The character of each [`RALLY_KEYS`] entry, as a button shows it.
pub const RALLY_KEY_LABELS: [&str; 2] = [",", "."];

/// Number of control groups, one per entry of [`CONTROL_GROUP_KEYS`].
pub const CONTROL_GROUP_COUNT: usize = 10;

/// Recalls control group `index`; with [`CONTROL_MODIFIERS`] held, assigns it, and with
/// [`SHIFT_MODIFIERS`] held, adds the selection to it.
///
/// The order matches the top row of a keyboard, so group 9 is the `0` key.
pub const CONTROL_GROUP_KEYS: [KeyCode; CONTROL_GROUP_COUNT] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
    KeyCode::Digit0,
];

/// Turns a recall into a save or an assignment, and suspends keyboard panning while held.
pub const CONTROL_MODIFIERS: [KeyCode; 2] = [KeyCode::ControlLeft, KeyCode::ControlRight];

/// Adds to the selection on a click or drag, and queues an order on a right click.
pub const SHIFT_MODIFIERS: [KeyCode; 2] = [KeyCode::ShiftLeft, KeyCode::ShiftRight];

/// Turns a key into one of the [`ALT_ACTION_KEYS`]; while held, the command card's keys do
/// nothing, so a chord never also presses a card position.
pub const ALT_MODIFIERS: [KeyCode; 2] = [KeyCode::AltLeft, KeyCode::AltRight];

/// With [`ALT_MODIFIERS`] held, toggles the minimap's terrain (`StarCraft` II's `MinimapTerrain`
/// hotkey; plan `2026-12-01-minimap` D-10).
pub const MINIMAP_TERRAIN_KEY: KeyCode = KeyCode::KeyT;

/// With [`ALT_MODIFIERS`] held, switches the minimap between player and team colours
/// (`StarCraft` II's `MinimapColors` hotkey; plan `2026-12-01-minimap` D-10).
pub const MINIMAP_COLOR_KEY: KeyCode = KeyCode::KeyF;

/// With [`ALT_MODIFIERS`] held, arms a ping: the next left press on the minimap pings there
/// (`StarCraft` II's `MinimapPing` hotkey; plan `2026-12-01-minimap` D-10). Alt + left click on
/// the minimap pings at once.
pub const MINIMAP_PING_KEY: KeyCode = KeyCode::KeyG;

/// Jumps the camera to the latest "under attack" alert, and on further presses to each older one
/// (`StarCraft` II's Space; plan `2026-12-01-minimap` D-13, S10). While an opponent's buildings
/// are revealed it goes round them once no newer alert waits.
pub const ALERT_JUMP_KEY: KeyCode = KeyCode::Space;

/// Selects the next worker with nothing to do and centres the camera on it; with
/// [`CONTROL_MODIFIERS`] held, selects all of them and leaves the camera where it is.
pub const IDLE_WORKER_KEY: KeyCode = KeyCode::KeyI;

/// The letter of [`IDLE_WORKER_KEY`], as a button shows it.
pub const IDLE_WORKER_KEY_LABEL: &str = "I";

/// Shows the next own hall with its resource field (`StarCraft` II's Backspace).
pub const BASE_KEY: KeyCode = KeyCode::Backspace;

/// Every key acted on only with [`ALT_MODIFIERS`] held, grouped by action. A chord is its own
/// binding: `Alt+T` is not the card position `T`.
pub const ALT_ACTION_KEYS: [&[KeyCode]; 3] = [
    &[MINIMAP_TERRAIN_KEY],
    &[MINIMAP_COLOR_KEY],
    &[MINIMAP_PING_KEY],
];

/// Every action key, grouped by the action that owns it.
pub const ACTION_KEYS: [&[KeyCode]; 16] = [
    &PAN_FORWARD_KEYS,
    &PAN_BACK_KEYS,
    &PAN_LEFT_KEYS,
    &PAN_RIGHT_KEYS,
    &CAMERA_BOOKMARK_KEYS,
    &[HOLD_POSITION_KEY, STOP_KEY],
    &[CANCEL_KEY],
    &[BUILD_KEY],
    &[CANCEL_BUILD_KEY, CANCEL_MORPH_KEY, CANCEL_CHANNEL_KEY],
    &RALLY_KEYS,
    &COMMAND_CARD_KEYS,
    &CONTROL_GROUP_KEYS,
    &[ALERT_JUMP_KEY],
    &[IDLE_WORKER_KEY],
    &[BASE_KEY],
    &[ARMY_KEY],
];

/// One-line summary of the battle controls, shown in the inspector.
pub const BATTLE_CONTROLS_HELP: &str = "Left click selects, drag boxes, Shift adds; double or \
Ctrl+click selects all of that type in view, F5 the whole army (twice jumps to it). Right click: \
each unit does what it can with the target (moves, attacks, follows, gathers, builds or boards), \
Shift queues; with a structure it sets the rally, and Shift adds a rally waypoint. H holds, X \
stops. U opens a worker's build list. O cancels a construction, P a morph, M a channelled spell; comma and period set a structure's rally points. Escape cancels a command mode, and closes the match menu. Ctrl+0-9 assigns a group, Shift+0-9 adds to it, 0-9 recalls it (twice jumps to it). Ctrl+F1-F4 (on a Mac, Shift) stores a camera place, F1-F4 looks at it. On the minimap, \
left click moves the camera and right click orders; Space jumps to the latest alert, I to the next idle worker (Ctrl+I selects all), Backspace to the next own base; Alt+click \
pings; Alt+F and Alt+T toggle colours and terrain.";

/// What a player's devices do, as the setup screen and the match menu list it: the control and its
/// effect.
pub const PLAYER_CONTROLS: [(&str, &str); 18] = [
    ("Left click, drag", "Select; Shift adds"),
    (
        "Double click, Ctrl + click",
        "All of that kind: in view, or of the selection",
    ),
    ("F5", "The whole army; press twice to look at it"),
    (
        "Right click",
        "Move, attack, gather or repair; sets a building's rally point",
    ),
    (
        "Buttons bottom right",
        "Train, build and use abilities; the letter is the key",
    ),
    (
        "Q, then left click",
        "Attack-move: go there and fight on the way",
    ),
    ("U", "Build: the structures a selected worker can raise"),
    (
        "W A S D, arrows, wheel",
        "Move the view, also by edges and middle drag; zoom",
    ),
    (
        KeyboardSystem::BUILT_FOR.camera_place_control(),
        "Store a place on the map and look at it again",
    ),
    (
        "Ctrl + 0–9, then 0–9",
        "Set and recall a control group; press twice to look at it",
    ),
    ("Shift + 0–9", "Add the selection to a control group"),
    ("I, Ctrl + I", "Next idle worker, or all of them"),
    ("Backspace", "Look at your base; again for the next one"),
    ("Space", "Look at the latest alert or a revealed building"),
    ("Shift", "Queue an order after the current one"),
    (
        "O, P, M",
        "Cancel a construction, a morph, a channelled spell",
    ),
    (
        "Comma, period",
        "Set the rally point of a building, of a hall's workers",
    ),
    ("Escape", "Cancel a target or placement; close the menu"),
];

/// Returns whether any key of `keys` is held.
#[must_use]
pub fn any_pressed(keyboard: &ButtonInput<KeyCode>, keys: &[KeyCode]) -> bool {
    keys.iter().any(|key| keyboard.pressed(*key))
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;

    #[test]
    fn no_key_is_bound_to_two_actions() {
        let keys: Vec<KeyCode> = ACTION_KEYS
            .iter()
            .flat_map(|group| group.iter())
            .copied()
            .collect();
        for (index, key) in keys.iter().enumerate() {
            assert!(
                !keys[index + 1..].contains(key),
                "{key:?} is bound to two actions"
            );
        }
    }

    #[test]
    fn command_card_keys_avoid_panning_hold_and_stop() {
        let reserved: Vec<KeyCode> = [
            PAN_FORWARD_KEYS.as_slice(),
            &PAN_BACK_KEYS,
            &PAN_LEFT_KEYS,
            &PAN_RIGHT_KEYS,
            &[HOLD_POSITION_KEY, STOP_KEY, CANCEL_KEY, BUILD_KEY],
        ]
        .concat();
        for key in &COMMAND_CARD_KEYS {
            assert!(
                !reserved.contains(key),
                "{key:?} is a card key and reserved"
            );
        }
    }

    #[test]
    fn every_key_label_names_its_key() {
        let keys = COMMAND_CARD_KEYS
            .iter()
            .zip(COMMAND_CARD_KEY_LABELS)
            .chain([
                (&STOP_KEY, STOP_KEY_LABEL),
                (&HOLD_POSITION_KEY, HOLD_POSITION_KEY_LABEL),
                (&IDLE_WORKER_KEY, IDLE_WORKER_KEY_LABEL),
                (&BUILD_KEY, BUILD_KEY_LABEL),
                (&CANCEL_BUILD_KEY, CANCEL_BUILD_KEY_LABEL),
                (&CANCEL_MORPH_KEY, CANCEL_MORPH_KEY_LABEL),
                (&CANCEL_CHANNEL_KEY, CANCEL_CHANNEL_KEY_LABEL),
            ]);
        for (key, label) in keys {
            assert_eq!(format!("{key:?}"), format!("Key{label}"));
        }
    }

    #[test]
    fn no_alt_chord_is_bound_to_two_actions() {
        let keys: Vec<KeyCode> = ALT_ACTION_KEYS
            .iter()
            .flat_map(|group| group.iter())
            .copied()
            .collect();
        for (index, key) in keys.iter().enumerate() {
            assert!(
                !keys[index + 1..].contains(key),
                "Alt+{key:?} is bound to two actions"
            );
        }
    }

    #[test]
    fn modifiers_are_not_action_keys() {
        for modifier in CONTROL_MODIFIERS
            .iter()
            .chain(&SHIFT_MODIFIERS)
            .chain(&ALT_MODIFIERS)
        {
            assert!(
                !ACTION_KEYS
                    .iter()
                    .chain(&ALT_ACTION_KEYS)
                    .any(|group| group.contains(modifier)),
                "{modifier:?} must stay a modifier"
            );
        }
    }

    #[test]
    fn any_pressed_reads_every_listed_key() {
        let mut keyboard = ButtonInput::<KeyCode>::default();
        assert!(!any_pressed(&keyboard, &SHIFT_MODIFIERS));
        keyboard.press(KeyCode::ShiftRight);
        assert!(any_pressed(&keyboard, &SHIFT_MODIFIERS));
        assert!(!any_pressed(&keyboard, &CONTROL_MODIFIERS));
    }
}
