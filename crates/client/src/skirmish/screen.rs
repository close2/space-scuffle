//! Draws the setup screen and the menu of a running match.
//!
//! # Responsibility
//! [`skirmish_setup_screen`] covers the window with the faction, map and start controls while the
//! screen is open. [`match_menu_system`] draws the small window the resource bar's `Menu` button
//! opens: which match this is, its seed, and the way back to the setup screen. Both only draw and
//! record what was pressed on [`SkirmishSetup`]; the systems of [`skirmish`](super) act on it.
//!
//! # How it fits
//! Both run after the HUD, so a failure banner keeps its place above the screen, and before
//! [`lab_ui_system`](crate::lab_ui_system) measures the world. The menu floats like the result
//! window, and [`sample_input_ownership`](crate::input_policy::sample_input_ownership) refuses
//! the world any pointer over it.
//!
//! # Invariants
//! - Every name comes from the discovered content; nothing here names a faction or a map.
//! - Content that is not offered is listed with its reason, so an empty list explains itself.
//! - [`SetupGeometry`] holds only rectangles drawn on the current frame.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use super::content::{FactionChoice, SkirmishContent};
use super::{SetupPhase, SkirmishSetup};
use crate::battle_hud::panels::visible;
use crate::battle_hud::result::ResultScreen;
use crate::battle_hud::HudGeometry;
use crate::input_bindings::PLAYER_CONTROLS;

/// Widest the screen's content grows, in egui points.
const CONTENT_WIDTH: f32 = 900.0;

/// Gap above the title, in egui points.
const TOP_MARGIN: f32 = 32.0;

/// Tallest a list of choices grows before it scrolls, in egui points.
const LIST_HEIGHT: f32 = 300.0;

/// Tallest the list of content problems grows before it scrolls, in egui points.
const PROBLEMS_HEIGHT: f32 = 120.0;

/// Smallest size of the `Start` button, in egui points.
const START_SIZE: egui::Vec2 = egui::Vec2::new(160.0, 32.0);

/// Width of the match menu, in egui points.
const MENU_WIDTH: f32 = 440.0;

/// Visible rectangles of the setup screen's controls, in egui points, recorded each frame.
///
/// Tests aim real pointer events with these. All are empty while the screen is closed.
#[derive(Resource, Debug, Default)]
pub struct SetupGeometry {
    /// The player's faction rows, in content order.
    pub own: Vec<egui::Rect>,
    /// The opponent's faction rows, in content order.
    pub opponent: Vec<egui::Rect>,
    /// The map rows, in content order.
    pub maps: Vec<egui::Rect>,
    /// The list of content problems, if there are any.
    pub problems: Option<egui::Rect>,
    /// The reason the last start failed.
    pub failure: Option<egui::Rect>,
    /// The button that starts the match.
    pub start: Option<egui::Rect>,
    /// The button that leaves the game.
    pub exit: Option<egui::Rect>,
}

/// Draws the setup screen while it is open.
pub(super) fn skirmish_setup_screen(
    mut contexts: EguiContexts<'_, '_>,
    mut setup: ResMut<'_, SkirmishSetup>,
    mut geometry: ResMut<'_, SetupGeometry>,
    mut exit: EventWriter<'_, AppExit>,
) {
    if !setup.covers_window() {
        if geometry.start.is_some() {
            *geometry = SetupGeometry::default();
        }
        return;
    }
    *geometry = SetupGeometry::default();
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    egui::CentralPanel::default().show(ctx, |ui| {
        let width = ui.available_width().min(CONTENT_WIDTH);
        ui.vertical_centered(|ui| {
            ui.add_space(TOP_MARGIN);
            ui.set_max_width(width);
            ui.heading("Space Scuffle — Skirmish");
            ui.add_space(12.0);
            draw_choices(ui, &mut setup, &mut geometry);
            ui.add_space(8.0);
            ui.separator();
            draw_messages(ui, &setup, &mut geometry);
            ui.add_space(8.0);
            let loading = setup.phase == SetupPhase::Starting;
            let ready = !loading && setup.choices.match_up(&setup.content).is_some();
            let words = if loading { "Loading…" } else { "Start" };
            let start = ui.add_enabled(ready, egui::Button::new(words).min_size(START_SIZE));
            if loading {
                setup.loading_frames = setup.loading_frames.saturating_add(1);
            }
            geometry.start = visible(&start, ui.clip_rect());
            if start.clicked() {
                setup.request_start();
            }
            ui.add_space(4.0);
            let leave = ui.button("Exit");
            geometry.exit = visible(&leave, ui.clip_rect());
            if leave.clicked() {
                exit.send(AppExit::Success);
            }
            ui.add_space(16.0);
            draw_controls(ui);
        });
    });
}

/// Lists what the mouse and the keys do.
fn draw_controls(ui: &mut egui::Ui) {
    ui.strong("Controls");
    ui.add_space(4.0);
    egui::Grid::new("player_controls")
        .num_columns(2)
        .spacing(egui::vec2(16.0, 4.0))
        .show(ui, |ui| {
            for (control, effect) in PLAYER_CONTROLS {
                ui.strong(control);
                ui.label(effect);
                ui.end_row();
            }
        });
}

/// Draws the three lists side by side.
fn draw_choices(ui: &mut egui::Ui, setup: &mut SkirmishSetup, geometry: &mut SetupGeometry) {
    let SkirmishSetup {
        content, choices, ..
    } = setup;
    ui.columns(3, |columns| {
        let [own, opponent, maps] = columns else {
            return;
        };
        own.strong("Your faction");
        draw_factions(
            own,
            "own_faction",
            content,
            &mut choices.own,
            &mut geometry.own,
        );
        opponent.strong("Computer opponent");
        draw_factions(
            opponent,
            "opponent_faction",
            content,
            &mut choices.opponent,
            &mut geometry.opponent,
        );
        maps.strong("Map");
        draw_maps(maps, content, &mut choices.map, &mut geometry.maps);
    });
}

/// Draws one row per faction and moves `chosen` to the row that is clicked.
fn draw_factions(
    ui: &mut egui::Ui,
    id: &str,
    content: &SkirmishContent,
    chosen: &mut Option<String>,
    rows: &mut Vec<egui::Rect>,
) {
    draw_list(ui, id, content.factions.is_empty(), |ui| {
        for FactionChoice {
            loadout_slug,
            label,
        } in &content.factions
        {
            let row = ui.radio(chosen.as_ref() == Some(loadout_slug), label);
            rows.extend(visible(&row, ui.clip_rect()));
            if row.clicked() {
                *chosen = Some(loadout_slug.clone());
            }
        }
    });
}

/// Draws one row per map, with the chosen one's size and description below the list.
fn draw_maps(
    ui: &mut egui::Ui,
    content: &SkirmishContent,
    chosen: &mut Option<std::path::PathBuf>,
    rows: &mut Vec<egui::Rect>,
) {
    draw_list(ui, "maps", content.maps.is_empty(), |ui| {
        for map in &content.maps {
            let row = ui.radio(chosen.as_ref() == Some(&map.path), &map.title);
            rows.extend(visible(&row, ui.clip_rect()));
            if row.clicked() {
                *chosen = Some(map.path.clone());
            }
        }
    });
    let shown = content
        .maps
        .iter()
        .find(|map| Some(&map.path) == chosen.as_ref());
    if let Some(map) = shown {
        ui.add_space(8.0);
        ui.weak(format!("{} × {} cells", map.size.0, map.size.1));
        ui.weak(&map.description);
    }
}

/// A scrolling list named `id` that says so when it is empty.
fn draw_list(ui: &mut egui::Ui, id: &str, empty: bool, rows: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(LIST_HEIGHT)
        .show(ui, |ui| {
            if empty {
                ui.colored_label(egui::Color32::LIGHT_RED, "None found");
            }
            rows(ui);
        });
}

/// Draws why the last start failed and what is wrong with the content that is not offered.
fn draw_messages(ui: &mut egui::Ui, setup: &SkirmishSetup, geometry: &mut SetupGeometry) {
    if let Some(failure) = &setup.failure {
        let line = ui.colored_label(egui::Color32::LIGHT_RED, failure);
        geometry.failure = visible(&line, ui.clip_rect());
    }
    if setup.content.problems.is_empty() {
        return;
    }
    ui.strong("Not offered:");
    let list = egui::ScrollArea::vertical()
        .id_salt("content_problems")
        .max_height(PROBLEMS_HEIGHT)
        .show(ui, |ui| {
            for problem in &setup.content.problems {
                ui.colored_label(egui::Color32::LIGHT_RED, problem);
            }
        });
    geometry.problems = Some(list.inner_rect);
}

/// Draws the menu of a running match while it is open. The match goes on behind it.
///
/// The end of the match closes it, because the result window offers the same way back.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn match_menu_system(
    mut contexts: EguiContexts<'_, '_>,
    mut setup: ResMut<'_, SkirmishSetup>,
    result: Res<'_, ResultScreen>,
    mut geometry: ResMut<'_, HudGeometry>,
) {
    if !setup.menu_open {
        return;
    }
    if result.verdict().is_some() || geometry.failure.is_some() || geometry.top.is_none() {
        setup.menu_open = false;
        return;
    }
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let window = egui::Window::new("match_menu")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .default_width(MENU_WIDTH)
        .constrain_to(ctx.available_rect())
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.heading("Match");
                if !setup.match_line.is_empty() {
                    ui.label(&setup.match_line);
                }
                let leave = ui.button("Leave for match setup");
                geometry.menu_setup = visible(&leave, ui.clip_rect());
                if leave.clicked() {
                    setup.request_open();
                }
                let back = ui.button("Keep playing");
                geometry.menu_close = visible(&back, ui.clip_rect());
                if back.clicked() {
                    setup.menu_open = false;
                }
                ui.separator();
                draw_controls(ui);
            });
        });
    geometry.menu_window = window.map(|shown| shown.response.rect);
}
