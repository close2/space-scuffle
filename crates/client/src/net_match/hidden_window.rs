//! Keeps a match over a network going while nobody can see this player's window.
//!
//! # Why
//! Some systems let a program present a picture of a hidden window only once a second: Xwayland
//! while the window is on another virtual desktop (measured), macOS while it is covered or
//! minimised (reported). Every present waits for that and every frame waits for its present, so
//! this side runs one frame a second, and both players' match a quarter of its speed.
//!
//! # How
//! While the window is hidden it has no [`RawHandleWrapper`], as Bevy does itself when Android
//! suspends a program: the renderer drops the window's surface and presents nothing, and the
//! frame loop goes on at its unfocused rate. The window counts as hidden when the system says so,
//! or, since not every system does, when it is unfocused and two frames in close succession take
//! as long as such a present. It counts as seen again when the system says so, when it gains the
//! focus, or when the pointer moves over it.
//!
//! # Limits
//! - Only while a match over a network is played. Any other battle just runs slowly unseen.
//! - A window taken for hidden that comes into view without focus or pointer keeps its last
//!   picture until it gets one of them.
//! - A system that stops the program altogether still stops the match.

use std::time::Duration;

use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow, RawHandleWrapper, WindowFocused, WindowOccluded};
use bevy::winit::{UpdateMode, WinitSettings};

use super::NetMatch;

/// A frame at least this long may have waited for a present nobody sees.
const SLOW_FRAME: Duration = Duration::from_millis(500);

/// Most time from one slow frame to the next for them to belong together.
const SLOW_SPAN: Duration = Duration::from_millis(2_500);

/// What one frame says about whether the window can be seen.
#[derive(Debug, Clone, Copy, Default)]
struct Sign {
    /// What the system said of it, if it said something.
    occluded: Option<bool>,
    /// The window gained the focus, or the pointer moved over it.
    reached: bool,
    focused: bool,
    /// Real length of the frame.
    length: Duration,
}

/// Whether the window counts as hidden.
#[derive(Debug, Default)]
struct Sight {
    hidden: bool,
    /// Time since the last slow frame, while a second one would count.
    since_slow: Option<Duration>,
}

impl Sight {
    fn observe(&mut self, sign: Sign) {
        self.since_slow = self
            .since_slow
            .map(|since| since + sign.length)
            .filter(|since| *since <= SLOW_SPAN);
        if sign.reached || sign.occluded.is_some() {
            self.hidden = !sign.reached && sign.occluded == Some(true);
            self.since_slow = None;
        } else if !sign.focused && sign.length >= SLOW_FRAME {
            self.hidden |= self.since_slow.is_some();
            self.since_slow = Some(Duration::ZERO);
        }
    }
}

/// What a window gets back when it is seen again.
struct Withdrawn {
    handle: RawHandleWrapper,
    focused_mode: Option<UpdateMode>,
}

/// The state of [`rest_hidden_window`] between frames.
#[derive(Default)]
pub struct HiddenWindow {
    sight: Sight,
    withdrawn: Option<Withdrawn>,
}

/// Takes the hidden window of a running network match from the renderer, and gives it back when
/// it is seen again or the match is over. See the [module docs](self).
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes system parameters by value, and each is one source of events"
)]
pub fn rest_hidden_window(
    mut commands: Commands<'_, '_>,
    mut state: Local<'_, HiddenWindow>,
    time: Res<'_, Time<Real>>,
    net: Option<Res<'_, NetMatch>>,
    window: Query<'_, '_, (Entity, &Window, Option<&RawHandleWrapper>), With<PrimaryWindow>>,
    mut settings: Option<ResMut<'_, WinitSettings>>,
    mut occlusions: EventReader<'_, '_, WindowOccluded>,
    mut focuses: EventReader<'_, '_, WindowFocused>,
    mut pointer: EventReader<'_, '_, CursorMoved>,
) {
    let Ok((entity, window, handle)) = window.get_single() else {
        return;
    };
    let gained_focus = focuses.read().fold(false, |_, event| event.focused);
    state.sight.observe(Sign {
        occluded: occlusions.read().last().map(|event| event.occluded),
        reached: pointer.read().count() > 0 || gained_focus,
        focused: window.focused,
        length: time.delta(),
    });
    let playing = net.is_some_and(|net| net.is_started() && net.end_reason().is_none());
    if playing && state.sight.hidden {
        let (None, Some(handle)) = (&state.withdrawn, handle) else {
            return;
        };
        info!("The window is hidden: the match goes on without drawing");
        // Without a present to wait for, a window that still has the focus would spin.
        let focused_mode = settings.as_mut().map(|settings| {
            let unfocused = settings.unfocused_mode;
            std::mem::replace(&mut settings.focused_mode, unfocused)
        });
        state.withdrawn = Some(Withdrawn {
            handle: handle.clone(),
            focused_mode,
        });
        commands.entity(entity).remove::<RawHandleWrapper>();
    } else if let Some(withdrawn) = state.withdrawn.take() {
        info!("The window is drawn again");
        if let (Some(settings), Some(mode)) = (settings.as_mut(), withdrawn.focused_mode) {
            settings.focused_mode = mode;
        }
        commands.entity(entity).insert(withdrawn.handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// Whether the window counts as hidden after unfocused frames of these lengths in ms.
    fn after(sight: &mut Sight, focused: bool, frames: &[u64]) -> bool {
        for length in frames {
            sight.observe(Sign {
                focused,
                length: Duration::from_millis(*length),
                ..Sign::default()
            });
        }
        sight.hidden
    }

    #[test]
    fn two_slow_frames_close_together_hide_an_unfocused_window_only() {
        assert!(after(&mut Sight::default(), false, &[1_000, 16, 16, 1_000]));
        assert!(!after(&mut Sight::default(), true, &[1_000, 1_000, 1_000]));
        // A machine that hesitates now and then, and one that is slow all the time.
        assert!(!after(
            &mut Sight::default(),
            false,
            &[900, 499, 499, 499, 499, 900]
        ));
        assert!(!after(&mut Sight::default(), false, &[400; 20]));
    }

    #[test]
    fn a_hidden_window_is_seen_again_by_focus_pointer_or_word_of_the_system() {
        let reached = Sign {
            reached: true,
            length: SECOND,
            ..Sign::default()
        };
        let told = |occluded| Sign {
            occluded: Some(occluded),
            ..Sign::default()
        };
        for sign in [reached, told(false)] {
            let mut sight = Sight::default();
            sight.observe(told(true));
            assert!(sight.hidden);
            assert!(after(&mut sight, false, &[16; 200]), "it stays hidden");
            sight.observe(sign);
            assert!(!sight.hidden);
            assert!(
                !after(&mut sight, false, &[1_000]),
                "one slow frame counts for nothing"
            );
        }
    }
}
