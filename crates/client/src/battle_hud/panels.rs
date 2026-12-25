//! Draws the HUD with egui, and nothing else.
//!
//! # Responsibility
//! [`battle_hud_system`] is the one entry point and stays thin: it hands data to one small draw
//! function per surface. Every draw function reads its arguments and, at most, records rectangles
//! and returns what was clicked.
//!
//! # How it fits
//! Runs before [`lab_ui_system`](crate::lab_ui_system), which measures the room the panels leave.
//! That room becomes the camera viewport and the world's hit test, as [`battle_hud`](super)
//! explains. The feed and the note on a refused site float too, but they take no input, so a
//! click on them lands in the world beneath. The floating surfaces that take clicks are
//! the [`result`](super::result) window and the match menu ([`crate::skirmish::screen`]), which
//! draw themselves.
//!
//! A click is recorded in [`HudIntent`], and [`actions`](super::actions) carries it out. A right
//! click on a card entry records the entry's secondary action, its autocast switch (plan
//! `2026-12-07-autocast-toggle` D-8); the panel owns the pointer, so the world's right-press
//! reader never sees that click.
//!
//! # Invariants
//! - No panel is resizable, so the world rectangle changes only with the window.
//! - A failure is always shown, even when no battle exists to draw panels for.
//! - No text is formatted here: every string is cached in the model or the feed, or is constant.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_types::snapshot::PlayerStatusView;
use sim_types::{EntityId, UnitOrder};

use super::actions::HudIntent;
use super::card::{product_of, CardAction, CardSlot, CommandCard, SlotText, FIXED_SLOTS};
use super::feed::{BattleFeed, FeedTone};
use super::model::{FocusedUnit, HudModel, RESOURCE_SEPARATOR};
use super::placement::PlacementPreview;
use super::queue::{item_label, QueuePanel};
use super::{HudGeometry, HudLayout};
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::session::BattleSession;
use crate::lab_ui::LabState;
use crate::media::ClientMediaStatus;
use crate::minimap::panel::MinimapHud;
use crate::minimap::style::MinimapStyleStatus;
use crate::minimap::{panel as minimap_panel, MinimapFrame, MinimapIntent};
use crate::player_presentation::PresentationStatus;
use crate::skirmish::network::NetScreens;
use crate::skirmish::SkirmishSetup;

/// Height of the resource bar, in egui points.
pub const RESOURCE_BAR_HEIGHT: f32 = 28.0;

/// Height of the command panel, in egui points.
pub const COMMAND_PANEL_HEIGHT: f32 = 180.0;

/// Slowest simulation speed the bar offers, as a multiple of real time.
pub const MIN_SIMULATION_SPEED: u32 = 1;

/// Fastest simulation speed the bar offers, as a multiple of real time.
pub const MAX_SIMULATION_SPEED: u32 = 4;

/// Speed captions, indexed by speed less [`MIN_SIMULATION_SPEED`].
const SPEED_LABELS: [&str; 4] = ["1×", "2×", "3×", "4×"];

/// Height at which failure text starts to scroll, in egui points.
const FAILURE_MAX_HEIGHT: f32 = 96.0;

/// Widest a feed line grows before wrapping, in egui points.
const FEED_WIDTH: f32 = 420.0;

/// Gap between the feed and the edges of the world rectangle, in egui points.
const FEED_MARGIN: f32 = 8.0;

/// Height of a health or shield bar, in egui points.
const BAR_HEIGHT: f32 = 10.0;

/// Width of a queue row's button, in egui points.
const QUEUE_ROW_WIDTH: f32 = 170.0;

/// Least width of a queue row's progress bar, in egui points: that of the longest words in it. A
/// column too narrow for both takes the rest from the job's button.
const QUEUE_BAR_WIDTH: f32 = 92.0;

/// Width the queue column asks for where half the room beside the card is less, in egui points: a
/// whole button and a whole bar.
const QUEUE_COLUMN_WIDTH: f32 = 276.0;

/// Most of the room beside the card that the queue column takes from the selection's.
const QUEUE_SHARE: f32 = 0.6;

/// Width of the button cancelling a foundation, in egui points.
const CANCEL_BUTTON_WIDTH: f32 = 120.0;

/// Positions on one row of the command card.
const CARD_COLUMNS: usize = 5;

/// Rows of the command card, counting the row of Stop and Hold.
const CARD_ROWS: usize = 4;

/// Gap between two command card buttons, in egui points.
const CARD_GAP: f32 = 2.0;

/// Gap between the top of the world and the note on a refused site, in egui points.
const SITE_NOTE_MARGIN: f32 = 12.0;

/// Share of the room right of the minimap that the command card takes. Its names need the width;
/// the selection and the queue halve the rest.
const CARD_SHARE: f32 = 0.48;

/// Width the card asks for where [`CARD_SHARE`] of the room gives it less, in egui points: with less
/// a name of two long words does not fit its button.
const CARD_WIDTH: f32 = 446.0;

/// Most of the room beside the minimap that the card takes for that.
const CARD_MOST_SHARE: f32 = 0.54;

/// Text size of a command card button's name, in egui points.
const CARD_NAME_SIZE: f32 = 12.5;

/// The smaller sizes tried in turn, in egui points, for a name that does not fit its button whole.
const TIGHT_NAME_SIZES: [f32; 4] = [11.5, 10.5, 9.5, 9.0];

/// Text size of a command card button's price, in egui points.
const CARD_PRICE_SIZE: f32 = 11.5;

/// Most lines a command card button's name takes, which leaves a line for the price.
const CARD_NAME_ROWS: usize = 2;

/// Gap between a command card button's edge and its text, in egui points.
const CARD_PADDING: egui::Vec2 = egui::vec2(3.0, 2.0);

/// Text size of the bank and the clock, in egui points.
const RESOURCE_TEXT_SIZE: f32 = 15.0;

/// Text size of the messages over the world, in egui points.
const MESSAGE_TEXT_SIZE: f32 = 15.0;

/// Text size of a dropped building order, in egui points.
const DROPPED_TEXT_SIZE: f32 = 17.0;

/// Width of the frame around the dropped building orders, in egui points.
const DROPPED_FRAME_WIDTH: f32 = 2.0;

/// Text size of the sign of a paused match, in egui points.
const PAUSED_TEXT_SIZE: f32 = 30.0;

/// How far down the world the sign of a paused match stands, as a share of its height: clear of
/// the notices at its top.
const PAUSED_HEIGHT_SHARE: f32 = 0.22;

/// Backdrop of the messages over the world, so they read on any ground.
const MESSAGE_BACKDROP: egui::Color32 = egui::Color32::from_black_alpha(190);

/// The bank's minerals, and a price in them.
const MINERAL_COLOR: egui::Color32 = egui::Color32::from_rgb(120, 205, 255);
/// The bank's gas, and a price in it.
const GAS_COLOR: egui::Color32 = egui::Color32::from_rgb(125, 225, 130);
const HEALTH_COLOR: egui::Color32 = egui::Color32::from_rgb(70, 190, 90);
const SHIELD_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 150, 230);
/// Fill of the energy bar.
const ENERGY_COLOR: egui::Color32 = egui::Color32::from_rgb(180, 110, 220);
/// Colour of the line saying that a selected structure has no power.
const NO_POWER_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 170, 60);
/// Fill of a bar that stands still for want of power.
const STANDING_COLOR: egui::Color32 = egui::Color32::from_gray(105);
/// What such a bar says.
const PAUSED_TEXT: &str = "Paused";
const REFUSAL_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 140, 120);
const NOTICE_COLOR: egui::Color32 = egui::Color32::from_rgb(240, 210, 130);
const MILESTONE_COLOR: egui::Color32 = egui::Color32::from_rgb(140, 230, 150);

// PERFORMANCE RATIONALE:
// Why: egui is an immediate-mode library: it lays out every widget and copies its text every
// frame, and that allocation is inside the library, where no caller can remove it.
// What: This code adds none of its own. Text arrives cached in `HudModel` and `BattleFeed`, and
// refreshing those is what the no-allocation rule of the charter governs.
// Trade-off: A number on screen goes through a cached string rather than a `format!` at the widget.
/// Draws every glyph the HUD's own text sizes can show once, whenever the window's scale changed
/// since `warmed`.
///
/// egui adds a glyph to its font atlas on its first use, and each addition replaces the atlas
/// image. Without this every new digit of the bank would upload the atlas again.
fn warm_glyphs(ctx: &egui::Context, warmed: &mut Option<f32>) {
    let scale = ctx.pixels_per_point();
    if *warmed == Some(scale) {
        return;
    }
    *warmed = Some(scale);
    let glyphs: String = (' '..='~').chain(['×', '·', '…', '–']).collect();
    let sizes = [
        CARD_NAME_SIZE,
        CARD_PRICE_SIZE,
        RESOURCE_TEXT_SIZE,
        MESSAGE_TEXT_SIZE,
        DROPPED_TEXT_SIZE,
        PAUSED_TEXT_SIZE,
    ];
    for size in sizes.into_iter().chain(TIGHT_NAME_SIZES) {
        ctx.fonts(|fonts| {
            fonts.layout_no_wrap(
                glyphs.clone(),
                egui::FontId::proportional(size),
                egui::Color32::WHITE,
            )
        });
    }
}

/// Draws the HUD of the `Player` profile.
///
/// The panels wait for a viewer, because until then there is no match to show. A failure does not:
/// with no inspector, this is the only place the player can learn of one.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn battle_hud_system(
    mut contexts: EguiContexts<'_, '_>,
    mut lab: ResMut<'_, LabState>,
    mut geometry: ResMut<'_, HudGeometry>,
    layout: Res<'_, HudLayout>,
    mut intent: ResMut<'_, HudIntent>,
    model: Res<'_, HudModel>,
    feed: Res<'_, BattleFeed>,
    card: Res<'_, CommandCard>,
    queue: Res<'_, QueuePanel>,
    preview: Res<'_, PlacementPreview>,
    mode: Res<'_, CommandMode>,
    session: Res<'_, BattleSession>,
    media: Option<Res<'_, ClientMediaStatus>>,
    owner_status: Res<'_, PresentationStatus>,
    minimap: MinimapHud<'_>,
    (mut setup, mut net, mut warmed): (
        ResMut<'_, SkirmishSetup>,
        ResMut<'_, NetScreens>,
        Local<'_, Option<f32>>,
    ),
) {
    *geometry = HudGeometry::default();
    let MinimapHud {
        frame: minimap,
        status: minimap_status,
        intent: mut minimap_intent,
        keyboard,
        alerts: minimap_alerts,
    } = minimap;
    let press = minimap_panel::PressModifiers {
        mode_armed: *mode != CommandMode::Normal,
        shift: crate::input_bindings::any_pressed(
            &keyboard,
            &crate::input_bindings::SHIFT_MODIFIERS,
        ),
        ping: crate::input_bindings::any_pressed(&keyboard, &crate::input_bindings::ALT_MODIFIERS)
            || minimap_alerts
                .as_deref()
                .is_some_and(crate::minimap::alerts::AlertLog::ping_armed),
    };
    if let Some(intent) = minimap_intent.as_deref_mut() {
        *intent = MinimapIntent::default();
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let ctx = &*ctx;
    warm_glyphs(ctx, &mut warmed);

    let minimap_failure = minimap_status
        .as_deref()
        .and_then(MinimapStyleStatus::failure_text);
    let media_failed = media.as_ref().and_then(|status| status.failure()).is_some()
        || owner_status.failure_text().is_some()
        || minimap_failure.is_some();
    let failure = media
        .as_ref()
        .and_then(|status| status.failure_text())
        .or(owner_status.failure_text())
        .or(minimap_failure)
        .or(lab.battle_failure.as_deref());
    let failed = failure.is_some();
    // A new world can recover a simulation failure. A missing or invalid media bundle cannot be
    // repaired by resetting simulation state, nor can one side of a network match start over.
    let resettable = lab.battle_failure.is_some() && !media_failed && !net.is_on();
    let in_match = !setup.covers_window();
    let recovery =
        failure.and_then(|message| draw_failure(ctx, message, resettable, in_match, &mut geometry));
    match recovery {
        Some(Recovery::Reset) => lab.battle_reset_requested = true,
        Some(Recovery::Setup) => setup.request_open(),
        None => {}
    }

    if model.viewer.is_some() {
        let enabled = session.is_ready() && !failed;
        let mut clock = ClockControls {
            lab: &mut lab,
            net: &mut net,
            enabled,
        };
        if draw_resource_bar(ctx, &model, &mut clock, &mut intent, &mut geometry) {
            setup.menu_open = !setup.menu_open;
        }
        let surfaces = CommandSurfaces {
            model: &model,
            card: &card,
            queue: &queue,
            mode: *mode,
            cancelling: queue
                .structure
                .is_some_and(|structure| cancel_pending(&session, structure)),
            minimap: minimap.as_deref().filter(|_| layout.minimap),
        };
        let response = if layout.command_panel {
            draw_command_panel(ctx, &surfaces, &mut intent, &mut geometry)
        } else {
            surfaces
                .minimap
                .and_then(|frame| minimap_panel::draw_alone(ctx, frame))
        };
        geometry.minimap = response.as_ref().map(|response| response.rect);
        if let (Some(response), Some(frame), Some(target)) = (
            response.as_ref(),
            surfaces.minimap,
            minimap_intent.as_deref_mut(),
        ) {
            *target = minimap_panel::read_intent(response, frame, press);
        }
        draw_feed(ctx, &feed, &mut geometry);
        if lab.battle_paused && !net.is_on() && !failed && model.verdict_tick.is_none() {
            draw_paused(ctx, &mut geometry);
        }
        if let Some(reason) = preview.refusal() {
            draw_site_note(ctx, reason, &mut geometry);
        }
        if setup.menu_open {
            drop_battle_clicks(&mut intent, minimap_intent.as_deref_mut());
        }
    }
}

/// Forgets what the panels and the minimap were clicked for, as they are while the match menu is
/// open. The resource bar's clock controls act at once, and so stay usable.
fn drop_battle_clicks(intent: &mut HudIntent, minimap: Option<&mut MinimapIntent>) {
    *intent = HudIntent::default();
    if let Some(minimap) = minimap {
        *minimap = MinimapIntent::default();
    }
}

/// The part of `response` inside `clip`, or `None` if nothing of it shows.
pub(crate) fn visible(response: &egui::Response, clip: egui::Rect) -> Option<egui::Rect> {
    let rect = response.rect.intersect(clip);
    rect.is_positive().then_some(rect)
}

/// What the player pressed on the failure banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recovery {
    /// Build the same battle again.
    Reset,
    /// Leave it for the setup screen.
    Setup,
}

/// Draws the failure banner, and returns the button that was clicked, if any. A failure a new
/// world cannot repair offers no reset. While a match is on (`in_match`) the banner always leads
/// back to the setup screen.
fn draw_failure(
    ctx: &egui::Context,
    message: &str,
    resettable: bool,
    in_match: bool,
    geometry: &mut HudGeometry,
) -> Option<Recovery> {
    let mut recovery = None;
    let panel = egui::TopBottomPanel::top("battle_failure")
        .resizable(false)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("battle_failure_text")
                .max_height(FAILURE_MAX_HEIGHT)
                .show(ui, |ui| {
                    ui.colored_label(egui::Color32::LIGHT_RED, message);
                });
            if resettable {
                let button = ui.button("Reset failed battle");
                geometry.reset = visible(&button, ui.clip_rect());
                if button.clicked() {
                    recovery = Some(Recovery::Reset);
                }
            }
            if in_match {
                let setup = ui.button("Match setup");
                geometry.failure_setup = visible(&setup, ui.clip_rect());
                if setup.clicked() {
                    recovery = Some(Recovery::Setup);
                }
            }
        });
    geometry.failure = Some(panel.response.rect);
    recovery
}

/// What the resource bar's pause and speed buttons act on.
struct ClockControls<'a> {
    lab: &'a mut LabState,
    /// Takes the pause of a network match, which has no speed control.
    net: &'a mut NetScreens,
    enabled: bool,
}

/// Draws the bank, the clock, the pause and speed controls and the menu button. Returns whether
/// the menu button was clicked; the result window replaces the menu once the match is over.
fn draw_resource_bar(
    ctx: &egui::Context,
    model: &HudModel,
    clock: &mut ClockControls<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) -> bool {
    let mut menu_clicked = false;
    let panel = egui::TopBottomPanel::top("battle_resources")
        .exact_height(RESOURCE_BAR_HEIGHT)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                draw_bank(ui, model);
                ui.separator();
                ui.label(egui::RichText::new(model.clock_line.as_str()).size(RESOURCE_TEXT_SIZE));
                if let Some(line) = model.idle_workers.line() {
                    ui.separator();
                    let idle = ui.button(egui::RichText::new(line).color(NOTICE_COLOR));
                    geometry.idle_workers = visible(&idle, ui.clip_rect());
                    intent.idle_worker = idle.clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let menu = ui.add_enabled(model.orders_open, egui::Button::new("Menu"));
                    geometry.menu = visible(&menu, ui.clip_rect());
                    menu_clicked = menu.clicked();
                    ui.separator();
                    ui.add_enabled_ui(clock.enabled, |ui| {
                        if clock.net.is_on() {
                            draw_network_pause(ui, clock.net, model.orders_open, geometry);
                        } else {
                            draw_speed_controls(ui, clock.lab, geometry);
                        }
                    });
                });
            });
        });
    geometry.top = Some(panel.response.rect);
    menu_clicked
}

/// Draws the parts of the cached bank line, each in its own colour: the supply turns red once
/// none is free, which is why nothing more can be trained.
fn draw_bank(ui: &mut egui::Ui, model: &HudModel) {
    let status = &model.view.status;
    let supply = if status.supply_used >= status.supply_max {
        REFUSAL_COLOR
    } else {
        ui.visuals().strong_text_color()
    };
    let parts = model.resource_line.split(RESOURCE_SEPARATOR);
    for (part, color) in parts.zip([MINERAL_COLOR, GAS_COLOR, supply]) {
        ui.label(
            egui::RichText::new(part)
                .color(color)
                .size(RESOURCE_TEXT_SIZE),
        );
        ui.add_space(8.0);
    }
}

/// Lays out, from the right edge inwards: speed up, the speed, speed down, pause.
fn draw_speed_controls(ui: &mut egui::Ui, lab: &mut LabState, geometry: &mut HudGeometry) {
    let up = ui.add_enabled(
        lab.simulation_speed < MAX_SIMULATION_SPEED,
        egui::Button::new("+"),
    );
    geometry.speed_up = visible(&up, ui.clip_rect());
    if up.clicked() {
        lab.simulation_speed += 1;
    }
    let caption = lab
        .simulation_speed
        .checked_sub(MIN_SIMULATION_SPEED)
        .and_then(|index| SPEED_LABELS.get(index as usize));
    if let Some(caption) = caption {
        ui.label(*caption);
    }
    let down = ui.add_enabled(
        lab.simulation_speed > MIN_SIMULATION_SPEED,
        egui::Button::new("-"),
    );
    geometry.speed_down = visible(&down, ui.clip_rect());
    if down.clicked() {
        lab.simulation_speed -= 1;
    }
    let pause = ui.button(if lab.battle_paused { "Resume" } else { "Pause" });
    geometry.pause = visible(&pause, ui.clip_rect());
    if pause.clicked() {
        lab.battle_paused = !lab.battle_paused;
    }
}

/// Draws the pause button of a network match, which asks the session. A decided match, which is
/// not `undecided`, cannot be paused any more; a pause that still stands can be ended.
fn draw_network_pause(
    ui: &mut egui::Ui,
    net: &mut NetScreens,
    undecided: bool,
    geometry: &mut HudGeometry,
) {
    let paused = net.paused_by_us();
    let button = egui::Button::new(if paused { "Resume" } else { "Pause" });
    let pause = ui.add_enabled(paused || (undecided && net.can_pause()), button);
    geometry.pause = visible(&pause, ui.clip_rect());
    if pause.clicked() {
        net.set_paused(!paused);
    }
}

/// Whether a `CancelProduction` for `structure` still waits for its tick.
///
/// While paused, a second click would address a job index the first has yet to shift.
fn cancel_pending(session: &BattleSession, structure: EntityId) -> bool {
    session.commands.pending_commands().any(|(_, command)| {
        matches!(command.order, UnitOrder::CancelProduction { .. })
            && command.entities.contains(&structure)
    })
}

/// What the command panel draws.
struct CommandSurfaces<'a> {
    model: &'a HudModel,
    card: &'a CommandCard,
    queue: &'a QueuePanel,
    mode: CommandMode,
    cancelling: bool,
    /// The minimap to show in the panel's left part, if the layout draws one.
    minimap: Option<&'a MinimapFrame>,
}

/// Draws the command panel: the minimap in its left part, then three columns, selection, queue
/// and card. Returns the minimap image's response, if it was drawn.
fn draw_command_panel(
    ctx: &egui::Context,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) -> Option<egui::Response> {
    let mut minimap = None;
    let panel = egui::TopBottomPanel::bottom("battle_command")
        .exact_height(COMMAND_PANEL_HEIGHT)
        .resizable(false)
        .show(ctx, |ui| {
            let (left, rest) = minimap_panel::split_command_panel(
                ui.max_rect(),
                surfaces.minimap.map(MinimapFrame::side_points),
            );
            if let (Some(left), Some(frame)) = (left, surfaces.minimap) {
                minimap = minimap_panel::draw_in_panel(ui, frame, left);
            }
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rest), |ui| {
                let [selection, queue, card] = panel_columns(ui.max_rect(), ui.spacing());
                geometry.selection_column = Some(selection);
                geometry.queue_column = Some(queue);
                geometry.card_column = Some(card);
                let column = |rect| egui::UiBuilder::new().max_rect(rect);
                draw_selection(
                    &mut ui.new_child(column(selection)),
                    surfaces.model,
                    geometry,
                );
                draw_queue(&mut ui.new_child(column(queue)), surfaces, intent, geometry);
                draw_card(&mut ui.new_child(column(card)), surfaces, intent, geometry);
            });
        });
    geometry.bottom = Some(panel.response.rect);
    minimap
}

/// Splits `area` into the columns of the selection, the queue and the card, in reading order.
fn panel_columns(area: egui::Rect, spacing: &egui::Spacing) -> [egui::Rect; 3] {
    let gap = spacing.item_spacing.x;
    let share = area.width() * CARD_SHARE;
    let card = share.max(CARD_WIDTH.min(area.width() * CARD_MOST_SHARE));
    let card_left = area.right() - card;
    let room = (card_left - area.left() - 2.0 * gap).max(0.0);
    let queue = (room / 2.0).max(QUEUE_COLUMN_WIDTH.min(room * QUEUE_SHARE));
    let selection = room - queue;
    let column = |left: f32, width: f32| {
        egui::Rect::from_min_size(
            egui::pos2(left, area.top()),
            egui::vec2(width, area.height()),
        )
    };
    [
        column(area.left(), selection),
        column(area.left() + selection + gap, queue),
        egui::Rect::from_min_max(egui::pos2(card_left, area.top()), area.max),
    ]
}

/// Draws what the selected structures are making, how far a foundation has come, or how much of
/// a salvage is left.
fn draw_queue(
    ui: &mut egui::Ui,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let panel = surfaces.queue;
    if let Some(progress) = panel.foundation {
        ui.add(
            egui::ProgressBar::new(progress)
                .desired_height(BAR_HEIGHT)
                .show_percentage(),
        );
        let button =
            egui::Button::new("Cancel build").min_size(egui::vec2(CANCEL_BUTTON_WIDTH, 0.0));
        let cancel = ui.add(button);
        // Under the button, where the queue column's width wraps it.
        if panel.foundation_paused {
            ui.label("Paused: right-click it with a worker");
        }
        geometry.queue_cancel = visible(&cancel, ui.clip_rect());
        if cancel.clicked() {
            intent.action = Some(CardAction::Order(UnitOrder::CancelConstruction));
        }
        return;
    }
    // A salvaging structure takes no order: its countdown alone (plan
    // `2026-12-12-sc2-mechanic-gaps` D-11), the existing progress bar.
    if let Some(left) = panel.salvage {
        ui.add(
            egui::ProgressBar::new(left)
                .desired_height(BAR_HEIGHT)
                .text("Salvaging"),
        );
        return;
    }
    for line in panel.lines() {
        ui.label(line.text.as_str());
    }
    let Some(structure) = panel.structure else {
        return;
    };
    for (position, row) in panel.rows.iter().enumerate() {
        let Some(row) = row else {
            continue;
        };
        ui.horizontal(|ui| {
            let gap = ui.spacing().item_spacing.x;
            let width = (ui.available_width() - gap - QUEUE_BAR_WIDTH).clamp(0.0, QUEUE_ROW_WIDTH);
            let label = item_label(surfaces.model, row.item);
            let words = width - 2.0 * ui.spacing().button_padding.x;
            let color = egui::Color32::PLACEHOLDER;
            let size = egui::TextStyle::Button.resolve(ui.style()).size;
            let name = ui.fonts(|fonts| fitted_name(fonts, label, (size, color), (words, 1)));
            let button = egui::Button::new(name);
            let size = egui::vec2(width, ui.spacing().interact_size.y);
            let click = ui
                .add_enabled_ui(!surfaces.cancelling, |ui| ui.add_sized(size, button))
                .inner
                .on_hover_text(label);
            geometry.queue[position] = visible(&click, ui.clip_rect());
            if click.clicked() {
                intent.cancel_job = Some((structure, row.job_index));
            }
            let mut bar = egui::ProgressBar::new(row.progress).desired_width(ui.available_width());
            if panel.unpowered {
                bar = bar.fill(STANDING_COLOR);
            }
            if position == 0 && panel.unpowered {
                bar = bar.text(PAUSED_TEXT);
            } else if position == 0 && panel.exit_blocked {
                bar = bar.text("Exit blocked");
            } else if position == 0 && panel.supply_blocked {
                bar = bar.text("Needs supply");
            }
            geometry.queue_bars[position] = Some(ui.add(bar).rect);
        });
    }
    if !panel.overflow.is_empty() {
        ui.small(panel.overflow.as_str());
    }
}

/// One button of the card, in `rect`: its key and name, and below them its price, each part in
/// its resource's colour or in red where the bank falls short. Returns what clicking it does: a left
/// click its action, a right click its secondary action (an autocast switch, plan
/// `2026-12-07-autocast-toggle` D-8). A disabled button reports neither.
fn draw_slot(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    (slot, text): (&CardSlot, &SlotText),
    mode: CommandMode,
    model: &HudModel,
) -> (egui::Response, Option<CardAction>) {
    let selected = slot.action == CardAction::Mode(mode);
    let mut button = egui::Button::new("")
        .selected(selected)
        .min_size(rect.size());
    if slot.autocast == Some(true) {
        // An autocast that is on: the accent stroke, the card's selection colour.
        button = button.stroke(ui.visuals().selection.stroke);
    }
    let response = ui
        .add_enabled_ui(slot.enabled, |ui| ui.put(rect, button))
        .inner;
    draw_slot_text(ui, &response, (slot, text), selected, &model.view.status);
    let product = product_of(slot.label).and_then(|unit| model.catalog.archetype(unit));
    let words = |ui: &mut egui::Ui| {
        ui.strong(text.caption.as_str());
        if !text.tooltip.is_empty() {
            ui.label(text.tooltip.as_str());
        }
        if let Some(product) = product {
            ui.label(product.summary.as_str());
        }
    };
    let response = response.on_hover_ui(words).on_disabled_hover_ui(words);
    let action = slot_click(&response, slot);
    (response, action)
}

/// Lays `text` out in `width` points and at most `rows` rows, in the largest of its own `size` and
/// [`TIGHT_NAME_SIZES`] that shows it whole and breaks no word; where none does, in the smallest,
/// cut at its end.
fn fitted_name(
    fonts: &egui::text::Fonts,
    text: &str,
    (size, color): (f32, egui::Color32),
    (width, rows): (f32, usize),
) -> std::sync::Arc<egui::Galley> {
    let lay = |size: f32| {
        let font = egui::FontId::proportional(size);
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
        job.wrap.max_rows = rows;
        fonts.layout_job(job)
    };
    let mut name = lay(size);
    for smaller in TIGHT_NAME_SIZES.into_iter().filter(|&tight| tight < size) {
        if is_whole(&name) {
            break;
        }
        name = lay(smaller);
    }
    name
}

/// Whether `name` is not cut and every row but its last ends between two words.
fn is_whole(name: &egui::Galley) -> bool {
    let broken = |row: &egui::epaint::text::Row| {
        let last = row.glyphs.last();
        last.is_some_and(|glyph| !glyph.chr.is_whitespace() && glyph.chr != '-')
    };
    let before_last = name.rows.len().saturating_sub(1);
    !name.elided && !name.rows[..before_last].iter().any(broken)
}

/// Paints the words of a card button over it. They are not the button's own text, because egui
/// would centre the name over the price.
fn draw_slot_text(
    ui: &egui::Ui,
    response: &egui::Response,
    (slot, text): (&CardSlot, &SlotText),
    selected: bool,
    bank: &PlayerStatusView,
) {
    let shade = |color| {
        if slot.enabled {
            color
        } else {
            ui.visuals().gray_out(color)
        }
    };
    let painter = ui.painter();
    let room = response.rect.shrink2(CARD_PADDING);
    let color = ui
        .style()
        .interact_selectable(response, selected)
        .text_color();
    let look = (CARD_NAME_SIZE, shade(color));
    let space = (room.width(), CARD_NAME_ROWS);
    let mut name = ui.fonts(|fonts| fitted_name(fonts, &text.caption, look, space));
    if name.elided && !text.short_caption.is_empty() {
        name = ui.fonts(|fonts| fitted_name(fonts, &text.short_caption, look, space));
    }
    painter.galley(room.min, name, color);
    let Some(price) = slot.price else {
        return;
    };
    let mut left = room.left_bottom();
    for (words, cost, held, color) in [
        (&text.minerals, price.minerals, bank.minerals, MINERAL_COLOR),
        (&text.gas, price.gas, bank.gas, GAS_COLOR),
    ] {
        if cost == 0 {
            continue;
        }
        let color = if held < cost { REFUSAL_COLOR } else { color };
        let font = egui::FontId::proportional(CARD_PRICE_SIZE);
        let drawn = painter.text(left, egui::Align2::LEFT_BOTTOM, words, font, shade(color));
        left.x = drawn.right() + 2.0 * CARD_PADDING.x;
    }
}

/// What `response` asks of `slot` this frame: its action on a left click, its secondary action on
/// a right click, nothing otherwise. Egui reports no click on a disabled button, so a locked
/// slot asks nothing (plan `2026-12-07-autocast-toggle` D-8).
fn slot_click(response: &egui::Response, slot: &CardSlot) -> Option<CardAction> {
    if response.clicked() {
        Some(slot.action.clone())
    } else if response.secondary_clicked() {
        slot.secondary.clone()
    } else {
        None
    }
}

/// The column of each fixed entry and the number of columns of their row, from which of them are
/// shown. Each has its own column but the sixth, the channel's Cancel: it takes the right-most one
/// that Build or another Cancel leaves free, and the row is cut in six only when all are shown.
fn fixed_columns(shown: [bool; FIXED_SLOTS]) -> ([usize; FIXED_SLOTS], usize) {
    let mut columns: [usize; FIXED_SLOTS] = std::array::from_fn(|entry| entry);
    let channel = FIXED_SLOTS - 1;
    if !shown[channel] {
        return (columns, CARD_COLUMNS);
    }
    match (2..CARD_COLUMNS).rev().find(|&entry| !shown[entry]) {
        Some(free) => {
            columns[channel] = free;
            (columns, CARD_COLUMNS)
        }
        None => (columns, FIXED_SLOTS),
    }
}

/// Draws the card as a grid: three rows of positions, then Stop, Hold, Build and the Cancels.
fn draw_card(
    ui: &mut egui::Ui,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let area = ui.max_rect();
    #[expect(
        clippy::cast_precision_loss,
        reason = "both counts are small constants"
    )]
    let cell = egui::vec2(
        area.width() / CARD_COLUMNS as f32,
        area.height() / CARD_ROWS as f32,
    );
    let rect_of = |position: usize| {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a grid position is a small number"
        )]
        let corner = egui::vec2(
            (position % CARD_COLUMNS) as f32 * cell.x,
            (position / CARD_COLUMNS) as f32 * cell.y,
        );
        egui::Rect::from_min_size(area.min + corner, cell - egui::Vec2::splat(CARD_GAP))
    };
    let (card, mode) = (surfaces.card, surfaces.mode);
    let model = surfaces.model;
    for (position, (slot, text)) in card.slots.iter().zip(&card.text).enumerate() {
        if let Some(slot) = slot {
            let (response, action) = draw_slot(ui, rect_of(position), (slot, text), mode, model);
            geometry.card[position] = visible(&response, ui.clip_rect());
            intent.action = action.or(intent.action.take());
        }
    }
    let (columns, row) = fixed_columns(std::array::from_fn(|entry| card.fixed[entry].is_some()));
    let first = rect_of(CARD_COLUMNS * (CARD_ROWS - 1));
    #[expect(clippy::cast_precision_loss, reason = "a column is a small number")]
    let fixed_rect = |column: usize| {
        let width = area.width() / row as f32;
        let corner = first.min + egui::vec2(column as f32 * width, 0.0);
        egui::Rect::from_min_size(corner, egui::vec2(width - CARD_GAP, first.height()))
    };
    for (position, (slot, text)) in card.fixed.iter().zip(&card.fixed_text).enumerate() {
        if let Some(slot) = slot {
            let (response, action) =
                draw_slot(ui, fixed_rect(columns[position]), (slot, text), mode, model);
            geometry.card_fixed[position] = visible(&response, ui.clip_rect());
            intent.action = action.or(intent.action.take());
        }
    }
}

/// Draws what is selected: one unit with its bars, or several as names and counts.
fn draw_selection(ui: &mut egui::Ui, model: &HudModel, geometry: &mut HudGeometry) {
    if !model.power_line.is_empty() {
        let text = egui::RichText::new(model.power_line.as_str())
            .strong()
            .color(NO_POWER_COLOR);
        let line = ui.label(text);
        geometry.power_line = visible(&line, ui.clip_rect());
    }
    if let Some(focus) = model.focus {
        draw_focused_unit(ui, model, focus, geometry);
    } else {
        egui::ScrollArea::vertical()
            .id_salt("battle_selection_groups")
            .show(ui, |ui| {
                for group in model.selection_groups() {
                    ui.label(group.label.as_str());
                }
            });
    }
}

fn draw_focused_unit(
    ui: &mut egui::Ui,
    model: &HudModel,
    focus: FocusedUnit,
    geometry: &mut HudGeometry,
) {
    ui.strong(model.catalog.label(focus.unit_type));
    // Plan `2026-12-15-swarm-playable` D-6: interim placeholder media is labelled, muted.
    if let Some(placeholder) = model.catalog.placeholder(focus.unit_type) {
        let line = ui.weak(placeholder);
        geometry.placeholder_line = visible(&line, ui.clip_rect());
    }
    ui.small("Health");
    ui.add(
        egui::ProgressBar::new(focus.health)
            .desired_height(BAR_HEIGHT)
            .fill(HEALTH_COLOR),
    );
    if let Some(shield) = focus.shield {
        ui.small("Shield");
        ui.add(
            egui::ProgressBar::new(shield)
                .desired_height(BAR_HEIGHT)
                .fill(SHIELD_COLOR),
        );
    }
    if let Some(energy) = focus.energy {
        let line = ui.small(model.energy_line.as_str());
        geometry.energy_line = visible(&line, ui.clip_rect());
        #[expect(clippy::cast_precision_loss, reason = "a few hundred points")]
        let share = energy.energy as f32 / energy.max_energy.max(1) as f32;
        ui.add(
            egui::ProgressBar::new(share)
                .desired_height(BAR_HEIGHT)
                .fill(ENERGY_COLOR),
        );
    }
    // Plan `2026-12-01-death-spawns-and-hangar-commands` D-10: the hangar's members, cached.
    if focus.hangar.is_some() && !model.hangar_line.is_empty() {
        let line = ui.small(model.hangar_line.as_str());
        geometry.hangar_line = visible(&line, ui.clip_rect());
    }
    // Plan `2026-12-02-morphs-larva-warpin-power` WP3 (Q0177's default (a)) and WP8: the
    // structure's or the cocoon's or egg's morph, its line cached and its progress as a bar.
    if let Some(morph) = focus.morph {
        let line = ui.small(model.morph_line.as_str());
        geometry.morph_line = visible(&line, ui.clip_rect());
        let bar = egui::ProgressBar::new(morph.progress).desired_height(BAR_HEIGHT);
        ui.add(if focus.unpowered {
            bar.fill(STANDING_COLOR).text(PAUSED_TEXT)
        } else {
            bar.show_percentage()
        });
    }
    // Plan `2026-12-15-hellbat-archon-battlecruiser` §10: a merged unit's forming and a cast's
    // prep, on the existing progress bar.
    if let Some(forming) = focus.forming {
        ui.add(
            egui::ProgressBar::new(forming)
                .desired_height(BAR_HEIGHT)
                .text("Merging"),
        );
    }
    if let Some(prep) = focus.prep {
        ui.add(
            egui::ProgressBar::new(prep)
                .desired_height(BAR_HEIGHT)
                .text("Preparing"),
        );
    }
    // Plan `2026-12-02-morphs-larva-warpin-power` WP8: a spawner's larva and inject, cached.
    if focus.larva.is_some() && !model.larva_line.is_empty() {
        let line = ui.small(model.larva_line.as_str());
        geometry.larva_line = visible(&line, ui.clip_rect());
    }
    // Plan `2026-12-09-nydus-network` D-11 (C-3): a carrier's passengers, cached; a shared
    // hold's exit shows the hold's count.
    if focus.cargo.is_some() && !model.cargo_line.is_empty() {
        let line = ui.small(model.cargo_line.as_str());
        geometry.cargo_line = visible(&line, ui.clip_rect());
    }
}

const fn tone_color(tone: FeedTone) -> egui::Color32 {
    match tone {
        FeedTone::Refusal => REFUSAL_COLOR,
        FeedTone::Notice => NOTICE_COLOR,
        FeedTone::Milestone => MILESTONE_COLOR,
    }
}

/// One line shown over the world.
fn message(text: &str, color: egui::Color32) -> egui::Label {
    message_sized(text, color, MESSAGE_TEXT_SIZE)
}

/// [`message`] at `size` egui points.
fn message_sized(text: &str, color: egui::Color32, size: f32) -> egui::Label {
    let text = egui::RichText::new(text).color(color).size(size);
    egui::Label::new(text).selectable(false)
}

/// The backdrop of the lines shown over the world.
pub(crate) fn message_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(MESSAGE_BACKDROP)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 4))
}

/// Says why the site under the pointer is refused, on an area that takes no input.
fn draw_site_note(ctx: &egui::Context, reason: &str, geometry: &mut HudGeometry) {
    let world = ctx.available_rect();
    let area = egui::Area::new(egui::Id::new("battle_site_note"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(world.center_top() + egui::vec2(0.0, SITE_NOTE_MARGIN))
        .interactable(false)
        .show(ctx, |ui| {
            // Never wrapped: an area offers its content the width it had on the frame before,
            // so a reason longer than the last one would be squeezed into it.
            message_frame().show(ui, |ui| ui.add(message(reason, REFUSAL_COLOR).extend()));
        });
    geometry.site_note = Some(area.response.rect);
}

/// Draws the live feed lines at the bottom left of the world, on an area that takes no input:
/// the dropped building orders in their own framed block above the ordinary lines.
///
/// The area stands at the world's top left and the lines are placed inside it by the height they
/// have on this frame, measured unseen first. An area places itself by the size it had on the
/// frame before, so one pinned by its bottom edge reached over the panel whenever it grew.
fn draw_feed(ctx: &egui::Context, feed: &BattleFeed, geometry: &mut HudGeometry) {
    if feed.lines().next().is_none() && feed.dropped().next().is_none() {
        return;
    }
    let world = ctx.available_rect();
    egui::Area::new(egui::Id::new("battle_feed"))
        .fixed_pos(world.left_top())
        .interactable(false)
        .show(ctx, |ui| {
            let unseen = egui::UiBuilder::new()
                .id_salt("battle_feed_measure")
                .max_rect(world)
                .sizing_pass()
                .invisible();
            let mut measure = ui.new_child(unseen);
            draw_feed_blocks(&mut measure, feed);
            let height = measure.min_rect().height();
            let corner = egui::pos2(
                world.left() + FEED_MARGIN,
                world.bottom() - FEED_MARGIN - height,
            );
            let placed = egui::UiBuilder::new()
                .id_salt("battle_feed_lines")
                .max_rect(egui::Rect::from_min_size(corner, world.size()));
            let mut lines = ui.new_child(placed);
            geometry.dropped = draw_feed_blocks(&mut lines, feed).or(geometry.dropped);
            geometry.feed = Some(lines.min_rect());
        });
}

/// The feed's two blocks from the top of `ui` down; returns the rectangle of the dropped
/// orders' block, if there is one.
fn draw_feed_blocks(ui: &mut egui::Ui, feed: &BattleFeed) -> Option<egui::Rect> {
    ui.set_max_width(FEED_WIDTH);
    let dropped = feed.dropped().next().is_some().then(|| {
        let framed = message_frame()
            .stroke(egui::Stroke::new(DROPPED_FRAME_WIDTH, NOTICE_COLOR))
            .show(ui, |ui| {
                for line in feed.dropped() {
                    ui.add(message_sized(&line.text, NOTICE_COLOR, DROPPED_TEXT_SIZE));
                }
            });
        framed.response.rect
    });
    if feed.lines().next().is_some() {
        message_frame().show(ui, |ui| {
            for line in feed.lines() {
                ui.add(message(line.text.as_str(), tone_color(line.tone)));
            }
        });
    }
    dropped
}

/// Says in the world that the match is paused, on an area that takes no input.
fn draw_paused(ctx: &egui::Context, geometry: &mut HudGeometry) {
    let world = ctx.available_rect();
    let at = world.center_top() + egui::vec2(0.0, world.height() * PAUSED_HEIGHT_SHARE);
    let area = egui::Area::new(egui::Id::new("battle_paused"))
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(at)
        .interactable(false)
        .show(ctx, |ui| {
            message_frame().show(ui, |ui| {
                ui.add(message_sized(
                    "Paused",
                    egui::Color32::WHITE,
                    PAUSED_TEXT_SIZE,
                ));
            });
        });
    geometry.paused = Some(area.response.rect);
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::input_bindings::COMMAND_CARD_KEYS;
    use sim_types::AutocastKey;

    const CENTRE: egui::Pos2 = egui::pos2(60.0, 40.0);

    #[test]
    fn every_shown_fixed_entry_has_a_column_of_its_own() {
        for mask in 0..1_u32 << FIXED_SLOTS {
            let shown: [bool; FIXED_SLOTS] = std::array::from_fn(|entry| mask & (1 << entry) != 0);
            let (columns, row) = fixed_columns(shown);
            let used: Vec<usize> = (0..FIXED_SLOTS)
                .filter(|&entry| shown[entry])
                .map(|entry| columns[entry])
                .collect();
            for (index, column) in used.iter().enumerate() {
                assert!(*column < row, "{shown:?}");
                assert!(!used[index + 1..].contains(column), "{shown:?}");
            }
            let full = shown[2..].iter().all(|entry| *entry);
            assert_eq!(row == FIXED_SLOTS, full, "{shown:?}");
        }
    }

    fn slot(enabled: bool) -> CardSlot {
        CardSlot {
            action: CardAction::Order(UnitOrder::HangarBuild),
            enabled,
            key: COMMAND_CARD_KEYS[0],
            label: super::super::card::CardLabel::Build,
            lock: None,
            price: None,
            spend: None,
            secondary: Some(CardAction::Order(UnitOrder::SetAutocast {
                ability: AutocastKey::AttackDash,
                on: false,
            })),
            autocast: Some(true),
        }
    }

    /// Runs one frame drawing `slot` with `events`; returns what the slot asked and whether
    /// egui held the pointer (the world's reader then takes no press, `input_policy`).
    fn frame(
        context: &egui::Context,
        slot: &CardSlot,
        events: Vec<egui::Event>,
    ) -> (Option<CardAction>, bool) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        let mut asked = None;
        let _ = context.run(input, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let rect = egui::Rect::from_center_size(CENTRE, egui::vec2(100.0, 40.0));
                let text = SlotText::default();
                let model = HudModel::default();
                asked = draw_slot(ui, rect, (slot, &text), CommandMode::Normal, &model).1;
            });
        });
        (asked, context.is_pointer_over_area())
    }

    fn press(button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: CENTRE,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Clicks `button` on `slot` over three frames; returns every frame's ask and whether egui
    /// held the pointer on each.
    fn click(slot: &CardSlot, button: egui::PointerButton) -> Vec<(Option<CardAction>, bool)> {
        let context = egui::Context::default();
        vec![
            frame(&context, slot, vec![egui::Event::PointerMoved(CENTRE)]),
            frame(&context, slot, vec![press(button, true)]),
            frame(&context, slot, vec![press(button, false)]),
            frame(&context, slot, Vec::new()),
        ]
    }

    /// The rectangle `draw_site_note` gives `reason` on the next frame of `context`.
    fn note(context: &egui::Context, reason: &str) -> egui::Rect {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..egui::RawInput::default()
        };
        let mut geometry = HudGeometry::default();
        let _ = context.run(input, |context| {
            draw_site_note(context, reason, &mut geometry);
        });
        geometry.site_note.expect("invariant: the note was drawn")
    }

    /// An area offers its content the width it had before, so a reason after a shorter one was
    /// squeezed into three or four lines.
    #[test]
    fn a_long_refusal_after_a_short_one_stays_on_one_line() {
        let context = egui::Context::default();
        note(&context, "blocked");
        let short = note(&context, "blocked");
        note(&context, "a structure is in the way of this site");
        let long = note(&context, "a structure is in the way of this site");
        assert!((long.height() - short.height()).abs() < 1.0, "{long:?}");
        assert!(long.width() > 3.0 * short.width(), "{long:?}");
    }

    /// Every name the card or the queue can show is whole at 1024 points, the smallest width the
    /// game is laid out for: "Force-..." does not say which unit it is.
    #[test]
    #[expect(clippy::cast_precision_loss, reason = "a small constant")]
    fn every_catalog_name_fits_a_card_button_of_a_small_window() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let context = egui::Context::default();
        let mut cut = Vec::new();
        let _ = context.run(egui::RawInput::default(), |context| {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(828.0, 176.0));
            let [_, _, card] = panel_columns(area, &context.style().spacing);
            let width = card.width() / CARD_COLUMNS as f32 - CARD_GAP - 2.0 * CARD_PADDING.x;
            let units = catalogs.units.archetypes().map(|kind| &kind.display_name);
            let upgrades = catalogs.upgrades.upgrades().map(|kind| &kind.display_name);
            for name in units.chain(upgrades) {
                let caption = format!("Q  {name}");
                let look = (CARD_NAME_SIZE, egui::Color32::WHITE);
                let name = context
                    .fonts(|fonts| fitted_name(fonts, &caption, look, (width, CARD_NAME_ROWS)));
                if !is_whole(&name) {
                    let rows: Vec<String> = name
                        .rows
                        .iter()
                        .map(egui::epaint::text::Row::text)
                        .collect();
                    cut.push(rows.join("|"));
                }
            }
        });
        assert!(cut.is_empty(), "{cut:#?}");
    }

    /// Draws one frame of `feed` over a world above the command panel. Returns the lowest
    /// point painted and the world's bottom.
    fn feed_frame(context: &egui::Context, feed: &BattleFeed) -> (Option<f32>, f32) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..egui::RawInput::default()
        };
        let mut geometry = HudGeometry::default();
        let mut bottom = 0.0;
        let output = context.run(input, |context| {
            egui::TopBottomPanel::bottom("panel")
                .exact_height(COMMAND_PANEL_HEIGHT)
                .show(context, |_| {});
            bottom = context.available_rect().bottom();
            draw_feed(context, feed, &mut geometry);
        });
        // The feed's text is the only text of the frame.
        let lowest = output
            .shapes
            .iter()
            .filter(|shape| matches!(shape.shape, egui::Shape::Text(_)))
            .map(|shape| shape.shape.visual_bounding_rect().bottom())
            .max_by(f32::total_cmp);
        (lowest, bottom)
    }

    #[test]
    fn a_feed_that_grows_stays_above_the_panel_on_the_frame_it_grows() {
        let context = egui::Context::default();
        let mut feed = BattleFeed::default();
        let lines = [
            "Order rejected: a structure is in the way",
            "Production order rejected: not enough minerals (need 100, have 85) and more",
            "Construction complete",
            "Welder Drone could not reach the minerals",
            "Welder Drone could not reach the building site",
        ];
        let mut painted = 0;
        for line in lines {
            feed.begin_line(FeedTone::Refusal, 100.0).push_str(line);
            for _ in 0..3 {
                let (lowest, bottom) = feed_frame(&context, &feed);
                if let Some(lowest) = lowest {
                    assert!(lowest <= bottom, "{line}: {lowest} below {bottom}");
                    painted += 1;
                }
            }
        }
        assert!(painted > lines.len(), "the frames showed their text");
    }

    /// C-5 (plan `2026-12-07-autocast-toggle`): a right click on an entry asks its secondary
    /// action once, a left click its action once, a disabled entry asks nothing, and egui holds
    /// the pointer throughout, so the world's right-press reader issues no smart command.
    #[test]
    fn c5_a_right_click_asks_the_secondary_action_once_and_stays_in_the_panel() {
        let enabled = slot(true);
        let right = click(&enabled, egui::PointerButton::Secondary);
        let asked: Vec<Option<&CardAction>> = right
            .iter()
            .filter_map(|(a, _)| a.as_ref())
            .map(Some)
            .collect();
        assert_eq!(asked, [enabled.secondary.as_ref()]);
        assert!(
            right.iter().all(|(_, held)| *held),
            "the panel holds the pointer"
        );
        let left = click(&enabled, egui::PointerButton::Primary);
        let asked: Vec<&CardAction> = left.iter().filter_map(|(a, _)| a.as_ref()).collect();
        assert_eq!(asked, [&enabled.action]);
        let locked = slot(false);
        for button in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
            assert!(click(&locked, button).iter().all(|(a, _)| a.is_none()));
        }
    }
}
