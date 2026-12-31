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
//! frame loop goes on at its unfocused rate. What is drawn into an image and not into the window is not
//! dropped with it: [`Unseen`] tells whoever draws such a picture to leave it. The window counts as hidden
//! - while it is minimised. Each frame of a match asks the system, since not every system sends
//!   word of it; Wayland cannot say;
//! - when the system says that it is covered;
//! - since not every system says so, when it is unfocused and two frames that wait as long as such
//!   a present follow each other closely.
//!
//! It counts as seen again when it is restored from being minimised, when the system says so, when
//! it gains the focus, or when the pointer moves over it. While it is minimised none of the others
//! count.
//!
//! # Limits
//! - Only while a match over a network is played. Any other battle just runs slowly unseen.
//! - A window taken for hidden that comes into view without focus or pointer keeps its last
//!   picture until it gets one of them.
//! - A system that stops the program altogether still stops the match.

use std::time::Duration;

use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow, RawHandleWrapper, WindowFocused, WindowOccluded};
use bevy::winit::{UpdateMode, WinitSettings, WinitWindows};

use super::NetMatch;

/// A frame at least this long may have waited for a present nobody sees.
const SLOW_FRAME: Duration = Duration::from_millis(500);

/// Most time between two slow frames, the frames themselves not counted, for them to belong
/// together.
const SLOW_SPAN: Duration = Duration::from_millis(2_500);

/// What one frame says about whether the window can be seen.
#[derive(Debug, Clone, Copy, Default)]
struct Sign {
    /// Whether it is minimised now, on a system that can say.
    minimised: Option<bool>,
    /// What the system said of its being covered, if it said something this frame.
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
    /// What the system last said of its being minimised.
    minimised: bool,
    /// Time since the end of the last slow frame, while a second one would count.
    since_slow: Option<Duration>,
}

impl Sight {
    fn observe(&mut self, sign: Sign) {
        let restored = self.minimised && sign.minimised == Some(false);
        self.minimised = sign.minimised.unwrap_or(self.minimised);
        if sign.minimised == Some(true) {
            self.hidden = true;
            self.since_slow = None;
        } else if restored || sign.reached || sign.occluded.is_some() {
            self.hidden = !sign.reached && sign.occluded == Some(true);
            self.since_slow = None;
        } else if !sign.focused && sign.length >= SLOW_FRAME {
            self.hidden |= self.since_slow.is_some();
            self.since_slow = Some(Duration::ZERO);
        } else {
            self.since_slow = self
                .since_slow
                .map(|since| since + sign.length)
                .filter(|since| *since <= SLOW_SPAN);
        }
    }
}

/// Marks the window while the renderer does not have it, since nobody can see it.
#[derive(Component, Debug)]
pub struct Unseen;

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
    winit: Option<NonSend<'_, WinitWindows>>,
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
    let playing = net.is_some_and(|net| net.is_started() && net.end_reason().is_none());
    // On X11 the question is a round trip to the server: only a match asks it.
    let minimised = winit
        .filter(|_| playing)
        .and_then(|windows| windows.get_window(entity)?.is_minimized());
    state.sight.observe(Sign {
        minimised,
        occluded: occlusions.read().last().map(|event| event.occluded),
        reached: pointer.read().count() > 0 || gained_focus,
        focused: window.focused,
        length: time.delta(),
    });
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
        commands
            .entity(entity)
            .remove::<RawHandleWrapper>()
            .insert(Unseen);
    } else if let Some(withdrawn) = state.withdrawn.take() {
        info!("The window is drawn again");
        if let (Some(settings), Some(mode)) = (settings.as_mut(), withdrawn.focused_mode) {
            settings.focused_mode = mode;
        }
        commands
            .entity(entity)
            .insert(withdrawn.handle)
            .remove::<Unseen>();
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
            &[900, 499, 499, 499, 499, 499, 499, 900]
        ));
        assert!(!after(&mut Sight::default(), false, &[400; 20]));
    }

    #[test]
    fn frames_longer_than_the_span_still_make_a_pair() {
        assert!(after(&mut Sight::default(), false, &[4_000, 4_000]));
        assert!(after(&mut Sight::default(), false, &[4_000, 16, 4_000]));
    }

    /// A frame of an unfocused window in which the system says `minimised`.
    fn said(minimised: Option<bool>) -> Sign {
        Sign {
            minimised,
            length: Duration::from_millis(16),
            ..Sign::default()
        }
    }

    #[test]
    fn a_minimised_window_is_hidden_at_once_and_stays_so_until_restored() {
        let mut sight = Sight::default();
        sight.observe(said(Some(true)));
        assert!(sight.hidden);
        for sign in [
            Sign {
                reached: true,
                focused: true,
                ..said(Some(true))
            },
            Sign {
                occluded: Some(false),
                ..said(Some(true))
            },
            said(None),
        ] {
            sight.observe(sign);
            assert!(sight.hidden, "{sign:?} does not show a minimised window");
        }
        sight.observe(said(Some(false)));
        assert!(!sight.hidden, "restoring it without focus shows it");
    }

    #[test]
    fn a_window_that_is_not_minimised_is_judged_by_the_other_signs() {
        // Covered, or on another desktop: the system's "not minimised" says nothing of it.
        for minimised in [Some(false), None] {
            let mut sight = Sight::default();
            let slow = Sign {
                length: SECOND,
                ..said(minimised)
            };
            sight.observe(slow);
            sight.observe(slow);
            sight.observe(said(minimised));
            assert!(sight.hidden, "{minimised:?}");
            sight.observe(Sign {
                reached: true,
                ..said(minimised)
            });
            assert!(!sight.hidden, "{minimised:?}");
        }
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
