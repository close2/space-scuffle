//! The parts the screens around a match are built from, in the look of the HUD.
//!
//! # Responsibility
//! [`Forms`] draws what the setup screen, the signs, the match menu, the loading screen and the
//! result window share: a sheet of metal with an edge, a titled well, buttons of three weights, a
//! card with a picture, and the words of each size. Colours and painters are [`look`]'s.
//!
//! # How it fits
//! A system takes [`ScreenDress`] and asks it for the [`Forms`] of its window. What is written on a
//! screen, in which order and what a press does stays with that screen.
//!
//! # Invariants
//! - Every control answers as an egui button does, by pointer and by keyboard.
//! - Lengths given to [`Forms`] are egui points of a window of 1280 × 720; it scales them.

use bevy::ecs::system::SystemParam;
use bevy::prelude::Res;
use bevy_egui::egui::{self, Color32, Rect, RichText, Stroke, Vec2};

use super::look::{self, HudArt, HudFonts, Weight};
use crate::hud_pictures::{HudPictures, Picture};

/// What the setup screen's backdrop comes to on average, measured in the window (sRGB). A program
/// that starts on that screen clears its window with it: the frames drawn before the screen is
/// there, until the interface's pipeline is compiled, look like its ground and not like a grey
/// window.
pub const MENU_GROUND: bevy::color::Color =
    bevy::color::Color::srgb(12.0 / 255.0, 14.0 / 255.0, 17.0 / 255.0);
/// Text size of a screen's title, in points.
pub const TITLE_SIZE: f32 = 28.0;
/// Text size of an address to read out, in points: the largest letters of its screen.
pub const ALOUD_SIZE: f32 = 32.0;
/// Text size of a well's title, in points.
pub const HEAD_SIZE: f32 = 17.0;
/// Text size of ordinary lines, in points.
pub const LINE_SIZE: f32 = 15.0;
/// Text size of a main button, in points.
const MAIN_SIZE: f32 = 20.0;
/// Text size of the other buttons, in points.
const BUTTON_SIZE: f32 = 16.0;
/// Room between a sheet's edge and its content, in points.
const SHEET_MARGIN: f32 = 16.0;
/// Room between a well's edge and its content, in points.
const WELL_MARGIN: f32 = 10.0;
/// Height of a card's foot, which holds its name, in points.
const CARD_FOOT: f32 = 24.0;
/// Light behind the picture of a card, at its top and at its foot.
const LIGHT: [Color32; 2] = [
    Color32::from_rgba_premultiplied(8, 14, 24, 40),
    Color32::from_rgba_premultiplied(34, 62, 100, 150),
];
/// Least the parts shrink with the window: ordinary lines are 11 points high then, about the smallest
/// that still reads well, and a window of 960 × 540, a laptop's at twice the scale, needs no less. A
/// sheet that fills 1280 × 720 to 560 points fits even when the title and task bars leave 480.
const SMALLEST_SCALE: f32 = 0.75;
/// Most the parts grow with the window.
const LARGEST_SCALE: f32 = 1.5;

/// Width of the bar of [`scrolled`] while the pointer is elsewhere, in egui points.
const SCROLL_BAR_WIDTH: f32 = 4.0;
/// Room [`scrolled`] leaves beside its content for the bar while there is one, in egui points.
const SCROLL_BAR_ROOM: f32 = 7.0;

/// What a system that draws one of the screens takes.
#[derive(SystemParam)]
pub struct ScreenDress<'w> {
    fonts: Res<'w, HudFonts>,
    pictures: Option<Res<'w, HudPictures>>,
}

impl ScreenDress<'_> {
    /// The parts at the size they have in the HUD, for what floats over a match.
    #[must_use]
    pub fn forms(&self) -> Forms<'_> {
        Forms::over_a_match(HudArt {
            fonts: &self.fonts,
            pictures: self.pictures.as_deref(),
        })
    }

    /// The parts for a screen that has the whole `window`, in egui points, to itself: they grow
    /// and shrink with it. In a window under three quarters of 1280 × 720 they shrink no further, so
    /// the screen has to scroll.
    #[must_use]
    pub fn forms_filling(&self, window: Vec2) -> Forms<'_> {
        Forms {
            scale: share_of(window).clamp(SMALLEST_SCALE, LARGEST_SCALE),
            ..self.forms()
        }
    }
}

/// How much of 1280 × 720 egui points `window` has, in the direction that has less.
fn share_of(window: Vec2) -> f32 {
    (window.x / 1280.0).min(window.y / 720.0)
}

/// A picture that stands for one of several, in its own proportions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    /// The picture.
    pub picture: Picture,
    /// Its width and height, in texels.
    pub size: Vec2,
}

/// The parts of a screen, at one size.
#[derive(Clone, Copy)]
pub struct Forms<'a> {
    art: HudArt<'a>,
    scale: f32,
}

impl<'a> Forms<'a> {
    /// The parts at the size of the HUD, drawn with `art`.
    #[must_use]
    pub const fn over_a_match(art: HudArt<'a>) -> Self {
        Self { art, scale: 1.0 }
    }

    /// The parts of the HUD's size, shrunk in a `window` under 1280 × 720 egui points as a screen's
    /// are: for what stands between the panels of the HUD, which keep their size and leave less room.
    #[must_use]
    pub fn shrunk_to(self, window: Vec2) -> Self {
        Self {
            scale: share_of(window).clamp(SMALLEST_SCALE, 1.0),
            ..self
        }
    }

    /// How large everything is, as a multiple of its size in a 1280 × 720 window.
    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// `points` of a 1280 × 720 window in this one.
    #[must_use]
    pub fn points(&self, points: f32) -> f32 {
        (points * self.scale).round()
    }

    /// Ordinary words, `size` points high.
    #[must_use]
    pub fn words(&self, text: impl Into<String>, size: f32, color: Color32) -> RichText {
        let font = self.art.fonts.text(self.points(size));
        RichText::new(text).font(font).color(color)
    }

    /// Titles, names and numbers, `size` points high.
    #[must_use]
    pub fn strong(&self, text: impl Into<String>, size: f32, color: Color32) -> RichText {
        let font = self.art.fonts.strong(self.points(size));
        RichText::new(text).font(font).color(color)
    }

    /// [`Self::strong`] as the format of a part of a row whose parts differ in size.
    #[must_use]
    pub fn strong_format(&self, size: f32, color: Color32) -> egui::TextFormat {
        egui::TextFormat {
            valign: egui::Align::Center,
            ..egui::TextFormat::simple(self.art.fonts.strong(self.points(size)), color)
        }
    }

    /// Gives egui's own widgets in `ui` the letters and colours of the HUD.
    pub fn dress(&self, ui: &mut egui::Ui) {
        let style = ui.style_mut();
        for (kind, font) in &mut style.text_styles {
            *font = match kind {
                egui::TextStyle::Heading => self.art.fonts.strong(self.points(TITLE_SIZE)),
                egui::TextStyle::Button => self.art.fonts.strong(self.points(BUTTON_SIZE)),
                _ => self.art.fonts.text(self.points(LINE_SIZE)),
            };
        }
        style.spacing.item_spacing = Vec2::splat(self.points(6.0));
        // Rows of a grid are at least this high. They shrink with their words, and larger words need no
        // more room than they take themselves.
        let least = egui::style::Spacing::default().interact_size;
        style.spacing.interact_size = least * self.scale.min(1.0);
        let visuals = &mut style.visuals;
        visuals.extreme_bg_color = Color32::from_rgb(4, 6, 8);
        visuals.selection.bg_fill = Color32::from_rgb(112, 84, 36);
        visuals.selection.stroke = Stroke::new(1.0_f32, look::ACCENT);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.fg_stroke.color = look::TEXT;
        widgets.inactive.fg_stroke.color = look::TEXT;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(70, 80, 86));
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, look::EDGE_LIT);
        widgets.active.fg_stroke.color = look::BRIGHT;
    }

    /// Covers the whole of `window` with metal in the shade, for a screen with no world behind it.
    pub fn backdrop(&self, painter: &egui::Painter, window: Rect) {
        look::plate(painter, window, &self.art);
        painter.rect_filled(window, 0.0, Color32::from_black_alpha(150));
    }

    /// `content` on a sheet of metal with an edge of `edge`, dressed.
    pub fn sheet<R>(
        &self,
        ui: &mut egui::Ui,
        edge: Color32,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let ground = ui.painter().add(egui::Shape::Noop);
        let shown = egui::Frame::NONE
            .inner_margin(self.points(SHEET_MARGIN))
            .show(ui, |ui| {
                self.dress(ui);
                content(ui)
            });
        let rect = shown.response.rect;
        let line = |outside: f32, width: f32, color| {
            look::outline_shape(rect.expand(outside), 0.0, Stroke::new(width, color))
        };
        ui.painter().set(
            ground,
            egui::Shape::Vec(vec![
                line(2.5, 5.0, Color32::from_black_alpha(110)),
                look::plate_shape(rect, &self.art),
                line(-0.5, 1.0, look::EDGE_SHADE),
                line(-1.5, 1.0, edge),
                line(-2.5, 1.0, look::EDGE_SHADE),
            ]),
        );
        shown
    }

    /// The height left for the content of a sheet that is `height` points high.
    #[must_use]
    pub fn sheet_room(&self, height: f32) -> f32 {
        self.points(height) - 2.0 * self.points(SHEET_MARGIN)
    }

    /// `content` in a sunken well of `size`, below `title` unless that is empty. The content may use
    /// the whole well but not make it larger.
    pub fn well<R>(
        &self,
        ui: &mut egui::Ui,
        size: Vec2,
        title: &str,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        let (_, rect) = ui.allocate_space(size);
        look::well(ui.painter(), rect);
        let inside = rect.shrink(self.points(WELL_MARGIN));
        // Words start at the left, also in a column that spreads its content.
        let layout = if title.is_empty() {
            egui::Layout::top_down(egui::Align::Center)
        } else {
            egui::Layout::top_down(egui::Align::Min)
        };
        let place = egui::UiBuilder::new().id_salt(title).max_rect(inside);
        let mut ui = ui.new_child(place.layout(layout));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        if !title.is_empty() {
            ui.label(self.strong(title, HEAD_SIZE, look::BRIGHT));
            ui.add_space(self.points(2.0));
        }
        content(&mut ui)
    }

    /// `text` in a dark strip with an edge of `color`, as wide as `ui`.
    pub fn strip(&self, ui: &mut egui::Ui, text: &str, color: Color32) -> egui::Response {
        let fill = Color32::from_rgb(16, 12, 12);
        self.framed_strip(ui, text, (fill, color, color))
    }

    /// `text` that reports something and is no fault, in a strip that looks like the wells.
    pub fn news(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        self.framed_strip(ui, text, (look::WELL, look::EDGE_LIT, look::BRIGHT))
    }

    fn framed_strip(
        &self,
        ui: &mut egui::Ui,
        text: &str,
        (fill, edge, words): (Color32, Color32, Color32),
    ) -> egui::Response {
        let framed = egui::Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, edge))
            .inner_margin(self.points(WELL_MARGIN))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(self.words(text, LINE_SIZE, words));
            });
        framed.response
    }

    /// `text` in at most `rows` rows of `width`, cut off with a mark if it is longer.
    fn fitted(
        &self,
        ui: &egui::Ui,
        text: &str,
        size: f32,
        (width, rows): (f32, usize),
    ) -> std::sync::Arc<egui::Galley> {
        let font = self.art.fonts.strong(self.points(size));
        let mut job =
            egui::text::LayoutJob::simple(text.to_owned(), font, Color32::PLACEHOLDER, width);
        job.wrap.max_rows = rows;
        job.halign = egui::Align::Center;
        ui.fonts(|fonts| fonts.layout_job(job))
    }

    /// A button of `size` with `words` on it, which takes no press unless it is `enabled`.
    pub fn button(
        &self,
        ui: &mut egui::Ui,
        words: &str,
        size: Vec2,
        weight: Weight,
        enabled: bool,
    ) -> egui::Response {
        let (_, rect) = ui.allocate_space(size * self.scale);
        let response = look::pressable(ui, rect, enabled);
        let color = look::button_face(ui.painter(), rect, &response, weight);
        let text = if weight == Weight::Main {
            MAIN_SIZE
        } else {
            BUTTON_SIZE
        };
        let galley = self.fitted(ui, words, text, (rect.width() - self.points(12.0), 1));
        centred(ui, rect, galley, color);
        mark_focus(ui, rect, &response);
        response
    }

    /// The width a button needs for `words`, in points of a 1280 × 720 window.
    #[must_use]
    pub fn button_width(&self, ui: &egui::Ui, words: &str) -> f32 {
        let galley = self.fitted(ui, words, BUTTON_SIZE, (f32::INFINITY, 1));
        galley.size().x / self.scale + 24.0
    }

    /// A button of `size` that stands for one of several, of which it may be the `chosen` one.
    pub fn option(
        &self,
        ui: &mut egui::Ui,
        words: &str,
        size: Vec2,
        chosen: bool,
    ) -> egui::Response {
        let weight = if chosen {
            Weight::Chosen
        } else {
            Weight::Plain
        };
        self.button(ui, words, size, weight, true)
    }

    /// A card of `size`, in egui points, that stands for one of several: `picture` before the sky,
    /// if there is one, above `name`.
    pub fn card(
        &self,
        ui: &mut egui::Ui,
        size: Vec2,
        (name, face): (&str, Option<Face>),
        chosen: bool,
    ) -> egui::Response {
        let (_, rect) = ui.allocate_space(size);
        let response = look::pressable(ui, rect, true);
        let Some(face) = face else {
            let weight = if chosen {
                Weight::Chosen
            } else {
                Weight::Plain
            };
            let color = look::button_face(ui.painter(), rect, &response, weight);
            let galley = self.fitted(ui, name, LINE_SIZE, (rect.width() - self.points(8.0), 2));
            centred(ui, rect, galley, color);
            mark_focus(ui, rect, &response);
            return response;
        };
        let lit = if chosen || response.hovered() {
            255
        } else {
            150
        };
        self.face(ui, rect, face, Color32::from_gray(lit));
        let foot = rect.with_min_y(rect.bottom() - self.points(CARD_FOOT));
        let (edge, color, width) = if chosen {
            look::shaded(ui.painter(), foot, 0.0, look::CHOSEN_PLATE);
            (look::ACCENT, look::BRIGHT, 2.0_f32)
        } else {
            look::foot(ui.painter(), foot);
            let edge = if response.hovered() {
                look::TEXT
            } else {
                look::EDGE_LIT
            };
            (edge, look::TEXT, 1.0)
        };
        let galley = self.fitted(ui, name, LINE_SIZE - 1.0, (rect.width() - 6.0, 1));
        centred(ui, foot, galley, color);
        look::outline(ui.painter(), rect, 0.0, Stroke::new(width, edge));
        mark_focus(ui, rect, &response);
        response
    }

    /// `face` above `words`, in `size` egui points; `words` alone if there is no face.
    pub fn caption(&self, ui: &mut egui::Ui, size: Vec2, words: &str, face: Option<Face>) {
        let (_, rect) = ui.allocate_space(size);
        let galley = self.fitted(ui, words, LINE_SIZE, (rect.width() - 6.0, 3));
        let mut foot = rect;
        if let Some(face) = face {
            self.face(ui, rect, face, Color32::WHITE);
            // Several rows, for a long name, need a higher foot.
            let height = self.points(CARD_FOOT).max(galley.size().y + 4.0);
            foot.min.y = rect.bottom() - height;
            look::foot(ui.painter(), foot);
        }
        centred(ui, foot, galley, look::BRIGHT);
        look::outline(
            ui.painter(),
            rect,
            0.0,
            Stroke::new(1.0_f32, look::EDGE_LIT),
        );
    }

    /// `face` as large as `rect` allows above a card's foot, in its own proportions, before the
    /// sky.
    pub fn face(&self, ui: &egui::Ui, rect: Rect, face: Face, tint: Color32) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, Color32::from_rgb(8, 12, 20));
        if let Some(sky) = self.art.pictures.and_then(HudPictures::sky) {
            // A strip of the sky in the card's proportions, so that its stars stay round.
            let share = (rect.height() / rect.width().max(1.0)).min(1.0);
            let part = Rect::from_center_size(sky.uv.center(), egui::vec2(1.0, share));
            look::picture(&painter, rect, Picture { uv: part, ..sky }, tint);
        }
        // Light from below, against which a dark building shows its outline.
        look::shaded(&painter, rect, 0.0, LIGHT);
        let room = rect
            .with_max_y(rect.bottom() - self.points(CARD_FOOT))
            .shrink(self.points(3.0));
        let shape = face.size.max(Vec2::splat(1.0));
        let size = shape * (room.width() / shape.x).min(room.height() / shape.y);
        look::picture(
            &painter,
            Rect::from_center_size(room.center(), size),
            face.picture,
            tint,
        );
    }

    /// The plan of a map in the middle of `place`, in its own proportions, on black: an empty frame
    /// while there is no `picture`. Returns where the frame is, on whole pixels, so that a picture of
    /// that many [`pixels`] is sharp.
    #[must_use]
    pub fn plan(&self, ui: &egui::Ui, place: Rect, picture: Option<Face>) -> Rect {
        let density = ui.ctx().pixels_per_point();
        let whole = |at: egui::Pos2| (at * density).round() / density;
        let place = Rect::from_min_max(whole(place.min), whole(place.max));
        ui.painter().rect_filled(place, 0.0, Color32::BLACK);
        if let Some(Face { picture, size }) = picture {
            let size = size.max(Vec2::splat(1.0));
            let size = size * (place.width() / size.x).min(place.height() / size.y);
            let corner = whole(place.center() - size / 2.0);
            let map = Rect::from_min_size(corner, size);
            look::picture(ui.painter(), map, picture, Color32::WHITE);
        }
        let edge = Stroke::new(1.0_f32, look::EDGE_LIT);
        look::outline(ui.painter(), place, 0.0, edge);
        place
    }

    /// A bar of `size` that is `share` full.
    pub fn bar(&self, ui: &mut egui::Ui, size: Vec2, share: f32) {
        let (_, rect) = ui.allocate_space(size * self.scale);
        look::bar(ui.painter(), rect, share, look::PROGRESS);
    }
}

/// The physical pixels along `points` egui points of `ui`.
#[must_use]
pub fn pixels(ui: &egui::Ui, points: f32) -> u32 {
    crate::minimap::physical_side(points, ui.ctx().pixels_per_point())
}

/// `galley`, laid out centred, in the middle of `rect`.
fn centred(ui: &egui::Ui, rect: Rect, galley: std::sync::Arc<egui::Galley>, color: Color32) {
    let top = rect.center().y - galley.size().y / 2.0;
    // A centred galley is placed by the middle of its rows.
    look::lettered(
        ui.painter(),
        egui::pos2(rect.center().x, top),
        galley,
        color,
    );
}

/// Shows that the keyboard acts on the control in `rect`.
fn mark_focus(ui: &egui::Ui, rect: Rect, response: &egui::Response) {
    if response.has_focus() {
        let stroke = Stroke::new(1.0_f32, Color32::WHITE);
        look::outline(ui.painter(), rect.expand(2.0), look::CUT, stroke);
    }
}

/// Shows `content` in `area`, with a bar at its edge for as long as there is something to scroll:
/// egui shows one only under the pointer, and over the content. Areas inside `content` keep the style of `ui`.
pub fn scrolled<R>(
    ui: &mut egui::Ui,
    area: egui::ScrollArea,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let usual = ui.spacing().scroll;
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        floating_width: SCROLL_BAR_WIDTH,
        floating_allocated_width: SCROLL_BAR_ROOM,
        dormant_background_opacity: usual.active_background_opacity,
        dormant_handle_opacity: usual.active_handle_opacity,
        ..usual
    };
    let shown = area.show(ui, |ui| {
        ui.spacing_mut().scroll = usual;
        content(ui)
    });
    ui.spacing_mut().scroll = usual;
    shown.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar is there without the pointer, and only beside content that is taller than its area.
    #[test]
    fn a_bar_says_that_there_is_more_to_scroll_to() {
        for (height, scrolls) in [(300.0, true), (100.0, false)] {
            let ctx = egui::Context::default();
            let mut area = Rect::NOTHING;
            let mut frame = || {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
                    panel.show(ctx, |ui| {
                        let list = egui::ScrollArea::vertical().max_height(200.0);
                        area = ui.max_rect().with_max_y(200.0);
                        scrolled(ui, list, |ui| {
                            ui.allocate_space(egui::vec2(ui.available_width(), height));
                        });
                    });
                });
                output.shapes
            };
            // The bar of an area that is new fades in.
            let mut shapes = frame();
            for _ in 0..60 {
                shapes = frame();
            }
            let bars = shapes.iter().filter(|clipped| match &clipped.shape {
                egui::Shape::Rect(bar) => bar.fill.a() > 0 && bar.rect.width() < 20.0,
                _ => false,
            });
            let bars: Vec<Rect> = bars.map(|bar| bar.shape.visual_bounding_rect()).collect();
            assert_eq!(!bars.is_empty(), scrolls, "{height}: {bars:?}");
            assert!(bars.iter().all(|bar| area.contains_rect(*bar)), "{bars:?}");
        }
    }
}
