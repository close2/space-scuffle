//! Creep on a real GPU: the creep material on the terrain, its rim, remembered creep in the fog
//! of war and the minimap's creep tint (plan `2026-12-02-creep` CR-13, WP8; §9's capture). The
//! third run plays the shipped Swarm start, `swarm_skirmish`, from the shipped assets root (plan
//! `2026-12-15-swarm-playable` WP6, B-63a): its shots show interim placeholder media.
//!
//! # Responsibility
//! Proves the creep presentation all the way to pixels, on the real `terrain.wgsl`, `creep.wgsl`
//! and `minimap.wgsl` loaded from the runtime path, the shipped textures and the production
//! client in a real window. The child plays a skirmish (the shipped `skirmish.ron` on
//! `showcase_canyon`, and the same loadouts on `default_arena`) from a temporary assets root
//! that links every shipped directory and gives one town hall with media a creep source (see
//! [`creep_root`]: no row of the creep faction has media yet), and frames open ground near the
//! middle of the map:
//! - `bare`: a local scout sees the ground; no creep exists yet. The minimap is read back.
//! - `creep`: a local town hall whose row names a creep source (found by its capability and
//!   media, never by name) is set down beside the scout: its start creep spreads at once in the simulation,
//!   the viewer sees it, and the coverage blends it in. The shot waits until the blend settled.
//!   The minimap is read back.
//! - `nocreep`: the same frame with `OVERLAY_FLAG_CREEP` cleared.
//! - `fogged`: the town hall and the scout die, so the viewer loses sight; the creep recedes in
//!   the simulation for [`FOG_TICKS`] ticks while the viewer remembers it as last seen. The
//!   minimap is read back.
//! - `fogged_nocreep`: the same frame with the flag cleared.
//! - `receded`: a new scout stands on a cell whose creep receded in the fog, so the viewer sees
//!   it gone.
//!
//! The parent asserts, at a creep cell `P` (inside the creep, off the structure) and a bare
//! cell `Q` (visible, no creep within two cells):
//! - the creep cell differs from the same frame without creep by at least
//!   [`MIN_CREEP_DIFFERENCE`] levels on average and is shifted toward purple (red and blue
//!   gain on green), while the bare cell changes by at most one level: the material is drawn
//!   where the coverage says creep and nowhere else;
//! - remembered creep is still drawn in the fog (it differs from the fogged frame without creep)
//!   and is dimmed (at most [`FOGGED_SHARE`] of the visible creep's luminance), while the view
//!   holds known creep cells the simulation has receded since (frozen at last sight);
//! - once seen again, cells that receded in the fog show no creep;
//! - the minimap's pixel at `P` is the bare pixel mixed toward the creep look's minimap tint by
//!   its share (`creep_look.ron`, plan `2026-12-16-per-faction-creep` D-1), within [`MINIMAP_TOLERANCE`] in linear light, and darker in the fog;
//! - the coverage was written in place into the one texture Bevy created, a band of rows at a
//!   time.
//!
//! # How it fits
//! The child re-executes this test binary through `support/gpu_run.rs` (charter §7), as the fog
//! of war's GPU tests do: radv locally under the GPU lock, lavapipe on CI. Setting
//! `SPACE_SCUFFLE_CREEP_KEEP` to a directory makes the parent copy the shots there, for review;
//! it changes nothing the test asserts.
//!
//! # Invariants verified
//! - Every shot is taken with the clock stopped, after the camera's look height held still, the
//!   fog of war's fade and the creep's blend settled, and the view holding the shot's state.
//! - No shot is taken before the scene could be drawn whole for some frames: no render
//!   pipeline compiling and no map sprite loading (`support/shot_ready.rs`, B-262); such a frame
//!   leaves their draws out.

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
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use client::battle_hud::model::HudModel;
use client::battle_pipeline::creep_coverage::{CreepCoverage, FULL_COVERAGE};
use client::battle_pipeline::fog_field::FogField;
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::bubble_shader::FlipbookRegistry;
use client::creep::look::CreepLooks;
use client::creep::upload::CreepUploadEvidence;
use client::media::ClientMediaStatus;
use client::minimap::MinimapFrame;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::terrain::{TerrainParamsState, OVERLAY_FLAG_CREEP};
use client::{ClientMode, LabState, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_map::CellFlags;
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, VisibilityState};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the child writes to.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_CREEP_CHILD_OUT";
/// Environment variable naming the scenario the child plays, beneath its assets root.
const CHILD_SCENARIO_VAR: &str = "SPACE_SCUFFLE_CREEP_CHILD_SCENARIO";
/// Environment variable naming a directory the parent copies the shots to, for review.
const KEEP_VAR: &str = "SPACE_SCUFFLE_CREEP_KEEP";
/// Name of the libtest entry the parent launches.
const CHILD_TEST: &str = "creep_child";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// File the child writes its [`CreepReport`] to.
const REPORT_FILE: &str = "creep.ron";
/// The viewer: the scenario's first participant.
const LOCAL_PLAYER: PlayerId = PlayerId(0);
/// The second shipped map's scenario, written into the temporary assets root.
const ARENA_SCENARIO: &str = "scenarios/creep_arena.ron";
/// The shipped Swarm start (plan `2026-12-15-swarm-playable` D-7).
const SWARM_SCENARIO: &str = "scenarios/swarm_skirmish.ron";

/// Camera distance, in world units, that frames the creep, its rim and bare ground beyond.
const CAMERA_DISTANCE: f32 = 26.0;
/// The camera looks at this many cells along +x of the town hall's cell.
const CAMERA_LEAD: u32 = 10;
/// The first scout stands this many cells along +x of the town hall's cell.
const SCOUT_OFFSET: u32 = 12;
/// Cells along +x of the town hall's cell that must be open ground, for the scout and the bare
/// cell beyond the creep.
const ROW_REACH: u32 = 22;
/// Rendered frames between a change and its capture, counted once nothing fades or blends and
/// the scene could be drawn whole for [`shot_ready::IDLE_FRAMES`] frames (B-262).
const SETTLE_FRAMES: u32 = 4;
/// Frames the camera's look height must hold still before a shot.
const STILL_CAMERA_FRAMES: u32 = 3;
/// Half the side of a measured patch round a cell's centre, world units.
const PATCH_HALF: f32 = 0.4;
/// Ticks the clock runs with the viewer blind before the fogged shot: the simulation recedes
/// one cell per 18.75 ticks, farthest first, so about 32 cells of the creep's rim (its corners
/// first) are gone in truth.
const FOG_TICKS: u32 = 600;
/// The creep cell must be at least this many cells from the scout and the town hall's centre,
/// so no minimap mark covers its pixel.
const MARK_CLEARANCE: i64 = 4;
/// A creep cell must be at least this many cells from the town hall's centre: the shadow of the
/// structure on its raised plate reaches about six cells along the ground at the shipped
/// theme's sun.
const SHADOW_CLEARANCE: i64 = 8;

/// Smallest mean channel difference, in sRGB levels, between the creep cell with and without
/// creep: the material is drawn.
const MIN_CREEP_DIFFERENCE: f64 = 12.0;
/// Largest share of the visible creep cell's mean linear luminance the fogged creep cell keeps.
const FOGGED_SHARE: f64 = 0.6;
/// Smallest mean channel difference, in levels, between the fogged creep cell with and without
/// creep: remembered creep is still drawn under the fog.
const MIN_FOGGED_DIFFERENCE: f64 = 3.0;
/// Largest difference per linear channel between the minimap's creep pixel and the bare pixel
/// mixed toward the tint.
const MINIMAP_TOLERANCE: f64 = 0.03;

/// The window shots, in order.
const SHOTS: [&str; 6] = [
    "bare",
    "creep",
    "nocreep",
    "fogged",
    "fogged_nocreep",
    "receded",
];
/// Shots after which the minimap texture is read back, saved as `minimap_<shot>.png`.
const MINIMAP_SHOTS: [usize; 3] = [0, 1, 3];
/// Shots drawn with the creep flag cleared.
const NO_CREEP_SHOTS: [usize; 2] = [2, 4];

/// What the child saw.
#[derive(Debug, Default, Serialize, Deserialize)]
struct CreepReport {
    /// The town hall's minimum cell.
    site: [u32; 2],
    /// The creep cell `P` and the bare cell `Q`.
    creep_cell: [u32; 2],
    bare_cell: [u32; 2],
    /// Their window patches: `[left, top, right, bottom]`, right and bottom exclusive.
    creep_patch: [u32; 4],
    bare_patch: [u32; 4],
    /// The minimap pixel of `P`'s centre, and the minimap's side in pixels.
    minimap_pixel: [u32; 2],
    minimap_side: u32,
    /// The minimap's creep tint: linear RGB and its share.
    tint: [f32; 4],
    /// For each shot, `P`'s visibility state in the view, as `Visible`, `Fogged` or
    /// `Unexplored`.
    states: Vec<String>,
    /// For each shot, `P`'s shown coverage.
    coverage: Vec<u8>,
    /// At the fogged shot: cells the view still holds creep on that the simulation has receded.
    frozen_cells: u32,
    /// At the receded shot: cells frozen in the fog, now visible and shown without creep.
    cleared_on_sight: u32,
    /// The upload's writes, rows written and textures, at the end.
    uploads: u64,
    rows: u64,
    textures: u64,
    /// The map's height in rows.
    map_rows: u32,
}

/// Runs the child on `scenario`, under `assets` if given, and returns its report and directory.
fn run_child(
    scenario: &str,
    assets: Option<&Path>,
    what: &str,
) -> TestResult<(CreepReport, tempfile::TempDir)> {
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.env(CHILD_SCENARIO_VAR, scenario);
    if let Some(assets) = assets {
        command.env("SPACE_SCUFFLE_ASSETS", assets);
    }
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation(what);
    let report = ron::from_str(&std::fs::read_to_string(
        directory.path().join(REPORT_FILE),
    )?)?;
    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        let keep = Path::new(&keep).join(what.replace(' ', "_"));
        std::fs::create_dir_all(&keep)?;
        for entry in std::fs::read_dir(directory.path())? {
            let entry = entry?;
            std::fs::copy(entry.path(), keep.join(entry.file_name()))?;
        }
    }
    Ok((report, directory))
}

/// CR-13 on the shipped skirmish map (`showcase_canyon`).
#[test]
fn creep_is_drawn_remembered_and_tinted_on_the_real_shaders() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    creep_root(root.path(), None)?;
    let (report, directory) = run_child(SKIRMISH_SCENARIO, Some(root.path()), "creep canyon")?;
    assert_creep(&report, directory.path())
}

/// CR-13 on the second shipped map (`default_arena`), the skirmish's loadouts on it.
#[test]
fn creep_is_drawn_remembered_and_tinted_on_the_second_map() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    creep_root(root.path(), Some("maps/default_arena.scmap.ron"))?;
    let (report, directory) = run_child(ARENA_SCENARIO, Some(root.path()), "creep arena")?;
    assert_creep(&report, directory.path())
}

/// CR-13 on a Sylvan Swarm start (plan `2026-12-15-swarm-playable` WP6, D-11; B-63a): the shipped
/// `swarm_skirmish` scenario from the shipped assets root, with no stand-in. The creep faction's
/// town hall is presentable on its interim placeholder media (Q0223 (b)), so the child sets down
/// the creep faction's own row, and the shots are the creep plan's §9 capture of a Swarm start.
/// Every shot shows interim placeholder media for the Swarm's identities, not their own art.
#[test]
fn creep_is_drawn_remembered_and_tinted_on_a_swarm_start() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let (report, directory) = run_child(SWARM_SCENARIO, None, "creep swarm")?;
    assert_creep(&report, directory.path())
}

/// Builds an assets root in `root`: every shipped entry linked, except the catalog's
/// `structures.ron`, copied with a creep source authored on a town hall that has media, and, when
/// `map` is given, a scenario playing the skirmish's loadouts on it ([`ARENA_SCENARIO`]).
///
/// No shipped row of the creep faction has media yet, and the client refuses to present a unit
/// without it (charter §1.2), so the shipped town halls that name a creep source cannot be set
/// down in a presented battle. A creep source is a capability any structure row may carry (creep
/// plan D-2, C6: a data-only change), so the test gives one to the first town hall row (one that
/// refuses sites near resources) whose flipbook ships, by the same text the shipped rows use.
/// The creep drawn is the real material; only the structure that spreads it is another row's.
fn creep_root(root: &Path, map: Option<&str>) -> TestResult {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .canonicalize()?;
    for entry in std::fs::read_dir(&shipped)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "scenarios" || name == "catalog" {
            std::fs::create_dir(root.join(&name))?;
            for inner in std::fs::read_dir(entry.path())? {
                let inner = inner?;
                if inner.file_name() != "structures.ron" && inner.file_name() != "factions.ron" {
                    std::os::unix::fs::symlink(
                        inner.path(),
                        root.join(&name).join(inner.file_name()),
                    )?;
                }
            }
        } else {
            std::os::unix::fs::symlink(entry.path(), root.join(&name))?;
        }
    }
    let structures = std::fs::read_to_string(shipped.join("catalog/structures.ron"))?;
    let source = structures
        .lines()
        .find_map(|line| line.trim().strip_prefix("creep_source: Some(\""))
        .and_then(|rest| rest.split('"').next())
        .ok_or("a shipped row names a creep source")?
        .to_owned();
    let mut edited = String::new();
    let mut rows = structures.split("        (\n            structure_type_id:");
    edited.push_str(rows.next().ok_or("the file has a header")?);
    let mut given = false;
    let mut faction = None;
    for row in rows {
        edited.push_str("        (\n            structure_type_id:");
        let slug = row
            .split("slug: \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .ok_or("every row has a slug")?;
        let town_hall = row.contains("placement_excludes: [NearResources");
        let media = shipped
            .join(format!("textures/{slug}.flipbook.ron"))
            .exists();
        if !given && town_hall && media && !row.contains("creep_source:") {
            faction = row
                .split("faction: \"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .map(str::to_owned);
            edited.push_str(&row.replacen(
                "placement_requires: [],",
                &format!("placement_requires: [],\n            creep_source: Some(\"{source}\"),"),
                1,
            ));
            given = true;
        } else {
            edited.push_str(row);
        }
    }
    assert!(
        given,
        "premise: a town hall with media takes the creep source"
    );
    std::fs::write(root.join("catalog/structures.ron"), edited)?;
    // The hall's faction names no creep look, so it is given the shipped one, which every
    // shipped creep faction shares (plan `2026-12-16-per-faction-creep` D-2): the frame is
    // drawn with the shipped look, as before looks were per faction.
    let faction = faction.ok_or("the hall's row names its faction")?;
    let factions = std::fs::read_to_string(shipped.join("catalog/factions.ron"))?;
    let look = factions
        .lines()
        .find_map(|line| line.trim().strip_prefix("creep_look: Some(\""))
        .and_then(|rest| rest.split('"').next())
        .ok_or("a shipped faction names a creep look")?;
    let anchor = format!("slug: \"{faction}\",");
    let at = factions
        .find(&anchor)
        .ok_or("the hall's faction is in factions.ron")?;
    let row_end = at
        + factions[at..]
            .find("\n        ),")
            .ok_or("the faction's row ends")?;
    let mut edited = factions.clone();
    if !factions[at..row_end].contains("creep_look:") {
        edited.insert_str(
            at + anchor.len(),
            &format!("\n            creep_look: Some(\"{look}\"),"),
        );
    }
    std::fs::write(root.join("catalog/factions.ron"), edited)?;
    if let Some(map) = map {
        let scenario = std::fs::read_to_string(shipped.join(SKIRMISH_SCENARIO))?
            .replace("maps/showcase_canyon.scmap.ron", map);
        assert!(scenario.contains(map), "premise: the map line");
        std::fs::write(root.join(ARENA_SCENARIO), scenario)?;
    }
    Ok(())
}

/// Every claim of the module's list on one child's report and pictures.
fn assert_creep(report: &CreepReport, directory: &Path) -> TestResult {
    let shot = |name: &str| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.join(format!("{name}.png")))?.to_rgb8())
    };
    let shots: Vec<image::RgbImage> = SHOTS
        .iter()
        .map(|name| shot(name))
        .collect::<Result<_, _>>()?;
    let [_, creep, nocreep, fogged, fogged_nocreep, _] = [
        &shots[0], &shots[1], &shots[2], &shots[3], &shots[4], &shots[5],
    ];
    eprintln!(
        "driver {}: site {:?}, creep cell {:?}, bare cell {:?}; states {:?}, coverage {:?}",
        gpu_run::selected_driver().driver.name(),
        report.site,
        report.creep_cell,
        report.bare_cell,
        report.states,
        report.coverage,
    );
    assert_eq!(
        &report.states[..5],
        ["Visible", "Visible", "Visible", "Fogged", "Fogged"],
        "premise: the creep cell's state at each shot"
    );
    assert_eq!(
        &report.coverage[..5],
        &[
            0,
            FULL_COVERAGE,
            FULL_COVERAGE,
            FULL_COVERAGE,
            FULL_COVERAGE
        ],
        "premise: the creep cell's coverage, remembered in the fog"
    );
    assert!(patch_pixels(report.creep_patch) > 40, "{report:?}");
    assert!(patch_pixels(report.bare_patch) > 40, "{report:?}");

    // The material is drawn where the coverage says creep, and nowhere else.
    let drawn = mean_difference(creep, nocreep, report.creep_patch);
    let [cr, cg, cb] = mean_linear(creep, report.creep_patch);
    let [nr, ng, nb] = mean_linear(nocreep, report.creep_patch);
    eprintln!(
        "creep cell: mean difference {drawn:.1} levels; linear rgb with creep ({cr:.4}, {cg:.4}, \
         {cb:.4}), without ({nr:.4}, {ng:.4}, {nb:.4})"
    );
    assert!(
        drawn >= MIN_CREEP_DIFFERENCE,
        "the creep cell differs from bare ground by {drawn:.1} levels"
    );
    assert!(
        (cr - cg) > (nr - ng) && (cb - cg) > (nb - ng),
        "creep shifts the ground toward purple"
    );
    let off = largest_difference(creep, nocreep, report.bare_patch);
    eprintln!("bare cell: largest channel difference {off} levels");
    assert!(
        off <= 1,
        "the creep flag changed a bare cell by {off} levels"
    );

    // Remembered creep in the fog: still drawn, dimmed, frozen at last sight.
    let remembered = mean_difference(fogged, fogged_nocreep, report.creep_patch);
    let share = luminance(mean_linear(fogged, report.creep_patch))
        / luminance(mean_linear(creep, report.creep_patch));
    eprintln!(
        "fogged creep cell: difference from fogged bare {remembered:.1} levels, {share:.3} of the \
         visible creep's luminance; {} frozen cells, {} cleared on sight",
        report.frozen_cells, report.cleared_on_sight
    );
    assert!(
        remembered >= MIN_FOGGED_DIFFERENCE,
        "remembered creep is not drawn under the fog ({remembered:.1} levels)"
    );
    assert!(
        share <= FOGGED_SHARE,
        "fogged creep is not dimmed: {share:.3}"
    );
    assert!(
        report.frozen_cells > 0,
        "the view holds no creep the simulation receded in the fog: {report:?}"
    );
    assert!(
        report.cleared_on_sight > 0,
        "no receded cell was cleared on sight: {report:?}"
    );

    // The minimap's tint.
    let texture = |name: &str| -> TestResult<image::RgbaImage> {
        Ok(image::open(directory.join(format!("minimap_{name}.png")))?.to_rgba8())
    };
    let [x, y] = report.minimap_pixel;
    let [bare_px, creep_px, fogged_px] =
        [texture("bare")?, texture("creep")?, texture("fogged")?].map(|t| t.get_pixel(x, y).0);
    let [tr, tg, tb, share_tint] = report.tint.map(f64::from);
    let expected = [0, 1, 2].map(|c| {
        let tint = [tr, tg, tb][c];
        linear(bare_px[c]) * (1.0 - share_tint) + tint * share_tint
    });
    let measured = [0, 1, 2].map(|c| linear(creep_px[c]));
    eprintln!(
        "minimap pixel ({x}, {y}): bare {bare_px:?}, creep {creep_px:?} (expected linear \
         {expected:?}, measured {measured:?}), fogged {fogged_px:?}"
    );
    for c in 0..3 {
        assert!(
            (expected[c] - measured[c]).abs() <= MINIMAP_TOLERANCE,
            "minimap channel {c}: {} against the tinted {}",
            measured[c],
            expected[c]
        );
    }
    let lum = |p: [u8; 4]| luminance([linear(p[0]), linear(p[1]), linear(p[2])]);
    assert!(
        lum(fogged_px) < lum(creep_px),
        "the fog darkens the minimap's remembered creep"
    );

    // The upload.
    eprintln!(
        "upload: {} writes of {} rows in all (a whole map is {} rows), {} texture(s)",
        report.uploads, report.rows, report.map_rows, report.textures
    );
    assert_eq!(report.textures, 1, "one texture, written in place");
    assert!(report.uploads > 1, "{report:?}");
    assert!(
        report.rows < report.uploads * u64::from(report.map_rows),
        "only changed rows are written: {report:?}"
    );
    Ok(())
}

/// Pixels of `patch`.
fn patch_pixels(patch: [u32; 4]) -> u64 {
    let [left, top, right, bottom] = patch;
    u64::from(right.saturating_sub(left)) * u64::from(bottom.saturating_sub(top))
}

/// The pixels of `patch` inside `image`, row by row.
fn pixels(image: &image::RgbImage, patch: [u32; 4]) -> impl Iterator<Item = (u32, u32)> + '_ {
    let [left, top, right, bottom] = patch;
    let (right, bottom) = (right.min(image.width()), bottom.min(image.height()));
    (top..bottom).flat_map(move |y| (left..right).map(move |x| (x, y)))
}

/// The mean over `patch` of the absolute difference of each channel, in levels.
fn mean_difference(a: &image::RgbImage, b: &image::RgbImage, patch: [u32; 4]) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for (x, y) in pixels(a, patch) {
        let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
        for c in 0..3 {
            sum += f64::from(p[c].abs_diff(q[c]));
        }
        count += 3.0;
    }
    sum / f64::max(count, 1.0)
}

/// The largest difference of one channel over `patch`, in levels.
fn largest_difference(a: &image::RgbImage, b: &image::RgbImage, patch: [u32; 4]) -> u8 {
    pixels(a, patch)
        .flat_map(|(x, y)| {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            [0, 1, 2].map(|c| p[c].abs_diff(q[c]))
        })
        .max()
        .unwrap_or(u8::MAX)
}

/// One sRGB level as linear light in `[0, 1]`.
fn linear(level: u8) -> f64 {
    let c = f64::from(level) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The mean linear RGB over `patch`.
fn mean_linear(image: &image::RgbImage, patch: [u32; 4]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut count = 0.0;
    for (x, y) in pixels(image, patch) {
        let p = image.get_pixel(x, y).0;
        for c in 0..3 {
            sum[c] += linear(p[c]);
        }
        count += 1.0;
    }
    sum.map(|s| s / f64::max(count, 1.0))
}

/// Linear luminance (Rec. 709) of linear RGB.
fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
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
    /// The clock runs until shot `shot`'s condition holds on a tick after `since`.
    Waiting { shot: usize, since: u32 },
    /// The clock is stopped; the camera's look height has held for `still` frames.
    Framing {
        shot: usize,
        still: u32,
        height: f32,
    },
    /// Shot `shot` is staged; `frames` rendered since nothing faded or blended.
    Settling { shot: usize, frames: u32 },
    /// Shot `shot` was requested and is being written (and its minimap read back).
    Capturing { shot: usize },
    /// Shot `shot` is written; the next is staged on the next frame.
    Captured { shot: usize },
    /// Everything is written.
    Done,
}

/// The child's staging.
#[derive(Resource, Default)]
struct Staging {
    directory: PathBuf,
    phase: Phase,
    /// The town hall's minimum cell and its entity.
    site: Option<(u32, u32)>,
    hall: Option<EntityId>,
    /// The town hall's type.
    hall_type: Option<sim_types::UnitTypeId>,
    /// The scout that sees the ground.
    scout: Option<EntityId>,
    /// The creep cell `P` and the bare cell `Q`, chosen at the creep shot.
    creep_cell: Option<(u32, u32)>,
    bare_cell: Option<(u32, u32)>,
    /// Cells visible at the bare shot.
    seen_bare: Vec<bool>,
    /// The shown coverage at the bare shot (the start bases have creep of their own).
    bare_levels: Vec<u8>,
    /// Cells frozen in the fog at the fogged shot.
    frozen: Vec<bool>,
    /// The frozen cell the last scout stands on.
    frozen_seen: Option<(u32, u32)>,
    report: CreepReport,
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

/// Whether cell `(x, y)` is open, walkable ground with nothing on it.
fn open_cell(map: &sim_map::GameMap, x: i64, y: i64) -> bool {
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
    })
}

/// The town hall that names a creep source (the row that also refuses sites near resources)
/// and that the client can present, lowest id first, and its footprint: found by its
/// capabilities and media, never by its name (charter §3.3).
fn creep_town_hall(
    world: &sim_core::SimWorld,
    media: &ClientMediaStatus,
    registry: &FlipbookRegistry,
) -> (sim_types::UnitTypeId, (u32, u32)) {
    world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.capabilities.creep_source.is_some()
                && arch
                    .placement_excludes
                    .has(sim_types::PlacementFlag::NearResources)
                && media.presentable(registry, arch.unit_type_id).is_ok()
        })
        .filter_map(|arch| {
            if let sim_types::ShapeKind::BuildingDome {
                footprint_w,
                footprint_h,
                ..
            } = arch.shape
            {
                Some((
                    arch.unit_type_id,
                    (u32::from(footprint_w), u32::from(footprint_h)),
                ))
            } else {
                None
            }
        })
        .min_by_key(|(id, _)| *id)
        .expect("a shipped town hall names a creep source")
}

/// The open site nearest the middle of the map for the creep town hall: the map would place it
/// there, its footprint is open ground, and its row along +x open for the scout and the bare ground beyond the creep.
fn choose_site(world: &sim_core::SimWorld, (w, h): (u32, u32)) -> (u32, u32) {
    let map = &world.map;
    let (mx, my) = (i64::from(map.width() / 2), i64::from(map.height() / 2));
    let fits = |x: i64, y: i64| {
        let footprint = map
            .can_place_building(x as u32, y as u32, w as u8, h as u8)
            .is_ok()
            && (0..i64::from(h))
                .all(|dy| (0..i64::from(w)).all(|dx| open_cell(map, x + dx, y + dy)));
        footprint && (0..=i64::from(ROW_REACH)).all(|step| open_cell(map, x + step, y + 2))
    };
    let limit = i64::from(map.width().max(map.height()));
    for radius in 0..limit {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (mx + dx, my + dy);
                if dx.abs().max(dy.abs()) == radius && x >= 0 && y >= 0 && fits(x, y) {
                    return (x as u32, y as u32);
                }
            }
        }
    }
    panic!("no open site for a town hall on the map");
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

/// The window patch of cell `cell`'s centre.
fn cell_patch(
    world: &sim_core::SimWorld,
    camera: (&Camera, &GlobalTransform),
    cell: (u32, u32),
) -> [u32; 4] {
    let at = centre(cell);
    let height = world.map.terrain_altitude_scalar(sim_at(at)).to_f32();
    patch(camera, Vec3::new(at.x, height, at.y), PATCH_HALF)
}

/// Whether `patch` lies inside the camera's viewport with a margin.
fn on_screen(camera: &Camera, patch: [u32; 4]) -> bool {
    let Some(rectangle) = camera.physical_viewport_rect() else {
        return false;
    };
    let [left, top, right, bottom] = patch;
    left > rectangle.min.x + 8
        && top > rectangle.min.y + 8
        && right + 8 < rectangle.max.x
        && bottom + 8 < rectangle.max.y
        && right > left
        && bottom > top
}

/// Whether every cell within `reach` of `cell` has coverage `level`.
fn coverage_around(coverage: &CreepCoverage, cell: (i64, i64), reach: i64, level: u8) -> bool {
    let width = i64::from(coverage.size().x);
    let height = i64::from(coverage.size().y);
    (-reach..=reach).all(|dy| {
        (-reach..=reach).all(|dx| {
            let (x, y) = (cell.0 + dx, cell.1 + dy);
            x >= 0
                && y >= 0
                && x < width
                && y < height
                && coverage.targets()[(y * width + x) as usize] == level
                && coverage.levels()[(y * width + x) as usize] == level
        })
    })
}

/// Chooses the creep cell `P` (full coverage within a cell, open ground, clear of the minimap's
/// marks, bare and seen at the bare shot, beyond the town hall's shadow, on screen) and the bare cell `Q` (no coverage within two cells,
/// open, visible, on screen), each nearest the scout.
fn choose_cells(
    staging: &mut Staging,
    world: &sim_core::SimWorld,
    model: &HudModel,
    coverage: &CreepCoverage,
    camera: (&Camera, &GlobalTransform),
) {
    let (sx, sy) = staging.site.expect("staged");
    let scout = (i64::from(sx + SCOUT_OFFSET), i64::from(sy) + 2);
    let hall = (i64::from(sx) + 2, i64::from(sy) + 2);
    let width = i64::from(world.map.width());
    let mut candidates: Vec<(i64, i64)> = (0..i64::from(world.map.height()))
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .collect();
    let distance = |a: (i64, i64), b: (i64, i64)| (a.0 - b.0).abs().max((a.1 - b.1).abs());
    // The creep cell lies beyond the reach of the shadow the town hall casts along the ground.
    let lit = |cell: (i64, i64)| distance(cell, hall) >= SHADOW_CLEARANCE;
    candidates.sort_by_key(|cell| (distance(*cell, scout), cell.1, cell.0));
    let visible = |(x, y): (i64, i64)| state_of(model, x, y) == Some(VisibilityState::Visible);
    let creep = candidates.iter().copied().find(|&(x, y)| {
        open_cell(&world.map, x, y)
            && distance((x, y), scout) >= MARK_CLEARANCE
            && distance((x, y), hall) >= MARK_CLEARANCE
            && lit((x, y))
            && coverage_around(coverage, (x, y), 1, FULL_COVERAGE)
            && visible((x, y))
            && staging.seen_bare[(y * width + x) as usize]
            && staging.bare_levels[(y * width + x) as usize] == 0
            && on_screen(camera.0, cell_patch(world, camera, (x as u32, y as u32)))
    });
    let bare = candidates.iter().copied().find(|&(x, y)| {
        open_cell(&world.map, x, y)
            && coverage_around(coverage, (x, y), 2, 0)
            && visible((x, y))
            && on_screen(camera.0, cell_patch(world, camera, (x as u32, y as u32)))
    });
    let (Some(creep), Some(bare)) = (creep, bare) else {
        panic!("no creep cell ({creep:?}) or bare cell ({bare:?}) in view");
    };
    staging.creep_cell = Some((creep.0 as u32, creep.1 as u32));
    staging.bare_cell = Some((bare.0 as u32, bare.1 as u32));
}

/// Whether shot `shot`'s condition holds: the creep cell's state, and for the creep shot the
/// creep itself.
fn ready_for(shot: usize, staging: &Staging, model: &HudModel, coverage: &CreepCoverage) -> bool {
    let (sx, sy) = staging.site.expect("staged");
    let scout_cell = (i64::from(sx + SCOUT_OFFSET), i64::from(sy) + 2);
    match shot {
        0 => state_of(model, scout_cell.0, scout_cell.1) == Some(VisibilityState::Visible),
        // The town hall's own creep, beside its footprint, is known and full.
        1 => {
            let width = coverage.size().x as usize;
            let beside = (sy as usize + 2) * width + sx as usize + 6;
            coverage.targets().get(beside) == Some(&FULL_COVERAGE)
        }
        3 => {
            let (x, y) = staging.creep_cell.expect("chosen");
            state_of(model, i64::from(x), i64::from(y)) == Some(VisibilityState::Fogged)
        }
        5 => {
            let (x, y) = staging.frozen_seen.expect("chosen");
            state_of(model, i64::from(x), i64::from(y)) == Some(VisibilityState::Visible)
        }
        _ => {
            let (x, y) = staging.creep_cell.expect("chosen");
            state_of(model, i64::from(x), i64::from(y)) == Some(VisibilityState::Visible)
        }
    }
}

/// The state name the report uses.
fn state_name(state: Option<VisibilityState>) -> String {
    match state {
        Some(VisibilityState::Visible) => "Visible",
        Some(VisibilityState::Fogged) => "Fogged",
        Some(VisibilityState::Unexplored) => "Unexplored",
        None => "Off",
    }
    .to_owned()
}

/// Cells whose shown coverage is full while the simulation has no creep there.
fn frozen_cells(world: &sim_core::SimWorld, coverage: &CreepCoverage) -> Vec<bool> {
    let field = world.creep().field();
    coverage
        .levels()
        .iter()
        .enumerate()
        .map(|(index, level)| *level == FULL_COVERAGE && !field.has_creep_index(index as u32))
        .collect()
}

/// What the stage system reads besides the staging.
#[derive(bevy::ecs::system::SystemParam)]
struct Inputs<'w, 's> {
    session: ResMut<'w, BattleSession>,
    lab: ResMut<'w, LabState>,
    model: Res<'w, HudModel>,
    coverage: Res<'w, CreepCoverage>,
    field: Option<Res<'w, FogField>>,
    terrain: ResMut<'w, TerrainParamsState>,
    frame: Option<Res<'w, MinimapFrame>>,
    looks: Option<Res<'w, CreepLooks>>,
    evidence: Res<'w, CreepUploadEvidence>,
    media: Res<'w, ClientMediaStatus>,
    registry: Res<'w, FlipbookRegistry>,
    readiness: Res<'w, shot_ready::ShotReadiness>,
    cameras: Query<
        'w,
        's,
        (
            &'static Camera,
            &'static GlobalTransform,
            &'static mut RtsCamera,
        ),
    >,
}

/// Advances the child by one frame.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_shots(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, Staging>,
    mut inputs: Inputs<'_, '_>,
    mut exit: EventWriter<'_, AppExit>,
) {
    if !inputs.session.is_ready() {
        return;
    }
    // A pipeline still compiling or a sprite still loading leaves draws out of the frame (B-262).
    let settling = inputs.field.as_deref().is_some_and(FogField::is_fading)
        || inputs.coverage.is_blending()
        || !shot_ready::ready(&inputs.readiness);
    let tick = published_tick(&inputs.session);
    let Ok((camera, camera_transform, mut rts)) = inputs.cameras.get_single_mut() else {
        return;
    };
    let staging = staging.as_mut();
    staging.phase = match staging.phase {
        Phase::Boot if tick < 2 => Phase::Boot,
        Phase::Boot => {
            let world = inputs
                .session
                .world_mut()
                .expect("a ready session has a world");
            // The town hall goes down after the bare shot; its site is chosen now.
            let hall = creep_town_hall(world, &inputs.media, &inputs.registry);
            staging.hall_type = Some(hall.0);
            let site = choose_site(world, hall.1);
            staging.site = Some(site);
            staging.report.site = [site.0, site.1];
            staging.scout = Some(spawn_scout(world, site.0 + SCOUT_OFFSET, site.1 + 2));
            rts.target = centre((site.0 + CAMERA_LEAD, site.1 + 2));
            rts.distance = CAMERA_DISTANCE;
            inputs.lab.battle_paused = false;
            Phase::Waiting {
                shot: 0,
                since: tick,
            }
        }
        Phase::Waiting { shot, since } => {
            if tick > since + 1 && ready_for(shot, staging, &inputs.model, &inputs.coverage) {
                inputs.lab.battle_paused = true;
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
        Phase::Framing { shot, .. } => Phase::Settling { shot, frames: 0 },
        Phase::Settling { shot, frames } if frames < SETTLE_FRAMES || settling => Phase::Settling {
            shot,
            frames: if settling { 0 } else { frames + 1 },
        },
        Phase::Settling { shot, .. } => {
            let world = inputs.session.world().expect("a ready session has a world");
            if shot == 1 {
                choose_cells(
                    staging,
                    world,
                    &inputs.model,
                    &inputs.coverage,
                    (camera, camera_transform),
                );
                let (creep_cell, bare_cell) = (
                    staging.creep_cell.expect("chosen"),
                    staging.bare_cell.expect("chosen"),
                );
                staging.report.creep_cell = [creep_cell.0, creep_cell.1];
                // Chosen among the cells seen bare at the bare shot.
                let index =
                    creep_cell.1 as usize * world.map.width() as usize + creep_cell.0 as usize;
                staging.report.states[0] = state_name(Some(VisibilityState::Visible));
                staging.report.coverage[0] = staging.bare_levels[index];
                staging.report.bare_cell = [bare_cell.0, bare_cell.1];
                staging.report.creep_patch =
                    cell_patch(world, (camera, camera_transform), creep_cell);
                staging.report.bare_patch =
                    cell_patch(world, (camera, camera_transform), bare_cell);
                let frame = inputs.frame.as_deref().expect("the minimap exists");
                let layout = frame.layout().expect("a laid out minimap");
                let pixel = layout.to_minimap(centre(creep_cell));
                staging.report.minimap_pixel = [pixel.x as u32, pixel.y as u32];
                staging.report.minimap_side = frame.side_px();
                let looks = inputs.looks.as_deref().expect("the creep looks");
                staging.report.tint = looks.layers()[0].look.minimap_tint();
            }
            if shot == 0 {
                staging.bare_levels = inputs.coverage.levels().to_vec();
                staging.seen_bare = inputs
                    .model
                    .view
                    .visibility
                    .iter()
                    .map(|state| *state == VisibilityState::Visible)
                    .collect();
            }
            if shot == 3 {
                staging.frozen = frozen_cells(world, &inputs.coverage);
                staging.report.frozen_cells =
                    staging.frozen.iter().filter(|frozen| **frozen).count() as u32;
            }
            if shot == 5 {
                let levels = inputs.coverage.levels();
                staging.report.cleared_on_sight = staging
                    .frozen
                    .iter()
                    .zip(levels)
                    .zip(&inputs.model.view.visibility)
                    .filter(|((frozen, level), state)| {
                        **frozen && **level == 0 && **state == VisibilityState::Visible
                    })
                    .count() as u32;
            }
            if let Some((x, y)) = staging.creep_cell {
                staging.report.states.push(state_name(state_of(
                    &inputs.model,
                    i64::from(x),
                    i64::from(y),
                )));
                let width = inputs.coverage.size().x as usize;
                staging
                    .report
                    .coverage
                    .push(inputs.coverage.levels()[y as usize * width + x as usize]);
            } else {
                // The bare shot comes before the creep cell is chosen: its state and coverage
                // then are recorded when it is chosen, from what the bare shot saw.
                staging.report.states.push(String::new());
                staging.report.coverage.push(0);
            }
            let minimap = MINIMAP_SHOTS
                .contains(&shot)
                .then(|| {
                    inputs
                        .frame
                        .as_deref()
                        .and_then(MinimapFrame::image)
                        .cloned()
                })
                .flatten();
            capture(&mut commands, &staging.directory, shot, minimap);
            Phase::Capturing { shot }
        }
        Phase::Capturing { shot } => Phase::Capturing { shot },
        Phase::Captured { shot } if shot + 1 == SHOTS.len() => {
            staging.report.uploads = inputs.evidence.uploads();
            staging.report.rows = inputs.evidence.rows();
            staging.report.textures = inputs.evidence.textures();
            staging.report.map_rows = inputs.coverage.size().y;
            let text = ron::to_string(&staging.report).expect("plain data");
            std::fs::write(staging.directory.join(REPORT_FILE), text)
                .expect("the parent's directory is writable");
            exit.send(AppExit::Success);
            Phase::Done
        }
        Phase::Captured { shot } => {
            let next = shot + 1;
            let terrain = &mut inputs.terrain;
            if NO_CREEP_SHOTS.contains(&next) {
                // The same frame without creep: clock stopped, nothing else changes.
                terrain.overlay_flags &= !OVERLAY_FLAG_CREEP;
                Phase::Settling {
                    shot: next,
                    frames: 0,
                }
            } else {
                terrain.overlay_flags |= OVERLAY_FLAG_CREEP;
                let world = inputs
                    .session
                    .world_mut()
                    .expect("a ready session has a world");
                match next {
                    1 => {
                        let site = staging.site.expect("staged");
                        let kind = staging.hall_type.expect("chosen at boot");
                        staging.hall = Some(
                            world
                                .spawn_structure(kind, LOCAL_PLAYER, site.0, site.1)
                                .expect("the chosen site is open"),
                        );
                    }
                    3 => {
                        // The viewer goes blind: the source dies and so does the scout.
                        for id in [staging.hall, staging.scout].into_iter().flatten() {
                            if let Some(unit) = world.entities.get_mut(&id) {
                                unit.hp = SimScalar::ZERO;
                            }
                        }
                    }
                    _ => {
                        // A scout stands on the first cell frozen in the fog, so the viewer sees
                        // what receded there.
                        let width = world.map.width() as usize;
                        let index = staging
                            .frozen
                            .iter()
                            .position(|frozen| *frozen)
                            .expect("a cell was frozen in the fog");
                        let cell = ((index % width) as u32, (index / width) as u32);
                        staging.frozen_seen = Some(cell);
                        staging.scout = Some(spawn_scout(world, cell.0, cell.1));
                    }
                }
                inputs.lab.battle_paused = false;
                let since = published_tick(&inputs.session);
                let since = if next == 3 { since + FOG_TICKS } else { since };
                Phase::Waiting { shot: next, since }
            }
        }
        Phase::Done => Phase::Done,
    };
}

/// Requests shot `shot`, then the minimap's readback if `minimap` names its image; the
/// observers mark the shot captured.
fn capture(
    commands: &mut Commands<'_, '_>,
    directory: &Path,
    shot: usize,
    minimap: Option<Handle<Image>>,
) {
    let path = directory.join(format!("{}.png", SHOTS[shot]));
    let directory = directory.to_path_buf();
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>,
              mut commands: Commands<'_, '_>,
              mut staging: ResMut<'_, Staging>,
              frame: Option<Res<'_, MinimapFrame>>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            match minimap.clone() {
                Some(image) => {
                    let side = frame.as_deref().map_or(0, MinimapFrame::side_px);
                    read_minimap(&mut commands, &directory, shot, image, side);
                }
                None => staging.phase = Phase::Captured { shot },
            }
        },
    );
}

/// Reads the minimap texture back and saves it unpadded as `minimap_<shot>.png`.
fn read_minimap(
    commands: &mut Commands<'_, '_>,
    directory: &Path,
    shot: usize,
    image: Handle<Image>,
    side: u32,
) {
    let path = directory.join(format!("minimap_{}.png", SHOTS[shot]));
    commands.spawn(Readback::texture(image)).observe(
        move |trigger: Trigger<'_, ReadbackComplete>,
              mut commands: Commands<'_, '_>,
              mut staging: ResMut<'_, Staging>| {
            if staging.phase != (Phase::Capturing { shot }) {
                return;
            }
            let stride = (side * 4).div_ceil(256) * 256;
            let mut pixels = Vec::with_capacity((side * side * 4) as usize);
            for row in 0..side {
                let start = (row * stride) as usize;
                pixels.extend_from_slice(&trigger.event().0[start..start + (side * 4) as usize]);
            }
            image::RgbaImage::from_raw(side, side, pixels)
                .expect("the readback holds side × side pixels")
                .save(&path)
                .expect("the minimap is written");
            commands.entity(trigger.entity()).despawn();
            staging.phase = Phase::Captured { shot };
        },
    );
}

/// The child of the tests above.
#[test]
#[ignore = "launched by the tests above on a virtual display"]
fn creep_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    let scenario = std::env::var(CHILD_SCENARIO_VAR).expect("the parent names a scenario");
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        scenario.as_ref(),
    )
    .expect("the assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(Staging {
        directory: Path::new(&directory).to_path_buf(),
        ..Staging::default()
    })
    .add_systems(Update, stage_shots.in_set(BattleSet::Present));
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}

// ---------------------------------------------------------------------------------------------
// P-9 of plan `2026-12-16-per-faction-creep`: two factions' creep drawn in two looks in one scene.
// ---------------------------------------------------------------------------------------------

/// The fixture look's name. It exists only in the test's temporary copy of `creep_look.ron`,
/// never under `assets/` (plan S-C3).
const FIXTURE_LOOK: &str = "test_fixture_look";
/// The fixture look: the shipped material's shape with green colours, so a region drawn in it
/// is told from the shipped purple look by the direction its colour shifts.
const FIXTURE_LOOK_TEXT: &str = r#"        "test_fixture_look": (
            base_color: (0.07, 0.24, 0.05),
            vein_color: (0.16, 0.56, 0.12),
            rim_color: (0.05, 0.15, 0.04),
            glow_color: (0.20, 0.62, 0.15),
            glow_strength: 0.05,
            subsurface_color: (0.06, 0.30, 0.05),
            subsurface_strength: 0.06,
            roughness: 0.74,
            vein_gloss: 0.12,
            pattern_scale: 1.7,
            warp: 1.1,
            relief: 0.28,
            edge_noise: 0.28,
            edge_softness: 0.06,
            pulse_seconds: 3.5,
            minimap_color: (0.10, 0.55, 0.08),
            minimap_mix: 0.7,
        ),
"#;
/// Environment variable that makes the child stage the two-look scene.
const TWO_LOOKS_VAR: &str = "SPACE_SCUFFLE_CREEP_TWO_LOOKS";
/// Name of the two-look child's libtest entry.
const TWO_LOOKS_CHILD: &str = "creep_two_looks_child";
/// File the two-look child writes its [`TwoLooksReport`] to.
const TWO_LOOKS_REPORT: &str = "two_looks.ron";
/// The two halls' sites lie at least this many cells apart, so neither's creep reaches the
/// other's measured cell.
const HALL_SEPARATION: i64 = 26;
/// Camera distance that frames both halls' creep.
const TWO_LOOKS_DISTANCE: f32 = 44.0;
/// Smallest distance, in linear light, between the colour shifts creep makes in the two regions.
const MIN_LOOK_SEPARATION: f64 = 0.02;

/// What the two-look child saw: per region (0 the first faction's look, 1 the second's), its
/// cell, window patch, minimap pixel and look tint.
#[derive(Debug, Default, Serialize, Deserialize)]
struct TwoLooksReport {
    cells: Vec<[u32; 2]>,
    patches: Vec<[u32; 4]>,
    minimap_pixels: Vec<[u32; 2]>,
    tints: Vec<[f32; 4]>,
    /// Each region's look layer.
    layers: Vec<u32>,
    /// The look layers of the battle and of the texture written last.
    layer_count: u32,
    texture_layers: u64,
}

/// The two-look child's progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum TwoPhase {
    #[default]
    Boot,
    Waiting,
    Settling {
        frames: u32,
    },
    Capturing {
        shot: usize,
    },
    Captured {
        shot: usize,
    },
    Done,
}

/// The two-look child's state.
#[derive(Resource, Debug, Default)]
struct TwoLooks {
    directory: PathBuf,
    phase: TwoPhase,
    /// Each hall's minimum cell, and the scout beside each.
    sites: Vec<(u32, u32)>,
    report: TwoLooksReport,
}

/// A creep town hall of the two-look scene: its row, footprint and look layer.
type LookHall = (sim_types::UnitTypeId, (u32, u32), usize);

/// The two shots: with creep, and the same frame without.
const TWO_SHOTS: [&str; 2] = ["two_looks", "two_looks_nocreep"];

/// P-9: a Swarm and a Coven town hall (found as the presentable creep town halls of two factions
/// whose looks differ) spread creep on one map; the Coven is given the fixture look in the
/// temporary root's `factions.ron`. Each region's pixels shift the way its own look does (the
/// shipped look toward purple, the fixture toward green), the two regions differ, and the
/// minimap tints each region toward its own look's tint.
#[test]
fn two_factions_creep_draws_in_two_looks() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    two_looks_root(root.path())?;
    let directory = tempfile::tempdir()?;
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", TWO_LOOKS_CHILD]);
    command.env(CHILD_OUT_VAR, directory.path());
    command.env(CHILD_SCENARIO_VAR, SWARM_SCENARIO);
    command.env(TWO_LOOKS_VAR, "1");
    command.env("SPACE_SCUFFLE_ASSETS", root.path());
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("creep two looks");
    let report: TwoLooksReport = ron::from_str(&std::fs::read_to_string(
        directory.path().join(TWO_LOOKS_REPORT),
    )?)?;
    if let Some(keep) = std::env::var_os(KEEP_VAR) {
        let keep = Path::new(&keep).join("creep_two_looks");
        std::fs::create_dir_all(&keep)?;
        for entry in std::fs::read_dir(directory.path())? {
            let entry = entry?;
            std::fs::copy(entry.path(), keep.join(entry.file_name()))?;
        }
    }
    assert_two_looks(&report, directory.path())
}

/// An assets root in `root`: every shipped entry linked, except `creep_look.ron`, which gains
/// the fixture look, and `factions.ron`, in which the derived faction that names no look of its
/// own (with the shipped data, the Coven) names the fixture look.
fn two_looks_root(root: &Path) -> TestResult {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .canonicalize()?;
    for entry in std::fs::read_dir(&shipped)? {
        let entry = entry?;
        if entry.file_name() == "catalog" {
            std::fs::create_dir(root.join("catalog"))?;
            for inner in std::fs::read_dir(entry.path())? {
                let inner = inner?;
                let name = inner.file_name();
                if name != "creep_look.ron" && name != "factions.ron" {
                    std::os::unix::fs::symlink(inner.path(), root.join("catalog").join(name))?;
                }
            }
        } else {
            std::os::unix::fs::symlink(entry.path(), root.join(entry.file_name()))?;
        }
    }
    let looks = std::fs::read_to_string(shipped.join("catalog/creep_look.ron"))?;
    let end = looks
        .find("    },\n    blend_seconds")
        .ok_or("the looks map closes before blend_seconds")?;
    let mut edited = looks.clone();
    edited.insert_str(end, FIXTURE_LOOK_TEXT);
    std::fs::write(root.join("catalog/creep_look.ron"), edited)?;
    let catalogs =
        sim_core::catalog::RuntimeCatalogs::load_from_directory(shipped.join("catalog"))?;
    let derived = catalogs
        .units
        .factions()
        .factions()
        .find(|def| def.derived_from.is_some() && def.creep_look.is_none())
        .ok_or("a derived faction that names no look")?
        .slug
        .clone();
    let factions = std::fs::read_to_string(shipped.join("catalog/factions.ron"))?;
    let anchor = format!("slug: \"{derived}\",");
    let at = factions.find(&anchor).ok_or("the derived faction's row")?;
    let mut edited = factions.clone();
    edited.insert_str(
        at + anchor.len(),
        &format!("\n            creep_look: Some(\"{FIXTURE_LOOK}\"),"),
    );
    std::fs::write(root.join("catalog/factions.ron"), edited)?;
    Ok(())
}

/// The mean linear colour of `image` over `patch`.
fn region_colour(image: &image::RgbImage, patch: [u32; 4]) -> [f64; 3] {
    mean_linear(image, patch)
}

/// P-9's claims on the two-look child's report and pictures.
fn assert_two_looks(report: &TwoLooksReport, directory: &Path) -> TestResult {
    assert_eq!(report.layer_count, 2, "two looks, two layers");
    assert_eq!(
        report.texture_layers, 2,
        "the coverage texture has two layers"
    );
    assert_eq!(
        report.layers,
        vec![0, 1],
        "each region in its own look's layer"
    );
    let creep = image::open(directory.join("two_looks.png"))?.to_rgb8();
    let bare = image::open(directory.join("two_looks_nocreep.png"))?.to_rgb8();
    let mut shifts = Vec::new();
    for (region, &patch) in report.patches.iter().enumerate() {
        let difference = mean_difference(&creep, &bare, patch);
        assert!(
            difference >= MIN_CREEP_DIFFERENCE,
            "region {region}: creep is drawn ({difference:.2} levels)"
        );
        let (with, without) = (region_colour(&creep, patch), region_colour(&bare, patch));
        shifts.push([
            with[0] - without[0],
            with[1] - without[1],
            with[2] - without[2],
        ]);
    }
    let [shipped, fixture] = [shifts[0], shifts[1]];
    assert!(
        shipped[0] + shipped[2] > 2.0 * shipped[1],
        "the shipped look shifts toward purple: {shipped:?}"
    );
    assert!(
        2.0 * fixture[1] > fixture[0] + fixture[2],
        "the fixture look shifts toward green: {fixture:?}"
    );
    let separation = (0..3)
        .map(|c| (shipped[c] - fixture[c]).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(
        separation >= MIN_LOOK_SEPARATION,
        "the two regions are drawn differently ({separation:.4})"
    );
    let minimap = image::open(directory.join("minimap_two_looks.png"))?.to_rgb8();
    let pixel = |region: usize| {
        let [x, y] = report.minimap_pixels[region];
        let p = minimap.get_pixel(x, y).0;
        [linear(p[0]), linear(p[1]), linear(p[2])]
    };
    let (a, b) = (pixel(0), pixel(1));
    let (ta, tb) = (report.tints[0], report.tints[1]);
    let along: f64 = (0..3)
        .map(|c| (a[c] - b[c]) * f64::from(ta[c] - tb[c]))
        .sum();
    assert!(
        along > 0.0,
        "the minimap tints each region toward its own look: {a:?} {b:?} against {ta:?} {tb:?}"
    );
    Ok(())
}

/// The presentable creep town halls of two factions drawn in different look layers, lowest
/// faction first, each with its footprint and layer: found by capabilities, media and looks,
/// never by name (charter §3.3).
fn two_look_halls(
    world: &sim_core::SimWorld,
    media: &ClientMediaStatus,
    registry: &FlipbookRegistry,
    looks: &CreepLooks,
) -> Vec<LookHall> {
    let mut halls: Vec<LookHall> = Vec::new();
    let mut archetypes: Vec<_> = world.catalog.archetypes().collect();
    archetypes.sort_by_key(|arch| (arch.faction, arch.unit_type_id));
    for arch in archetypes {
        let Some(layer) = looks.layer_of(arch.faction) else {
            continue;
        };
        let sim_types::ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = arch.shape
        else {
            continue;
        };
        if arch.capabilities.creep_source.is_some()
            && arch
                .placement_excludes
                .has(sim_types::PlacementFlag::NearResources)
            && media.presentable(registry, arch.unit_type_id).is_ok()
            && halls.iter().all(|(_, _, held)| *held != layer)
        {
            halls.push((
                arch.unit_type_id,
                (u32::from(footprint_w), u32::from(footprint_h)),
                layer,
            ));
        }
    }
    assert!(
        halls.len() >= 2,
        "two presentable creep halls in two looks: {halls:?}"
    );
    halls.truncate(2);
    halls
}

/// The open site nearest the middle of the map for a hall of footprint `size`, at least
/// [`HALL_SEPARATION`] cells from `away` when given, with its row along +x open for a scout.
fn choose_site_away(
    world: &sim_core::SimWorld,
    (w, h): (u32, u32),
    away: Option<(u32, u32)>,
) -> (u32, u32) {
    let map = &world.map;
    let (mx, my) = (i64::from(map.width() / 2), i64::from(map.height() / 2));
    let far = |x: i64, y: i64| {
        away.is_none_or(|(ax, ay)| {
            (x - i64::from(ax)).abs().max((y - i64::from(ay)).abs()) >= HALL_SEPARATION
        })
    };
    let fits = |x: i64, y: i64| {
        far(x, y)
            && map
                .can_place_building(x as u32, y as u32, w as u8, h as u8)
                .is_ok()
            && (0..i64::from(h))
                .all(|dy| (0..i64::from(w)).all(|dx| open_cell(map, x + dx, y + dy)))
            && (0..=i64::from(SCOUT_OFFSET)).all(|step| open_cell(map, x + step, y + 2))
    };
    let limit = i64::from(map.width().max(map.height()));
    for radius in 0..limit {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (mx + dx, my + dy);
                if dx.abs().max(dy.abs()) == radius && x >= 0 && y >= 0 && fits(x, y) {
                    return (x as u32, y as u32);
                }
            }
        }
    }
    panic!("no open site for a town hall on the map");
}

/// Whether every cell within `reach` of `cell` has, in layer `layer`, shown and target coverage
/// `level`, and no coverage in any other layer.
fn layer_coverage_around(
    coverage: &CreepCoverage,
    layer: usize,
    cell: (i64, i64),
    reach: i64,
    level: u8,
) -> bool {
    let width = i64::from(coverage.size().x);
    let height = i64::from(coverage.size().y);
    (-reach..=reach).all(|dy| {
        (-reach..=reach).all(|dx| {
            let (x, y) = (cell.0 + dx, cell.1 + dy);
            if x < 0 || y < 0 || x >= width || y >= height {
                return false;
            }
            let index = (y * width + x) as usize;
            (0..coverage.layers()).all(|other| {
                let expected = if other == layer { level } else { 0 };
                coverage.layer_targets(other)[index] == expected
                    && coverage.layer_levels(other)[index] == expected
            })
        })
    })
}

/// Chooses, for each hall, a cell fully in its layer and in no other, open, visible, lit,
/// clear of the minimap's marks and on screen, nearest its scout, and fills the report.
fn choose_two_cells(
    staging: &mut TwoLooks,
    halls: &[LookHall],
    (world, model, coverage): (&sim_core::SimWorld, &HudModel, &CreepCoverage),
    (frame, looks): (&MinimapFrame, &CreepLooks),
    camera: (&Camera, &GlobalTransform),
) {
    let layout = frame.layout().expect("a laid out minimap");
    let width = i64::from(world.map.width());
    let distance = |a: (i64, i64), b: (i64, i64)| (a.0 - b.0).abs().max((a.1 - b.1).abs());
    for (&(sx, sy), &(_, _, layer)) in staging.sites.iter().zip(halls) {
        let scout = (i64::from(sx + SCOUT_OFFSET), i64::from(sy) + 2);
        let hall = (i64::from(sx) + 2, i64::from(sy) + 2);
        let mut candidates: Vec<(i64, i64)> = (0..i64::from(world.map.height()))
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .collect();
        candidates.sort_by_key(|cell| (distance(*cell, scout), cell.1, cell.0));
        let cell = candidates
            .into_iter()
            .find(|&(x, y)| {
                open_cell(&world.map, x, y)
                    && distance((x, y), scout) >= MARK_CLEARANCE
                    && distance((x, y), hall) >= SHADOW_CLEARANCE
                    && layer_coverage_around(coverage, layer, (x, y), 1, FULL_COVERAGE)
                    && state_of(model, x, y) == Some(VisibilityState::Visible)
                    && on_screen(camera.0, cell_patch(world, camera, (x as u32, y as u32)))
            })
            .unwrap_or_else(|| panic!("no cell of layer {layer} in view"));
        let cell = (cell.0 as u32, cell.1 as u32);
        staging.report.cells.push([cell.0, cell.1]);
        staging.report.patches.push(cell_patch(world, camera, cell));
        let pixel = layout.to_minimap(centre(cell));
        staging
            .report
            .minimap_pixels
            .push([pixel.x as u32, pixel.y as u32]);
        staging
            .report
            .tints
            .push(looks.layers()[layer].look.minimap_tint());
        staging.report.layers.push(layer as u32);
    }
    staging.report.layer_count = looks.layer_count();
}

/// Advances the two-look child by one frame: sets both halls and their scouts down, waits for
/// both creeps to be known and settled, then shoots the scene with creep and without.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system with one declared parameter per dependency"
)]
fn stage_two_looks(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, TwoLooks>,
    mut inputs: Inputs<'_, '_>,
    mut exit: EventWriter<'_, AppExit>,
    mut halls: Local<'_, Vec<LookHall>>,
) {
    if !inputs.session.is_ready() {
        return;
    }
    let settling = inputs.field.as_deref().is_some_and(FogField::is_fading)
        || inputs.coverage.is_blending()
        || !shot_ready::ready(&inputs.readiness);
    let tick = published_tick(&inputs.session);
    let Ok((camera, camera_transform, mut rts)) = inputs.cameras.get_single_mut() else {
        return;
    };
    let staging = staging.as_mut();
    staging.phase = match staging.phase {
        TwoPhase::Boot if tick < 2 => TwoPhase::Boot,
        TwoPhase::Boot => {
            let looks = inputs.looks.as_deref().expect("the creep looks").clone();
            let world = inputs
                .session
                .world_mut()
                .expect("a ready session has a world");
            *halls = two_look_halls(world, &inputs.media, &inputs.registry, &looks);
            let first = choose_site_away(world, halls[0].1, None);
            let second = choose_site_away(world, halls[1].1, Some(first));
            staging.sites = vec![first, second];
            for (&(kind, _, _), &(x, y)) in halls.iter().zip(&staging.sites) {
                world
                    .spawn_structure(kind, LOCAL_PLAYER, x, y)
                    .expect("the chosen site is open");
                spawn_scout(world, x + SCOUT_OFFSET, y + 2);
            }
            let middle = (centre(first) + centre(second)) * 0.5;
            rts.target = middle + Vec2::new(SCOUT_OFFSET as f32 * 0.5, 2.0);
            rts.distance = TWO_LOOKS_DISTANCE;
            inputs.lab.battle_paused = false;
            TwoPhase::Waiting
        }
        TwoPhase::Waiting => {
            // Both halls' own creep, beside their footprints, is known in its own layer.
            let width = inputs.coverage.size().x as usize;
            let known = staging
                .sites
                .iter()
                .zip(halls.iter())
                .all(|(&(sx, sy), hall)| {
                    let beside = (sy as usize + 2) * width + sx as usize + 6;
                    inputs.coverage.layer_targets(hall.2).get(beside) == Some(&FULL_COVERAGE)
                });
            if known && tick > 4 {
                inputs.lab.battle_paused = true;
                TwoPhase::Settling { frames: 0 }
            } else {
                TwoPhase::Waiting
            }
        }
        TwoPhase::Settling { frames }
            if frames < SETTLE_FRAMES + STILL_CAMERA_FRAMES || settling =>
        {
            TwoPhase::Settling {
                frames: if settling { 0 } else { frames + 1 },
            }
        }
        TwoPhase::Settling { .. } => {
            let shot = usize::from(inputs.terrain.overlay_flags & OVERLAY_FLAG_CREEP == 0);
            if shot == 0 {
                choose_two_cells(
                    staging,
                    &halls,
                    (
                        inputs.session.world().expect("a ready session has a world"),
                        &inputs.model,
                        &inputs.coverage,
                    ),
                    (
                        inputs.frame.as_deref().expect("the minimap exists"),
                        inputs.looks.as_deref().expect("the creep looks"),
                    ),
                    (camera, camera_transform),
                );
            }
            let minimap = (shot == 0)
                .then(|| {
                    inputs
                        .frame
                        .as_deref()
                        .and_then(MinimapFrame::image)
                        .cloned()
                })
                .flatten();
            let side = inputs.frame.as_deref().map_or(0, MinimapFrame::side_px);
            capture_two(
                &mut commands,
                &staging.directory,
                shot,
                minimap.map(|m| (m, side)),
            );
            TwoPhase::Capturing { shot }
        }
        TwoPhase::Capturing { shot } => TwoPhase::Capturing { shot },
        TwoPhase::Captured { shot: 0 } => {
            inputs.terrain.overlay_flags &= !OVERLAY_FLAG_CREEP;
            TwoPhase::Settling { frames: 0 }
        }
        TwoPhase::Captured { .. } => {
            staging.report.texture_layers = inputs.evidence.layers();
            let text = ron::to_string(&staging.report).expect("plain data");
            std::fs::write(staging.directory.join(TWO_LOOKS_REPORT), text)
                .expect("the parent's directory is writable");
            exit.send(AppExit::Success);
            TwoPhase::Done
        }
        TwoPhase::Done => TwoPhase::Done,
    };
}

/// Requests two-look shot `shot`, then the minimap's readback if `minimap` names its image and
/// side; the observers mark the shot captured.
fn capture_two(
    commands: &mut Commands<'_, '_>,
    directory: &Path,
    shot: usize,
    minimap: Option<(Handle<Image>, u32)>,
) {
    let path = directory.join(format!("{}.png", TWO_SHOTS[shot]));
    let minimap_path = directory.join(format!("minimap_{}.png", TWO_SHOTS[shot]));
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>,
              mut commands: Commands<'_, '_>,
              mut staging: ResMut<'_, TwoLooks>| {
            trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8()
                .save(&path)
                .expect("a screenshot must be written");
            let Some((image, side)) = minimap.clone() else {
                staging.phase = TwoPhase::Captured { shot };
                return;
            };
            let minimap_path = minimap_path.clone();
            commands.spawn(Readback::texture(image)).observe(
                move |trigger: Trigger<'_, ReadbackComplete>,
                      mut commands: Commands<'_, '_>,
                      mut staging: ResMut<'_, TwoLooks>| {
                    if staging.phase != (TwoPhase::Capturing { shot }) {
                        return;
                    }
                    let stride = (side * 4).div_ceil(256) * 256;
                    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
                    for row in 0..side {
                        let start = (row * stride) as usize;
                        pixels.extend_from_slice(
                            &trigger.event().0[start..start + (side * 4) as usize],
                        );
                    }
                    image::RgbaImage::from_raw(side, side, pixels)
                        .expect("the readback holds side × side pixels")
                        .save(&minimap_path)
                        .expect("the minimap is written");
                    commands.entity(trigger.entity()).despawn();
                    staging.phase = TwoPhase::Captured { shot };
                },
            );
        },
    );
}

/// The child of [`two_factions_creep_draws_in_two_looks`].
#[test]
#[ignore = "launched by the test above on a virtual display"]
fn creep_two_looks_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    let scenario = std::env::var(CHILD_SCENARIO_VAR).expect("the parent names a scenario");
    assert!(
        std::env::var_os(TWO_LOOKS_VAR).is_some(),
        "launched by the parent"
    );
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        scenario.as_ref(),
    )
    .expect("the assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(TwoLooks {
        directory: Path::new(&directory).to_path_buf(),
        ..TwoLooks::default()
    })
    .add_systems(Update, stage_two_looks.in_set(BattleSet::Present));
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}
