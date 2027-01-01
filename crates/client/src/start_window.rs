//! The size, and on Windows the place, the player's window has when the game starts.
//!
//! # Responsibility
//! [`start_window`] decides them from the screens: [`START_SIZE`] where that fits, and a smaller,
//! maximised window where it does not, as on a laptop at twice the scale. [`StartWindowPlugin`]
//! carries it out. Only the player's own start adds the plugin; tools, tests and screenshots keep
//! the exact size they ask for.
//!
//! A maximised window keeps, for the Restore button, the size and place it had before. Windows
//! picks that place for a window of the usual size, so a window nearly as large as the screen hangs
//! off it once restored, the title bar's buttons out of reach. There the window is therefore placed
//! at the screen's top left before it opens. Elsewhere the system keeps choosing: openbox and `KWin`
//! put a restored window whole on the screen by themselves, and macOS centres a window that has no
//! position, whereas winit would apply one to its content and leave the title bar above the screen.

use bevy::prelude::*;
use bevy::window::{Monitor, PrimaryMonitor, PrimaryWindow, RawHandleWrapper};

/// The size of the game's window, in points (logical pixels), where the screen has room for it.
pub const START_SIZE: Vec2 = Vec2::new(1280.0, 720.0);

/// What a screen needs beside the picture of a window, in points: across, the borders and the step
/// from the corner at which Windows places a new window; down, a title bar (about 32) and a task
/// bar (48 on Windows 11), and a few points to spare (at 150 % a window without them ended 1 pixel
/// above the task bar).
const SURROUNDINGS: Vec2 = Vec2::new(32.0, 88.0);

/// Whether this system is given the place of a maximised window; see the module.
const PLACES_THE_WINDOW: bool = cfg!(windows);

/// A screen, as the system describes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Its size in physical pixels.
    pub pixels: UVec2,
    /// Physical pixels for each point.
    pub scale: f64,
    /// Its top left on the desktop, in physical pixels.
    pub corner: IVec2,
    /// Whether the system calls it the primary one.
    pub primary: bool,
}

impl Screen {
    /// The largest window, in points, that this screen shows whole, or `None` when the system
    /// gives the screen no usable size.
    fn room(&self) -> Option<Vec2> {
        let room = (self.pixels.as_dvec2() / self.scale).as_vec2() - SURROUNDINGS;
        (room.is_finite() && room.min_element() > 0.0).then_some(room)
    }
}

/// The window the game starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartWindow {
    /// Its size in points; for a maximised window, the size it has when it is no longer maximised.
    pub size: Vec2,
    /// `Some` when it starts maximised: the top left, on the desktop in physical pixels, of the
    /// screen that decided, where the window is before it is maximised.
    pub maximised_at: Option<IVec2>,
}

/// The window to start with on these `screens`.
///
/// The primary screen decides. Without a primary one the window may open on any, so it fits all of
/// them, and a maximised one is placed on the screen nearest the desktop's origin, which is where
/// systems put their main screen. Without a usable screen it is [`START_SIZE`].
#[must_use]
pub fn start_window(screens: &[Screen]) -> StartWindow {
    let (room, corner) = deciding(screens).unwrap_or((START_SIZE, IVec2::ZERO));
    let size = START_SIZE.min(room).floor();
    StartWindow {
        size,
        maximised_at: (size != START_SIZE).then_some(corner),
    }
}

/// The room, in points, that the window must fit, and the corner of the screen it belongs to.
fn deciding(screens: &[Screen]) -> Option<(Vec2, IVec2)> {
    let usable = |screen: &Screen| Some((screen.room()?, screen.corner));
    let mut primary = screens.iter().filter(|screen| screen.primary);
    if let Some(found) = primary.find_map(usable) {
        return Some(found);
    }
    let all = screens.iter().filter_map(usable);
    let room = all.clone().map(|(room, _)| room).reduce(Vec2::min)?;
    let corner = all
        .map(|(_, corner)| corner)
        .min_by_key(|corner| (corner.abs().element_sum(), corner.x, corner.y))?;
    Some((room, corner))
}

/// Where an unopened window is put, on a system that `places` it or not.
fn window_position(start: StartWindow, places: bool) -> WindowPosition {
    match start.maximised_at {
        Some(corner) if places => WindowPosition::At(corner),
        _ => WindowPosition::Automatic,
    }
}

/// Opens the primary window as [`start_window`] says.
///
/// Bevy learns the screens immediately before it opens the first window, so the size and place are
/// set between the two and the window never has another. Bevy can ask for a maximised window only
/// once it is open; that happens in the first update, before the first picture.
pub struct StartWindowPlugin;

impl Plugin for StartWindowPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(size_unopened_window)
            .add_systems(Startup, maximise_window);
    }
}

/// The screens Bevy knows.
type Screens<'w, 's> = Query<'w, 's, (&'static Monitor, Has<PrimaryMonitor>)>;

fn start_window_here(screens: &Screens<'_, '_>) -> StartWindow {
    let screens: Vec<Screen> = screens
        .iter()
        .map(|(monitor, primary)| Screen {
            pixels: monitor.physical_size(),
            scale: monitor.scale_factor,
            corner: monitor.physical_position,
            primary,
        })
        .collect();
    start_window(&screens)
}

/// Sizes and places the window anew with each screen that becomes known, until the window is open.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn size_unopened_window(
    _known: Trigger<'_, OnAdd, (Monitor, PrimaryMonitor)>,
    screens: Screens<'_, '_>,
    mut windows: Query<'_, '_, &mut Window, (With<PrimaryWindow>, Without<RawHandleWrapper>)>,
) {
    let start = start_window_here(&screens);
    for mut window in &mut windows {
        window.resolution.set(start.size.x, start.size.y);
        window.position = window_position(start, PLACES_THE_WINDOW);
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn maximise_window(
    screens: Screens<'_, '_>,
    mut windows: Query<'_, '_, &mut Window, With<PrimaryWindow>>,
) {
    if start_window_here(&screens).maximised_at.is_some() {
        for mut window in &mut windows {
            window.set_maximized(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(width: u32, height: u32, scale: f64) -> Screen {
        Screen {
            pixels: UVec2::new(width, height),
            scale,
            corner: IVec2::ZERO,
            primary: true,
        }
    }

    fn maximised(width: f32, height: f32) -> StartWindow {
        StartWindow {
            size: Vec2::new(width, height),
            maximised_at: Some(IVec2::ZERO),
        }
    }

    const USUAL: StartWindow = StartWindow {
        size: START_SIZE,
        maximised_at: None,
    };

    #[test]
    fn a_window_that_does_not_fit_its_screen_starts_smaller_and_maximised() {
        for (screen, expected) in [
            (screen(1920, 1080, 1.0), USUAL),
            (screen(1920, 1080, 1.25), USUAL),
            (screen(1920, 1080, 1.5), maximised(1248.0, 632.0)),
            (screen(1920, 1080, 2.0), maximised(928.0, 452.0)),
            (screen(2560, 1600, 2.0), maximised(1248.0, 712.0)),
            (screen(1366, 768, 1.0), maximised(1280.0, 680.0)),
        ] {
            assert_eq!(start_window(&[screen]), expected, "{screen:?}");
        }
    }

    #[test]
    fn a_window_without_a_usable_screen_has_the_usual_size() {
        assert_eq!(start_window(&[]), USUAL);
        for unusable in [
            screen(0, 0, 1.0),
            screen(1, 1, 1.0),
            screen(1920, 1080, 0.0),
        ] {
            assert_eq!(start_window(&[unusable]), USUAL, "{unusable:?}");
        }
    }

    #[test]
    fn the_primary_screen_decides_and_without_one_the_window_fits_all() {
        let large = screen(2560, 1440, 1.0);
        let small = Screen {
            primary: false,
            ..screen(1920, 1080, 2.0)
        };
        assert_eq!(start_window(&[small, large]), USUAL);
        let large = Screen {
            primary: false,
            ..large
        };
        assert_eq!(start_window(&[large, small]), maximised(928.0, 452.0));
    }

    #[test]
    fn a_maximised_window_is_placed_at_the_corner_of_the_screen_that_decided() {
        let at = |corner, screen| Screen { corner, ..screen };
        let secondary = |screen| Screen {
            primary: false,
            ..screen
        };
        let small = screen(1920, 1080, 2.0);
        let other = at(IVec2::ZERO, secondary(screen(2560, 1440, 1.0)));
        let primary = at(IVec2::new(2560, 360), small);
        let start = start_window(&[other, primary]);
        assert_eq!(start.maximised_at, Some(IVec2::new(2560, 360)));
        assert_eq!(
            window_position(start, true),
            WindowPosition::At(IVec2::new(2560, 360))
        );
        assert_eq!(window_position(start, false), WindowPosition::Automatic);

        // Without a primary screen: the one nearest the desktop's origin, in any order.
        let left = at(IVec2::new(-1920, 0), secondary(small));
        let origin = at(IVec2::ZERO, secondary(small));
        for screens in [[left, origin], [origin, left]] {
            assert_eq!(start_window(&screens).maximised_at, Some(IVec2::ZERO));
        }
    }

    #[test]
    fn a_window_of_the_usual_size_is_not_placed() {
        let primary = Screen {
            corner: IVec2::new(1920, 0),
            ..screen(1920, 1080, 1.0)
        };
        let start = start_window(&[primary]);
        assert_eq!(start, USUAL);
        assert_eq!(window_position(start, true), WindowPosition::Automatic);
    }

    /// Bevy makes one screen after the other known, and marks the primary one last.
    #[test]
    fn an_unopened_window_follows_the_screens_as_they_become_known() {
        let monitor = |width, height, scale_factor| Monitor {
            name: None,
            physical_width: width,
            physical_height: height,
            physical_position: IVec2::ZERO,
            refresh_rate_millihertz: None,
            scale_factor,
            video_modes: Vec::new(),
        };
        let mut app = App::new();
        app.add_plugins(StartWindowPlugin);
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        let opening = |app: &App| {
            let window = app.world().get::<Window>(window);
            window.map(|window| (window.resolution.size(), window.position))
        };
        let placed = if PLACES_THE_WINDOW {
            WindowPosition::At(IVec2::ZERO)
        } else {
            WindowPosition::Automatic
        };
        app.world_mut().spawn(monitor(1920, 1080, 2.0));
        assert_eq!(opening(&app), Some((Vec2::new(928.0, 452.0), placed)));
        let primary = app.world_mut().spawn(monitor(2560, 1440, 1.0)).id();
        app.world_mut().entity_mut(primary).insert(PrimaryMonitor);
        assert_eq!(opening(&app), Some((START_SIZE, WindowPosition::Automatic)));
    }
}
