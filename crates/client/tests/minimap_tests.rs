//! The minimap through public client APIs and the production plugin, without a GPU (plan
//! `2026-12-01-minimap` §6, M-1 to M-11).
//!
//! # Responsibility
//! - M-1: [`MinimapLayout`] maps the map onto the image and back, letterboxes a map that is not
//!   square and clamps to the camera's bound.
//! - M-2: the cell texels of the shipped maps encode height, walkability and cliff edges exactly,
//!   and the production frame rebuilds them only when the terrain's revision moves.
//! - M-3: the shipped `minimap.ron` loads from the runtime path, and a bad value names the file
//!   and the field.
//! - M-4: the marks follow the world's presence rule under fog, are sized from footprints and
//!   radii, coloured by player or team and drawn resources, structures, units.
//! - M-2′: the terrain encodes no structure: walkability under a structure is its prior flags.
//! - M-5: the frustum is the viewport's ground trapezoid, shrinks with zoom, follows a pan and is
//!   never cut at the shipped zoom range.
//! - M-6: a left press or drag on the minimap moves the camera, selects nothing, starts no box and
//!   cancels a middle-button drag.
//! - M-7: a right press on the minimap is the world's right click at the aim picked there (ground,
//!   mineral, enemy in sight, enemy in fog, a structure's rally, Shift); a mode aims or is
//!   cancelled; nothing orders without a selection or after the match; a rally and a right press
//!   pass over the player's own soldiers; an armed attack goes to the place under any square.
//! - M-8: strikes on the viewer's units raise alerts by 5.0.14's overlap rule, with a ping, a feed
//!   line and the struck flash; Space cycles them; Alt + click and the ping key ping.
//! - M-9: B-183's attacker snapshot is a square of its owner while the view lists it, never picked.
//! - M-10: the selected structures' rallies are lines from the structure through its waypoints.
//! - M-11: the sandbox has no minimap at all; the default layout puts it inside the command panel
//!   with the world rectangle unchanged; a layout without the panel draws it alone, reserving
//!   nothing.
//! - F-8 (plan `2026-12-02-fog-of-war-presentation` WP3): the minimap's fog byte of every cell is
//!   the minimap's darkening of the level the world's fog field draws it at, through the fades a
//!   staged view starts; settled, both are one function of the cell's state.
//! - The shipped shader parses and validates as WGSL, with the entry points the pipelines name.
//!
//! Marks are compared bit for bit: the builder is a pure function, so a mark's centre and colour
//! are exactly what the layout and the palette give.
//!
//! # How it fits
//! The app tests boot the production client with `support/battle_harness.rs` (no window, no
//! renderer; egui runs and records rectangles). Pixels are proven in `minimap_gpu_tests.rs`.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::single_match_else
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/attack_snapshot_stage.rs"]
mod attack_snapshot_stage;

use std::path::{Path, PathBuf};

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::render::render_resource::TextureUsages;
use bevy::window::CursorMoved;
use client::battle_hud::{HudGeometry, HudLayout};
use client::battle_input::command_mode::CommandMode;
use client::battle_input::order_path_bundles::OrderPathBundles;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::fog_field::FogField;
use client::battle_pipeline::session::BattleSession;
use client::battle_selection::BattleSelection;
use client::fog_of_war::look::FogOfWarLook;
use client::minimap::layout::{MinimapLayout, EDGE_INSET};
use client::minimap::marks::{build_marks, MarkSources, MARK_SEGMENT, MARK_SQUARE};
use client::minimap::style::{MinimapStyle, MinimapStyleError, MINIMAP_STYLE_PATH};
use client::minimap::terrain::{write_cell_texels, CELL_TEXEL_BYTES};
use client::minimap::{
    fog_byte, ColorMode, MinimapFrame, MinimapMark, MinimapSettings, MINIMAP_FORMAT,
};
use client::player_presentation::PlayerPalette;
use client::runtime_battle::MapPresentation;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::terrain::TerrainState;
use client::{ClientMode, RtsCamera};
use sim_map::grid::{CellFlags, GameMap, TerrainKind};
use sim_map::validation::CellRect;
use sim_types::snapshot::BubbleRenderInstance;
use sim_types::{
    Concealment, EntityId, PlayerCommand, PlayerId, RallyTarget, ResourceNodeId, UnitOrder,
    VisibilityState,
};

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

// --- M-1: the layout -----------------------------------------------------------------------------

#[test]
fn m1_the_layout_round_trips_letterboxes_and_clamps() {
    for (width, height, side) in [
        (64_u32, 64_u32, 172.0_f32),
        (128, 128, 172.0),
        (96, 64, 172.0),
    ] {
        let layout = MinimapLayout::new(width, height, side).expect("a layout");
        let (w, h) = (width as f32, height as f32);
        for i in 0..=16 {
            for j in 0..=16 {
                let point = Vec2::new(w * i as f32 / 16.0, h * j as f32 / 16.0);
                let back = layout.to_world(layout.to_minimap(point));
                assert!(
                    back.distance(point) < 1e-4,
                    "{width}x{height}: {point} came back as {back}"
                );
            }
        }
        // The map's corners map to the edges of the map rectangle, which touches the image's
        // edges along the longer side and the letterbox along the shorter.
        let origin = layout.to_minimap(Vec2::ZERO);
        let far = layout.to_minimap(Vec2::new(w, h));
        assert_eq!(origin, layout.offset);
        assert!((far.x - (side - layout.offset.x)).abs() < 1e-3, "{far}");
        assert!((far.y - (side - layout.offset.y)).abs() < 1e-3, "{far}");
        assert!(layout.contains(origin + Vec2::splat(0.5)));
        // The camera's own bound.
        let clamped = layout.to_world_clamped(Vec2::new(-50.0, side + 50.0));
        assert_eq!(clamped, Vec2::new(EDGE_INSET, h - EDGE_INSET));
    }
    let wide = MinimapLayout::new(96, 64, 172.0).expect("a layout");
    assert!(
        wide.offset.y > 1.0,
        "a wide map is letterboxed: {:?}",
        wide.offset
    );
    assert_eq!(wide.offset.x, 0.0);
    assert!(
        !wide.contains(Vec2::new(86.0, wide.offset.y * 0.5)),
        "the top band"
    );
    assert!(
        !wide.contains(Vec2::new(86.0, 172.0 - wide.offset.y * 0.5)),
        "the bottom band"
    );
    assert!(wide.contains(Vec2::new(86.0, 86.0)));
}

// --- M-2: the cell texels ------------------------------------------------------------------------

/// The shipped map at `path` beneath the assets root.
fn shipped_map(path: &str) -> GameMap {
    sim_map::map_format::MapFile::load(&assets().join(path))
        .expect("the shipped map loads")
        .decode()
        .expect("the shipped map decodes")
        .to_game_map()
        .expect("the shipped map builds")
}

/// The texel of cell `(x, y)`.
fn texel(texels: &[u8], map: &GameMap, x: u32, y: u32) -> [u8; 4] {
    let index = (y * map.width() + x) as usize * CELL_TEXEL_BYTES;
    texels[index..index + CELL_TEXEL_BYTES]
        .try_into()
        .expect("four bytes")
}

/// The cells of `map` as `(x, y, cell)`.
fn cells(map: &GameMap) -> impl Iterator<Item = (u32, u32, &sim_map::grid::MapCell)> + '_ {
    (0..map.height()).flat_map(move |y| {
        (0..map.width()).map(move |x| (x, y, map.cell(x, y).expect("in bounds")))
    })
}

/// Whether flat cell `(x, y)` has a flat 4-neighbour on a lower level: the definition, written
/// again here so that the test does not read the code it checks.
fn expected_edge(map: &GameMap, x: u32, y: u32) -> bool {
    let cell = map.cell(x, y).expect("in bounds");
    if cell.ramp.is_some() {
        return false;
    }
    let neighbours = [
        (x.wrapping_add(1), y),
        (x.wrapping_sub(1), y),
        (x, y.wrapping_add(1)),
        (x, y.wrapping_sub(1)),
    ];
    neighbours.into_iter().any(|(nx, ny)| {
        map.cell(nx, ny)
            .is_ok_and(|other| other.ramp.is_none() && other.cliff_level < cell.cliff_level)
    })
}

#[test]
fn m2_the_cell_texels_encode_the_shipped_maps() {
    for path in [
        "maps/showcase_canyon.scmap.ron",
        "maps/default_arena.scmap.ron",
    ] {
        let map = shipped_map(path);
        let mut texels = Vec::new();
        write_cell_texels(&map, &mut texels);
        assert_eq!(
            texels.len(),
            (map.width() * map.height()) as usize * CELL_TEXEL_BYTES
        );
        let mut level_red: [Option<u8>; 4] = [None; 4];
        let (mut ramps, mut edges) = (0, 0);
        for (x, y, cell) in cells(&map) {
            let [red, green, blue, alpha] = texel(&texels, &map, x, y);
            assert_eq!(alpha, 255);
            let walkable = cell.flags.contains(CellFlags::GROUND_PATHABLE)
                && cell.terrain_kind != TerrainKind::Abyss;
            assert_eq!(green == 255, walkable, "{path} ({x}, {y}) G");
            assert!(green == 0 || green == 255);
            let edge = expected_edge(&map, x, y);
            assert_eq!(blue == 255, edge, "{path} ({x}, {y}) B");
            edges += usize::from(edge);
            let level = usize::from(cell.cliff_level.0);
            if cell.ramp.is_none() {
                // Every flat cell of a level holds the same height.
                let seen = level_red[level].get_or_insert(red);
                assert_eq!(*seen, red, "{path} ({x}, {y}) R on level {level}");
            } else {
                ramps += 1;
                let low = (level as f32 / 3.0 * 255.0).round() as u8;
                let high = ((level + 1) as f32 / 3.0 * 255.0).round() as u8;
                assert!(
                    low < red && red < high,
                    "{path} ramp ({x}, {y}): R {red} not strictly between {low} and {high}"
                );
            }
        }
        let flat: Vec<u8> = level_red.iter().flatten().copied().collect();
        assert!(flat.len() >= 2, "{path} has several levels: {level_red:?}");
        assert!(
            flat.windows(2).all(|pair| pair[0] < pair[1]),
            "{path}: R orders with the level: {level_red:?}"
        );
        assert!(
            ramps > 0 && edges > 0,
            "{path}: {ramps} ramps, {edges} edges"
        );
    }
}

/// Boots the shipped skirmish under the player's profile.
fn skirmish() -> Harness {
    Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO)
}

fn frame(harness: &Harness) -> &MinimapFrame {
    harness.app.world().resource::<MinimapFrame>()
}

#[test]
fn m2_the_frame_rebuilds_cells_only_when_the_revision_moves() {
    let mut harness = skirmish();
    harness.step(4);
    let built = frame(&harness).cells_generation();
    assert!(built > 0, "the cells are built for the battle's map");
    let expected = {
        let terrain = harness.app.world().resource::<TerrainState>();
        let mut texels = Vec::new();
        write_cell_texels(&terrain.map, &mut texels);
        texels
    };
    assert_eq!(frame(&harness).cells(), expected.as_slice());
    harness.resume();
    harness.step(20);
    assert_eq!(
        frame(&harness).cells_generation(),
        built,
        "ticks, frames and camera moves do not rebuild the cells"
    );
    harness
        .app
        .world_mut()
        .resource_mut::<TerrainState>()
        .mark_dirty(CellRect {
            min: (0, 0),
            max_inclusive: (0, 0),
        });
    harness.step(2);
    assert_eq!(frame(&harness).cells_generation(), built + 1);
    harness.step(4);
    assert_eq!(frame(&harness).cells_generation(), built + 1);
}

/// Whether a cell with `flags` and `kind` is walkable ground: the G channel's definition.
fn walkable(flags: CellFlags, kind: TerrainKind) -> bool {
    flags.contains(CellFlags::GROUND_PATHABLE) && kind != TerrainKind::Abyss
}

/// M-2′ (Amendment 1, A1.9): the terrain encodes no structure. Under every start structure of
/// every player on the shipped skirmish, G is the cell's walkability before placement, which is
/// walkable ground, so the enemy's start structure is not drawn into the terrain.
#[test]
fn m2_prime_the_terrain_shows_no_start_structure() {
    let mut harness = skirmish();
    harness.step(4);
    let terrain = harness.app.world().resource::<TerrainState>();
    let map = &terrain.map;
    let texels = frame(&harness).cells();
    let owners: std::collections::BTreeSet<PlayerId> = harness
        .app
        .world()
        .resource::<BattleSession>()
        .world()
        .expect("a live world")
        .entities
        .values()
        .filter(|entity| map.structures().contains_key(&entity.id))
        .map(|entity| entity.owner)
        .collect();
    assert!(
        owners.contains(&LOCAL_PLAYER) && owners.contains(&ENEMY),
        "both players start with structures: {owners:?}"
    );
    let (mut checked, mut open) = (0, 0);
    for placed in map.structures().values() {
        let mut prior = placed.prior_flags.iter();
        for dy in 0..u32::from(placed.height) {
            for dx in 0..u32::from(placed.width) {
                let (x, y) = (placed.top_left.0 + dx, placed.top_left.1 + dy);
                let flags = *prior.next().expect("one prior flag per footprint cell");
                let kind = map.cell(x, y).expect("in bounds").terrain_kind;
                let green = texel(texels, map, x, y)[1];
                assert_eq!(
                    green == u8::MAX,
                    walkable(flags, kind),
                    "structure {:?} cell ({x}, {y}): G follows the prior flags",
                    placed.id
                );
                checked += 1;
                open += usize::from(green == u8::MAX);
            }
        }
    }
    assert!(
        checked > 0 && open == checked,
        "every start structure stands on walkable ground, drawn as such: {open} of {checked}"
    );
}

/// M-2′: an authored unwalkable cell beside a structure stays unwalkable, and the structure's own
/// cells read their prior flags.
#[test]
fn m2_prime_an_unwalkable_cell_beside_a_structure_stays_unwalkable() {
    use sim_map::footprint::StructureFootprint;
    use sim_map::grid::{CliffLevel, MapCell};
    let mut map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0))).expect("a map");
    map.cell_mut(5, 3)
        .expect("in bounds")
        .flags
        .remove(CellFlags::GROUND_PATHABLE);
    map.place_structure(EntityId(7), (2, 2), StructureFootprint::square(3, 3))
        .expect("the footprint is open");
    let mut texels = Vec::new();
    write_cell_texels(&map, &mut texels);
    for y in 2..5 {
        for x in 2..5 {
            assert_eq!(
                texel(&texels, &map, x, y)[1],
                u8::MAX,
                "({x}, {y}) under it"
            );
        }
    }
    assert_eq!(
        texel(&texels, &map, 5, 3)[1],
        0,
        "the authored cell beside it"
    );
    assert_eq!(texel(&texels, &map, 6, 3)[1], u8::MAX, "open ground");
}

// --- M-3: the style ------------------------------------------------------------------------------

#[test]
fn m3_the_shipped_style_loads_from_the_runtime_path() {
    let root = client::ResolvedAssetsRoot::from_directory(&assets()).expect("the assets root");
    let style = MinimapStyle::load(root.as_path()).expect("the shipped minimap.ron is valid");
    assert!(style.side_points > 0.0);
    assert_eq!(style.level_brightness.len(), 4);
}

#[test]
fn m3_each_bad_value_names_the_file_and_the_field() {
    let path = assets().join(MINIMAP_STYLE_PATH);
    let shipped = std::fs::read_to_string(&path).expect("the shipped file");
    let cases = [
        (
            "background: (0.0, 0.0, 0.0)",
            "background: (0.0, 1.5, 0.0)",
            "background",
        ),
        (
            "level_brightness: [0.55, 0.70, 0.85, 1.0]",
            "level_brightness: [0.55, 0.70, 0.85]",
            "level_brightness",
        ),
        (
            "unpathable_color: (0.06, 0.06, 0.08)",
            "unpathable_color: (0.06, NaN, 0.08)",
            "unpathable_color",
        ),
        ("edge_mix: 0.6", "edge_mix: 1.6", "edge_mix"),
        // M-3′ (Amendment 1): a remembered structure's opacity is a share.
        (
            "remembered_alpha: 1.0",
            "remembered_alpha: 1.5",
            "remembered_alpha",
        ),
        ("flash_ticks: 75", "flash_ticks: 0", "flash_ticks"),
        // B-249: an order path's width is positive.
        ("order_path_px: 1.0", "order_path_px: 0.0", "order_path_px"),
        (
            "ring_radius_px: (4.0, 14.0)",
            "ring_radius_px: (14.0, 4.0)",
            "alerts",
        ),
    ];
    for (good, bad, field) in cases {
        assert!(shipped.contains(good), "the shipped file holds `{good}`");
        let text = shipped.replace(good, bad);
        match MinimapStyle::from_text(&path, &text) {
            Err(error @ MinimapStyleError::Value { field: named, .. }) => {
                assert_eq!(named, field);
                let message = error.to_string();
                assert!(message.contains("minimap.ron"), "{message}");
                assert!(message.contains(field), "{message}");
            }
            other => panic!("`{bad}` must be refused as a bad `{field}`, got {other:?}"),
        }
    }
    let missing = MinimapStyle::load(Path::new("/nonexistent-minimap-root"));
    assert!(
        matches!(
            &missing,
            Err(MinimapStyleError::Io { path, .. }) if path.ends_with(MINIMAP_STYLE_PATH)
        ),
        "{missing:?}"
    );
}

// --- M-11: where it sits -------------------------------------------------------------------------

fn hud(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

/// The world camera's viewport as `(x, y, width, height)` in physical pixels.
fn viewport(harness: &mut Harness) -> (u32, u32, u32, u32) {
    let world = harness.app.world_mut();
    let camera = world
        .query_filtered::<&Camera, With<RtsCamera>>()
        .single(world);
    let viewport = camera.viewport.clone().expect("a world viewport");
    (
        viewport.physical_position.x,
        viewport.physical_position.y,
        viewport.physical_size.x,
        viewport.physical_size.y,
    )
}

/// Images shaped like the minimap's render target, but for the command panel's pictures, which are
/// labelled.
fn minimap_like_images(harness: &Harness) -> usize {
    harness
        .app
        .world()
        .resource::<Assets<Image>>()
        .iter()
        .filter(|(_, image)| {
            image.texture_descriptor.label.is_none()
                && image.texture_descriptor.format == MINIMAP_FORMAT
                && image
                    .texture_descriptor
                    .usage
                    .contains(TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC)
        })
        .count()
}

#[test]
fn m11_the_sandbox_has_no_minimap() {
    let harness = Harness::battle();
    let world = harness.app.world();
    assert!(world.get_resource::<MinimapFrame>().is_none(), "no frame");
    assert!(world.get_resource::<MinimapStyle>().is_none(), "no style");
    let schedules = world.resource::<Schedules>();
    let names: Vec<String> = schedules
        .iter()
        .flat_map(|(_, schedule)| {
            schedule
                .graph()
                .systems()
                .map(|(_, system, _)| system.name().into_owned())
                .collect::<Vec<_>>()
        })
        .filter(|name| name.contains("minimap"))
        .collect();
    assert_eq!(names, Vec::<String>::new(), "no minimap system");
    assert_eq!(minimap_like_images(&harness), 0, "no minimap image");
    assert_eq!(hud(&harness).minimap, None);
}

#[test]
fn m11_the_default_layout_puts_the_minimap_in_the_panel_and_keeps_the_world() {
    let mut harness = skirmish();
    harness.step(2);
    let geometry = hud(&harness);
    let bottom = geometry.bottom.expect("the command panel");
    let minimap = geometry.minimap.expect("the minimap is drawn");
    let selection = geometry.selection_column.expect("the selection column");
    assert!(
        bottom.contains_rect(minimap),
        "{minimap:?} inside {bottom:?}"
    );
    assert!(minimap.right() <= selection.left(), "left of the columns");
    assert!(
        (minimap.left() - bottom.left()) < 16.0,
        "at the bottom left"
    );
    let style = harness.app.world().resource::<MinimapStyle>();
    assert_eq!(minimap.width(), style.side_points);
    assert_eq!(minimap.height(), style.side_points);
    // The base commit's world rectangle at 1280x720: below the 28-point resource bar, above the
    // 180-point command panel.
    assert_eq!(viewport(&mut harness), (0, 28, 1280, 512));
    assert_eq!(minimap_like_images(&harness), 1, "one image");
    let created = frame(&harness).images_created();
    harness.step(10);
    assert_eq!(
        frame(&harness).images_created(),
        created,
        "none in the steady state"
    );
}

#[test]
fn m11_without_the_panel_the_minimap_stands_alone_and_reserves_nothing() {
    let mut harness = skirmish();
    harness.app.insert_resource(HudLayout {
        command_panel: false,
        minimap: true,
    });
    harness.step(2);
    let geometry = hud(&harness);
    assert_eq!(geometry.bottom, None, "no command panel");
    let minimap = geometry.minimap.expect("the minimap is drawn alone");
    assert_eq!(minimap.left(), 0.0);
    assert_eq!(minimap.bottom(), 720.0);
    let top = geometry.top.expect("the resource bar");
    assert_eq!(
        viewport(&mut harness),
        (
            0,
            top.bottom().ceil() as u32,
            1280,
            720 - top.bottom().ceil() as u32
        ),
        "the world reaches the bottom of the window"
    );
    harness.app.insert_resource(HudLayout {
        command_panel: false,
        minimap: false,
    });
    harness.step(2);
    assert_eq!(hud(&harness).minimap, None, "and none at all without it");
}

// --- M-4: marks under fog -----------------------------------------------------------------------

const ENEMY: PlayerId = PlayerId(1);

/// `owner`'s mobile units, ordered by ID.
fn mobile(harness: &Harness, owner: PlayerId) -> Vec<EntityId> {
    harness
        .world()
        .entities
        .values()
        .filter(|unit| unit.owner == owner && !unit.is_immobile)
        .map(|unit| unit.id)
        .collect()
}

/// Runs `ticks` simulation ticks, then pauses.
fn run_ticks(harness: &mut Harness, ticks: u32) {
    let goal = harness.world().current_tick + ticks;
    harness.resume();
    let mut frames = 0;
    while harness.world().current_tick < goal {
        harness.step(1);
        frames += 1;
        assert!(frames < 10_000, "the battle stopped ticking");
    }
    harness.pause();
}

/// The presented bubble of `id`.
fn presented(harness: &Harness, id: EntityId) -> Option<BubbleRenderInstance> {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented()
        .bubbles
        .iter()
        .find(|bubble| bubble.entity_id == id)
        .cloned()
}

/// The snapped pixel centre a mark of map point `world` has.
fn centre_of(layout: &MinimapLayout, world: Vec2) -> [f32; 2] {
    let pixel = layout.to_minimap(world);
    [pixel.x.floor() + 0.5, pixel.y.floor() + 0.5]
}

/// The index of the mark of bubble `id`: the mark at its centre in `color`.
fn mark_of(harness: &Harness, id: EntityId, color: [f32; 4]) -> Option<usize> {
    let bubble = presented(harness, id)?;
    let frame = frame(harness);
    let layout = frame.layout()?;
    let centre = centre_of(&layout, Vec2::new(bubble.world_pos[0], bubble.world_pos[1]));
    frame
        .marks()
        .iter()
        .position(|mark| mark.a == centre && mark.color == color)
}

fn palette_color(harness: &Harness, owner: PlayerId) -> [f32; 4] {
    harness
        .app
        .world()
        .resource::<PlayerPalette>()
        .resolve(owner)
        .expect("a palette owner")
        .linear
        .to_array()
}

/// The marks the builder makes from the harness's current state, built twice.
fn build_twice(
    harness: &Harness,
    edit: impl Fn(&mut Vec<BubbleRenderInstance>),
) -> [Vec<MinimapMark>; 2] {
    let world = harness.app.world();
    let session = world.resource::<BattleSession>();
    let mut bubbles = session.frames.presented().bubbles.clone();
    edit(&mut bubbles);
    let fog = world.resource::<BattleFog>();
    let frame = world.resource::<MinimapFrame>();
    let settings = world.resource::<MinimapSettings>();
    let sources = MarkSources {
        layout: frame.layout().expect("a layout"),
        style: world.resource::<MinimapStyle>(),
        mode: settings.color_mode,
        viewer: fog.viewer(),
        fog: Some(fog),
        bubbles: &bubbles,
        catalog: Some(&harness.world().catalog),
        palette: Some(world.resource::<PlayerPalette>()),
        objects: &world.resource::<MapPresentation>().objects,
        nodes: world.resource::<TerrainState>().map.resources(),
        selected: world.resource::<BattleSelection>().ids(),
        snapshots: fog.attack_snapshots(),
        rallies: &world
            .resource::<client::battle_hud::model::HudModel>()
            .view
            .rallies,
        order_paths: &world
            .resource::<client::battle_hud::model::HudModel>()
            .view
            .order_paths,
        alerts: world.get_resource::<client::minimap::alerts::AlertLog>(),
        tick: harness
            .app
            .world()
            .resource::<BattleSession>()
            .frames
            .presented()
            .tick
            .0,
    };
    let (mut first, mut second) = (Vec::new(), Vec::new());
    let (mut first_subjects, mut second_subjects) = (Vec::new(), Vec::new());
    let mut bundles = OrderPathBundles::default();
    build_marks(&sources, &mut bundles, &mut first, &mut first_subjects);
    build_marks(&sources, &mut bundles, &mut second, &mut second_subjects);
    assert_eq!(first_subjects, second_subjects);
    assert_eq!(first_subjects.len(), first.len(), "one subject per mark");
    [first, second]
}

#[test]
fn m4_marks_follow_the_worlds_presence_rule() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 2);
    let enemy = palette_color(&harness, ENEMY);
    let own = palette_color(&harness, LOCAL_PLAYER);
    // The enemy's base is in the fog: none of it is listed (the red test: without the presence
    // filter the builder lists it).
    assert!(
        frame(&harness)
            .marks()
            .iter()
            .all(|mark| mark.color != enemy),
        "no enemy mark while every enemy is in the fog"
    );
    // One's own units and structures always are.
    let locals: Vec<EntityId> = harness
        .world()
        .entities
        .values()
        .filter(|unit| unit.owner == LOCAL_PLAYER)
        .map(|unit| unit.id)
        .collect();
    for id in &locals {
        assert!(
            mark_of(&harness, *id, own).is_some(),
            "own {id:?} is listed"
        );
    }

    // Stage, beside home: an undetected burrowed enemy, an undetected cloaked enemy, and a
    // cloaked enemy beside a local detector; and reveal one enemy worker by its own attack.
    let workers = mobile(&harness, LOCAL_PLAYER);
    let home = harness.simulated_position(workers[0]);
    let burrowed_at = harness.open_ground(home, 5.0);
    let burrowed = harness.spawn_concealed(ENEMY, burrowed_at, Concealment::Burrowed);
    let cloaked_at = harness.open_ground(home, 8.0);
    let cloaked = harness.spawn_concealed(ENEMY, cloaked_at, Concealment::Cloaked);
    let revealed = mobile(&harness, ENEMY)[0];
    let slot = LOCAL_PLAYER.slot().expect("the viewer is seated");
    harness
        .world_mut()
        .entities
        .get_mut(&revealed)
        .expect("the enemy worker lives")
        .attack_reveal_ticks[slot] = 1_000;
    run_ticks(&mut harness, 3);

    assert_eq!(
        mark_of(&harness, burrowed, enemy),
        None,
        "undetected burrowed"
    );
    assert_eq!(
        mark_of(&harness, cloaked, enemy),
        None,
        "undetected cloaked"
    );
    // A cloaked enemy beside a local detector is detected, and listed.
    let detected_at = harness.open_ground(home, 11.0);
    let detected = harness.spawn_concealed(ENEMY, detected_at, Concealment::Cloaked);
    let detector_type = harness.detector();
    let beside = harness.open_ground(detected_at, 2.0);
    harness
        .world_mut()
        .spawn_unit(
            detector_type,
            LOCAL_PLAYER,
            battle_harness::sim_position(beside),
        )
        .expect("open ground");
    run_ticks(&mut harness, 3);
    assert!(
        mark_of(&harness, detected, enemy).is_some(),
        "detected cloaked"
    );
    assert!(
        mark_of(&harness, revealed, enemy).is_some(),
        "attack-revealed"
    );
    let still_fogged = mobile(&harness, ENEMY)
        .into_iter()
        .filter(|id| *id != revealed)
        .find(|id| {
            let at = harness.simulated_position(*id);
            !harness.app.world().resource::<BattleFog>().sees(at.x, at.y)
        })
        .expect("another enemy worker stays in the fog");
    assert_eq!(mark_of(&harness, still_fogged, enemy), None, "fogged enemy");

    // A housed harvester and a hangar member are never listed: the same bubbles, one housed and
    // one given an archetype that cannot be picked.
    let unpickable = harness
        .world()
        .catalog
        .archetypes()
        .find(|arch| !(arch.selectable && arch.order_targetable))
        .expect("the catalog ships an unpickable archetype (a hangar member)")
        .unit_type_id;
    let [housed, _] = build_twice(&harness, |bubbles| {
        for bubble in bubbles.iter_mut().filter(|b| b.entity_id == workers[0]) {
            bubble.housed = true;
        }
        for bubble in bubbles.iter_mut().filter(|b| b.entity_id == workers[1]) {
            bubble.unit_type = unpickable;
        }
    });
    let layout = frame(&harness).layout().expect("a layout");
    for worker in &workers[..2] {
        let at = presented(&harness, *worker).expect("presented").world_pos;
        let centre = centre_of(&layout, Vec2::new(at[0], at[1]));
        let others_there = workers[2..].iter().any(|other| {
            presented(&harness, *other).is_some_and(|b| {
                centre_of(&layout, Vec2::new(b.world_pos[0], b.world_pos[1])) == centre
            })
        });
        if !others_there {
            assert!(
                housed
                    .iter()
                    .all(|mark| !(mark.a == centre && mark.color == own)),
                "housed or unpickable {worker:?} is not listed"
            );
        }
    }

    // Two builds from the same inputs are equal, and equal the frame's own list.
    let [first, second] = build_twice(&harness, |_| {});
    assert_eq!(first, second);
    assert_eq!(first.as_slice(), frame(&harness).marks());
}

#[test]
fn m4_marks_are_sized_ordered_and_coloured() {
    let mut harness = skirmish();
    run_ticks(&mut harness, 2);
    let layout = frame(&harness).layout().expect("a layout");
    let style = harness.app.world().resource::<MinimapStyle>().clone();
    let own = palette_color(&harness, LOCAL_PLAYER);
    let marks = frame(&harness).marks().to_vec();
    // Sizes: a structure's half-width is half its footprint's larger side, a unit's its radius,
    // at least half the minimum dot.
    let mut structure_index = None;
    let mut unit_index = None;
    for bubble in harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented()
        .bubbles
        .iter()
        .filter(|bubble| bubble.owner == LOCAL_PLAYER)
    {
        let index = mark_of(&harness, bubble.entity_id, own).expect("own bubble listed");
        let half = marks[index].b[0];
        match bubble.shape.footprint() {
            Some((w, h)) => {
                let expected = f32::from(w.max(h)) * 0.5 * layout.scale;
                assert!(
                    (half - expected).abs() < 1e-4,
                    "structure {half} vs {expected}"
                );
                structure_index = structure_index.max(Some(index));
                if (w, h) == (5, 5) {
                    assert!((half - 2.5 * layout.scale).abs() < 1e-4);
                }
            }
            None => {
                let expected = (bubble.radius * layout.scale).max(style.min_dot_px * 0.5);
                assert!((half - expected).abs() < 1e-4, "unit {half} vs {expected}");
                unit_index = Some(unit_index.map_or(index, |seen: usize| seen.min(index)));
            }
        }
        assert_eq!(marks[index].stroke, style.border_px);
    }
    // Order: resources, then structures, then units.
    let last_resource = marks
        .iter()
        .rposition(|mark| mark.color == style.resource.linear)
        .expect("resources are listed");
    let (structure_index, unit_index) = (
        structure_index.expect("a local structure"),
        unit_index.expect("a local unit"),
    );
    assert!(
        last_resource < structure_index,
        "resources before structures"
    );
    assert!(structure_index < unit_index, "structures before units");

    // Team mode: own units `self`, the selected one `selected`.
    let workers = mobile(&harness, LOCAL_PLAYER);
    harness.look_at_unit(workers[0]);
    harness.select(workers[0]);
    harness
        .app
        .world_mut()
        .resource_mut::<MinimapSettings>()
        .color_mode = ColorMode::Team;
    harness.step(2);
    assert!(
        mark_of(&harness, workers[0], style.team.selected.linear).is_some(),
        "selected"
    );
    assert!(
        mark_of(&harness, workers[1], style.team.own.linear).is_some(),
        "own"
    );
    assert!(
        frame(&harness).marks().iter().all(|mark| mark.color != own),
        "no palette colour in team mode"
    );
    // Back to player colours through Alt+F.
    harness.with_key_held(KeyCode::AltLeft, |harness| harness.tap_key(KeyCode::KeyF));
    harness.step(2);
    assert_eq!(
        harness.app.world().resource::<MinimapSettings>().color_mode,
        ColorMode::Player
    );
    assert!(
        mark_of(&harness, workers[0], own).is_some(),
        "player colour again"
    );
}

// --- M-5: the frustum ---------------------------------------------------------------------------

/// The RTS camera's lens, pose and controller.
fn camera(harness: &mut Harness) -> (Camera, GlobalTransform, RtsCamera) {
    let world = harness.app.world_mut();
    let (camera, transform, rts) = world
        .query::<(&Camera, &Transform, &RtsCamera)>()
        .single(world);
    (
        camera.clone(),
        GlobalTransform::from(*transform),
        rts.clone(),
    )
}

/// The trapezoid's area, by the shoelace formula.
fn area(corners: [Vec2; 4]) -> f32 {
    (0..4)
        .map(|i| corners[i].perp_dot(corners[(i + 1) % 4]))
        .sum::<f32>()
        .abs()
        * 0.5
}

/// Whether `point` lies inside the convex quadrilateral `corners`.
fn inside(corners: [Vec2; 4], point: Vec2) -> bool {
    let signs: Vec<f32> = (0..4)
        .map(|i| (corners[(i + 1) % 4] - corners[i]).perp_dot(point - corners[i]))
        .collect();
    signs.iter().all(|s| *s > 0.0) || signs.iter().all(|s| *s < 0.0)
}

/// The frame's trapezoid after the camera settles at `target`, `distance` away.
fn settled_frustum(harness: &mut Harness, target: Vec2, distance: f32) -> [Vec2; 4] {
    {
        let world = harness.app.world_mut();
        let mut rts = world.query::<&mut RtsCamera>().single_mut(world);
        rts.target = target;
        rts.distance = distance;
    }
    harness.step(40);
    frame(harness).frustum().expect("the frustum is cast")
}

#[test]
fn m5_the_frustum_is_the_viewports_ground_trapezoid() {
    let mut harness = skirmish();
    let size = frame(&harness).map_size();
    let centre = Vec2::new(size.x as f32, size.y as f32) * 0.5;
    let corners = settled_frustum(&mut harness, centre, 22.0);
    // The analytic reference: each viewport corner's ray met with the plane y = look_at_y.
    let (lens, pose, rts) = camera(&mut harness);
    let viewport = lens.logical_viewport_size().expect("a viewport") - Vec2::splat(0.5);
    for (index, fraction) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        let ray = lens
            .viewport_to_world(&pose, Vec2::new(fraction.0, fraction.1) * viewport)
            .expect("a corner ray");
        let along = (rts.look_at_y - ray.origin.y) / ray.direction.y;
        assert!(along > 0.0, "corner {index} meets the ground in front");
        let hit = ray.origin + *ray.direction * along;
        assert!(
            corners[index].distance(Vec2::new(hit.x, hit.z)) < 1e-3,
            "corner {index}: {} vs {hit}",
            corners[index]
        );
    }
    let far = corners[0].distance(corners[1]);
    let near = corners[3].distance(corners[2]);
    assert!(
        far > near,
        "the far edge {far} is longer than the near {near}"
    );
    assert!(
        inside(corners, rts.target),
        "the trapezoid holds the target"
    );
    // Zooming in shrinks it.
    let zoomed = settled_frustum(&mut harness, centre, 10.0);
    assert!(
        area(zoomed) < area(corners),
        "{} < {}",
        area(zoomed),
        area(corners)
    );
    // A pan on level ground translates it by the pan.
    let pan = {
        let level = |point: Vec2| {
            harness
                .world()
                .map
                .terrain_altitude_scalar(battle_harness::sim_position(point))
        };
        [
            (3.0, -2.0),
            (-3.0, 2.0),
            (2.0, 3.0),
            (-2.0, -3.0),
            (4.0, 0.0),
            (0.0, 4.0),
        ]
        .into_iter()
        .map(|(x, y)| Vec2::new(x, y))
        .find(|pan| level(centre) == level(centre + *pan))
        .expect("some pan from the centre stays on one level")
    };
    let panned = settled_frustum(&mut harness, centre + pan, 10.0);
    for (moved, before) in panned.iter().zip(zoomed) {
        assert!(
            (*moved - before - pan).length() < 1e-2,
            "{moved} vs {before} + {pan}"
        );
    }
    // At the farthest zoom the shipped cut is never reached.
    let widest = settled_frustum(&mut harness, centre, client::camera::MAX_CAMERA_DISTANCE);
    let (lens, pose, rts) = camera(&mut harness);
    let uncut = client::minimap::frustum::ground_trapezoid(&lens, &pose, rts.look_at_y, f32::MAX)
        .expect("a trapezoid");
    assert_eq!(
        widest, uncut,
        "the cut at the shipped distance changes nothing"
    );
}

// --- M-6: the left button moves the camera -------------------------------------------------------

/// The window position, in logical pixels, of map point `world` on the minimap image.
fn on_minimap(harness: &Harness, world: Vec2) -> Vec2 {
    let square = hud(harness).minimap.expect("the minimap is drawn");
    let frame = frame(harness);
    let layout = frame.layout().expect("a layout");
    let points_per_pixel = square.width() / frame.side_px() as f32;
    let pixel = layout.to_minimap(world);
    Vec2::new(square.min.x, square.min.y) + pixel * points_per_pixel
}

fn camera_target(harness: &mut Harness) -> Vec2 {
    camera(harness).2.target
}

#[test]
fn m6_the_left_button_on_the_minimap_moves_the_camera_and_nothing_else() {
    let mut harness = skirmish();
    let structure = harness.local_structure();
    harness.look_at_unit(structure);
    harness.select(structure);
    let selected = harness.selection().ids().to_vec();
    assert_eq!(selected, [structure]);
    // A middle-button drag begun in the world.
    let world_point = harness.ground_on_screen(harness.simulated_position(structure));
    harness.move_cursor(world_point);
    // The camera's drag reads the window's ordered native events.
    let window = harness.window();
    harness
        .app
        .world_mut()
        .send_event(bevy::window::WindowEvent::CursorMoved(CursorMoved {
            window,
            position: world_point,
            delta: None,
        }));
    harness
        .app
        .world_mut()
        .send_event(bevy::window::WindowEvent::MouseButtonInput(
            bevy::input::mouse::MouseButtonInput {
                button: MouseButton::Middle,
                state: ButtonState::Pressed,
                window,
            },
        ));
    harness.send_mouse(MouseButton::Middle, ButtonState::Pressed);
    let drag = |harness: &Harness| {
        harness
            .app
            .world()
            .resource::<client::camera_drag::CameraDragState>()
            .diagnostics()
    };
    assert!(drag(&harness).active, "the middle drag is on");
    // Press on the minimap at (40, 20) and drag to (10, 50).
    let first = Vec2::new(40.0, 20.0);
    harness.move_cursor(on_minimap(&harness, first));
    harness.send_mouse(MouseButton::Left, ButtonState::Pressed);
    assert!(!drag(&harness).active, "the middle drag is cancelled");
    assert!(
        camera_target(&mut harness).distance(first) < 0.2,
        "{} is not {first}",
        camera_target(&mut harness)
    );
    for step in 1..=4 {
        let point = first + (Vec2::new(10.0, 50.0) - first) * (step as f32 / 4.0);
        harness.move_cursor(on_minimap(&harness, point));
        let gesture = harness
            .app
            .world()
            .resource::<client::battle_input::gesture::SelectionGesture>();
        assert_eq!(gesture.drag_rect(), None, "no box selection begins");
    }
    assert!(camera_target(&mut harness).distance(Vec2::new(10.0, 50.0)) < 0.2);
    harness.send_mouse(MouseButton::Left, ButtonState::Released);
    harness.send_mouse(MouseButton::Middle, ButtonState::Released);
    // The image's very corner clamps to the camera's bound.
    let corner = hud(&harness).minimap.expect("the minimap").min;
    harness.click(MouseButton::Left, Vec2::new(corner.x + 0.2, corner.y + 0.2));
    assert!(camera_target(&mut harness).distance(Vec2::splat(EDGE_INSET)) < 0.2);
    assert_eq!(
        harness.selection().ids(),
        selected,
        "the selection is unchanged"
    );
    assert_eq!(harness.pending_orders(), 0, "nothing is ordered");
}

// --- M-7: orders on the minimap ------------------------------------------------------------------

/// Captured commands in the order they were issued, while the battle is paused.
fn pending(harness: &Harness) -> Vec<PlayerCommand> {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| command.clone())
        .collect()
}

/// The local harvesters, by ID.
fn local_workers(harness: &Harness) -> Vec<EntityId> {
    let world = harness.world();
    world
        .entities
        .values()
        .filter(|unit| {
            unit.owner == LOCAL_PLAYER
                && world
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|arch| arch.capabilities.harvester.is_some())
        })
        .map(|unit| unit.id)
        .collect()
}

/// A shipped armed ground unit that is no harvester.
fn soldier_type(harness: &Harness) -> sim_types::UnitTypeId {
    harness
        .world()
        .catalog
        .archetypes()
        .find(|arch| {
            arch.ground_weapon.is_some()
                && arch.capabilities.harvester.is_none()
                && arch.default_locomotion.max_speed > sim_types::SimScalar::ZERO
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.selectable
                && arch.order_targetable
                && battle_harness::presentable(&assets(), &arch.slug)
        })
        .expect("the catalog ships a soldier")
        .unit_type_id
}

/// Right-clicks the minimap at map point `world`.
fn right_click_minimap(harness: &mut Harness, world: Vec2) {
    let at = on_minimap(harness, world);
    harness.click(MouseButton::Right, at);
}

fn move_target(command: &PlayerCommand) -> Vec2 {
    let UnitOrder::Move { target } = command.order else {
        panic!("expected a move: {:?}", command.order);
    };
    Vec2::new(target.x.to_f32(), target.y.to_f32())
}

#[test]
fn m7_a_right_click_on_minimap_ground_is_the_worlds_right_click() {
    let mut harness = skirmish();
    let worker = local_workers(&harness)[0];
    harness.look_at_unit(worker);
    harness.select(worker);
    let ground = harness.open_ground(harness.simulated_position(worker), 6.0);
    let at = harness.ground_on_screen(ground);
    harness.click(MouseButton::Right, at);
    right_click_minimap(&mut harness, ground);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        right_click_minimap(harness, ground);
    });
    let orders = pending(&harness);
    assert_eq!(orders.len(), 3, "status: {}", harness.status());
    let (world, minimap, queued) = (&orders[0], &orders[1], &orders[2]);
    assert_eq!(minimap.entities, world.entities, "the same recipients");
    assert_eq!(minimap.queue, world.queue);
    assert!(!minimap.queue);
    // The minimap's point is its pixel's, so it lies within one pixel of the world's.
    let pixel = 1.0 / frame(&harness).layout().expect("a layout").scale;
    assert!(move_target(minimap).distance(move_target(world)) < pixel + 0.1);
    assert!(queued.queue, "Shift queues");
    assert!(matches!(queued.order, UnitOrder::Move { .. }));
}

#[test]
fn m7_minimap_targets_follow_the_worlds_rules() {
    let mut harness = skirmish();
    let workers = local_workers(&harness);
    let worker = workers[0];
    harness.look_at_unit(worker);
    harness.select(worker);
    // A mineral's square: Harvest.
    let mineral = harness
        .world()
        .map
        .resources()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sim_types::ResourceKind::Mineral)
        .map(|(index, node)| {
            let at = Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32());
            (index, at)
        })
        .min_by(|a, b| {
            a.1.distance(harness.simulated_position(worker))
                .total_cmp(&b.1.distance(harness.simulated_position(worker)))
        })
        .expect("a mineral");
    right_click_minimap(&mut harness, mineral.1);
    let orders = pending(&harness);
    // Mineral squares of a line overlap on the minimap; the topmost under the point is harvested.
    let Some(UnitOrder::Harvest { target }) = orders.last().map(|order| order.order.clone()) else {
        panic!(
            "expected a harvest: {orders:?}, status: {}",
            harness.status()
        );
    };
    let node = harness.world().map.resources()[target.0 as usize].pos;
    let node = Vec2::new(node.x.to_f32(), node.y.to_f32());
    assert!(
        node.distance(mineral.1) < 3.0,
        "the harvested node {node} lies under the press at {}",
        mineral.1
    );
    // A soldier, an enemy in sight beside it and an enemy far away in the fog.
    let soldier_kind = soldier_type(&harness);
    let home = harness.simulated_position(worker);
    let soldier_at = harness.open_ground(home, 6.0);
    let enemy_at = harness.open_ground(soldier_at, 4.0);
    let world = harness.world_mut();
    let soldier = world
        .spawn_unit(
            soldier_kind,
            LOCAL_PLAYER,
            battle_harness::sim_position(soldier_at),
        )
        .expect("open ground");
    let enemy = world
        .spawn_unit(soldier_kind, ENEMY, battle_harness::sim_position(enemy_at))
        .expect("open ground");
    let size = frame(&harness).map_size();
    let far_at = harness.open_ground(Vec2::new(size.x as f32, size.y as f32) - home, 3.0);
    let hidden = harness
        .world_mut()
        .spawn_unit(soldier_kind, ENEMY, battle_harness::sim_position(far_at))
        .expect("open ground");
    harness.resume();
    harness.step(3);
    harness.pause();
    harness.look_at(soldier_at);
    harness.select(soldier);
    assert_eq!(harness.selection().ids(), [soldier]);
    assert!(
        harness
            .app
            .world()
            .resource::<BattleFog>()
            .sees(enemy_at.x, enemy_at.y),
        "the near enemy is in sight"
    );
    let before = pending(&harness).len();
    let enemy_now = harness.simulated_position(enemy);
    right_click_minimap(&mut harness, enemy_now);
    let orders = pending(&harness);
    assert_eq!(orders.len(), before + 1, "status: {}", harness.status());
    assert!(
        matches!(orders[before].order, UnitOrder::AttackTarget { target, .. } if target == enemy),
        "{:?}",
        orders[before].order
    );
    // The fogged enemy has no square: a ground move.
    let hidden_now = harness.simulated_position(hidden);
    right_click_minimap(&mut harness, hidden_now);
    let orders = pending(&harness);
    let target = move_target(&orders[before + 1]);
    assert!(
        target.distance(hidden_now) < 1.5,
        "{target} near {hidden_now}"
    );
    // AttackMove: a left press orders the point, a right press cancels the mode.
    *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::AttackMove;
    harness.step(1);
    let ground = harness.open_ground(soldier_at, 5.0);
    let at = on_minimap(&harness, ground);
    harness.click(MouseButton::Left, at);
    let orders = pending(&harness);
    assert!(
        matches!(orders[before + 2].order, UnitOrder::AttackMove { .. }),
        "{:?}",
        orders[before + 2].order
    );
    assert_eq!(
        *harness.app.world().resource::<CommandMode>(),
        CommandMode::Normal
    );
    assert_eq!(harness.selection().ids(), [soldier], "the selection stays");
    *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::AttackMove;
    harness.step(1);
    right_click_minimap(&mut harness, ground);
    assert_eq!(
        *harness.app.world().resource::<CommandMode>(),
        CommandMode::Normal
    );
    assert_eq!(
        pending(&harness).len(),
        before + 3,
        "the cancel orders nothing"
    );
    // On one's own hall it still orders the point: an army sent home must not shoot the hall.
    let hall = harness.local_structure();
    let hall = harness.simulated_position(hall);
    *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::AttackMove;
    harness.step(1);
    let at = on_minimap(&harness, hall);
    harness.click(MouseButton::Left, at);
    let orders = pending(&harness);
    assert!(
        matches!(orders[before + 3].order, UnitOrder::AttackMove { .. }),
        "{:?}",
        orders[before + 3].order
    );
}

#[test]
fn m7_a_structure_rallies_and_nothing_orders_without_a_selection_or_a_match() {
    let mut harness = skirmish();
    let structure = harness.local_structure();
    harness.look_at_unit(structure);
    harness.select(structure);
    let ground = harness.open_ground(harness.simulated_position(structure), 8.0);
    right_click_minimap(&mut harness, ground);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(orders[0].order, UnitOrder::SetRally { .. }),
        "{:?}",
        orders[0].order
    );
    // An empty selection orders nothing.
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();
    harness.step(1);
    right_click_minimap(&mut harness, ground);
    assert_eq!(pending(&harness).len(), 1);
    // After the match nothing orders, and the left button still moves the camera.
    harness.select(structure);
    harness.world_mut().match_state.result = sim_types::MatchResult::Draw {
        tick: sim_types::Tick(0),
    };
    harness.step(1);
    right_click_minimap(&mut harness, ground);
    assert_eq!(pending(&harness).len(), 1, "the match is over");
    let at = on_minimap(&harness, Vec2::new(20.0, 20.0));
    harness.click(MouseButton::Left, at);
    assert!(camera_target(&mut harness).distance(Vec2::new(20.0, 20.0)) < 0.2);
}

/// T3 of playtest 10: an attack ordered on the minimap over the enemy's hall is an attack-move to
/// the place. As an attack on the hall it made the army walk past a worker without a shot.
#[test]
fn m7_an_attack_over_the_enemys_hall_shoots_the_worker_on_the_way() {
    let mut harness = skirmish();
    let (hall, hall_at) = enemy_start_structure(&harness);
    let soldier_kind = soldier_type(&harness);
    let worker_kind = harness.world().entities[&local_workers(&harness)[0]].unit_type_id;
    // Far from the hall, with the hall in sight of a scout so that its square is live.
    scout_at(&mut harness, hall_at);
    let size = frame(&harness).map_size();
    let middle = Vec2::new(size.x as f32, size.y as f32) / 2.0;
    let soldier_at = harness.open_ground(middle, 3.0);
    let worker_at = harness.open_ground(soldier_at, 4.0);
    let world = harness.world_mut();
    let soldier = world
        .spawn_unit(
            soldier_kind,
            LOCAL_PLAYER,
            battle_harness::sim_position(soldier_at),
        )
        .expect("open ground");
    harness.look_at(soldier_at);
    run_ticks(&mut harness, 3);
    harness.select(soldier);
    assert_eq!(harness.selection().ids(), [soldier]);
    let color = palette_color(&harness, ENEMY);
    assert!(
        mark_of(&harness, hall, color).is_some(),
        "the hall's square"
    );
    *harness.app.world_mut().resource_mut::<CommandMode>() = CommandMode::AttackMove;
    harness.step(1);
    let at = on_minimap(&harness, hall_at);
    harness.click(MouseButton::Left, at);
    let orders = pending(&harness);
    assert!(
        matches!(
            orders.last().map(|order| &order.order),
            Some(UnitOrder::AttackMove { .. })
        ),
        "{orders:?}, status: {}",
        harness.status()
    );
    let worker = harness
        .world_mut()
        .spawn_unit(worker_kind, ENEMY, battle_harness::sim_position(worker_at))
        .expect("open ground");
    let health = |harness: &Harness| {
        harness
            .world()
            .entities
            .get(&worker)
            .map(|unit| unit.shields + unit.hp)
    };
    let before = health(&harness);
    run_ticks(&mut harness, 50);
    assert!(health(&harness) < before, "the worker is shot at");
}

/// F2 of playtest 8: the structure that reveals a place takes one key and a click, in the world or
/// on the minimap and there into the fog, and the place clears on the player's map.
#[test]
fn m7_a_structures_reveal_is_aimed_in_the_world_and_through_the_minimap() {
    let mut harness = skirmish();
    let world = harness.world();
    let spells = world.catalog.spells();
    let revealer = world
        .catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, sim_types::ShapeKind::BuildingDome { .. })
                && arch.abilities.iter().any(|ability| {
                    let sim_types::AbilityEffectSpec::Effect(root) = &ability.effect else {
                        return false;
                    };
                    let node = spells.effect_id(root).and_then(|root| spells.node(root));
                    matches!(
                        node.map(|node| node.kind),
                        Some(sim_core::catalog::EffectNode::Persistent {
                            reveal: Some(_),
                            ..
                        })
                    )
                })
        })
        .expect("the catalog ships a structure that reveals a place")
        .unit_type_id;
    let (_, enemy_base) = enemy_start_structure(&harness);
    let home = harness.simulated_position(harness.local_structure());
    let (cx, cy) = harness
        .world()
        .map
        .world_to_cell(battle_harness::sim_position(home))
        .expect("on the map");
    let structure = (7_u32..24)
        .flat_map(|ring| [(cx + ring, cy), (cx, cy + ring), (cx - ring.min(cx), cy)])
        .find_map(|(x, y)| {
            harness
                .world_mut()
                .spawn_structure(revealer, LOCAL_PLAYER, x, y)
                .ok()
        })
        .expect("room for a structure");
    harness
        .world_mut()
        .entities
        .get_mut(&structure)
        .expect("just spawned")
        .energy = sim_types::SimScalar::from_i32(100);
    run_ticks(&mut harness, 1);
    harness.look_at_unit(structure);
    harness.select(structure);

    let arm = |harness: &mut Harness| {
        harness.step(2);
        let key = harness
            .app
            .world()
            .resource::<client::battle_hud::card::CommandCard>()
            .slots
            .iter()
            .flatten()
            .find(|slot| matches!(slot.label, client::battle_hud::card::CardLabel::Cast(_)))
            .expect("the card offers the reveal")
            .key;
        harness.tap_key(key);
        let mode = *harness.app.world().resource::<CommandMode>();
        assert!(matches!(mode, CommandMode::CastAtPoint(_)), "{mode:?}");
    };
    let aimed = |command: &PlayerCommand| {
        assert_eq!(command.entities, [structure]);
        let UnitOrder::CastAbility {
            target_pos: Some(at),
            target_entity: None,
            ..
        } = command.order
        else {
            panic!("a point cast: {:?}", command.order);
        };
        Vec2::new(at.x.to_f32(), at.y.to_f32())
    };

    arm(&mut harness);
    let near = harness.open_ground(harness.simulated_position(structure), 6.0);
    let on_screen = harness.ground_on_screen(near);
    harness.click(MouseButton::Left, on_screen);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(aimed(&orders[0]).distance(near) < 0.5);
    run_ticks(&mut harness, 2);

    let sees = |harness: &Harness| {
        let (x, y) = harness
            .world()
            .map
            .world_to_cell(battle_harness::sim_position(enemy_base))
            .expect("on the map");
        let slot = LOCAL_PLAYER.slot().expect("a player");
        harness.world().vision_maps[slot].visibility_at(x, y) == VisibilityState::Visible
    };
    assert!(!sees(&harness), "the enemy's base lies in the fog");
    arm(&mut harness);
    let at = on_minimap(&harness, enemy_base);
    harness.click(MouseButton::Left, at);
    let orders = pending(&harness);
    let last = orders.last().expect("a cast");
    let pixel = 1.0 / frame(&harness).layout().expect("a layout").scale;
    assert!(aimed(last).distance(enemy_base) < pixel + 0.1);
    assert_eq!(
        *harness.app.world().resource::<CommandMode>(),
        CommandMode::Normal
    );
    run_ticks(&mut harness, 2);
    assert!(sees(&harness), "status: {}", harness.status());
    let energy = harness.world().entities[&structure].energy;
    assert!(energy < sim_types::SimScalar::ONE, "two casts: {energy:?}");
}

/// The latest order, asserting that the press gave exactly one more than `before`.
fn new_order(harness: &Harness, before: usize) -> UnitOrder {
    let orders = pending(harness);
    assert_eq!(orders.len(), before + 1, "status: {}", harness.status());
    orders[before].order.clone()
}

/// On the minimap one dot hides the ground of a whole crowd, so a right press and an armed rally
/// pass over the player's own mobile units: a rally becomes a point and a soldier's order a move
/// there. A carrier is still boarded and rallied on, and an own extractor still means its node.
#[test]
fn m7_own_soldiers_do_not_catch_a_rally_or_a_move_but_carriers_and_extractors_do() {
    let mut harness = skirmish();
    let base = harness.local_structure();
    let home = harness.simulated_position(base);
    let soldier_kind = soldier_type(&harness);
    let carrier_kind = harness
        .world()
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.transport.is_some()
                && !arch.is_immobile_by_default()
                && battle_harness::presentable(&assets(), &arch.slug)
        })
        .expect("the catalog ships a carrier")
        .unit_type_id;
    let spots = [8.0, 12.0, 16.0].map(|distance| harness.open_ground(home, distance));
    let kinds = [soldier_kind, soldier_kind, carrier_kind];
    let [standing, other, carrier] = std::array::from_fn(|index| {
        harness
            .world_mut()
            .spawn_unit(
                kinds[index],
                LOCAL_PLAYER,
                battle_harness::sim_position(spots[index]),
            )
            .expect("open ground")
    });
    let (extractor_kind, node, corner) = {
        let world = harness.world();
        let faction = |id: EntityId| {
            let unit_type = world.entities[&id].unit_type_id;
            world.catalog.get(unit_type).map(|arch| arch.faction)
        };
        let extractor = world
            .catalog
            .archetypes()
            .find(|arch| arch.capabilities.is_gas_extractor && Ok(arch.faction) == faction(base))
            .expect("the base's faction has an extractor");
        let origin = world.entities[&base].position;
        let (index, node) = world
            .map
            .resources()
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == sim_types::ResourceKind::Gas)
            .min_by_key(|(_, node)| node.pos.distance_sq(origin))
            .expect("a geyser");
        (
            extractor.unit_type_id,
            ResourceNodeId(index as u32),
            (node.cell.0 - 1, node.cell.1 - 1),
        )
    };
    let extractor = harness
        .world_mut()
        .spawn_structure(extractor_kind, LOCAL_PLAYER, corner.0, corner.1)
        .expect("a free geyser");
    harness.resume();
    harness.step(3);
    harness.pause();
    let pixel = 1.0 / frame(&harness).layout().expect("a layout").scale;
    let near = |point: sim_types::SimVec2, at: Vec2| {
        Vec2::new(point.x.to_f32(), point.y.to_f32()).distance(at) < pixel + 0.1
    };

    harness.look_at_unit(base);
    harness.select(base);
    let soldier_at = harness.simulated_position(standing);
    let carrier_at = harness.simulated_position(carrier);
    let extractor_at = harness.simulated_position(extractor);
    for armed in [false, true] {
        let mut rally_on = |at: Vec2| {
            let before = pending(&harness).len();
            let button = if armed {
                *harness.app.world_mut().resource_mut::<CommandMode>() =
                    CommandMode::Rally { slot: 0 };
                harness.step(1);
                MouseButton::Left
            } else {
                MouseButton::Right
            };
            let press = on_minimap(&harness, at);
            harness.click(button, press);
            match new_order(&harness, before) {
                UnitOrder::SetRally { target, .. } => target,
                other => panic!("a rally: {other:?}"),
            }
        };
        let on_soldier = rally_on(soldier_at);
        assert!(
            matches!(on_soldier, RallyTarget::Point(point) if near(point, soldier_at)),
            "armed {armed}: {on_soldier:?} at {soldier_at}"
        );
        assert_eq!(rally_on(carrier_at), RallyTarget::Unit(carrier));
        assert_eq!(rally_on(extractor_at), RallyTarget::Node(node));
    }

    harness.look_at_unit(other);
    harness.select(other);
    assert_eq!(harness.selection().ids(), [other]);
    let before = pending(&harness).len();
    right_click_minimap(&mut harness, soldier_at);
    let order = new_order(&harness, before);
    assert!(
        matches!(order, UnitOrder::Move { target } if near(target, soldier_at)),
        "a move past the soldier: {order:?}"
    );
    right_click_minimap(&mut harness, carrier_at);
    let order = new_order(&harness, before + 1);
    assert_eq!(order, UnitOrder::Load { carrier });
}

// --- M-8: alerts, pings and the struck flash -----------------------------------------------------

/// Makes `target` take real damage from a soldier of its opponent and presents the damage tick
/// (B-248: alerts come from the damage, not from a strike's visual event). Returns that tick.
fn strike(harness: &mut Harness, target: EntityId) -> u32 {
    harness.damage(target, attack_snapshot_stage::SOLDIER)
}

fn alert_log(harness: &Harness) -> &client::minimap::alerts::AlertLog {
    harness
        .app
        .world()
        .resource::<client::minimap::alerts::AlertLog>()
}

fn feed_lines(harness: &Harness) -> Vec<String> {
    harness
        .app
        .world()
        .resource::<client::battle_hud::feed::BattleFeed>()
        .lines()
        .map(|line| line.text.clone())
        .collect()
}

fn tick_now(harness: &Harness) -> u32 {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented()
        .tick
        .0
}

#[test]
fn m8_strikes_raise_alerts_by_5014s_overlap_rule() {
    use client::minimap::alerts::AlertKind;
    let mut harness = skirmish();
    let style = harness.app.world().resource::<MinimapStyle>().clone();
    let attack = style.alerts.attack;
    let structure = harness.local_structure();
    let home = harness.simulated_position(structure);
    let worker = mobile(&harness, LOCAL_PLAYER)[0];
    let enemy_unit = mobile(&harness, ENEMY)[0];
    // A local unit far from the base, and one near the worker.
    let kind = harness.world().entities[&worker].unit_type_id;
    let far_at = harness.open_ground(home, attack.overlap_radius * 2.0);
    let far = harness
        .world_mut()
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(far_at))
        .expect("open ground");
    let away_at = harness.open_ground(far_at, attack.overlap_radius * 2.0);
    let away = harness
        .world_mut()
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(away_at))
        .expect("open ground");
    run_ticks(&mut harness, 2);
    let lines = feed_lines(&harness).len();
    // 1. A strike on a unit: one Unit alert, one ping, one feed line.
    let struck_on = strike(&mut harness, worker);
    let start = tick_now(&harness);
    assert_eq!(alert_log(&harness).alerts().len(), 1);
    assert_eq!(alert_log(&harness).alerts()[0].kind, AlertKind::Unit);
    assert_eq!(
        alert_log(&harness).alerts()[0].tick,
        struck_on,
        "raised on the damage tick"
    );
    assert_eq!(alert_log(&harness).pings().len(), 1);
    assert_eq!(feed_lines(&harness).len(), lines + 1);
    assert_eq!(feed_lines(&harness).last(), Some(&style.alerts.text_unit));
    // The struck dot flashes attacked_color.
    assert!(
        mark_of(&harness, worker, style.attacked.linear).is_some(),
        "the dot flashes"
    );
    // 2. Near the first, within the window: nothing.
    strike(&mut harness, structure);
    assert_eq!(alert_log(&harness).alerts().len(), 1, "local overlap");
    // 3. Far away within the window: a second alert.
    strike(&mut harness, far);
    assert_eq!(alert_log(&harness).alerts().len(), 2, "far away");
    // 4. Anywhere else within the window: nothing (overlap_global).
    strike(&mut harness, away);
    assert_eq!(alert_log(&harness).alerts().len(), 2, "global overlap");
    // 5. Another player's unit struck: nothing.
    strike(&mut harness, enemy_unit);
    assert_eq!(alert_log(&harness).alerts().len(), 2, "not the viewer's");
    assert_eq!(
        feed_lines(&harness).len(),
        lines + 1,
        "the second alert renews the line it repeats"
    );
    // Space: newest, then older, then wraps.
    let camera_at = |harness: &mut Harness| camera(harness).2.target;
    harness.tap_key(KeyCode::Space);
    assert!(camera_at(&mut harness).distance(far_at) < 1.0);
    harness.tap_key(KeyCode::Space);
    let first_at = alert_log(&harness).alerts()[0].at;
    assert!(camera_at(&mut harness).distance(first_at) < 1.0);
    harness.tap_key(KeyCode::Space);
    assert!(camera_at(&mut harness).distance(far_at) < 1.0, "wraps");
    // Pings end after ping_ticks, the flash after flash_ticks.
    let until = |harness: &Harness, ticks: u32| tick_now(harness) >= start + ticks;
    run_until(&mut harness, "the flash ends", |h| {
        until(h, style.flash_ticks)
    });
    harness.step(1);
    assert!(
        mark_of(&harness, worker, style.attacked.linear).is_none(),
        "the flash ended"
    );
    // The strikes take ticks of real combat, so the later timers run from the newest alert.
    let newest = alert_log(&harness)
        .alerts()
        .last()
        .expect("two alerts")
        .tick;
    run_until(&mut harness, "the pings end", |h| {
        tick_now(h) >= newest + attack.ping_ticks + 2
    });
    harness.step(1);
    assert_eq!(alert_log(&harness).pings().len(), 0, "pings ended");
    // After the window, a new strike anywhere raises one again.
    run_until(&mut harness, "the window ends", |h| {
        tick_now(h) >= newest + attack.overlap_ticks + 2
    });
    strike(&mut harness, away);
    assert_eq!(
        alert_log(&harness).alerts().last().map(|a| a.kind),
        Some(AlertKind::Unit)
    );
    assert_eq!(alert_log(&harness).pings().len(), 1, "a new alert pings");
}

#[test]
fn m8_alt_click_pings_and_the_town_alert_is_its_own_kind() {
    use client::minimap::alerts::AlertKind;
    let mut harness = skirmish();
    let style = harness.app.world().resource::<MinimapStyle>().clone();
    let structure = harness.local_structure();
    strike(&mut harness, structure);
    assert_eq!(alert_log(&harness).alerts()[0].kind, AlertKind::Town);
    assert_eq!(feed_lines(&harness).last(), Some(&style.alerts.text_town));
    // Alt + left click on the minimap pings and moves no camera.
    let before = camera(&mut harness).2.target;
    let pings = alert_log(&harness).pings().len();
    let point = Vec2::new(30.0, 30.0);
    let at = on_minimap(&harness, point);
    harness.with_key_held(KeyCode::AltLeft, |harness| {
        harness.click(MouseButton::Left, at);
    });
    assert_eq!(camera(&mut harness).2.target, before, "no camera move");
    let log = alert_log(&harness);
    assert_eq!(log.pings().len(), pings + 1);
    let ping = log.pings().last().expect("a ping");
    assert!(ping.at.distance(point) < 1.0);
    assert_eq!(ping.color, style.alerts.ping.color.linear);
    // The ping key arms one ping for the next left press.
    let other = Vec2::new(40.0, 30.0);
    harness.with_key_held(KeyCode::AltLeft, |harness| harness.tap_key(KeyCode::KeyG));
    let at = on_minimap(&harness, other);
    harness.click(MouseButton::Left, at);
    assert_eq!(alert_log(&harness).pings().len(), pings + 2);
    assert_eq!(camera(&mut harness).2.target, before, "no camera move");
    harness.click(MouseButton::Left, at);
    assert!(
        camera(&mut harness).2.target.distance(other) < 0.2,
        "then the camera again"
    );
    // A ring mark is listed per ping.
    let rings = frame(&harness)
        .marks()
        .iter()
        .filter(|mark| mark.kind == client::minimap::marks::MARK_RING)
        .count();
    assert_eq!(rings, alert_log(&harness).pings().len());
}

/// B-248 (plan `2026-12-02-small-fixes-round` N-3): a missile soldier's alert comes on the tick
/// its missile lands and damages, not at launch.
#[test]
fn m8_a_projectile_alerts_on_its_arrival_tick() {
    let mut harness = skirmish();
    let staged = attack_snapshot_stage::stage_missile(harness.world_mut());
    let full = {
        let victim = &harness.world().entities[&staged.victim];
        victim.hp + victim.shields
    };
    harness.resume();
    let mut launched = None;
    let mut damaged = None;
    for _ in 0..4_000 {
        harness.step(1);
        let world = harness.world();
        if launched.is_none()
            && world
                .projectiles
                .iter()
                .any(|projectile| projectile.attacker_id == Some(staged.attacker))
        {
            launched = Some(world.current_tick);
        }
        let victim = &world.entities[&staged.victim];
        if damaged.is_none() && victim.hp + victim.shields < full {
            damaged = Some(world.current_tick - u32::from(victim.ticks_since_last_damage));
        }
        if !alert_log(&harness).alerts().is_empty() {
            break;
        }
    }
    harness.pause();
    let launched = launched.expect("the missile soldier launched");
    let damaged = damaged.expect("the missile landed");
    assert!(
        launched < damaged,
        "the missile flew: {launched} then {damaged}"
    );
    let alert = alert_log(&harness).alerts()[0];
    assert_eq!(
        alert.tick, damaged,
        "raised on the arrival tick, not at launch"
    );
    assert!(alert.at.distance(staged.low) < 1.0, "at the victim");
}

/// B-248: damage over time (a storm, which has no strike event) raises an alert, and every
/// damaging tick refreshes the victim's struck flash.
#[test]
fn m8_damage_over_time_alerts_and_refreshes_the_flash_on_each_damaging_tick() {
    let mut harness = skirmish();
    let staged = attack_snapshot_stage::stage_caster(harness.world_mut());
    run_ticks(&mut harness, 2);
    assert!(
        alert_log(&harness).alerts().is_empty(),
        "nothing struck yet"
    );
    attack_snapshot_stage::cast_storm(harness.world_mut(), &staged);
    let vitals = |harness: &Harness| {
        let victim = &harness.world().entities[&staged.victim];
        victim.hp + victim.shields
    };
    harness.resume();
    let mut last = vitals(&harness);
    let mut damaging = Vec::new();
    for _ in 0..80 {
        harness.step(1);
        let now = vitals(&harness);
        if now < last {
            let victim = &harness.world().entities[&staged.victim];
            damaging.push(harness.world().current_tick - u32::from(victim.ticks_since_last_damage));
        }
        last = now;
    }
    harness.pause();
    assert!(damaging.len() >= 3, "the storm damaged on {damaging:?}");
    let alerts = alert_log(&harness).alerts();
    assert_eq!(
        alerts.len(),
        1,
        "one alert; the overlap rule holds the rest"
    );
    assert_eq!(
        alerts[0].tick, damaging[0],
        "raised on the first damaging tick"
    );
    let last_damage = *damaging.last().expect("damaged");
    assert!(
        alert_log(&harness).flashes(staged.victim, last_damage, 1),
        "the flash was refreshed on the last damaging tick {last_damage}"
    );
}

// --- M-9: B-183's attacker snapshot on the minimap (B-204) ---------------------------------------

/// The HUD's copy of the viewer's view.
fn view(harness: &Harness) -> &sim_types::PlayerView {
    &harness
        .app
        .world()
        .resource::<client::battle_hud::model::HudModel>()
        .view
}

/// Runs frames until `done`, the clock running, then pauses.
fn run_until(harness: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    harness.resume();
    for _ in 0..4_000 {
        if done(harness) {
            harness.pause();
            return;
        }
        harness.step(1);
    }
    panic!("gave up waiting until {what}");
}

/// The marks at the snapped centre of map point `world`, in `color`.
fn marks_at(harness: &Harness, world: Vec2, color: [f32; 4]) -> Vec<MinimapMark> {
    let frame = frame(harness);
    let centre = centre_of(&frame.layout().expect("a layout"), world);
    frame
        .marks()
        .iter()
        .filter(|mark| mark.a == centre && mark.color == color)
        .copied()
        .collect()
}

#[test]
fn m9_the_attacker_snapshot_is_listed_while_the_view_lists_it_and_never_picked() {
    let mut harness = skirmish();
    let staged = attack_snapshot_stage::stage(harness.world_mut());
    run_until(&mut harness, "the attacker leaves a snapshot", |harness| {
        view(harness)
            .attack_snapshots
            .iter()
            .any(|entry| entry.entity == staged.attacker)
    });
    harness.step(1);
    let entry = view(&harness).attack_snapshots[0].clone();
    let at = Vec2::new(entry.bubble.world_pos[0], entry.bubble.world_pos[1]);
    let enemy = palette_color(&harness, entry.bubble.owner);
    let squares = marks_at(&harness, at, enemy);
    let [square] = squares.as_slice() else {
        panic!("one square of the attacker's colour at its image: {squares:?}");
    };
    let layout = frame(&harness).layout().expect("a layout");
    let style = harness.app.world().resource::<MinimapStyle>();
    let half = (entry.bubble.radius * layout.scale).max(style.min_dot_px * 0.5);
    assert_eq!(square.b, [half, half], "sized as the unit");
    assert_eq!(images(&harness), 1, "listed as an image");
    // A minimap right click on it with the struck soldier selected is a ground order.
    harness.look_at((staged.high + staged.low) * 0.5);
    harness.select(staged.victim);
    assert_eq!(harness.selection().ids(), [staged.victim]);
    right_click_minimap(&mut harness, at);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(orders[0].order, UnitOrder::Move { .. }),
        "a press on a snapshot is a press on the ground: {:?}",
        orders[0].order
    );
    // The view drops the image (the 25-tick cap, or sight): the square goes on that tick.
    // A local air unit with media above the attacker shows it, which drops its image.
    let flyer = {
        let registry = harness
            .app
            .world()
            .resource::<client::bubble_shader::FlipbookRegistry>();
        harness
            .world()
            .catalog
            .archetypes()
            .filter(|arch| registry.get_meta(arch.unit_type_id).is_some())
            .find(|arch| {
                arch.default_locomotion.mover_type == sim_types::MoverType::Air
                    && arch.default_locomotion.max_speed > sim_types::SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .expect("the catalog ships an air unit with media")
    };
    harness
        .world_mut()
        .spawn_unit(
            flyer,
            LOCAL_PLAYER,
            battle_harness::sim_position(staged.high + Vec2::new(0.0, 1.0)),
        )
        .expect("the air is open");
    run_until(&mut harness, "the view drops the snapshot", |harness| {
        view(harness).attack_snapshots.is_empty()
    });
    assert_eq!(
        images(&harness),
        0,
        "no image is listed once the view drops it"
    );
}

/// How many marks the frame lists for an image.
fn images(harness: &Harness) -> usize {
    frame(harness)
        .subjects()
        .iter()
        .filter(|subject| **subject == client::minimap::marks::MarkSubject::Image)
        .count()
}

// --- M-10: rally lines ---------------------------------------------------------------------------

/// The segment marks of the frame, as `(from, to)` pixels.
fn segments(harness: &Harness) -> Vec<([f32; 2], [f32; 2])> {
    frame(harness)
        .marks()
        .iter()
        .filter(|mark| mark.kind == MARK_SEGMENT)
        .map(|mark| (mark.a, mark.b))
        .collect()
}

/// The lines M-10 expects for `structure`: from its presented centre to each slot's first
/// waypoint, then waypoint to waypoint, in the view's `(slot, index)` order; written again here
/// so that the test does not read the code it checks.
fn expected_rally_lines(harness: &Harness, structure: EntityId) -> Vec<([f32; 2], [f32; 2])> {
    let layout = frame(harness).layout().expect("a layout");
    let pixel = |world: [f32; 2]| layout.to_minimap(Vec2::from_array(world)).to_array();
    let origin = presented(harness, structure).expect("the structure is presented");
    let origin = [origin.world_pos[0], origin.world_pos[1]];
    let mut rallies: Vec<_> = view(harness)
        .rallies
        .iter()
        .filter(|rally| rally.entity == structure)
        .collect();
    rallies.sort_by_key(|rally| (rally.slot, rally.index));
    let mut lines = Vec::new();
    let mut previous: Option<(u8, [f32; 2])> = None;
    for rally in rallies {
        let from = match previous {
            Some((slot, point)) if slot == rally.slot => point,
            _ => origin,
        };
        lines.push((pixel(from), pixel(rally.point)));
        previous = Some((rally.slot, rally.point));
    }
    lines
}

#[test]
fn m10_the_selected_structures_rallies_are_lines_from_the_structure() {
    let mut harness = skirmish();
    let structure = harness.local_structure();
    harness.look_at_unit(structure);
    // A worker has no rally: its only lines are its order path (B-249).
    let worker = mobile(&harness, LOCAL_PLAYER)[0];
    harness.select(worker);
    assert_eq!(
        segments(&harness),
        expected_order_lines(&harness, worker),
        "a unit draws no rally line"
    );
    harness.select(structure);
    assert_eq!(
        segments(&harness),
        expected_rally_lines(&harness, structure)
    );
    let before = segments(&harness).len();
    let home = harness.simulated_position(structure);
    let first = harness.open_ground(home, 8.0);
    let second = harness.open_ground(home, 14.0);
    let at = harness.ground_on_screen(first);
    harness.click(MouseButton::Right, at);
    let at = harness.ground_on_screen(second);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Right, at);
    });
    run_ticks(&mut harness, 3);
    harness.step(1);
    let lines = segments(&harness);
    assert_eq!(lines, expected_rally_lines(&harness, structure));
    assert!(
        lines.len() >= 2 && lines.len() >= before,
        "the rally and its queued waypoint: {lines:?}"
    );
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();
    harness.step(1);
    assert_eq!(segments(&harness), [], "deselected, no line");
}

// --- M-15: order paths of selected units (B-249) ------------------------------------------------

/// The lines M-15 expects for the unit `id`: from its presented centre through the place of each
/// queued order the view lists, in index order, each in its kind's colour; written again here so
/// that the test does not read the code it checks.
fn expected_order_paths(harness: &Harness, id: EntityId) -> Vec<([f32; 2], [f32; 2], [f32; 4])> {
    let layout = frame(harness).layout().expect("a layout");
    let style = harness.app.world().resource::<MinimapStyle>();
    let pixel = |world: [f32; 2]| layout.to_minimap(Vec2::from_array(world)).to_array();
    let origin = presented(harness, id).expect("the unit is presented");
    let mut from = [origin.world_pos[0], origin.world_pos[1]];
    let mut paths: Vec<_> = view(harness)
        .order_paths
        .iter()
        .filter(|path| path.entity == id)
        .collect();
    paths.sort_by_key(|path| path.index);
    let mut lines = Vec::new();
    for path in paths {
        let color = match path.kind {
            sim_types::OrderPathKind::Move => style.order_paths.move_,
            sim_types::OrderPathKind::Attack => style.order_paths.attack,
            sim_types::OrderPathKind::Other => style.order_paths.other,
        };
        lines.push((pixel(from), pixel(path.point), color.linear));
        from = path.point;
    }
    lines
}

/// [`expected_order_paths`] without colours.
fn expected_order_lines(harness: &Harness, id: EntityId) -> Vec<([f32; 2], [f32; 2])> {
    expected_order_paths(harness, id)
        .into_iter()
        .map(|(a, b, _)| (a, b))
        .collect()
}

/// The segment marks of the frame with their colours.
fn coloured_segments(harness: &Harness) -> Vec<([f32; 2], [f32; 2], [f32; 4])> {
    frame(harness)
        .marks()
        .iter()
        .filter(|mark| mark.kind == MARK_SEGMENT)
        .map(|mark| (mark.a, mark.b, mark.color))
        .collect()
}

#[test]
fn m15_a_selected_units_queued_moves_are_lines_from_the_unit() {
    let mut harness = skirmish();
    let worker = mobile(&harness, LOCAL_PLAYER)[0];
    harness.look_at_unit(worker);
    harness.select(worker);
    let home = harness.simulated_position(worker);
    let first = harness.open_ground(home, 6.0);
    let second = harness.open_ground(first, 6.0);
    // Two moves, the second queued, as setup: the orders' input is proved by the battle input
    // tests; this test is about what is drawn.
    let unit = harness
        .world_mut()
        .entities
        .get_mut(&worker)
        .expect("the worker lives");
    for (point, queue) in [(first, false), (second, true)] {
        unit.issue_order(
            UnitOrder::Move {
                target: battle_harness::sim_position(point),
            },
            queue,
        )
        .expect("a move is admitted");
    }
    run_ticks(&mut harness, 2);
    harness.step(1);
    let paths = view(&harness)
        .order_paths
        .iter()
        .filter(|path| path.entity == worker)
        .map(|path| (path.kind, path.point))
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 2, "two queued moves: {paths:?}");
    assert!(paths
        .iter()
        .all(|(kind, _)| *kind == sim_types::OrderPathKind::Move));
    let lines = coloured_segments(&harness);
    assert_eq!(lines.len(), 2, "two segments: {lines:?}");
    assert_eq!(lines, expected_order_paths(&harness, worker));
    let green = harness
        .app
        .world()
        .resource::<MinimapStyle>()
        .order_paths
        .move_;
    assert!(lines.iter().all(|(_, _, color)| *color == green.linear));
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSelection>()
        .clear();
    harness.step(1);
    assert_eq!(segments(&harness), [], "unselected, no line");
}

/// The order lines, in minimap pixels, that the builder draws for own units all selected, each
/// given as where it stands and the places of its moves (world units).
fn order_lines(harness: &Harness, units: &[(Vec2, &[Vec2])]) -> Vec<([f32; 2], [f32; 2])> {
    let world = harness.app.world();
    let template = presented(harness, mobile(harness, LOCAL_PLAYER)[0]).expect("presented");
    let (mut bubbles, mut selected, mut paths) = (Vec::new(), Vec::new(), Vec::new());
    for ((at, places), id) in units.iter().zip(1_u32..) {
        let mut bubble = template.clone();
        bubble.entity_id = EntityId(id);
        bubble.world_pos = [at.x, at.y, 0.0];
        bubbles.push(bubble);
        selected.push(EntityId(id));
        paths.extend(
            places
                .iter()
                .zip(0_u8..)
                .map(|(point, index)| sim_types::OrderPathView {
                    entity: EntityId(id),
                    index,
                    kind: sim_types::OrderPathKind::Move,
                    point: point.to_array(),
                }),
        );
    }
    let sources = MarkSources {
        layout: frame(harness).layout().expect("a layout"),
        style: world.resource::<MinimapStyle>(),
        mode: ColorMode::Team,
        viewer: Some(LOCAL_PLAYER),
        fog: None,
        bubbles: &bubbles,
        catalog: Some(&harness.world().catalog),
        palette: None,
        objects: &[],
        nodes: &[],
        selected: &selected,
        snapshots: &[],
        rallies: &[],
        order_paths: &paths,
        alerts: None,
        tick: 0,
    };
    let mut bundles = OrderPathBundles::default();
    let (mut marks, mut subjects) = (Vec::new(), Vec::new());
    build_marks(&sources, &mut bundles, &mut marks, &mut subjects);
    let kinds: Vec<_> = marks.iter().map(|mark| mark.kind).collect();
    let first_dot = kinds.len() - units.len();
    assert!(
        kinds[first_dot..].iter().all(|kind| *kind == MARK_SQUARE),
        "the units' dots lie above the lines: {kinds:?}"
    );
    marks
        .iter()
        .filter(|mark| mark.kind == MARK_SEGMENT)
        .map(|mark| (mark.a, mark.b))
        .collect()
}

#[test]
fn m15_units_that_walk_side_by_side_share_one_order_line() {
    let harness = skirmish();
    let layout = frame(&harness).layout().expect("a layout");
    let pixel = |x: f32, y: f32| layout.to_minimap(Vec2::new(x, y)).to_array();
    // Six units in a row two apart, each sent to its own place beside the others'.
    let far: Vec<[Vec2; 1]> = (0_u8..6)
        .map(|i| [Vec2::new(60.0, 20.0 + f32::from(i))])
        .collect();
    let mut units: Vec<(Vec2, &[Vec2])> = far
        .iter()
        .zip(0_u8..)
        .map(|(places, i)| (Vec2::new(20.0, 20.0 + 2.0 * f32::from(i)), &places[..]))
        .collect();
    assert_eq!(
        order_lines(&harness, &units),
        [(pixel(20.0, 25.0), pixel(60.0, 22.5))]
    );

    // A second group far from the first one, sent elsewhere, has its own line.
    let elsewhere = [Vec2::new(60.0, 70.0)];
    units.extend([
        (Vec2::new(20.0, 60.0), &elsewhere[..]),
        (Vec2::new(20.0, 62.0), &elsewhere[..]),
    ]);
    let mut lines = order_lines(&harness, &units);
    lines.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let mut expected = [
        (pixel(20.0, 25.0), pixel(60.0, 22.5)),
        (pixel(20.0, 61.0), pixel(60.0, 70.0)),
    ];
    expected.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    assert_eq!(lines, expected);

    // One unit keeps its own path, place by place.
    let queued = [Vec2::new(40.3, 31.7), Vec2::new(12.9, 44.1)];
    assert_eq!(
        order_lines(&harness, &[(Vec2::new(17.2, 23.9), &queued[..])]),
        [
            (pixel(17.2, 23.9), pixel(40.3, 31.7)),
            (pixel(40.3, 31.7), pixel(12.9, 44.1)),
        ]
    );
}

// --- M-14: remembered structures (Amendment 1, B-252) -------------------------------------------

/// The enemy's start structure: its entity and map centre.
fn enemy_start_structure(harness: &Harness) -> (EntityId, Vec2) {
    let world = harness.world();
    let id = world
        .map
        .structures()
        .keys()
        .copied()
        .find(|id| world.entities.get(id).is_some_and(|e| e.owner == ENEMY))
        .expect("the enemy starts with a structure");
    (id, harness.simulated_position(id))
}

/// Spawns a scout of the local player beside `at`, of the local workers' type.
fn scout_at(harness: &mut Harness, at: Vec2) -> EntityId {
    let kind = harness.world().entities[&mobile(harness, LOCAL_PLAYER)[0]].unit_type_id;
    let spot = harness.open_ground(at, 5.0);
    harness
        .world_mut()
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(spot))
        .expect("open ground")
}

#[test]
fn m14_a_remembered_structure_is_a_square_of_its_owner_until_the_spot_is_seen() {
    let mut harness = skirmish();
    let (structure, at) = enemy_start_structure(&harness);
    let scout = scout_at(&mut harness, at);
    run_ticks(&mut harness, 3);
    harness.step(1);
    assert_eq!(images(&harness), 0, "never while shown");
    harness
        .world_mut()
        .entities
        .get_mut(&scout)
        .expect("the scout")
        .hp = sim_types::SimScalar::ZERO;
    run_ticks(&mut harness, 3);
    harness.step(1);
    let entry = view(&harness)
        .remembered_structures
        .iter()
        .find(|entry| entry.entity == structure)
        .cloned()
        .expect("the view remembers the structure");
    let style = harness.app.world().resource::<MinimapStyle>().clone();
    let mut colour = palette_color(&harness, ENEMY);
    colour[3] = style.remembered_alpha;
    let image_at = Vec2::new(entry.bubble.world_pos[0], entry.bubble.world_pos[1]);
    let squares = marks_at(&harness, image_at, colour);
    let [square] = squares.as_slice() else {
        panic!("one square of the owner's colour at the image: {squares:?}");
    };
    let layout = frame(&harness).layout().expect("a layout");
    let (w, h) = entry.bubble.shape.footprint().expect("a structure");
    let half = layout
        .pixels(f32::from(w.max(h)) * 0.5)
        .max(style.min_dot_px * 0.5);
    assert_eq!(square.b, [half, half], "the footprint's half-width");
    // Drawn after the resources and before the live structures.
    let frame_now = frame(&harness);
    let index = frame_now
        .marks()
        .iter()
        .position(|mark| mark == square)
        .expect("listed");
    let subjects = frame_now.subjects();
    assert!(
        subjects[..index]
            .iter()
            .all(|subject| !matches!(subject, client::minimap::marks::MarkSubject::Bubble(_))),
        "before every live structure and unit"
    );
    assert!(
        subjects[index + 1..]
            .iter()
            .all(|subject| !matches!(subject, client::minimap::marks::MarkSubject::Node(_))),
        "after every resource"
    );
    // Team mode: hostile.
    harness
        .app
        .world_mut()
        .resource_mut::<MinimapSettings>()
        .color_mode = ColorMode::Team;
    harness.step(1);
    let mut hostile = style.team.hostile.linear;
    hostile[3] = style.remembered_alpha;
    assert_eq!(
        marks_at(&harness, image_at, hostile).len(),
        1,
        "team mode: hostile"
    );
    harness
        .app
        .world_mut()
        .resource_mut::<MinimapSettings>()
        .color_mode = ColorMode::Player;
    // A minimap right click on it is a ground order.
    let worker = mobile(&harness, LOCAL_PLAYER)[0];
    harness.look_at_unit(worker);
    harness.select(worker);
    right_click_minimap(&mut harness, image_at);
    let orders = pending(&harness);
    assert!(
        matches!(
            orders.last().map(|o| &o.order),
            Some(UnitOrder::Move { .. })
        ),
        "a press on a remembered structure is a press on the ground: {orders:?}"
    );
    // The spot is seen again: the image is gone, the live structure is listed instead.
    scout_at(&mut harness, at);
    run_ticks(&mut harness, 3);
    harness.step(1);
    assert!(
        view(&harness)
            .remembered_structures
            .iter()
            .all(|entry| entry.entity != structure),
        "the view drops it"
    );
    assert_eq!(images(&harness), 0, "no image square once it is shown");
}

// --- F-8: one fog for both views (plan 2026-12-02-fog-of-war-presentation WP3) -----------------

/// Every cell's state, the world field's target and shown bytes, and the minimap's fog byte.
fn fog_bytes(harness: &Harness) -> Vec<(VisibilityState, u8, u8, u8)> {
    let world = harness.app.world();
    let fog = world.resource::<BattleFog>();
    let field = world.resource::<FogField>();
    let minimap = frame(harness).fog();
    assert_eq!(field.size(), frame(harness).map_size(), "one map");
    assert_eq!(minimap.len(), field.levels().len(), "one byte per cell");
    fog.cell_states()
        .iter()
        .zip(field.targets())
        .zip(field.levels())
        .zip(minimap)
        .map(|(((state, target), shown), mini)| (*state, *target, *shown, *mini))
        .collect()
}

/// F-8: for every cell of a staged view holding all three states, the minimap's fog byte is the
/// minimap's darkening of the level the world's field draws the cell at, on every frame of the
/// fades the staging starts; once settled, both bytes are one function of the cell's state: the
/// field's the look's level of it, the minimap's `minimap.ron`'s darkening of it.
#[test]
fn f8_the_minimap_and_the_world_draw_one_fog() {
    let mut harness = skirmish();
    harness.step(2);
    let generation = harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .generation()
        .expect("a committed session");
    let mut staged = view(&harness).clone();
    let width = staged.map_width as usize;
    let rotation = [
        VisibilityState::Unexplored,
        VisibilityState::Fogged,
        VisibilityState::Visible,
    ];
    for (index, state) in staged.visibility.iter_mut().enumerate() {
        let (x, y) = (index % width, index / width);
        // Bands three cells wide, so most cells change state and every change of state occurs.
        *state = rotation[(x / 3 + y / 3) % rotation.len()];
    }
    // The same session, viewer and tick: the HUD's next refresh takes this fog as current.
    harness.app.world_mut().resource_mut::<BattleFog>().refill(
        generation,
        &staged,
        std::iter::empty(),
    );

    let style = harness.app.world().resource::<MinimapStyle>().clone();
    let look = harness.app.world().resource::<FogOfWarLook>().clone();
    let levels = look.levels();
    let darkening = style.fog_darkening;
    let mut faded_frames = 0;
    for _ in 0..20 {
        harness.step(1);
        let bytes = fog_bytes(&harness);
        assert_eq!(bytes.len(), staged.visibility.len());
        if harness.app.world().resource::<FogField>().is_fading() {
            faded_frames += 1;
        }
        for (index, (state, _, shown, mini)) in bytes.iter().enumerate() {
            assert_eq!(*state, staged.visibility[index], "the staged view is drawn");
            assert_eq!(
                *mini,
                fog_byte(darkening, levels, *shown),
                "cell {index}: the minimap draws the world's level {shown}"
            );
        }
    }
    assert!(faded_frames > 0, "the comparison covers frames of a fade");
    assert!(
        !harness.app.world().resource::<FogField>().is_fading(),
        "settled within 20 frames of 40 ms"
    );
    let unit_byte = |value: f32| (value * 255.0).round() as u8;
    for (state, target, shown, mini) in fog_bytes(&harness) {
        let (level, dark) = match state {
            VisibilityState::Visible => (levels.visible, darkening.visible),
            VisibilityState::Fogged => (levels.fogged, darkening.fogged),
            VisibilityState::Unexplored => (levels.unexplored, darkening.unexplored),
        };
        assert_eq!(
            (target, shown),
            (level, level),
            "{state:?}: the world's level"
        );
        assert_eq!(mini, unit_byte(dark), "{state:?}: the minimap's darkening");
    }
}

// --- The shader ----------------------------------------------------------------------------------

#[test]
fn the_shipped_shader_validates_with_its_entry_points() {
    let source = std::fs::read_to_string(assets().join(client::minimap::render::MINIMAP_SHADER))
        .expect("the shipped shader");
    let module = naga::front::wgsl::parse_str(&source).expect("the shader parses");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("the shader validates");
    let entries: Vec<&str> = module
        .entry_points
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    for name in ["terrain_vs", "terrain_fs", "mark_vs", "mark_fs"] {
        assert!(entries.contains(&name), "{name} in {entries:?}");
    }
}
