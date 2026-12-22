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
use sim_types::{EntityId, UnitOrder};

use super::actions::HudIntent;
use super::card::{CardAction, CardSlot, CommandCard, SlotText};
use super::feed::{BattleFeed, FeedTone};
use super::model::{FocusedUnit, HudModel};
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

const HEALTH_COLOR: egui::Color32 = egui::Color32::from_rgb(70, 190, 90);
const SHIELD_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 150, 230);
const REFUSAL_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 140, 120);
const NOTICE_COLOR: egui::Color32 = egui::Color32::from_rgb(240, 210, 130);
const MILESTONE_COLOR: egui::Color32 = egui::Color32::from_rgb(140, 230, 150);

// PERFORMANCE RATIONALE:
// Why: egui is an immediate-mode library: it lays out every widget and copies its text every
// frame, and that allocation is inside the library, where no caller can remove it.
// What: This code adds none of its own. Text arrives cached in `HudModel` and `BattleFeed`, and
// refreshing those is what the no-allocation rule of the charter governs.
// Trade-off: A number on screen goes through a cached string rather than a `format!` at the widget.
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
    mut setup: ResMut<'_, SkirmishSetup>,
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
    // repaired by resetting simulation state.
    let resettable = lab.battle_failure.is_some() && !media_failed;
    let recovery =
        failure.and_then(|message| draw_failure(ctx, message, resettable, &mut geometry));
    match recovery {
        Some(Recovery::Reset) => lab.battle_reset_requested = true,
        Some(Recovery::Setup) => setup.request_open(),
        None => {}
    }

    if model.viewer.is_some() {
        let enabled = session.is_ready() && !failed;
        if draw_resource_bar(ctx, &model, &mut lab, enabled, &mut geometry) {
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
        if let Some(reason) = preview.refusal() {
            draw_site_note(ctx, reason, &mut geometry);
        }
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
/// world cannot repair offers none.
fn draw_failure(
    ctx: &egui::Context,
    message: &str,
    resettable: bool,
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

/// Draws the bank, the clock, the pause and speed controls and the menu button. Returns whether
/// the menu button was clicked; the result window replaces the menu once the match is over.
fn draw_resource_bar(
    ctx: &egui::Context,
    model: &HudModel,
    lab: &mut LabState,
    enabled: bool,
    geometry: &mut HudGeometry,
) -> bool {
    let mut menu_clicked = false;
    let panel = egui::TopBottomPanel::top("battle_resources")
        .exact_height(RESOURCE_BAR_HEIGHT)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(model.resource_line.as_str());
                ui.separator();
                ui.label(model.clock_line.as_str());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let menu = ui.add_enabled(model.orders_open, egui::Button::new("Menu"));
                    geometry.menu = visible(&menu, ui.clip_rect());
                    menu_clicked = menu.clicked();
                    ui.separator();
                    ui.add_enabled_ui(enabled, |ui| {
                        draw_speed_controls(ui, lab, geometry);
                    });
                });
            });
        });
    geometry.top = Some(panel.response.rect);
    menu_clicked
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
                ui.columns_const(|[selection, queue, card]| {
                    geometry.selection_column = Some(selection.max_rect());
                    geometry.queue_column = Some(queue.max_rect());
                    geometry.card_column = Some(card.max_rect());
                    draw_selection(selection, surfaces.model, geometry);
                    draw_queue(queue, surfaces, intent, geometry);
                    draw_card(card, surfaces, intent, geometry);
                });
            });
        });
    geometry.bottom = Some(panel.response.rect);
    minimap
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
        let cancel = ui
            .add(egui::Button::new("Cancel build").min_size(egui::vec2(CANCEL_BUTTON_WIDTH, 0.0)));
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
            let button = egui::Button::new(item_label(surfaces.model, row.item))
                .truncate()
                .min_size(egui::vec2(QUEUE_ROW_WIDTH, 0.0));
            let click = ui.add_enabled(!surfaces.cancelling, button);
            geometry.queue[position] = visible(&click, ui.clip_rect());
            if click.clicked() {
                intent.cancel_job = Some((structure, row.job_index));
            }
            let mut bar = egui::ProgressBar::new(row.progress);
            if position == 0 && panel.exit_blocked {
                bar = bar.text("Exit blocked");
            } else if position == 0 && panel.supply_blocked {
                bar = bar.text("Needs supply");
            }
            ui.add(bar);
        });
    }
    if !panel.overflow.is_empty() {
        ui.small(panel.overflow.as_str());
    }
}

/// One button of the card, in `rect`. Returns what clicking it does: a left click its action, a
/// right click its secondary action (an autocast switch, plan `2026-12-07-autocast-toggle` D-8).
/// A disabled button reports neither.
fn draw_slot(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    slot: &CardSlot,
    text: &SlotText,
    mode: CommandMode,
) -> (egui::Response, Option<CardAction>) {
    let mut button = egui::Button::new(text.caption.as_str())
        .truncate()
        .selected(slot.action == CardAction::Mode(mode))
        .min_size(rect.size());
    if slot.autocast == Some(true) {
        // An autocast that is on: the accent stroke, the card's selection colour.
        button = button.stroke(ui.visuals().selection.stroke);
    }
    let mut response = ui
        .add_enabled_ui(slot.enabled, |ui| ui.put(rect, button))
        .inner;
    if !text.tooltip.is_empty() {
        response = response
            .on_hover_text(text.tooltip.as_str())
            .on_disabled_hover_text(text.tooltip.as_str());
    }
    let action = slot_click(&response, slot);
    (response, action)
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

/// Draws the card as a grid: three rows of positions, then Stop and Hold.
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
    for (position, (slot, text)) in card.slots.iter().zip(&card.text).enumerate() {
        if let Some(slot) = slot {
            let (response, action) = draw_slot(ui, rect_of(position), slot, text, mode);
            geometry.card[position] = visible(&response, ui.clip_rect());
            intent.action = action.or(intent.action.take());
        }
    }
    let fixed_row = CARD_COLUMNS * (CARD_ROWS - 1);
    for (position, (slot, text)) in card.fixed.iter().zip(&card.fixed_text).enumerate() {
        if let Some(slot) = slot {
            let (response, action) = draw_slot(ui, rect_of(fixed_row + position), slot, text, mode);
            geometry.card_fixed[position] = visible(&response, ui.clip_rect());
            intent.action = action.or(intent.action.take());
        }
    }
}

/// Draws what is selected: one unit with its bars, or several as names and counts.
fn draw_selection(ui: &mut egui::Ui, model: &HudModel, geometry: &mut HudGeometry) {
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
        ui.add(
            egui::ProgressBar::new(morph.progress)
                .desired_height(BAR_HEIGHT)
                .show_percentage(),
        );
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

/// Says why the site under the pointer is refused, on an area that takes no input.
fn draw_site_note(ctx: &egui::Context, reason: &str, geometry: &mut HudGeometry) {
    let world = ctx.available_rect();
    let area = egui::Area::new(egui::Id::new("battle_site_note"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(world.center_top() + egui::vec2(0.0, SITE_NOTE_MARGIN))
        .interactable(false)
        .show(ctx, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(reason).color(REFUSAL_COLOR))
                    .selectable(false),
            );
        });
    geometry.site_note = Some(area.response.rect);
}

/// Draws the live feed lines at the bottom left of the world, on an area that takes no input.
fn draw_feed(ctx: &egui::Context, feed: &BattleFeed, geometry: &mut HudGeometry) {
    if feed.lines().next().is_none() {
        return;
    }
    let world = ctx.available_rect();
    let area = egui::Area::new(egui::Id::new("battle_feed"))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(world.left_bottom() + egui::vec2(FEED_MARGIN, -FEED_MARGIN))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_max_width(FEED_WIDTH);
            for line in feed.lines() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(line.text.as_str()).color(tone_color(line.tone)),
                    )
                    .selectable(false),
                );
            }
        });
    geometry.feed = Some(area.response.rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_bindings::COMMAND_CARD_KEYS;
    use sim_types::AutocastKey;

    const CENTRE: egui::Pos2 = egui::pos2(60.0, 40.0);

    fn slot(enabled: bool) -> CardSlot {
        CardSlot {
            action: CardAction::Order(UnitOrder::HangarBuild),
            enabled,
            key: COMMAND_CARD_KEYS[0],
            label: super::super::card::CardLabel::Build,
            lock: None,
            price: None,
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
                asked = draw_slot(ui, rect, slot, &text, CommandMode::Normal).1;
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
