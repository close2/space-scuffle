//! Draws the setup screen and the menu of a running match.
//!
//! # Responsibility
//! [`skirmish_setup_screen`] covers the window with the faction, strength, map and start controls
//! while the screen is open. [`match_menu_system`] draws the small window the resource bar's `Menu` button
//! opens: which match this is, its seed, the way back to the setup screen, and the surrender, which
//! it asks about once more. Both draw and record what was pressed on [`SkirmishSetup`]; the systems
//! of [`skirmish`](super) act on it. Only a confirmed surrender goes straight to the session's
//! command queue.
//!
//! # How it fits
//! Both run after the HUD, so a failure banner keeps its place above the screen, and before
//! [`lab_ui_system`](crate::lab_ui_system) measures the world. The menu floats like the result
//! window, and [`sample_input_ownership`](crate::input_policy::sample_input_ownership) refuses
//! the world any pointer over it.
//!
//! # Invariants
//! - Every name comes from the discovered content; nothing here names a faction, a level or a map.
//! - The controls stand centred in the window. Their place depends on the window's size alone, so
//!   no choice moves what is above the text it changes.
//! - Content that is not offered is listed with its reason, so an empty list explains itself.
//! - [`SetupGeometry`] holds only rectangles drawn on the current frame.

use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use super::content::{FactionChoice, LevelChoice, SkirmishContent};
use super::{SetupPhase, SkirmishSetup};
use crate::battle_hud::model::HudModel;
use crate::battle_hud::panels::visible;
use crate::battle_hud::result::ResultScreen;
use crate::battle_hud::HudGeometry;
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::commands::SubmissionError;
use crate::battle_pipeline::session::BattleSession;
use crate::bubble_look::BubbleLook;
use crate::input_bindings::{CANCEL_KEY, PLAYER_CONTROLS};
use crate::LabState;

/// Widest the screen's content grows, in egui points.
const CONTENT_WIDTH: f32 = 900.0;

/// Height the content is centred by, in egui points: title, columns, buttons and the list of
/// mouse and key controls. The reasons for what cannot be played push that list downwards.
const CENTRED_HEIGHT: f32 = 640.0;

/// Smallest height of the three columns, in egui points, so the buttons stay where they are while
/// the text below a list changes.
const COLUMN_HEIGHT: f32 = 220.0;

/// Tallest a list of choices grows before it scrolls, in egui points.
const LIST_HEIGHT: f32 = 240.0;

/// Size of the screen's text relative to the HUD's: the screen has the whole window to itself.
const TEXT_SCALE: f32 = 1.2;

/// Tallest the list of content problems grows before it scrolls, in egui points.
const PROBLEMS_HEIGHT: f32 = 120.0;

/// Smallest size of the `Start` button, in egui points.
const START_SIZE: egui::Vec2 = egui::Vec2::new(200.0, 40.0);

/// Smallest size of the `Exit` button, in egui points.
const EXIT_SIZE: egui::Vec2 = egui::Vec2::new(96.0, 40.0);

/// Width of the match menu, in egui points: two columns of controls, in a window 1024 wide.
const MENU_WIDTH: f32 = 940.0;

/// Visible rectangles of the setup screen's controls, in egui points, recorded each frame.
///
/// Tests aim real pointer events with these. All are empty while the screen is closed.
#[derive(Resource, Debug, Default)]
pub struct SetupGeometry {
    /// The player's faction rows, in content order.
    pub own: Vec<egui::Rect>,
    /// The opponent's faction rows, in content order.
    pub opponent: Vec<egui::Rect>,
    /// The opponent's strengths, in content order.
    pub levels: Vec<egui::Rect>,
    /// The line that describes the chosen strength.
    pub level_description: Option<egui::Rect>,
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
    // The loading screen replaces this one until the match is there.
    if !setup.covers_window() || setup.phase == SetupPhase::Starting {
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
        let available = ui.available_size();
        let top = ((available.y - CENTRED_HEIGHT) / 2.0).max(0.0);
        // A window too small for the content scrolls it.
        egui::ScrollArea::vertical()
            .id_salt("skirmish_setup")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(top);
                    ui.set_max_width(available.x.min(CONTENT_WIDTH));
                    for font in ui.style_mut().text_styles.values_mut() {
                        font.size *= TEXT_SCALE;
                    }
                    ui.heading("Space Scuffle — Skirmish");
                    ui.add_space(16.0);
                    draw_choices(ui, &mut setup, &mut geometry);
                    ui.add_space(20.0);
                    draw_buttons(ui, &mut setup, &mut geometry, &mut exit);
                    ui.add_space(12.0);
                    draw_messages(ui, &setup, &mut geometry);
                    draw_controls(ui);
                });
            });
    });
}

/// Draws `Exit` and `Start` at the two ends of one row, so neither is pressed for the other.
fn draw_buttons(
    ui: &mut egui::Ui,
    setup: &mut SkirmishSetup,
    geometry: &mut SetupGeometry,
    exit: &mut EventWriter<'_, AppExit>,
) {
    ui.horizontal(|ui| {
        let leave = ui.add(egui::Button::new("Exit").min_size(EXIT_SIZE));
        geometry.exit = visible(&leave, ui.clip_rect());
        if leave.clicked() {
            exit.send(AppExit::Success);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ready = setup.choices.match_up(&setup.content).is_some();
            let start = ui.add_enabled(ready, egui::Button::new("Start").min_size(START_SIZE));
            geometry.start = visible(&start, ui.clip_rect());
            if start.clicked() {
                setup.request_start();
            }
        });
    });
}

/// Lists what the mouse and the keys do, one below the other.
fn draw_controls(ui: &mut egui::Ui) {
    ui.strong("Controls");
    ui.add_space(4.0);
    draw_control_rows(ui, "player_controls", &PLAYER_CONTROLS);
}

/// Lists the same in two columns, for the match menu, which has the height between the panels of
/// the smallest window and no more.
fn draw_controls_in_columns(ui: &mut egui::Ui) {
    ui.strong("Controls");
    ui.add_space(4.0);
    let (first, second) = PLAYER_CONTROLS.split_at(PLAYER_CONTROLS.len().div_ceil(2));
    ui.horizontal_top(|ui| {
        draw_control_rows(ui, "player_controls", first);
        ui.add_space(12.0);
        draw_control_rows(ui, "more_player_controls", second);
    });
}

/// The rows of `controls`, in a grid named `id`.
fn draw_control_rows(ui: &mut egui::Ui, id: &str, controls: &[(&str, &str)]) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing(egui::vec2(16.0, 4.0))
        .show(ui, |ui| {
            for &(control, effect) in controls {
                ui.strong(control);
                ui.label(effect);
                ui.end_row();
            }
        });
}

/// Draws the three lists side by side: the player, the computer and the map.
fn draw_choices(ui: &mut egui::Ui, setup: &mut SkirmishSetup, geometry: &mut SetupGeometry) {
    let SkirmishSetup {
        content, choices, ..
    } = setup;
    ui.columns(3, |columns| {
        let [own, opponent, maps] = columns else {
            return;
        };
        draw_column(own, "Your faction", |ui| {
            draw_factions(
                ui,
                "own_faction",
                content,
                &mut choices.own,
                &mut geometry.own,
            );
        });
        draw_column(opponent, "Computer opponent", |ui| {
            draw_factions(
                ui,
                "opponent_faction",
                content,
                &mut choices.opponent,
                &mut geometry.opponent,
            );
            ui.add_space(12.0);
            draw_levels(ui, content, &mut choices.level, geometry);
        });
        draw_column(maps, "Map", |ui| {
            draw_maps(ui, content, &mut choices.map, &mut geometry.maps);
        });
    });
}

/// A framed column under `title`.
fn draw_column(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(COLUMN_HEIGHT);
        ui.vertical(|ui| {
            ui.strong(title);
            ui.separator();
            content(ui);
        });
    });
}

/// Draws one button per strength of the computer, moves `chosen` to the one that is clicked and
/// describes the chosen one below them.
fn draw_levels(
    ui: &mut egui::Ui,
    content: &SkirmishContent,
    chosen: &mut Option<String>,
    geometry: &mut SetupGeometry,
) {
    ui.strong("Strength");
    ui.horizontal_wrapped(|ui| {
        if content.levels.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, "None found");
        }
        for LevelChoice { slug, label, .. } in &content.levels {
            let button = ui.radio(chosen.as_ref() == Some(slug), label);
            geometry.levels.extend(visible(&button, ui.clip_rect()));
            if button.clicked() {
                *chosen = Some(slug.clone());
            }
        }
    });
    let shown = content
        .levels
        .iter()
        .find(|level| Some(&level.slug) == chosen.as_ref());
    if let Some(level) = shown {
        let line = ui.label(&level.description);
        geometry.level_description = visible(&line, ui.clip_rect());
    }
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
        ui.label(format!("{} × {} cells", map.size.0, map.size.1));
        ui.label(&map.description);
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

/// Leaves what [`CANCEL_KEY`] leaves while the match menu is open: first an armed command mode,
/// such as a target or a placement, then the menu.
///
/// Runs after the battle's key readers, which the open menu has shut and which therefore consume
/// the press without acting on it, so one press never does two things.
pub(super) fn close_match_menu(
    mut events: EventReader<'_, '_, KeyboardInput>,
    mut setup: ResMut<'_, SkirmishSetup>,
    mut mode: ResMut<'_, CommandMode>,
) {
    // Read on every frame, so that no press made before the menu opened is left to close it.
    let presses = events
        .read()
        .filter(|event| event.key_code == CANCEL_KEY && event.state.is_pressed() && !event.repeat)
        .count();
    if presses == 0 || !setup.menu_open {
        return;
    }
    if *mode == CommandMode::Normal {
        setup.close_menu();
    } else {
        *mode = CommandMode::Normal;
    }
}

/// Draws the menu of a running match while it is open. The match goes on behind it, and takes no
/// key and no click on the world, the minimap or the command panel.
///
/// [`close_match_menu`] closes it on a key, and so does the end of the match, because the result
/// window offers the same way back.
///
/// A confirmed surrender is one command of the viewer in the queue every order goes through, and
/// takes effect on the next tick. A paused match has none, so the surrender also ends the pause.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(super) fn match_menu_system(
    mut contexts: EguiContexts<'_, '_>,
    mut setup: ResMut<'_, SkirmishSetup>,
    result: Res<'_, ResultScreen>,
    mut geometry: ResMut<'_, HudGeometry>,
    model: Res<'_, HudModel>,
    mut session: ResMut<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    mut look: ResMut<'_, BubbleLook>,
) {
    if !setup.menu_open {
        // The resource bar's button closes the menu without `SkirmishSetup::close_menu`.
        if setup.surrender_asked {
            setup.close_menu();
        }
        return;
    }
    if result.verdict().is_some() || geometry.failure.is_some() || geometry.top.is_none() {
        setup.close_menu();
        return;
    }
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let surrendering = model.viewer.filter(|&viewer| {
        let world = session.world();
        world.is_some_and(|world| session.commands.can_surrender(world, viewer))
    });
    setup.surrender_asked &= surrendering.is_some();
    let mut confirmed = false;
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
                if setup.surrender_asked {
                    confirmed = draw_surrender_question(ui, &mut setup, &mut geometry);
                } else {
                    draw_menu_buttons(ui, surrendering.is_some(), &mut setup, &mut geometry);
                }
                // Drawn beside the question too, so that the window keeps its size and no button
                // moves under the pointer.
                ui.separator();
                if let Some(chosen) = draw_looks(ui, *look, &mut geometry) {
                    look.set_if_neq(chosen);
                }
                ui.separator();
                draw_controls_in_columns(ui);
            });
            ui.min_rect()
        });
    // The window itself never outgrows its room: what it cannot show stands outside it.
    geometry.menu_window = window.map(|shown| {
        shown
            .inner
            .map_or(shown.response.rect, |all| all.union(shown.response.rect))
    });
    if let Some(viewer) = surrendering.filter(|_| confirmed) {
        setup.close_menu();
        let (world, queue) = session.world_and_commands();
        let submitted = world
            .ok_or(SubmissionError::NotReady)
            .and_then(|world| queue.submit_surrender(world, viewer));
        match submitted {
            Ok(_) => lab.battle_paused = false,
            Err(error) => queue.reject(&error),
        }
    }
}

/// Draws what the match menu offers, with the surrender only if `can_surrender`.
fn draw_menu_buttons(
    ui: &mut egui::Ui,
    can_surrender: bool,
    setup: &mut SkirmishSetup,
    geometry: &mut HudGeometry,
) {
    let leave = ui.button("Leave for match setup");
    geometry.menu_setup = visible(&leave, ui.clip_rect());
    if leave.clicked() {
        setup.request_open();
    }
    if can_surrender {
        let surrender = ui.button("Surrender");
        geometry.menu_surrender = visible(&surrender, ui.clip_rect());
        if surrender.clicked() {
            setup.surrender_asked = true;
        }
    }
    let back = ui.button("Keep playing");
    geometry.menu_close = visible(&back, ui.clip_rect());
    if back.clicked() {
        setup.close_menu();
    }
}

/// Draws the looks the bubbles can wear with the worn one marked, and returns the one clicked.
fn draw_looks(
    ui: &mut egui::Ui,
    worn: BubbleLook,
    geometry: &mut HudGeometry,
) -> Option<BubbleLook> {
    let mut chosen = None;
    ui.label("Bubbles");
    ui.columns(BubbleLook::ALL.len(), |columns| {
        for (index, look) in BubbleLook::ALL.into_iter().enumerate() {
            let ui = &mut columns[index];
            ui.vertical_centered(|ui| {
                let option = ui.selectable_label(look == worn, look.caption());
                geometry.menu_looks[index] = visible(&option, ui.clip_rect());
                if option.clicked() {
                    chosen = Some(look);
                }
            });
        }
    });
    chosen
}

/// Draws the question that replaces the menu's buttons, and returns whether it was answered yes.
///
/// `Back` stands where `Surrender` stood, so a double click gives nothing up.
fn draw_surrender_question(
    ui: &mut egui::Ui,
    setup: &mut SkirmishSetup,
    geometry: &mut HudGeometry,
) -> bool {
    ui.label("Give this match up? You will be defeated.");
    let back = ui.button("Back");
    geometry.menu_surrender_back = visible(&back, ui.clip_rect());
    if back.clicked() {
        setup.surrender_asked = false;
    }
    let confirm = ui.button("Yes, surrender");
    geometry.menu_surrender_confirm = visible(&confirm, ui.clip_rect());
    confirm.clicked()
}
