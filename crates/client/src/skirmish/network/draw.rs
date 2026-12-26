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
use crate::battle_hud::panels::{message_frame, visible};
use crate::battle_hud::result::{ResultArming, ResultScreen};
use crate::battle_hud::HudGeometry;
use crate::runtime_battle::loading::MatchLoad;
use crate::skirmish::{SetupPhase, SkirmishSetup};

/// What a host must know to play with someone outside the home network.
pub const ROUTER_NOTE: &str = "To play over the internet, the port must be opened in your router \
     (UDP), and the other player needs your router's address.";

/// Height of the row that picks the kind of match, in egui points.
const PANE_HEIGHT: f32 = 28.0;

/// Longest text the address field takes, in characters; more than any address has.
const ADDRESS_CHARACTERS: usize = 260;

/// Longest text the port field takes, in characters.
const PORT_CHARACTERS: usize = 5;

/// Text size of a sign's title, in egui points.
const TITLE_SIZE: f32 = 24.0;

/// Text size of a sign's lines, in egui points.
const LINE_SIZE: f32 = 15.0;

/// Widest a sign over the match grows before its text wraps, in egui points.
const SIGN_WIDTH: f32 = 420.0;

/// Smallest size of a sign's buttons, in egui points.
const BUTTON_SIZE: egui::Vec2 = egui::Vec2::new(140.0, 32.0);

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
    chosen: &mut Pane,
    geometry: &mut NetGeometry,
) {
    ui.columns(Pane::ALL.len(), |columns| {
        for ((ui, pane), rect) in columns.iter_mut().zip(Pane::ALL).zip(&mut geometry.panes) {
            let size = egui::vec2(ui.available_width(), PANE_HEIGHT);
            let label = egui::SelectableLabel::new(*chosen == pane, pane.label());
            let button = ui.add_sized(size, label);
            *rect = visible(&button, ui.clip_rect());
            if button.clicked() {
                *chosen = pane;
            }
        }
    });
}

/// One line to type in, under `title`. Returns where it is.
fn draw_field(
    ui: &mut egui::Ui,
    title: &str,
    text: &mut String,
    hint: &str,
    characters: usize,
) -> Option<egui::Rect> {
    ui.label(title);
    let field = egui::TextEdit::singleline(text)
        .id_salt(title)
        .hint_text(hint)
        .char_limit(characters)
        .desired_width(f32::INFINITY);
    let field = ui.add(field);
    ui.add_space(6.0);
    visible(&field, ui.clip_rect())
}

/// Draws what a host types.
pub(in crate::skirmish) fn draw_host_fields(
    ui: &mut egui::Ui,
    entry: &mut Entry,
    geometry: &mut NetGeometry,
) {
    geometry.name = draw_field(ui, "Your name", &mut entry.name, "", NAME_CHARACTERS);
    geometry.port = draw_field(ui, "Port", &mut entry.port, "", PORT_CHARACTERS);
    ui.label(ROUTER_NOTE);
}

/// Draws what a guest types.
pub(in crate::skirmish) fn draw_guest_fields(
    ui: &mut egui::Ui,
    entry: &mut Entry,
    geometry: &mut NetGeometry,
) {
    geometry.name = draw_field(ui, "Your name", &mut entry.name, "", NAME_CHARACTERS);
    geometry.address = draw_field(
        ui,
        "Address of the host",
        &mut entry.address,
        "192.168.1.20",
        ADDRESS_CHARACTERS,
    );
}

/// Draws `sign`, whose buttons take input if `ready`, and returns the button that was pressed.
pub(in crate::skirmish) fn draw_sign(
    ui: &mut egui::Ui,
    sign: &Sign,
    ready: bool,
    geometry: &mut NetGeometry,
) -> Option<NetButton> {
    geometry.ready = ready;
    let mut pressed = None;
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(&sign.title).size(TITLE_SIZE).strong());
        for line in &sign.lines {
            let color = ui.visuals().strong_text_color();
            ui.label(egui::RichText::new(line).size(LINE_SIZE).color(color));
        }
        ui.add_space(8.0);
        let gap = ui.spacing().item_spacing.x;
        let width = sign.buttons.iter().map(|_| BUTTON_SIZE.x + gap).sum();
        let row = egui::vec2(width, BUTTON_SIZE.y);
        // `horizontal` starts at the left edge, so the row is given its own width to be centred.
        ui.allocate_ui(row, |ui| {
            ui.horizontal(|ui| {
                for &kind in sign.buttons {
                    let button = egui::Button::new(kind.label()).min_size(BUTTON_SIZE);
                    let button = ui.add_enabled(ready, button);
                    geometry.buttons[kind as usize] = visible(&button, ui.clip_rect());
                    if button.clicked() {
                        pressed = Some(kind);
                    }
                }
            });
        });
        ui.add_space(4.0);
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
    let area = egui::Area::new(egui::Id::new("network_sign"))
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(world.center_top() + egui::vec2(0.0, world.height() * share))
        .show(ctx, |ui| {
            // Several lines to read, often over a bright base, so nothing shines through.
            message_frame()
                .fill(ui.visuals().window_fill())
                .show(ui, |ui| {
                    ui.set_width(SIGN_WIDTH.min(world.width()));
                    draw_sign(ui, &sign, ready, &mut geometry)
                })
                .inner
        });
    geometry.sign = Some(area.response.rect);
    match area.inner {
        Some(NetButton::Resume) => net.set_paused(false),
        Some(NetButton::Exit) => {
            exit.send(AppExit::Success);
        }
        Some(NetButton::Leave) if net.leaving_loses() => setup.ask_to_leave(),
        // Opening the setup screen leaves the session.
        Some(_) => setup.request_open(),
        None => {}
    }
}
