//! Draws the setup screen and the menu of a running match.
//!
//! # Responsibility
//! [`skirmish_setup_screen`] covers the window with the faction, strength, map and start controls
//! while the screen is open, or those of a network match ([`network`](super::network)).
//! [`match_menu_system`] draws the small window the resource bar's `Menu` button
//! opens: which match this is, its seed, the way back to the setup screen, and the surrender. It
//! asks once more about a surrender and about leaving a network match, and says what becomes of it. Both draw and record what was pressed on [`SkirmishSetup`]; the systems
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
//! - The sheet has one size and stands in the middle of the window, so no choice moves a control. It
//!   gives way upwards only to a message that has no room below it.
//! - Content that is not offered is listed with its reason, so an empty list explains itself.
//! - [`SetupGeometry`] holds only rectangles drawn on the current frame.

use std::time::Duration;

use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use super::content::{LevelChoice, SkirmishContent};
use super::faces::FactionFaces;
use super::map_pictures::MapPictures;
use super::network::draw::{
    draw_guest_fields, draw_host_fields, draw_panes, draw_sign, NetGeometry,
};
use super::network::parting::Parting;
use super::network::view::{find_map, Leaving, NetButton, NetView, Sign};
use super::network::{NetScreens, Pane};
use super::{MenuQuestion, Notice, SetupPhase, SkirmishSetup, Tone};
use crate::battle_hud::forms::{self, Forms, ScreenDress};
use crate::battle_hud::look::{self, Weight};
use crate::battle_hud::model::HudModel;
use crate::battle_hud::panels::visible;
use crate::battle_hud::result::{ResultArming, ResultScreen};
use crate::battle_hud::HudGeometry;
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::commands::SubmissionError;
use crate::battle_pipeline::session::BattleSession;
use crate::bubble_look::BubbleLook;
use crate::input_bindings::{CANCEL_KEY, PLAYER_CONTROLS};
use crate::log_file::LogFile;
use crate::sound::volume::SoundVolume;
use crate::unit_haze::UnitHaze;
use crate::user_folders;
use crate::LabState;

/// Width of the screen's sheet, in points: like every length here, of a 1280 × 720 window.
const SHEET_WIDTH: f32 = 1130.0;

/// Height of the sheet, in points. The wells take what the rows above and below them leave, so the
/// buttons stay where they are whatever is shown.
const SHEET_HEIGHT: f32 = 560.0;

/// Room between the sheet and the messages below it, and between either and the window's edge, in
/// points.
const MESSAGE_GAP: f32 = 10.0;
const WINDOW_GAP: f32 = 6.0;

/// Height of a card of the player's own faction with two rows of them, in points.
const OWN_CARD_HEIGHT: f32 = 163.0;

/// Height of a card of the opponent's, which leaves room for the strengths, in points.
const OPPONENT_CARD_HEIGHT: f32 = 102.0;

/// Cards side by side, and rows of them before their list scrolls.
const CARD_COLUMNS: usize = 2;
const CARD_ROWS: f32 = 2.0;

/// Text size of the list of controls and the room between its rows, in points: in the match menu,
/// and on the setup screen, which has more height for it.
const MENU_CONTROLS: [f32; 2] = [14.0, 3.0];
const SETUP_CONTROLS: [f32; 2] = [16.0, 11.0];

/// Room between the choice of the bubbles' look and that of the haze in the match menu, in points.
const CHOICES_GAP: f32 = 24.0;

/// Height of one of several options, in points.
const OPTION_HEIGHT: f32 = 30.0;

/// Tallest the list of maps grows before it scrolls, in points: the picture of the chosen one has the
/// room below it.
const MAPS_HEIGHT: f32 = 120.0;

/// Largest share of its well's width the picture of the chosen map takes; its description has the
/// rest.
const PICTURE_SHARE: f32 = 0.64;

/// Side of the picture of an offered map, in points.
const OFFER_PICTURE: f32 = 300.0;

/// Tallest the list of content problems grows before it scrolls, in points.
const PROBLEMS_HEIGHT: f32 = 44.0;

/// Size of the button that starts, hosts or joins, in points.
const START_SIZE: egui::Vec2 = egui::Vec2::new(240.0, 46.0);

/// Room between the wells and the buttons below them, in points.
const FOOT_GAP: f32 = 8.0;

/// Size of the other buttons below the wells, in points.
const FOOT_SIZE: egui::Vec2 = egui::Vec2::new(110.0, 46.0);

/// Size of the button that plays with the player of the last match again, in points.
const AGAIN_SIZE: egui::Vec2 = egui::Vec2::new(150.0, 46.0);

/// Width of the match menu, in points: two columns of controls, in a window 1024 wide.
const MENU_WIDTH: f32 = 940.0;

/// What the sheet's edge adds to the menu's width, in egui points.
const MENU_EDGES: f32 = 42.0;

/// Least room between the match menu and the panels above and below it, in egui points: the rim of its
/// sheet is drawn there.
const MENU_GAP: f32 = 5.0;

/// Size of the match menu's buttons, in points.
const MENU_BUTTON: egui::Vec2 = egui::Vec2::new(260.0, 32.0);

/// Visible rectangles of the setup screen's controls, in egui points, recorded each frame.
///
/// Tests aim real pointer events with these. All are empty while the screen is closed.
#[derive(Resource, Debug, Default)]
pub struct SetupGeometry {
    /// The sheet everything but the messages is on.
    pub sheet: Option<egui::Rect>,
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
    /// Where the picture of the chosen or offered map is.
    pub map_picture: Option<egui::Rect>,
    /// The list of content problems, if there are any.
    pub problems: Option<egui::Rect>,
    /// The strip with why the last start failed, or how a match ended.
    pub notice: Option<egui::Rect>,
    /// The button that starts the match, or hosts or joins one.
    pub start: Option<egui::Rect>,
    /// The button that leaves the game.
    pub exit: Option<egui::Rect>,
    /// The button that shows the mouse and key controls, or what they cover again.
    pub controls: Option<egui::Rect>,
    /// The list of those controls, while it is shown.
    pub control_list: Option<egui::Rect>,
    /// The button that plays with the player of the last match again, while that one waits.
    pub again: Option<egui::Rect>,
    /// The button that shows the offered match again that was put aside.
    pub offer: Option<egui::Rect>,
}

/// Whether the list of controls stands in place of what is chosen, or of the sign, `over`.
#[derive(Debug, Default)]
pub(super) struct ControlsShown {
    shown: bool,
    /// Title of the sign it covers; empty over the choices.
    over: String,
}

impl ControlsShown {
    /// Takes in the title of the sign on screen. Another one is news, so it is not left covered.
    fn follow(&mut self, title: &str) {
        if self.over != title {
            title.clone_into(&mut self.over);
            self.shown = false;
        }
    }
}

/// Hides the window behind the setup screen's backdrop in the frame that ends a match for it. What
/// was drawn of the match by then would otherwise be seen without the world, which is gone before
/// the frame is rendered. Runs after everything that draws.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn cover_the_ending_match(
    mut contexts: EguiContexts<'_, '_>,
    setup: Res<'_, SkirmishSetup>,
    dress: ScreenDress<'_>,
) {
    if setup.phase != SetupPhase::Opening {
        return;
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let window = ctx.screen_rect();
    let above_all = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("match_end_cover"));
    dress
        .forms_filling(window.size())
        .backdrop(&ctx.layer_painter(above_all), window);
}

/// Draws the setup screen while it is open.
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(super) fn skirmish_setup_screen(
    mut contexts: EguiContexts<'_, '_>,
    mut setup: ResMut<'_, SkirmishSetup>,
    mut geometry: ResMut<'_, SetupGeometry>,
    mut net: ResMut<'_, NetScreens>,
    mut net_geometry: ResMut<'_, NetGeometry>,
    mut exit: EventWriter<'_, AppExit>,
    (dress, faces, mut pictures, log): (
        ScreenDress<'_>,
        Res<'_, FactionFaces>,
        ResMut<'_, MapPictures>,
        Option<Res<'_, LogFile>>,
    ),
    (mouse, time): (Res<'_, ButtonInput<MouseButton>>, Res<'_, Time<Real>>),
    mut controls: Local<'_, ControlsShown>,
    // A press that was meant for the guest before, for a choice or for the button of the screen
    // before, which may have stood in the same place, does nothing.
    mut arming: Local<'_, SignArming>,
) {
    *net_geometry = NetGeometry::default();
    // The cover of a match that ends comes before it ([`cover_the_ending_match`]), and the loading
    // screen replaces it until the match is there.
    if setup.phase != SetupPhase::Open {
        if geometry.start.is_some() {
            *geometry = SetupGeometry::default();
        }
        *controls = ControlsShown::default();
        *arming = SignArming::default();
        return;
    }
    *geometry = SetupGeometry::default();
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let forms = dress.forms_filling(ctx.screen_rect().size());
    let mouse_down =
        mouse.get_pressed().next().is_some() || mouse.get_just_pressed().next().is_some();
    let mut screen = Screen {
        forms,
        faces: &faces,
        pictures: &mut pictures,
        setup: &mut setup,
        net: &mut net,
        geometry: &mut geometry,
        net_geometry: &mut net_geometry,
        controls: &mut controls,
        arming: &mut arming,
        frame: (time.delta(), mouse_down),
        log: log.as_deref(),
    };
    let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
    let leave = panel.show(ctx, |ui| {
        let window = ui.max_rect();
        forms.backdrop(ui.painter(), window);
        // A window too small for the content scrolls it.
        let scrolled = egui::ScrollArea::both()
            .id_salt("skirmish_setup")
            .auto_shrink(false)
            .show(ui, |ui| {
                let width = forms.points(SHEET_WIDTH);
                // Centred in less than its own width, the sheet would begin left of where one can
                // scroll to.
                let least = width + 2.0 * forms.points(WINDOW_GAP);
                ui.set_width(ui.available_width().max(least));
                ui.vertical_centered(|ui| {
                    ui.set_max_width(width);
                    let free = window.height() - forms.points(SHEET_HEIGHT);
                    let below = screen.measure_messages(ui) + forms.points(WINDOW_GAP);
                    let top = (free / 2.0).min(free - below);
                    ui.add_space(top.max(forms.points(WINDOW_GAP)).round());
                    let sheet = forms.sheet(ui, look::RIM, |ui| screen.draw(ui));
                    screen.geometry.sheet = Some(sheet.response.rect);
                    forms.dress(ui);
                    screen.draw_messages(ui);
                    sheet.inner
                })
                .inner
            });
        scrolled.inner
    });
    if leave.inner {
        exit.send(AppExit::Success);
    }
}

/// When the buttons of the sign on screen take a press. Another question or other buttons are another
/// sign.
type SignArming = ResultArming<(Option<u64>, &'static [NetButton])>;

/// What the parts of the setup screen draw from and write to.
struct Screen<'a> {
    forms: Forms<'a>,
    faces: &'a FactionFaces,
    pictures: &'a mut MapPictures,
    setup: &'a mut SkirmishSetup,
    net: &'a mut NetScreens,
    geometry: &'a mut SetupGeometry,
    net_geometry: &'a mut NetGeometry,
    controls: &'a mut ControlsShown,
    /// Whether the buttons of a sign take a press yet.
    arming: &'a mut SignArming,
    /// Real time since the last frame, and whether a mouse button is or was down on this one.
    frame: (Duration, bool),
    /// The file a player can send when something went wrong.
    log: Option<&'a LogFile>,
}

impl Screen<'_> {
    /// Draws the sheet, and returns whether the player leaves the game.
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        let forms = self.forms;
        let bottom = ui.cursor().top() + forms.sheet_room(SHEET_HEIGHT);
        ui.label(forms.strong("Space Scuffle — Skirmish", forms::TITLE_SIZE, look::BRIGHT));
        ui.add_space(forms.points(4.0));
        let sign = self.net.lobby_sign(&self.setup.content);
        self.controls
            .follow(sign.as_ref().map_or("", |sign| &sign.title));
        if sign.is_none() {
            *self.arming = SignArming::default();
            let pane = self.net.pane;
            draw_panes(ui, &forms, &mut self.net.pane, self.net_geometry);
            if self.net.pane != pane {
                // What was wrong with one kind of match says nothing about another.
                self.setup.notice = None;
                self.controls.shown = false;
            }
        }
        let (delta, mouse_down) = self.frame;
        let question = self.net.question();
        let ready = sign.as_ref().is_some_and(|sign| {
            let key = (question, sign.buttons);
            self.arming.advance(key, delta, mouse_down)
        });
        let (mut exits, mut entered) = (false, false);
        let foot =
            forms.points(START_SIZE.y) + forms.points(FOOT_GAP) + ui.spacing().item_spacing.y;
        let height = bottom - foot - ui.cursor().top();
        let room = egui::vec2(ui.available_width(), height);
        let log = self.log;
        if self.controls.shown {
            self.geometry.control_list = Some(forms.well(ui, room, "Controls", |ui| {
                ui.add_space(forms.points(6.0));
                draw_controls_in_columns(ui, &forms, SETUP_CONTROLS);
                if let Some(log) = log {
                    ui.add_space(forms.points(10.0));
                    let line = format!("Log of this game: {}", user_folders::shown(log.path()));
                    ui.label(forms.words(&line, forms::LINE_SIZE, look::TEXT));
                }
                ui.min_rect()
            }));
        } else if let Some(sign) = &sign {
            exits = self.draw_sign(ui, room, sign, ready);
        } else {
            let choices = self.setup.choices.clone();
            entered = self.draw_choices(ui, room);
            if self.setup.choices != choices {
                // The player has read it and goes on.
                self.setup.notice = None;
            }
        }
        ui.add_space(forms.points(FOOT_GAP));
        exits | self.draw_buttons(ui, entered)
    }

    /// Draws the map of the match a guest asks for at the left of `ui`, and returns the room beside
    /// it. Without one, or if the map would have no picture, that is all of `ui`.
    fn draw_offered_map(&mut self, ui: &mut egui::Ui) -> egui::Rect {
        let forms = self.forms;
        let room = ui.available_rect_before_wrap();
        let NetView::Asking {
            setup,
            map_differs: false,
        } = self.net.view()
        else {
            return room;
        };
        // The pictures are drawn with the textures prepared for the map picked here.
        let theme = self.setup.chosen_theme();
        let map = find_map(setup, &self.setup.content);
        let Some(map) = map.filter(|map| theme == Some(map.theme.as_str())) else {
            return room;
        };
        let side = forms.points(OFFER_PICTURE).min(room.height());
        let corner = egui::pos2(room.left(), room.center().y - side / 2.0);
        let place = egui::Rect::from_min_size(corner, egui::Vec2::splat(side));
        let face = self.pictures.ask(map, forms::pixels(ui, side));
        self.geometry.map_picture = Some(forms.plan(ui, place, face));
        room.with_min_x(place.right() + forms.points(12.0))
    }

    /// Draws the sign of a session that is being arranged, in the middle of a well of `size`, whose
    /// buttons take a press if `ready`. Returns whether the player leaves the game.
    fn draw_sign(&mut self, ui: &mut egui::Ui, size: egui::Vec2, sign: &Sign, ready: bool) -> bool {
        let (forms, faces) = (self.forms, self.faces);
        let pressed = forms.well(ui, size, "", |ui| {
            // Measured unseen first, so that it stands where it stays on the frame it appears.
            let room = self.draw_offered_map(ui);
            let unseen = egui::UiBuilder::new().id_salt("measure").max_rect(room);
            let mut measure = ui.new_child(unseen.invisible());
            let lines = (sign, forms::HEAD_SIZE);
            let mut nowhere = NetGeometry::default();
            let typed = &mut self.net.host_address;
            draw_sign(
                &mut measure,
                &forms,
                lines,
                &mut typed.clone(),
                faces,
                false,
                &mut nowhere,
            );
            let top = (room.height() - measure.min_rect().height()) / 2.0;
            let place = room.with_min_y(room.top() + top.max(0.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place));
            let geometry = &mut *self.net_geometry;
            draw_sign(&mut ui, &forms, lines, typed, faces, ready, geometry)
        });
        match pressed {
            Some(NetButton::Accept) => self.net.answer(true),
            Some(NetButton::Decline) => self.net.answer(false),
            Some(NetButton::Copy | NetButton::Copied) => {
                if let Some(address) = self.net.copy_address() {
                    ui.ctx().copy_text(address);
                }
            }
            Some(NetButton::GoBack) => {
                let asked = self.net.go_back(&self.setup.content);
                self.setup.notice = asked.err().map(|error| Notice::fault(error.to_string()));
            }
            Some(NetButton::GiveUp) => self.net.ask_about(Parting::GiveUp),
            Some(NetButton::Leave) => self.net.ask_about(Parting::Leave),
            Some(NetButton::Keep) => self.net.keep_match(),
            Some(NetButton::YesGiveUp) => {
                self.setup.notice = None;
                self.net.give_up();
            }
            Some(NetButton::Setup) => {
                self.setup.notice = None;
                self.net.put_offer_aside();
            }
            Some(NetButton::YesExit) => return true,
            Some(NetButton::Cancel) if self.net.is_coming_back() => self.net.stop_looking(),
            Some(_) => self.net.leave(),
            None => {}
        }
        false
    }

    /// Draws `Exit` and `Controls`, and `Start`, `Host` or `Join`, at the two ends of one row, so
    /// neither is pressed for the other. While a session is being arranged, or a match offered to go
    /// back into, only the first two are there. Returns whether the player leaves the game, which is
    /// asked about first on the way back into a match. The last button counts as pressed if `entered`.
    fn draw_buttons(&mut self, ui: &mut egui::Ui, entered: bool) -> bool {
        let forms = self.forms;
        let row = egui::vec2(ui.available_width(), forms.points(START_SIZE.y));
        ui.allocate_ui_with_layout(
            row,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let leave = forms.button(ui, "Exit", FOOT_SIZE, Weight::Plain, true);
                self.geometry.exit = visible(&leave, ui.clip_rect());
                let list = forms.option(ui, "Controls", FOOT_SIZE, self.controls.shown);
                self.geometry.controls = visible(&list, ui.clip_rect());
                if list.clicked() {
                    self.controls.shown = !self.controls.shown;
                }
                if !self.net.is_on() && !self.net.offers_way_back() {
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(layout, |ui| {
                        self.draw_start(ui, entered);
                        self.draw_again(ui);
                    });
                }
                let asks = leave.clicked() && self.net.is_coming_back();
                if asks {
                    self.net.ask_about(Parting::Exit);
                }
                leave.clicked() && !asks
            },
        )
        .inner
    }

    /// Draws the button that starts, hosts or joins a match, and does it when that is pressed, or if
    /// `entered`.
    fn draw_start(&mut self, ui: &mut egui::Ui, entered: bool) {
        let (setup, net) = (&mut *self.setup, &mut *self.net);
        // `Host` and `Join` say what is missing when they are pressed.
        let (word, ready) = match net.pane {
            Pane::Computer => ("Start", setup.choices.match_up(&setup.content).is_some()),
            Pane::Host => ("Host", true),
            Pane::Join => ("Join", true),
        };
        let start = self.forms.button(ui, word, START_SIZE, Weight::Main, ready);
        self.geometry.start = visible(&start, ui.clip_rect());
        if !start.clicked() && !entered {
            return;
        }
        let asked = match net.pane {
            Pane::Computer => {
                setup.request_start();
                return;
            }
            Pane::Host => net.host(&setup.choices, &setup.content),
            Pane::Join => net.join(&setup.choices),
        };
        setup.notice = asked.err().map(|error| Notice::fault(error.to_string()));
    }

    /// Draws, if the player has put an offered match aside, whose it is and the button that shows it
    /// again. Otherwise, if the other player of the last match waits for this one, who that is and the
    /// button that plays with them again.
    fn draw_again(&mut self, ui: &mut egui::Ui) {
        if let Some(note) = self.net.aside_note() {
            let forms = self.forms;
            let show = forms.button(ui, "Show it", FOOT_SIZE, Weight::Plain, true);
            self.geometry.offer = visible(&show, ui.clip_rect());
            ui.label(forms.strong(note, forms::LINE_SIZE, look::BRIGHT));
            if show.clicked() {
                self.setup.notice = None;
                self.net.show_offer();
            }
            return;
        }
        let Some(note) = self.net.setup_note() else {
            return;
        };
        let forms = self.forms;
        let again = forms.button(ui, "Play again", AGAIN_SIZE, Weight::Main, true);
        self.geometry.again = visible(&again, ui.clip_rect());
        ui.label(forms.strong(note, forms::LINE_SIZE, look::BRIGHT));
        if again.clicked() {
            self.setup.notice = None;
            self.net.play_again();
        }
    }

    /// Draws three wells side by side in `room`: the player, whom they play and the map, which the
    /// host of a match picks for both. Returns whether the player pressed Enter in the address to join.
    fn draw_choices(&mut self, ui: &mut egui::Ui, room: egui::Vec2) -> bool {
        let (forms, faces) = (self.forms, self.faces);
        let (geometry, pictures) = (&mut *self.geometry, &mut *self.pictures);
        let SkirmishSetup {
            content, choices, ..
        } = &mut *self.setup;
        let (entry, pane) = (&mut self.net.entry, self.net.pane);
        let mut entered = false;
        ui.columns(3, |columns| {
            let [own, opponent, maps] = columns else {
                return;
            };
            let size = egui::vec2(own.available_width(), room.y);
            forms.well(own, size, "Your faction", |ui| {
                let cards = (&mut choices.own, &mut geometry.own);
                draw_factions(ui, &forms, content, faces, OWN_CARD_HEIGHT, cards);
            });
            match pane {
                Pane::Computer => forms.well(opponent, size, "Computer opponent", |ui| {
                    let cards = (&mut choices.opponent, &mut geometry.opponent);
                    draw_factions(ui, &forms, content, faces, OPPONENT_CARD_HEIGHT, cards);
                    ui.add_space(forms.points(4.0));
                    draw_levels(ui, &forms, content, &mut choices.level, geometry);
                }),
                Pane::Host => forms.well(opponent, size, "You host", |ui| {
                    draw_host_fields(ui, &forms, entry, self.net_geometry);
                }),
                Pane::Join => forms.well(opponent, size, "You join", |ui| {
                    entered = draw_guest_fields(ui, &forms, entry, self.net_geometry);
                }),
            }
            forms.well(maps, size, "Map", |ui| {
                if pane == Pane::Join {
                    ui.label(
                        "The host picks the map. You see it while they read who wants to play.",
                    );
                } else {
                    draw_maps(ui, &forms, content, &mut choices.map, (pictures, geometry));
                }
            });
        });
        entered
    }

    /// The height [`Self::draw_messages`] is about to take in `ui`.
    fn measure_messages(&mut self, ui: &mut egui::Ui) -> f32 {
        let room = ui.available_rect_before_wrap();
        let unseen = egui::UiBuilder::new().id_salt("measure").max_rect(room);
        let layout = egui::Layout::top_down(egui::Align::Center);
        let mut measure = ui.new_child(unseen.layout(layout).invisible());
        self.forms.dress(&mut measure);
        self.draw_messages(&mut measure);
        measure.min_rect().height()
    }

    /// Draws why the last start failed and what is wrong with the content that is not offered, if
    /// there is anything to say.
    fn draw_messages(&mut self, ui: &mut egui::Ui) {
        let forms = self.forms;
        if self.setup.notice.is_some() || !self.setup.content.problems.is_empty() {
            ui.add_space(forms.points(MESSAGE_GAP));
        }
        if let Some(notice) = &self.setup.notice {
            let line = match notice.tone() {
                Tone::Fault => forms.strip(ui, notice, look::REFUSAL),
                Tone::Result => forms.news(ui, notice),
            };
            self.geometry.notice = visible(&line, ui.clip_rect());
        }
        if self.setup.content.problems.is_empty() {
            return;
        }
        ui.label(forms.strong("Not offered:", forms::LINE_SIZE, look::TEXT));
        let height = forms.points(PROBLEMS_HEIGHT);
        let list = egui::ScrollArea::vertical()
            .id_salt("content_problems")
            .max_height(height)
            // egui gives a list that scrolls 64 points otherwise.
            .min_scrolled_height(height)
            .show(ui, |ui| {
                for problem in &self.setup.content.problems {
                    ui.label(forms.words(problem, forms::LINE_SIZE, look::REFUSAL));
                }
            });
        self.geometry.problems = Some(list.inner_rect);
    }
}

/// Lists what the mouse and the keys do, in two columns.
fn draw_controls_in_columns(ui: &mut egui::Ui, forms: &Forms<'_>, sizes: [f32; 2]) {
    let (first, second) = PLAYER_CONTROLS.split_at(PLAYER_CONTROLS.len().div_ceil(2));
    ui.horizontal_top(|ui| {
        draw_control_rows(ui, forms, sizes, ("player_controls", first));
        ui.add_space(forms.points(16.0));
        draw_control_rows(ui, forms, sizes, ("more_player_controls", second));
    });
}

/// The rows of `controls`, in a grid named `id`.
fn draw_control_rows(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    [size, gap]: [f32; 2],
    (id, controls): (&str, &[(&str, &str)]),
) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing(egui::vec2(forms.points(12.0), forms.points(gap)))
        .show(ui, |ui| {
            for &(control, effect) in controls {
                ui.label(forms.strong(control, size, look::ACCENT));
                ui.label(forms.words(effect, size, look::TEXT));
                ui.end_row();
            }
        });
}

/// Draws one button per strength of the computer, moves `chosen` to the one that is clicked and
/// describes the chosen one below them.
fn draw_levels(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    content: &SkirmishContent,
    chosen: &mut Option<String>,
    geometry: &mut SetupGeometry,
) {
    ui.label(forms.strong("Strength", forms::HEAD_SIZE, look::BRIGHT));
    ui.horizontal_wrapped(|ui| {
        if content.levels.is_empty() {
            ui.colored_label(look::REFUSAL, "None found");
        }
        for LevelChoice { slug, label, .. } in &content.levels {
            let size = egui::vec2(forms.button_width(ui, label), OPTION_HEIGHT);
            let button = forms.option(ui, label, size, chosen.as_ref() == Some(slug));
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

/// Draws one card of `height` points per faction, two in a row, and moves `chosen` to the one that is
/// clicked.
fn draw_factions(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    content: &SkirmishContent,
    faces: &FactionFaces,
    height: f32,
    (chosen, cards): (&mut Option<String>, &mut Vec<egui::Rect>),
) {
    let gap = ui.spacing().item_spacing.x;
    let size = egui::vec2((ui.available_width() - gap) / 2.0, forms.points(height));
    let shown = CARD_ROWS * (size.y + gap) - gap;
    draw_list(ui, ("factions", shown), content.factions.is_empty(), |ui| {
        for row in content.factions.chunks(CARD_COLUMNS) {
            ui.horizontal(|ui| {
                for faction in row {
                    let slug = &faction.loadout_slug;
                    let face = (faction.label.as_str(), faces.of(faction.hall));
                    let card = forms.card(ui, size, face, chosen.as_ref() == Some(slug));
                    cards.extend(visible(&card, ui.clip_rect()));
                    if card.clicked() {
                        *chosen = Some(slug.clone());
                    }
                }
            });
        }
    });
}

/// Draws one button per map, and below the list the chosen one's picture beside its size and
/// description.
fn draw_maps(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    content: &SkirmishContent,
    chosen: &mut Option<std::path::PathBuf>,
    (pictures, geometry): (&mut MapPictures, &mut SetupGeometry),
) {
    let height = forms.points(MAPS_HEIGHT);
    draw_list(ui, ("maps", height), content.maps.is_empty(), |ui| {
        for map in &content.maps {
            let size = egui::vec2(ui.available_width() / forms.scale(), OPTION_HEIGHT);
            let row = forms.option(ui, &map.title, size, chosen.as_ref() == Some(&map.path));
            geometry.maps.extend(visible(&row, ui.clip_rect()));
            if row.clicked() {
                *chosen = Some(map.path.clone());
            }
        }
    });
    let shown = content
        .maps
        .iter()
        .find(|map| Some(&map.path) == chosen.as_ref());
    let Some(map) = shown else {
        return;
    };
    ui.add_space(forms.points(4.0));
    let room = ui.available_rect_before_wrap();
    let side = room.height().min(room.width() * PICTURE_SHARE);
    let place = egui::Rect::from_min_size(room.min, egui::Vec2::splat(side));
    let face = pictures.ask(map, forms::pixels(ui, side));
    geometry.map_picture = Some(forms.plan(ui, place, face));
    let beside = room.with_min_x(place.right() + forms.points(10.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(beside));
    let size = format!("{} × {} cells", map.size.0, map.size.1);
    ui.label(forms.strong(size, forms::LINE_SIZE, look::BRIGHT));
    ui.label(&map.description);
}

/// A list named `id` that says so when it is empty, and scrolls once it is taller than `height` egui points.
fn draw_list(
    ui: &mut egui::Ui,
    (id, height): (&str, f32),
    empty: bool,
    rows: impl FnOnce(&mut egui::Ui),
) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .show(ui, |ui| {
            if empty {
                ui.colored_label(look::REFUSAL, "None found");
            }
            rows(ui);
        });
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

/// Draws the menu of a running match while it is open. A match against the computer stands meanwhile and a
/// network match goes on (`advance_battle_ticks`); either takes no key and no click on the world, the minimap or the command panel.
///
/// [`close_match_menu`] closes it on a key, and so does the end of the match, because the result
/// window offers the same way back.
///
/// A confirmed surrender is one command of the viewer in the queue every order goes through, and
/// takes effect on the next tick a command given now can reach. A paused match has none, so the
/// surrender also ends the pause. In a network match it ends only this player's pause; while the
/// other one's holds, the surrender waits for it and the sign over the match says so.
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
    mut net: ResMut<'_, NetScreens>,
    (mut bubbles, mut haze, mut volume, dress): (
        ResMut<'_, BubbleLook>,
        ResMut<'_, UnitHaze>,
        Option<ResMut<'_, SoundVolume>>,
        ScreenDress<'_>,
    ),
    (mouse, time): (Res<'_, ButtonInput<MouseButton>>, Res<'_, Time<Real>>),
    mut arming: Local<'_, ResultArming<()>>,
) {
    if !matches!(setup.asked, Some(MenuQuestion::Leave(_))) {
        *arming = ResultArming::default();
    }
    if !setup.menu_open {
        // The resource bar's button closes the menu without `SkirmishSetup::close_menu`.
        if setup.asked.is_some() {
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
    if setup.asked == Some(MenuQuestion::Surrender) && surrendering.is_none() {
        setup.asked = None;
    }
    let leaving = net.leaving();
    setup.follow_leaving(leaving);
    if !setup.menu_open {
        return;
    }
    let mut confirmed = false;
    let room = ctx.available_rect();
    let forms = dress.forms().shrunk_to(ctx.screen_rect().size());
    let window = egui::Window::new("match_menu")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .default_width(MENU_WIDTH)
        .constrain_to(room)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let sheet = forms.sheet(ui, look::RIM, |ui| {
                let bottom = menu_bottom(ui, &forms, room);
                ui.set_width(forms.points(MENU_WIDTH).min(room.width() - MENU_EDGES));
                ui.vertical_centered(|ui| {
                    ui.label(forms.strong("Match", forms::TITLE_SIZE, look::BRIGHT));
                    if !setup.match_line.is_empty() {
                        ui.label(&setup.match_line);
                    }
                    match setup.asked {
                        Some(MenuQuestion::Surrender) => {
                            confirmed =
                                draw_surrender_question(ui, &forms, &mut setup, &mut geometry);
                        }
                        Some(MenuQuestion::Leave(leaving)) => {
                            let mouse_down = mouse.get_pressed().next().is_some()
                                || mouse.get_just_pressed().next().is_some();
                            let ready = arming.advance((), time.delta(), mouse_down);
                            let asked = (leaving, ready);
                            draw_leave_question(ui, &forms, asked, &mut setup, &mut geometry);
                        }
                        None => {
                            let offers = MenuOffers {
                                surrender: surrendering.is_some(),
                                leaving,
                            };
                            draw_menu_buttons(ui, &forms, offers, &mut setup, &mut geometry);
                        }
                    }
                    // Drawn beside the question too, so that the window keeps its size and no button
                    // moves under the pointer.
                    ui.add_space(forms.points(6.0));
                    let looks = (&mut bubbles, &mut haze);
                    draw_below_buttons(ui, &forms, bottom, looks, volume.as_mut(), &mut geometry);
                });
            });
            sheet.response.rect.union(ui.min_rect())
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
            // The session alone pauses a network match, and ends no pause but our own.
            Ok(_) if net.is_on() => {
                if net.paused_by_us() {
                    net.set_paused(false);
                }
            }
            Ok(_) => lab.battle_paused = false,
            Err(error) => queue.reject(&error),
        }
    }
}

/// What the running match lets its menu offer.
#[derive(Debug, Clone, Copy)]
struct MenuOffers {
    /// Whether the player can surrender.
    surrender: bool,
    /// What becomes of a match that is asked about before it is left.
    leaving: Option<Leaving>,
}

/// How far down the content of the match menu, which begins at the cursor of `ui`, may reach for the sheet
/// to fit in `room`, in egui points.
fn menu_bottom(ui: &egui::Ui, forms: &Forms<'_>, room: egui::Rect) -> f32 {
    if forms.scale() < 1.0 {
        let height = (room.height() - 2.0 * MENU_GAP) / forms.scale();
        ui.cursor().top() + forms.sheet_room(height)
    } else {
        // At 1280 × 720 every word is in the room, and only the sheet's edges are not.
        f32::INFINITY
    }
}

/// Draws what the match menu has below its buttons, and scrolls it if it is taller than the room down to
/// `bottom`: the buttons above it are whole in any window.
fn draw_below_buttons(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    bottom: f32,
    looks: (&mut ResMut<'_, BubbleLook>, &mut ResMut<'_, UnitHaze>),
    volume: Option<&mut ResMut<'_, SoundVolume>>,
    geometry: &mut HudGeometry,
) {
    let room = (bottom - ui.cursor().top()).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt("match_menu_scroll")
        .max_height(room)
        // Otherwise egui takes no more than the menu had on the last frame, but 64 points at least.
        .min_scrolled_height(room)
        .show(ui, |ui| {
            draw_view_choices(ui, forms, looks, geometry);
            if let Some(volume) = volume {
                draw_volumes(ui, forms, volume, geometry);
            }
            ui.add_space(forms.points(6.0));
            ui.label(forms.strong("Controls", forms::HEAD_SIZE, look::BRIGHT));
            draw_controls_in_columns(ui, forms, MENU_CONTROLS);
        });
}

/// One button of the match menu.
fn menu_button(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    words: &str,
    weight: Weight,
) -> (egui::Response, Option<egui::Rect>) {
    let button = forms.button(ui, words, MENU_BUTTON, weight, true);
    let place = visible(&button, ui.clip_rect());
    (button, place)
}

/// Draws what the match menu offers.
fn draw_menu_buttons(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    offers: MenuOffers,
    setup: &mut SkirmishSetup,
    geometry: &mut HudGeometry,
) {
    let (leave, place) = menu_button(ui, forms, "Leave for match setup", Weight::Plain);
    geometry.menu_setup = place;
    if leave.clicked() {
        match offers.leaving {
            Some(leaving) => setup.ask_to_leave(leaving),
            None => setup.request_open(),
        }
    }
    if offers.surrender {
        let (surrender, place) = menu_button(ui, forms, "Surrender", Weight::Plain);
        geometry.menu_surrender = place;
        if surrender.clicked() {
            setup.asked = Some(MenuQuestion::Surrender);
        }
    }
    let (back, place) = menu_button(ui, forms, "Keep playing", Weight::Main);
    geometry.menu_close = place;
    if back.clicked() {
        setup.close_menu();
    }
}

/// Draws how the match can look, the bubbles beside the haze behind moving units, and takes what is
/// clicked. All options are equally wide.
#[expect(
    clippy::cast_precision_loss,
    reason = "the match menu offers a handful of options"
)]
fn draw_view_choices(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (bubbles, haze): (&mut ResMut<'_, BubbleLook>, &mut ResMut<'_, UnitHaze>),
    geometry: &mut HudGeometry,
) {
    let gap = ui.spacing().item_spacing.x;
    let (looks, hazes) = (BubbleLook::ALL, UnitHaze::ALL);
    let count = (looks.len() + hazes.len()) as f32;
    // A gap within each group between its options, and a wider one between the groups.
    let apart = forms.points(CHOICES_GAP);
    let room = ui.available_width() - gap * (count - 2.0) - apart;
    let width = room / count;
    let group = |options: usize| (width + gap) * options as f32 - gap;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (captions, places) = (looks.map(BubbleLook::caption), &mut geometry.menu_looks);
        let worn = looks.iter().position(|look| *look == **bubbles);
        let size = egui::vec2(group(looks.len()), gap);
        if let Some(index) = draw_choice(ui, forms, ("Bubbles", &captions), size, worn, places) {
            bubbles.set_if_neq(looks[index]);
        }
        ui.add_space(apart);
        let (captions, places) = (hazes.map(UnitHaze::caption), &mut geometry.menu_haze);
        let worn = hazes.iter().position(|choice| *choice == **haze);
        let size = egui::vec2(group(hazes.len()), gap);
        let title = "Haze behind units";
        if let Some(index) = draw_choice(ui, forms, (title, &captions), size, worn, places) {
            haze.set_if_neq(hazes[index]);
        }
    });
}

/// Draws the volumes in one line behind their title, and takes the one clicked.
fn draw_volumes(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    volume: &mut ResMut<'_, SoundVolume>,
    geometry: &mut HudGeometry,
) {
    ui.add_space(forms.points(6.0));
    ui.columns(SoundVolume::ALL.len() + 1, |columns| {
        columns[0].allocate_ui_with_layout(
            egui::vec2(columns[0].available_width(), OPTION_HEIGHT * forms.scale()),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| ui.label(forms.strong("Sound", forms::HEAD_SIZE, look::BRIGHT)),
        );
        for (index, choice) in SoundVolume::ALL.into_iter().enumerate() {
            let ui = &mut columns[index + 1];
            let size = egui::vec2(ui.available_width() / forms.scale(), OPTION_HEIGHT);
            let option = forms.option(ui, choice.caption(), size, **volume == choice);
            geometry.menu_volumes[index] = visible(&option, ui.clip_rect());
            if option.clicked() {
                volume.set_if_neq(choice);
            }
        }
    });
}

/// Draws one choice under its title with the option `chosen` marked, notes where each option is, and
/// returns the one clicked. `size` is the choice's width and the gap between its options, in egui
/// points.
fn draw_choice(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (title, captions): (&str, &[&str]),
    size: egui::Vec2,
    chosen: Option<usize>,
    places: &mut [Option<egui::Rect>],
) -> Option<usize> {
    let mut clicked = None;
    ui.vertical(|ui| {
        ui.set_width(size.x);
        ui.spacing_mut().item_spacing.x = size.y;
        ui.vertical_centered(|ui| ui.label(forms.strong(title, forms::HEAD_SIZE, look::BRIGHT)));
        ui.columns(captions.len(), |columns| {
            for (index, caption) in captions.iter().enumerate() {
                let ui = &mut columns[index];
                let size = egui::vec2(ui.available_width() / forms.scale(), OPTION_HEIGHT);
                let option = forms.option(ui, caption, size, chosen == Some(index));
                places[index] = visible(&option, ui.clip_rect());
                if option.clicked() {
                    clicked = Some(index);
                }
            }
        });
    });
    clicked
}

/// Draws the question that replaces the menu's buttons, and returns whether it was answered yes.
///
/// `Back` stands where `Surrender` stood, so a double click gives nothing up.
fn draw_surrender_question(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    setup: &mut SkirmishSetup,
    geometry: &mut HudGeometry,
) -> bool {
    draw_question(ui, forms, "Give this match up? You will be defeated.");
    let (back, place) = menu_button(ui, forms, "Back", Weight::Main);
    geometry.menu_surrender_back = place;
    if back.clicked() {
        setup.asked = None;
    }
    let (confirm, place) = menu_button(ui, forms, "Yes, surrender", Weight::Plain);
    geometry.menu_surrender_confirm = place;
    confirm.clicked()
}

/// A question of the match menu, on a row as high as the button it replaces.
fn draw_question(ui: &mut egui::Ui, forms: &Forms<'_>, question: &str) {
    let size = egui::vec2(ui.available_width(), MENU_BUTTON.y * forms.scale());
    let words = forms.strong(question, forms::HEAD_SIZE, look::BRIGHT);
    ui.add_sized(size, egui::Label::new(words));
}

/// Draws the question whether to leave a network match, in place of the menu's buttons.
///
/// `Back` stands where `Leave for match setup` stood, so a double click gives nothing up. The
/// `Leave` of a sign over the match asks here too and may stand where the yes then does, so that
/// takes a press only when it is `ready`: a moment after the last one.
fn draw_leave_question(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (leaving, ready): (Leaving, bool),
    setup: &mut SkirmishSetup,
    geometry: &mut HudGeometry,
) {
    let (back, place) = menu_button(ui, forms, "Back", Weight::Main);
    geometry.menu_leave_back = place;
    if back.clicked() {
        setup.asked = None;
    }
    draw_question(ui, forms, leaving.question());
    let confirm = forms.button(ui, "Yes, leave", MENU_BUTTON, Weight::Plain, ready);
    geometry.menu_leave_confirm = visible(&confirm, ui.clip_rect());
    geometry.menu_leave_ready = ready;
    if confirm.clicked() {
        setup.request_open();
    }
}
