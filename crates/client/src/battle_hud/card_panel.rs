//! Draws the command card: its buttons, their pictures, words and states.
//!
//! # Responsibility
//! [`draw_card`] lays the card's entries out in their fixed places and returns nothing: what was
//! clicked goes into the [`HudIntent`], and where each button stands into the [`HudGeometry`].
//! [`fitted_name`] also serves the queue, whose names have as little room.
//!
//! # How it fits
//! The card itself, which entries it has and why one is locked, is [`card`](super::card)'s. A
//! button that makes something shows the still of what it makes
//! ([`HudPictures`](crate::hud_pictures::HudPictures)); any other button is lettered. Its states:
//!
//! | state | look |
//! |---|---|
//! | normal | a raised plate |
//! | pointed at | a brighter plate and edge |
//! | pressed | a dark plate, its words one point lower |
//! | armed | an accent edge on a warm plate |
//! | unaffordable | a dimmed picture, the missing price in red |
//! | locked | a flat dark plate, grey words, the picture in the shade |
//! | autocast on | an accent edge and right corners |
//!
//! # Invariants
//! - No text is formatted here: every string is cached in the card.
//! - A locked button takes no click and still says why in its tooltip.

use std::sync::Arc;

use bevy_egui::egui::{self, Color32, Rect, Stroke};
use sim_types::snapshot::PlayerStatusView;

use super::actions::HudIntent;
use super::card::{product_of, CardAction, CardSlot, SlotText, FIXED_SLOTS};
use super::look::{self, HudArt};
use super::model::HudModel;
use super::panels::{visible, CommandSurfaces};
use super::HudGeometry;
use crate::battle_input::command_mode::CommandMode;

/// Positions on one row of the command card.
pub(super) const CARD_COLUMNS: usize = 5;

/// Rows of the command card, counting the row of Stop and Hold.
const CARD_ROWS: usize = 4;

/// Gap between two command card buttons, in egui points.
pub(super) const CARD_GAP: f32 = 3.0;

/// Text size of a command card button's name, in egui points.
pub(super) const CARD_NAME_SIZE: f32 = 13.5;

/// The smaller sizes tried in turn, in egui points, for a name that does not fit its button whole.
pub(super) const TIGHT_NAME_SIZES: [f32; 4] = [12.5, 11.5, 10.5, 9.5];

/// Text size of a command card button's price, in egui points.
pub(super) const CARD_PRICE_SIZE: f32 = 12.0;

/// Most lines a command card button's name takes, which leaves a line for the price.
pub(super) const CARD_NAME_ROWS: usize = 2;

/// How far a name's box may reach over its room: the empty foot of its last line.
const LINE_SLACK: f32 = 3.0;

/// Gap between a command card button's edge and its text, in egui points.
pub(super) const CARD_PADDING: egui::Vec2 = egui::vec2(5.0, 2.0);

/// What the state of a button does to its look.
struct Face {
    plate: [Color32; 2],
    edge: Stroke,
    name: Color32,
    picture: Color32,
    /// How far the words are pressed in, in egui points.
    sunk: f32,
}

impl Face {
    fn of(slot: &CardSlot, response: &egui::Response, armed: bool, affordable: bool) -> Self {
        let rgb = Color32::from_rgb;
        if !slot.enabled {
            return Self {
                plate: [rgb(23, 26, 29), rgb(19, 22, 25)],
                edge: Stroke::new(1.0_f32, rgb(44, 50, 54)),
                name: look::LOCKED,
                picture: Color32::from_gray(74),
                sunk: 0.0,
            };
        }
        let mut face = Self {
            plate: [rgb(58, 66, 73), rgb(33, 39, 45)],
            edge: Stroke::new(1.0_f32, rgb(96, 108, 115)),
            name: look::BRIGHT,
            picture: if affordable {
                Color32::WHITE
            } else {
                Color32::from_gray(150)
            },
            sunk: 0.0,
        };
        if armed {
            face.plate = [rgb(96, 76, 40), rgb(56, 44, 26)];
            face.edge = Stroke::new(1.5_f32, look::ACCENT);
        }
        if response.is_pointer_button_down_on() {
            face.plate = [rgb(24, 28, 32), rgb(38, 45, 51)];
            face.sunk = 1.0;
        } else if response.hovered() {
            face.plate = face
                .plate
                .map(|color| color.lerp_to_gamma(Color32::WHITE, 0.13));
            if !armed {
                face.edge = Stroke::new(1.0_f32, rgb(190, 204, 210));
            }
        }
        face
    }
}

/// One button of the card, in `rect`: its key and name, below them its price, each part in its
/// resource's colour or in red where the bank falls short, and at its right end the picture of what
/// it makes. Returns what clicking it does: a left click its action, a right click its secondary
/// action (an autocast switch, plan `2026-12-07-autocast-toggle` D-8). A disabled button reports
/// neither.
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
    let still = product.and_then(|unit| art.pictures?.still(unit));
    if let Some(still) = still {
        let inside = rect.shrink(1.5);
        let side = inside.height();
        let left = inside.right() - side - 1.0;
        let square = Rect::from_min_size(egui::pos2(left, inside.top()), egui::Vec2::splat(side));
        look::picture_fading(&painter, square, still, face.picture);
    }
    let edge = if slot.autocast == Some(true) {
        Stroke::new(1.0_f32, look::ACCENT)
    } else {
        face.edge
    };
    look::outline(&painter, rect.shrink(0.5), look::CUT, edge);
    if slot.autocast == Some(true) {
        autocast_corners(&painter, rect);
    }
    draw_slot_text(ui, rect, (slot, text), &face, bank, art);

    let words = |ui: &mut egui::Ui| {
        let made = product.and_then(|unit| model.catalog.archetype(unit));
        let summary = made.map_or("", |made| made.summary.as_str());
        look::tooltip(ui, art, &text.caption, [text.tooltip.as_str(), summary]);
    };
    let response = response.on_hover_ui(words).on_disabled_hover_ui(words);
    let action = slot_click(&response, slot);
    (response, action)
}

/// The mark of an autocast that is on: a triangle in both right corners, clear of the key and the
/// price.
fn autocast_corners(painter: &egui::Painter, rect: Rect) {
    const SIDE: f32 = 9.0;
    for (corner, inward) in [
        (rect.right_top(), egui::vec2(-1.0, 1.0)),
        (rect.right_bottom(), egui::vec2(-1.0, -1.0)),
    ] {
        let along = |x: f32, y: f32| corner + egui::vec2(x * inward.x, y * inward.y);
        painter.add(egui::Shape::convex_polygon(
            vec![
                along(look::CUT, 0.0),
                along(look::CUT + SIDE, 0.0),
                along(0.0, look::CUT + SIDE),
                along(0.0, look::CUT),
            ],
            look::ACCENT,
            Stroke::NONE,
        ));
    }
}

/// Lays `text` out in `room`, in at most [`CARD_NAME_ROWS`] rows and the largest of its own size and
/// [`TIGHT_NAME_SIZES`] that shows it whole and breaks no word; where none does, in the smallest,
/// cut at its end. The first `accented` bytes keep the accent colour whatever the text is painted in.
pub(super) fn fitted_name(
    fonts: &egui::text::Fonts,
    (text, accented): (&str, usize),
    font: &egui::FontId,
    room: egui::Vec2,
) -> Arc<egui::Galley> {
    let lay = |size: f32| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = room.x;
        job.wrap.max_rows = CARD_NAME_ROWS;
        let (key, rest) = text.split_at(accented);
        for (part, color) in [(key, look::ACCENT), (rest, Color32::PLACEHOLDER)] {
            if !part.is_empty() {
                let font = egui::FontId::new(size, font.family.clone());
                job.append(part, 0.0, egui::TextFormat::simple(font, color));
            }
        }
        fonts.layout_job(job)
    };
    let mut name = lay(font.size);
    for smaller in TIGHT_NAME_SIZES
        .into_iter()
        .filter(|&tight| tight < font.size)
    {
        if is_whole(&name) && name.size().y <= room.y + LINE_SLACK {
            break;
        }
        name = lay(smaller);
    }
    name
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

/// Paints the words of a card button over it: the name with its key first, and the price.
fn draw_slot_text(
    ui: &egui::Ui,
    rect: Rect,
    (slot, text): (&CardSlot, &SlotText),
    face: &Face,
    bank: &PlayerStatusView,
    art: &HudArt<'_>,
) {
    let painter = ui.painter();
    let room = rect
        .shrink2(CARD_PADDING)
        .translate(egui::vec2(0.0, face.sunk));
    let font = art.fonts.strong(CARD_NAME_SIZE);
    // A price takes the button's last line, and the name's lines must end above it.
    let height = if slot.price.is_some() {
        room.height() - CARD_PRICE_SIZE
    } else {
        room.height()
    };
    let space = egui::vec2(room.width(), height);
    // The key stands first in the caption, and in the accent it is found at a glance.
    let fitted = |words: &str| {
        let key = if slot.enabled {
            words.find(' ').unwrap_or(0)
        } else {
            0
        };
        ui.fonts(|fonts| fitted_name(fonts, (words, key), &font, space))
    };
    let mut name = fitted(&text.caption);
    if name.elided && !text.short_caption.is_empty() {
        name = fitted(&text.short_caption);
    }
    look::lettered(painter, room.min, name, face.name);
    let Some(price) = slot.price else {
        return;
    };
    let mut left = room.left_bottom();
    for (words, cost, held, color) in [
        (&text.minerals, price.minerals, bank.minerals, look::MINERAL),
        (&text.gas, price.gas, bank.gas, look::GAS),
    ] {
        if cost == 0 {
            continue;
        }
        let color = match (slot.enabled, held < cost) {
            (true, true) => look::REFUSAL,
            (true, false) => color,
            (false, _) => color.lerp_to_gamma(Color32::from_gray(50), 0.55),
        };
        let font = art.fonts.strong(CARD_PRICE_SIZE);
        let place = (left, egui::Align2::LEFT_BOTTOM);
        let drawn = look::line(painter, place, words, font, color);
        left.x = drawn.right() + 6.0;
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

/// Draws the card as a grid: three rows of positions, then Stop, Hold, Build and the Cancels. A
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

/// An empty place of the card.
fn socket(painter: &egui::Painter, rect: Rect) {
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
    use crate::battle_hud::look::{HudFontFiles, HudFonts};
    use crate::battle_hud::panels::PanelRooms;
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

    /// Every name the card or the queue can show is whole at 1024 points, the smallest width the
    /// game is laid out for: "Force-..." does not say which unit it is.
    #[test]
    #[expect(clippy::cast_precision_loss, reason = "a small constant")]
    fn every_catalog_name_fits_a_card_button_of_a_small_window() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let context = egui::Context::default();
        let mut cut = Vec::new();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut files = HudFontFiles::read(&assets).expect("invariant: the letters ship");
        let mut letters = HudFonts::default();
        for _ in 0..2 {
            let _ = context.run(egui::RawInput::default(), |context| {
                letters.load(context, &mut files);
            });
        }
        let font = letters.strong(CARD_NAME_SIZE);
        assert_ne!(font.family, egui::FontFamily::Proportional, "loaded");
        let _ = context.run(egui::RawInput::default(), |context| {
            let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(838.0, 172.0));
            let card = PanelRooms::of(area).card;
            let width =
                (card.width() + CARD_GAP) / CARD_COLUMNS as f32 - CARD_GAP - 2.0 * CARD_PADDING.x;
            let units = catalogs.units.archetypes().map(|kind| &kind.display_name);
            let upgrades = catalogs.upgrades.upgrades().map(|kind| &kind.display_name);
            for name in units.chain(upgrades) {
                let caption = format!("Q  {name}");
                let name = context.fonts(|fonts| {
                    fitted_name(fonts, (&caption, 1), &font, egui::vec2(width, 26.0))
                });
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
