//! Draws the screen that covers the window while a match loads.
//!
//! # Responsibility
//! [`match_loading_screen`] shows what [`MatchLoad`] is waiting for, how far it is and a way out of
//! the game. It covers everything, from the moment a match was asked for to its first complete
//! picture, so no half-drawn world is ever seen.
//!
//! # How it fits
//! It runs after every other window-filling surface has been laid out and lies above them: the HUD
//! of a match that is committed but not drawn yet is measured beneath it, which gives the camera
//! its viewport. [`sample_input_ownership`](crate::input_policy::sample_input_ownership) gives the
//! world no input meanwhile.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use crate::battle_hud::forms::{self, ScreenDress};
use crate::battle_hud::look::{self, Weight};
use crate::battle_hud::panels::visible;
use crate::runtime_battle::loading::{LoadStep, MatchLoad};

/// Width of the sheet, in points of a 1280 × 720 window.
const SHEET_WIDTH: f32 = 520.0;

/// Size of the progress bar, in the same points.
const BAR_SIZE: egui::Vec2 = egui::Vec2::new(440.0, 16.0);

/// Size of the `Exit` button, in the same points.
const EXIT_SIZE: egui::Vec2 = egui::Vec2::new(120.0, 36.0);

/// Visible rectangles of the loading screen's controls, in egui points, recorded each frame; empty
/// while nothing loads.
#[derive(Resource, Debug, Default)]
pub struct LoadingGeometry {
    /// The whole screen.
    pub screen: Option<egui::Rect>,
    /// The button that leaves the game.
    pub exit: Option<egui::Rect>,
}

/// Draws the loading screen while a match loads.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn match_loading_screen(
    mut contexts: EguiContexts<'_, '_>,
    load: Res<'_, MatchLoad>,
    mut geometry: ResMut<'_, LoadingGeometry>,
    mut exit: EventWriter<'_, AppExit>,
    dress: ScreenDress<'_>,
) {
    let Some(progress) = load.progress() else {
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
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(window), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(window.height() * 0.32);
                    ui.set_max_width(forms.points(SHEET_WIDTH));
                    forms.sheet(ui, look::RIM, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(forms.strong(
                            "Loading the match",
                            forms::TITLE_SIZE,
                            look::BRIGHT,
                        ));
                        ui.add_space(forms.points(8.0));
                        forms.bar(ui, BAR_SIZE, progress.fraction);
                        ui.label(step_words(progress.step));
                        ui.add_space(forms.points(12.0));
                        let leave = forms.button(ui, "Exit", EXIT_SIZE, Weight::Plain, true);
                        geometry.exit = visible(&leave, ui.clip_rect());
                        if leave.clicked() {
                            exit.send(AppExit::Success);
                        }
                    });
                });
                ui.allocate_space(ui.available_size());
            });
        });
    geometry.screen = Some(area.response.rect);
}

/// What the player reads about `step`.
fn step_words(step: LoadStep) -> String {
    match step {
        LoadStep::Map => "Preparing the map".into(),
        LoadStep::Units { received, total } => format!("Loading units: {received} of {total}"),
        LoadStep::Picture => "Preparing the picture".into(),
    }
}
