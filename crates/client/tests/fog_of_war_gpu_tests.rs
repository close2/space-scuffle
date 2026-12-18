//! Fog of war in the world view on a real GPU: three ground states and soft borders (plan
//! `2026-12-02-fog-of-war-presentation` WP1, F-1, F-2 and the render half of F-4; B-279), and the
//! map billboards darkened by their cells' levels (WP2, F-7).
//!
//! # Responsibility
//! Proves the terrain's fog-of-war shading all the way to pixels, on the real `terrain.wgsl` and
//! `fog_of_war.wgsl`, the shipped skirmish and its shipped textures. The production client plays
//! the skirmish in a real window. Its child picks a patch of flat open ground near the middle of
//! the map, frames it with the clock stopped, and shoots the same view as the patch passes
//! through the viewer's three states:
//! - `fogged`: as the battle starts. The simulation starts every cell of a melee map fogged
//!   (`SimWorld::new` calls `set_all_fogged`: a melee player knows the terrain), and nothing of
//!   the player's sees the middle of the map.
//! - `unexplored`: the same ground marked never seen in the view the HUD holds, before the fog
//!   copies it. No cell of the shipped skirmish is ever unexplored, so this stages the state the
//!   presentation must still draw; the simulation is not touched.
//! - `visible`: a local scout three cells beside the patch sees it. Its sight ends a few cells to
//!   the other side, so a visible-to-fogged border crosses the patch's row in the same frame.
//! - `nofog`: the same frame with `OVERLAY_FLAG_FOG_OF_WAR` cleared, which is how the sandbox,
//!   the editor and the headless check draw every cell (none of them sets the flag; that half of
//!   the claim is `battle_fog_tests.rs`'s `only_the_player_profile_shades_the_fog_of_war`).
//!
//! The parent measures the mean linear luminance of the patch's window pixels in each shot and
//! asserts F-1: visible is at least [`VISIBLE_OVER_FOGGED`] times fogged, fogged at least
//! [`FOGGED_OVER_UNEXPLORED`] times unexplored, and unexplored at most [`UNEXPLORED_SHARE`] of
//! visible; and every pixel of the visible patch is within one level of 255 of the `nofog`
//! patch. For F-2 it divides each pixel along the border's row in `visible` by the same pixel of
//! `nofog`, which cancels the ground's texture, and asserts that the ratio climbs from the
//! fogged plateau to the visible one over at least [`MIN_EDGE_CELLS`] of a cell. The child
//! projects each sample of the row from a world point, so distances are in cells.
//!
//! Then the scout dies, the clock runs [`STEADY_TICKS`] ticks and the child reads the upload's
//! evidence (F-4, render half): the field was written in place as the scout's sight left the
//! patch and faded (WP3: a view that changes nothing is not written), into the one texture Bevy
//! created for it.
//!
//! A second child (F-7) frames the mineral node farthest from both start positions and shoots it
//! fogged (as the battle starts), unexplored (staged on the HUD's view as above) and visible (a
//! local scout beside it). The parent asserts that the unexplored node keeps the unexplored
//! level's share of the visible node's mean linear luminance, within [`NODE_LEVEL_TOLERANCE`],
//! and that the fogged node lies between the two.
//!
//! # How it fits
//! The child re-executes this test binary through `support/gpu_run.rs` (charter §7), as
//! `attack_snapshot_gpu_tests.rs` does: radv locally under the GPU lock, lavapipe on CI.
//!
//! # Invariants verified
//! - Every shot is taken with the clock stopped, after the camera's look height held still, and
//!   after the fog copied a view written after the staging, in which every cell of the patch
//!   holds the shot's state.
//! - No shot is taken before the scene could be drawn whole for some frames: no render
//!   pipeline compiling and no map sprite loading (`support/shot_ready.rs`, B-262); such a frame
//!   leaves their draws out.
//! - Setting `SPACE_SCUFFLE_FOG_OF_WAR_KEEP` to a directory makes the parent copy the shots there,
//!   for review; it changes nothing the test asserts.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;
#[path = "support/shot_ready.rs"]
mod shot_ready;

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use client::battle_hud::model::HudModel;
use client::battle_pipeline::fog_field::FogField;
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::fog_of_war::upload::FogUploadEvidence;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::terrain::{TerrainParamsState, OVERLAY_FLAG_FOG_OF_WAR};
use client::{ClientMode, LabState, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_map::CellFlags;
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, VisibilityState};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the child writes to.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_FOG_OF_WAR_CHILD_OUT";
/// Environment variable naming a directory the parent copies the shots to, for review.
const KEEP_VAR: &str = "SPACE_SCUFFLE_FOG_OF_WAR_KEEP";
/// Name of the libtest entry the parent launches.
const CHILD_TEST: &str = "fog_of_war_child";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// File the child writes its [`FogReport`] to.
const REPORT_FILE: &str = "fog_of_war.ron";
/// The viewer: the scenario's first participant.
const LOCAL_PLAYER: PlayerId = PlayerId(0);

/// Camera distance, in world units, that frames the patch and its border from close by.
const CAMERA_DISTANCE: f32 = 16.0;
/// Rendered frames between a change and its capture, counted once the fog of war's fade settled
/// (plan `2026-12-02-fog-of-war-presentation` D-7) and the scene could be drawn whole for
/// [`shot_ready::IDLE_FRAMES`] frames (B-262).
const SETTLE_FRAMES: u32 = 4;
/// Frames the camera's look height must hold still before a shot.
const STILL_CAMERA_FRAMES: u32 = 3;
/// Half the side of the measured patch round the chosen cell's centre, world units.
const PATCH_HALF: f32 = 0.45;
/// Cells each way from the chosen cell that must share its state, kind and level.
const PATCH_REACH: i32 = 2;
/// The first scout stands this many cells along +x of the chosen cell.
const SCOUT_OFFSET: i32 = 3;
/// Cells along −x of the chosen cell that must be open ground of its kind and level, so that
/// the scout's sight edge on that side lies on flat, open ground.
const ROW_REACH: i32 = 9;
/// Ticks the clock runs after the shots, to watch the upload in steady state.
const STEADY_TICKS: u32 = 25;
/// Points sampled per cell along the border row.
const BORDER_SAMPLES_PER_CELL: u32 = 40;
/// Cells either side of the border the row samples.
const BORDER_REACH_CELLS: f32 = 2.5;
/// Cells from the border at which each plateau's samples start: past the half of the shipped
/// border width (2 cells, plan WP4) and the half cell of the bilinear read.
const PLATEAU_FROM_CELLS: f64 = 1.5;
/// Cells on each side of the border, along the row, that must hold that side's state: every
/// cell a plateau sample reads.
const BORDER_HELD_CELLS: i64 = 3;

/// F-1: smallest ratio of visible to fogged mean linear luminance.
const VISIBLE_OVER_FOGGED: f64 = 1.8;
/// F-1: smallest ratio of fogged to unexplored mean linear luminance.
const FOGGED_OVER_UNEXPLORED: f64 = 3.0;
/// F-1: largest share of the visible patch's mean linear luminance unexplored ground keeps.
const UNEXPLORED_SHARE: f64 = 0.10;
/// F-2: the shortest distance, in cells, over which the border's ratio climbs from 5 % to 95 %
/// of the way between the fogged and the visible plateaus.
const MIN_EDGE_CELLS: f64 = 0.5;

/// The shots, in order.
const SHOTS: [&str; 4] = ["fogged", "unexplored", "visible", "nofog"];

/// What the child saw.
#[derive(Debug, Default, Serialize, Deserialize)]
struct FogReport {
    /// The measured patch in physical window pixels: `[left, top, right, bottom]`, right and
    /// bottom exclusive.
    patch: [u32; 4],
    /// The chosen cell.
    cell: [u32; 2],
    /// For each shot of [`SHOTS`], whether every cell of the patch held the shot's state.
    states_held: Vec<bool>,
    /// The first fogged cell of the patch's row beyond the scout's sight, toward −x, and whether
    /// the [`BORDER_HELD_CELLS`] cells on each side of the border hold one state.
    border_cell: [u32; 2],
    /// Whether the [`BORDER_HELD_CELLS`] cells each side of the border held fogged and visible.
    border_held: bool,
    /// The border's row, sampled toward +x: `(cells from the border, window x, window y)`.
    border: Vec<(f32, u32, u32)>,
    /// The field's uploads before and after the running ticks.
    uploads: (u64, u64),
    /// Field textures written in the whole run.
    textures: u64,
    /// Ticks published during the running window.
    ticked: u32,
}

/// Runs the child on the virtual GPU and returns its report and directory.
fn run_child(what: &str) -> TestResult<(FogReport, tempfile::TempDir)> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation(what);
    let report = ron::from_str(&std::fs::read_to_string(
        directory.path().join(REPORT_FILE),
    )?)?;
    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        std::fs::create_dir_all(&keep)?;
        for entry in std::fs::read_dir(directory.path())? {
            let entry = entry?;
            std::fs::copy(entry.path(), Path::new(&keep).join(entry.file_name()))?;
        }
    }
    Ok((report, directory))
}

/// F-1, F-2 and F-4's render half: unexplored, fogged and visible ground differ in the world view
/// by the fog's levels, visible ground is drawn as without fog, a border is soft, and the field is
/// written in place.
#[test]
fn fog_of_war_shades_the_world_view_on_the_real_shader() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let (report, directory) = run_child("fog of war")?;
    assert_eq!(report.states_held, vec![true; SHOTS.len()], "{report:?}");
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let [fogged, unexplored, visible, nofog] = [
        shot(SHOTS[0])?,
        shot(SHOTS[1])?,
        shot(SHOTS[2])?,
        shot(SHOTS[3])?,
    ];
    let driver = gpu_run::selected_driver().driver.name();
    assert_three_states(&report, [&fogged, &unexplored, &visible], driver);
    let largest = largest_difference(&visible, &nofog, report.patch);
    eprintln!("visible against no fog: largest channel difference {largest} levels");
    assert!(
        largest <= 1,
        "visible ground differs from ground without fog by {largest} levels"
    );
    assert_soft_border(&report, &visible, &nofog);
    eprintln!(
        "uploads {:?} over {} ticks, {} field texture(s)",
        report.uploads, report.ticked, report.textures
    );
    assert!(report.ticked > 0, "premise: the clock ran: {report:?}");
    assert!(
        report.uploads.1 > report.uploads.0,
        "the field was not written while the clock ran: {report:?}"
    );
    assert_eq!(
        report.textures, 1,
        "the field was written into more than the one texture Bevy created"
    );
    Ok(())
}

/// F-1: the three states' mean linear luminance over the patch.
fn assert_three_states(
    report: &FogReport,
    [fogged, unexplored, visible]: [&image::RgbImage; 3],
    driver: &str,
) {
    let pixels = patch_pixels(report.patch, visible);
    assert!(pixels > 100, "the patch is on screen: {report:?}");
    let [lum_fogged, lum_unexplored, lum_visible] = [
        mean_luminance(fogged, report.patch),
        mean_luminance(unexplored, report.patch),
        mean_luminance(visible, report.patch),
    ];
    eprintln!(
        "driver {driver}: patch {:?} of {pixels} pixels round cell {:?}; mean linear luminance \
         unexplored {lum_unexplored:.4}, fogged {lum_fogged:.4}, visible {lum_visible:.4}; \
         visible/fogged {:.2}, fogged/unexplored {:.2}, unexplored/visible {:.3}",
        report.patch,
        report.cell,
        lum_visible / lum_fogged,
        lum_fogged / lum_unexplored,
        lum_unexplored / lum_visible,
    );
    assert!(
        lum_visible >= VISIBLE_OVER_FOGGED * lum_fogged,
        "visible {lum_visible:.4} is not at least {VISIBLE_OVER_FOGGED} x fogged {lum_fogged:.4}"
    );
    assert!(
        lum_fogged >= FOGGED_OVER_UNEXPLORED * lum_unexplored,
        "fogged {lum_fogged:.4} is not at least {FOGGED_OVER_UNEXPLORED} x unexplored \
         {lum_unexplored:.4}"
    );
    assert!(
        lum_unexplored <= UNEXPLORED_SHARE * lum_visible,
        "unexplored {lum_unexplored:.4} is more than {UNEXPLORED_SHARE} of visible \
         {lum_visible:.4}"
    );
}

/// F-2: along the border's row, the ratio of `visible` to `nofog` climbs from the fogged plateau
/// to the visible one over at least [`MIN_EDGE_CELLS`].
fn assert_soft_border(report: &FogReport, visible: &image::RgbImage, nofog: &image::RgbImage) {
    assert!(
        report.border_held,
        "premise: a fogged-to-visible border: {report:?}"
    );
    assert!(
        report.border.len() > 20,
        "premise: the row is sampled: {report:?}"
    );
    let ratios: Vec<(f64, f64)> = report
        .border
        .iter()
        .map(|&(along, x, y)| {
            let lit = luminance(nofog.get_pixel(x, y).0).max(1e-4);
            (f64::from(along), luminance(visible.get_pixel(x, y).0) / lit)
        })
        .collect();
    let plateau = |range: std::ops::RangeInclusive<f64>| {
        let mut values: Vec<f64> = ratios
            .iter()
            .filter(|(along, _)| range.contains(along))
            .map(|(_, ratio)| *ratio)
            .collect();
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let low = plateau(-f64::from(BORDER_REACH_CELLS)..=-PLATEAU_FROM_CELLS);
    let high = plateau(PLATEAU_FROM_CELLS..=f64::from(BORDER_REACH_CELLS));
    assert!(
        high >= VISIBLE_OVER_FOGGED * low,
        "premise: the row crosses from fogged ({low:.3}) to visible ({high:.3})"
    );
    let normalised = |ratio: f64| (ratio - low) / (high - low);
    let starts = ratios
        .iter()
        .find(|(_, ratio)| normalised(*ratio) > 0.05)
        .map(|(along, _)| *along)
        .expect("the ratio leaves the fogged plateau");
    let ends = ratios
        .iter()
        .find(|(_, ratio)| normalised(*ratio) >= 0.95)
        .map(|(along, _)| *along)
        .expect("the ratio reaches the visible plateau");
    let width = ends - starts;
    eprintln!(
        "border: fogged plateau {low:.3}, visible plateau {high:.3}; the ratio climbs from 5 % \
         at {starts:+.3} to 95 % at {ends:+.3} cells, over {width:.3} cells"
    );
    assert!(
        width >= MIN_EDGE_CELLS,
        "the border climbs over {width:.3} cells, less than {MIN_EDGE_CELLS}"
    );
}

/// The largest difference of one channel between `a` and `b` over `patch`, in levels.
fn largest_difference(a: &image::RgbImage, b: &image::RgbImage, patch: [u32; 4]) -> u8 {
    let [left, top, right, bottom] = clamp_patch(patch, a);
    let mut largest = 0;
    for y in top..bottom {
        for x in left..right {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            for channel in 0..3 {
                largest = largest.max(p[channel].abs_diff(q[channel]));
            }
        }
    }
    largest
}

/// `patch` cut to the image's bounds.
fn clamp_patch(patch: [u32; 4], image: &image::RgbImage) -> [u32; 4] {
    let [left, top, right, bottom] = patch;
    [
        left.min(image.width()),
        top.min(image.height()),
        right.min(image.width()),
        bottom.min(image.height()),
    ]
}

/// Pixels of `patch` inside `image`.
fn patch_pixels(patch: [u32; 4], image: &image::RgbImage) -> usize {
    let [left, top, right, bottom] = clamp_patch(patch, image);
    ((right - left) * (bottom - top)) as usize
}

/// One sRGB level in `[0, 255]` as linear light in `[0, 1]`.
fn linear(level: u8) -> f64 {
    let c = f64::from(level) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear luminance (Rec. 709) of one sRGB pixel.
fn luminance(pixel: [u8; 3]) -> f64 {
    0.2126 * linear(pixel[0]) + 0.7152 * linear(pixel[1]) + 0.0722 * linear(pixel[2])
}

/// Mean linear luminance over `patch`.
fn mean_luminance(image: &image::RgbImage, patch: [u32; 4]) -> f64 {
    let [left, top, right, bottom] = clamp_patch(patch, image);
    let mut sum = 0.0;
    for y in top..bottom {
        for x in left..right {
            sum += luminance(image.get_pixel(x, y).0);
        }
    }
    sum / patch_pixels(patch, image).max(1) as f64
}

// ---------------------------------------------------------------------------------------------
// The child
// ---------------------------------------------------------------------------------------------

/// What the child is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// The battle has not committed or published its second tick.
    #[default]
    Boot,
    /// The clock runs until a tick after `since` is published and every cell of the patch holds
    /// the state of shot `shot`, so the fog has copied a view written after the staging.
    Waiting { shot: usize, since: u32 },
    /// The clock is stopped; the camera's look height has held for `still` frames.
    Framing {
        shot: usize,
        still: u32,
        height: f32,
    },
    /// Shot `shot` is staged; `frames` rendered since.
    Settling { shot: usize, frames: u32 },
    /// Shot `shot` was requested and is being written.
    Capturing { shot: usize },
    /// The clock runs from tick `since` until tick `until`, to watch the upload.
    Running { since: u32, until: u32 },
    /// Everything is written.
    Done,
}

/// The state every cell of the patch holds in shot `shot`.
const fn shot_state(shot: usize) -> VisibilityState {
    match shot {
        0 => VisibilityState::Fogged,
        1 => VisibilityState::Unexplored,
        _ => VisibilityState::Visible,
    }
}

/// Finds the border the scout's sight draws on the patch's row toward −x, and samples the row
/// across it into `report`: the first cell that is not visible must be fogged, and the
/// [`BORDER_HELD_CELLS`] cells on each side of the border must hold one state.
fn record_border(
    report: &mut FogReport,
    model: &HudModel,
    world: &sim_core::SimWorld,
    camera: (&Camera, &GlobalTransform),
    (cx, cy): (u32, u32),
) {
    let row = i64::from(cy);
    let state = |x: i64| state_of(model, x, row);
    let Some(first) = (0..=i64::from(cx))
        .rev()
        .find(|x| state(*x) != Some(VisibilityState::Visible))
    else {
        return;
    };
    report.border_cell = [first as u32, cy];
    report.border_held = (0..BORDER_HELD_CELLS)
        .all(|step| state(first - step) == Some(VisibilityState::Fogged))
        && (1..=BORDER_HELD_CELLS)
            .all(|step| state(first + step) == Some(VisibilityState::Visible));
    let boundary = first as f32 + 1.0;
    let samples = (2.0 * BORDER_REACH_CELLS * BORDER_SAMPLES_PER_CELL as f32) as u32;
    report.border = (0..=samples)
        .map(|step| {
            let along = -BORDER_REACH_CELLS + step as f32 / BORDER_SAMPLES_PER_CELL as f32;
            let at = Vec2::new(boundary + along, cy as f32 + 0.5);
            let pixel = to_window(camera, Vec3::new(at.x, ground_at(world, at), at.y));
            (along, pixel.x as u32, pixel.y as u32)
        })
        .collect();
}

/// The child's staging.
#[derive(Resource, Default)]
struct Staging {
    directory: PathBuf,
    phase: Phase,
    /// The chosen cell.
    cell: Option<(u32, u32)>,
    /// Whether the view the HUD holds marks the patch unexplored (see [`stage_unexplored`]).
    unexplored: bool,
    /// The scout that sees the patch for the `visible` shot.
    scout: Option<EntityId>,
    report: FogReport,
}

/// The latest tick the session published, or 0 before the first.
fn published_tick(session: &BattleSession) -> u32 {
    session.published().map_or(0, |published| published.tick)
}

/// A map position as the simulation's fixed point.
fn sim_at(point: Vec2) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(point.x), SimScalar::from_num(point.y))
}

/// The centre of cell `(x, y)` on the map plane.
fn centre(cell: (u32, u32)) -> Vec2 {
    Vec2::new(cell.0 as f32 + 0.5, cell.1 as f32 + 0.5)
}

/// The viewer's state of cell `(x, y)` in `model`'s view, `None` off the map.
fn state_of(model: &HudModel, x: i64, y: i64) -> Option<VisibilityState> {
    let width = i64::from(model.view.map_width);
    let height = i64::from(model.view.map_height);
    if x < 0 || y < 0 || x >= width || y >= height {
        return None;
    }
    model
        .view
        .visibility
        .get(usize::try_from(y * width + x).ok()?)
        .copied()
}

/// Whether every cell within [`PATCH_REACH`] of `cell` holds `state`.
fn patch_holds(model: &HudModel, cell: (u32, u32), state: VisibilityState) -> bool {
    (-PATCH_REACH..=PATCH_REACH).all(|dy| {
        (-PATCH_REACH..=PATCH_REACH).all(|dx| {
            state_of(
                model,
                i64::from(cell.0) + i64::from(dx),
                i64::from(cell.1) + i64::from(dy),
            ) == Some(state)
        })
    })
}

/// Whether cell `(x, y)` is open ground with nothing on it, of `like`'s level and kind if given.
fn open_cell(
    map: &sim_map::GameMap,
    x: i64,
    y: i64,
    like: Option<&sim_map::grid::MapCell>,
) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return false;
    };
    map.cell(x, y).is_ok_and(|cell| {
        cell.flags.contains(CellFlags::GROUND_PATHABLE)
            && !cell
                .flags
                .intersects(CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF)
            && cell.ramp.is_none()
            && cell.occupying_resource.is_none()
            && like.is_none_or(|like| {
                cell.cliff_level == like.cliff_level && cell.terrain_kind == like.terrain_kind
            })
    })
}

/// The cell nearest the middle of the two start positions whose surroundings are open, flat
/// ground of one kind that the viewer remembers and does not see, with room on its row for the
/// scout and for the border its sight draws.
fn choose_cell(world: &sim_core::SimWorld, model: &HudModel, lab: &LabState) -> (u32, u32) {
    let mut starts = lab.battle_start_positions.values();
    let (a, b) = (
        starts.next().expect("the skirmish has a start position"),
        starts.next().expect("the skirmish has two start positions"),
    );
    let middle = Vec2::new(
        f32::midpoint(a.x.to_f32(), b.x.to_f32()),
        f32::midpoint(a.y.to_f32(), b.y.to_f32()),
    );
    let map = &world.map;
    let reach = i64::from(PATCH_REACH);
    let fits = |cx: i64, cy: i64| {
        let (Ok(x), Ok(y)) = (u32::try_from(cx), u32::try_from(cy)) else {
            return false;
        };
        let Ok(like) = map.cell(x, y) else {
            return false;
        };
        let row = (-i64::from(ROW_REACH)..=i64::from(SCOUT_OFFSET) + reach)
            .all(|dx| open_cell(map, cx + dx, cy, Some(like)));
        let square = (-reach..=reach).all(|dy| {
            (-reach..=reach).all(|dx| {
                open_cell(map, cx + dx, cy + dy, Some(like))
                    && state_of(model, cx + dx, cy + dy) == Some(VisibilityState::Fogged)
            })
        });
        row && square
    };
    let (mx, my) = (i64::from(middle.x as i32), i64::from(middle.y as i32));
    let limit = i64::from(map.width().max(map.height()));
    for radius in 0..limit {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) == radius && fits(mx + dx, my + dy) {
                    return ((mx + dx) as u32, (my + dy) as u32);
                }
            }
        }
    }
    panic!("no open, fogged ground on the skirmish map");
}

/// The window pixel of world point `point`.
fn to_window(camera: (&Camera, &GlobalTransform), point: Vec3) -> Vec2 {
    let (camera, transform) = camera;
    let rectangle = camera
        .physical_viewport_rect()
        .expect("the camera renders through a viewport");
    let size = rectangle.size().as_vec2();
    let clip_from_world = camera.clip_from_view() * transform.compute_matrix().inverse();
    let ndc = clip_from_world.project_point3(point);
    rectangle.min.as_vec2() + Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * size
}

/// The window rectangle inscribed in the projected ground square of half side `half` round
/// `at`: every pixel in it shows the square.
fn patch(camera: (&Camera, &GlobalTransform), at: Vec3, half: f32) -> [u32; 4] {
    let corners = [(-half, -half), (half, -half), (-half, half), (half, half)]
        .map(|(dx, dz)| to_window(camera, at + Vec3::new(dx, 0.0, dz)));
    let mut xs = corners.map(|corner| corner.x);
    xs.sort_by(f32::total_cmp);
    let mut ys = corners.map(|corner| corner.y);
    ys.sort_by(f32::total_cmp);
    [
        xs[1].ceil() as u32,
        ys[1].ceil() as u32,
        xs[2].floor() as u32,
        ys[2].floor() as u32,
    ]
}

/// The ground height at `at`, world units.
fn ground_at(world: &sim_core::SimWorld, at: Vec2) -> f32 {
    world.map.terrain_altitude_scalar(sim_at(at)).to_f32()
}

/// While staged, marks every cell within [`PATCH_REACH`] + 1 of the chosen cell unexplored in
/// the view the HUD holds, before the fog copies it.
///
/// The simulation starts every cell of a melee map fogged (`SimWorld::new` calls
/// `set_all_fogged`: a melee player knows the terrain), so no cell of the shipped skirmish is
/// ever unexplored; this stages the state the presentation must still draw. It writes only the
/// HUD's copy of the view, never the simulation.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_unexplored(staging: Res<'_, Staging>, mut model: ResMut<'_, HudModel>) {
    let (true, Some((cx, cy))) = (staging.unexplored, staging.cell) else {
        return;
    };
    let width = i64::from(model.view.map_width);
    let reach = i64::from(PATCH_REACH) + 1;
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let (x, y) = (i64::from(cx) + dx, i64::from(cy) + dy);
            let index = usize::try_from(y * width + x).expect("the patch is on the map");
            if model.view.visibility[index] != VisibilityState::Unexplored {
                model.view.visibility[index] = VisibilityState::Unexplored;
            }
        }
    }
}

/// Advances the child by one frame.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_shots(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, Staging>,
    session: Res<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    model: Res<'_, HudModel>,
    field: Option<Res<'_, FogField>>,
    evidence: Res<'_, FogUploadEvidence>,
    mut cameras: Query<'_, '_, (&Camera, &GlobalTransform, &mut RtsCamera)>,
    mut exit: EventWriter<'_, AppExit>,
    readiness: Res<'_, shot_ready::ShotReadiness>,
) {
    if !session.is_ready() {
        return;
    }
    // A change of sight fades the ground over `fade_seconds`, and a pipeline still compiling or
    // a sprite still loading leaves draws out of the frame (B-262): frames are counted once both
    // settled.
    let waiting =
        field.as_deref().is_some_and(FogField::is_fading) || !shot_ready::ready(&readiness);
    let Ok((camera, camera_transform, mut rts)) = cameras.get_single_mut() else {
        return;
    };
    let tick = published_tick(&session);
    staging.phase = match staging.phase {
        Phase::Boot if tick < 2 => Phase::Boot,
        Phase::Boot => {
            let world = session.world().expect("a ready session has a world");
            let cell = choose_cell(world, &model, &lab);
            staging.cell = Some(cell);
            staging.report.cell = [cell.0, cell.1];
            rts.target = centre(cell);
            rts.distance = CAMERA_DISTANCE;
            lab.battle_paused = true;
            Phase::Waiting {
                shot: 0,
                since: tick,
            }
        }
        Phase::Waiting { shot, since } => {
            let cell = staging.cell.expect("staged");
            if (shot == 0 || tick > since + 1) && patch_holds(&model, cell, shot_state(shot)) {
                lab.battle_paused = true;
                Phase::Framing {
                    shot,
                    still: 0,
                    height: rts.look_at_y,
                }
            } else {
                Phase::Waiting { shot, since }
            }
        }
        Phase::Framing {
            shot,
            still,
            height,
        } if still < STILL_CAMERA_FRAMES => Phase::Framing {
            shot,
            still: if (rts.look_at_y - height).abs() < 1e-4 {
                still + 1
            } else {
                0
            },
            height: rts.look_at_y,
        },
        Phase::Framing { shot, .. } => {
            let cell = staging.cell.expect("staged");
            let held = patch_holds(&model, cell, shot_state(shot));
            staging.report.states_held.push(held);
            let world = session.world().expect("a ready session has a world");
            if shot == 0 {
                let at = centre(cell);
                let point = Vec3::new(at.x, ground_at(world, at), at.y);
                staging.report.patch = patch((camera, camera_transform), point, PATCH_HALF);
            }
            if shot == 2 {
                record_border(
                    &mut staging.report,
                    &model,
                    world,
                    (camera, camera_transform),
                    cell,
                );
            }
            Phase::Settling { shot, frames: 0 }
        }
        Phase::Settling { shot, frames } if frames < SETTLE_FRAMES || waiting => Phase::Settling {
            shot,
            frames: if waiting { 0 } else { frames + 1 },
        },
        Phase::Settling { shot, .. } => {
            capture(&mut commands, &staging.directory, shot);
            Phase::Capturing { shot }
        }
        Phase::Capturing { shot } => Phase::Capturing { shot },
        Phase::Running { since, until } if tick < until => Phase::Running { since, until },
        Phase::Running { since, .. } => {
            lab.battle_paused = true;
            staging.report.uploads.1 = evidence.uploads();
            staging.report.textures = evidence.textures();
            staging.report.ticked = tick - since;
            let text = ron::to_string(&staging.report).expect("plain data");
            std::fs::write(staging.directory.join(REPORT_FILE), text)
                .expect("the parent's directory is writable");
            exit.send(AppExit::Success);
            Phase::Done
        }
        Phase::Done => Phase::Done,
    };
}

/// Spawns a local scout of the local workers' type at the centre of cell `(x, y)`.
fn spawn_scout(world: &mut sim_core::SimWorld, x: u32, y: u32) -> EntityId {
    let kind = world
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .expect("a local unit")
        .unit_type_id;
    world
        .spawn_unit(kind, LOCAL_PLAYER, sim_at(centre((x, y))))
        .expect("open ground")
}

/// Requests shot `shot`; the observer writes it and stages the next.
fn capture(commands: &mut Commands<'_, '_>, directory: &Path, shot: usize) {
    let path = directory.join(format!("{}.png", SHOTS[shot]));
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>,
              mut staging: ResMut<'_, Staging>,
              mut session: ResMut<'_, BattleSession>,
              mut lab: ResMut<'_, LabState>,
              mut terrain: ResMut<'_, TerrainParamsState>,
              evidence: Res<'_, FogUploadEvidence>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            let (x, y) = staging.cell.expect("staged");
            let since = published_tick(&session);
            staging.phase = match shot {
                0 => {
                    // The same ground, never explored: staged on the view the HUD holds. The
                    // clock runs one tick so the fog copies a fresh view.
                    staging.unexplored = true;
                    lab.battle_paused = false;
                    Phase::Waiting { shot: 1, since }
                }
                1 => {
                    staging.unexplored = false;
                    let world = session.world_mut().expect("a ready session has a world");
                    staging.scout = Some(spawn_scout(world, x + SCOUT_OFFSET as u32, y));
                    lab.battle_paused = false;
                    Phase::Waiting { shot: 2, since }
                }
                2 => {
                    // The same frame as the sandbox draws it: no fog-of-war flag.
                    assert_ne!(
                        terrain.overlay_flags & OVERLAY_FLAG_FOG_OF_WAR,
                        0,
                        "premise"
                    );
                    terrain.overlay_flags &= !OVERLAY_FLAG_FOG_OF_WAR;
                    // The same frame, clock stopped: the patch holds what it held for `visible`.
                    let held = staging.report.states_held.last().copied().unwrap_or(false);
                    staging.report.states_held.push(held);
                    Phase::Settling { shot: 3, frames: 0 }
                }
                _ => {
                    terrain.overlay_flags |= OVERLAY_FLAG_FOG_OF_WAR;
                    // The scout dies, so its sight leaves the patch while the clock runs: the
                    // field's shown levels fade and are written (WP3: nothing is written while
                    // the view stays the same).
                    if let Some(scout) = staging.scout {
                        let world = session.world_mut().expect("a ready session has a world");
                        if let Some(unit) = world.entities.get_mut(&scout) {
                            unit.hp = SimScalar::ZERO;
                        }
                    }
                    staging.report.uploads.0 = evidence.uploads();
                    lab.battle_paused = false;
                    Phase::Running {
                        since,
                        until: since + STEADY_TICKS,
                    }
                }
            };
        },
    );
}

/// The child of [`fog_of_war_shades_the_world_view_on_the_real_shader`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn fog_of_war_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        SKIRMISH_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(Staging {
        directory: Path::new(&directory).to_path_buf(),
        ..Staging::default()
    })
    .add_systems(
        Update,
        (
            stage_unexplored
                .after(client::battle_hud::model::refresh_hud_model)
                .before(client::battle_hud::fog::refresh_battle_fog)
                .in_set(BattleSet::PreparePresentation),
            stage_shots.in_set(BattleSet::Present),
        ),
    );
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}

// ---------------------------------------------------------------------------------------------
// F-7 (plan 2026-12-02-fog-of-war-presentation WP2, D-4): a map billboard takes its cell's level.
// ---------------------------------------------------------------------------------------------

/// Name of the libtest entry of the billboard child.
const BILLBOARD_CHILD_TEST: &str = "billboard_fog_child";
/// Environment variable naming the directory the billboard child writes to.
const BILLBOARD_OUT_VAR: &str = "SPACE_SCUFFLE_FOG_OF_WAR_BILLBOARD_OUT";
/// File the billboard child writes its [`BillboardReport`] to.
const BILLBOARD_REPORT_FILE: &str = "billboard.ron";
/// The billboard child's shots, in order: the node's cell fogged as the battle starts, marked
/// never seen in the view the HUD holds, and seen by a local scout.
const BILLBOARD_SHOTS: [&str; 3] = ["node_fogged", "node_unexplored", "node_visible"];
/// Cells each way from the node's cell staged and checked in one state: a mineral line's
/// neighbours stand within this reach, so every billboard the patch shows shares the state.
const NODE_REACH: i32 = 4;
/// Cells each way from the node's cell the scout must show: the measured square shows no
/// billboard farther from the node's own.
const NODE_SEEN_REACH: i32 = 1;
/// Share of the billboard's side the measured window square spans each way from its centre.
const NODE_PATCH_HALF: f32 = 0.2;
/// The scout stands this far from the node, world units: inside its sight, outside the patch.
const NODE_SCOUT_DISTANCE: f32 = 3.0;
/// F-7: largest difference between the unexplored node's share of the visible node's mean
/// linear luminance and the unexplored level.
const NODE_LEVEL_TOLERANCE: f64 = 0.05;

/// What the billboard child saw.
#[derive(Debug, Default, Serialize, Deserialize)]
struct BillboardReport {
    /// The node's window square: `[left, top, right, bottom]`, right and bottom exclusive.
    patch: [u32; 4],
    /// The node's index in the map's resources and its cell.
    node: (usize, [u32; 2]),
    /// For each shot, whether the node's cells held its state (see [`node_cells_hold`]).
    states_held: Vec<bool>,
    /// The shipped look's fogged and unexplored levels, as shares of the visible level.
    levels: (f64, f64),
}

/// F-7: a resource node in an unexplored cell is darker than the same node in a visible cell by
/// the unexplored level, and a fogged node lies between the two.
#[test]
fn a_map_billboard_takes_its_cells_fog_level_on_the_real_shader() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", BILLBOARD_CHILD_TEST]);
    command.env(BILLBOARD_OUT_VAR, directory.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("billboard fog");
    let report: BillboardReport = ron::from_str(&std::fs::read_to_string(
        directory.path().join(BILLBOARD_REPORT_FILE),
    )?)?;
    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        std::fs::create_dir_all(&keep)?;
        for name in BILLBOARD_SHOTS {
            let file = format!("{name}.png");
            std::fs::copy(directory.path().join(&file), Path::new(&keep).join(&file))?;
        }
    }
    assert_eq!(
        report.states_held,
        vec![true; BILLBOARD_SHOTS.len()],
        "{report:?}"
    );
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(format!("{name}.png")))?.to_rgb8())
    };
    let [fogged, unexplored, visible] = [
        shot(BILLBOARD_SHOTS[0])?,
        shot(BILLBOARD_SHOTS[1])?,
        shot(BILLBOARD_SHOTS[2])?,
    ];
    let pixels = patch_pixels(report.patch, &visible);
    assert!(pixels > 50, "the node is on screen: {report:?}");
    let [lum_fogged, lum_unexplored, lum_visible] = [
        mean_luminance(&fogged, report.patch),
        mean_luminance(&unexplored, report.patch),
        mean_luminance(&visible, report.patch),
    ];
    let (fogged_level, unexplored_level) = report.levels;
    let share = lum_unexplored / lum_visible;
    eprintln!(
        "driver {}: node {:?}, patch {:?} of {pixels} pixels; mean linear luminance unexplored \
         {lum_unexplored:.4}, fogged {lum_fogged:.4}, visible {lum_visible:.4}; unexplored keeps \
         {share:.3} of visible (level {unexplored_level:.3}), fogged {:.3} (level \
         {fogged_level:.3})",
        gpu_run::selected_driver().driver.name(),
        report.node,
        report.patch,
        lum_fogged / lum_visible,
    );
    assert!(
        (share - unexplored_level).abs() <= NODE_LEVEL_TOLERANCE,
        "the unexplored node keeps {share:.3} of the visible node's luminance, not the \
         unexplored level {unexplored_level:.3} within {NODE_LEVEL_TOLERANCE}"
    );
    assert!(
        lum_unexplored < lum_fogged && lum_fogged < lum_visible,
        "a fogged node lies between: {lum_unexplored:.4} < {lum_fogged:.4} < {lum_visible:.4}"
    );
    Ok(())
}

/// What the billboard child is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum BillboardPhase {
    /// The battle has not committed or published its second tick.
    #[default]
    Boot,
    /// The clock runs until a tick after `since` is published and the node's cells hold the
    /// state of shot `shot`.
    Waiting { shot: usize, since: u32 },
    /// The clock is stopped; the camera's look height has held for `still` frames.
    Framing {
        shot: usize,
        still: u32,
        height: f32,
    },
    /// Shot `shot` is staged; `frames` rendered since.
    Settling { shot: usize, frames: u32 },
    /// Shot `shot` was requested and is being written.
    Capturing { shot: usize },
    /// Everything is written.
    Done,
}

/// The billboard child's staging.
#[derive(Resource, Default)]
struct BillboardStaging {
    directory: PathBuf,
    phase: BillboardPhase,
    /// The node's index and cell.
    node: Option<(usize, (u32, u32))>,
    /// Whether the view the HUD holds marks the node's cells unexplored.
    unexplored: bool,
    report: BillboardReport,
}

/// Whether every cell within the reach of `state` round `cell` holds `state`: [`NODE_REACH`]
/// for the states the staging writes on the view, [`NODE_SEEN_REACH`] for what the scout sees.
fn node_cells_hold(model: &HudModel, cell: (u32, u32), state: VisibilityState) -> bool {
    let reach = if state == VisibilityState::Visible {
        NODE_SEEN_REACH
    } else {
        NODE_REACH
    };
    (-reach..=reach).all(|dy| {
        (-reach..=reach).all(|dx| {
            state_of(
                model,
                i64::from(cell.0) + i64::from(dx),
                i64::from(cell.1) + i64::from(dy),
            ) == Some(state)
        })
    })
}

/// The mineral node farthest from both start positions whose cells within [`NODE_REACH`] are
/// fogged: away from both bases, so no worker of either side stands at it.
fn choose_node(
    world: &sim_core::SimWorld,
    model: &HudModel,
    lab: &LabState,
) -> (usize, (u32, u32)) {
    let starts: Vec<Vec2> = lab
        .battle_start_positions
        .values()
        .map(|start| Vec2::new(start.x.to_f32(), start.y.to_f32()))
        .collect();
    world
        .map
        .resources()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sim_map::ResourceKind::Mineral)
        .filter_map(|(index, node)| {
            let cell = world.map.world_to_cell(node.pos).ok()?;
            node_cells_hold(model, cell, VisibilityState::Fogged).then(|| {
                let at = Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32());
                let away = starts
                    .iter()
                    .map(|start| start.distance(at))
                    .fold(f32::INFINITY, f32::min);
                (index, cell, away)
            })
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(index, cell, _)| (index, cell))
        .expect("a fogged mineral node away from both bases")
}

/// While staged, marks every cell within [`NODE_REACH`] of the node's cell unexplored in the
/// view the HUD holds, before the fog copies it (see [`stage_unexplored`]).
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_node_unexplored(staging: Res<'_, BillboardStaging>, mut model: ResMut<'_, HudModel>) {
    let (true, Some((_, (cx, cy)))) = (staging.unexplored, staging.node) else {
        return;
    };
    let width = i64::from(model.view.map_width);
    let reach = i64::from(NODE_REACH);
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let (x, y) = (i64::from(cx) + dx, i64::from(cy) + dy);
            let index = usize::try_from(y * width + x).expect("the node's cells are on the map");
            if model.view.visibility[index] != VisibilityState::Unexplored {
                model.view.visibility[index] = VisibilityState::Unexplored;
            }
        }
    }
}

/// The window square round the billboard's centre `centre` of side `size`.
fn billboard_patch(camera: (&Camera, &GlobalTransform), centre: Vec3, size: f32) -> [u32; 4] {
    let middle = to_window(camera, centre);
    let reach =
        to_window(camera, centre + *camera.1.right() * size * NODE_PATCH_HALF).distance(middle);
    let low = (middle - Vec2::splat(reach)).max(Vec2::ZERO);
    let high = middle + Vec2::splat(reach);
    [
        low.x as u32,
        low.y as u32,
        high.x.ceil() as u32,
        high.y.ceil() as u32,
    ]
}

/// Advances the billboard child by one frame.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_billboard_shots(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, BillboardStaging>,
    session: Res<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    model: Res<'_, HudModel>,
    field: Option<Res<'_, FogField>>,
    presentation: Option<Res<'_, client::runtime_battle::MapPresentation>>,
    look: Res<'_, client::fog_of_war::look::FogOfWarLook>,
    mut cameras: Query<'_, '_, (&Camera, &GlobalTransform, &mut RtsCamera)>,
    readiness: Res<'_, shot_ready::ShotReadiness>,
) {
    if !session.is_ready() {
        return;
    }
    // A change of sight fades the ground over `fade_seconds`, and a pipeline still compiling or
    // a sprite still loading leaves draws out of the frame (B-262): frames are counted once both
    // settled.
    let waiting =
        field.as_deref().is_some_and(FogField::is_fading) || !shot_ready::ready(&readiness);
    let (Ok((camera, camera_transform, mut rts)), Some(presentation)) =
        (cameras.get_single_mut(), presentation)
    else {
        return;
    };
    let tick = published_tick(&session);
    staging.phase = match staging.phase {
        BillboardPhase::Boot if tick < 2 => BillboardPhase::Boot,
        BillboardPhase::Boot => {
            let world = session.world().expect("a ready session has a world");
            let (index, cell) = choose_node(world, &model, &lab);
            staging.node = Some((index, cell));
            staging.report.node = (index, [cell.0, cell.1]);
            let levels = look.levels();
            staging.report.levels = (
                f64::from(levels.fogged) / f64::from(levels.visible),
                f64::from(levels.unexplored) / f64::from(levels.visible),
            );
            let position = presentation.objects[index].position;
            rts.target = Vec2::new(position.x, position.z);
            rts.distance = CAMERA_DISTANCE;
            lab.battle_paused = true;
            BillboardPhase::Waiting {
                shot: 0,
                since: tick,
            }
        }
        BillboardPhase::Waiting { shot, since } => {
            let (_, cell) = staging.node.expect("staged");
            if (shot == 0 || tick > since + 1)
                && node_cells_hold(&model, cell, shot_state_of_node(shot))
            {
                lab.battle_paused = true;
                BillboardPhase::Framing {
                    shot,
                    still: 0,
                    height: rts.look_at_y,
                }
            } else {
                BillboardPhase::Waiting { shot, since }
            }
        }
        BillboardPhase::Framing {
            shot,
            still,
            height,
        } if still < STILL_CAMERA_FRAMES => BillboardPhase::Framing {
            shot,
            still: if (rts.look_at_y - height).abs() < 1e-4 {
                still + 1
            } else {
                0
            },
            height: rts.look_at_y,
        },
        BillboardPhase::Framing { shot, .. } => {
            let (index, cell) = staging.node.expect("staged");
            let held = node_cells_hold(&model, cell, shot_state_of_node(shot));
            staging.report.states_held.push(held);
            if shot == 0 {
                let record = &presentation.objects[index];
                staging.report.patch =
                    billboard_patch((camera, camera_transform), record.position, record.size);
            }
            BillboardPhase::Settling { shot, frames: 0 }
        }
        BillboardPhase::Settling { shot, frames } if frames < SETTLE_FRAMES || waiting => {
            BillboardPhase::Settling {
                shot,
                frames: if waiting { 0 } else { frames + 1 },
            }
        }
        BillboardPhase::Settling { shot, .. } => {
            capture_billboard(&mut commands, &staging.directory, shot);
            BillboardPhase::Capturing { shot }
        }
        BillboardPhase::Capturing { shot } => BillboardPhase::Capturing { shot },
        BillboardPhase::Done => BillboardPhase::Done,
    };
}

/// The state the node's cells hold in billboard shot `shot`.
const fn shot_state_of_node(shot: usize) -> VisibilityState {
    match shot {
        0 => VisibilityState::Fogged,
        1 => VisibilityState::Unexplored,
        _ => VisibilityState::Visible,
    }
}

/// Spawns a local scout [`NODE_SCOUT_DISTANCE`] from the node at `at`, on the open ground whose
/// window position lies farthest from the node's, so it never covers the measured square.
fn spawn_node_scout(
    world: &mut sim_core::SimWorld,
    camera: (&Camera, &GlobalTransform),
    at: Vec3,
) -> EntityId {
    let kind = world
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .expect("a local unit")
        .unit_type_id;
    let middle = to_window(camera, at);
    let spot = (0..16)
        .map(|step| {
            Vec2::new(at.x, at.z)
                + Vec2::from_angle(step as f32 * std::f32::consts::TAU / 16.0) * NODE_SCOUT_DISTANCE
        })
        .filter(|point| {
            world
                .map
                .world_to_cell(sim_at(*point))
                .is_ok_and(|(x, y)| open_cell(&world.map, i64::from(x), i64::from(y), None))
        })
        .max_by(|a, b| {
            let away = |point: &Vec2| {
                to_window(camera, Vec3::new(point.x, at.y, point.y)).distance(middle)
            };
            away(a).total_cmp(&away(b))
        })
        .expect("open ground beside the node");
    world
        .spawn_unit(kind, LOCAL_PLAYER, sim_at(spot))
        .expect("open ground")
}

/// Requests billboard shot `shot`; the observer writes it and stages the next.
fn capture_billboard(commands: &mut Commands<'_, '_>, directory: &Path, shot: usize) {
    let path = directory.join(format!("{}.png", BILLBOARD_SHOTS[shot]));
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>,
              mut staging: ResMut<'_, BillboardStaging>,
              mut session: ResMut<'_, BattleSession>,
              mut lab: ResMut<'_, LabState>,
              presentation: Res<'_, client::runtime_battle::MapPresentation>,
              cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<RtsCamera>>,
              mut exit: EventWriter<'_, AppExit>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            let since = published_tick(&session);
            staging.phase = match shot {
                0 => {
                    staging.unexplored = true;
                    lab.battle_paused = false;
                    BillboardPhase::Waiting { shot: 1, since }
                }
                1 => {
                    staging.unexplored = false;
                    let (index, _) = staging.node.expect("staged");
                    let at = presentation.objects[index].position;
                    let camera = cameras.get_single().expect("one battle camera");
                    let world = session.world_mut().expect("a ready session has a world");
                    spawn_node_scout(world, camera, at);
                    lab.battle_paused = false;
                    BillboardPhase::Waiting { shot: 2, since }
                }
                _ => {
                    let text = ron::to_string(&staging.report).expect("plain data");
                    std::fs::write(staging.directory.join(BILLBOARD_REPORT_FILE), text)
                        .expect("the parent's directory is writable");
                    exit.send(AppExit::Success);
                    BillboardPhase::Done
                }
            };
        },
    );
}

/// The child of [`a_map_billboard_takes_its_cells_fog_level_on_the_real_shader`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn billboard_fog_child() {
    let directory = std::env::var_os(BILLBOARD_OUT_VAR).expect("the parent names a directory");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        SKIRMISH_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(BillboardStaging {
        directory: Path::new(&directory).to_path_buf(),
        ..BillboardStaging::default()
    })
    .add_systems(
        Update,
        (
            stage_node_unexplored
                .after(client::battle_hud::model::refresh_hud_model)
                .before(client::battle_hud::fog::refresh_battle_fog)
                .in_set(BattleSet::PreparePresentation),
            stage_billboard_shots.in_set(BattleSet::Present),
        ),
    );
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}

// ---------------------------------------------------------------------------------------------
// T-9: doodads take the fog (plan `2026-12-16-map-look` §6)
// ---------------------------------------------------------------------------------------------

/// The map the doodad case draws (the preview's default).
const DOODAD_MAP: &str = "maps/showcase_canyon.scmap.ron";
/// Half the side of the square, round the close-up's centre, in which the sprite is found.
const DOODAD_REGION_HALF_PX: u32 = 160;
/// A pixel belongs to the sprite where its luminance change exceeds this share of the
/// region's 99th percentile change.
const DOODAD_MASK_SHARE: f64 = 0.2;
/// T-9: an unexplored sprite's mean linear luminance within this of its ground's.
const DOODAD_UNEXPLORED_TOLERANCE: f64 = 2.0 / 255.0;
/// T-9: a fogged sprite's luminance ratio within this of the fogged ground's.
const DOODAD_FOG_RATIO_TOLERANCE: f64 = 0.02;
/// T-9: the largest change of a visible sprite pixel's channel, in sRGB levels, made by the
/// fog flag.
const DOODAD_VISIBLE_LEVELS: u8 = 1;

/// The tallest still (`sway` 0) `Small` sprite look of `theme`: no wind moves it between runs.
fn still_sprite(theme: &asset_baker::doodads::DoodadTheme) -> &asset_baker::doodads::DoodadLook {
    theme
        .sprite_layers()
        .into_iter()
        .filter(|layer| {
            layer.class == asset_baker::doodads::SpriteClass::Small && layer.sway == 0.0
        })
        .max_by(|a, b| a.height_units.total_cmp(&b.height_units))
        .map(|layer| layer.look)
        .expect("the theme ships a still small sprite")
}

/// A one-sprite sidecar of `look` anchored at the centre of cell `(x, y)`.
fn sprite_file(
    theme_slug: &str,
    look: &str,
    (x, y): (u32, u32),
) -> asset_baker::doodads::decor::DecorFile {
    asset_baker::doodads::decor::DecorFile {
        format_version: asset_baker::doodads::decor::DECOR_FORMAT_VERSION,
        theme: theme_slug.to_string(),
        scatter: None,
        placements: vec![asset_baker::doodads::decor::Placement {
            look: look.to_string(),
            x_64ths: (x * 64 + 32) as i32,
            z_64ths: (y * 64 + 32) as i32,
            yaw_deg: 0,
            scale_pct: 100,
            locked: false,
        }],
    }
}

/// A cell whose 5×5 block is open ground at one level, on which a sprite of `look` passes
/// validation.
fn sprite_cell(
    doc: &sim_map::map_format::MapDocument,
    map: &sim_map::GameMap,
    theme_slug: &str,
    theme: &asset_baker::doodads::DoodadTheme,
    look: &str,
) -> (u32, u32) {
    let site = asset_baker::doodads::site::DecorSite::from_document(doc);
    (2..map.height() - 2)
        .flat_map(|y| (2..map.width() - 2).map(move |x| (x, y)))
        .find(|&(x, y)| {
            let centre = map.cell(x, y).expect("in bounds");
            let flat = (0..5).all(|dy| {
                (0..5).all(|dx| {
                    map.cell(x + dx - 2, y + dy - 2).is_ok_and(|c| {
                        c.ramp.is_none()
                            && c.cliff_level == centre.cliff_level
                            && c.flags.contains(CellFlags::GROUND_PATHABLE)
                    })
                })
            });
            flat && asset_baker::doodads::decor::resolve_sprites(
                &sprite_file(theme_slug, look, (x, y)),
                theme_slug,
                theme,
                &site,
            )
            .is_ok_and(|layout| layout.sprites.len() == 1)
        })
        .expect("the shipped map has open ground the sprite may stand on")
}

/// One close-up preview run of `point` with `extra`; returns its capture.
fn doodad_capture(out: &Path, point: (f32, f32), extra: &[&str]) -> image::RgbImage {
    std::fs::create_dir_all(out).expect("creates");
    let mut cmd = gpu_run::virtual_gpu_command_on_screen(
        Path::new(env!("CARGO_BIN_EXE_terrain_preview")),
        Some("1600x900x24"),
    );
    cmd.window(1600, 900);
    cmd.arg("--out").arg(out);
    cmd.arg("--map").arg(DOODAD_MAP);
    cmd.arg("--pose").arg("closeup");
    cmd.arg("--closeup-at")
        .arg(format!("{},{}", point.0, point.1));
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.allow_for_hex_tiling_driver_defect();
    cmd.assert_passes_validation("terrain_preview");
    let path = out.join("closeup_0.png");
    image::open(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .to_rgb8()
}

/// The sprite's pixels: where the luminance change from `without` to `with` exceeds
/// [`DOODAD_MASK_SHARE`] of the region's 99th percentile change.
fn sprite_mask(with: &image::RgbImage, without: &image::RgbImage) -> Vec<(u32, u32)> {
    let (cx, cy) = (with.width() / 2, with.height() / 2);
    let half = DOODAD_REGION_HALF_PX;
    let pixels: Vec<(u32, u32)> = (cy - half..cy + half)
        .flat_map(|y| (cx - half..cx + half).map(move |x| (x, y)))
        .collect();
    let change = |&(x, y): &(u32, u32)| {
        (luminance(with.get_pixel(x, y).0) - luminance(without.get_pixel(x, y).0)).abs()
    };
    let mut changes: Vec<f64> = pixels.iter().map(change).collect();
    changes.sort_by(f64::total_cmp);
    let p99 = changes[changes.len() * 99 / 100];
    assert!(p99 > 0.01, "the sprite changes nothing (p99 {p99})");
    pixels
        .into_iter()
        .filter(|p| change(p) > DOODAD_MASK_SHARE * p99)
        .collect()
}

/// Mean linear luminance of `image` over `mask`.
fn masked_luminance(image: &image::RgbImage, mask: &[(u32, u32)]) -> f64 {
    mask.iter()
        .map(|&(x, y)| luminance(image.get_pixel(x, y).0))
        .sum::<f64>()
        / mask.len() as f64
}

/// T-9 (plan `2026-12-16-map-look` §6): a still sprite on open ground, drawn by the real
/// `terrain_preview` close up, with every cell at the fog look's unexplored, fogged or visible
/// level: unexplored, the sprite is as dark as its ground (mean linear luminance over the
/// sprite's pixels within [`DOODAD_UNEXPLORED_TOLERANCE`] of the same pixels without it);
/// fogged, the sprite keeps the fogged ground's luminance ratio within
/// [`DOODAD_FOG_RATIO_TOLERANCE`]; visible with the fog flag on, no channel of a sprite pixel
/// moves more than [`DOODAD_VISIBLE_LEVELS`] from the frame without the flag.
#[test]
fn a_doodad_takes_its_cells_fog_level_on_the_real_shader() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let assets = client::resolve_assets_dir();
    let doc = sim_map::map_format::MapFile::load(&assets.join(DOODAD_MAP))
        .and_then(|f| f.decode())
        .expect("the shipped map decodes");
    let map = doc.to_game_map().expect("the shipped map converts");
    let catalog = asset_baker::doodads::DoodadCatalog::load_from_assets(&assets)
        .expect("the doodad catalog loads");
    let theme_slug = doc.metadata.theme.clone();
    let theme = catalog
        .theme(&theme_slug)
        .expect("the map's theme has doodads");
    let look = still_sprite(theme);
    let cell = sprite_cell(&doc, &map, &theme_slug, theme, &look.slug);
    let dir = tempfile::tempdir().expect("temp dir");
    let decor = dir.path().join("sprite.decor.ron");
    std::fs::write(
        &decor,
        sprite_file(&theme_slug, &look.slug, cell)
            .to_ron()
            .expect("serialises"),
    )
    .expect("writes");
    let decor = decor.to_string_lossy().into_owned();
    let params = client::fog_of_war::look::FogOfWarLook::load(&assets)
        .expect("the fog look loads")
        .params();
    let level = |share: f32| ((share * 255.0).round() as u8).to_string();
    let (fogged, unexplored) = (level(params.fogged.x), level(params.unexplored.x));
    let visible = u8::MAX.to_string();
    let point = (cell.0 as f32 + 0.5, cell.1 as f32 + 0.5);
    let run = |name: &str, extra: &[&str]| doodad_capture(&dir.path().join(name), point, extra);
    let on = run("on", &["--decor", &decor]);
    let off = run("off", &["--no-decor"]);
    let fog_on = run("fog_on", &["--decor", &decor, "--fog-level", &fogged]);
    let fog_off = run("fog_off", &["--no-decor", "--fog-level", &fogged]);
    let dark_on = run("dark_on", &["--decor", &decor, "--fog-level", &unexplored]);
    let dark_off = run("dark_off", &["--no-decor", "--fog-level", &unexplored]);
    let lit_on = run("lit_on", &["--decor", &decor, "--fog-level", &visible]);
    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        for name in [
            "on", "off", "fog_on", "fog_off", "dark_on", "dark_off", "lit_on",
        ] {
            let keep = PathBuf::from(&keep).join(format!("doodad_{name}.png"));
            std::fs::copy(dir.path().join(name).join("closeup_0.png"), keep).expect("keeps");
        }
    }

    let mask = sprite_mask(&on, &off);
    let mean = |image: &image::RgbImage| masked_luminance(image, &mask);
    eprintln!(
        "doodad '{}' at cell {cell:?}: {} px; visible {:.4} (ground {:.4}), fogged {:.4} (ground \
         {:.4}), unexplored {:.4} (ground {:.4})",
        look.slug,
        mask.len(),
        mean(&on),
        mean(&off),
        mean(&fog_on),
        mean(&fog_off),
        mean(&dark_on),
        mean(&dark_off),
    );
    assert!(
        (mean(&dark_on) - mean(&dark_off)).abs() <= DOODAD_UNEXPLORED_TOLERANCE,
        "the unexplored sprite ({}) is not as dark as its ground ({})",
        mean(&dark_on),
        mean(&dark_off)
    );
    let sprite_ratio = mean(&fog_on) / mean(&on);
    let ground_ratio = mean(&fog_off) / mean(&off);
    assert!(
        ground_ratio < 0.9,
        "the fog does not darken the ground ({ground_ratio})"
    );
    assert!(
        (sprite_ratio - ground_ratio).abs() <= DOODAD_FOG_RATIO_TOLERANCE,
        "the sprite is fogged by {sprite_ratio}, the ground by {ground_ratio}"
    );
    let largest = mask
        .iter()
        .flat_map(|&(x, y)| {
            let (a, b) = (on.get_pixel(x, y).0, lit_on.get_pixel(x, y).0);
            (0..3).map(move |c| a[c].abs_diff(b[c]))
        })
        .max()
        .unwrap_or(0);
    assert!(
        largest <= DOODAD_VISIBLE_LEVELS,
        "the fog flag changes a visible sprite pixel by {largest} levels"
    );
}
