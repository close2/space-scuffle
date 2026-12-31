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

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use sim_types::{EntityId, UnitOrder};

use super::actions::HudIntent;
use super::card::CommandCard;
use super::card_panel::{
    draw_card, CARD_FOOT_SIZE, CARD_NAME_SIZE, CARD_PRICE_SIZE, LOCK_MARK, LOCK_SIZE,
    WIDE_FOOT_SIZE,
};
use super::feed::{capitalize, BattleFeed, FeedTone};
use super::forms::{self, Forms};
use super::look::{self, HudArt, HudFontFiles, HudFonts, Weight};
use super::model::{HudModel, RESOURCE_SEPARATOR};
use super::placement::PlacementPreview;
use super::queue::QueuePanel;
use super::selection_panel::{
    draw_portrait, draw_queue, draw_selection, JOB_NAME_SIZES, LINE_SIZE, QUEUE_HEIGHT,
};
use super::{HudGeometry, HudLayout};
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::session::BattleSession;
use crate::hud_pictures::HudPictures;
use crate::input_bindings::{any_pressed, ALT_MODIFIERS, SHIFT_MODIFIERS};
use crate::lab_ui::LabState;
use crate::media::ClientMediaStatus;
use crate::minimap::alerts::AlertLog;
use crate::minimap::panel::MinimapHud;
use crate::minimap::style::MinimapStyleStatus;
use crate::minimap::{panel as minimap_panel, MinimapFrame, MinimapIntent};
use crate::player_presentation::{PlayerPalette, PresentationStatus};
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

/// Size of the failure banner's buttons, in egui points.
const FAILURE_BUTTON: egui::Vec2 = egui::Vec2::new(200.0, 32.0);

/// Widest a feed line grows before wrapping, in egui points.
const FEED_WIDTH: f32 = 420.0;

/// Gap between the feed and the edges of the world rectangle, in egui points.
const FEED_MARGIN: f32 = 8.0;

/// Gap between the panel's edge and its wells, and between two of them, in egui points.
const PANEL_GAP: f32 = 4.0;

/// Gap between a well's edge and what it holds, in egui points.
const WELL_PADDING: f32 = 7.0;

/// Share of the room right of the minimap that the command card takes.
const CARD_SHARE: f32 = 0.46;

/// Least and greatest width of the card, in egui points: with less a name of two long words does
/// not fit its button, with more its buttons are mostly empty.
const CARD_WIDTH: [f32; 2] = [446.0, 640.0];

/// Most of the room beside the minimap that the card takes for its least width.
const CARD_MOST_SHARE: f32 = 0.54;

/// Most of the room left of the card that the portrait takes.
const PORTRAIT_SHARE: f32 = 0.42;

/// How far below the pointer the note on a refused site begins, in egui points: under the ghost of
/// an ordinary footprint.
const SITE_NOTE_DROP: f32 = 44.0;

/// Text size of the bank and the clock, in egui points.
const RESOURCE_TEXT_SIZE: f32 = 16.0;

/// Text size of the resource bar's labels and buttons, in egui points.
const BUTTON_TEXT_SIZE: f32 = 13.0;

/// Height of the resource bar's buttons, in egui points.
const BAR_BUTTON_HEIGHT: f32 = 19.0;

/// Text sizes of the players' names in the resource bar, in egui points: the largest at which both
/// fit is taken.
const NAME_TEXT_SIZES: [f32; 4] = [15.0, 14.0, 13.0, 12.0];

/// What stands between the two names.
const NAMES_BETWEEN: &str = "vs";

/// Gap between the names and what stands beside and between them, in egui points.
const NAMES_GAP: f32 = 7.0;

/// Width of the menu button, in egui points.
const MENU_BUTTON_WIDTH: f32 = 54.0;

/// Width of the pause button, in egui points, enough for either of its words.
const PAUSE_BUTTON_WIDTH: f32 = 62.0;

/// Width of the speed buttons and of the speed between them, in egui points.
const STEP_BUTTON_WIDTH: f32 = 24.0;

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
fn warm_glyphs(
    ctx: &egui::Context,
    files: &mut HudFontFiles,
    fonts: &mut HudFonts,
    warmed: &mut Option<f32>,
) {
    let scale = ctx.pixels_per_point();
    if !fonts.load(ctx, files) && *warmed == Some(scale) {
        return;
    }
    *warmed = Some(scale);
    let glyphs: String = (' '..='~').chain(['×', '·', '…', '–']).collect();
    let sizes = [
        CARD_NAME_SIZE,
        CARD_FOOT_SIZE,
        WIDE_FOOT_SIZE,
        CARD_PRICE_SIZE,
        RESOURCE_TEXT_SIZE,
        MESSAGE_TEXT_SIZE,
        DROPPED_TEXT_SIZE,
        PAUSED_TEXT_SIZE,
        LINE_SIZE,
    ];
    for size in sizes.into_iter().chain(JOB_NAME_SIZES) {
        for font in [fonts.text(size), fonts.strong(size)] {
            ctx.fonts(|laid| laid.layout_no_wrap(glyphs.clone(), font, egui::Color32::WHITE));
        }
    }
    let font = egui::FontId::proportional(LOCK_SIZE);
    ctx.fonts(|laid| laid.layout_no_wrap(LOCK_MARK.to_owned(), font, egui::Color32::WHITE));
}

/// What the HUD dresses its surfaces with.
#[derive(SystemParam)]
pub struct HudDress<'w, 's> {
    pictures: Option<Res<'w, HudPictures>>,
    palette: Option<Res<'w, PlayerPalette>>,
    font_files: ResMut<'w, HudFontFiles>,
    fonts: ResMut<'w, HudFonts>,
    /// The window's scale the glyphs were last drawn for.
    warmed: Local<'s, Option<f32>>,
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
    (mut setup, mut net, dress): (
        ResMut<'_, SkirmishSetup>,
        ResMut<'_, NetScreens>,
        HudDress<'_, '_>,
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
    let press = press_modifiers(&keyboard, minimap_alerts.as_deref(), *mode);
    if let Some(intent) = minimap_intent.as_deref_mut() {
        *intent = MinimapIntent::default();
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut().map(|ctx| &*ctx) else {
        return;
    };
    let HudDress {
        pictures,
        palette,
        mut font_files,
        mut fonts,
        mut warmed,
    } = dress;
    warm_glyphs(ctx, &mut font_files, &mut fonts, &mut warmed);
    let art = HudArt {
        fonts: &fonts,
        pictures: pictures.as_deref(),
    };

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
    let offers = (resettable, !setup.covers_window());
    let recovery =
        failure.and_then(|message| draw_failure(ctx, &art, message, offers, &mut geometry));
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
        let dress = (&art, palette.as_deref());
        if draw_resource_bar(ctx, &model, dress, &mut clock, &mut intent, &mut geometry) {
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
            art,
            owner_color: model
                .lead
                .and_then(|lead| palette.as_deref()?.resolve(lead.owner).ok())
                .map(|style| style.ui),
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
        // The match menu stands in the same place and hides the sign.
        let paused = lab.battle_paused
            && !net.is_on()
            && !failed
            && !setup.menu_open
            && model.verdict_tick.is_none();
        draw_messages(ctx, &feed, (paused, preview.refusal()), &art, &mut geometry);
        if setup.menu_open {
            drop_battle_clicks(&mut intent, minimap_intent.as_deref_mut());
        }
    }
}

/// What the keyboard and the armed mode make of a press on the minimap.
fn press_modifiers(
    keyboard: &ButtonInput<KeyCode>,
    alerts: Option<&AlertLog>,
    mode: CommandMode,
) -> minimap_panel::PressModifiers {
    minimap_panel::PressModifiers {
        mode_armed: mode != CommandMode::Normal,
        shift: any_pressed(keyboard, &SHIFT_MODIFIERS),
        ping: any_pressed(keyboard, &ALT_MODIFIERS) || alerts.is_some_and(AlertLog::ping_armed),
    }
}

/// Draws what floats over the world: the feed, the sign of a paused match and the note at the pointer
/// on a refused site.
fn draw_messages(
    ctx: &egui::Context,
    feed: &BattleFeed,
    (paused, refusal): (bool, Option<&str>),
    art: &HudArt<'_>,
    geometry: &mut HudGeometry,
) {
    draw_feed(ctx, feed, art, geometry);
    if paused {
        draw_paused(ctx, art, geometry);
    }
    if let Some(reason) = refusal {
        draw_site_note(ctx, reason, art, geometry);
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

/// The upper edge of the command panel, which stands at the window's foot, in egui points.
pub(super) fn panel_top(ui: &egui::Ui) -> f32 {
    ui.ctx().screen_rect().bottom() - COMMAND_PANEL_HEIGHT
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
    art: &HudArt<'_>,
    message: &str,
    (resettable, in_match): (bool, bool),
    geometry: &mut HudGeometry,
) -> Option<Recovery> {
    let forms = Forms::over_a_match(*art);
    let mut recovery = None;
    let panel = egui::TopBottomPanel::top("battle_failure")
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            forms.sheet(ui, look::REFUSAL, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("battle_failure_text")
                    .max_height(FAILURE_MAX_HEIGHT)
                    .show(ui, |ui| {
                        ui.label(forms.words(message, forms::LINE_SIZE, look::REFUSAL));
                    });
                ui.horizontal(|ui| {
                    if resettable {
                        let size = FAILURE_BUTTON;
                        let words = "Reset failed battle";
                        let button = forms.button(ui, words, size, Weight::Main, true);
                        geometry.reset = visible(&button, ui.clip_rect());
                        if button.clicked() {
                            recovery = Some(Recovery::Reset);
                        }
                    }
                    if in_match {
                        let size = FAILURE_BUTTON;
                        let setup = forms.button(ui, "Match setup", size, Weight::Plain, true);
                        geometry.failure_setup = visible(&setup, ui.clip_rect());
                        if setup.clicked() {
                            recovery = Some(Recovery::Setup);
                        }
                    }
                });
            });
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

/// Draws the bank, the clock, the pause and speed controls and the menu button, and in a network
/// match the players' names. Returns whether
/// the menu button was clicked; the result window replaces the menu once the match is over.
fn draw_resource_bar(
    ctx: &egui::Context,
    model: &HudModel,
    (art, palette): (&HudArt<'_>, Option<&PlayerPalette>),
    clock: &mut ClockControls<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) -> bool {
    let mut menu_clicked = false;
    let panel = egui::TopBottomPanel::top("battle_resources")
        .exact_height(RESOURCE_BAR_HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let whole = ui.max_rect();
            look::plate(ui.painter(), whole, art);
            look::rim(ui.painter(), whole, false);
            // The rim takes the bar's lowest points.
            let middle = whole.center().y - 2.0;
            let mut left = draw_bank(ui, egui::pos2(whole.left() + 10.0, middle), model, art);
            if let Some(line) = model.idle_workers.line() {
                let font = art.fonts.strong(BUTTON_TEXT_SIZE);
                let words = ui
                    .painter()
                    .layout_no_wrap(line.to_owned(), font, NOTICE_COLOR);
                let size = egui::vec2(words.size().x + 16.0, BAR_BUTTON_HEIGHT);
                let place = egui::pos2(left + 16.0, middle);
                let rect = egui::Align2::LEFT_CENTER.anchor_size(place, size);
                let idle = look::button(ui, rect, line, true, art);
                geometry.idle_workers = visible(&idle, ui.clip_rect());
                intent.idle_worker = idle.clicked();
                left = rect.right();
            }
            let mut right = BarButtons {
                right: whole.right() - 8.0,
                middle,
                art,
            };
            let menu = right.button(ui, MENU_BUTTON_WIDTH, "Menu", model.orders_open);
            geometry.menu = visible(&menu, ui.clip_rect());
            menu_clicked = menu.clicked();
            right.right -= 12.0;
            if clock.net.is_on() {
                draw_network_pause(ui, &mut right, clock, model.orders_open, geometry);
                if let Some(players) = clock.net.players() {
                    let names = [&players.own, &players.peer]
                        .map(|named| (named.shown(), look::owner_color(palette, named.player)));
                    let ends = [left, right.right].map(|x| egui::pos2(x, middle));
                    geometry.names = draw_names(ui.painter(), ends, names, art);
                }
            } else {
                draw_speed_controls(ui, &mut right, clock.lab, clock.enabled, geometry);
            }
        });
    geometry.top = Some(panel.response.rect);
    menu_clicked
}

/// Draws the parts of the cached bank line, each in its own colour, and the clock, from `at`, the
/// middle of the bar's left end. The supply turns red once none is free, which is why nothing more
/// can be trained. Returns where the clock ends.
fn draw_bank(ui: &egui::Ui, at: egui::Pos2, model: &HudModel, art: &HudArt<'_>) -> f32 {
    let status = &model.view.status;
    let supply = if status.supply_used >= status.supply_max {
        look::REFUSAL
    } else {
        look::BRIGHT
    };
    let painter = ui.painter();
    let mut left = at;
    let parts = model.resource_line.split(RESOURCE_SEPARATOR);
    for (part, color) in parts.zip([look::MINERAL, look::GAS, supply]) {
        let (name, number) = part.split_once(' ').unwrap_or((part, ""));
        let label = art.fonts.text(BUTTON_TEXT_SIZE);
        let muted = color.lerp_to_gamma(look::MUTED, 0.6);
        let drawn = look::line(painter, (left, LEFT), name, label, muted);
        left.x = drawn.right() + 5.0;
        let font = art.fonts.strong(RESOURCE_TEXT_SIZE);
        left.x = look::line(painter, (left, LEFT), number, font, color).right() + 20.0;
    }
    let font = art.fonts.strong(RESOURCE_TEXT_SIZE);
    let clock = model.clock_line.as_str();
    look::line(painter, (left, LEFT), clock, font, look::MUTED).right()
}

/// Draws the names of the two players of a network match, each in its colour, at the right end of
/// the free part of the bar between the points `left` and `right`: in letters as large as fit, and
/// cut off with a mark if the smallest do not. Returns where they are.
fn draw_names(
    painter: &egui::Painter,
    [left, right]: [egui::Pos2; 2],
    names: [(&str, egui::Color32); 2],
    art: &HudArt<'_>,
) -> Option<egui::Rect> {
    let between = painter.layout_no_wrap(
        NAMES_BETWEEN.to_owned(),
        art.fonts.text(BUTTON_TEXT_SIZE),
        look::MUTED,
    );
    let room = right.x - left.x - between.size().x - 4.0 * NAMES_GAP;
    if room <= 0.0 {
        return None;
    }
    let lay = |size: f32, most: f32| {
        names.map(|(name, color)| {
            let font = art.fonts.strong(size);
            let mut job = egui::text::LayoutJob::simple(name.to_owned(), font, color, most);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            painter.layout_job(job)
        })
    };
    let fitting = NAME_TEXT_SIZES
        .into_iter()
        .map(|size| lay(size, f32::INFINITY))
        .find(|[own, peer]| own.size().x + peer.size().x <= room);
    let [_, _, _, smallest] = NAME_TEXT_SIZES;
    let [own, peer] = fitting.unwrap_or_else(|| lay(smallest, room / 2.0));
    let mut at = right - egui::vec2(NAMES_GAP, 0.0);
    let mut place = egui::Rect::NOTHING;
    for galley in [peer, between, own] {
        let corner = at - egui::vec2(galley.size().x, galley.size().y / 2.0);
        place = place.union(look::lettered(painter, corner, galley, look::TEXT));
        at.x = corner.x - NAMES_GAP;
    }
    Some(place)
}

/// Anchor of words that start at a point of the bar's middle line.
const LEFT: egui::Align2 = egui::Align2::LEFT_CENTER;

/// Buttons laid out from the bar's right end inwards.
struct BarButtons<'a> {
    right: f32,
    middle: f32,
    art: &'a HudArt<'a>,
}

impl BarButtons<'_> {
    /// The rectangle of the next part, `width` points wide.
    fn next(&mut self, width: f32) -> egui::Rect {
        let place = egui::pos2(self.right, self.middle);
        self.right -= width + 4.0;
        egui::Align2::RIGHT_CENTER.anchor_size(place, egui::vec2(width, BAR_BUTTON_HEIGHT))
    }

    fn button(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        words: &str,
        enabled: bool,
    ) -> egui::Response {
        let rect = self.next(width);
        look::button(ui, rect, words, enabled, self.art)
    }
}

/// Lays out, from the right end inwards: speed up, the speed, speed down, pause.
fn draw_speed_controls(
    ui: &mut egui::Ui,
    bar: &mut BarButtons<'_>,
    lab: &mut LabState,
    enabled: bool,
    geometry: &mut HudGeometry,
) {
    let faster = enabled && lab.simulation_speed < MAX_SIMULATION_SPEED;
    let up = bar.button(ui, STEP_BUTTON_WIDTH, "+", faster);
    geometry.speed_up = visible(&up, ui.clip_rect());
    if up.clicked() {
        lab.simulation_speed += 1;
    }
    let caption = lab
        .simulation_speed
        .checked_sub(MIN_SIMULATION_SPEED)
        .and_then(|index| SPEED_LABELS.get(index as usize));
    let place = (
        bar.next(STEP_BUTTON_WIDTH).center(),
        egui::Align2::CENTER_CENTER,
    );
    if let Some(caption) = caption {
        let font = bar.art.fonts.strong(BUTTON_TEXT_SIZE);
        look::line(ui.painter(), place, caption, font, look::TEXT);
    }
    let slower = enabled && lab.simulation_speed > MIN_SIMULATION_SPEED;
    let down = bar.button(ui, STEP_BUTTON_WIDTH, "–", slower);
    geometry.speed_down = visible(&down, ui.clip_rect());
    if down.clicked() {
        lab.simulation_speed -= 1;
    }
    let words = if lab.battle_paused { "Resume" } else { "Pause" };
    let pause = bar.button(ui, PAUSE_BUTTON_WIDTH, words, enabled);
    geometry.pause = visible(&pause, ui.clip_rect());
    if pause.clicked() {
        lab.battle_paused = !lab.battle_paused;
    }
}

/// Draws the pause button of a network match, which asks the session. A decided match, which is
/// not `undecided`, cannot be paused any more; a pause that still stands can be ended.
fn draw_network_pause(
    ui: &mut egui::Ui,
    bar: &mut BarButtons<'_>,
    clock: &mut ClockControls<'_>,
    undecided: bool,
    geometry: &mut HudGeometry,
) {
    let paused = clock.net.paused_by_us();
    let words = if paused { "Resume" } else { "Pause" };
    let enabled = clock.enabled && (paused || (undecided && clock.net.can_pause()));
    let pause = bar.button(ui, PAUSE_BUTTON_WIDTH, words, enabled);
    geometry.pause = visible(&pause, ui.clip_rect());
    if pause.clicked() {
        clock.net.set_paused(!paused);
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
pub(super) struct CommandSurfaces<'a> {
    pub(super) model: &'a HudModel,
    pub(super) card: &'a CommandCard,
    pub(super) queue: &'a QueuePanel,
    pub(super) mode: CommandMode,
    /// Whether a job's cancel still waits for its tick.
    pub(super) cancelling: bool,
    /// The minimap to show in the panel's left part, if the layout draws one.
    minimap: Option<&'a MinimapFrame>,
    /// Letters and pictures.
    pub(super) art: HudArt<'a>,
    /// The colour of the owner of the unit the panel leads with.
    pub(super) owner_color: Option<egui::Color32>,
}

/// Where the parts of the command panel stand, in egui points.
#[derive(Debug, Clone, Copy)]
pub(super) struct PanelRooms {
    /// The portrait's square.
    portrait: egui::Rect,
    /// The well of the selection and the queue.
    selection: egui::Rect,
    /// The command card.
    pub(super) card: egui::Rect,
}

impl PanelRooms {
    /// Splits `area`, right of the minimap. The split depends on the window alone, so nothing moves
    /// when the selection changes.
    pub(super) fn of(area: egui::Rect) -> Self {
        let [least, most] = CARD_WIDTH;
        let card = (area.width() * CARD_SHARE)
            .min(most)
            .max(least.min(area.width() * CARD_MOST_SHARE));
        let card_left = area.right() - card;
        let room = (card_left - PANEL_GAP - area.left()).max(0.0);
        let side = area.height().min(room * PORTRAIT_SHARE);
        let portrait = egui::Rect::from_min_size(area.min, egui::vec2(side, area.height()));
        let selection = egui::Rect::from_min_max(
            egui::pos2(portrait.right() + PANEL_GAP, area.top()),
            egui::pos2(card_left - PANEL_GAP, area.bottom()),
        );
        Self {
            portrait,
            selection,
            card: egui::Rect::from_min_max(egui::pos2(card_left, area.top()), area.max),
        }
    }
}

/// Draws the command panel: the minimap in its left part, then the portrait, the selection with
/// the queue at its foot, and the card. Returns the minimap image's response, if it was drawn.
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
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let whole = ui.max_rect();
            look::plate(ui.painter(), whole, &surfaces.art);
            look::rim(ui.painter(), whole, true);
            let inside = whole.shrink(PANEL_GAP);
            let (left, rest) = minimap_panel::split_command_panel(
                inside,
                surfaces.minimap.map(MinimapFrame::side_points),
            );
            if let (Some(left), Some(frame)) = (left, surfaces.minimap) {
                minimap = minimap_panel::draw_in_panel(ui, frame, left);
                if let Some(image) = &minimap {
                    look::frame(ui.painter(), image.rect);
                }
            }
            let rooms = PanelRooms::of(rest);
            draw_portrait(ui, rooms.portrait, surfaces);
            geometry.portrait = Some(rooms.portrait);
            look::well(ui.painter(), rooms.selection);
            let padded = rooms.selection.shrink2(egui::vec2(WELL_PADDING, 5.0));
            let queue = padded.with_min_y(padded.bottom() - QUEUE_HEIGHT);
            geometry.selection_column = Some(padded);
            geometry.queue_column = Some(queue);
            intent.clicked_at = ui.input(|input| {
                let pointer = &input.pointer;
                let place = pointer.interact_pos().filter(|_| pointer.primary_clicked());
                place.filter(|place| rooms.selection.contains(*place))
            });
            draw_selection(ui, padded, surfaces, intent, geometry);
            draw_queue(ui, queue, surfaces, intent, geometry);
            geometry.card_column = Some(rooms.card);
            let mut card = ui.new_child(egui::UiBuilder::new().max_rect(rooms.card));
            draw_card(&mut card, surfaces, intent, geometry);
        });
    geometry.bottom = Some(panel.response.rect);
    minimap
}

const fn tone_color(tone: FeedTone) -> egui::Color32 {
    match tone {
        FeedTone::Refusal => look::REFUSAL,
        FeedTone::Notice => NOTICE_COLOR,
        FeedTone::Milestone => MILESTONE_COLOR,
    }
}

/// One line shown over the world.
pub(super) fn message(text: &str, color: egui::Color32, art: &HudArt<'_>) -> egui::Label {
    message_sized(text, color, MESSAGE_TEXT_SIZE, art)
}

/// [`message`] at `size` egui points.
fn message_sized(text: &str, color: egui::Color32, size: f32, art: &HudArt<'_>) -> egui::Label {
    let text = egui::RichText::new(text)
        .color(color)
        .font(art.fonts.strong(size));
    egui::Label::new(text).selectable(false)
}

/// The backdrop of the lines shown over the world.
pub(crate) fn message_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(MESSAGE_BACKDROP)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 4))
}

/// Says why the site under the pointer is refused, below the pointer, on an area that takes no
/// input. Over a panel the pointer has no site, and there is no note.
fn draw_site_note(ctx: &egui::Context, reason: &str, art: &HudArt<'_>, geometry: &mut HudGeometry) {
    let world = ctx.available_rect();
    let pointer = ctx.input(|input| input.pointer.latest_pos());
    let Some(pointer) = pointer.filter(|pointer| world.contains(*pointer)) else {
        return;
    };
    // The reasons are written to follow other words; here one stands alone.
    let mut reason = reason.to_owned();
    capitalize(&mut reason);
    let area = egui::Area::new(egui::Id::new("battle_site_note"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(pointer + egui::vec2(0.0, SITE_NOTE_DROP))
        .constrain_to(world)
        .interactable(false)
        .show(ctx, |ui| {
            // Never wrapped: an area offers its content the width it had on the frame before,
            // so a reason longer than the last one would be squeezed into it.
            message_frame().show(ui, |ui| {
                ui.add(message(&reason, look::REFUSAL, art).extend())
            });
        });
    geometry.site_note = Some(area.response.rect);
}

/// Draws the live feed lines at the bottom left of the world, on an area that takes no input:
/// the dropped building orders in their own framed block above the ordinary lines.
///
/// The area stands at the world's top left and the lines are placed inside it by the height they
/// have on this frame, measured unseen first. An area places itself by the size it had on the
/// frame before, so one pinned by its bottom edge reached over the panel whenever it grew.
fn draw_feed(ctx: &egui::Context, feed: &BattleFeed, art: &HudArt<'_>, geometry: &mut HudGeometry) {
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
            draw_feed_blocks(&mut measure, feed, art);
            let height = measure.min_rect().height();
            let corner = egui::pos2(
                world.left() + FEED_MARGIN,
                world.bottom() - FEED_MARGIN - height,
            );
            let placed = egui::UiBuilder::new()
                .id_salt("battle_feed_lines")
                .max_rect(egui::Rect::from_min_size(corner, world.size()));
            let mut lines = ui.new_child(placed);
            geometry.dropped = draw_feed_blocks(&mut lines, feed, art).or(geometry.dropped);
            geometry.feed = Some(lines.min_rect());
        });
}

/// The feed's two blocks from the top of `ui` down; returns the rectangle of the dropped
/// orders' block, if there is one.
fn draw_feed_blocks(ui: &mut egui::Ui, feed: &BattleFeed, art: &HudArt<'_>) -> Option<egui::Rect> {
    ui.set_max_width(FEED_WIDTH);
    let dropped = feed.dropped().next().is_some().then(|| {
        let framed = message_frame()
            .stroke(egui::Stroke::new(DROPPED_FRAME_WIDTH, NOTICE_COLOR))
            .show(ui, |ui| {
                for line in feed.dropped() {
                    ui.add(message_sized(
                        &line.text,
                        NOTICE_COLOR,
                        DROPPED_TEXT_SIZE,
                        art,
                    ));
                }
            });
        framed.response.rect
    });
    if feed.lines().next().is_some() {
        message_frame().show(ui, |ui| {
            for line in feed.lines() {
                ui.add(message(line.text.as_str(), tone_color(line.tone), art));
            }
        });
    }
    dropped
}

/// Says in the world that the match is paused, on an area that takes no input.
fn draw_paused(ctx: &egui::Context, art: &HudArt<'_>, geometry: &mut HudGeometry) {
    let world = ctx.available_rect();
    let at = world.center_top() + egui::vec2(0.0, world.height() * PAUSED_HEIGHT_SHARE);
    let area = egui::Area::new(egui::Id::new("battle_paused"))
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(at)
        .interactable(false)
        .show(ctx, |ui| {
            let forms = Forms::over_a_match(*art);
            forms.sheet(ui, look::RIM, |ui| {
                ui.add(message_sized("Paused", look::BRIGHT, PAUSED_TEXT_SIZE, art));
            });
        });
    geometry.paused = Some(area.response.rect);
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// Egui's own letters and no pictures.
    fn art() -> HudArt<'static> {
        HudArt {
            fonts: Box::leak(Box::default()),
            pictures: None,
        }
    }

    /// The rectangle `draw_site_note` gives `reason` on the next frame of `context`, with the
    /// pointer at `pointer`.
    fn note_at(context: &egui::Context, reason: &str, pointer: egui::Pos2) -> Option<egui::Rect> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events: vec![egui::Event::PointerMoved(pointer)],
            ..egui::RawInput::default()
        };
        let mut geometry = HudGeometry::default();
        let _ = context.run(input, |context| {
            draw_site_note(context, reason, &art(), &mut geometry);
        });
        geometry.site_note
    }

    /// The note with the pointer in the middle of the window.
    fn note(context: &egui::Context, reason: &str) -> egui::Rect {
        let middle = egui::pos2(640.0, 360.0);
        note_at(context, reason, middle).expect("invariant: the note was drawn")
    }

    /// The note stands under the pointer and stays in the window at its edges.
    #[test]
    fn a_refusal_is_said_at_the_pointer() {
        let reason = "a structure is in the way";
        for pointer in [
            (300.0, 200.0),
            (900.0, 500.0),
            (8.0, 100.0),
            (1275.0, 715.0),
        ] {
            let context = egui::Context::default();
            let pointer = egui::pos2(pointer.0, pointer.1);
            note_at(&context, reason, pointer);
            let shown = note_at(&context, reason, pointer).expect("the note");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
            assert!(screen.contains_rect(shown), "{shown:?}");
            if pointer.x > 200.0 && pointer.x < 1000.0 {
                assert!((shown.center().x - pointer.x).abs() < 1.0, "{shown:?}");
                assert!(
                    (shown.top() - pointer.y - SITE_NOTE_DROP).abs() < 1.0,
                    "{shown:?}"
                );
            }
        }
    }

    /// Between the longest bank with idle workers and the buttons of a 1280 points wide window.
    #[test]
    fn the_longest_names_fit_between_the_bank_and_the_buttons() {
        let context = egui::Context::default();
        let ends = [560.0, 1140.0].map(|x| egui::pos2(x, 12.0));
        let wide = "W".repeat(24);
        for (own, peer) in [("Ada", "Ben"), (&wide, "Ben"), (&wide, &wide)] {
            let mut place = None;
            let _ = context.run(egui::RawInput::default(), |context| {
                let painter = context.debug_painter();
                let names = [own, peer].map(|name| (name, look::TEXT));
                place = draw_names(&painter, ends, names, &art());
            });
            let place = place.expect("invariant: there is room");
            assert!(place.left() >= ends[0].x && place.right() <= ends[1].x);
            assert!(place.height() < RESOURCE_BAR_HEIGHT, "{own} {peer}");
        }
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
            draw_feed(context, feed, &art(), &mut geometry);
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
            "Order rejected: not enough minerals (need 100, have 85) and more",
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
}
