//! The minimap: a `StarCraft` II style overview of the battle in the bottom left of the HUD
//! (plan `docs/plans/2026-12-01-minimap.md`, B-204).
//!
//! # Responsibility
//! Owns one retained **minimap frame** in the main world ([`MinimapFrame`]): the layout that maps
//! the map onto the image ([`layout`]), the per-cell terrain texels ([`terrain`]), the image the
//! renderer draws into and the egui texture that shows it. The render world draws the frame with
//! one render-graph node and the real shader `assets/shaders/minimap.wgsl` ([`render`]); egui
//! shows the image in the command panel ([`panel`]) and turns presses on it into a
//! [`MinimapIntent`]. The intent moves the camera ([`apply_minimap_intent`]) or, through the
//! battle input's one order path, issues orders at an aim picked on the minimap ([`pick`],
//! [`crate::battle_input::minimap_orders`]). The camera's view is drawn as its ground trapezoid
//! ([`frustum`]). Damage to the viewer's units raises "under attack" alerts with red pings, the
//! player pings with Alt + left click, and Space jumps to the latest alert ([`alerts`]) or
//! to the buildings of a revealed opponent, which get rings too ([`revealed`]). The look
//! is data, `assets/catalog/minimap.ron` ([`style`]). The same renderer draws a map that no battle
//! is played on yet, for the setup screen ([`picture`]).
//!
//! # How it fits
//! ```text
//! Startup             load_minimap_style
//! CollectIntent       ensure_minimap_image, before battle_hud_system (which draws the panel
//!                     and writes MinimapIntent); apply_minimap_intent, then the battle input's
//!                     collect_minimap_orders, after it and before the world's pointer system;
//!                     collect_minimap_keys (Alt+T terrain, Alt+F colours, Alt+G ping, Space)
//! Present             collect_alerts (the timeline's struck queue), after
//!                     publish_combat_events; prepare_minimap_frame,
//!                     build_minimap_marks, refresh_minimap_fog (from the world's FogField,
//!                     refreshed and faded in PreparePresentation), update_minimap_frustum, after
//!                     camera_control_system
//! ExtractSchedule     render::extract_minimap (clone_from into retained vectors)
//! Render              render::prepare_minimap_gpu (uploads on change only); MinimapNode
//!                     before the camera driver, and so before egui's window pass
//! ```
//! Everything here exists only under
//! [`BattleProfile::Player`](crate::battle_presentation::BattleProfile::Player): the sandbox, the
//! editor and the headless check present no player and have no minimap. Nothing here writes the
//! simulation; the minimap reads the published map and the presented snapshot only.
//!
//! # Invariants
//! - The image is created once per size (a window or scale change), never in the steady state, and
//!   no Bevy asset is modified per frame.
//! - The cell texels are rebuilt only when the session or the terrain's revision moves.
//! - Every retained vector keeps its storage across rebuilds of the same size.

pub mod alerts;
pub mod frustum;
pub mod layout;
pub mod marks;
pub mod panel;
pub mod pick;
pub mod picture;
pub mod render;
pub mod revealed;
pub mod style;
pub mod terrain;

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy_egui::{egui, EguiContexts};

use crate::assets::ResolvedAssetsRoot;
use crate::battle_hud::HudLayout;
use crate::battle_input::order_path_bundles::OrderPathBundles;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::fog_field::{FogField, FogLevels};
use crate::battle_pipeline::session::BattleSession;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattleProfile;
use crate::battle_selection::BattleSelection;
use crate::input_bindings::{
    any_pressed, ALERT_JUMP_KEY, ALT_MODIFIERS, MINIMAP_COLOR_KEY, MINIMAP_PING_KEY,
    MINIMAP_TERRAIN_KEY,
};
use crate::input_policy::InputOwnership;
use crate::player_presentation::PlayerPalette;
use crate::runtime_battle::MapPresentation;
use crate::terrain::{TerrainFieldImages, TerrainMaterial, TerrainMaterialHandle, TerrainState};
use layout::MinimapLayout;
use sim_core::{economy::TaskEventKind, SimWorld};
use sim_types::{EntityId, PlayerId};
use style::{FogDarkening, MinimapStyle, MinimapStyleStatus};

/// Format of the minimap image: linear colours written, sRGB stored, so egui, which samples it
/// as linear, shows exactly the colour the shader computed.
pub const MINIMAP_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// How the minimap colours units and structures (`StarCraft` II's `ColorButton`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    /// Each owner's player colour.
    #[default]
    Player,
    /// `StarCraft` II's team colours: self, selected, hostile and neutral.
    Team,
}

/// The player's minimap toggles.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinimapSettings {
    /// Whether the terrain is drawn (`StarCraft` II's `TerrainButton`); off, the map rectangle is
    /// the background and only what is drawn over it remains.
    pub terrain: bool,
    /// Player or team colours.
    pub color_mode: ColorMode,
}

impl Default for MinimapSettings {
    fn default() -> Self {
        Self {
            terrain: true,
            color_mode: ColorMode::Player,
        }
    }
}

/// What the pointer did on the minimap this frame, in world units (simulation `(x, y)`, clamped
/// to the camera's bound; plan `2026-12-01-minimap` D-7). Written by the HUD each frame it draws
/// the minimap, cleared at the start of every HUD frame.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct MinimapIntent {
    /// Left button pressed or dragged with no command mode armed: centre the camera here.
    pub look_at: Option<Vec2>,
    /// Left press with a command mode armed: aim the mode here.
    pub aim_left: Option<Vec2>,
    /// Right press: the smart command here, or cancel an armed mode.
    pub aim_right: Option<Vec2>,
    /// Alt + left press, or a left press after the ping key: ping here (D-13). No camera move.
    pub ping: Option<Vec2>,
    /// Shift held at the press.
    pub shift: bool,
}

/// One shape on the minimap, in minimap pixels (plan `2026-12-01-minimap` D-5). Packed for the
/// storage buffer the marks pass reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MinimapMark {
    /// Centre (square, ring) or start point (segment), pixels from the target's top-left.
    pub a: [f32; 2],
    /// Half-width and half-height (square), outer radius and thickness (ring), or end point
    /// (segment).
    pub b: [f32; 2],
    /// Linear RGBA, premultiplied in the shader.
    pub color: [f32; 4],
    /// The mark's kind, as a number.
    pub kind: u32,
    /// Presented tick the mark's animation starts at (rings), else 0.
    pub start_tick: u32,
    /// Border width in pixels (squares) or line width (segments, rings).
    pub stroke: f32,
    /// A ring's duration in ticks; 0 for every other kind. It also pads the struct to the
    /// shader's 16-byte stride.
    pub extra: f32,
}

/// The retained minimap of the main world: what the renderer draws and egui shows.
///
// PERFORMANCE RATIONALE:
// Why: The minimap is drawn on every frame of a battle, and the charter forbids steady-state
// allocation in presentation.
// What: One resource whose vectors are refilled in place, each with a generation the render
// world compares before it uploads, so an unchanged frame copies and uploads nothing.
// Trade-off: The texels and marks are held twice (here and in the render world's mirror), at most
// 64 KiB of cells and tens of KiB of marks.
#[derive(Resource, Debug, Default)]
pub struct MinimapFrame {
    layout: Option<MinimapLayout>,
    side_points: f32,
    side_px: u32,
    image: Option<Handle<Image>>,
    texture: Option<egui::TextureId>,
    images_created: u64,
    cells: Vec<u8>,
    cells_generation: u64,
    cells_key: Option<CellsKey>,
    map_size: UVec2,
    albedo: Option<Handle<Image>>,
    splat: Option<Handle<Image>>,
    /// The terrain's creep coverage, which the shader tints creep cells by (plan
    /// `2026-12-02-creep` §5).
    creep: Option<Handle<Image>>,
    marks: Vec<MinimapMark>,
    subjects: Vec<marks::MarkSubject>,
    marks_generation: u64,
    marks_key: Option<MarksKey>,
    /// The retained grouping of the selected units' order paths.
    order_paths: OrderPathBundles,
    selection_seen: Vec<EntityId>,
    fog: Vec<u8>,
    fog_generation: u64,
    fog_key: Option<(u64, UVec2)>,
    terrain_on: bool,
    tick: u32,
    frustum: Option<[Vec2; 4]>,
}

/// What the marks were built from, besides the selection.
#[derive(Debug, Clone, Copy, PartialEq)]
struct MarksKey {
    generation: Option<SessionGeneration>,
    tick: u32,
    refills: u64,
    map_tick: Option<u32>,
    mode: ColorMode,
    layout: MinimapLayout,
    alerts: u64,
}

/// What the cell texels were built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellsKey {
    generation: Option<SessionGeneration>,
    revision: u64,
    size: UVec2,
}

impl MinimapFrame {
    /// The mapping of the current map onto the image, once both are known.
    #[must_use]
    pub const fn layout(&self) -> Option<MinimapLayout> {
        self.layout
    }

    /// The presented simulation tick (ticks, not seconds) this frame is drawn at: the uniform's
    /// `tick`, from which the shader ages each ring (D-13).
    #[must_use]
    pub const fn tick(&self) -> u32 {
        self.tick
    }

    /// The image the renderer draws into, once created.
    #[must_use]
    pub const fn image(&self) -> Option<&Handle<Image>> {
        self.image.as_ref()
    }

    /// The egui texture showing [`Self::image`].
    #[must_use]
    pub const fn texture(&self) -> Option<egui::TextureId> {
        self.texture
    }

    /// Side of the minimap square in egui points, from the style.
    #[must_use]
    pub const fn side_points(&self) -> f32 {
        self.side_points
    }

    /// Side of the image in physical pixels.
    #[must_use]
    pub const fn side_px(&self) -> u32 {
        self.side_px
    }

    /// How many images were created, for tests that the steady state creates none.
    #[must_use]
    pub const fn images_created(&self) -> u64 {
        self.images_created
    }

    /// The cell texels, `map_size.x × map_size.y` RGBA8 texels row-major ([`terrain`]).
    #[must_use]
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    /// Bumped by every rebuild of [`Self::cells`].
    #[must_use]
    pub const fn cells_generation(&self) -> u64 {
        self.cells_generation
    }

    /// The map's size in cells, zero before a battle.
    #[must_use]
    pub const fn map_size(&self) -> UVec2 {
        self.map_size
    }

    /// The marks, in draw order.
    #[must_use]
    pub fn marks(&self) -> &[MinimapMark] {
        &self.marks
    }

    /// What each mark shows, index for index with [`Self::marks`].
    #[must_use]
    pub fn subjects(&self) -> &[marks::MarkSubject] {
        &self.subjects
    }

    /// The camera's ground trapezoid this frame, in world units: top-left, top-right,
    /// bottom-right, bottom-left of the view ([`frustum`]).
    #[must_use]
    pub const fn frustum(&self) -> Option<[Vec2; 4]> {
        self.frustum
    }

    /// Bumped by every rebuild of [`Self::marks`].
    #[must_use]
    pub const fn marks_generation(&self) -> u64 {
        self.marks_generation
    }

    /// The fog bytes, one per cell row-major: how far each cell darkens toward the background,
    /// from the level the world's fog field draws the cell at ([`fog_byte`]).
    #[must_use]
    pub fn fog(&self) -> &[u8] {
        &self.fog
    }

    /// Bumped by every rebuild of [`Self::fog`].
    #[must_use]
    pub const fn fog_generation(&self) -> u64 {
        self.fog_generation
    }

    /// A frame for an image of `side_px` pixels and `side_points` points that no egui sizes: for
    /// apps without a window, such as the allocation tests, which run the frame's systems alone.
    #[doc(hidden)]
    #[must_use]
    pub fn with_image_side(side_px: u32, side_points: f32) -> Self {
        Self {
            side_points,
            side_px,
            ..Self::default()
        }
    }

    /// Whether the terrain is drawn this frame.
    #[must_use]
    pub const fn terrain_on(&self) -> bool {
        self.terrain_on
    }

    /// Every growable buffer this frame retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that rebuilds reuse storage. Not part of the frame's
    /// interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "minimap.cells",
                self.cells.as_ptr().addr(),
                self.cells.capacity(),
            ),
            (
                "minimap.marks",
                self.marks.as_ptr().addr(),
                self.marks.capacity(),
            ),
            (
                "minimap.subjects",
                self.subjects.as_ptr().addr(),
                self.subjects.capacity(),
            ),
            (
                "minimap.selection_seen",
                self.selection_seen.as_ptr().addr(),
                self.selection_seen.capacity(),
            ),
            ("minimap.fog", self.fog.as_ptr().addr(), self.fog.capacity()),
        ]
        .into_iter()
    }
}

/// Registers the minimap. Added by [`ClientAppPlugin`](crate::ClientAppPlugin) after the HUD;
/// adds nothing at all unless the battle is presented to a player.
pub struct MinimapPlugin;

impl Plugin for MinimapPlugin {
    fn build(&self, app: &mut App) {
        if app.world().get_resource::<BattleProfile>() != Some(&BattleProfile::Player) {
            return;
        }
        app.init_resource::<MinimapFrame>()
            .init_resource::<MinimapIntent>()
            .init_resource::<alerts::AlertLog>()
            .init_resource::<MinimapSettings>()
            .init_resource::<MinimapStyleStatus>()
            .add_systems(Startup, load_minimap_style)
            .add_systems(
                Update,
                (
                    ensure_minimap_image
                        .before(crate::battle_hud::panels::battle_hud_system)
                        .in_set(BattleSet::CollectIntent),
                    collect_minimap_keys.in_set(BattleSet::CollectIntent),
                    (
                        apply_minimap_intent,
                        crate::battle_input::minimap_orders::collect_minimap_orders,
                    )
                        .chain()
                        .after(crate::battle_hud::panels::battle_hud_system)
                        .after(crate::input_policy::sample_input_ownership)
                        .after(crate::lab_ui_system)
                        .before(crate::battle_input::turns::take_turns)
                        .in_set(BattleSet::CollectIntent),
                    collect_alerts
                        .after(crate::battle_pipeline::driver::publish_combat_events)
                        .before(build_minimap_marks)
                        .in_set(BattleSet::Present),
                    (
                        prepare_minimap_frame,
                        build_minimap_marks,
                        refresh_minimap_fog,
                        update_minimap_frustum,
                    )
                        .chain()
                        .after(crate::camera_control_system)
                        .in_set(BattleSet::Present),
                    render::report_minimap_render_failure,
                ),
            );
        render::build_render(app);
    }

    fn finish(&self, app: &mut App) {
        if app.world().get_resource::<BattleProfile>() != Some(&BattleProfile::Player) {
            return;
        }
        render::finish_render(app);
    }
}

/// Loads the style from the runtime assets root, or records why it failed and ends the app with
/// an error: the minimap is never drawn from substitute values.
pub fn load_minimap_style(
    mut commands: Commands<'_, '_>,
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    mut status: ResMut<'_, MinimapStyleStatus>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match MinimapStyle::load(root.as_path()) {
        Ok(style) => commands.insert_resource(style),
        Err(error) => {
            error!("Minimap presentation failed: {error}");
            status.reject(&error);
            exit.send(AppExit::error());
        }
    }
}

/// Creates the minimap image, and its egui texture, at the square's size in physical pixels:
/// once, and again only when that size changes (a window or scale change).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn ensure_minimap_image(
    mut contexts: EguiContexts<'_, '_>,
    style: Option<Res<'_, MinimapStyle>>,
    hud: Res<'_, HudLayout>,
    mut frame: ResMut<'_, MinimapFrame>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    let Some(style) = style else {
        return;
    };
    if !hud.minimap {
        return;
    }
    let Some(pixels_per_point) = contexts.try_ctx_mut().map(|ctx| ctx.pixels_per_point()) else {
        return;
    };
    let side_px = physical_side(style.side_points, pixels_per_point);
    if frame.side_px == side_px && frame.image.is_some() {
        return;
    }
    if let Some(old) = frame.image.take() {
        contexts.remove_image(&old);
    }
    let handle = images.add(minimap_image(side_px));
    frame.texture = Some(contexts.add_image(handle.clone()));
    frame.image = Some(handle);
    frame.side_px = side_px;
    frame.side_points = style.side_points;
    frame.images_created += 1;
}

/// The physical pixel side of a square `side_points` egui points wide.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the product is positive and far below u32::MAX: a window's size in pixels"
)]
pub(crate) fn physical_side(side_points: f32, pixels_per_point: f32) -> u32 {
    (side_points * pixels_per_point).round().max(1.0) as u32
}

/// A `side` by `side` render target the minimap node draws and egui samples.
///
/// The asset keeps its bytes in the main world too (`RenderAssetUsages::default()`), against the
/// plan's render-world-only image (D-1): Bevy removes a render-world-only image from the main
/// world after extraction, and `bevy_egui` 0.33 drops the user texture of every removed image
/// (`free_egui_textures_system`), so egui would show nothing. The bytes are never modified, so
/// the image is extracted once.
fn minimap_image(side: u32) -> Image {
    let mut image = Image::new_fill(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, u8::MAX],
        MINIMAP_FORMAT,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC;
    image
}

/// Alt+T toggles the terrain, Alt+F the colour mode and Alt+G arms a ping, and Space jumps the
/// camera to the latest alert, then to each older one (S10), or to the revealed buildings of an
/// opponent ([`alerts::AlertLog::next_jump`]), while the world owns the keyboard.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn collect_minimap_keys(
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    ownership: Res<'_, InputOwnership>,
    mut settings: ResMut<'_, MinimapSettings>,
    mut log: ResMut<'_, alerts::AlertLog>,
    mut cameras: Query<'_, '_, &mut crate::RtsCamera>,
) {
    if !ownership.keyboard {
        return;
    }
    if !any_pressed(&keyboard, &ALT_MODIFIERS) {
        if keyboard.just_pressed(ALERT_JUMP_KEY) {
            if let Some(target) = log.next_jump() {
                for mut camera in &mut cameras {
                    camera.target = target;
                }
            }
        }
        return;
    }
    if keyboard.just_pressed(MINIMAP_PING_KEY) {
        log.arm_ping(true);
    }
    if keyboard.just_pressed(MINIMAP_TERRAIN_KEY) {
        settings.terrain = !settings.terrain;
    }
    if keyboard.just_pressed(MINIMAP_COLOR_KEY) {
        settings.color_mode = match settings.color_mode {
            ColorMode::Player => ColorMode::Team,
            ColorMode::Team => ColorMode::Player,
        };
    }
}

/// Brings the frame up to date: the layout for the current map and image, and the cell texels
/// when the session or the terrain changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn prepare_minimap_frame(
    mut frame: ResMut<'_, MinimapFrame>,
    settings: Res<'_, MinimapSettings>,
    session: Res<'_, BattleSession>,
    terrain: Option<Res<'_, TerrainState>>,
    material: Option<Res<'_, TerrainMaterialHandle>>,
    materials: Option<Res<'_, Assets<TerrainMaterial>>>,
    fields: Option<Res<'_, TerrainFieldImages>>,
) {
    let frame = frame.as_mut();
    frame.terrain_on = settings.terrain;
    frame.tick = session.frames.presented().tick.0;
    let Some(terrain) = terrain else {
        frame.layout = None;
        return;
    };
    let size = UVec2::new(terrain.map.width(), terrain.map.height());
    let key = CellsKey {
        generation: session.commands.generation(),
        revision: terrain.revision,
        size,
    };
    if frame.cells_key != Some(key) {
        terrain::write_cell_texels(&terrain.map, &mut frame.cells);
        frame.cells_key = Some(key);
        frame.cells_generation += 1;
        frame.map_size = size;
        frame.albedo = material
            .as_deref()
            .zip(materials.as_deref())
            .and_then(|(handle, materials)| materials.get(&handle.0))
            .map(|material| material.extension.albedo.clone());
        frame.splat = fields.as_deref().map(|fields| fields.splat.clone());
        frame.creep = fields
            .as_deref()
            .map(|fields| fields.creep_coverage.clone());
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "the image side is a window's size in pixels"
    )]
    let side = frame.side_px as f32;
    let layout = MinimapLayout::new(size.x, size.y, side);
    frame.layout = layout;
}

/// What the marks builder reads besides the frame.
#[derive(bevy::ecs::system::SystemParam)]
pub struct MarkInputs<'w> {
    settings: Res<'w, MinimapSettings>,
    style: Option<Res<'w, MinimapStyle>>,
    session: Res<'w, BattleSession>,
    fog: Option<Res<'w, BattleFog>>,
    palette: Option<Res<'w, PlayerPalette>>,
    objects: Option<Res<'w, MapPresentation>>,
    terrain: Option<Res<'w, TerrainState>>,
    selection: Res<'w, BattleSelection>,
    model: Option<Res<'w, crate::battle_hud::model::HudModel>>,
    alerts: Option<Res<'w, alerts::AlertLog>>,
}

/// Rebuilds the marks when the presented tick, the fog, the map's billboards, the selection, the
/// colour mode or the layout changed, and never otherwise (plan `2026-12-01-minimap` D-5).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn build_minimap_marks(mut frame: ResMut<'_, MinimapFrame>, inputs: MarkInputs<'_>) {
    let frame = frame.as_mut();
    let (Some(layout), Some(style)) = (frame.layout, inputs.style.as_deref()) else {
        return;
    };
    let fog = inputs.fog.as_deref();
    let key = MarksKey {
        generation: inputs.session.commands.generation(),
        tick: inputs.session.frames.presented().tick.0,
        refills: fog.map_or(0, BattleFog::refills),
        map_tick: inputs.objects.as_deref().and_then(|objects| objects.tick),
        mode: inputs.settings.color_mode,
        layout,
        alerts: inputs
            .alerts
            .as_deref()
            .map_or(0, alerts::AlertLog::generation),
    };
    let selection = inputs.selection.ids();
    if frame.marks_key == Some(key) && frame.selection_seen.as_slice() == selection {
        return;
    }
    frame.selection_seen.clear();
    frame.selection_seen.extend_from_slice(selection);
    let sources = marks::MarkSources {
        layout,
        style,
        mode: key.mode,
        viewer: fog.and_then(BattleFog::viewer),
        fog,
        bubbles: &inputs.session.frames.presented().bubbles,
        catalog: inputs.session.world().map(|world| &world.catalog),
        palette: inputs.palette.as_deref(),
        objects: inputs
            .objects
            .as_deref()
            .map_or(&[], |objects| objects.objects.as_slice()),
        nodes: inputs
            .terrain
            .as_deref()
            .map_or(&[], |terrain| terrain.map.resources()),
        selected: selection,
        snapshots: fog.map_or(&[], BattleFog::attack_snapshots),
        rallies: inputs
            .model
            .as_deref()
            .map_or(&[], |model| model.view.rallies.as_slice()),
        order_paths: inputs
            .model
            .as_deref()
            .map_or(&[], |model| model.view.order_paths.as_slice()),
        alerts: inputs.alerts.as_deref(),
        tick: key.tick,
    };
    marks::build_marks(
        &sources,
        &mut frame.order_paths,
        &mut frame.marks,
        &mut frame.subjects,
    );
    frame.marks_key = Some(key);
    frame.marks_generation += 1;
}

/// Rebuilds the fog bytes from the world's [`FogField`] whenever its shown levels moved or the
/// map changed size (plan `2026-12-01-minimap` D-4; plan `2026-12-02-fog-of-war-presentation`
/// D-1, WP3): each cell's byte is `minimap.ron`'s `fog_darkening` at the level the world draws
/// the cell at ([`fog_byte`]), so the minimap and the world show one fog and fade together. A
/// field that does not cover this map reads as unexplored, so the minimap fails closed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_minimap_fog(
    mut frame: ResMut<'_, MinimapFrame>,
    style: Option<Res<'_, MinimapStyle>>,
    field: Option<Res<'_, FogField>>,
) {
    let frame = frame.as_mut();
    let (Some(style), Some(field)) = (style.as_deref(), field.as_deref()) else {
        return;
    };
    let Some(levels) = field.fog_levels() else {
        return;
    };
    let size = frame.map_size;
    let key = (field.generation(), size);
    if frame.fog_key == Some(key) {
        return;
    }
    let bytes = fog_bytes(style.fog_darkening, levels);
    let cells = size.x as usize * size.y as usize;
    frame.fog.clear();
    if field.size() == size {
        frame.fog.extend(
            field
                .levels()
                .iter()
                .map(|level| bytes[usize::from(*level)]),
        );
    } else {
        frame
            .fog
            .resize(cells, bytes[usize::from(levels.unexplored)]);
    }
    frame.fog_key = Some(key);
    frame.fog_generation += 1;
}

/// The minimap's fog byte of a cell the world draws at fog level `level`: how far the cell
/// darkens toward the background, `darkening` at that level ([`FogDarkening::of_level`]) as a
/// byte. The one function both views' fog goes through (plan
/// `2026-12-02-fog-of-war-presentation` F-8).
#[must_use]
pub fn fog_byte(darkening: FogDarkening, levels: FogLevels, level: u8) -> u8 {
    unit_byte(darkening.of_level(levels, level))
}

/// [`fog_byte`] of every level.
// PERFORMANCE RATIONALE:
// Why: The fog fades in most pictures of a match, and each such picture gives every cell of the map
// its byte: an interpolation and a rounding per cell took 0.4 million instructions a picture.
// What: The bytes of the 256 levels, worked out once per rebuild; a cell looks its byte up.
// Trade-off: 256 bytes on the stack, also for a map with fewer cells than levels.
fn fog_bytes(darkening: FogDarkening, levels: FogLevels) -> [u8; 256] {
    let mut level = 0;
    [0; 256].map(|_: u8| {
        let byte = fog_byte(darkening, levels, level);
        level = level.wrapping_add(1);
        byte
    })
}

/// What [`collect_alerts`] reads besides the log.
#[derive(bevy::ecs::system::SystemParam)]
pub struct AlertInputs<'w> {
    session: ResMut<'w, BattleSession>,
    fog: Option<Res<'w, BattleFog>>,
    style: Option<Res<'w, MinimapStyle>>,
    feed: Option<ResMut<'w, crate::battle_hud::feed::BattleFeed>>,
    time: Res<'w, Time>,
    hud: Option<Res<'w, crate::battle_hud::model::HudModel>>,
}

/// Raises "under attack" alerts from the damage the presented ticks dealt to the viewer's units,
/// records the struck units for their flash, and prunes what ended (plan `2026-12-01-minimap`
/// D-13; plan `2026-12-02-small-fixes-round` N-3, B-248). The struck entities come from the
/// timeline's queue ([`crate::battle_pipeline::timeline::BattleFrameState::pop_presented_struck`]),
/// each on the tick its damage landed, as 5.0.14 alerts on damage (`core` AlertData:22–35): a
/// projectile's alert comes on arrival, damage over time alerts on each damaging tick, and a unit
/// killed by its first hit still alerts. The queue is drained on every frame, so it never grows
/// while no viewer or style is present. The structure alerts of the frame's ticks
/// ([`BattleSession::structure_alerts`]) that reach the viewer each add a completion alert and a
/// feed line naming the structure (plan `2026-12-09-nydus-network` D-11, Amendment 1). A
/// building order of the viewer's that the frame's ticks ended without a building marks its site.
/// A new session starts an empty log. Once the match is decided nothing is raised any more
/// ([`HudModel::settled`](crate::battle_hud::model::HudModel::settled)).
pub fn collect_alerts(
    mut inputs: AlertInputs<'_>,
    mut log: ResMut<'_, alerts::AlertLog>,
    mut session_seen: Local<'_, Option<SessionGeneration>>,
) {
    let generation = inputs.session.commands.generation();
    if *session_seen != generation {
        *session_seen = generation;
        log.clear();
    }
    let settled = inputs.hud.as_deref().is_some_and(|hud| hud.settled);
    let viewer = inputs.fog.as_deref().and_then(BattleFog::viewer);
    let viewer = viewer.filter(|_| !settled);
    let style = inputs.style.as_deref();
    let now = inputs.time.elapsed_secs();
    let tick = inputs.session.frames.presented().tick.0;
    while let Some(strike) = inputs.session.frames.pop_presented_struck() {
        let (Some(style), Some(viewer)) = (style, viewer) else {
            continue;
        };
        if strike.owner != viewer {
            continue;
        }
        let (kind, text) = if strike.structure {
            (alerts::AlertKind::Town, &style.alerts.text_town)
        } else {
            (alerts::AlertKind::Unit, &style.alerts.text_unit)
        };
        let at = Vec2::from(strike.at);
        if log.record_strike(
            &style.alerts,
            strike.entity,
            kind,
            at,
            (strike.tick.0, tick),
        ) {
            if let Some(feed) = inputs.feed.as_deref_mut() {
                feed.begin_line(crate::battle_hud::feed::FeedTone::Notice, now)
                    .push_str(text);
                feed.fold_repeat();
            }
        }
    }
    if let (Some(style), Some(viewer)) = (style, viewer) {
        if let Some(world) = inputs.session.world() {
            record_completions(
                world,
                &inputs.session.structure_alerts,
                inputs.feed.as_deref_mut(),
                &mut log,
                (style, viewer),
                (tick, now),
            );
        }
    }
    if let (Some(style), Some(viewer)) = (style, viewer) {
        record_given_up_tasks(&inputs.session, &mut log, (style, viewer), tick);
    }
    if let Some(style) = style {
        follow_revealed(
            &inputs.session,
            inputs.fog.as_deref(),
            &mut log,
            (style, viewer),
            tick,
        );
        log.prune(style, tick);
    }
}

/// Tells `log` which opponents of `viewer` are revealed for want of a town hall, and which of
/// their structures the minimap draws. Without a viewer, or once the match is decided, none are.
fn follow_revealed(
    session: &BattleSession,
    fog: Option<&BattleFog>,
    log: &mut alerts::AlertLog,
    (style, viewer): (&MinimapStyle, Option<PlayerId>),
    tick: u32,
) {
    let frame = session.frames.presented();
    let owners = viewer.map_or(0, |viewer| {
        crate::battle_hud::match_notices::revealed_opponents(frame, viewer)
    });
    let catalog = session.world().map(|world| &world.catalog);
    let bubbles = if owners == 0 {
        &[]
    } else {
        frame.bubbles.as_slice()
    };
    let structures = bubbles.iter().filter(|bubble| {
        let owner = 1_u64.checked_shl(u32::from(bubble.owner.0));
        owner.is_some_and(|bit| owners & bit != 0)
            && bubble.shape.footprint().is_some()
            && marks::listed(fog, catalog, bubble)
    });
    let places = structures.map(|bubble| revealed::Place {
        id: bubble.entity_id,
        at: Vec2::new(bubble.world_pos[0], bubble.world_pos[1]),
    });
    log.follow_revealed(&style.alerts, owners, places, tick);
}

/// Marks on the minimap the site of each building order of `viewer`'s that the frame's ticks
/// ended without a building, and where a unit that could not get to another task now stands. The
/// feed says why.
fn record_given_up_tasks(
    session: &BattleSession,
    log: &mut alerts::AlertLog,
    (style, viewer): (&MinimapStyle, PlayerId),
    tick: u32,
) {
    let Some(world) = session.world() else {
        return;
    };
    for event in session.task_events.iter().filter(|e| e.owner == viewer) {
        let Some(site) = event.build else {
            let gave_up = matches!(event.kind, TaskEventKind::Unreachable(_));
            if let Some(unit) = world.entities.get(&event.entity).filter(|_| gave_up) {
                let at = Vec2::new(unit.position.x.to_f32(), unit.position.y.to_f32());
                log.record_task_given_up(&style.alerts, at, tick);
            }
            continue;
        };
        let centre = world
            .catalog
            .get(site.structure)
            .ok()
            .and_then(|structure| {
                crate::battle_input::command_mode::site_center(
                    world,
                    structure,
                    (site.cell_x, site.cell_y),
                )
            });
        if let Some(centre) = centre {
            log.record_dropped_build(&style.alerts, Vec2::new(centre.x, centre.z), tick);
        }
    }
}

/// Adds one completion alert and one feed line (`text_completion` with the structure's catalog
/// display name for `{name}`) for each structure alert of the frame's ticks that reaches
/// `viewer` by the simulation's rule, among `raised` (the frame's alerts with their owners,
/// [`BattleSession::structure_alerts`]). Allocation-free once the feed's lines are warm.
fn record_completions(
    world: &SimWorld,
    raised: &[(PlayerId, sim_types::StructureAlertView)],
    mut feed: Option<&mut crate::battle_hud::feed::BattleFeed>,
    log: &mut alerts::AlertLog,
    (style, viewer): (&MinimapStyle, PlayerId),
    (tick, now): (u32, f32),
) {
    let completion = &style.alerts.completion;
    for (owner, alert) in raised {
        if !SimWorld::structure_alert_reaches(*owner, viewer) {
            continue;
        }
        log.record_completion(Vec2::from(alert.position), tick);
        let Some(feed) = feed.as_deref_mut() else {
            continue;
        };
        let name = world
            .catalog
            .get(alert.unit_type)
            .map_or("", |archetype| archetype.display_name.as_str());
        let line = feed.begin_line(crate::battle_hud::feed::FeedTone::Notice, now);
        line.push_str(&completion.text_before);
        line.push_str(name);
        line.push_str(&completion.text_after);
        feed.fold_repeat();
    }
}

/// Centres the camera where the minimap's left button points (plan `2026-12-01-minimap` D-7).
/// `camera_control_system` clamps the target and eases the height as for any move. A jump
/// cancels a middle-button camera drag in progress, so the two never fight.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn apply_minimap_intent(
    intent: Res<'_, MinimapIntent>,
    mut cameras: Query<'_, '_, &mut crate::RtsCamera>,
    mut drag: ResMut<'_, crate::camera_drag::CameraDragState>,
    mut log: ResMut<'_, alerts::AlertLog>,
    style: Option<Res<'_, MinimapStyle>>,
    session: Res<'_, BattleSession>,
) {
    if let (Some(at), Some(style)) = (intent.ping, style.as_deref()) {
        log.ping(&style.alerts, at, session.frames.presented().tick.0);
        log.arm_ping(false);
    }
    let Some(target) = intent.look_at else {
        return;
    };
    for mut camera in &mut cameras {
        camera.target = target;
    }
    drag.interrupt();
}

/// Casts the camera's view onto the ground it looks at, every frame (plan `2026-12-01-minimap`
/// D-8). The pose is the one `camera_control_system` just computed, so the trapezoid matches the
/// frame the world draws.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_minimap_frustum(
    mut frame: ResMut<'_, MinimapFrame>,
    style: Option<Res<'_, MinimapStyle>>,
    cameras: Query<'_, '_, (&Camera, &Transform, &crate::RtsCamera)>,
) {
    let frame = frame.as_mut();
    frame.frustum = style.as_deref().and_then(|style| {
        let (camera, transform, rts) = cameras.get_single().ok()?;
        frustum::ground_trapezoid(
            camera,
            &GlobalTransform::from(*transform),
            rts.look_at_y,
            style.frustum_max_distance,
        )
    });
}

/// `value` in `[0, 1]` as the nearest byte.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to [0, 1] first, so the product is in [0, 255]"
)]
fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use crate::battle_hud::feed::BattleFeed;
    use sim_map::{CliffLevel, MapCell};
    use sim_types::StructureAlertView;
    use style::MINIMAP_STYLE_PATH;

    fn style() -> MinimapStyle {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .join(MINIMAP_STYLE_PATH);
        let text = std::fs::read_to_string(&path).expect("the shipped style");
        MinimapStyle::from_text(&path, &text).expect("the shipped style is valid")
    }

    /// C-4 (plan `2026-12-09-nydus-network` D-11, Amendment 1, A1.2 and A1.3): the completion of
    /// an enemy's alerting structure adds one alert-log entry, with no ping, and one feed line
    /// naming the structure by its catalog name; the owner's own completion adds neither.
    #[test]
    fn an_enemy_completion_adds_one_alert_without_a_ping_and_one_line() {
        let map = sim_map::GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))
            .expect("a flat map");
        let world = sim_fixtures::world(map, 3);
        let alerting = world
            .catalog
            .archetypes()
            .find(|archetype| archetype.foundation.completion_alert)
            .expect("the shipped catalog has an alerting structure");
        let style = style();
        let (me, foe) = (PlayerId(0), PlayerId(1));
        let raised = [
            (
                foe,
                StructureAlertView {
                    unit_type: alerting.unit_type_id,
                    position: [12.5, 20.5],
                },
            ),
            (
                me,
                StructureAlertView {
                    unit_type: alerting.unit_type_id,
                    position: [3.5, 3.5],
                },
            ),
        ];
        let (mut feed, mut log) = (BattleFeed::default(), alerts::AlertLog::default());
        record_completions(
            &world,
            &raised,
            Some(&mut feed),
            &mut log,
            (&style, me),
            (40, 1.0),
        );
        let completion = &style.alerts.completion;
        assert_eq!(log.alerts().len(), 1, "the owner's own adds nothing");
        assert_eq!(log.alerts()[0].kind, alerts::AlertKind::Completion);
        assert_eq!(log.alerts()[0].at, Vec2::new(12.5, 20.5));
        assert_eq!(log.alerts()[0].tick, 40);
        assert_eq!(log.pings(), [], "no ring: the alert is not a ping");
        let lines: Vec<_> = feed.lines().map(|line| line.text.clone()).collect();
        let expected = format!(
            "{}{}{}",
            completion.text_before, alerting.display_name, completion.text_after
        );
        assert_eq!(lines, [expected]);
    }
}
