//! Draws the screens of a network match with egui, and nothing else.
//!
//! # Responsibility
//! The parts of the setup screen that arrange a match with another player, and
//! [`match_sign_system`], which draws over a match why it stands still and how its session ended.
//! What they say is [`view`](super::view)'s.
//!
//! # Invariants
//! - Texts are drawn as plain labels, so nothing in a name from the other machine is markup.
//! - A sign that appears over a match takes no press that was aimed at the battle: its buttons
//!   wait as those of the result window do ([`ResultArming`]).
//! - A match that is decided shows its result window and no sign: what the session does then
//!   changes nothing for the player.
//! - [`NetGeometry`] holds only rectangles drawn on the current frame.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};

use super::entry::{Entry, NAME_CHARACTERS};
use super::view::{NetButton, Sign, NET_BUTTONS};
use super::{NetScreens, Pane};
use crate::battle_hud::forms::{self, Forms, ScreenDress};
use crate::battle_hud::look::{self, Weight};
use crate::battle_hud::panels::visible;
use crate::battle_hud::result::{ResultArming, ResultScreen};
use crate::battle_hud::HudGeometry;
use crate::runtime_battle::loading::MatchLoad;
use crate::skirmish::faces::FactionFaces;
use crate::skirmish::{SetupPhase, SkirmishSetup};

/// What a player reads before hosting; the sign of a waiting host says the rest.
const HOST_NOTE: &str = "Press Host to see the address for the other player, and what a friend \
     outside your home needs.";

/// Height of the row that picks the kind of match, in points.
const PANE_HEIGHT: f32 = 36.0;

/// Longest text the address field takes, in characters; more than any address has.
const ADDRESS_CHARACTERS: usize = 260;

/// Text size of what is typed into a field, in points.
const FIELD_SIZE: f32 = 18.0;

/// Longest text the port field takes, in characters.
const PORT_CHARACTERS: usize = 5;

/// Width of the field of a sign, in points: enough for an IPv6 address with its port.
const SIGN_FIELD_WIDTH: f32 = 420.0;

/// Text size of a sign's title, in points.
const TITLE_SIZE: f32 = 26.0;

/// Widest the lines of a sign grow before they wrap, in points.
const LINES_WIDTH: f32 = 900.0;

/// Width of a sign over the match, in points, unless its buttons need more.
const SIGN_WIDTH: f32 = 440.0;

/// Smallest size of a sign's buttons, in points.
const BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(170.0, 38.0);

/// Size of those with the longest words, in points.
const WIDE_SIZE: egui::Vec2 = egui::Vec2::new(230.0, 38.0);

/// Room between the two buttons of a question, in points: whatever button asked stands in it or under
/// `Keep`, so clicking on at one place never says yes.
const QUESTION_GAP: f32 = 230.0;

/// Size of the picture of what one side plays, in points.
const SIDE_SIZE: egui::Vec2 = egui::Vec2::new(230.0, 150.0);

/// How far down the world the middle of a standing match's sign is, as a share of its height:
/// where the sign of a paused match is.
const STAND_HEIGHT_SHARE: f32 = 0.22;

/// Visible rectangles of the network screens' controls, in egui points, recorded each frame.
///
/// Tests aim real pointer events with these.
#[derive(Resource, Debug, Default)]
pub struct NetGeometry {
    /// The kinds of match, in the order of [`Pane::ALL`].
    pub panes: [Option<egui::Rect>; Pane::ALL.len()],
    /// The field of the player's name.
    pub name: Option<egui::Rect>,
    /// The field of the address to join.
    pub address: Option<egui::Rect>,
    /// The field of the port to host on.
    pub port: Option<egui::Rect>,
    /// The sign over the match.
    pub sign: Option<egui::Rect>,
    /// The buttons of the sign on screen, indexed by [`NetButton`].
    pub buttons: [Option<egui::Rect>; NET_BUTTONS],
    /// Whether those buttons take input on this frame.
    pub ready: bool,
}

/// Draws the row that picks whom to play against.
pub(in crate::skirmish) fn draw_panes(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    chosen: &mut Pane,
    geometry: &mut NetGeometry,
) {
    ui.columns(Pane::ALL.len(), |columns| {
        for ((ui, pane), rect) in columns.iter_mut().zip(Pane::ALL).zip(&mut geometry.panes) {
            let size = egui::vec2(ui.available_width() / forms.scale(), PANE_HEIGHT);
            let button = forms.option(ui, pane.label(), size, *chosen == pane);
            *rect = visible(&button, ui.clip_rect());
            if button.clicked() {
                *chosen = pane;
            }
        }
    });
}

/// Stands beside the title of a name of which some letters show as boxes.
const LACKING_NOTE: &str = "Your name (this computer cannot show every letter)";

/// Draws the field of the player's own name. Returns where it is.
fn draw_name(ui: &mut egui::Ui, forms: &Forms<'_>, entry: &mut Entry) -> Option<egui::Rect> {
    let title = if entry.lacks_letters {
        LACKING_NOTE
    } else {
        "Your name"
    };
    draw_field(
        ui,
        forms,
        ("name", title),
        &mut entry.name,
        ("", NAME_CHARACTERS),
    )
}

/// One line to type in, under `title`, which may change while `key` tells it from the others.
/// Returns where it is.
fn draw_field(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (key, title): (&str, &str),
    text: &mut String,
    (hint, characters): (&str, usize),
) -> Option<egui::Rect> {
    let field = add_field(ui, forms, (key, title), text, (hint, characters), true);
    visible(&field, ui.clip_rect())
}

/// One line for the address of a host, under `title` as [`draw_field`] has it. Returns where it is, and
/// whether Enter was pressed in it, for which the caller does what its button does.
///
/// The field keeps the keyboard then: an address that was wrong can be corrected, and neither this
/// press nor the next key reaches the match behind the field.
fn draw_address(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    names: (&str, &str),
    text: &mut String,
    hint: &str,
) -> (Option<egui::Rect>, bool) {
    let field = add_field(ui, forms, names, text, (hint, ADDRESS_CHARACTERS), false);
    // The key of the number pad is the same one to egui. A key that is held asks once.
    let is_enter = |event: &egui::Event| {
        matches!(
            event,
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                repeat: false,
                ..
            }
        )
    };
    let entered = field.has_focus() && ui.input(|input| input.events.iter().any(is_enter));
    (visible(&field, ui.clip_rect()), entered)
}

/// Adds the line [`draw_field`] and [`draw_address`] draw. Enter ends the typing if `enter_leaves`.
fn add_field(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (key, title): (&str, &str),
    text: &mut String,
    (hint, characters): (&str, usize),
    enter_leaves: bool,
) -> egui::Response {
    let enter = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Enter);
    ui.label(forms.words(title, forms::LINE_SIZE, look::MUTED));
    let field = egui::TextEdit::singleline(text)
        .id_salt(key)
        .hint_text(hint)
        .char_limit(characters)
        .return_key(enter_leaves.then_some(enter))
        .font(forms.strong_format(FIELD_SIZE, look::BRIGHT).font_id)
        .text_color(look::BRIGHT)
        .margin(egui::vec2(forms.points(8.0), forms.points(6.0)))
        .desired_width(f32::INFINITY);
    let field = ui.add(field);
    ui.add_space(forms.points(8.0));
    field
}

/// Draws what a host types.
pub(in crate::skirmish) fn draw_host_fields(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    entry: &mut Entry,
    geometry: &mut NetGeometry,
) {
    geometry.name = draw_name(ui, forms, entry);
    let port = (&mut entry.port, ("", PORT_CHARACTERS));
    geometry.port = draw_field(ui, forms, ("port", "Port"), port.0, port.1);
    ui.label(HOST_NOTE);
}

/// Draws what a guest types. Returns whether they pressed Enter in the address, which is as good as
/// `Join`.
pub(in crate::skirmish) fn draw_guest_fields(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    entry: &mut Entry,
    geometry: &mut NetGeometry,
) -> bool {
    geometry.name = draw_name(ui, forms, entry);
    let (place, entered) = draw_address(
        ui,
        forms,
        ("address", "Address of the host"),
        &mut entry.address,
        "192.168.1.20",
    );
    geometry.address = place;
    entered
}

/// How much `kind` stands out among `buttons`: what most players press next is the main one.
fn weight(kind: NetButton, buttons: &[NetButton]) -> Weight {
    match kind {
        NetButton::Setup
            if buttons.contains(&NetButton::WaitAgain) || buttons.contains(&NetButton::GoBack) =>
        {
            Weight::Plain
        }
        NetButton::Accept
        | NetButton::GoBack
        | NetButton::Resume
        | NetButton::Seek
        | NetButton::WaitAgain
        | NetButton::Keep
        | NetButton::Setup => Weight::Main,
        NetButton::Cancel
        | NetButton::Copy
        | NetButton::Copied
        | NetButton::Decline
        | NetButton::GiveUp
        | NetButton::Leave
        | NetButton::YesLeave
        | NetButton::YesExit
        | NetButton::YesGiveUp
        | NetButton::Exit => Weight::Plain,
    }
}

/// Size of the button `kind` of a sign, in points.
fn button_size(kind: NetButton) -> egui::Vec2 {
    match kind {
        NetButton::GoBack | NetButton::Copy | NetButton::Copied => WIDE_SIZE,
        _ => BUTTON_SIZE,
    }
}

/// Draws `line` with the addresses of `aloud` in it on a row of their own, in the largest letters.
fn draw_line(ui: &mut egui::Ui, forms: &Forms<'_>, (line, size): (&str, f32), aloud: &[String]) {
    let plain = |ui: &mut egui::Ui, text: &str| {
        if !text.trim().is_empty() {
            ui.label(forms.words(text.trim(), size, look::TEXT));
        }
    };
    let next = |text: &str| {
        let found = aloud.iter().filter(|address| !address.is_empty());
        found
            .filter_map(|address| Some((text.find(address.as_str())?, address.len())))
            .min_by_key(|(at, length)| (*at, std::cmp::Reverse(*length)))
    };
    let Some((first, _)) = next(line) else {
        plain(ui, line);
        return;
    };
    let (before, mut rest) = line.split_at(first);
    plain(ui, before);
    let mut row = egui::text::LayoutJob::default();
    let between = forms.strong_format(forms::HEAD_SIZE, look::MUTED);
    let address = forms.strong_format(forms::ALOUD_SIZE, look::BRIGHT);
    while let Some((at, length)) = next(rest) {
        let room = if at == 0 { 0.0 } else { forms.points(8.0) };
        row.append(rest[..at].trim(), room, between.clone());
        row.append(&rest[at..at + length], room, address.clone());
        rest = &rest[at + length..];
    }
    ui.label(row);
    plain(ui, rest);
    ui.add_space(forms.points(4.0));
}

/// Draws the lines that say what a side plays, each under the picture of that faction.
fn draw_sides(ui: &mut egui::Ui, forms: &Forms<'_>, sign: &Sign, faces: &FactionFaces) {
    let size = SIDE_SIZE * forms.scale();
    let gap = ui.spacing().item_spacing.x * 2.0;
    let count = sign.sides.iter().map(|_| size.x).sum::<f32>();
    ui.allocate_ui(egui::vec2(count + gap, size.y), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (line, hall) in &sign.sides {
                let words = sign.lines.get(*line).map_or("", String::as_str);
                forms.caption(ui, size, words, faces.of(*hall));
            }
        });
    });
}

/// Draws `sign` with its lines `size` points high, and returns the button that was pressed. The
/// buttons take input if `ready`. Its field, if it has one, changes `typed`, and Enter there presses
/// the button that takes the address.
pub(in crate::skirmish) fn draw_sign(
    ui: &mut egui::Ui,
    forms: &Forms<'_>,
    (sign, size): (&Sign, f32),
    typed: &mut String,
    faces: &FactionFaces,
    ready: bool,
    geometry: &mut NetGeometry,
) -> Option<NetButton> {
    geometry.ready = ready;
    let mut pressed = None;
    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width().min(forms.points(LINES_WIDTH)));
        ui.label(forms.strong(&sign.title, TITLE_SIZE, look::BRIGHT));
        for (index, line) in sign.lines.iter().enumerate() {
            match sign.sides.iter().position(|(side, _)| *side == index) {
                Some(0) => draw_sides(ui, forms, sign, faces),
                Some(_) => {}
                None => draw_line(ui, forms, (line, size), &sign.aloud),
            }
        }
        if let Some(title) = &sign.field {
            let width = forms.points(SIGN_FIELD_WIDTH).min(ui.available_width());
            ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                ui.vertical(|ui| {
                    let entered;
                    (geometry.address, entered) =
                        draw_address(ui, forms, ("host", title), typed, "");
                    if entered && ready {
                        let mut buttons = sign.buttons.iter().copied();
                        pressed = buttons.find(|button| button.takes_address());
                    }
                });
            });
        }
        ui.add_space(forms.points(8.0));
        let gap = ui.spacing().item_spacing.x;
        let widths = sign.buttons.iter().map(|&kind| button_size(kind).x);
        let mut width = widths.map(|width| forms.points(width) + gap).sum::<f32>() - gap;
        let is_question = sign.buttons.contains(&NetButton::Keep);
        if is_question {
            width += forms.points(QUESTION_GAP);
        }
        let row = egui::vec2(width.max(0.0), forms.points(BUTTON_SIZE.y));
        // `horizontal` starts at the left edge, so the row is given its own width to be centred.
        ui.allocate_ui(row, |ui| {
            ui.horizontal(|ui| {
                for &kind in sign.buttons {
                    if is_question && kind == NetButton::Keep {
                        ui.add_space(forms.points(QUESTION_GAP));
                    }
                    let weight = weight(kind, sign.buttons);
                    let button = forms.button(ui, kind.label(), button_size(kind), weight, ready);
                    geometry.buttons[kind as usize] = visible(&button, ui.clip_rect());
                    if button.clicked() {
                        pressed = Some(kind);
                    }
                }
            });
        });
    });
    pressed
}

/// Draws over a network match why it stands still, or how its session ended, and acts on the
/// buttons. Leaving a match that has begun is asked about in the match menu first.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(in crate::skirmish) fn match_sign_system(
    mut contexts: EguiContexts<'_, '_>,
    mut net: ResMut<'_, NetScreens>,
    mut setup: ResMut<'_, SkirmishSetup>,
    result: Res<'_, ResultScreen>,
    hud: Res<'_, HudGeometry>,
    load: Res<'_, MatchLoad>,
    mut geometry: ResMut<'_, NetGeometry>,
    mut exit: EventWriter<'_, AppExit>,
    time: Res<'_, Time<Real>>,
    mouse: Res<'_, ButtonInput<MouseButton>>,
    (dress, faces): (ScreenDress<'_>, Res<'_, FactionFaces>),
    mut arming: Local<'_, ResultArming<&'static [NetButton]>>,
) {
    let covered = setup.phase() != SetupPhase::Closed
        || load.covers_window()
        || result.verdict().is_some()
        || hud.failure.is_some();
    let Some(sign) = net.match_sign().filter(|_| !covered) else {
        *arming = ResultArming::default();
        return;
    };
    let over = net.is_over();
    if over {
        setup.menu_open = false;
    } else if setup.menu_open {
        // The menu stands in the same place and leads out of the match too.
        return;
    }
    // `lab_ui_system` reports a live window without a context.
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    let mouse_down =
        mouse.get_pressed().next().is_some() || mouse.get_just_pressed().next().is_some();
    let ready = arming.advance(sign.buttons, time.delta(), mouse_down);
    let world = ctx.available_rect();
    let share = if over { 0.5 } else { STAND_HEIGHT_SHARE };
    let forms = dress.forms();
    let area = egui::Area::new(egui::Id::new("network_sign"))
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(world.center_top() + egui::vec2(0.0, world.height() * share))
        .show(ctx, |ui| {
            // Several lines to read, often over a bright base, so nothing shines through.
            let sheet = forms.sheet(ui, look::RIM, |ui| {
                let row = sign
                    .buttons
                    .iter()
                    .map(|_| BUTTON_SIZE.x + 10.0)
                    .sum::<f32>();
                ui.set_width(SIGN_WIDTH.max(row).min(world.width()));
                let sign = (&sign, forms::LINE_SIZE);
                let typed = &mut net.host_address;
                draw_sign(ui, &forms, sign, typed, &faces, ready, &mut geometry)
            });
            sheet.inner
        });
    geometry.sign = Some(area.response.rect);
    match area.inner {
        Some(NetButton::Resume) => net.set_paused(false),
        Some(NetButton::Seek) => net.seek(),
        Some(NetButton::WaitAgain) => {
            net.wait_again();
            setup.request_open();
        }
        Some(NetButton::Exit) => {
            exit.send(AppExit::Success);
        }
        Some(NetButton::Leave) => match net.leaving() {
            Some(leaving) => setup.ask_to_leave(leaving),
            None => setup.request_open(),
        },
        // Opening the setup screen leaves the session.
        Some(_) => setup.request_open(),
        None => {}
    }
}
