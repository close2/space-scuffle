//! Draws the command card: its buttons, their pictures, words and states.
//!
//! # Responsibility
//! [`draw_card`] lays the card's entries out in their fixed places and returns nothing: what was
//! clicked goes into the [`HudIntent`], and where each button stands into the [`HudGeometry`].
//!
//! # How it fits
//! The card itself, which entries it has and why one is locked, is [`card`](super::card)'s. Every
//! button has the same places, so that the eye looks for a thing where it always is: the key on a
//! cap in the top left corner, the price in the top right one. A button that makes something shows
//! the still of it ([`HudPictures`](crate::hud_pictures::HudPictures)) between them and its name on
//! the darkened foot; any other has its name alone. Its states:
//!
//! | state | look |
//! |---|---|
//! | normal | a lit plate, the picture in full colour |
//! | pointed at | a brighter plate and edge |
//! | pressed | a dark plate, picture and words one point lower |
//! | armed | an accent edge on a warm plate |
//! | unaffordable | an unlit plate, a dimmed picture, the missing price in red |
//! | locked | a flat dark plate, a lock under the key, a grey picture as bright as every other, grey words |
//! | autocast on | an accent edge with thick corners |
//!
//! # Invariants
//! - No text is formatted here: every string is cached in the card.
//! - A card has two sizes of letters besides the key's and the price's, which are one: a name under
//!   a picture or in two lines, and a name alone.
//! - A locked button takes no click and still says why in its tooltip.

use std::sync::Arc;

use bevy_egui::egui::{self, Color32, Rect, Stroke};
use sim_types::snapshot::PlayerStatusView;

use super::actions::HudIntent;
use super::card::{
    key_caption, product_of, sentence, CardAction, CardSlot, SlotText, FIXED_SLOTS, RALLY_ENTRY,
};
use super::look::{self, HudArt};
use super::model::HudModel;
use super::panels::{panel_top, visible, CommandSurfaces};
use super::HudGeometry;
use crate::battle_input::command_mode::CommandMode;
use crate::hud_pictures::Picture;
use crate::input_bindings::RALLY_KEYS;

/// Positions on one row of the command card.
pub(super) const CARD_COLUMNS: usize = 5;

/// The place of the channel's Cancel among the fixed entries.
const CHANNEL_ENTRY: usize = RALLY_ENTRY - 1;

/// Rows of the command card, counting the row of Stop and Hold.
const CARD_ROWS: usize = 4;

/// Gap between two command card buttons, in egui points.
pub(super) const CARD_GAP: f32 = 3.0;

/// Text size of a name that has its button to itself, in egui points.
pub(super) const CARD_NAME_SIZE: f32 = 13.5;

/// Text size of a name under a picture, or in two lines, in egui points.
pub(super) const CARD_FOOT_SIZE: f32 = 11.5;

/// Text size of a command card button's price, in egui points.
pub(super) const CARD_PRICE_SIZE: f32 = 12.0;

/// The same on a button at least [`WIDE_BUTTON`] points wide.
pub(super) const WIDE_FOOT_SIZE: f32 = 12.5;

/// Width from which a button has room for larger names, in egui points. Every button of a card is
/// equally wide, but for a last row of six.
const WIDE_BUTTON: f32 = 110.0;

/// Room between a button's edge and its name, in egui points.
const NAME_PADDING: f32 = 3.0;

/// Most lines of a name without a picture.
const NAME_ROWS: usize = 2;

/// Height of the darkened foot a picture's name stands on, in egui points.
const FOOT_HEIGHT: f32 = 13.0;

/// Width of the cap with the key, in egui points.
const KEY_CAP: egui::Vec2 = egui::vec2(14.0, 15.0);

/// Text size of a comma or a period on the cap, in egui points: at a letter's size it is a speck.
const POINT_KEY_SIZE: f32 = 26.0;

/// How far such a mark is lifted from its line to the middle of the cap, in egui points.
const POINT_KEY_LIFT: f32 = 7.0;

/// Room the key and the lock take at the left of a button without a picture, in egui points.
const KEY_ROOM: f32 = 19.0;

/// How much larger than the button's height a picture is: the subject stands on the foot, its feet
/// behind the name.
const PICTURE_OVERSIZE: f32 = 2.0;

/// The mark of a locked button, from egui's own symbol letters.
pub(super) const LOCK_MARK: &str = "\u{1f512}";

/// Text size of [`LOCK_MARK`], in egui points.
pub(super) const LOCK_SIZE: f32 = 10.5;

/// The name of a locked button: grey, but still to be read.
const LOCKED_NAME: Color32 = Color32::from_rgb(134, 142, 146);

/// How far an autocast's thick corners push the words of its button in, in egui points.
const AUTOCAST_INSET: f32 = 3.0;

/// What the state of a button does to its look.
struct Face {
    plate: [Color32; 2],
    edge: Stroke,
    name: Color32,
    /// What the picture is multiplied with.
    picture: Color32,
    /// How far picture and words are pressed in, in egui points.
    sunk: f32,
}

impl Face {
    fn of(slot: &CardSlot, response: &egui::Response, armed: bool, affordable: bool) -> Self {
        let rgb = Color32::from_rgb;
        if !slot.enabled {
            return Self {
                plate: [rgb(27, 30, 33), rgb(21, 24, 27)],
                edge: Stroke::new(1.0_f32, rgb(50, 56, 60)),
                name: LOCKED_NAME,
                picture: Color32::from_gray(205),
                sunk: 0.0,
            };
        }
        let mut face = Self {
            plate: [rgb(98, 112, 122), rgb(40, 47, 53)],
            edge: Stroke::new(1.0_f32, rgb(112, 126, 134)),
            name: look::BRIGHT,
            picture: Color32::WHITE,
            sunk: 0.0,
        };
        if !affordable {
            face.plate = [rgb(46, 52, 57), rgb(30, 34, 38)];
            face.edge = Stroke::new(1.0_f32, rgb(78, 86, 91));
            face.name = look::TEXT;
            face.picture = Color32::from_gray(135);
        }
        if armed {
            face.plate = look::CHOSEN_PLATE;
            face.edge = Stroke::new(1.5_f32, look::ACCENT);
        }
        if response.is_pointer_button_down_on() {
            face.plate = [rgb(24, 28, 32), rgb(46, 54, 60)];
            face.sunk = 1.0;
        } else if response.hovered() {
            face.plate = face
                .plate
                .map(|color| color.lerp_to_gamma(Color32::WHITE, 0.15));
            if !armed {
                face.edge = Stroke::new(1.0_f32, rgb(210, 222, 228));
            }
        }
        face
    }
}

/// One button of the card, in `rect`, as the module describes it. Returns what clicking it does: a
/// left click its action, a right click its secondary action (an autocast switch, plan
/// `2026-12-07-autocast-toggle` D-8). A disabled button reports neither.
pub(super) fn draw_slot(
    ui: &mut egui::Ui,
    rect: Rect,
    (slot, text): (&CardSlot, &SlotText),
    mode: CommandMode,
    model: &HudModel,
    art: &HudArt<'_>,
) -> (egui::Response, Option<CardAction>) {
    let armed = slot.action == CardAction::Mode(mode);
    let response = look::pressable(ui, rect, slot.enabled);
    let bank = &model.view.status;
    let affordable = slot
        .price
        .is_none_or(|price| price.minerals <= bank.minerals && price.gas <= bank.gas);
    let face = Face::of(slot, &response, armed, affordable);
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    look::shaded(&painter, rect, look::CUT, face.plate);
    let product = product_of(slot.label);
    let still = product.and_then(|unit| {
        let pictures = art.pictures?;
        if slot.enabled {
            pictures.still(unit)
        } else {
            pictures.locked_still(unit)
        }
    });
    let pressed = rect.translate(egui::vec2(0.0, face.sunk));
    if let Some(still) = still {
        draw_picture(
            &painter.with_clip_rect(rect.shrink(1.5)),
            pressed,
            still,
            &face,
        );
    }
    let words = if slot.autocast == Some(true) {
        pressed.shrink2(egui::vec2(AUTOCAST_INSET, 1.0))
    } else {
        pressed
    };
    draw_name(&painter, words, text, still.is_some(), &face, art);
    draw_key(&painter, words, slot, art);
    draw_price(&painter, words, (slot, text), still.is_some(), bank, art);
    look::outline(&painter, rect.shrink(0.5), look::CUT, face.edge);
    if slot.autocast == Some(true) {
        autocast_edge(&painter, rect);
    }

    let made = product.and_then(|unit| model.catalog.archetype(unit));
    let summary = made.map_or("", |made| made.summary.as_str());
    let lines = [text.tooltip.as_str(), sentence(slot.label, model), summary];
    look::tooltip(response.clone(), panel_top(ui), art, &text.caption, lines);
    let action = slot_click(&response, slot);
    (response, action)
}

/// The still of what a button makes, in its middle, and the foot its name stands on.
fn draw_picture(painter: &egui::Painter, rect: Rect, still: Picture, face: &Face) {
    let side = rect.height() + PICTURE_OVERSIZE;
    let corner = egui::pos2(rect.center().x - side / 2.0, rect.top() + 0.5);
    let square = Rect::from_min_size(corner, egui::Vec2::splat(side));
    look::picture(painter, square, still, face.picture);
    let foot = Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - FOOT_HEIGHT),
        rect.max,
    );
    look::foot(painter, foot);
}

/// The name of a button: on the foot of its picture, or, without one, right of the key, under the
/// price if there is one.
fn draw_name(
    painter: &egui::Painter,
    rect: Rect,
    text: &SlotText,
    pictured: bool,
    face: &Face,
    art: &HudArt<'_>,
) {
    let name = painter.fonts(|fonts| slot_name(fonts, text, rect.width(), pictured, art));
    let top = if pictured || !text.minerals.is_empty() {
        rect.bottom() - name.size().y - 0.5
    } else {
        rect.center().y - name.size().y / 2.0
    };
    // A short name stands in the middle of the button, a long one makes room for the key.
    let left = rect.center().x - name.size().x / 2.0;
    let left = if pictured {
        left
    } else {
        let last = rect.right() - NAME_PADDING - name.size().x;
        left.max(rect.left() + KEY_ROOM).min(last)
    };
    look::lettered(painter, egui::pos2(left, top), name, face.name);
}

/// Lays out the name of a button `width` points wide. The short name is taken only where the full
/// one does not fit whole.
fn slot_name(
    fonts: &egui::text::Fonts,
    text: &SlotText,
    width: f32,
    pictured: bool,
    art: &HudArt<'_>,
) -> Arc<egui::Galley> {
    let lay = |words: &str, size: f32, width: f32, rows: usize| {
        let mut job = egui::text::LayoutJob::simple(
            words.to_owned(),
            art.fonts.strong(size),
            Color32::PLACEHOLDER,
            width,
        );
        job.wrap.max_rows = rows;
        fonts.layout_job(job)
    };
    let (room, rows) = if pictured {
        (width - 2.0 * NAME_PADDING, 1)
    } else {
        (width - KEY_ROOM - NAME_PADDING, NAME_ROWS)
    };
    if !pictured && text.minerals.is_empty() {
        let alone = lay(&text.name, CARD_NAME_SIZE, room, 1);
        if is_whole(&alone) {
            return alone;
        }
    }
    let size = if width < WIDE_BUTTON {
        CARD_FOOT_SIZE
    } else {
        WIDE_FOOT_SIZE
    };
    let full = lay(&text.name, size, room, rows);
    if is_whole(&full) || text.short_name.is_empty() {
        return full;
    }
    lay(&text.short_name, size, room, rows)
}

/// Whether `name` is not cut and every row but its last ends between two words.
pub(super) fn is_whole(name: &egui::Galley) -> bool {
    let broken = |row: &egui::epaint::text::Row| {
        let last = row.glyphs.last();
        last.is_some_and(|glyph| !glyph.chr.is_whitespace() && glyph.chr != '-')
    };
    let before_last = name.rows.len().saturating_sub(1);
    !name.elided && !name.rows[..before_last].iter().any(broken)
}

/// The key on its cap in the top left corner, and below it the lock of a button that has one.
fn draw_key(painter: &egui::Painter, rect: Rect, slot: &CardSlot, art: &HudArt<'_>) {
    let cap = Rect::from_min_size(rect.min + egui::vec2(2.5, 2.5), KEY_CAP);
    painter.rect_filled(cap, 2.0, Color32::from_black_alpha(170));
    let color = if slot.enabled {
        look::ACCENT
    } else {
        look::LOCKED
    };
    let centred = egui::Align2::CENTER_CENTER;
    let (size, lift) = if RALLY_KEYS.contains(&slot.key) {
        (POINT_KEY_SIZE, POINT_KEY_LIFT)
    } else {
        (CARD_NAME_SIZE, 0.0)
    };
    look::line(
        painter,
        (cap.center() - egui::vec2(0.0, lift), centred),
        key_caption(slot.key),
        art.fonts.strong(size),
        color,
    );
    if !slot.enabled {
        let at = egui::pos2(cap.center().x, cap.bottom() + LOCK_SIZE / 2.0 - 0.5);
        let font = egui::FontId::proportional(LOCK_SIZE);
        look::line(painter, (at, centred), LOCK_MARK, font, look::MUTED);
    }
}

/// The price in the top right corner, each part in its resource's colour or in red where the bank
/// falls short: the gas under the minerals beside a picture, on their line over a name.
fn draw_price(
    painter: &egui::Painter,
    rect: Rect,
    (slot, text): (&CardSlot, &SlotText),
    pictured: bool,
    bank: &PlayerStatusView,
    art: &HudArt<'_>,
) {
    let Some(price) = slot.price else {
        return;
    };
    let mut at = rect.right_top() + egui::vec2(-5.0, 0.5);
    let minerals = (&text.minerals, price.minerals, bank.minerals, look::MINERAL);
    let gas = (&text.gas, price.gas, bank.gas, look::GAS);
    // On one line the parts are set from the right.
    let parts = if pictured {
        [minerals, gas]
    } else {
        [gas, minerals]
    };
    for (words, cost, held, color) in parts {
        if cost == 0 {
            continue;
        }
        let color = match (slot.enabled, held < cost) {
            (true, true) => look::REFUSAL,
            (true, false) => color,
            (false, _) => color.lerp_to_gamma(Color32::from_gray(50), 0.55),
        };
        let font = art.fonts.strong(CARD_PRICE_SIZE);
        let place = (at, egui::Align2::RIGHT_TOP);
        let drawn = look::line(painter, place, words, font, color);
        if pictured {
            at.y = drawn.bottom() - 3.0;
        } else {
            at.x = drawn.left() - 5.0;
        }
    }
}

/// The edge of an autocast that is on: in the accent, thick at the corners, so that it is not taken
/// for an armed command.
fn autocast_edge(painter: &egui::Painter, rect: Rect) {
    const ARM: f32 = 10.0;
    look::outline(
        painter,
        rect.shrink(0.5),
        look::CUT,
        Stroke::new(1.0_f32, look::ACCENT),
    );
    let inside = rect.shrink(1.5);
    for (corner, x, y) in [
        (inside.left_top(), 1.0, 1.0),
        (inside.right_top(), -1.0, 1.0),
        (inside.left_bottom(), 1.0, -1.0),
        (inside.right_bottom(), -1.0, -1.0),
    ] {
        let along = |right: f32, down: f32| corner + egui::vec2(right * x, down * y);
        painter.add(egui::Shape::line(
            vec![
                along(ARM, 0.0),
                along(look::CUT, 0.0),
                along(0.0, look::CUT),
                along(0.0, ARM),
            ],
            Stroke::new(3.0_f32, look::ACCENT),
        ));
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
/// shown.
///
/// Stop, Hold, Build and two Cancels have their own columns. A structure shows none of Build and
/// Hold, so the first rally slot stands in Build's column and the second in Hold's, where the card
/// of every structure has them. What finds its column taken, by a unit selected beside the
/// structure, and the channel's Cancel, which has none, take the right-most one that Build or
/// another Cancel leaves free; the row is cut finer only when none is left.
pub(super) fn fixed_columns(shown: [bool; FIXED_SLOTS]) -> ([usize; FIXED_SLOTS], usize) {
    let mut columns: [usize; FIXED_SLOTS] = std::array::from_fn(|entry| entry);
    let mut taken = [false; CARD_COLUMNS + FIXED_SLOTS];
    taken[..CARD_COLUMNS].copy_from_slice(&shown[..CARD_COLUMNS]);
    let mut row = CARD_COLUMNS;
    let homes = [
        (RALLY_ENTRY, Some(2)),
        (RALLY_ENTRY + 1, Some(1)),
        (CHANNEL_ENTRY, None),
    ];
    for (entry, home) in homes {
        if !shown[entry] {
            continue;
        }
        let free = home
            .filter(|&column| !taken[column])
            .or_else(|| (2..CARD_COLUMNS).rev().find(|&column| !taken[column]));
        let column = free.unwrap_or(row);
        row = row.max(column + 1);
        taken[column] = true;
        columns[entry] = column;
    }
    (columns, row)
}

/// Draws the card as a grid: three rows of positions, then Stop, Hold, Build, the Cancels and the
/// rally points. A
/// place without an entry is an empty socket, so that a button never seems to have moved.
pub(super) fn draw_card(
    ui: &mut egui::Ui,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let area = ui.max_rect();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a grid position is a small number"
    )]
    let place = |column: usize, row: usize, columns: usize| {
        let cell = egui::vec2(
            (area.width() + CARD_GAP) / columns as f32,
            (area.height() + CARD_GAP) / CARD_ROWS as f32,
        );
        let corner = area.min + egui::vec2(column as f32 * cell.x, row as f32 * cell.y);
        Rect::from_min_size(corner, cell - egui::Vec2::splat(CARD_GAP))
    };
    let (card, mode) = (surfaces.card, surfaces.mode);
    let (model, art) = (surfaces.model, &surfaces.art);
    for (position, (slot, text)) in card.slots.iter().zip(&card.text).enumerate() {
        let rect = place(
            position % CARD_COLUMNS,
            position / CARD_COLUMNS,
            CARD_COLUMNS,
        );
        let Some(slot) = slot else {
            socket(ui.painter(), rect);
            continue;
        };
        let (response, action) = draw_slot(ui, rect, (slot, text), mode, model, art);
        geometry.card[position] = visible(&response, ui.clip_rect());
        intent.action = action.or(intent.action.take());
    }
    let shown = std::array::from_fn(|entry| card.fixed[entry].is_some());
    let (columns, row) = fixed_columns(shown);
    for column in (0..row)
        .filter(|column| !(0..FIXED_SLOTS).any(|entry| shown[entry] && columns[entry] == *column))
    {
        socket(ui.painter(), place(column, CARD_ROWS - 1, row));
    }
    for (position, (slot, text)) in card.fixed.iter().zip(&card.fixed_text).enumerate() {
        if let Some(slot) = slot {
            let rect = place(columns[position], CARD_ROWS - 1, row);
            let (response, action) = draw_slot(ui, rect, (slot, text), mode, model, art);
            geometry.card_fixed[position] = visible(&response, ui.clip_rect());
            intent.action = action.or(intent.action.take());
        }
    }
}

/// An empty place of the card, or of the grid of selected units.
pub(super) fn socket(painter: &egui::Painter, rect: Rect) {
    let floor = Color32::from_rgba_premultiplied(8, 10, 12, 96);
    look::shaded(painter, rect, look::CUT, [floor, floor]);
    let edge = Color32::from_rgba_premultiplied(44, 50, 54, 110);
    look::outline(
        painter,
        rect.shrink(0.5),
        look::CUT,
        Stroke::new(1.0_f32, edge),
    );
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::battle_hud::card::{label_text, CardLabel};
    use crate::battle_hud::card_names::CardNames;
    use crate::battle_hud::card_words::CardWords;
    use crate::battle_hud::catalog::CommandCatalog;
    use crate::battle_hud::look::{HudFontFiles, HudFonts};
    use crate::battle_hud::panels::{PanelRooms, COMMAND_PANEL_HEIGHT};
    use crate::input_bindings::COMMAND_CARD_KEYS;
    use sim_types::{AutocastKey, UnitOrder};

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
            let last = used.iter().max().map_or(0, |column| column + 1);
            assert_eq!(
                row,
                last.max(CARD_COLUMNS),
                "no column for nothing: {shown:?}"
            );
            let full = (2..CARD_COLUMNS).all(|column| used.contains(&column));
            assert!(full || row == CARD_COLUMNS, "{shown:?}");
            if !shown[2] {
                assert_eq!(
                    columns[RALLY_ENTRY],
                    if shown[RALLY_ENTRY] { 2 } else { RALLY_ENTRY }
                );
            }
        }
    }

    fn slot(enabled: bool) -> CardSlot {
        CardSlot {
            action: CardAction::Order(UnitOrder::HangarBuild),
            enabled,
            key: COMMAND_CARD_KEYS[0],
            label: CardLabel::Build,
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
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        let mut asked = None;
        let _ = context.run(input, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                let rect = Rect::from_center_size(CENTRE, egui::vec2(100.0, 40.0));
                let text = SlotText::default();
                let model = HudModel::default();
                let fonts = HudFonts::default();
                let art = HudArt {
                    fonts: &fonts,
                    pictures: None,
                };
                asked = draw_slot(ui, rect, (slot, &text), CommandMode::Normal, &model, &art).1;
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

    /// Every name the card can show is whole at 1024 points, the smallest width the game is laid out
    /// for, if need be in its short form: "Force-..." does not say which unit it is.
    #[test]
    #[expect(clippy::cast_precision_loss, reason = "a small constant")]
    fn every_catalog_name_fits_a_card_button_of_a_small_window() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let context = egui::Context::default();
        let mut cut = Vec::new();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut files = HudFontFiles::read(&assets).expect("invariant: the letters ship");
        let names = CardNames::read(&assets).expect("invariant: the short names ship");
        let mut catalog = CommandCatalog::build(&catalogs.units, &catalogs.upgrades, |_| None);
        catalog.shorten(&names, &catalogs.units, &catalogs.upgrades);
        let words = CardWords::read(&assets).expect("invariant: the words ship");
        catalog.describe(&words, &catalogs.units, &catalogs.upgrades);
        let mut letters = HudFonts::default();
        for _ in 0..2 {
            let _ = context.run(egui::RawInput::default(), |context| {
                letters.load(context, &mut files);
            });
        }
        let font = letters.strong(CARD_NAME_SIZE);
        assert_ne!(font.family, egui::FontFamily::Proportional, "loaded");
        // Cocoons and the like stand on no card.
        let makers = catalogs.units.archetypes();
        let makers = makers.filter_map(|kind| catalog.archetype(kind.unit_type_id));
        let offered: Vec<_> = makers
            .flat_map(|maker| {
                [
                    &maker.trains,
                    &maker.raises,
                    &maker.morphs,
                    &maker.larva_products,
                    &maker.warps,
                ]
            })
            .flatten()
            .copied()
            .collect();
        let hangars = catalogs.units.archetypes().filter_map(|kind| {
            let hangar = catalog.archetype(kind.unit_type_id)?.hangar?;
            Some(hangar.member)
        });
        let offered: BTreeSet<_> = hangars.chain(offered).collect();
        assert!(offered.len() > 50, "{offered:?}");
        let units = catalogs.units.archetypes().filter_map(|kind| {
            let id = kind.unit_type_id;
            let made = catalog.archetype(id).filter(|_| offered.contains(&id))?;
            Some((made.label.clone(), made.short.clone(), true))
        });
        let upgrades = catalogs.upgrades.upgrades().filter_map(|kind| {
            let made = catalog.upgrade(kind.upgrade_id)?;
            Some((made.label.clone(), made.short.clone(), false))
        });
        let casts = catalog.cast_ids().filter_map(|id| {
            let cast = catalog.cast(id)?;
            Some((cast.name.clone(), String::new(), false))
        });
        let modes = catalog.mode_ids().filter_map(|id| catalog.mode(id));
        let modes = modes
            .flat_map(|mode| [mode.enter.clone(), mode.leave.clone()])
            .map(|name| (name, String::new(), false));
        let toggles = catalog
            .autocast_keys()
            .filter_map(|key| catalog.autocast_toggle(key))
            .flat_map(|toggle| [toggle.enable.clone(), toggle.disable.clone()]);
        let model = HudModel::default();
        let creep = [false, true]
            .map(|on| label_text(CardLabel::CreepGeneration { on }, &model).to_owned());
        let commands = toggles
            .chain(creep)
            .map(|name| (name, String::new(), false));
        let shown: Vec<_> = units
            .chain(upgrades)
            .chain(casts)
            .chain(modes)
            .chain(commands)
            .collect();
        let _ = context.run(egui::RawInput::default(), |context| {
            let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(838.0, 172.0));
            let card = PanelRooms::of(area).card;
            let width = (card.width() + CARD_GAP) / CARD_COLUMNS as f32 - CARD_GAP;
            let art = HudArt {
                fonts: &letters,
                pictures: None,
            };
            for (name, short_name, pictured) in &shown {
                let text = SlotText {
                    name: name.clone(),
                    short_name: short_name.clone(),
                    ..SlotText::default()
                };
                let laid = context.fonts(|fonts| slot_name(fonts, &text, width, *pictured, &art));
                if !is_whole(&laid) {
                    cut.push(format!("{name} / {short_name}"));
                }
            }
        });
        assert!(cut.is_empty(), "{cut:#?}");
        let slugs = |slug: &String| catalogs.units.get_by_slug(slug).is_some();
        let stray: Vec<_> = names.units.keys().filter(|slug| !slugs(slug)).collect();
        assert!(stray.is_empty(), "no such identity: {stray:?}");
    }

    /// The tooltip of every cast and research lies whole in the window and above the panel, also over
    /// the card's last button, at the smallest and the usual window.
    #[test]
    fn every_sentence_fits_above_the_panel_of_a_small_and_a_large_window() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let words = CardWords::read(&assets).expect("invariant: the words ship");
        let mut model = HudModel::default();
        model.catalog = CommandCatalog::build(&catalogs.units, &catalogs.upgrades, |_| None);
        model
            .catalog
            .describe(&words, &catalogs.units, &catalogs.upgrades);
        let casts = model.catalog.cast_ids().map(CardLabel::Cast);
        let upgrades = catalogs.upgrades.upgrades();
        let labels: Vec<_> = casts
            .chain(upgrades.map(|upgrade| CardLabel::Upgrade(upgrade.upgrade_id)))
            .collect();
        assert!(labels.len() > 100, "{}", labels.len());
        let mut files = HudFontFiles::read(&assets).expect("invariant: the letters ship");
        for size in [egui::vec2(1280.0, 720.0), egui::vec2(1920.0, 1080.0)] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
            let above = screen.bottom() - COMMAND_PANEL_HEIGHT;
            for &label in &labels {
                let context = egui::Context::default();
                context.style_mut(|style| style.interaction.tooltip_delay = 0.0);
                let mut letters = HudFonts::default();
                let rect = Rect::from_min_size(
                    egui::pos2(screen.right() - 80.0, above + 60.0),
                    egui::vec2(76.0, 40.0),
                );
                let text = SlotText {
                    caption: "T  A long name of an ability".into(),
                    tooltip: "Requires Cathedral of Night\n100 energy, 14 s cooldown".into(),
                    ..SlotText::default()
                };
                let slot = CardSlot {
                    label,
                    ..slot(true)
                };
                let mut shapes = Vec::new();
                for pass in 0..6 {
                    let input = egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(f64::from(pass)),
                        events: if pass < 2 {
                            vec![egui::Event::PointerMoved(rect.center())]
                        } else {
                            Vec::new()
                        },
                        ..egui::RawInput::default()
                    };
                    let output = context.run(input, |context| {
                        letters.load(context, &mut files);
                        egui::CentralPanel::default().show(context, |ui| {
                            let art = HudArt {
                                fonts: &letters,
                                pictures: None,
                            };
                            let shown = (&slot, &text);
                            draw_slot(ui, rect, shown, CommandMode::Normal, &model, &art);
                        });
                    });
                    shapes = output.shapes;
                }
                let says = sentence(label, &model);
                let drawn = shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == says => {
                        let whole = Rect::from_min_size(text.pos, text.galley.size());
                        Some((whole, shape.clip_rect))
                    }
                    _ => None,
                });
                assert!(drawn.is_some(), "not shown: {says}");
                let Some((whole, clip)) = drawn else {
                    continue;
                };
                assert!(screen.contains_rect(whole), "{whole:?} of {size:?}: {says}");
                assert!(clip.expand(1.0).contains_rect(whole), "cut: {says}");
                assert!(whole.bottom() <= above, "over the panel: {says}");
            }
        }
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
