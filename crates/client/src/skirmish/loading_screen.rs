//! Draws the screen that covers the window while a match loads.
//!
//! # Responsibility
//! [`match_loading_screen`] shows what [`MatchLoad`] is waiting for, how far it is and a way out of
//! the game, or of a match against another player, whom it names. A player who comes back into a match
//! is asked before they leave it ([`Parting`]). It covers everything, from the moment a match was asked for to its first complete
//! picture, so no half-drawn world is ever seen.
//!
//! # How it fits
//! It runs after every other window-filling surface has been laid out and lies above them: the HUD
//! of a match that is committed but not drawn yet is measured beneath it, which gives the camera
//! its viewport. [`sample_input_ownership`](crate::input_policy::sample_input_ownership) gives the
//! world no input meanwhile.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use super::faces::FactionFaces;
use super::network::draw::{draw_sign, NetGeometry};
use super::network::pace::TimeLeft;
use super::network::parting::Parting;
use super::network::view::NetButton;
use super::network::{back_out, NetScreens};
use super::SkirmishSetup;
use crate::battle_hud::forms::{self, Forms, ScreenDress};
use crate::battle_hud::look::{self, Weight};
use crate::battle_hud::model::{clock_seconds, write_clock};
use crate::battle_hud::panels::visible;
use crate::battle_hud::result::ResultArming;
use crate::runtime_battle::loading::{LoadStep, MatchLoad};

/// Width of the sheet, in points of a 1280 × 720 window.
const SHEET_WIDTH: f32 = 520.0;

/// Width of the sheet of a player who comes back into a match: room for the question whether they
/// want to leave it.
const RETURN_SHEET_WIDTH: f32 = 660.0;

/// Size of the progress bar, in the same points.
const BAR_SIZE: egui::Vec2 = egui::Vec2::new(440.0, 16.0);

/// Size of the `Exit` button, in the same points.
const EXIT_SIZE: egui::Vec2 = egui::Vec2::new(120.0, 36.0);

/// Size of the button that leaves a network match, in the same points.
const BACK_SIZE: egui::Vec2 = egui::Vec2::new(200.0, 36.0);

/// Visible rectangles of the loading screen's controls, in egui points, recorded each frame; empty
/// while nothing loads.
#[derive(Resource, Debug, Default)]
pub struct LoadingGeometry {
    /// The whole screen.
    pub screen: Option<egui::Rect>,
    /// The button that leaves the game.
    pub exit: Option<egui::Rect>,
    /// The button that leaves a match against another player for the setup screen.
    pub back: Option<egui::Rect>,
    /// Whether these buttons, or those of the question whether to leave, take input on this frame.
    pub ready: bool,
}

/// What the player presses to get out of a load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WayOut {
    /// For the setup screen.
    Setup,
    /// Out of the game.
    Exit,
}

/// Draws the loading screen while a match loads.
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(super) fn match_loading_screen(
    mut contexts: EguiContexts<'_, '_>,
    mut load: ResMut<'_, MatchLoad>,
    (mut net, mut setup): (ResMut<'_, NetScreens>, ResMut<'_, SkirmishSetup>),
    mut geometry: ResMut<'_, LoadingGeometry>,
    mut exit: EventWriter<'_, AppExit>,
    (dress, faces): (ScreenDress<'_>, Res<'_, FactionFaces>),
    mut net_geometry: ResMut<'_, NetGeometry>,
    (mouse, time): (Res<'_, ButtonInput<MouseButton>>, Res<'_, Time<Real>>),
    // The buttons may stand where `Accept` or `Back into the match` was, or one another.
    mut arming: Local<'_, ResultArming<(bool, Option<Parting>)>>,
) {
    let Some(progress) = load.progress() else {
        *arming = ResultArming::default();
        if geometry.screen.is_some() {
            *geometry = LoadingGeometry::default();
        }
        return;
    };
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let window = ctx.screen_rect();
    let forms = dress.forms_filling(window.size());
    let peer = net.players().map(|players| players.peer.shown());
    let is_back = net.is_coming_back();
    let mouse_down =
        mouse.get_pressed().next().is_some() || mouse.get_just_pressed().next().is_some();
    let armed = arming.advance((peer.is_some(), net.parting()), time.delta(), mouse_down);
    // A load against the computer ends nothing.
    geometry.ready = armed || peer.is_none();
    let question = net.parting_sign();
    let mut chosen = None;
    let mut answer = None;
    let cover = egui::Id::new("match_loading");
    // egui measures an area it does not know yet and paints nothing of it, which left the window
    // bare for the first frame of a client's first load. So an empty one is measured before.
    if ctx.memory(|memory| memory.area_rect(cover)).is_none() {
        egui::Area::new(cover)
            .order(egui::Order::Foreground)
            .fixed_pos(window.min)
            .constrain(false)
            .show(ctx, |ui| ui.allocate_space(window.size()));
    }
    let area = egui::Area::new(cover)
        .order(egui::Order::Foreground)
        .fixed_pos(window.min)
        .constrain(false)
        // The first frame already hides what lies beneath.
        .fade_in(false)
        .show(ctx, |ui| {
            forms.backdrop(ui.painter(), window);
            let width = forms.points(if is_back {
                RETURN_SHEET_WIDTH
            } else {
                SHEET_WIDTH
            });
            scrolled(ui, (window, width), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(window.height() * 0.32);
                    ui.set_max_width(width);
                    forms.sheet(ui, look::RIM, |ui| {
                        ui.set_width(ui.available_width());
                        let title = title(progress.step, is_back);
                        ui.label(forms.strong(title, forms::TITLE_SIZE, look::BRIGHT));
                        if let Some(peer) = peer {
                            ui.label(format!("Against {peer}"));
                        }
                        ui.add_space(forms.points(8.0));
                        forms.bar(ui, BAR_SIZE, progress.fraction);
                        ui.label(step_words(progress.step, net.catch_up_left()));
                        ui.add_space(forms.points(12.0));
                        if let Some(sign) = &question {
                            (geometry.back, geometry.exit) = (None, None);
                            let (lines, ready) = ((sign, forms::LINE_SIZE), geometry.ready);
                            let places = &mut net_geometry;
                            let typed = &mut String::new();
                            answer = draw_sign(ui, &forms, lines, typed, &faces, ready, places);
                        } else {
                            let back = peer.map(|_| is_back);
                            chosen = draw_ways_out(ui, &forms, back, &mut geometry);
                        }
                    });
                });
            });
        });
    geometry.screen = Some(area.response.rect);
    match (chosen, answer) {
        (Some(WayOut::Setup), _) if is_back => net.ask_about(Parting::Leave),
        (Some(WayOut::Exit), _) if is_back => net.ask_about(Parting::Exit),
        (Some(WayOut::Setup), _) | (_, Some(NetButton::YesLeave)) => {
            back_out(&mut net, &mut setup, &mut load);
        }
        (Some(WayOut::Exit), _) | (_, Some(NetButton::YesExit)) => {
            exit.send(AppExit::Success);
        }
        (_, Some(_)) => net.keep_match(),
        (None, None) => {}
    }
}

/// Fills `window` with `content`, whose sheet is `width` egui points wide, and scrolls it if the window is
/// too small for it.
fn scrolled(
    ui: &mut egui::Ui,
    (window, width): (egui::Rect, f32),
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(window), |ui| {
        let area = egui::ScrollArea::both().id_salt("match_loading_scroll");
        area.auto_shrink(false).show(ui, |ui| {
            ui.set_width(ui.available_width().max(width));
            content(ui);
        });
    });
}

/// Draws the buttons that lead out of a load, and returns the one that was pressed. `back` is there
/// for a match against another player, and says whether this one comes back into it.
fn draw_ways_out(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    back: Option<bool>,
    geometry: &mut LoadingGeometry,
) -> Option<WayOut> {
    let mut chosen = None;
    geometry.back = None;
    if let Some(is_back) = back {
        let words = if is_back {
            "Leave the match"
        } else {
            "Back to the setup"
        };
        let button = forms.button(ui, words, BACK_SIZE, Weight::Plain, geometry.ready);
        geometry.back = visible(&button, ui.clip_rect());
        if button.clicked() {
            chosen = Some(WayOut::Setup);
        }
        ui.add_space(forms.points(14.0));
    }
    let leave = forms.button(ui, "Exit", EXIT_SIZE, Weight::Plain, geometry.ready);
    geometry.exit = visible(&leave, ui.clip_rect());
    if leave.clicked() {
        chosen = Some(WayOut::Exit);
    }
    chosen
}

/// The title over `step`, for a player who comes back into the match if `is_back`.
const fn title(step: LoadStep, is_back: bool) -> &'static str {
    match step {
        LoadStep::CatchUp { .. } => "Catching up with the match",
        _ if is_back => "Back into the match",
        _ => "Loading the match",
    }
}

/// Said under every step that comes before the first picture: the screen stands still while that
/// is drawn. A first match took up to 2.7 minutes to show on a computer without a graphics card.
const PATIENCE: &str = "This can take a minute or two the first time.";

/// What the player reads about `step`, and of a past that is run again how long that still takes, if
/// that can be told.
fn step_words(step: LoadStep, catch_up: Option<TimeLeft>) -> String {
    let words = match step {
        LoadStep::Map => "Preparing the map".into(),
        LoadStep::Units { received, total } => format!("Loading units: {received} of {total}"),
        LoadStep::Picture => "Preparing the picture".into(),
        LoadStep::CatchUp { done, of } => {
            let mut words = String::from("Playing through what has happened: ");
            write_clock(&mut words, clock_seconds(done));
            words.push_str(" of ");
            write_clock(&mut words, clock_seconds(of));
            if let Some(left) = catch_up {
                words.push_str(". ");
                words.push_str(&left.words());
            }
            return words;
        }
    };
    format!("{words}\n{PATIENCE}")
}

#[cfg(test)]
mod tests {
    use sim_types::Tick;

    use super::*;

    #[test]
    fn every_step_before_the_first_picture_asks_for_patience() {
        let units = LoadStep::Units {
            received: 3,
            total: 8,
        };
        for (step, first) in [
            (LoadStep::Map, "Preparing the map"),
            (units, "Loading units: 3 of 8"),
            (LoadStep::Picture, "Preparing the picture"),
        ] {
            assert_eq!(step_words(step, None), format!("{first}\n{PATIENCE}"));
        }
        let catch_up = LoadStep::CatchUp {
            done: Tick(0),
            of: Tick(25),
        };
        assert!(!step_words(catch_up, None).contains(PATIENCE));
    }
}
