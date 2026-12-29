//! The look of the HUD: its colours, letters and the shapes its surfaces are built from.
//!
//! # Responsibility
//! One place for every colour and measure the resource bar, the command panel and the messages
//! share, and for the painters of the parts they have in common: the metal plate, the sunken well,
//! the bar, the picture and the shaded face of a button. It knows nothing of units or orders.
//!
//! # How it fits
//! [`panels`](super::panels), [`selection_panel`](super::selection_panel) and
//! [`card_panel`](super::card_panel) decide what stands where and call these. Lengths are egui
//! points. The letters are Barlow Semi Condensed (SIL Open Font License,
//! `assets/fonts/barlow_semi_condensed/OFL.txt`), narrow enough for a unit's whole name on a button.
//!
//! # Invariants
//! - Nothing here reads input.
//! - Until egui has loaded the HUD's letters, on its first frame, its own stand in for them.
//! - Letters neither has, which only a player's name holds, are borrowed from this computer's fonts
//!   ([`borrowed_letters`](super::borrowed_letters)).

use std::path::Path;
use std::sync::Arc;

use bevy::prelude::{error, AppExit, EventWriter, Res, ResMut, Resource};
use bevy_egui::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use sim_types::PlayerId;

use super::borrowed_letters::{needs_shaping, Borrowing};
use crate::hud_pictures::{HudPictures, Picture};
use crate::player_presentation::PlayerPalette;
use crate::ResolvedAssetsRoot;

/// The letters of labels, prices and lines, and those of names, keys and numbers, beneath the assets
/// root.
const FONT_FILES: [&str; 2] = [
    "fonts/barlow_semi_condensed/BarlowSemiCondensed-Medium.ttf",
    "fonts/barlow_semi_condensed/BarlowSemiCondensed-SemiBold.ttf",
];

/// The bytes of the HUD's two font files, until egui takes them.
#[derive(Resource, Debug, Default)]
pub struct HudFontFiles(Option<[Vec<u8>; 2]>);

impl HudFontFiles {
    /// Reads both files beneath `assets_root`.
    ///
    /// # Errors
    /// The first file that cannot be read.
    pub fn read(assets_root: &Path) -> std::io::Result<Self> {
        let [text, strong] = FONT_FILES.map(|file| std::fs::read(assets_root.join(file)));
        Ok(Self(Some([text?, strong?])))
    }
}

/// Reads the HUD's letters at the start, or says why it cannot and ends the app with an error.
pub fn read_hud_fonts(
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    mut files: ResMut<'_, HudFontFiles>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match HudFontFiles::read(root.as_path()) {
        Ok(read) => *files = read,
        Err(error) => {
            error!("The HUD's letters ({FONT_FILES:?}) cannot be read: {error}");
            exit.send(AppExit::error());
        }
    }
}

/// Ordinary words.
pub const TEXT: Color32 = Color32::from_rgb(214, 221, 224);
/// Names and numbers.
pub const BRIGHT: Color32 = Color32::from_rgb(244, 246, 244);
/// Words that matter less.
pub const MUTED: Color32 = Color32::from_rgb(146, 158, 164);
/// Words and prices of a button that cannot be used.
pub const LOCKED: Color32 = Color32::from_rgb(104, 113, 118);
/// The one accent: keys, the armed command, the focused kind.
pub const ACCENT: Color32 = Color32::from_rgb(240, 194, 104);
/// The bank's minerals, and a price in them.
pub const MINERAL: Color32 = Color32::from_rgb(120, 205, 255);
/// The bank's gas, and a price in it.
pub const GAS: Color32 = Color32::from_rgb(125, 225, 130);
/// Health above two thirds, above one third and below.
pub const HEALTH: [Color32; 3] = [
    Color32::from_rgb(78, 176, 88),
    Color32::from_rgb(214, 170, 62),
    Color32::from_rgb(210, 76, 58),
];
/// Fill of the shield bar.
pub const SHIELD: Color32 = Color32::from_rgb(74, 146, 222);
/// Fill of the energy bar.
pub const ENERGY: Color32 = Color32::from_rgb(166, 104, 210);
/// Fill of a bar that shows work in progress.
pub const PROGRESS: Color32 = Color32::from_rgb(196, 148, 62);
/// Fill of a bar that stands still.
pub const STANDING: Color32 = Color32::from_gray(105);
/// A warning about a selected structure.
pub const WARNING: Color32 = Color32::from_rgb(255, 170, 60);
/// A refusal, a price the bank cannot pay and a full supply.
pub const REFUSAL: Color32 = Color32::from_rgb(255, 132, 112);

/// How far the plate is darkened.
const PLATE_TINT: Color32 = Color32::from_rgb(118, 122, 128);
/// Points one tile of the plate's texture covers.
const PLATE_POINTS: f32 = 288.0;
/// What shows where the plate's texture is not loaded yet.
const PLATE_FLAT: Color32 = Color32::from_rgb(31, 35, 39);
/// Floor of a well.
pub const WELL: Color32 = Color32::from_rgba_premultiplied(6, 8, 11, 214);
/// Edge that catches the light.
pub const EDGE_LIT: Color32 = Color32::from_rgb(98, 111, 118);
/// The bright line of the rim between metal and world.
pub const RIM: Color32 = Color32::from_rgb(132, 122, 98);
/// Edge in the shade.
pub const EDGE_SHADE: Color32 = Color32::from_rgb(7, 9, 11);

/// Plate of an armed command and of the picked one of several, top and bottom.
pub const CHOSEN_PLATE: [Color32; 2] = [
    Color32::from_rgb(140, 106, 46),
    Color32::from_rgb(66, 51, 28),
];

/// How much of a well's and a button's corners is cut off.
pub const CUT: f32 = 5.0;

/// The two families of the HUD's letters.
#[derive(Resource, Debug)]
pub struct HudFonts {
    text: egui::FontFamily,
    strong: egui::FontFamily,
    ready: bool,
    /// Everything egui was given, once the HUD's letters are among it.
    given: Option<egui::FontDefinitions>,
    borrowing: Borrowing,
    /// Whether egui takes up borrowed letters on its next frame.
    grown: bool,
}

impl Default for HudFonts {
    fn default() -> Self {
        Self {
            text: egui::FontFamily::Proportional,
            strong: egui::FontFamily::Proportional,
            ready: false,
            given: None,
            borrowing: Borrowing::default(),
            grown: false,
        }
    }
}

impl HudFonts {
    /// Hands `files` to `ctx` when they are there, and takes the letters up once egui has them.
    /// Hands over borrowed letters too. Returns whether what egui has changed since the last call.
    pub fn load(&mut self, ctx: &egui::Context, files: &mut HudFontFiles) -> bool {
        if self.ready {
            let grown = std::mem::take(&mut self.grown);
            self.lend(ctx);
            return grown;
        }
        let families = ["hud-text", "hud-strong"].map(|name| egui::FontFamily::Name(name.into()));
        if let Some(read) = files.0.take() {
            let mut fonts = egui::FontDefinitions::default();
            // A player's name may hold letters the HUD's own lack; egui's then stand in for them.
            let others = fonts.families.get(&egui::FontFamily::Proportional).cloned();
            for (family, bytes) in families.iter().zip(read) {
                let name = family.to_string();
                let data = egui::FontData::from_owned(bytes);
                fonts.font_data.insert(name.clone(), Arc::new(data));
                let mut order = vec![name];
                order.extend(others.iter().flatten().cloned());
                fonts.families.insert(family.clone(), order);
            }
            ctx.set_fonts(fonts.clone());
            self.given = Some(fonts);
            return false;
        }
        let known = ctx.fonts(egui::text::Fonts::families);
        if families.iter().any(|family| !known.contains(family)) {
            return false;
        }
        [self.text, self.strong] = families;
        self.ready = true;
        true
    }

    /// Hands the letters a search has found to `ctx`, which has them from its next frame on.
    fn lend(&mut self, ctx: &egui::Context) {
        let found = self.borrowing.take_found();
        let Some(given) = self.given.as_mut().filter(|_| !found.is_empty()) else {
            return;
        };
        for font in found {
            let name = format!("borrowed-{}", given.font_data.len());
            given.font_data.insert(name.clone(), Arc::new(font));
            for family in [&self.text, &self.strong] {
                let order = given.families.entry(family.clone()).or_default();
                order.push(name.clone());
            }
        }
        ctx.set_fonts(given.clone());
        self.grown = true;
    }

    /// Whether `letter` can be drawn so that it can be read.
    #[must_use]
    pub fn draws(&self, ctx: &egui::Context, letter: char) -> bool {
        // The two families have the same letters, and every size has.
        let font = self.text(super::forms::LINE_SIZE);
        let mut bytes = [0; 4];
        let letter_text: &str = letter.encode_utf8(&mut bytes);
        letter.is_whitespace()
            || (!needs_shaping(letter) && ctx.fonts(|fonts| fonts.has_glyphs(&font, letter_text)))
    }

    /// Looks on this computer for the letters of `text` that cannot be drawn, each once. What is
    /// found can be drawn some frames later.
    pub fn seek(&mut self, ctx: &egui::Context, text: &str) {
        if !self.ready || self.grown || text.chars().all(|letter| self.draws(ctx, letter)) {
            return;
        }
        let missing: Vec<char> = text
            .chars()
            .filter(|&letter| !needs_shaping(letter) && !self.draws(ctx, letter))
            .collect();
        self.borrowing.seek(missing.into_iter());
    }

    /// Whether `text` has letters that cannot be drawn although they were looked for.
    #[must_use]
    pub fn lacks(&self, ctx: &egui::Context, text: &str) -> bool {
        let settled = self.ready && !self.grown && !self.borrowing.is_on();
        settled
            && text.chars().any(|letter| {
                (needs_shaping(letter) || self.borrowing.has_asked(letter))
                    && !self.draws(ctx, letter)
            })
    }

    /// Letters of labels, prices and lines, `size` points high.
    #[must_use]
    pub fn text(&self, size: f32) -> egui::FontId {
        egui::FontId::new(size, self.text.clone())
    }

    /// Letters of names, keys and numbers, `size` points high.
    #[must_use]
    pub fn strong(&self, size: f32) -> egui::FontId {
        egui::FontId::new(size, self.strong.clone())
    }
}

/// The colour of `owner` for words about them.
#[must_use]
pub fn owner_color(palette: Option<&PlayerPalette>, owner: PlayerId) -> Color32 {
    let style = palette.and_then(|palette| palette.resolve(owner).ok());
    style.map_or(TEXT, |style| style.ui)
}

/// What the painters of the HUD draw with.
#[derive(Clone, Copy)]
pub struct HudArt<'a> {
    /// The letters.
    pub fonts: &'a HudFonts,
    /// The pictures, where the battle has them.
    pub pictures: Option<&'a HudPictures>,
}

/// The corners of `rect` with `cut` points taken off each, clockwise from the top left.
fn chamfered(rect: Rect, cut: f32) -> Vec<Pos2> {
    let Rect { min, max } = rect;
    vec![
        egui::pos2(min.x + cut, min.y),
        egui::pos2(max.x - cut, min.y),
        egui::pos2(max.x, min.y + cut),
        egui::pos2(max.x, max.y - cut),
        egui::pos2(max.x - cut, max.y),
        egui::pos2(min.x + cut, max.y),
        egui::pos2(min.x, max.y - cut),
        egui::pos2(min.x, min.y + cut),
    ]
}

/// An outline of `rect` with cut corners.
pub fn outline(painter: &egui::Painter, rect: Rect, cut: f32, stroke: impl Into<Stroke>) {
    painter.add(outline_shape(rect, cut, stroke));
}

/// [`outline`] as a shape.
pub fn outline_shape(rect: Rect, cut: f32, stroke: impl Into<Stroke>) -> egui::Shape {
    egui::Shape::closed_line(chamfered(rect, cut), stroke.into())
}

/// `rect` with cut corners, shaded from `top` to `bottom`.
pub fn shaded(painter: &egui::Painter, rect: Rect, cut: f32, [top, bottom]: [Color32; 2]) {
    let mut mesh = egui::Mesh::default();
    let shade = |y: f32| {
        let share = (y - rect.top()) / rect.height().max(1.0);
        top.lerp_to_gamma(bottom, share)
    };
    for corner in chamfered(rect, cut) {
        mesh.colored_vertex(corner, shade(corner.y));
    }
    for corner in 1..7 {
        mesh.add_triangle(0, corner, corner + 1);
    }
    painter.add(mesh);
}

/// The metal the bars and the panel are cut from.
pub fn plate(painter: &egui::Painter, rect: Rect, art: &HudArt<'_>) {
    painter.add(plate_shape(rect, art));
}

/// [`plate`] as a shape, for a surface whose size is known only once its content is laid out.
pub fn plate_shape(rect: Rect, art: &HudArt<'_>) -> egui::Shape {
    let flat = egui::Shape::rect_filled(rect, 0.0, PLATE_FLAT);
    let Some(metal) = art.pictures.and_then(HudPictures::plate) else {
        return flat;
    };
    // In window points, so that the metal of the bar and of the panel is one sheet.
    let tile = |at: Pos2| egui::pos2(at.x / PLATE_POINTS, at.y / PLATE_POINTS);
    let uv = Rect::from_min_max(tile(rect.min), tile(rect.max));
    let image = egui::Shape::image(metal.texture, rect, uv, PLATE_TINT);
    egui::Shape::Vec(vec![flat, image])
}

/// The rim between the metal and the world, along `rect`'s top or bottom.
pub fn rim(painter: &egui::Painter, rect: Rect, at_top: bool) {
    let (edge, inward) = if at_top {
        (rect.top(), 1.0)
    } else {
        (rect.bottom(), -1.0)
    };
    for (step, color) in [
        (0.5, EDGE_SHADE),
        (1.5, RIM),
        (2.5, Color32::from_rgb(58, 56, 50)),
        (3.5, EDGE_SHADE),
    ] {
        painter.hline(
            rect.x_range(),
            edge + inward * step,
            Stroke::new(1.0_f32, color),
        );
    }
}

/// A sunken well with a dark floor.
pub fn well(painter: &egui::Painter, rect: Rect) {
    painter.add(egui::Shape::convex_polygon(
        chamfered(rect, CUT),
        WELL,
        Stroke::NONE,
    ));
    well_edge(painter, rect);
}

/// The edge of a well: in the shade above, lit below.
pub fn well_edge(painter: &egui::Painter, rect: Rect) {
    outline(
        painter,
        rect.expand(0.5),
        CUT,
        Stroke::new(1.0_f32, EDGE_LIT),
    );
    outline(
        painter,
        rect.shrink(0.5),
        CUT,
        Stroke::new(1.0_f32, EDGE_SHADE),
    );
}

/// A frame around the image in `rect` that covers none of it.
pub fn frame(painter: &egui::Painter, rect: Rect) {
    for (outside, color) in [(0.5, EDGE_SHADE), (1.5, EDGE_LIT)] {
        outline(
            painter,
            rect.expand(outside),
            0.0,
            Stroke::new(1.0_f32, color),
        );
    }
}

/// `picture` in `rect`, tinted.
pub fn picture(painter: &egui::Painter, rect: Rect, picture: Picture, tint: Color32) {
    painter.image(picture.texture, rect, picture.uv, tint);
}

/// The darkened foot of a picture, on which its name is read. It fades in over the few points above
/// `rect`.
pub fn foot(painter: &egui::Painter, rect: Rect) {
    const FADE: f32 = 7.0;
    let mut mesh = egui::Mesh::default();
    for (y, alpha) in [
        (rect.top() - FADE, 0),
        (rect.top() + 2.0, 175),
        (rect.bottom(), 205),
    ] {
        for x in [rect.left(), rect.right()] {
            mesh.colored_vertex(egui::pos2(x, y), Color32::from_black_alpha(alpha));
        }
    }
    for left in [0, 2] {
        mesh.add_triangle(left, left + 1, left + 2);
        mesh.add_triangle(left + 1, left + 2, left + 3);
    }
    painter.add(mesh);
}

/// The colour of a health bar that is `share` full.
#[must_use]
pub fn health_color(share: f32) -> Color32 {
    if share > 2.0 / 3.0 {
        HEALTH[0]
    } else if share > 1.0 / 3.0 {
        HEALTH[1]
    } else {
        HEALTH[2]
    }
}

/// A bar `share` full.
pub fn bar(painter: &egui::Painter, rect: Rect, share: f32, color: Color32) {
    painter.rect_filled(rect, 1.0, EDGE_SHADE);
    let inside = rect.shrink(1.0);
    painter.rect_filled(inside, 0.0, color.gamma_multiply(0.22));
    let width = inside.width() * share.clamp(0.0, 1.0);
    let full = Rect::from_min_size(inside.min, egui::vec2(width, inside.height()));
    if full.is_positive() {
        let bright = color.lerp_to_gamma(Color32::WHITE, 0.22);
        let dark = color.lerp_to_gamma(Color32::BLACK, 0.28);
        shaded(painter, full, 0.0, [bright, dark]);
    }
}

/// `galley` at `at`, on a shadow that keeps it readable over a picture; `color` is that of the parts
/// laid out without one. Returns its box.
#[expect(
    clippy::must_use_candidate,
    reason = "it draws; its box is a by-product"
)]
pub fn lettered(
    painter: &egui::Painter,
    at: Pos2,
    galley: Arc<egui::Galley>,
    color: Color32,
) -> Rect {
    let shadow = Color32::from_black_alpha(220);
    let rect = Rect::from_min_size(at, galley.size());
    painter.galley_with_override_text_color(at + Vec2::splat(1.0), galley.clone(), shadow);
    painter.galley(at, galley, color);
    rect
}

/// One line of `text`, placed by `anchor` at `at`, with a shadow. Returns its box.
#[expect(
    clippy::must_use_candidate,
    reason = "it draws; its box is a by-product"
)]
pub fn line(
    painter: &egui::Painter,
    (at, anchor): (Pos2, egui::Align2),
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> Rect {
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let rect = anchor.anchor_size(at, galley.size());
    lettered(painter, rect.min, galley, color)
}

/// A thin bar without a rim: a grid square's health or shield.
pub fn strip(painter: &egui::Painter, rect: Rect, share: f32, color: Color32) {
    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(230));
    let width = rect.width() * share.clamp(0.0, 1.0);
    let inside = Rect::from_min_size(rect.min, egui::vec2(width, rect.height() - 1.0));
    painter.rect_filled(inside, 0.0, color);
}

/// Senses clicks on `rect`, unless it is not `enabled`; it can be pointed at either way. The
/// surface around it neither grows nor moves for it.
pub fn pressable(ui: &mut egui::Ui, rect: Rect, enabled: bool) -> egui::Response {
    let mut place = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if !enabled {
        place.disable();
    }
    let response = place.allocate_rect(rect, egui::Sense::click());
    if response.clicked() {
        ui.data_mut(|data| data.insert_temp(press_note(), true));
    }
    response
}

/// Where [`pressable`] notes a press for [`take_press`].
fn press_note() -> egui::Id {
    egui::Id::new("look_pressed")
}

/// Whether something [`pressable`] was pressed since this was last asked. Every button of the match and
/// of the start screen is, so their sound needs no other place.
#[must_use]
pub fn take_press(ctx: &egui::Context) -> bool {
    let note = ctx.data_mut(|data| data.remove_temp::<bool>(press_note()));
    note.unwrap_or(false)
}

/// Greatest width of a tooltip's words, in egui points.
const TOOLTIP_WIDTH: f32 = 380.0;

/// Shows the words of `widget`'s tooltip while it is pointed at, enabled or not: a title, then
/// `lines`, of which the empty ones are left out. It stands above the panel the widget is in, whose
/// upper edge is at `above`, so that it covers none of the widget's neighbours.
pub fn tooltip<'a>(
    mut widget: egui::Response,
    above: f32,
    art: &HudArt<'_>,
    title: &str,
    lines: impl IntoIterator<Item = &'a str>,
) {
    if !widget
        .ctx
        .rect_contains_pointer(widget.layer_id, widget.rect)
    {
        return;
    }
    // egui puts a tooltip below its widget's rectangle, or above it where there is no room below.
    // To it the widget is as tall as its panel, whose foot is the window's.
    widget.rect.min.y = above;
    widget.rect.max.y = widget.ctx.screen_rect().bottom();
    if widget.enabled() {
        widget.on_hover_ui(|ui| tooltip_words(ui, art, title, lines));
    } else {
        widget.on_disabled_hover_ui(|ui| tooltip_words(ui, art, title, lines));
    }
}

/// Writes the words of a [`tooltip`].
fn tooltip_words<'a>(
    ui: &mut egui::Ui,
    art: &HudArt<'_>,
    title: &str,
    lines: impl IntoIterator<Item = &'a str>,
) {
    // egui offers a tooltip the width the last one of the same widget had, and a place of the card
    // is one widget on all its pages: after "Repair" a building's words would stand in its width.
    ui.set_max_width(TOOLTIP_WIDTH);
    let title = egui::RichText::new(title).font(art.fonts.strong(15.0));
    ui.label(title.color(BRIGHT));
    for line in lines.into_iter().filter(|line| !line.is_empty()) {
        let line = egui::RichText::new(line).font(art.fonts.text(13.0));
        ui.label(line.color(TEXT));
    }
}

/// How much a button stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// One of several.
    Plain,
    /// The picked one of several, or an armed command.
    Chosen,
    /// What most players press next on this screen.
    Main,
}

/// A plain lettered button in `rect`.
pub fn button(
    ui: &mut egui::Ui,
    rect: Rect,
    words: &str,
    enabled: bool,
    art: &HudArt<'_>,
) -> egui::Response {
    let response = pressable(ui, rect, enabled);
    let color = button_face(ui.painter(), rect, &response, Weight::Plain);
    let place = (rect.center(), egui::Align2::CENTER_CENTER);
    line(ui.painter(), place, words, art.fonts.strong(13.0), color);
    response
}

/// Paints the face of the button `response` stands for, and returns the colour of its words.
#[expect(
    clippy::must_use_candidate,
    reason = "it draws; the colour is a by-product"
)]
pub fn button_face(
    painter: &egui::Painter,
    rect: Rect,
    response: &egui::Response,
    weight: Weight,
) -> Color32 {
    let rgb = Color32::from_rgb;
    let held = response.is_pointer_button_down_on();
    let (plate, edge, color) = if response.enabled() {
        match (weight, held, response.hovered()) {
            (Weight::Plain, true, _) => ([rgb(24, 28, 32), rgb(38, 45, 51)], EDGE_LIT, BRIGHT),
            (Weight::Plain, _, true) => (
                [rgb(84, 92, 98), rgb(56, 63, 69)],
                rgb(190, 204, 210),
                BRIGHT,
            ),
            (Weight::Plain, ..) => ([rgb(58, 66, 73), rgb(33, 39, 45)], EDGE_LIT, TEXT),
            (Weight::Chosen, ..) => (CHOSEN_PLATE, ACCENT, BRIGHT),
            (Weight::Main, true, _) => ([rgb(150, 106, 34), rgb(178, 130, 50)], ACCENT, BRIGHT),
            (Weight::Main, _, true) => (
                [rgb(236, 184, 88), rgb(182, 130, 46)],
                rgb(255, 230, 170),
                Color32::WHITE,
            ),
            (Weight::Main, ..) => (
                [rgb(206, 154, 64), rgb(146, 101, 32)],
                ACCENT,
                Color32::WHITE,
            ),
        }
    } else {
        ([rgb(28, 32, 35); 2], rgb(48, 54, 58), LOCKED)
    };
    shaded(painter, rect, 4.0, plate);
    outline(painter, rect.shrink(0.5), 4.0, Stroke::new(1.0_f32, edge));
    color
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;

    /// A player's name is drawn in the HUD's letters, which are Latin only.
    #[test]
    fn letters_the_hud_lacks_are_borrowed() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut files = HudFontFiles::read(&assets).expect("invariant: the letters ship");
        let context = egui::Context::default();
        let mut letters = HudFonts::default();
        for _ in 0..2 {
            let _ = context.run(egui::RawInput::default(), |context| {
                letters.load(context, &mut files);
            });
        }
        assert!(letters.ready);
        for font in [letters.text(15.0), letters.strong(15.0)] {
            assert!(context.fonts(|fonts| fonts.has_glyphs(&font, "Zoë Жанна Ελένη")));
        }
    }
}
