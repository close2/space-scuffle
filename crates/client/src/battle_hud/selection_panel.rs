//! Draws what is selected: the portrait, one unit's name and bars or many units as a grid, and what
//! the selected structures are making.
//!
//! # Responsibility
//! - [`draw_portrait`]: the video of the unit the panel leads with, in the state the unit is in.
//! - [`draw_selection`]: the name, bars and lines of the single selected or inspected unit, or the
//!   grid of a larger selection.
//! - [`draw_queue`]: the production queue as a row of pictures, a foundation's progress with its
//!   Cancel, or a salvage's countdown.
//!
//! # How it fits
//! [`panels`](super::panels) gives each its room. The facts are the
//! [`HudModel`]'s and the [`QueuePanel`]'s, the pictures the
//! [`HudPictures`](crate::hud_pictures::HudPictures)'s. A click is recorded in the [`HudIntent`].
//!
//! # Invariants
//! - No text is formatted here: every string is cached in the model or the queue panel, or is
//!   constant.
//! - The portrait and the queue's row keep their places whatever is selected.
//! - A grid square leads to exactly one unit, or, once the selection has more units than squares, a
//!   square stands for a whole kind and takes no click.
//! - The squares stand on the places of [`squares`](super::squares), empty ones too, so a death
//!   neither moves nor resizes one.

use std::sync::Arc;

use bevy_egui::egui::{self, Align2, Color32, Pos2, Rect, Stroke, Vec2};
use sim_types::{EntityId, QueuedItem, UnitOrder};

use super::actions::HudIntent;
use super::card::CardAction;
use super::card_panel::{is_whole, socket};
use super::card_words::MapObjectWords;
use super::look::{self, HudArt};
use super::model::{FocusedUnit, HudModel, MapObjectLook, MorphFocus, NodeAmount, TowerHolder};
use super::panels::{panel_top, visible, CommandSurfaces};
use super::queue::{item_label, QueuePanel};
use super::square_clicks::Square;
use super::squares::SelectionTile;
use super::HudGeometry;
use crate::hud_pictures::HudPictures;

/// Text size of the focused unit's name.
const NAME_SIZE: f32 = 18.0;

/// Text size of the lines under the name and of the bars' words.
pub(super) const LINE_SIZE: f32 = 12.0;

/// Height of a health, shield, energy or progress bar.
const BAR_HEIGHT: f32 = 14.0;

/// Widest a bar grows.
const BAR_WIDTH: f32 = 300.0;

/// Widest a line of prose grows, so that the eye finds the next one.
const PROSE_WIDTH: f32 = 420.0;

/// Least width of prose that is worth a column of its own beside the bars, and the gap to it.
const PROSE_LEAST: f32 = 260.0;
const COLUMN_GAP: f32 = 28.0;

/// Gap between two lines or bars.
const LINE_GAP: f32 = 3.0;

/// Sides a grid square may have, the largest that shows every unit being taken.
const TILE_SIDES: [f32; 14] = [
    44.0, 40.0, 36.0, 34.0, 32.0, 30.0, 28.0, 27.0, 26.0, 25.0, 24.0, 23.0, 22.0, 21.0,
];

/// Side below which a square shows only [`CLOSE_SHARE`] of its picture, the upper middle: at that
/// size a head and shoulders tell more than a whole body.
const CLOSE_SIDE: f32 = 29.0;
const CLOSE_SHARE: f32 = 0.8;

/// Sides the square of a whole kind may have, the largest that shows every kind being taken.
const KIND_SIDES: [f32; 5] = [72.0, 64.0, 56.0, 48.0, 40.0];

/// Gap between two grid squares.
const TILE_GAP: f32 = 2.0;

/// Side of the picture of a job on one of the queue's lines: the front one's, and one more for
/// each a module adds.
const FRONT_SIDE: f32 = 46.0;

/// Side of the queue's waiting pictures.
const WAITING_SIDE: f32 = 34.0;

/// Height the queue takes at the foot of the selection's room: its words and its row.
pub(super) const QUEUE_HEIGHT: f32 = FRONT_SIDE + LINE_SIZE + 5.0;

/// Text sizes of a research's name in the queue, which has no picture.
pub(super) const JOB_NAME_SIZES: [f32; 2] = [10.5, 9.5];

/// Gap between two pictures of the queue.
const JOB_GAP: f32 = 4.0;

/// Size of the button cancelling a foundation.
const CANCEL_BUTTON: Vec2 = egui::vec2(120.0, 24.0);

/// Room round the picture of a thing of the map, as a share of the portrait's width.
const MAP_OBJECT_MARGIN: f32 = 0.08;

/// Draws the video of the unit the panel leads with, or the picture of the thing of the map looked
/// at, into `rect`, before the sky.
pub(super) fn draw_portrait(ui: &egui::Ui, rect: Rect, surfaces: &CommandSurfaces<'_>) {
    let painter = ui.painter().with_clip_rect(rect);
    let art = &surfaces.art;
    look::well(ui.painter(), rect);
    let lead = surfaces.model.lead;
    let map_object = art.pictures.and_then(HudPictures::map_object);
    let map_object = map_object.filter(|_| surfaces.model.map_object.is_some());
    let glass = rect.shrink(1.0);
    if let Some(sky) = art.pictures.and_then(HudPictures::sky) {
        let tint = if lead.is_some() || map_object.is_some() {
            200
        } else {
            90
        };
        look::picture(&painter, glass, sky, Color32::from_gray(tint));
    }
    if let Some(lead) = lead {
        let owner = surfaces.owner_color.unwrap_or(look::MUTED);
        ground_light(&painter, glass, owner);
        if let Some(video) = art.pictures.and_then(HudPictures::portrait) {
            look::picture(&painter, glass, video, Color32::WHITE);
        } else if let Some(still) = art.pictures.and_then(|p| p.still(lead.unit_type)) {
            look::picture(&painter, glass, still, Color32::WHITE);
        }
        look::outline(
            ui.painter(),
            rect.shrink(1.5),
            look::CUT,
            Stroke::new(1.0_f32, owner),
        );
    } else if let Some(picture) = map_object {
        let inside = glass.shrink(glass.width() * MAP_OBJECT_MARGIN);
        look::picture(&painter, inside, picture, Color32::WHITE);
    }
    look::well_edge(ui.painter(), rect);
}

/// A pool of `color` light on the ground the portrait's unit stands on.
fn ground_light(painter: &egui::Painter, rect: Rect, color: Color32) {
    const STEPS: u16 = 32;
    let centre = egui::pos2(rect.center().x, rect.bottom() - rect.height() * 0.17);
    let radii = egui::vec2(rect.width() * 0.48, rect.height() * 0.17);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(centre, color.gamma_multiply(0.55));
    for step in 0..=STEPS {
        let angle = f32::from(step) / f32::from(STEPS) * std::f32::consts::TAU;
        let rim = centre + egui::vec2(angle.cos() * radii.x, angle.sin() * radii.y);
        mesh.colored_vertex(rim, Color32::TRANSPARENT);
        if step > 0 {
            mesh.add_triangle(0, u32::from(step), u32::from(step) + 1);
        }
    }
    painter.add(mesh);
}

/// The lines and bars of one unit, stacked from the top of a room.
struct Stack<'a> {
    painter: egui::Painter,
    art: &'a HudArt<'a>,
    room: Rect,
    top: f32,
}

impl Stack<'_> {
    /// One line of words, cut at the room's edge. Returns its box if it shows.
    fn line(&mut self, words: &str, font: egui::FontId, color: Color32) -> Option<Rect> {
        let mut job = egui::text::LayoutJob::simple_singleline(words.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(self.room.width());
        let galley = self.painter.layout_job(job);
        let at = egui::pos2(self.room.left(), self.top);
        self.top += galley.size().y + 1.0;
        let rect = look::lettered(&self.painter, at, galley, color);
        let shown = rect.intersect(self.painter.clip_rect());
        shown.is_positive().then_some(shown)
    }

    /// Sentences, one a line of `words`, as many as fit whole above `foot`; the first is cut with
    /// an ellipsis where not even it does.
    ///
    /// Where the room has space for two columns the words stand in the second, beside the bars.
    fn paragraph(&self, words: &str, foot: f32, color: Color32) {
        let beside = self.room.left() + BAR_WIDTH + COLUMN_GAP;
        let two = self.room.right() - beside >= PROSE_LEAST;
        let (left, top) = if two {
            (beside, self.room.top() + NAME_SIZE + 5.0)
        } else {
            (self.room.left(), self.top + 3.0)
        };
        let foot = if two { self.room.bottom() } else { foot };
        let font = self.art.fonts.text(LINE_SIZE);
        let line = self.painter.fonts(|fonts| fonts.row_height(&font));
        let rows = fitting_lines(foot - top, line);
        if rows == 0 || words.is_empty() {
            return;
        }
        let width = (self.room.right() - left).min(PROSE_WIDTH);
        let galley = self
            .painter
            .fonts(|fonts| whole_sentences(fonts, words, &font, (width, rows)));
        look::lettered(&self.painter, egui::pos2(left, top), galley, color);
    }

    fn small(&mut self, words: &str, color: Color32) -> Option<Rect> {
        self.line(words, self.art.fonts.text(LINE_SIZE), color)
    }

    /// A bar with `label` at its left end and `value` at its right. Returns its box.
    fn bar(&mut self, share: f32, color: Color32, [label, value]: [&str; 2]) -> Rect {
        let size = egui::vec2(self.room.width().min(BAR_WIDTH), BAR_HEIGHT);
        let rect = Rect::from_min_size(egui::pos2(self.room.left(), self.top), size);
        self.top = rect.bottom() + LINE_GAP;
        look::bar(&self.painter, rect, share, color);
        let inside = rect.shrink2(egui::vec2(5.0, 0.0));
        for (at, anchor, words) in [
            (inside.left_center(), Align2::LEFT_CENTER, label),
            (inside.right_center(), Align2::RIGHT_CENTER, value),
        ] {
            let font = self.art.fonts.strong(LINE_SIZE - 0.5);
            look::line(&self.painter, (at, anchor), words, font, look::BRIGHT);
        }
        rect
    }
}

/// Draws what is selected into `room`: one unit with its bars, or several as a grid.
pub(super) fn draw_selection(
    ui: &mut egui::Ui,
    room: Rect,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let model = surfaces.model;
    let mut stack = Stack {
        painter: ui.painter().with_clip_rect(room),
        art: &surfaces.art,
        room,
        top: room.top(),
    };
    if let Some(focus) = model.focus {
        draw_focused_unit(&mut stack, surfaces, focus, geometry);
        return;
    }
    if let Some(looked_at) = model.map_object {
        let words = model.catalog.map_object_words();
        geometry.map_object_card =
            draw_map_object(&mut stack, words, looked_at, &model.map_object_line);
        return;
    }
    if model.places().is_empty() {
        return;
    }
    // Beside the kinds and not above them, so that a loss of power moves no square.
    if !model.power_line.is_empty() {
        let font = stack.art.fonts.text(LINE_SIZE);
        let at = (room.right_top(), Align2::RIGHT_TOP);
        let line = look::line(&stack.painter, at, &model.power_line, font, look::WARNING);
        stack.room.max.x = line.left() - 12.0;
        geometry.power_line = Some(line);
    }
    draw_kinds(&mut stack, model);
    let below = Rect::from_min_max(egui::pos2(room.left(), stack.top + 2.0), room.max);
    draw_grid(ui, below, surfaces, intent, geometry);
}

/// The watchtower or resource node looked at: its name, `line` on who holds it or how much it holds,
/// and what it does, over as many lines as that takes. Returns the box of all of it.
fn draw_map_object(
    stack: &mut Stack<'_>,
    words: &MapObjectWords,
    look: MapObjectLook,
    line: &str,
) -> Option<Rect> {
    let (words, color) = match look {
        MapObjectLook::Tower(holder) => {
            let color = match holder {
                TowerHolder::Nobody => look::MUTED,
                TowerHolder::You => look::ACCENT,
                TowerHolder::Enemy => look::WARNING,
            };
            (&words.watchtower, color)
        }
        MapObjectLook::Node(kind, NodeAmount::InSight(_)) => (words.node(kind), look::BRIGHT),
        MapObjectLook::Node(kind, _) => (words.node(kind), look::MUTED),
    };
    let name_font = stack.art.fonts.strong(NAME_SIZE);
    let name = stack.line(&words.name, name_font, look::BRIGHT)?;
    stack.top += 2.0;
    let line = stack.small(line, color)?;
    let font = stack.art.fonts.text(LINE_SIZE);
    let width = stack.room.width().min(PROSE_WIDTH);
    let galley = stack
        .painter
        .layout(words.says.clone(), font, look::MUTED, width);
    let at = egui::pos2(stack.room.left(), stack.top + 4.0);
    let says = look::lettered(&stack.painter, at, galley, look::MUTED);
    Some(name.union(line).union(says))
}

/// The names and counts of the selected kinds on one line, the leading one bright.
fn draw_kinds(stack: &mut Stack<'_>, model: &HudModel) {
    let mut job = egui::text::LayoutJob::default();
    let lead = model.lead.map(|lead| lead.unit_type);
    let mut append = |leads: bool| {
        for group in model
            .selection_groups()
            .iter()
            .filter(|group| (Some(group.unit_type) == lead) == leads)
        {
            let (font, color) = if leads {
                (stack.art.fonts.strong(LINE_SIZE + 2.0), look::BRIGHT)
            } else {
                (stack.art.fonts.text(LINE_SIZE), look::MUTED)
            };
            let space = if job.is_empty() { 0.0 } else { 12.0 };
            job.append(&group.label, space, egui::TextFormat::simple(font, color));
        }
    };
    append(true);
    append(false);
    job.wrap = egui::text::TextWrapping::truncate_at_width(stack.room.width());
    let galley = stack.painter.layout_job(job);
    let at = egui::pos2(stack.room.left(), stack.top);
    stack.top += galley.size().y;
    look::lettered(&stack.painter, at, galley, look::BRIGHT);
}

/// Lays out as many of the sentences of `words`, one a line, as fit whole into `rows` rows of
/// `width` points. Cutting at the row instead would put an ellipsis behind a full stop.
fn whole_sentences(
    fonts: &egui::text::Fonts,
    mut words: &str,
    font: &egui::FontId,
    (width, rows): (f32, usize),
) -> Arc<egui::Galley> {
    loop {
        let mut job = egui::text::LayoutJob::simple(
            words.to_owned(),
            font.clone(),
            Color32::PLACEHOLDER,
            width,
        );
        job.wrap.max_rows = rows;
        let galley = fonts.layout_job(job);
        match words.rsplit_once('\n') {
            Some((shorter, _)) if galley.elided => words = shorter,
            _ => return galley,
        }
    }
}

/// How many lines of `line` points fit into `height`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a panel's height over a line's is a small positive number"
)]
fn fitting_lines(height: f32, line: f32) -> usize {
    (height / line).max(0.0) as usize
}

/// Whether the queue's room at the foot of the panel is in use.
const fn is_working(panel: &QueuePanel) -> bool {
    panel.foundation.is_some() || panel.salvage.is_some() || panel.rows[0].is_some()
}

/// How many squares of `side` fit side by side along `length`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a panel's length over a square's side is a small positive number"
)]
fn fitting(length: f32, side: f32) -> usize {
    ((length + TILE_GAP) / (side + TILE_GAP)).max(0.0) as usize
}

/// The largest square of `sides` of which `count` fit into `room`, with how many stand in a row, or `None` if
/// not even the smallest do.
fn tile_layout(room: Vec2, count: usize, sides: &[f32]) -> Option<(f32, usize)> {
    sides.iter().find_map(|&side| {
        let columns = fitting(room.x, side);
        (columns * fitting(room.y, side) >= count).then_some((side, columns))
    })
}

/// The square at `index` of rows of `columns` squares of `side`, from `corner`.
#[expect(clippy::cast_precision_loss, reason = "a grid position is small")]
fn square(corner: Pos2, index: usize, (side, columns): (f32, usize)) -> Rect {
    let step = side + TILE_GAP;
    let at = egui::vec2(
        (index % columns) as f32 * step,
        (index / columns) as f32 * step,
    );
    Rect::from_min_size(corner + at, Vec2::splat(side))
}

/// Draws the selected units, each as its picture with its health, or, where they are too many, each
/// kind as one picture with its count.
fn draw_grid(
    ui: &mut egui::Ui,
    room: Rect,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let model = surfaces.model;
    let places = model.places();
    let lead = model.lead.map(|lead| lead.unit_type);
    let Some(layout) = tile_layout(room.size(), places.len(), &TILE_SIDES) else {
        draw_kind_grid(ui, room, surfaces, intent, geometry);
        return;
    };
    for (index, place) in places.iter().enumerate() {
        let rect = square(room.min, index, layout);
        let Some(tile) = place else {
            socket(ui.painter(), rect);
            continue;
        };
        let id = ui.id().with(("selection_tile", tile.id.0));
        let response = ui.interact(rect, id, egui::Sense::click());
        let leads = Some(tile.unit_type) == lead;
        draw_tile(
            ui.painter(),
            rect,
            tile,
            (leads, response.hovered()),
            &surfaces.art,
        );
        if index == 0 {
            geometry.first_tile = visible(&response, ui.clip_rect());
        }
        geometry.last_tile = visible(&response, ui.clip_rect());
        if response.clicked() {
            intent.square = Some(Square::Unit(tile.id));
        }
        let name = model.catalog.label(tile.unit_type);
        look::tooltip(response, panel_top(ui), &surfaces.art, name, []);
    }
}

/// One square of the grid.
fn draw_tile(
    painter: &egui::Painter,
    rect: Rect,
    tile: &SelectionTile,
    (leads, hovered): (bool, bool),
    art: &HudArt<'_>,
) {
    let plate = if leads {
        [
            Color32::from_rgb(122, 104, 64),
            Color32::from_rgb(54, 47, 33),
        ]
    } else {
        [
            Color32::from_rgb(78, 91, 100),
            Color32::from_rgb(33, 39, 44),
        ]
    };
    look::shaded(painter, rect, 3.0, plate);
    if let Some(still) = art
        .pictures
        .and_then(|pictures| pictures.still(tile.unit_type))
    {
        let still = if rect.width() < CLOSE_SIDE {
            still.closer(CLOSE_SHARE)
        } else {
            still
        };
        look::picture(painter, rect.shrink(1.0), still, Color32::WHITE);
    }
    let edge = match (hovered, leads) {
        (true, _) => look::BRIGHT,
        (false, true) => look::ACCENT.gamma_multiply(0.8),
        (false, false) => Color32::from_rgb(70, 80, 86),
    };
    look::outline(painter, rect.shrink(0.5), 3.0, Stroke::new(1.0_f32, edge));
    let strip = |from_bottom: f32| {
        Rect::from_min_max(
            egui::pos2(rect.left() + 2.0, rect.bottom() - from_bottom - 3.0),
            egui::pos2(rect.right() - 2.0, rect.bottom() - from_bottom),
        )
    };
    look::strip(
        painter,
        strip(1.5),
        tile.health,
        look::health_color(tile.health),
    );
    if let Some(shield) = tile.shield {
        look::strip(painter, strip(4.5), shield, look::SHIELD);
    }
}

/// Draws each selected kind as one picture with its count and the health of all of it.
fn draw_kind_grid(
    ui: &mut egui::Ui,
    room: Rect,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let count = surfaces.model.kinds().len();
    let smallest = KIND_SIDES[KIND_SIDES.len() - 1];
    let layout = tile_layout(room.size(), count, &KIND_SIDES)
        .unwrap_or((smallest, fitting(room.width(), smallest).max(1)));
    let (model, art) = (surfaces.model, &surfaces.art);
    let painter = ui.painter().with_clip_rect(room);
    for (index, kind) in model.kinds().iter().enumerate() {
        let rect = square(room.min, index, layout);
        let of_it = || {
            let tiles = model.tiles();
            tiles.filter(|tile| tile.unit_type == kind.unit_type)
        };
        let Some(first) = of_it().next() else {
            socket(&painter, rect);
            continue;
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "a selection is a few hundred units"
        )]
        let mean =
            |share: fn(&SelectionTile) -> f32| of_it().map(share).sum::<f32>() / kind.count as f32;
        let whole = SelectionTile {
            health: mean(|tile| tile.health),
            shield: first
                .shield
                .map(|_| mean(|tile| tile.shield.unwrap_or(0.0))),
            ..*first
        };
        let leads = model
            .lead
            .is_some_and(|lead| lead.unit_type == first.unit_type);
        let id = ui.id().with(("selection_kind", kind.unit_type.0));
        let response = ui.interact(rect.intersect(room), id, egui::Sense::click());
        draw_tile(&painter, rect, &whole, (leads, response.hovered()), art);
        draw_count(&painter, rect, &kind.text, art);
        let seen = visible(&response, ui.clip_rect());
        geometry.first_tile = geometry.first_tile.or(seen);
        geometry.last_tile = seen;
        if response.clicked() {
            intent.square = Some(Square::Kind(kind.unit_type));
        }
        let name = model.catalog.label(kind.unit_type);
        look::tooltip(response, panel_top(ui), art, name, []);
    }
}

/// How many units a kind's square stands for, on a cap in its top right corner.
fn draw_count(painter: &egui::Painter, rect: Rect, count: &str, art: &HudArt<'_>) {
    let font = art.fonts.strong(15.0);
    let number = painter.layout_no_wrap(count.to_owned(), font, look::BRIGHT);
    let size = number.size() + egui::vec2(6.0, 0.0);
    let corner = rect.right_top() + egui::vec2(-size.x - 1.5, 1.5);
    painter.rect_filled(
        Rect::from_min_size(corner, size),
        2.0,
        Color32::from_black_alpha(185),
    );
    look::lettered(painter, corner + egui::vec2(3.0, 0.0), number, look::BRIGHT);
}

/// Draws the name, the bars and the lines of the one unit in focus.
fn draw_focused_unit(
    stack: &mut Stack<'_>,
    surfaces: &CommandSurfaces<'_>,
    focus: FocusedUnit,
    geometry: &mut HudGeometry,
) {
    let model = surfaces.model;
    let name_font = stack.art.fonts.strong(NAME_SIZE);
    stack.line(
        model.catalog.label(focus.unit_type),
        name_font,
        look::BRIGHT,
    );
    stack.top += 1.0;
    let health = look::health_color(focus.health);
    stack.bar(focus.health, health, ["Health", &model.health_line]);
    if let Some(shield) = focus.shield {
        stack.bar(shield, look::SHIELD, ["Shield", &model.shield_line]);
    }
    if let Some(energy) = focus.energy {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred points")]
        let share = energy.energy as f32 / energy.max_energy.max(1) as f32;
        // The line reads "Energy 75 / 200": its first word is the bar's name.
        let words = model.energy_line.split_once(' ').unwrap_or_default();
        let bar = stack.bar(share, look::ENERGY, [words.0, words.1]);
        geometry.energy_line = Some(bar);
    }
    if !model.power_line.is_empty() {
        geometry.power_line = stack.small(&model.power_line, look::WARNING);
    }
    if !model.module_line.is_empty() {
        let color = if model.module_idles {
            look::WARNING
        } else {
            look::ACCENT
        };
        geometry.module_line = stack.small(&model.module_line, color);
    }
    draw_focus_work(stack, model, focus, geometry);
    // Plan `2026-12-01-death-spawns-and-hangar-commands` D-10: the hangar's members, cached.
    if focus.hangar.is_some() && !model.hangar_line.is_empty() {
        geometry.hangar_line = stack.small(&model.hangar_line, look::TEXT);
    }
    // Plan `2026-12-02-morphs-larva-warpin-power` WP8: a spawner's larva and inject, cached.
    // The bar is the hall's own timer: how far the next larva has come, full while none is due.
    if let Some(larva) = focus.larva {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred ticks")]
        let left = if larva.spawn_remaining_ticks == 0 && larva.larva < larva.natural_cap {
            1.0
        } else {
            larva.spawn_remaining_ticks as f32 / larva.spawn_total_ticks.max(1) as f32
        };
        let words = [model.larva_count.as_str(), model.larva_next.as_str()];
        geometry.larva_bar = Some(stack.bar(1.0 - left, look::PROGRESS, words));
        if !model.larva_line.is_empty() {
            geometry.larva_line = stack.small(&model.larva_line, look::TEXT);
        }
    }
    // Plan `2026-12-09-nydus-network` D-11 (C-3): a carrier's passengers, cached; a shared
    // hold's exit shows the hold's count.
    if focus.cargo.is_some() && !model.cargo_line.is_empty() {
        geometry.cargo_line = stack.small(&model.cargo_line, look::TEXT);
    }
    // Plan `2026-12-15-swarm-playable` D-6: interim placeholder media is labelled, muted.
    if let Some(placeholder) = model.catalog.placeholder(focus.unit_type) {
        geometry.placeholder_line = stack.small(placeholder, look::MUTED);
    }
    // What it is and what it is for, in the room that work in progress leaves.
    let foot = if is_working(surfaces.queue) {
        stack.room.bottom() - QUEUE_HEIGHT
    } else {
        stack.room.bottom()
    };
    if let Some(kind) = model.catalog.archetype(focus.unit_type) {
        stack.paragraph(&kind.summary, foot, look::MUTED);
    }
}

/// The bars of what the focused unit is doing to itself: a morph, a merge or a cast's prep.
fn draw_focus_work(
    stack: &mut Stack<'_>,
    model: &HudModel,
    focus: FocusedUnit,
    geometry: &mut HudGeometry,
) {
    // Plan `2026-12-02-morphs-larva-warpin-power` WP3 (Q0177's default (a)) and WP8: the
    // structure's or the cocoon's or egg's morph, its line cached and its progress as a bar.
    if let Some(morph) = focus.morph {
        let color = if focus.unpowered {
            look::STANDING
        } else {
            look::PROGRESS
        };
        let state = morph_standstill(focus.unpowered, morph).unwrap_or("");
        let bar = stack.bar(morph.progress, color, [&model.morph_line, state]);
        geometry.morph_line = Some(bar);
    }
    // Plan `2026-12-15-hellbat-archon-battlecruiser` §10: a merged unit's forming and a cast's
    // prep.
    for (share, words) in [(focus.forming, "Merging"), (focus.prep, "Preparing")] {
        if let Some(share) = share {
            stack.bar(share, look::PROGRESS, [words, ""]);
        }
    }
}

/// What a bar says that stands still for want of power.
const PAUSED_TEXT: &str = "Paused";

/// What a queue or an egg says that is done and has no room to put its unit.
const EXIT_BLOCKED_TEXT: &str = "Exit blocked";

/// Why a unit's or structure's morph stands still, if it does: it has no power, or it is an egg
/// that has run its time and is still there, which only want of room does.
fn morph_standstill(unpowered: bool, morph: MorphFocus) -> Option<&'static str> {
    if unpowered {
        Some(PAUSED_TEXT)
    } else if morph.hatches && morph.progress >= 1.0 {
        Some(EXIT_BLOCKED_TEXT)
    } else {
        None
    }
}

/// Draws what the selected structure is making, how far a foundation has come, or how much of a
/// salvage is left, into `room` at the foot of the panel.
pub(super) fn draw_queue(
    ui: &mut egui::Ui,
    room: Rect,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let panel = surfaces.queue;
    let mut stack = Stack {
        painter: ui.painter().with_clip_rect(room),
        art: &surfaces.art,
        room,
        top: room.top(),
    };
    if let Some(progress) = panel.foundation {
        let state = if panel.foundation_paused {
            "Paused: right-click it with a worker"
        } else {
            "Under construction"
        };
        stack.bar(progress, look::PROGRESS, [state, ""]);
        let corner = egui::pos2(room.left(), stack.top + 4.0);
        let rect = Rect::from_min_size(corner, CANCEL_BUTTON);
        let cancel = look::button(ui, rect, "Cancel build", true, &surfaces.art);
        geometry.queue_cancel = visible(&cancel, ui.clip_rect());
        if cancel.clicked() {
            intent.action = Some(CardAction::Order(UnitOrder::CancelConstruction));
        }
        return;
    }
    // A salvaging structure takes no order: its countdown alone (plan
    // `2026-12-12-sc2-mechanic-gaps` D-11).
    if let Some(left) = panel.salvage {
        stack.bar(left, look::PROGRESS, ["Salvaging", ""]);
        return;
    }
    if let Some(structure) = panel.structure {
        draw_jobs(ui, stack, structure, surfaces, intent, geometry);
    }
}

/// Why a job that could be at work stands still, if one does.
const fn standstill(panel: &QueuePanel) -> Option<&'static str> {
    if panel.unpowered {
        Some(PAUSED_TEXT)
    } else if panel.exit_blocked {
        Some(EXIT_BLOCKED_TEXT)
    } else if panel.supply_blocked {
        Some("Needs supply")
    } else {
        None
    }
}

/// The places of `listed` pictures of a queue at the foot of `room`: `training` large ones, then
/// the waiting ones in one row, or in two rows of smaller squares where one row does not fit.
fn job_places(room: Rect, training: usize, listed: usize) -> impl Iterator<Item = Rect> {
    let small = listed.saturating_sub(training);
    #[expect(clippy::cast_precision_loss, reason = "a queue lists a few jobs")]
    let along = move |count: usize, side: f32| count as f32 * (side + JOB_GAP);
    let left = room.left() + along(training, FRONT_SIDE);
    let one_row = training == 1 || left + along(small, WAITING_SIDE) - JOB_GAP <= room.right();
    let (side, columns) = if one_row {
        (WAITING_SIDE, small.max(1))
    } else {
        ((FRONT_SIDE - JOB_GAP) / 2.0, small.div_ceil(2))
    };
    (0..listed).map(move |position| {
        let (corner, side) = if let Some(waiting) = position.checked_sub(training) {
            let rows_below = (small - 1) / columns - waiting / columns;
            let x = left + along(waiting % columns, side);
            let y = room.bottom() - side - along(rows_below, side);
            (egui::pos2(x, y), side)
        } else {
            let x = room.left() + along(position, FRONT_SIDE);
            (egui::pos2(x, room.bottom() - FRONT_SIDE), FRONT_SIDE)
        };
        Rect::from_min_size(corner, Vec2::splat(side))
    })
}

/// Draws the queue of `structure`: the names of what is being made above a row of pictures, those
/// on a line largest, each with its progress. A click on a picture cancels its job.
fn draw_jobs(
    ui: &mut egui::Ui,
    mut stack: Stack<'_>,
    structure: EntityId,
    surfaces: &CommandSurfaces<'_>,
    intent: &mut HudIntent,
    geometry: &mut HudGeometry,
) {
    let (panel, model, art) = (surfaces.queue, surfaces.model, &surfaces.art);
    if panel.rows[0].is_none() {
        return;
    }
    let halted = standstill(panel);
    let (words, color) = halted.map_or_else(
        || (panel.working.as_str(), look::TEXT),
        |why| (why, look::WARNING),
    );
    let named = stack.small(words, color);
    let hurried = halted.is_none() && !model.haste_line.is_empty();
    if let Some(named) = named.filter(|_| hurried) {
        let at = named.right_top() + egui::vec2(10.0, 0.0);
        let font = art.fonts.strong(LINE_SIZE);
        let place = (at, Align2::LEFT_TOP);
        look::line(&stack.painter, place, &model.haste_line, font, look::ACCENT);
    }
    let mut end = stack.room.left();
    let places = job_places(stack.room, panel.training, panel.listed);
    for (position, rect) in places.enumerate() {
        let large = position < panel.training;
        end = end.max(rect.right());
        let Some(row) = panel.rows[position] else {
            let edge = Stroke::new(1.0_f32, Color32::from_rgb(40, 46, 50));
            look::outline(&stack.painter, rect.shrink(0.5), look::CUT, edge);
            continue;
        };
        let click = look::pressable(ui, rect, !surfaces.cancelling);
        draw_job(ui, rect, row.item, (model, art), click.hovered());
        let bar = Rect::from_min_max(rect.left_bottom() - egui::vec2(-2.0, 7.0), rect.max);
        let bar = bar
            .translate(egui::vec2(0.0, -2.0))
            .with_max_x(rect.right() - 2.0);
        if large || row.progress > 0.0 {
            let color = if row.stands {
                look::STANDING
            } else if hurried {
                look::ACCENT
            } else {
                look::PROGRESS
            };
            look::bar(&stack.painter, bar, row.progress, color);
        }
        geometry.queue_bars[position] = Some(bar);
        geometry.queue[position] = visible(&click, ui.clip_rect());
        if click.clicked() {
            intent.cancel_job = Some((structure, row.job_index));
        }
        let name = item_label(model, row.item);
        look::tooltip(click, panel_top(ui), art, name, ["Click to cancel"]);
    }
    if !panel.overflow.is_empty() {
        let middle = stack.room.bottom() - WAITING_SIDE / 2.0;
        let at = (egui::pos2(end + JOB_GAP + 2.0, middle), Align2::LEFT_CENTER);
        let font = art.fonts.text(LINE_SIZE);
        look::line(&stack.painter, at, &panel.overflow, font, look::MUTED);
    }
}

/// Lays `text` out in `room`, in at most two rows and the largest of [`JOB_NAME_SIZES`] that shows it
/// whole and breaks no word; where none does, in the smallest, cut at its end.
fn fitted_name(
    fonts: &egui::text::Fonts,
    text: &str,
    letters: &look::HudFonts,
    room: Vec2,
) -> Arc<egui::Galley> {
    let lay = |size: f32| {
        let font = letters.strong(size);
        let mut job =
            egui::text::LayoutJob::simple(text.to_owned(), font, Color32::PLACEHOLDER, room.x);
        job.wrap.max_rows = 2;
        fonts.layout_job(job)
    };
    let [largest, smallest] = JOB_NAME_SIZES;
    let name = lay(largest);
    if is_whole(&name) && name.size().y <= room.y {
        return name;
    }
    lay(smallest)
}

/// The picture of one job: the still of the unit, or the name of a research.
fn draw_job(
    ui: &egui::Ui,
    rect: Rect,
    item: QueuedItem,
    (model, art): (&HudModel, &HudArt<'_>),
    hovered: bool,
) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let plate = [
        Color32::from_rgb(78, 91, 100),
        Color32::from_rgb(33, 39, 44),
    ];
    look::shaded(&painter, rect, look::CUT, plate);
    let still = match item {
        QueuedItem::Unit(unit) | QueuedItem::Morph(unit) => {
            art.pictures.and_then(|pictures| pictures.still(unit))
        }
        QueuedItem::Research(_) => None,
    };
    if let Some(still) = still {
        look::picture(&painter, rect.shrink(1.0), still, Color32::WHITE);
    } else {
        let room = rect.shrink2(egui::vec2(3.0, 2.0));
        let words = item_label(model, item);
        let name = ui.fonts(|fonts| fitted_name(fonts, words, art.fonts, room.size()));
        look::lettered(&painter, room.min, name, look::TEXT);
    }
    let edge = if hovered {
        look::REFUSAL
    } else {
        Color32::from_rgb(92, 104, 110)
    };
    look::outline(
        &painter,
        rect.shrink(0.5),
        look::CUT,
        Stroke::new(1.0_f32, edge),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The longer queue beside a module keeps one row where it fits and takes two where it does
    /// not; no picture leaves the room or covers another.
    #[test]
    fn a_long_queue_fits_a_narrow_room() {
        for (width, rows) in [(400.0, 1), (207.0, 2)] {
            let room = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, QUEUE_HEIGHT));
            let places: Vec<Rect> = job_places(room, 2, 8).collect();
            assert_eq!(places.len(), 8);
            let mut tops: Vec<f32> = places[2..].iter().map(Rect::top).collect();
            tops.dedup();
            assert_eq!(tops.len(), rows, "{width}: {tops:?}");
            for (index, place) in places.iter().enumerate() {
                assert!(room.contains_rect(*place), "{place:?} leaves {width}");
                let others = &places[index + 1..];
                assert!(others.iter().all(|other| !place.intersects(*other)));
            }
        }
    }

    /// An egg that has run its time and still lies there says why; one that grows, a cocoon at its
    /// last tick and a structure's morph do not.
    #[test]
    fn a_ripe_egg_says_that_it_has_no_room() {
        let morph = |hatches, progress| MorphFocus {
            target: sim_types::UnitTypeId(0),
            progress,
            count: 1,
            hatches,
        };
        let says = |unpowered, morph| morph_standstill(unpowered, morph);
        assert_eq!(says(false, morph(true, 1.0)), Some(EXIT_BLOCKED_TEXT));
        assert_eq!(says(false, morph(true, 0.99)), None);
        assert_eq!(says(false, morph(false, 1.0)), None);
        assert_eq!(says(true, morph(false, 0.5)), Some(PAUSED_TEXT));
    }

    /// Playtest 9, F7: a hall with a queue said "Raises your supply limit by 15....".
    #[test]
    fn a_summary_without_room_ends_with_a_whole_sentence() {
        let fonts = egui::text::Fonts::new(1.0, 1024, egui::FontDefinitions::default());
        let font = egui::FontId::proportional(LINE_SIZE);
        let words = "One.\nTwo.\nThree is a long sentence of several rows.\nFour.";
        let shown = |rows| whole_sentences(&fonts, words, &font, (90.0, rows));
        let text = |rows| {
            shown(rows)
                .rows
                .iter()
                .map(egui::epaint::text::Row::text)
                .collect::<Vec<_>>()
        };
        assert_eq!(text(1), ["One."]);
        assert_eq!(text(2), ["One.", "Two."]);
        assert_eq!(text(3), ["One.", "Two."], "no part of the third");
        assert!(!shown(3).elided);
        assert_eq!(text(20).last().map(String::as_str), Some("Four."));
        let cut = whole_sentences(&fonts, "One sentence of several rows.", &font, (60.0, 1));
        assert!(cut.elided, "one sentence is cut and says so");
    }

    #[test]
    fn the_grid_takes_the_largest_squares_that_show_every_unit() {
        let room = egui::vec2(230.0, 138.0);
        for count in 1..=60 {
            let Some((side, columns)) = tile_layout(room, count, &TILE_SIDES) else {
                assert!(count > 45, "{count} units fit as squares");
                continue;
            };
            let last = square(Pos2::ZERO, count - 1, (side, columns));
            assert!(
                last.right() <= room.x && last.bottom() <= room.y,
                "{count}: {last:?}"
            );
            let larger = TILE_SIDES.into_iter().filter(|&other| other > side);
            for other in larger {
                assert!(fitting(room.x, other) * fitting(room.y, other) < count);
            }
        }
        assert_eq!(
            tile_layout(room, 400, &TILE_SIDES),
            None,
            "an army shows by kind"
        );
        assert_eq!(tile_layout(Vec2::ZERO, 1, &TILE_SIDES), None);
    }
}
