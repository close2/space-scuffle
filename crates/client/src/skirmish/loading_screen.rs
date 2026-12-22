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

use crate::battle_hud::panels::visible;
use crate::runtime_battle::loading::{LoadStep, MatchLoad};

/// Width of the progress bar, in egui points.
const BAR_WIDTH: f32 = 360.0;

/// Smallest size of the `Exit` button, in egui points.
const EXIT_SIZE: egui::Vec2 = egui::Vec2::new(120.0, 28.0);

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
    let area = egui::Area::new(egui::Id::new("match_loading"))
        .order(egui::Order::Foreground)
        .fixed_pos(window.min)
        .constrain(false)
        // The first frame already hides what lies beneath.
        .fade_in(false)
        .show(ctx, |ui| {
            ui.painter()
                .rect_filled(window, 0.0, ctx.style().visuals.panel_fill);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(window), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(window.height() * 0.4);
                    ui.heading("Loading the match");
                    ui.add_space(12.0);
                    ui.add(egui::ProgressBar::new(progress.fraction).desired_width(BAR_WIDTH));
                    ui.add_space(4.0);
                    ui.label(step_words(progress.step));
                    ui.add_space(24.0);
                    let leave = ui.add(egui::Button::new("Exit").min_size(EXIT_SIZE));
                    geometry.exit = visible(&leave, ui.clip_rect());
                    if leave.clicked() {
                        exit.send(AppExit::Success);
                    }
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
