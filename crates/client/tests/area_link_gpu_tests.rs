//! Area and tether looks on a real GPU (plan `2026-11-09-effect-visualization` WP10).
//!
//! # Responsibility
//! Proves the WP10 looks all the way to pixels in the production client playing the shipped
//! skirmish. One child stages, on open ground the player sees:
//! - **Areas**: one of the player's units casts the shipped area spells whose casters' blocks
//!   name a look (a storm and a cloud) through the simulation's own cast order; with the
//!   battle paused while both areas are published, the child pictures them whole, with only
//!   their `Critical` layers and with no effect layer, and samples rays out of each area's
//!   centre on the ground. The parent checks the plan's "area edge at `AreaRadius` ±2 px": along
//!   every ray the outermost pixel the `Critical` layers change lies within
//!   [`EDGE_TOLERANCE_PX`] of the projected radius.
//! - **A tether**: the unit casts the shipped tether spell on an enemy; while the tether is
//!   published, the child pictures it whole, with its `Critical` layer only and with no effect
//!   layer. The parent checks "tether
//!   ends on both bubbles ±2 px": along the line between the two bodies, the pixels the tether
//!   changes run from each bubble's surface point to within [`EDGE_TOLERANCE_PX`].
//! - **Fog**: an enemy caster standing in the fog opens a storm across the edge of the viewer's
//!   sight and pulls a unit of its own, deeper in the fog, with its tether. The parent checks
//!   that the storm's `Critical` layers change no pixel of ground the viewer does not see and do
//!   change the ground it sees, and the child that no tether look is held (both ends hidden).
//!   The cut fades out on the seen side (note N-2 of plan `2026-12-02-small-fixes-round`,
//!   B-132): the look's change of the floor, averaged along the cut, steps by at most
//!   [`CUT_STEP_LEVELS`] between neighbouring pixels across it, from before the cut to the end
//!   of its fade (B-329: past the fade the steps are the look's own texture, not the cut).
//! - **Sequences** (evidence only): the looks cast again and pictured every other frame at the
//!   default zoom, assembled by the parent into contact sheets.
//!
//! - **Fungal Growth** (plan WP11, F1): a third child casts the shipped missile spell on enemies
//!   in sight and, from an enemy in the fog, at the edge of the viewer's sight, and pictures
//!   every frame; [`fungal_growth_flies_lands_and_afflicts`] checks the missile looks, the
//!   impacts and the affliction. Once the viewer's impact is [`IMPACT_AGE`] old the child stops
//!   `Time<Virtual>` and pictures it with its `Critical` layers only and with no effect layer;
//!   the parent fits the `Critical` ring's centre from rays out of the aimed point and checks
//!   it lies within [`IMPACT_CENTRE_TOLERANCE_PX`] of the projected aimed point (plan
//!   `2026-11-17-effect-snapshot-identity` WP6, B-124: the impact is laid where the simulation
//!   ran it, no longer up to half a step off).
//!
//! With `SPACE_SCUFFLE_AREA_EVIDENCE_DIR` set, the parent copies its pictures and sheets there.
//!
//! # How it fits
//! The child re-executes this test binary through `support/gpu_run.rs` (charter §7, C21), as
//! `status_gpu_tests.rs` does. The casters are chosen by catalog properties (presentation blocks
//! naming abilities, media), never by name (C5): the shipped casters have no media, so a
//! presentable unit gets copies of their abilities and blocks in the test world's catalog only.
//!
//! # Invariants verified
//! - The staging published what it claims (the areas, the tether, their owners).
//! - Each world change is published by a tick before the clock stops for its shot.
//! - Each measured shot pictures the looks at a fixed age: `Time<Virtual>` runs
//!   [`SETTLE_SECONDS`] after the battle pauses (or the shot's layers change), then stops while
//!   the GPU goes idle and the picture is written (B-329).
//! - The staging starts only once the scene can be drawn whole: no pipeline compiling and every
//!   map sprite loaded (`support/shot_ready.rs`, B-262). The Fungal Growth sequence compares
//!   every frame with its first, so a first frame drawn without a layer whose pipeline was
//!   still compiling changed every ground sample against the later ones (CI 2026-12-09 to
//!   2026-12-15, evidence `2026-12-16-b262-ci-failures.md`).

#![allow(
    clippy::single_match_else,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::type_complexity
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
#[path = "support/gpu_run.rs"]
mod gpu_run;
#[path = "support/shot_ready.rs"]
mod shot_ready;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use battle_harness::{assets, presentable, sim_position};
use shot_ready::{ShotReadiness, IDLE_FRAMES};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::time::TimeUpdateStrategy;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::BattleSession;
use client::battle_pipeline::BattleSet;
use client::effects::areas::AreaLooks;
use client::effects::catalog::schema::Priority;
use client::effects::catalog::{EffectCatalog, UnitEffectTables};
use client::effects::lab::LabRenderIdle;
use client::effects::runtime::EffectRuntime;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::{ClientMode, LabState, RtsCamera};
use serde::{Deserialize, Serialize};
use sim_core::SimWorld;
use sim_map::CellFlags;
use sim_types::{
    AbilityTargetKind, EntityId, MoverType, PlayerId, SimScalar, UnitOrder, UnitTypeId,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable naming the directory the child writes to.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_AREA_CHILD_OUT";
/// Environment variable naming a directory the parent copies its pictures to.
const EVIDENCE_VAR: &str = "SPACE_SCUFFLE_AREA_EVIDENCE_DIR";
/// Frame cap that makes the media policy strict. The GPU run's own deadline ends a stuck child.
const CHILD_FRAME_LIMIT: u64 = 100_000;
/// File the child writes its report to.
const REPORT_FILE: &str = "report.ron";
/// The viewer: the skirmish's first seat.
const VIEWER: PlayerId = PlayerId(0);
/// The other side.
const ENEMY: PlayerId = PlayerId(1);
/// Frames the camera's look height must hold still before the staging starts.
const STILL_CAMERA_FRAMES: u32 = 3;
/// Rendered frames, at least, between stopping `Time<Virtual>` and a capture.
const SETTLE_FRAMES: u32 = 3;
/// Seconds of `Time<Virtual>` between a paused battle (or a shot's change of layers) and its
/// capture: every held layer is in. The clock then stops, so each shot pictures the looks at
/// the same age however many frames the GPU takes to go idle (B-329).
const SETTLE_SECONDS: f64 = 0.6;
/// Presentation time each frame advances: one simulation tick.
const FRAME_STEP: Duration = Duration::from_millis(40);
/// Ticks a staged cast may take to publish what it opens.
const CAST_TIMEOUT_TICKS: u32 = 200;
/// Distances from the camera's target, in world units, at which spots are sought.
const SPOT_DISTANCES: [f32; 15] = [
    4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 3.5, 4.5, 5.5, 6.5, 7.5, 10.0, 11.0, 12.0, 13.0,
];
/// Clearance around a spot from any unit, structure or node, world units.
const SPOT_CLEARANCE: f32 = 3.4;
/// Window pixels a spot keeps from the window's sides and top.
const SCREEN_MARGIN: f32 = 140.0;
/// Share of the window's height above which a spot lies (the HUD is below).
const SCREEN_BOTTOM_SHARE: f32 = 0.68;
/// Channel change, 0 to 255, at which a pixel counts as changed.
const CHANGE_LEVEL: u8 = 8;
/// The plan's tolerance on an area's edge and a tether's ends, window pixels.
const EDGE_TOLERANCE_PX: f32 = 2.0;
/// Rays sampled out of an area's centre.
const RAYS: usize = 32;
/// Samples along a ray, from [`RAY_FROM`] to [`RAY_TO`] radii.
const RAY_SAMPLES: usize = 91;
/// Nearest sample of a ray, in radii.
const RAY_FROM: f32 = 0.5;
/// Farthest sample of a ray, in radii.
const RAY_TO: f32 = 1.4;
/// World units a ground sample keeps from a cell boundary of the fog to count as seen or unseen.
const FOG_MARGIN: f32 = 0.25;
/// World units round a spot that must be walkable ground (beyond the largest area's radius and
/// the rays' reach over the smaller ones).
const GROUND_REACH: f32 = 2.6;
/// Seconds of the evidence sequences, from the casts.
const SEQUENCE_SECONDS: f64 = 6.2;
/// Seconds of an area's coming in pictured every frame, from its publication (V1-1).
const COME_IN_SECONDS: f64 = 0.4;
/// Seconds before an area's end from which it is pictured every frame (V1-1).
const BEFORE_END_SECONDS: f64 = 0.2;
/// Seconds after an area's or the tether's end it is still pictured every frame (V1-1).
const AFTER_END_SECONDS: f64 = 0.5;
/// Frame of the sequence at which the whole window is pictured with every unit in the areas
/// (V1-2), 2.0 s after the casts.
const CROWD_FRAME: u32 = 50;
/// Frames between two whole-window pictures of the battle sheet.
const BATTLE_EVERY: u32 = 20;
/// Units of each side staged in each area of the evidence sequences (V1-2).
const CROWD_PER_SIDE: usize = 4;
/// Pixels of a 2x crop of the crowd picture round each area.
const CROWD_CROP: [u32; 2] = [200, 150];
/// Least median luminance change, in levels, of the band just inside an area's projected
/// radius against the bare floor (WP10 review 1, E1-5 (a)).
const EDGE_CONTRAST: f32 = 32.0;
/// Window pixels outside an area's projected radius beyond which its whole look changes no
/// pixel along the near half's rays (E1-5 (b)).
const OUTSIDE_SPILL_PX: f32 = 4.0;
/// Radii out to which E1-5 (b) seeks spill: beyond lie the staged units at
/// [`SPOT_CLEARANCE`] and their shadows.
const SPILL_REACH: f32 = 1.2;
/// Levels by which the median luminance an area's look adds to the floor at 0.92 R and 0.97 R
/// may exceed what it adds at 0.5 R (WP10 review 2, A2-1).
const RIM_ALLOWANCE: f32 = 4.0;
/// Least ratio of the grip's visible width at the victim to the tongue's median width
/// (A2-2 (c)).
const GRIP_WIDTH_RATIO: f32 = 1.8;
/// Levels per channel by which the tongue's colour 1 px inside its edge may lie outside the
/// brief's range from sRGB (45, 12, 12) to (95, 30, 28) (A2-2 (b)).
const TONGUE_EDGE_TOLERANCE: u8 = 25;
/// World units from the second caster's centre to the far victim's: Abduct's range of 9 from
/// edge to edge, less a margin (A3-1 (b)).
const FAR_RANGE: f32 = 9.2;
/// Frames after its publication at which the full-range tether is pictured (it comes in over
/// 0.1 s).
const FAR_SETTLE_FRAMES: u32 = 4;
/// Frames between the tether shot and the later one: 80 ms at the 40 ms step (A3-1 (c)).
const LATER_FRAMES: u32 = 2;
/// Least ratio of the widest to the narrowest tongue over its middle half (A3-1 (c)).
const BULGE_RATIO: f32 = 1.6;
/// Least travel of the bulges towards the caster over 80 ms, window pixels (A3-1 (c)).
const BULGE_TRAVEL_PX: f32 = 2.0;
/// Band, in window pixels, just inside the projected radius for E1-5 (a).
const EDGE_BAND_PX: f32 = 3.0;
/// Unchanged ray samples (0.01 radii each) bridged inside an area's footprint.
const EDGE_GAP: usize = 4;
/// Window pixels of a sequence's crop round its subject.
const CROP: [u32; 2] = [360, 260];

/// The shots of the child, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Shot {
    Areas,
    AreasCritical,
    AreasBare,
    Tether,
    /// The tether two frames (80 ms) after [`Shot::Tether`], for its bulges' travel (A3-1 (c)).
    TetherLater,
    TetherCritical,
    TetherBare,
    Fog,
    FogCritical,
    FogBare,
}

impl Shot {
    fn file(self) -> String {
        format!("shot_{self:?}.png").to_lowercase()
    }
}

/// One area as pictured: its rays' projected samples.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AreaShot {
    /// The look's effect name, from the caster's block.
    look: String,
    /// Owner.
    owner: u8,
    /// Ground centre, world `x, y`, and radius.
    centre: [f32; 2],
    radius: f32,
    /// Per ray, the window pixel of each sample from [`RAY_FROM`] to [`RAY_TO`] radii.
    rays: Vec<Vec<[f32; 2]>>,
    /// Per ground sample of the disc: its window pixel and whether the viewer sees it (`None`
    /// within [`FOG_MARGIN`] of a fog boundary).
    ground: Vec<([f32; 2], Option<bool>)>,
    /// Window pixel of the centre.
    centre_px: [f32; 2],
}

/// The tether as pictured.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TetherShot {
    /// Window pixels of the two bodies' centres.
    from_centre: [f32; 2],
    to_centre: [f32; 2],
    /// Window pixels of the tether's two ends (each body's surface point facing the other).
    from_end: [f32; 2],
    to_end: [f32; 2],
}

/// What the child reports.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Report {
    areas: Vec<AreaShot>,
    tether: Option<TetherShot>,
    /// The enemy's storm across the fog edge.
    fog_area: Option<AreaShot>,
    /// Looks held while the enemy's tether (its caster in fog) was published: `(areas, links)`.
    fog_held: (usize, usize),
    /// The viewer's own tethers published at the fog shot (both ends shown, so held).
    fog_own_links: usize,
    /// Links the snapshot published at the fog shot.
    fog_links: usize,
    /// Sequence pictures written: `(look, files)`.
    sequences: Vec<(String, Vec<String>)>,
    /// The fog shot's unseen cells on the map near the enemy area, as `(column, row)` and
    /// window-pixel quads (V1-3 overlay; WP10 review 2, V2-1).
    fog_cells: Vec<([i32; 2], [[f32; 2]; 4])>,
    /// The enemy area's true circle in window pixels, and the cut's line across it (V2-1).
    fog_circle: Vec<[f32; 2]>,
    /// The cut's line across the enemy area, window pixels, if it is seen in part.
    fog_cut: Option<[[f32; 2]; 2]>,
    /// Paths across the cut of the enemy area, window pixels from [`CUT_PROFILE_BEFORE`]
    /// world units on the unseen side of the cut to [`CUT_PROFILE_PAST_FADE`] past the end of
    /// its fade on the seen side,
    /// each within [`CUT_PROFILE_SHARE`] of the radius of the centre (note N-2 of plan
    /// `2026-12-02-small-fixes-round`, B-132).
    #[serde(default)]
    fog_cut_profiles: Vec<[[f32; 2]; 2]>,
    /// Whether the fog edge chosen runs along a change of ground level (a cliff, V1-3).
    fog_cliff: bool,
    /// Window pixels of the areas' centres in the crowd picture (V1-2).
    crowd: Vec<[f32; 2]>,
    /// Seconds of `Time<Virtual>` at the tether shot and at the later one (A3-1 (c)).
    tether_times: [f64; 2],
    /// The full-range tether's window-pixel ends, if the evidence child staged it (A3-1 (b)).
    tether_far: Option<[[f32; 2]; 2]>,
    /// Where the evidence child put the full-range victim, map `x, y`, if it found a place.
    far_place: Option<[f32; 2]>,
    /// The Fungal Growth child (plan WP11, F1), per frame: seconds since the casts, missile
    /// looks held, missile impacts laid so far, and named status looks (`defaults.status_by_name`) held so far.
    #[serde(default)]
    fungal: Vec<(f32, usize, u32, u32)>,
    /// Where the enemy's missile was aimed at the edge of the viewer's sight, map `x, y`.
    #[serde(default)]
    fungal_fog_edge: Option<[f32; 2]>,
    /// The staged viewer casters' sight that the fog edge was kept clear of (plan
    /// `2026-11-20-resource-footprints` Amendment 4): per caster, the segment it may stand on
    /// (map `x, y`, from its place towards its target) and its sight radius in world units.
    #[serde(default)]
    fungal_sight: Vec<([f32; 2], [f32; 2], f32)>,
    /// Ground samples round the enemy's missile's target (review 1, E1-3): window pixel and
    /// whether the viewer sees the ground there (`None` within [`FOG_MARGIN`] of a fog cell
    /// edge).
    #[serde(default)]
    fungal_fog_ground: Vec<([f32; 2], Option<bool>)>,
    /// Window pixel of the top left corner of the `fungal_fog` crops.
    #[serde(default)]
    fungal_fog_crop: Option<[u32; 2]>,
    /// The viewer's Fungal Growth impact, pictured with the clock stopped (plan
    /// `2026-11-17-effect-snapshot-identity` WP6, B-124).
    #[serde(default)]
    fungal_impact: Option<ImpactShot>,
    /// The Fungal Growth child (plan `2026-11-17-effect-snapshot-identity` WP5, B-122), per
    /// frame: seconds since the casts and, per victim (the viewer's Fungal Growth victims, then
    /// the storm stand-in's), the shell its bubble material draws.
    #[serde(default)]
    victim_shells: Vec<(f32, Vec<VictimShell>)>,
    /// The rim colour and strength of the look the vocabulary names for Fungal Growth's status.
    #[serde(default)]
    named_rim: [f32; 4],
}

/// One victim's bubble in one frame of the Fungal Growth child (WP5).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct VictimShell {
    /// Whether it is one of the viewer's Fungal Growth victims (else a storm stand-in's).
    fungal: bool,
    /// Whether the presented frame publishes a status on it the vocabulary names a look for.
    named: bool,
    /// Whether the presented frame publishes any catalog status on it.
    any_status: bool,
    /// Its bubble material's shell rim, colour and strength.
    rim: [f32; 4],
    /// Named looks its stance track holds.
    held: usize,
}

/// The viewer's Fungal Growth impact as pictured (WP6): its `Critical` ring against no effect
/// layer, sampled along rays out of the aimed point on the ground.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ImpactShot {
    /// The aimed point, map `x, y`, and its window pixel.
    aimed: [f32; 2],
    aimed_px: [f32; 2],
    /// The impact's `AreaRadius`, world units, and its age at the shots, seconds.
    radius: f32,
    age: f32,
    /// Where the impact was laid (its anchor), map `x, y`.
    anchor: [f32; 2],
    /// Window pixels per world unit along the map's `x` and `y` at the aimed point.
    axes_px: [[f32; 2]; 2],
    /// Per ray, the window pixel of each sample from [`IMPACT_RAY_FROM`] to [`RAY_TO`] radii.
    rays: Vec<Vec<[f32; 2]>>,
}

/// How the effect layers are drawn for a shot.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
struct EffectView {
    /// No effect layer is drawn.
    bare: bool,
}

/// Clears the frame's effect instances for a bare shot.
fn apply_effect_view(view: Res<'_, EffectView>, runtime: Option<ResMut<'_, EffectRuntime>>) {
    let Some(mut runtime) = runtime else {
        return;
    };
    if view.bare {
        runtime.frame.sorted.clear();
        runtime.frame.draw_decals = false;
        runtime.frame.distortions.clear();
        runtime.frame.lights.clear();
    }
}

/// What the child is doing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    #[default]
    Boot,
    Booting {
        still: u32,
        height: f32,
    },
    /// Casts were ordered for stage `stage` at tick `since`; waiting for their publication.
    Casting {
        stage: usize,
        since: u32,
    },
    /// The clock is stopped since `at` for shot `shot`.
    Settling {
        shot: usize,
        frames: u32,
        at: f64,
    },
    Capturing,
    /// Evidence sequence: `frame` frames since the casts.
    Sequence {
        frame: u32,
        since: f64,
    },
    /// The Fungal Growth child's impact pictured with `Time<Virtual>` stopped (WP6): its
    /// `Critical` layers (`bare` false), then no effect layer, each after `frames` frames.
    ImpactShot {
        bare: bool,
        frames: u32,
    },
    /// Waiting for an impact shot to be written.
    ImpactCapturing,
    Draining,
    Done,
}

/// The stages: what is cast, and which shots are then taken.
const STAGES: [&[Shot]; 3] = [
    &[Shot::Areas, Shot::AreasCritical, Shot::AreasBare],
    &[
        Shot::Tether,
        Shot::TetherLater,
        Shot::TetherCritical,
        Shot::TetherBare,
    ],
    &[Shot::Fog, Shot::FogCritical, Shot::FogBare],
];

/// The child's staging.
#[derive(Resource, Default)]
struct Staging {
    directory: PathBuf,
    phase: Phase,
    /// The ability index, on the caster type, of each look: `(look, index, target kind)`.
    abilities: Vec<(String, u8, AbilityTargetKind)>,
    caster_type: Option<UnitTypeId>,
    caster: Option<EntityId>,
    victim: Option<EntityId>,
    spots: Vec<Vec2>,
    /// The fog stage: edge point, the enemy caster's place, the viewer's victim's place.
    fog: Option<(Vec2, Vec2, Vec2)>,
    enemy_caster: Option<EntityId>,
    outstanding: Arc<AtomicU32>,
    report: Report,
    /// The evidence child: the casts at once, pictured as sequences, no measured shots.
    sequence_only: bool,
    /// A second caster of the evidence child, for a storm overlapping the first (V1-2).
    second_caster: Option<EntityId>,
    /// An enemy at Abduct's full range from the second caster, which it pulls (A3-1 (b)).
    far_victim: Option<EntityId>,
    /// The sequence frame the full-range tether was first published on.
    far_first: Option<u32>,
    /// What the evidence child pictures, by published area or tether.
    watches: Vec<Watch>,
    /// The Fungal Growth child (plan WP11, F1): a missile ability cast by the viewer on enemies
    /// and by an enemy out of the fog, pictured every frame.
    fungal: bool,
    /// The Fungal Growth child's fog edge, where the enemy's missile lands.
    fungal_edge: Option<Vec2>,
    /// The viewer's Fungal Growth victims and the storm stand-in's victims (WP5).
    fungal_victims: Vec<EntityId>,
    storm_victims: Vec<EntityId>,
    /// The Fungal Growth child's sequence frame and start, kept while its impact is pictured
    /// with the clock stopped (WP6).
    resume: Option<(u32, f64)>,
    /// The shipped `fog_cut_feather` (`effects.ron`, world units), read from the effect
    /// vocabulary once it is loaded: the fade an enemy area's fog cut runs over (N-2).
    fog_cut_feather: Option<f32>,
}

/// An area or the tether the evidence child pictures (V1-1).
#[derive(Debug, Clone, Default)]
struct Watch {
    /// Name of its sheets: the look and a count, or `tether`.
    key: String,
    /// The area's id; `None` for the tether.
    id: Option<u32>,
    /// Where it stands, map `x, y`.
    at: Vec2,
    /// When it was first published, seconds of `Time<Virtual>`.
    first: f64,
    /// When it entered its last [`BEFORE_END_SECONDS`].
    ending: Option<f64>,
    /// When it was no longer published.
    gone: Option<f64>,
}

/// Whether the ground round `point` is open and walkable: every cell centre within 2 world
/// units and every point of the circle of [`GROUND_REACH`] round it, so an area of up to 2.25
/// world units centred there lies on the ground.
fn open(world: &SimWorld, point: Vec2) -> bool {
    let map = &world.map;
    let walkable = |probe: Vec2| {
        map.world_to_cell(sim_position(probe))
            .ok()
            .and_then(|(cx, cy)| map.cell(cx, cy).ok())
            .is_some_and(|cell| {
                cell.flags.contains(CellFlags::GROUND_PATHABLE)
                    && !cell
                        .flags
                        .intersects(CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF)
            })
    };
    let rim = (0..16).all(|step| {
        walkable(
            point + Vec2::from_angle(step as f32 * std::f32::consts::TAU / 16.0) * GROUND_REACH,
        )
    });
    open_cells(world, point) && rim
}

/// Whether the 5 by 5 cells around `point` are open, walkable ground (a unit's place).
fn open_cells(world: &SimWorld, point: Vec2) -> bool {
    let map = &world.map;
    (-2..=2).all(|x: i32| {
        (-2..=2).all(|y: i32| {
            map.world_to_cell(sim_position(point + Vec2::new(x as f32, y as f32)))
                .ok()
                .and_then(|(cx, cy)| map.cell(cx, cy).ok())
                .is_some_and(|cell| {
                    cell.flags.contains(CellFlags::GROUND_PATHABLE)
                        && !cell.flags.intersects(
                            CellFlags::OCCUPIED_BY_STRUCTURE | CellFlags::UNPASSABLE_CLIFF,
                        )
                })
        })
    })
}

/// World units round the fog stage's edge point that lie on the map, so the overlay's cells and
/// the whole area are on it (WP10 review 2, V2-1).
const FOG_ON_MAP: f32 = 6.0;

/// Whether the square of half side `margin` round `point` lies on `world`'s map.
fn on_map(world: &SimWorld, point: Vec2, margin: f32) -> bool {
    let (width, height) = (world.map.width() as f32, world.map.height() as f32);
    point.x - margin >= 0.0
        && point.y - margin >= 0.0
        && point.x + margin < width
        && point.y + margin < height
}

/// Whether `point` is clear of every unit and node by [`SPOT_CLEARANCE`].
fn clear(world: &SimWorld, point: Vec2) -> bool {
    let units = world.entities.values().all(|unit| {
        Vec2::new(unit.position.x.to_f32(), unit.position.y.to_f32()).distance(point)
            > SPOT_CLEARANCE
    });
    let nodes = world.map.resources().iter().all(|node| {
        Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32()).distance(point) > SPOT_CLEARANCE
    });
    units && nodes
}

/// A test of whether a ground point lies in the window's open part, seen through `camera`.
fn on_screen<'a>(
    world: &'a SimWorld,
    camera: (&'a Camera, &'a GlobalTransform),
) -> impl Fn(Vec2) -> bool + 'a {
    let (camera, transform) = camera;
    let window = camera
        .physical_viewport_rect()
        .map_or(Vec2::new(1280.0, 720.0), |rect| rect.max.as_vec2());
    move |point: Vec2| {
        let ground = Vec3::new(
            point.x,
            world.map.terrain_altitude_at(sim_position(point)),
            point.y,
        );
        camera.world_to_viewport(transform, ground).is_ok_and(|at| {
            at.x > SCREEN_MARGIN
                && at.x < window.x - SCREEN_MARGIN
                && at.y > SCREEN_MARGIN
                && at.y < window.y * SCREEN_BOTTOM_SHARE
        })
    }
}

/// Points round `around`, nearest first.
fn candidates(around: Vec2) -> impl Iterator<Item = Vec2> {
    SPOT_DISTANCES.iter().flat_map(move |distance| {
        (0..24).map(move |step| {
            around + Vec2::from_angle(step as f32 * std::f32::consts::TAU / 24.0) * *distance
        })
    })
}

/// `count` spots of open ground in sight near `around`, clear and `apart` from each other: the
/// first such set in candidate order, found by a depth-first search over the candidates (plan
/// `2026-11-20-resource-footprints`: the base's corner geyser takes ground the greedy first
/// choice used to leave, so the first fitting point is not always part of a full set).
fn find_spots(
    world: &SimWorld,
    fog: &BattleFog,
    around: Vec2,
    count: usize,
    apart: f32,
    visible: impl Fn(Vec2) -> bool,
) -> Vec<Vec2> {
    // Each candidate, whether it may take an area (open round its rim) and a unit (open cells).
    let usable: Vec<(Vec2, bool)> = candidates(around)
        .filter(|&point| {
            open_cells(world, point)
                && clear(world, point)
                && fog.sees(point.x, point.y)
                && visible(point)
        })
        .map(|point| (point, open(world, point)))
        .collect();
    let mut spots: Vec<Vec2> = Vec::new();
    let found = extend_spots(&usable, 0, count, apart, &mut spots);
    assert!(found, "the start area has open ground in sight: {spots:?}");
    spots
}

/// Extends `spots` to `count` from `usable[from..]`, in order, backtracking; the first two spots
/// take the areas and need open ground round their rim.
fn extend_spots(
    usable: &[(Vec2, bool)],
    from: usize,
    count: usize,
    apart: f32,
    spots: &mut Vec<Vec2>,
) -> bool {
    if spots.len() == count {
        return true;
    }
    for index in from..usable.len() {
        let (point, rim) = usable[index];
        if (spots.len() < 2 && !rim) || spots.iter().any(|spot| spot.distance(point) <= apart) {
            continue;
        }
        spots.push(point);
        if extend_spots(usable, index + 1, count, apart, spots) {
            return true;
        }
        spots.pop();
    }
    false
}

/// A point at the edge of the viewer's sight on screen, with a place for an enemy caster in the
/// fog behind it and a place for the caster's own victim deeper in the fog: `(edge, caster,
/// victim)`. Sought once the viewer's staged units stand, so their sight is in the fog.
fn find_fog_edge(
    world: &SimWorld,
    fog: &BattleFog,
    around: Vec2,
    cliff: bool,
    visible: impl Fn(Vec2) -> bool,
) -> Option<(Vec2, Vec2, Vec2)> {
    fog_edges(world, fog, around, cliff, visible).next()
}

/// Every place [`find_fog_edge`] accepts, one per direction from `around`, in its order.
fn fog_edges<'a>(
    world: &'a SimWorld,
    fog: &'a BattleFog,
    around: Vec2,
    cliff: bool,
    visible: impl Fn(Vec2) -> bool + 'a,
) -> impl Iterator<Item = (Vec2, Vec2, Vec2)> + 'a {
    (0..48).filter_map(move |step| {
        let direction = Vec2::from_angle(step as f32 * std::f32::consts::TAU / 48.0);
        let mut previous = around;
        for distance in (4..60).map(|half| half as f32 * 0.5) {
            let point = around + direction * distance;
            if fog.sees(point.x, point.y) {
                previous = point;
                continue;
            }
            // `previous` is the last seen point before the fog along this direction.
            let edge = previous;
            let unseen_open =
                |place: &Vec2| open_cells(world, *place) && !fog.sees(place.x, place.y);
            let caster = (8..16)
                .map(|k| edge + direction * k as f32 * 0.5)
                .find(unseen_open)?;
            let victim = caster + direction * 2.5;
            let ok = visible(edge)
                && visible(edge + direction * 1.5)
                && open(world, edge)
                && unseen_open(&victim)
                && clear(world, edge)
                && on_map(world, edge, FOG_ON_MAP)
                && (!cliff || {
                    let level = |at: Vec2| world.map.terrain_altitude_at(sim_position(at));
                    (level(edge) - level(edge + direction * 1.5)).abs() > 0.3
                });
            return ok.then_some((edge, caster, victim));
        }
        None
    })
}

/// The tick of the published snapshot.
fn published_tick(session: &BattleSession) -> u32 {
    session.published().map_or(0, |published| published.tick)
}

/// The area and tether looks this test stages and measures (plan
/// `2026-11-09-effect-visualization` WP10 and its review rounds). The channel and cloud looks of
/// plan `2026-12-08-control-spells` (Graviton Beam, Neural Parasite, Microbial Shroud) are
/// staged by `control_spells_gpu_tests.rs`: a channel holds its caster, so queued casts behind
/// it would wait, and this test's tongue measures are Abduct's.
const STAGED_LOOKS: [&str; 3] = ["psionic_storm", "blinding_cloud", "abduct_tether"];

/// Gives a presentable ground unit type copies of every ability whose look a shipped unit's
/// presentation block names among [`STAGED_LOOKS`], with those looks, and a deep energy pool;
/// returns it and `(look, index, target kind)` per copied ability.
fn caster_type(world: &mut SimWorld) -> (UnitTypeId, Vec<(String, u8, AbilityTargetKind)>) {
    // Only area and tether looks: a missile's look (plan WP11, F1) is staged elsewhere.
    let root = client::ResolvedAssetsRoot::resolve().expect("the assets root resolves");
    let looks = EffectCatalog::load(
        &root
            .as_path()
            .join(client::effects::catalog::EFFECTS_CATALOG_PATH),
        root.as_path(),
    )
    .expect("the shipped vocabulary loads");
    let area_or_link = |look: &str| {
        looks
            .effect_id(look)
            .and_then(|id| looks.effect(id))
            .is_some_and(|effect| {
                matches!(
                    effect.event,
                    client::effects::catalog::schema::EventKind::Area
                        | client::effects::catalog::schema::EventKind::Link
                )
            })
    };
    let mut copied: Vec<(sim_types::AbilitySpec, String)> = Vec::new();
    for arch in world.catalog.archetypes() {
        for (name, look) in &arch.effects.abilities {
            // Each look once: a derived faction's row (plan `2026-12-09-nocturne-coven-faction`)
            // inherits its source row's abilities and looks, so the same look appears twice.
            if !area_or_link(look)
                || !STAGED_LOOKS.contains(&look.as_str())
                || copied.iter().any(|(_, seen)| seen == look)
            {
                continue;
            }
            if let Some(spec) = arch.abilities.iter().find(|spec| spec.name == *name) {
                copied.push((spec.clone(), look.clone()));
            }
        }
    }
    assert!(
        copied.len() >= 3,
        "the shipped blocks name area and tether looks: {copied:?}"
    );
    let id = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == MoverType::Ground
                && arch.modes.is_empty()
                && arch.abilities.is_empty()
                && presentable(&assets(), &arch.slug)
        })
        .map(|arch| arch.unit_type_id)
        .next()
        .expect("the catalog ships a presentable ground unit");
    let archetype = world
        .catalog
        .get_mut(id)
        .expect("invariant: the type was just found in this catalog");
    archetype.max_energy = SimScalar::from_num(1000);
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    let mut abilities = Vec::new();
    for (spec, look) in copied {
        let index = u8::try_from(archetype.abilities.len()).expect("a few abilities");
        abilities.push((look.clone(), index, spec.target_kind));
        archetype.effects.abilities.insert(spec.name.clone(), look);
        archetype.abilities.push(spec);
    }
    (id, abilities)
}

/// Spawns a unit that stands where it is put, full of energy.
fn spawn_still(world: &mut SimWorld, kind: UnitTypeId, owner: PlayerId, place: Vec2) -> EntityId {
    let id = world
        .spawn_unit(kind, owner, sim_position(place))
        .expect("open ground");
    let unit = world.entities.get_mut(&id).expect("just spawned");
    unit.unpushable = true;
    unit.energy = SimScalar::from_num(1000);
    unit.issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    id
}

/// Orders `caster` to cast every look of `staging` of `kind` (the areas at `targets` in turn, or
/// the tether on `victim`), queued one after another.
fn order_casts(
    world: &mut SimWorld,
    staging: &Staging,
    caster: EntityId,
    kind: AbilityTargetKind,
    targets: &[Vec2],
    victim: Option<EntityId>,
) {
    let unit = world.entities.get_mut(&caster).expect("the caster stands");
    unit.energy = SimScalar::from_num(1000);
    let mut targets = targets.iter();
    let mut queue = false;
    for (_, index, target) in &staging.abilities {
        if *target != kind {
            continue;
        }
        let order = match kind {
            AbilityTargetKind::TargetEntity => UnitOrder::CastAbility {
                ability_index: *index,
                target_pos: None,
                target_entity: victim,
            },
            _ => UnitOrder::CastAbility {
                ability_index: *index,
                target_pos: Some(sim_position(*targets.next().expect("a target per area"))),
                target_entity: None,
            },
        };
        unit.issue_order(order, queue)
            .expect("the cast is admitted");
        queue = true;
    }
}

/// Orders the casts of stage `stage`.
fn stage_casts(staging: &mut Staging, world: &mut SimWorld) {
    let caster = staging.caster.expect("spawned");
    match staging_stage(staging) {
        0 => {
            let targets = [staging.spots[0], staging.spots[1]];
            order_casts(
                world,
                staging,
                caster,
                AbilityTargetKind::TargetPosition,
                &targets,
                None,
            );
        }
        1 => {
            let victim = staging.victim.expect("spawned");
            order_casts(
                world,
                staging,
                caster,
                AbilityTargetKind::TargetEntity,
                &[],
                Some(victim),
            );
        }
        _ => {
            let (edge, at, victim_at) = staging.fog.expect("found");
            let kind = staging.caster_type.expect("made");
            let enemy = spawn_still(world, kind, ENEMY, at);
            // The enemy pulls a unit of its own, deeper in the fog: a tether wholly unseen.
            let victim = spawn_still(world, kind, ENEMY, victim_at);
            staging.enemy_caster = Some(enemy);
            // Only the first area look: one storm across the edge.
            let (_, index, _) = staging
                .abilities
                .iter()
                .find(|(_, _, kind)| *kind == AbilityTargetKind::TargetPosition)
                .cloned()
                .expect("an area look");
            let (_, tether, _) = staging
                .abilities
                .iter()
                .find(|(_, _, kind)| *kind == AbilityTargetKind::TargetEntity)
                .cloned()
                .expect("a tether look");
            let unit = world.entities.get_mut(&enemy).expect("spawned");
            unit.issue_order(
                UnitOrder::CastAbility {
                    ability_index: index,
                    target_pos: Some(sim_position(edge)),
                    target_entity: None,
                },
                false,
            )
            .expect("the enemy's cast is admitted");
            unit.issue_order(
                UnitOrder::CastAbility {
                    ability_index: tether,
                    target_pos: None,
                    target_entity: Some(victim),
                },
                true,
            )
            .expect("the enemy's tether is admitted");
        }
    }
}

/// The stage the next cast belongs to: the number of stages whose shots were all taken.
fn staging_stage(staging: &Staging) -> usize {
    match staging.phase {
        Phase::Casting { stage, .. } => stage,
        _ => 0,
    }
}

/// Whether what stage `stage` casts is published.
fn stage_published(stage: usize, world: &BattleSession) -> bool {
    let snapshot = world.frames.current();
    match stage {
        0 => {
            snapshot
                .areas
                .iter()
                .filter(|area| area.owner == VIEWER)
                .count()
                >= 2
        }
        1 => snapshot.links.iter().any(|link| link.owner == VIEWER),
        _ => {
            snapshot.areas.iter().any(|area| area.owner == ENEMY)
                && snapshot.links.iter().any(|link| link.owner == ENEMY)
        }
    }
}

/// The shot `index` of all shots, counted over the stages.
fn shot_at(index: usize) -> (usize, Shot) {
    let mut left = index;
    for (stage, shots) in STAGES.iter().enumerate() {
        if left < shots.len() {
            return (stage, shots[left]);
        }
        left -= shots.len();
    }
    panic!("no shot {index}");
}

/// Shots in all.
fn shot_count() -> usize {
    STAGES.iter().map(|shots| shots.len()).sum()
}

/// Projects a ground point (world `x, y`) to window pixels.
fn project(world: &SimWorld, camera: (&Camera, &GlobalTransform), point: Vec2) -> [f32; 2] {
    let (camera, transform) = camera;
    let ground = Vec3::new(
        point.x,
        world.map.terrain_altitude_at(sim_position(point)),
        point.y,
    );
    let offset = camera
        .physical_viewport_rect()
        .map_or(Vec2::ZERO, |rect| rect.min.as_vec2());
    camera
        .world_to_viewport(transform, ground)
        .map_or([-1.0, -1.0], |at| (at + offset).to_array())
}

/// Projects a Bevy world point to window pixels.
fn project3(camera: (&Camera, &GlobalTransform), point: Vec3) -> [f32; 2] {
    let (camera, transform) = camera;
    let offset = camera
        .physical_viewport_rect()
        .map_or(Vec2::ZERO, |rect| rect.min.as_vec2());
    camera
        .world_to_viewport(transform, point)
        .map_or([-1.0, -1.0], |at| (at + offset).to_array())
}

/// The picture of `area` through `camera`: its rays and its ground samples against `fog`.
fn area_shot(
    world: &SimWorld,
    camera: (&Camera, &GlobalTransform),
    fog: &BattleFog,
    area: &sim_types::AreaView,
    look: String,
) -> AreaShot {
    let centre = Vec2::new(area.center[0], area.center[1]);
    let radius = area.radius;
    let rays = (0..RAYS)
        .map(|ray| {
            let direction = Vec2::from_angle(ray as f32 * std::f32::consts::TAU / RAYS as f32);
            (0..RAY_SAMPLES)
                .map(|sample| {
                    let share =
                        RAY_FROM + (RAY_TO - RAY_FROM) * sample as f32 / (RAY_SAMPLES - 1) as f32;
                    project(world, camera, centre + direction * radius * share)
                })
                .collect()
        })
        .collect();
    let mut ground = Vec::new();
    let step = 0.1;
    let reach = (radius / step) as i32;
    for row in -reach..=reach {
        for column in -reach..=reach {
            let offset = Vec2::new(column as f32, row as f32) * step;
            if offset.length() > radius * 0.9 {
                continue;
            }
            let point = centre + offset;
            let seen = fog.sees(point.x, point.y);
            let firm = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .iter()
                .all(|(dx, dy)| {
                    fog.sees(point.x + dx * FOG_MARGIN, point.y + dy * FOG_MARGIN) == seen
                });
            ground.push((project(world, camera, point), firm.then_some(seen)));
        }
    }
    AreaShot {
        look,
        owner: area.owner.0,
        centre: centre.to_array(),
        radius,
        rays,
        ground,
        centre_px: project(world, camera, centre),
    }
}

/// The look names of the areas each caster type's block names, by ability index.
fn look_of(world: &SimWorld, source: Option<sim_types::AbilitySource>) -> String {
    source
        .and_then(|source| {
            let arch = world.catalog.get(source.unit_type).ok()?;
            let name = &arch.abilities.get(usize::from(source.ability))?.name;
            arch.effects.abilities.get(name).cloned()
        })
        .unwrap_or_default()
}

/// Records what shot `shot` shows before it is captured.
fn record(
    staging: &mut Staging,
    shot: Shot,
    session: &BattleSession,
    fog: &BattleFog,
    looks: &AreaLooks,
    camera: (&Camera, &GlobalTransform),
    now: f64,
) {
    let world = session.world().expect("a ready session has a world");
    let snapshot = session.frames.current();
    match shot {
        Shot::AreasCritical => {
            staging.report.areas = snapshot
                .areas
                .iter()
                .filter(|area| area.owner == VIEWER)
                .map(|area| area_shot(world, camera, fog, area, look_of(world, area.source)))
                .collect();
        }
        Shot::TetherLater => {
            staging.report.tether_times[1] = now;
        }
        Shot::Tether => {
            staging.report.tether_times[0] = now;
            let link = snapshot
                .links
                .iter()
                .find(|link| link.owner == VIEWER)
                .expect("the tether is published");
            let body = |id: EntityId| {
                let bubble = snapshot
                    .bubbles
                    .iter()
                    .find(|bubble| bubble.entity_id == id)
                    .expect("both ends are presented");
                let [x, y, altitude] = bubble.world_pos;
                (Vec3::new(x, altitude + bubble.radius, y), bubble.radius)
            };
            let (from, from_radius) = body(link.from);
            let (to, to_radius) = body(link.to);
            let (from_end, to_end) =
                client::effects::areas::tether_ends(from, from_radius, to, to_radius);
            staging.report.tether = Some(TetherShot {
                from_centre: project3(camera, from),
                to_centre: project3(camera, to),
                from_end: project3(camera, from_end),
                to_end: project3(camera, to_end),
            });
        }
        Shot::TetherBare => {
            // The fog stage's places, with every staged unit of the viewer's in sight.
            let visible = on_screen(world, camera);
            let around = staging.spots[2];
            let cliff = find_fog_edge(world, fog, around, true, &visible);
            staging.report.fog_cliff = cliff.is_some();
            staging.fog = Some(
                cliff
                    .or_else(|| find_fog_edge(world, fog, around, false, &visible))
                    .expect("the viewer's sight ends on screen"),
            );
        }
        Shot::FogCritical => {
            staging.report.fog_area = snapshot
                .areas
                .iter()
                .find(|area| area.owner == ENEMY)
                .map(|area| area_shot(world, camera, fog, area, look_of(world, area.source)));
            // The unseen cells round it, for the evidence overlay (V1-3).
            if let Some(area) = snapshot.areas.iter().find(|area| area.owner == ENEMY) {
                let centre = Vec2::new(area.center[0], area.center[1]);
                let cell = centre.floor();
                for row in -4..=4 {
                    for column in -4..=4 {
                        let corner = cell + Vec2::new(column as f32, row as f32);
                        // Only cells on the map (V2-1).
                        if on_map(world, corner + Vec2::splat(0.5), 0.5)
                            && !fog.sees(corner.x + 0.5, corner.y + 0.5)
                        {
                            staging.report.fog_cells.push((
                                [corner.x as i32, corner.y as i32],
                                [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]
                                    .map(|offset| project(world, camera, corner + offset)),
                            ));
                        }
                    }
                }
                staging.report.fog_circle = (0..96)
                    .map(|step| {
                        let angle = step as f32 * std::f32::consts::TAU / 96.0;
                        project(
                            world,
                            camera,
                            centre + Vec2::from_angle(angle) * area.radius,
                        )
                    })
                    .collect();
                if let client::effects::areas::AreaSight::Part(clip) =
                    client::effects::areas::sight_under(Some(fog), area)
                {
                    let axis = Vec2::new(clip[0], clip[1]);
                    let on_cut = axis * clip[2] + axis.perp() * axis.perp().dot(centre);
                    staging.report.fog_cut = Some([-1.0, 1.0].map(|side| {
                        project(world, camera, on_cut + axis.perp() * side * area.radius)
                    }));
                    staging.report.fog_cut_profiles = cut_profiles(
                        centre,
                        area.radius,
                        axis,
                        on_cut,
                        staging
                            .fog_cut_feather
                            .expect("the effect vocabulary is loaded before the fog stage"),
                    )
                    .map(|ends| ends.map(|end| project(world, camera, end)))
                    .collect();
                }
            }
            staging.report.fog_held = looks.held();
            staging.report.fog_links = snapshot.links.len();
            staging.report.fog_own_links = snapshot
                .links
                .iter()
                .filter(|link| link.owner == VIEWER)
                .count();
        }
        _ => {}
    }
}

/// World units on the unseen side of an area's fog cut at which a cut profile starts (N-2).
const CUT_PROFILE_BEFORE: f32 = 0.3;
/// World units past the end of the fade of the shipped `fog_cut_feather` at which a cut profile
/// ends (N-2, B-329): the cut's own margin (`CUT_MARGIN`, 0.05) and a few pixels of the
/// rasteriser's anti-aliasing. The profile judges the cut, so it ends where the look reaches
/// its whole strength; beyond, its steps are the look's own texture, not the cut.
const CUT_PROFILE_PAST_FADE: f32 = 0.15;
/// Share of an area's radius within which both ends of a cut profile lie, clear of its rim.
const CUT_PROFILE_SHARE: f32 = 0.85;
/// Paths across the cut, `CUT_PROFILE_PATHS` evenly along it.
const CUT_PROFILE_PATHS: i32 = 13;

/// Paths across the fog cut of the area of `radius` round `centre` (map `x, y`): the cut runs
/// through `on_cut` across `axis`, the seen side along `axis`. Each path runs along `axis`
/// from [`CUT_PROFILE_BEFORE`] before the cut to [`CUT_PROFILE_PAST_FADE`] past the end of
/// the cut's fade of `feather` world units, and is kept when both ends lie within
/// [`CUT_PROFILE_SHARE`] of the radius.
fn cut_profiles(
    centre: Vec2,
    radius: f32,
    axis: Vec2,
    on_cut: Vec2,
    feather: f32,
) -> impl Iterator<Item = [Vec2; 2]> {
    let half = CUT_PROFILE_PATHS / 2;
    let after = feather + CUT_PROFILE_PAST_FADE;
    (-half..=half).filter_map(move |step| {
        let across = on_cut + axis.perp() * radius * step as f32 / (half + 1) as f32;
        let ends = [across - axis * CUT_PROFILE_BEFORE, across + axis * after];
        ends.iter()
            .all(|end| end.distance(centre) <= CUT_PROFILE_SHARE * radius)
            .then_some(ends)
    })
}

/// Requests a screenshot to `path`; `done` runs once it is written.
fn capture(
    commands: &mut Commands<'_, '_>,
    path: PathBuf,
    done: impl Fn(&mut World) + Send + Sync + 'static,
) {
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>, mut commands: Commands<'_, '_>| {
            let image = trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8();
            image.save(&path).expect("a screenshot must be written");
            commands.insert_resource(ShotWritten);
        },
    );
    commands.insert_resource(PendingDone(Box::new(done)));
}

/// Marks that the requested screenshot was written.
#[derive(Resource)]
struct ShotWritten;

/// What to do once the requested screenshot is written.
#[derive(Resource)]
struct PendingDone(Box<dyn Fn(&mut World) + Send + Sync>);

/// Runs the pending completion once the screenshot is written.
fn finish_capture(world: &mut World) {
    if world.remove_resource::<ShotWritten>().is_none() {
        return;
    }
    if let Some(PendingDone(done)) = world.remove_resource::<PendingDone>() {
        done(world);
    }
}

/// Requests a screenshot of this frame, writing its crops without waiting for it.
fn capture_crops(
    commands: &mut Commands<'_, '_>,
    crops: Vec<(PathBuf, [u32; 4])>,
    outstanding: &Arc<AtomicU32>,
) {
    outstanding.fetch_add(1, Ordering::SeqCst);
    let outstanding = Arc::clone(outstanding);
    commands.spawn(Screenshot::primary_window()).observe(
        move |trigger: Trigger<'_, ScreenshotCaptured>| {
            let image = trigger
                .event()
                .0
                .clone()
                .try_into_dynamic()
                .expect("a screenshot converts to an image")
                .to_rgb8();
            for (path, [left, top, width, height]) in &crops {
                let left = (*left).min(image.width().saturating_sub(1));
                let top = (*top).min(image.height().saturating_sub(1));
                let width = (*width).min(image.width() - left);
                let height = (*height).min(image.height() - top);
                image::imageops::crop_imm(&image, left, top, width, height)
                    .to_image()
                    .save(path)
                    .expect("a screenshot must be written");
            }
            outstanding.fetch_sub(1, Ordering::SeqCst);
        },
    );
}

/// Moves to the next shot once shot `shot` is written, or ends the shots.
fn after_shot(world: &mut World, shot: usize) {
    let next = shot + 1;
    world.resource_mut::<Time<Virtual>>().unpause();
    world.resource_scope(|world, mut staging: Mut<'_, Staging>| {
        world.resource_mut::<EffectView>().bare = false;
        if let Some(mut runtime) = world.get_resource_mut::<EffectRuntime>() {
            runtime.set_only(None);
        }
        if next == shot_count() {
            staging.phase = Phase::Draining;
            return;
        }
        let (stage, _) = shot_at(next);
        let (previous_stage, _) = shot_at(shot);
        if stage == previous_stage {
            prepare_shot(world, next);
            let now = world.resource::<Time<Virtual>>().elapsed_secs_f64();
            staging.phase = Phase::Settling {
                shot: next,
                frames: 0,
                at: now,
            };
            return;
        }
        world.resource_scope(|world, mut session: Mut<'_, BattleSession>| {
            let since = published_tick(&session);
            staging.phase = Phase::Casting { stage, since };
            let sim = session.world_mut().expect("a ready session has a world");
            stage_casts(&mut staging, sim);
            world.resource_mut::<LabState>().battle_paused = false;
        });
    });
}

/// Orders the evidence sequence's casts: both areas, then the tether, from the viewer's caster.
fn begin_sequence(staging: &Staging, sim: &mut SimWorld) {
    let caster = staging.caster.expect("spawned");
    // The areas in reverse order (the longest last-listed first), each on its own spot, so the
    // longest area's end falls inside the sequence (V1-1).
    let areas: Vec<(usize, u8)> = staging
        .abilities
        .iter()
        .filter(|(_, _, kind)| *kind == AbilityTargetKind::TargetPosition)
        .map(|(_, index, _)| *index)
        .enumerate()
        .collect();
    let unit = sim.entities.get_mut(&caster).expect("the caster stands");
    unit.energy = SimScalar::from_num(1000);
    for (order, (spot, index)) in areas.iter().rev().enumerate() {
        unit.issue_order(
            UnitOrder::CastAbility {
                ability_index: *index,
                target_pos: Some(sim_position(staging.spots[*spot])),
                target_entity: None,
            },
            order > 0,
        )
        .expect("the cast is admitted");
    }
    let (_, tether, _) = staging
        .abilities
        .iter()
        .find(|(_, _, kind)| *kind == AbilityTargetKind::TargetEntity)
        .cloned()
        .expect("a tether look");
    sim.entities
        .get_mut(&caster)
        .expect("the caster stands")
        .issue_order(
            UnitOrder::CastAbility {
                ability_index: tether,
                target_pos: None,
                target_entity: staging.victim,
            },
            true,
        )
        .expect("the tether is admitted");
    // V1-2: a second storm overlapping the first.
    if let Some(second) = staging.second_caster {
        let (_, storm, _) = staging
            .abilities
            .iter()
            .find(|(_, _, kind)| *kind == AbilityTargetKind::TargetPosition)
            .cloned()
            .expect("an area look");
        let unit = sim
            .entities
            .get_mut(&second)
            .expect("the second caster stands");
        unit.energy = SimScalar::from_num(1000);
        unit.issue_order(
            UnitOrder::CastAbility {
                ability_index: storm,
                target_pos: Some(sim_position(staging.spots[0] + Vec2::new(1.3, 0.4))),
                target_entity: None,
            },
            false,
        )
        .expect("the second storm is admitted");
        if let Some(far) = staging.far_victim {
            let (_, tether, _) = staging
                .abilities
                .iter()
                .find(|(_, _, kind)| *kind == AbilityTargetKind::TargetEntity)
                .cloned()
                .expect("a tether look");
            unit.issue_order(
                UnitOrder::CastAbility {
                    ability_index: tether,
                    target_pos: None,
                    target_entity: Some(far),
                },
                true,
            )
            .expect("the full-range tether is admitted");
        }
    }
}

/// Sets the effect view of shot `index`.
fn prepare_shot(world: &mut World, index: usize) {
    let (_, shot) = shot_at(index);
    let critical = matches!(
        shot,
        Shot::AreasCritical | Shot::TetherCritical | Shot::FogCritical
    );
    let bare = matches!(shot, Shot::AreasBare | Shot::TetherBare | Shot::FogBare);
    world.resource_mut::<EffectView>().bare = bare;
    if let Some(mut runtime) = world.get_resource_mut::<EffectRuntime>() {
        runtime.set_only(critical.then_some(Priority::Critical));
    }
}

/// Rebuilds the client's effect tables from the session's catalog, which the staging edited.
fn rebuild_tables(world: &mut World) {
    let catalog = world
        .resource::<BattleSession>()
        .world()
        .map(|sim| sim.catalog.clone());
    let (Some(units), Some(effects)) = (catalog, world.get_resource::<EffectCatalog>().cloned())
    else {
        panic!("the battle and the vocabulary are loaded before the staging");
    };
    let tables = UnitEffectTables::build(&units, &effects).expect("the shipped blocks resolve");
    world.insert_resource(tables);
}

/// Sets the staging up once the camera is still: the caster type, the spots, the units.
fn set_up(
    staging: &mut Staging,
    session: &mut BattleSession,
    fog: &BattleFog,
    camera: (&Camera, &GlobalTransform),
    target: Vec2,
) {
    let sim = session.world_mut().expect("a ready session has a world");
    let (kind, abilities) = caster_type(sim);
    staging.caster_type = Some(kind);
    staging.abilities = abilities;
    let visible = on_screen(sim, camera);
    let spots = find_spots(sim, fog, target, 4, 5.0, &visible);
    // A3-1 (b): a place for a victim at Abduct's full range from the evidence child's second
    // caster, on open ground on screen.
    let beside = spots[2] + (spots[3] - spots[2]).normalize_or_zero().perp() * 1.6;
    let far_at = (0..24).find_map(|step| {
        let place =
            beside + Vec2::from_angle(step as f32 * std::f32::consts::TAU / 24.0) * FAR_RANGE;
        (open_cells(sim, place) && visible(place) && fog.sees(place.x, place.y)).then_some(place)
    });
    drop(visible);
    staging.caster = Some(spawn_still(sim, kind, VIEWER, spots[2]));
    // The victim, of the same unarmed type, stands within the tether's range of the caster.
    let victim_at = spots[2] + (spots[3] - spots[2]).normalize_or_zero() * 3.6;
    staging.victim = Some(spawn_still(sim, kind, ENEMY, victim_at));
    if staging.sequence_only {
        // V1-2: units of both sides in each area, alternating round a ring inside it, and a
        // second caster for a storm overlapping the first.
        for spot in &spots[..2] {
            for index in 0..2 * CROWD_PER_SIDE {
                let angle = index as f32 * std::f32::consts::TAU / (2 * CROWD_PER_SIDE) as f32;
                let owner = if index % 2 == 0 { VIEWER } else { ENEMY };
                let place = *spot + Vec2::from_angle(angle) * 0.85;
                if let Ok(id) = sim.spawn_unit(kind, owner, sim_position(place)) {
                    let unit = sim.entities.get_mut(&id).expect("just spawned");
                    unit.unpushable = true;
                    unit.issue_order(UnitOrder::HoldPosition, false)
                        .expect("hold admitted");
                }
            }
        }
        staging.second_caster = Some(spawn_still(sim, kind, VIEWER, beside));
        staging.far_victim = far_at.map(|place| spawn_still(sim, kind, ENEMY, place));
        staging.report.far_place = far_at.map(|place| place.to_array());
    }
    staging.spots = spots;
}

/// Advances the staging by one frame.
fn stage(
    mut commands: Commands<'_, '_>,
    mut staging: ResMut<'_, Staging>,
    mut session: ResMut<'_, BattleSession>,
    mut lab: ResMut<'_, LabState>,
    time: Res<'_, Time<Virtual>>,
    fog: Option<Res<'_, BattleFog>>,
    looks: Res<'_, AreaLooks>,
    mut cameras: Query<'_, '_, (&Camera, &GlobalTransform, &mut RtsCamera)>,
    idle: Res<'_, LabRenderIdle>,
    readiness: Res<'_, ShotReadiness>,
    effects: (
        Option<Res<'_, EffectRuntime>>,
        Option<Res<'_, EffectCatalog>>,
    ),
) {
    let fog = fog.expect("the skirmish presents a player, so it keeps a fog");
    if let Some(catalog) = effects.1.as_deref() {
        staging.fog_cut_feather = Some(catalog.fog_cut_feather);
    }
    if !session.is_ready() {
        return;
    }
    let Ok((camera, transform, mut rts)) = cameras.get_single_mut() else {
        return;
    };
    let tick = published_tick(&session);
    let now = time.elapsed_secs_f64();
    let before = std::mem::discriminant(&staging.phase);
    // The viewer's Fungal Growth impact, once grown, is pictured once with the clock stopped.
    let impact = match (&staging.phase, effects.0.as_deref(), effects.1.as_deref()) {
        (Phase::Sequence { .. }, Some(runtime), Some(catalog))
            if staging.fungal && staging.report.fungal_impact.is_none() =>
        {
            viewer_impact(&staging, runtime, catalog, now)
        }
        _ => None,
    };
    staging.phase = match staging.phase {
        Phase::Boot if tick < 2 => {
            // The spots are sought on the open ground about the viewer's units.
            let world = session.world_mut().expect("a ready session has a world");
            sim_fixtures::start_south(world, VIEWER);
            Phase::Boot
        }
        Phase::Boot => {
            // A match opens with the view kept on the map, which puts a base in a corner, and
            // the staging round it, off the middle. The shots are composed round the base.
            let base = lab.battle_start_positions[&VIEWER];
            rts.target = Vec2::new(base.x.to_f32(), base.y.to_f32());
            Phase::Booting {
                still: 0,
                height: rts.look_at_y,
            }
        }
        Phase::Booting { still, height } if still < STILL_CAMERA_FRAMES => {
            let still = if (rts.look_at_y - height).abs() < 1e-4 {
                still + 1
            } else {
                0
            };
            Phase::Booting {
                still,
                height: rts.look_at_y,
            }
        }
        // B-262: the staging, and the Fungal sequence's reference frame with it, waits until the
        // scene can be drawn whole.
        // A camera that moves meanwhile starts the still count again.
        Phase::Booting { still, height } if !shot_ready::ready(&readiness) => Phase::Booting {
            still: if (rts.look_at_y - height).abs() < 1e-4 {
                still
            } else {
                0
            },
            height: rts.look_at_y,
        },
        Phase::Booting { .. } => {
            if staging.fungal {
                set_up_fungal(
                    &mut staging,
                    &mut session,
                    &fog,
                    (camera, transform),
                    rts.target,
                );
            } else {
                set_up(
                    &mut staging,
                    &mut session,
                    &fog,
                    (camera, transform),
                    rts.target,
                );
            }
            commands.queue(rebuild_tables);
            lab.battle_paused = false;
            let sim = session.world_mut().expect("a ready session has a world");
            if staging.fungal {
                Phase::Sequence {
                    frame: 0,
                    since: now,
                }
            } else if staging.sequence_only {
                begin_sequence(&staging, sim);
                Phase::Sequence {
                    frame: 0,
                    since: now,
                }
            } else {
                staging.phase = Phase::Casting {
                    stage: 0,
                    since: tick,
                };
                stage_casts(&mut staging, sim);
                staging.phase
            }
        }
        Phase::Casting { stage, since } if !stage_published(stage, &session) => {
            assert!(
                tick < since + CAST_TIMEOUT_TICKS,
                "stage {stage}'s casts published nothing in {CAST_TIMEOUT_TICKS} ticks"
            );
            Phase::Casting { stage, since }
        }
        Phase::Casting { stage, .. } => {
            lab.battle_paused = true;
            let first: usize = STAGES[..stage].iter().map(|shots| shots.len()).sum();
            Phase::Settling {
                shot: first,
                frames: 0,
                at: now,
            }
        }
        // The later tether shot follows the tether shot by two frames, nothing else.
        Phase::Settling { shot, frames, at }
            if shot_at(shot).1 == Shot::TetherLater && frames < LATER_FRAMES =>
        {
            Phase::Settling {
                shot,
                frames: frames + 1,
                at,
            }
        }
        // B-329: the clock runs for SETTLE_SECONDS, then stops; the shot waits for the GPU
        // with the clock stopped, so the looks are pictured at the same age under any load.
        Phase::Settling { shot, frames, at }
            if shot_at(shot).1 != Shot::TetherLater && now - at < SETTLE_SECONDS =>
        {
            Phase::Settling {
                shot,
                frames: frames + 1,
                at,
            }
        }
        Phase::Settling { shot, at, .. }
            if shot_at(shot).1 != Shot::TetherLater && !time.is_paused() =>
        {
            commands.queue(|world: &mut World| world.resource_mut::<Time<Virtual>>().pause());
            Phase::Settling {
                shot,
                frames: 0,
                at,
            }
        }
        Phase::Settling { shot, frames, at }
            if shot_at(shot).1 != Shot::TetherLater
                && (frames < SETTLE_FRAMES || idle.0.load(Ordering::Acquire) < IDLE_FRAMES) =>
        {
            Phase::Settling {
                shot,
                frames: frames + 1,
                at,
            }
        }
        Phase::Settling { shot, .. } => {
            // The clock stays stopped until the picture is written (`after_shot`).
            commands.queue(|world: &mut World| world.resource_mut::<Time<Virtual>>().pause());
            let (_, which) = shot_at(shot);
            record(
                &mut staging,
                which,
                &session,
                &fog,
                &looks,
                (camera, transform),
                now,
            );
            let path = staging.directory.join(which.file());
            capture(&mut commands, path, move |world: &mut World| {
                after_shot(world, shot);
            });
            Phase::Capturing
        }
        Phase::Capturing => Phase::Capturing,
        Phase::ImpactShot { bare, frames }
            if frames < SETTLE_FRAMES || idle.0.load(Ordering::Acquire) < IDLE_FRAMES =>
        {
            Phase::ImpactShot {
                bare,
                frames: frames + 1,
            }
        }
        Phase::ImpactShot { bare, .. } => {
            let file = if bare {
                IMPACT_BARE_FILE
            } else {
                IMPACT_CRITICAL_FILE
            };
            capture(
                &mut commands,
                staging.directory.join(file),
                move |world: &mut World| after_impact_shot(world, bare),
            );
            Phase::ImpactCapturing
        }
        Phase::ImpactCapturing => Phase::ImpactCapturing,
        Phase::Sequence { frame, since } if impact.is_some() => {
            let shot = impact.expect("invariant: the guard found the impact");
            let sim = session.world().expect("a ready session has a world");
            staging.report.fungal_impact = Some(impact_shot(
                sim,
                (camera, transform),
                staging.spots[0],
                shot,
            ));
            staging.resume = Some((frame, since));
            commands.queue(|world: &mut World| {
                world.resource_mut::<Time<Virtual>>().pause();
                if let Some(mut runtime) = world.get_resource_mut::<EffectRuntime>() {
                    runtime.set_only(Some(Priority::Critical));
                }
            });
            Phase::ImpactShot {
                bare: false,
                frames: 0,
            }
        }
        Phase::Sequence { frame, since }
            if now - since
                < if staging.fungal {
                    FUNGAL_SECONDS
                } else {
                    SEQUENCE_SECONDS
                } =>
        {
            let crops = if staging.fungal {
                fungal_frame(&mut staging, &session, (camera, transform), frame)
            } else {
                sequence_frame(&mut staging, &session, (camera, transform), now, frame)
            };
            if !crops.is_empty() {
                let outstanding = Arc::clone(&staging.outstanding);
                capture_crops(&mut commands, crops, &outstanding);
            }
            Phase::Sequence {
                frame: frame + 1,
                since,
            }
        }
        Phase::Sequence { .. } => Phase::Draining,
        Phase::Draining if staging.outstanding.load(Ordering::SeqCst) > 0 => Phase::Draining,
        Phase::Draining => {
            let text = ron::to_string(&staging.report).expect("plain data");
            std::fs::write(staging.directory.join(REPORT_FILE), text)
                .expect("the parent's directory is writable");
            commands.send_event(AppExit::Success);
            Phase::Done
        }
        Phase::Done => Phase::Done,
    };
    if std::mem::discriminant(&staging.phase) != before {
        eprintln!("area_link: {:?} at tick {tick}, {now:.2} s", staging.phase);
    }
}

/// Adds `file` to the sequence `key` of the report.
fn note(report: &mut Report, key: &str, file: String) {
    match report.sequences.iter_mut().find(|(look, _)| look == key) {
        Some((_, files)) => files.push(file),
        None => report.sequences.push((key.to_owned(), vec![file])),
    }
}

/// The crops the evidence child writes this frame (V1-1, V1-2): every frame of each of the
/// viewer's areas from its publication for [`COME_IN_SECONDS`], from [`BEFORE_END_SECONDS`]
/// before its end to [`AFTER_END_SECONDS`] after it, and of the tether while it is published
/// and [`AFTER_END_SECONDS`] after; the whole window every [`BATTLE_EVERY`] frames and at
/// [`CROWD_FRAME`].
fn sequence_frame(
    staging: &mut Staging,
    session: &BattleSession,
    camera: (&Camera, &GlobalTransform),
    now: f64,
    frame: u32,
) -> Vec<(PathBuf, [u32; 4])> {
    let sim = session.world().expect("a ready session has a world");
    let snapshot = session.frames.current();
    let mut wanted: Vec<(String, Vec2)> = Vec::new();
    for area in snapshot.areas.iter().filter(|area| area.owner == VIEWER) {
        let index = match staging
            .watches
            .iter()
            .position(|watch| watch.id == Some(area.id))
        {
            Some(index) => index,
            None => {
                let look = look_of(sim, area.source);
                let count = staging
                    .watches
                    .iter()
                    .filter(|watch| watch.key.starts_with(&look))
                    .count();
                staging.watches.push(Watch {
                    key: format!("{look}_{count}"),
                    id: Some(area.id),
                    at: Vec2::new(area.center[0], area.center[1]),
                    first: now,
                    ..Watch::default()
                });
                staging.watches.len() - 1
            }
        };
        let watch = &mut staging.watches[index];
        if f64::from(area.remaining_ticks) * 0.04 <= BEFORE_END_SECONDS {
            watch.ending.get_or_insert(now);
        }
        if now - watch.first <= COME_IN_SECONDS {
            wanted.push((format!("{}_in", watch.key), watch.at));
        }
        if watch.ending.is_some() {
            wanted.push((format!("{}_out", watch.key), watch.at));
        }
    }
    let far = staging.far_victim;
    let mut far_crop = None;
    let tether = snapshot
        .links
        .iter()
        .any(|link| link.owner == VIEWER && Some(link.to) != far);
    // Pictured a few frames after it is first published, once it has come in.
    let far_link = snapshot.links.iter().find(|link| Some(link.to) == far);
    if far_link.is_some() && staging.far_first.is_none() {
        staging.far_first = Some(frame);
    }
    let due = staging
        .far_first
        .is_some_and(|first| frame == first + FAR_SETTLE_FRAMES);
    if let Some(link) = far_link.filter(|_| due && staging.report.tether_far.is_none()) {
        let body = |id: EntityId| {
            snapshot
                .bubbles
                .iter()
                .find(|bubble| bubble.entity_id == id)
                .map(|bubble| {
                    let [x, y, altitude] = bubble.world_pos;
                    (Vec3::new(x, altitude + bubble.radius, y), bubble.radius)
                })
        };
        if let (Some((from, from_radius)), Some((to, to_radius))) = (body(link.from), body(link.to))
        {
            let (from_end, to_end) =
                client::effects::areas::tether_ends(from, from_radius, to, to_radius);
            staging.report.tether_far =
                Some([project3(camera, from_end), project3(camera, to_end)]);
            let file = format!("seq_tetherfar_{frame:03}.png");
            let whole = [0, 0, u32::MAX / 4, u32::MAX / 4];
            far_crop = Some((staging.directory.join(&file), whole));
            note(&mut staging.report, "tetherfar", file);
        }
    }
    if tether && !staging.watches.iter().any(|watch| watch.key == "tether") {
        staging.watches.push(Watch {
            key: "tether".to_owned(),
            at: staging.spots[2],
            first: now,
            ..Watch::default()
        });
    }
    for watch in &mut staging.watches {
        let published = match watch.id {
            Some(id) => snapshot.areas.iter().any(|area| area.id == id),
            None => tether,
        };
        if published {
            if watch.id.is_none() {
                wanted.push(("tether".to_owned(), watch.at));
            }
            continue;
        }
        let gone = *watch.gone.get_or_insert(now);
        if now - gone <= AFTER_END_SECONDS {
            let key = if watch.id.is_some() {
                format!("{}_out", watch.key)
            } else {
                "tether".to_owned()
            };
            wanted.push((key, watch.at));
        }
    }
    let mut crops = Vec::new();
    for (key, at) in wanted {
        let [x, y] = project(sim, camera, at);
        let file = format!("seq_{key}_{frame:03}.png");
        let left = (x - CROP[0] as f32 / 2.0).max(0.0) as u32;
        let top = (y - CROP[1] as f32 / 2.0).max(0.0) as u32;
        crops.push((staging.directory.join(&file), [left, top, CROP[0], CROP[1]]));
        note(&mut staging.report, &key, file);
    }
    crops.extend(far_crop);
    let whole = [0, 0, u32::MAX / 4, u32::MAX / 4];
    if frame.is_multiple_of(BATTLE_EVERY) {
        let file = format!("seq_battle_{frame:03}.png");
        crops.push((staging.directory.join(&file), whole));
        note(&mut staging.report, "battle", file);
    }
    if frame == CROWD_FRAME {
        let file = format!("seq_crowd_{frame:03}.png");
        crops.push((staging.directory.join(&file), whole));
        note(&mut staging.report, "crowd", file);
        staging.report.crowd = staging.spots[..2]
            .iter()
            .map(|spot| project(sim, camera, *spot))
            .collect();
    }
    crops
}

/// Boots the production client on the skirmish with the staging.
fn run_child(staging: Staging) {
    let mut app = client::build_graphical_app_off_main_thread(
        ClientMode::Skirmish,
        Some(CHILD_FRAME_LIMIT),
        SKIRMISH_SCENARIO.as_ref(),
    )
    .expect("the shipped assets must start the client");
    shot_ready::install(&mut app);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME_STEP))
        .insert_resource(staging)
        .init_resource::<EffectView>()
        .add_systems(Update, stage.in_set(BattleSet::Present))
        .add_systems(PostUpdate, record_fungal)
        .add_systems(
            PostUpdate,
            apply_effect_view.after(client::effects::systems::build_effect_frame),
        )
        .add_systems(Last, finish_capture);
    assert!(client::render_compatibility::run_render_app(&mut app).is_success());
}

/// The child of [`areas_and_tethers_are_drawn_to_their_published_extent_and_only_where_seen`].
#[test]
#[ignore = "launched by the test below on a virtual display"]
fn area_link_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    run_child(Staging {
        directory: PathBuf::from(directory),
        ..Staging::default()
    });
}

/// The evidence child of the same test: the looks cast at once and pictured as sequences.
#[test]
#[ignore = "launched by the test below on a virtual display"]
fn area_link_sequence_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    run_child(Staging {
        directory: PathBuf::from(directory),
        sequence_only: true,
        ..Staging::default()
    });
}

/// Runs child `name` of this binary on the GPU harness with `directory` as its output; returns
/// its report.
fn run_gpu_child(name: &str, directory: &Path) -> TestResult<Report> {
    let mut command = gpu_run::virtual_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", name]);
    command.env(CHILD_OUT_VAR, directory);
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation(name);
    Ok(ron::from_str(&std::fs::read_to_string(
        directory.join(REPORT_FILE),
    )?)?)
}

/// The largest channel change between two pixels.
fn change(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// Whether window pixel `at` differs between `a` and `b` (off the window: no).
fn changed_at(a: &image::RgbImage, b: &image::RgbImage, at: [f32; 2]) -> bool {
    let (x, y) = (at[0].round(), at[1].round());
    if x < 0.0 || y < 0.0 || x >= a.width() as f32 || y >= a.height() as f32 {
        return false;
    }
    change(
        a.get_pixel(x as u32, y as u32).0,
        b.get_pixel(x as u32, y as u32).0,
    ) >= CHANGE_LEVEL
}

/// Pixel distance between two window points.
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    Vec2::from_array(a).distance(Vec2::from_array(b))
}

/// For each ray of `area`, the pixel distance (signed: outside positive) from the projected
/// radius to the outermost sample the `Critical` layers change.
fn edge_errors(area: &AreaShot, critical: &image::RgbImage, bare: &image::RgbImage) -> Vec<f32> {
    let at_radius =
        ((1.0 - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32).round() as usize;
    area.rays
        .iter()
        .map(|ray| {
            // The area's own footprint: from the innermost sample outwards, the changed run (gaps
            // of up to EDGE_GAP samples, the breakup's holes, bridged); what lies beyond a
            // longer gap belongs to something else.
            let mut outermost = 0;
            let mut gap = 0;
            for (index, at) in ray.iter().enumerate() {
                if changed_at(critical, bare, *at) {
                    outermost = index;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > EDGE_GAP && index > at_radius {
                        break;
                    }
                }
            }
            let error = distance(ray[outermost], ray[at_radius]);
            if outermost >= at_radius {
                error
            } else {
                -error
            }
        })
        .collect()
}

/// Copies the pictures and builds the contact sheets in `directory`, then into the evidence
/// directory when one is named.
fn keep_evidence(directory: &Path, report: &Report, driver: &str) -> TestResult {
    for (look, files) in &report.sequences {
        let pictures: Vec<image::RgbImage> = files
            .iter()
            .step_by(1)
            .filter_map(|file| {
                image::open(directory.join(file))
                    .ok()
                    .map(|image| image.to_rgb8())
            })
            .collect();
        let Some(first) = pictures.first() else {
            continue;
        };
        let (width, height) = (first.width(), first.height());
        let columns = if look == "battle" || look == "crowd" {
            2
        } else {
            6
        };
        let rows = pictures.len().div_ceil(columns) as u32;
        let mut sheet = image::RgbImage::new(width * columns as u32, height * rows);
        for (index, picture) in pictures.iter().enumerate() {
            let (column, row) = ((index % columns) as u32, (index / columns) as u32);
            image::imageops::replace(
                &mut sheet,
                picture,
                i64::from(column * width),
                i64::from(row * height),
            );
        }
        sheet.save(directory.join(format!("sheet_{look}_{driver}.png")))?;
    }
    // V1-2: the crowd at 2x round each area.
    if let Some(file) = report
        .sequences
        .iter()
        .find(|(look, _)| look == "crowd")
        .and_then(|(_, files)| files.first())
    {
        let picture = image::open(directory.join(file))?.to_rgb8();
        for (index, [x, y]) in report.crowd.iter().enumerate() {
            let left = (*x - CROWD_CROP[0] as f32 / 2.0).max(0.0) as u32;
            let top = (*y - CROWD_CROP[1] as f32 / 2.0).max(0.0) as u32;
            let crop = image::imageops::crop_imm(&picture, left, top, CROWD_CROP[0], CROWD_CROP[1])
                .to_image();
            image::imageops::resize(
                &crop,
                CROWD_CROP[0] * 2,
                CROWD_CROP[1] * 2,
                image::imageops::FilterType::Nearest,
            )
            .save(directory.join(format!("sheet_crowd2x_{index}_{driver}.png")))?;
        }
    }
    // V1-3: the fog shot with the viewer's unseen cells darkened.
    if !report.fog_cells.is_empty() {
        let mut picture = image::open(directory.join(Shot::Fog.file()))?.to_rgb8();
        for (_, quad) in &report.fog_cells {
            darken_quad(&mut picture, quad);
        }
        for pair in report.fog_circle.windows(2) {
            draw_line(&mut picture, pair[0], pair[1], [255, 220, 0]);
        }
        if let (Some(first), Some(last)) = (report.fog_circle.first(), report.fog_circle.last()) {
            draw_line(&mut picture, *last, *first, [255, 220, 0]);
        }
        if let Some([from, to]) = report.fog_cut {
            draw_line(&mut picture, from, to, [0, 230, 255]);
        }
        picture.save(directory.join(format!("sheet_fogcells_{driver}.png")))?;
    }
    let Some(target) = std::env::var_os(EVIDENCE_VAR) else {
        return Ok(());
    };
    let target = PathBuf::from(target);
    std::fs::create_dir_all(&target)?;
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if name.starts_with("sheet_") || name.starts_with("shot_") {
            let kept = if name.starts_with("shot_") {
                name.replace("shot_", &format!("shot_{driver}_"))
            } else {
                name
            };
            std::fs::copy(&path, target.join(kept))?;
        }
    }
    Ok(())
}

/// Halves the brightness of the pixels of `picture` inside the convex quad `quad` (window
/// pixels, in order round it): the evidence overlay of an unseen cell (V1-3).
fn darken_quad(picture: &mut image::RgbImage, quad: &[[f32; 2]; 4]) {
    let xs = quad.iter().map(|corner| corner[0]);
    let ys = quad.iter().map(|corner| corner[1]);
    let (low_x, high_x) = (
        xs.clone().fold(f32::MAX, f32::min),
        xs.fold(f32::MIN, f32::max),
    );
    let (low_y, high_y) = (
        ys.clone().fold(f32::MAX, f32::min),
        ys.fold(f32::MIN, f32::max),
    );
    if low_x < 0.0 || low_y < 0.0 {
        return;
    }
    let side = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    for y in low_y as u32..=(high_y as u32).min(picture.height() - 1) {
        for x in low_x as u32..=(high_x as u32).min(picture.width() - 1) {
            let point = [x as f32 + 0.5, y as f32 + 0.5];
            let sides: Vec<f32> = (0..4)
                .map(|index| side(quad[index], quad[(index + 1) % 4], point))
                .collect();
            if sides.iter().all(|value| *value >= 0.0) || sides.iter().all(|value| *value <= 0.0) {
                let pixel = picture.get_pixel_mut(x, y);
                pixel.0 = pixel.0.map(|channel| channel / 2);
            }
        }
    }
}

/// Draws a 1-pixel line of `colour` from `from` to `to` (window pixels) on `picture`.
fn draw_line(picture: &mut image::RgbImage, from: [f32; 2], to: [f32; 2], colour: [u8; 3]) {
    let steps = distance(from, to).ceil().max(1.0) as u32;
    for step in 0..=steps {
        let share = step as f32 / steps as f32;
        let at = [
            from[0] + (to[0] - from[0]) * share,
            from[1] + (to[1] - from[1]) * share,
        ];
        let (x, y) = (at[0].round(), at[1].round());
        if x >= 0.0 && y >= 0.0 && x < picture.width() as f32 && y < picture.height() as f32 {
            picture.put_pixel(x as u32, y as u32, image::Rgb(colour));
        }
    }
}

/// Area in square pixels of a convex quad.
fn quad_area(quad: &[[f32; 2]; 4]) -> f32 {
    (0..4)
        .map(|index| {
            let (a, b) = (quad[index], quad[(index + 1) % 4]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f32>()
        .abs()
        / 2.0
}

/// The largest ratio of projected areas between two overlay cells that share a side (V2-1: a
/// grid of 1-unit cells on the ground projects to quads of slowly varying size).
fn worst_neighbour_ratio(cells: &[([i32; 2], [[f32; 2]; 4])]) -> f32 {
    let mut worst = 1.0_f32;
    for (cell, quad) in cells {
        for (other, other_quad) in cells {
            let apart = (cell[0] - other[0]).abs() + (cell[1] - other[1]).abs();
            if apart == 1 {
                let (a, b) = (quad_area(quad), quad_area(other_quad));
                worst = worst.max(a.max(b) / a.min(b).max(1e-3));
            }
        }
    }
    worst
}

/// Median, over every ray, of the luminance the look adds to the bare floor at `share` of the
/// radius (A2-1 on a textured floor): the floor's own light, which varies under the area since
/// the map-look plan's macro texture, decals and doodads (`2026-12-16-map-look.md`), cancels.
fn ring_change(
    area: &AreaShot,
    (whole, bare): (&image::RgbImage, &image::RgbImage),
    share: f32,
) -> f32 {
    let index =
        ((share - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32).round() as usize;
    let mut values: Vec<f32> = area
        .rays
        .iter()
        .filter_map(|ray| {
            let look = pixel_at(whole, ray[index])?;
            let floor = pixel_at(bare, ray[index])?;
            Some(luminance(look) - luminance(floor))
        })
        .collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Median luminance of the whole look over every ray at `share` of the radius (A2-1).
fn ring_luminance(area: &AreaShot, whole: &image::RgbImage, share: f32) -> f32 {
    let index =
        ((share - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32).round() as usize;
    let mut values: Vec<f32> = area
        .rays
        .iter()
        .filter_map(|ray| pixel_at(whole, ray[index]).map(luminance))
        .collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Pixels the tether changes either side of the window point `at`, across the line `along`
/// (unit window vector): `(left, right)`, each counted until the first unchanged pixel.
fn across(with: &image::RgbImage, without: &image::RgbImage, at: Vec2, along: Vec2) -> (u32, u32) {
    let normal = along.perp();
    let reach = |sign: f32| {
        (1..40_u32)
            .take_while(|step| {
                changed_at(
                    with,
                    without,
                    (at + normal * sign * *step as f32).to_array(),
                )
            })
            .count() as u32
    };
    (reach(1.0), reach(-1.0))
}

/// Luminance (Rec. 709 weights on the display values) of a pixel, 0 to 255.
fn luminance(pixel: [u8; 3]) -> f32 {
    0.2126 * f32::from(pixel[0]) + 0.7152 * f32::from(pixel[1]) + 0.0722 * f32::from(pixel[2])
}

/// The pixel of `picture` at window point `at`, if inside.
fn pixel_at(picture: &image::RgbImage, at: [f32; 2]) -> Option<[u8; 3]> {
    let (x, y) = (at[0].round(), at[1].round());
    (x >= 0.0 && y >= 0.0 && x < picture.width() as f32 && y < picture.height() as f32)
        .then(|| picture.get_pixel(x as u32, y as u32).0)
}

/// E1-5 for `area`: the median luminance change of the whole look against the bare floor in the
/// band [`EDGE_BAND_PX`] just inside the projected radius, over every ray; and the pixels the
/// whole look changes more than [`OUTSIDE_SPILL_PX`] outside it along the near half's rays.
fn edge_visibility(
    area: &AreaShot,
    whole: &image::RgbImage,
    bare: &image::RgbImage,
) -> (f32, usize) {
    let at_radius =
        ((1.0 - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32).round() as usize;
    // Spill is sought out to SPILL_REACH radii: farther lie the staged units at
    // SPOT_CLEARANCE and their shadows.
    let spill_end = ((SPILL_REACH - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32)
        .round() as usize;
    let mut band = Vec::new();
    let mut spill = 0;
    for ray in &area.rays {
        let edge = ray[at_radius];
        for (index, at) in ray.iter().enumerate() {
            let from_edge = distance(*at, edge);
            if index <= at_radius && from_edge <= EDGE_BAND_PX {
                if let (Some(a), Some(b)) = (pixel_at(whole, *at), pixel_at(bare, *at)) {
                    band.push((luminance(a) - luminance(b)).abs());
                }
            }
            // The near half: rays running down the window, towards the camera.
            let near = ray[RAY_SAMPLES - 1][1] > ray[0][1];
            if near
                && index > at_radius
                && index <= spill_end
                && from_edge > OUTSIDE_SPILL_PX
                && changed_at(whole, bare, *at)
            {
                spill += 1;
            }
        }
    }
    band.sort_by(f32::total_cmp);
    let median = band.get(band.len() / 2).copied().unwrap_or(0.0);
    (median, spill)
}

/// Most change, 0 to 255 in any channel, between neighbouring pixels across an area's fog cut
/// of the look's change of the floor, averaged along the cut (N-2).
const CUT_STEP_LEVELS: f32 = 24.0;

/// The look's change of the floor (`with` against `without`, per channel) across the fog cut,
/// one pixel apart along the paths of `profiles` (window-pixel ends, all across the cut from
/// the same distance before it), averaged over the paths so the look's own texture evens out
/// and what is left is the cut's profile: a ruled cut steps the look's whole strength at once,
/// a soft one ramps. Returns the profile's samples, `[r, g, b]` change in levels.
fn cut_profile(
    profiles: &[[[f32; 2]; 2]],
    with: &image::RgbImage,
    without: &image::RgbImage,
) -> Vec<[f32; 3]> {
    let count = profiles
        .iter()
        .map(|[from, to]| {
            Vec2::from_array(*from)
                .distance(Vec2::from_array(*to))
                .ceil() as usize
        })
        .min()
        .unwrap_or(0)
        .max(1);
    let paths = profiles.len().max(1) as f32;
    (0..=count)
        .map(|index| {
            let mut sum = [0.0_f32; 3];
            for [from, to] in profiles {
                let at = Vec2::from_array(*from)
                    .lerp(Vec2::from_array(*to), index as f32 / count as f32)
                    .to_array();
                if let (Some(a), Some(b)) = (pixel_at(with, at), pixel_at(without, at)) {
                    for c in 0..3 {
                        sum[c] += f32::from(a[c]) - f32::from(b[c]);
                    }
                }
            }
            sum.map(|total| total / paths)
        })
        .collect()
}

/// The largest step, in any channel, between neighbouring samples of `profile`.
fn largest_step(profile: &[[f32; 3]]) -> f32 {
    profile
        .windows(2)
        .flat_map(|pair| (0..3).map(move |c| (pair[1][c] - pair[0][c]).abs()))
        .fold(0.0, f32::max)
}

#[test]
fn areas_and_tethers_are_drawn_to_their_published_extent_and_only_where_seen() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let driver = gpu_run::selected_driver().driver;
    let sequences = tempfile::tempdir()?;
    let sequence_report = run_gpu_child("area_link_sequence_child", sequences.path())?;
    keep_evidence(sequences.path(), &sequence_report, &driver.to_string())?;
    // A3-1 (b): the evidence child shows one tether at Abduct's full range.
    let far = sequence_report.tether_far.unwrap_or_else(|| {
        panic!(
            "the evidence child staged a tether at Abduct's full range (victim placed at {:?})",
            sequence_report.far_place
        )
    });
    eprintln!(
        "driver {driver}: full-range tether drawn from {:?} to {:?} ({:.0} px)",
        far[0],
        far[1],
        distance(far[0], far[1])
    );
    let directory = tempfile::tempdir()?;
    let report = run_gpu_child("area_link_child", directory.path())?;
    keep_evidence(directory.path(), &report, &driver.to_string())?;
    let shot = |shot: Shot| -> TestResult<image::RgbImage> {
        Ok(image::open(directory.path().join(shot.file()))?.to_rgb8())
    };

    // Areas: the edge on the radius.
    assert!(
        report.areas.len() >= 2,
        "both area looks were pictured: {report:?}"
    );
    let (critical, bare) = (shot(Shot::AreasCritical)?, shot(Shot::AreasBare)?);
    let whole = shot(Shot::Areas)?;
    let mut looks = BTreeMap::new();
    for area in &report.areas {
        let errors = edge_errors(area, &critical, &bare);
        let worst = errors
            .iter()
            .fold(0.0_f32, |worst, error| worst.max(error.abs()));
        let radius_px =
            distance(area.rays[0][0], area.rays[0][RAY_SAMPLES - 1]) / (RAY_TO - RAY_FROM);
        eprintln!(
            "driver {driver}: area '{}' of radius {} ({radius_px:.1} px): edge errors per ray \
             (px, outside positive) {errors:.1?}; worst {worst:.2}",
            area.look, area.radius
        );
        assert!(
            worst <= EDGE_TOLERANCE_PX,
            "'{}': the Critical edge lies on AreaRadius within {EDGE_TOLERANCE_PX} px: {errors:?}",
            area.look
        );
        looks.insert(area.look.clone(), worst);
        // E1-5: the edge can be seen, and nothing of the look spills past it on the ground.
        let (contrast, spill) = edge_visibility(area, &whole, &bare);
        // A1-4: the display colours at the centre, mid radius and edge, against the bare floor.
        let near = area
            .rays
            .iter()
            .max_by(|a, b| {
                (a[RAY_SAMPLES - 1][1] - a[0][1]).total_cmp(&(b[RAY_SAMPLES - 1][1] - b[0][1]))
            })
            .expect("rays");
        let edge_index =
            ((0.95 - RAY_FROM) / (RAY_TO - RAY_FROM) * (RAY_SAMPLES - 1) as f32).round() as usize;
        let colour = |at: [f32; 2]| (pixel_at(&whole, at), pixel_at(&bare, at));
        eprintln!(
            "driver {driver}: area '{}': edge band median luminance change {contrast:.1} levels \
             (least {EDGE_CONTRAST}); {spill} pixels changed beyond {OUTSIDE_SPILL_PX} px outside \
             on the near half; sRGB (look, bare floor) at the centre {:?}, mid radius {:?}, 0.95 \
             radius {:?}",
            area.look,
            colour(area.centre_px),
            colour(near[0]),
            colour(near[edge_index])
        );
        assert!(
            contrast >= EDGE_CONTRAST,
            "'{}': the edge can be seen: {contrast}",
            area.look
        );
        // A2-1 (WP10 review 2): the outer band no lighter than the body. The light the look adds
        // to the floor is compared, not the pictured light: on the uniform floor the two are the
        // same test, and on the map-look plan's textured floor the floor under the rim can be
        // lighter than under the body by more than the allowance (batch-1219a: 0.92 R stood 6.8
        // levels above 0.5 R pictured, the look darkening the rim more than the body).
        let shares = [0.5, 0.8, 0.92, 0.97];
        let rings = shares.map(|share| ring_luminance(area, &whole, share));
        let floor = shares.map(|share| ring_luminance(area, &bare, share));
        let change = shares.map(|share| ring_change(area, (&whole, &bare), share));
        eprintln!(
            "driver {driver}: area '{}': median luminance over 32 rays at 0.5 R, 0.8 R, 0.92 R, \
             0.97 R: pictured {rings:.1?}, bare floor {floor:.1?}, added by the look {change:.1?}",
            area.look
        );
        assert!(
            change[2] <= change[0] + RIM_ALLOWANCE && change[3] <= change[0] + RIM_ALLOWANCE,
            "'{}': the outer band is no lighter than the body: the look adds {change:?} \
             (pictured {rings:?}, bare floor {floor:?})",
            area.look
        );
        assert_eq!(spill, 0, "'{}': nothing spills past the edge", area.look);
    }
    assert!(looks.len() >= 2, "two different area looks: {looks:?}");

    // The tether: its ends on both bubbles.
    let tether = report.tether.clone().expect("the tether was pictured");
    let (with, without) = (shot(Shot::TetherCritical)?, shot(Shot::TetherBare)?);
    let line = Vec2::from_array(tether.to_centre) - Vec2::from_array(tether.from_centre);
    let steps = line.length().ceil() as usize;
    let along = |index: usize| {
        (Vec2::from_array(tether.from_centre) + line * index as f32 / steps as f32).to_array()
    };
    let changed: Vec<usize> = (0..=steps)
        .filter(|index| changed_at(&with, &without, along(*index)))
        .collect();
    let (Some(first), Some(last)) = (changed.first(), changed.last()) else {
        panic!("the tether changes pixels between the bodies: {tether:?}");
    };
    let (start_error, end_error) = (
        distance(along(*first), tether.from_end),
        distance(along(*last), tether.to_end),
    );
    eprintln!(
        "driver {driver}: tether from {:?} to {:?}: drawn from {:?} to {:?}; end errors \
         {start_error:.2} px and {end_error:.2} px; {} of {} pixels along it changed",
        tether.from_end,
        tether.to_end,
        along(*first),
        along(*last),
        changed.len(),
        steps + 1
    );
    // A2-2 (WP10 review 2): the tongue's width along its middle half, the grip's at the victim,
    // and the colour 1 px inside its edge.
    {
        let whole = shot(Shot::Tether)?;
        let direction = line.normalize_or_zero();
        let start = Vec2::from_array(tether.from_end);
        let end = Vec2::from_array(tether.to_end);
        let length = start.distance(end);
        let mut widths: Vec<u32> = (0..=40)
            .map(|step| {
                let at = start + direction * length * (0.25 + 0.5 * step as f32 / 40.0);
                let (left, right) = across(&whole, &without, at, direction);
                left + right + 1
            })
            .collect();
        widths.sort_unstable();
        let median = widths[widths.len() / 2];
        let grip = (0..=20)
            .map(|step| {
                let at = start + direction * length * (0.8 + 0.2 * step as f32 / 20.0);
                let (left, right) = across(&whole, &without, at, direction);
                left + right + 1
            })
            .max()
            .unwrap_or(0);
        let middle = start + direction * length * 0.5;
        let (left, right) = across(&whole, &without, middle, direction);
        let normal = direction.perp();
        let inside = |reach: u32, sign: f32| {
            pixel_at(
                &whole,
                (middle + normal * sign * reach.saturating_sub(1) as f32).to_array(),
            )
        };
        let edges = [inside(left, 1.0), inside(right, -1.0)];
        let centre = pixel_at(&whole, middle.to_array());
        // A3-1 (WP10 review 3): no narrowing into the victim, visible bulges, and their travel.
        let width_at = |picture: &image::RgbImage, at: Vec2| {
            let (left, right) = across(picture, &without, at, direction);
            left + right + 1
        };
        let at_victim = width_at(&whole, end - direction);
        let profile = |picture: &image::RgbImage| -> Vec<u32> {
            let from = (length * 0.25) as u32;
            let to = (length * 0.75) as u32;
            (from..=to)
                .map(|px| width_at(picture, start + direction * px as f32))
                .collect()
        };
        let first = profile(&whole);
        let later = profile(&shot(Shot::TetherLater)?);
        let (narrowest, widest) = (
            first.iter().copied().min().unwrap_or(0),
            first.iter().copied().max().unwrap_or(0),
        );
        // The travel towards the caster: the shift `d` (pixels, towards the line's start) that
        // best matches the later profile to the first, `later[i] ~ first[i + d]`.
        let mismatch = |shift: usize| {
            let pairs = first.len().saturating_sub(shift);
            (0..pairs)
                .map(|index| later[index].abs_diff(first[index + shift]))
                .sum::<u32>() as f32
                / pairs.max(1) as f32
        };
        let travel = (0..=16)
            .min_by(|a, b| mismatch(*a).total_cmp(&mismatch(*b)))
            .unwrap_or(0);
        let elapsed = report.tether_times[1] - report.tether_times[0];
        let per_80ms = travel as f32 * 0.08 / elapsed.max(1e-3) as f32;
        // The widest bulge of the first shot, and the same bulge in the later one: the widest
        // within 12 px towards the caster of its first place.
        let offset = (length * 0.25) as usize;
        let first_peak = first
            .iter()
            .enumerate()
            .max_by_key(|(_, width)| **width)
            .map_or(0, |(index, _)| index);
        let later_peak = (first_peak.saturating_sub(12)..=first_peak)
            .filter(|index| *index < later.len())
            .max_by_key(|index| later[*index])
            .unwrap_or(first_peak);
        eprintln!(
            "driver {driver}: tether bulges: widths over the middle half from {narrowest} to \
             {widest} px (ratio {:.2}); width 1 px outside the victim's bubble {at_victim} px; \
             travel towards the caster {travel} px over {:.0} ms ({per_80ms:.1} px per 80 ms); \
             the widest bulge at {} px from the caster's end, the same bulge {:.0} ms later at {} px",
            widest as f32 / narrowest.max(1) as f32,
            elapsed * 1000.0,
            first_peak + offset,
            elapsed * 1000.0,
            later_peak + offset
        );
        assert!(
            widest as f32 >= BULGE_RATIO * narrowest.max(1) as f32,
            "the bulges can be seen: {narrowest} to {widest} px"
        );
        assert!(
            at_victim >= median,
            "the tongue does not narrow into the victim: {at_victim} against {median}"
        );
        assert!(
            per_80ms >= BULGE_TRAVEL_PX,
            "the bulges travel towards the caster: {per_80ms} px per 80 ms"
        );
        eprintln!(
            "driver {driver}: tether widths: median {median} px over its middle half, grip {grip} px \
             at the victim (ratio {:.2}); sRGB on the centre line {centre:?}, 1 px inside each edge \
             {edges:?}",
            grip as f32 / median.max(1) as f32
        );
        assert!(
            grip as f32 >= GRIP_WIDTH_RATIO * median as f32,
            "the grip is at least {GRIP_WIDTH_RATIO} times the tongue's width: {grip} / {median}"
        );
        let low = [45_u8, 12, 12];
        let high = [95_u8, 30, 28];
        for edge in edges.iter().flatten() {
            for channel in 0..3 {
                assert!(
                    edge[channel] + TONGUE_EDGE_TOLERANCE >= low[channel]
                        && edge[channel] <= high[channel].saturating_add(TONGUE_EDGE_TOLERANCE),
                    "the tongue is opaque and dark to its edge: {edge:?}"
                );
            }
        }
    }
    // A1-4: the tongue's display colour on its centre line and at its edge, at the middle.
    let middle = along(steps / 2);
    let across = Vec2::from_array(line.to_array()).perp().normalize_or_zero();
    let tether_whole = shot(Shot::Tether)?;
    let mut edge_px = 0.0;
    while edge_px < 20.0
        && changed_at(
            &tether_whole,
            &without,
            (Vec2::from_array(middle) + across * (edge_px + 1.0)).to_array(),
        )
    {
        edge_px += 1.0;
    }
    eprintln!(
        "driver {driver}: tether sRGB at its middle: centre line {:?}, edge ({edge_px} px off the \
         line) {:?}, bare floor {:?}",
        pixel_at(&tether_whole, middle),
        pixel_at(
            &tether_whole,
            (Vec2::from_array(middle) + across * edge_px).to_array()
        ),
        pixel_at(&without, middle)
    );
    assert!(
        start_error <= EDGE_TOLERANCE_PX,
        "the tether starts on its caster's bubble"
    );
    assert!(
        end_error <= EDGE_TOLERANCE_PX,
        "the tether ends on its victim's bubble"
    );

    // Fog: the enemy's storm only where seen; its tether, whose caster is hidden, not at all.
    let fog_area = report
        .fog_area
        .clone()
        .expect("the enemy's area was published");
    let (fog_critical, fog_bare) = (shot(Shot::FogCritical)?, shot(Shot::FogBare)?);
    let (mut seen, mut seen_changed, mut unseen, mut unseen_changed) = (0, 0, 0, 0);
    for (at, sight) in &fog_area.ground {
        match sight {
            Some(true) => {
                seen += 1;
                seen_changed += usize::from(changed_at(&fog_critical, &fog_bare, *at));
            }
            Some(false) => {
                unseen += 1;
                unseen_changed += usize::from(changed_at(&fog_critical, &fog_bare, *at));
            }
            None => {}
        }
    }
    let full = shot(Shot::Fog)?;
    let unseen_full = fog_area
        .ground
        .iter()
        .filter(|(at, sight)| *sight == Some(false) && changed_at(&full, &fog_bare, *at))
        .count();
    let seen_full = fog_area
        .ground
        .iter()
        .filter(|(at, sight)| *sight == Some(true) && changed_at(&full, &fog_bare, *at))
        .count();
    eprintln!(
        "driver {driver}: enemy area across the fog edge: Critical layers change {seen_changed} of \
         {seen} seen ground samples and {unseen_changed} of {unseen} unseen ones; the whole look \
         changes {seen_full} seen and {unseen_full} unseen (cards standing in sight over ground \
         beyond it); looks held {:?} with {} tethers published, {} of them the viewer's",
        report.fog_held, report.fog_links, report.fog_own_links
    );
    eprintln!(
        "driver {driver}: fog edge along a change of ground level (a cliff): {}",
        report.fog_cliff
    );
    // V2-1 (WP10 review 2): the overlay's cells project to quads of slowly varying size.
    let ratio = worst_neighbour_ratio(&report.fog_cells);
    eprintln!(
        "driver {driver}: fog overlay: {} unseen cells on the map, worst neighbour area ratio \
         {ratio:.2}",
        report.fog_cells.len()
    );
    assert!(
        !report.fog_cells.is_empty(),
        "the overlay shows unseen cells"
    );
    assert!(
        ratio <= 2.0,
        "the overlay's cells are a ground grid: {ratio}"
    );
    assert!(
        seen > 20 && unseen > 20,
        "the area lies across the fog edge: {seen} / {unseen}"
    );
    assert_eq!(
        unseen_changed, 0,
        "nothing of an enemy's area is drawn where the viewer does not see"
    );
    // N-2 of plan `2026-12-02-small-fixes-round` (B-132): the cut fades out over the seen
    // side; along every path across it the look's change of the floor steps by at most
    // CUT_STEP_LEVELS between neighbouring pixels.
    let profile = cut_profile(&report.fog_cut_profiles, &full, &fog_bare);
    let step = largest_step(&profile);
    let deepest = profile
        .iter()
        .flat_map(|change| change.iter().map(|level| level.abs()))
        .fold(0.0_f32, f32::max);
    eprintln!(
        "driver {driver}: enemy area's fog cut: {} paths across it; the look's change averaged \
         along the cut reaches {deepest:.0} levels and steps by at most {step:.1} levels between \
         neighbouring pixels (most {CUT_STEP_LEVELS}); profile {:?}; paths (window px) {:?}",
        report.fog_cut_profiles.len(),
        profile
            .iter()
            .map(|change| change.map(f32::round))
            .collect::<Vec<_>>(),
        report.fog_cut_profiles
    );
    assert!(
        !report.fog_cut_profiles.is_empty(),
        "the enemy area is cut by the fog with room for a path across the cut"
    );
    assert!(
        deepest > CUT_STEP_LEVELS,
        "the look changes the floor across the cut by more than one allowed step: {deepest}"
    );
    assert!(
        step <= CUT_STEP_LEVELS,
        "the fog cut fades out, no ruled edge: a step of {step} levels"
    );
    // The cut fails closed: a straight cut across the fog's staircase of cells gives up the seen
    // ground nearest the edge (Amendment 20), and the Critical floor is faint inside the rim, so
    // the seen side is judged on the whole look, a quarter at least.
    assert!(
        seen_full * 4 > seen,
        "the enemy's area is drawn where the viewer sees it"
    );
    assert!(
        report.fog_links > report.fog_own_links,
        "the enemy's tether was published"
    );
    assert_eq!(
        report.fog_held.1, report.fog_own_links,
        "only the viewer's own tethers are drawn, none whose ends the viewer does not see"
    );
    Ok(())
}

/// Unit check of the shot list.
#[test]
fn every_shot_belongs_to_one_stage() {
    assert_eq!(shot_count(), 10);
    assert_eq!(shot_at(0), (0, Shot::Areas));
    assert_eq!(shot_at(3), (1, Shot::Tether));
    assert_eq!(shot_at(9), (2, Shot::FogBare));
    assert_eq!(shot_at(4), (1, Shot::TetherLater));
}

// --- WP11, F1: Fungal Growth -------------------------------------------------------------------
//
// The Fungal Growth child (plan WP11, Amendment 24): a presentable stand-in gets copies of every
// ability a shipped block names a `Missile` look for (Fungal Growth's), with those looks. The
// viewer's stand-in casts it on a group of enemy stand-ins on open ground in sight, and an enemy
// stand-in standing in the fog casts it at the edge of the viewer's sight at the same moment.
// The child pictures every 40 ms frame round both targets and the whole window every
// [`FUNGAL_BATTLE_EVERY`] frames, and reports per frame the missile looks held, the impacts
// laid and the named status looks held. The parent checks that the viewer's missile held a
// look in flight, that both missiles landed an impact (the enemy's seen in part), that the
// struck units wore the affliction, and that no missile look was held before the casts.

/// Seconds the Fungal Growth child pictures after the casts: the flight, the impact, the whole
/// status and its look's exit, so the late frames show the rim alone once the ground stain has
/// faded (plan `2026-11-17-effect-snapshot-identity`, review round 1).
const FUNGAL_SECONDS: f64 = 5.0;
/// Frames between two whole-window pictures of the Fungal Growth child.
const FUNGAL_BATTLE_EVERY: u32 = 10;
/// Enemy stand-ins round the viewer's Fungal Growth target.
const FUNGAL_VICTIMS: usize = 4;
/// Enemy stand-ins round the storm stand-in's target (WP5).
const STORM_VICTIMS: usize = 2;
/// Seconds after a victim first bears its named status by which its look has come in (the
/// slow's own onset flash is over by then, WP5).
const NAMED_COME_IN: f32 = 0.4;
/// Least rim strength of a victim wearing the named look, pulsing (a beat's trough is half
/// its strength, WP5).
const NAMED_RIM_FLOOR: f32 = 0.2;
/// Largest difference per colour channel between a victim's rim and the named look's rim.
const NAMED_RIM_TOLERANCE: f32 = 0.02;

/// The statuses the effect tree of ability `spec` applies, walking sets, searches,
/// persistents, missiles and displacements (at most a few hundred nodes).
fn applied_statuses(
    spells: &sim_core::catalog::SpellCatalog,
    spec: &sim_types::AbilitySpec,
) -> Vec<sim_types::StatusId> {
    use sim_core::catalog::EffectNode;
    let sim_types::AbilityEffectSpec::Effect(name) = &spec.effect else {
        return Vec::new();
    };
    let mut stack: Vec<_> = spells.effect_id(name).into_iter().collect();
    let mut statuses = Vec::new();
    let mut visited = 0;
    while let Some(id) = stack.pop() {
        visited += 1;
        let Some(node) = spells.node(id).filter(|_| visited <= 256) else {
            continue;
        };
        match node.kind {
            EffectNode::Set { first, len } => {
                stack.extend((0..len).filter_map(|index| spells.set_child(first, index)));
            }
            EffectNode::Search { child, .. } | EffectNode::EnumPassengers { child } => {
                stack.push(child);
            }
            EffectNode::Persistent {
                initial, periodic, ..
            } => stack.extend(initial.into_iter().chain(periodic)),
            EffectNode::LaunchMissile { impact, .. } => stack.push(impact),
            EffectNode::Displace { on_land, .. } => stack.extend(on_land),
            EffectNode::ApplyStatus { status, .. } => statuses.push(status),
            _ => {}
        }
    }
    statuses
}

/// The storm stand-in of the Fungal Growth child (WP5, B-122): a shipped ability whose caster's
/// block names an `Area` look and whose tree applies a status published as a kind the named
/// status (`defaults.status_by_name`) is also published as, with no named look of its own (the
/// Psionic Storm analogue beside Fungal Growth). Found by data, never by name (C5).
fn storm_stand_in(world: &SimWorld, looks: &EffectCatalog) -> Option<sim_types::AbilitySpec> {
    let spells = world.catalog.spells();
    let named: Vec<sim_types::StatusId> = looks
        .defaults
        .status_by_name
        .keys()
        .filter_map(|name| spells.status_id(name))
        .collect();
    let kinds: Vec<sim_types::StatusKind> = named
        .iter()
        .filter_map(|id| spells.status(*id))
        .flat_map(|status| status.spec.presentation.iter().copied())
        .collect();
    let area = |look: &str| {
        looks
            .effect_id(look)
            .and_then(|id| looks.effect(id))
            .is_some_and(|effect| effect.event == client::effects::catalog::schema::EventKind::Area)
    };
    world.catalog.archetypes().find_map(|arch| {
        arch.effects
            .abilities
            .iter()
            .filter(|(_, look)| area(look))
            .filter_map(|(name, _)| arch.abilities.iter().find(|spec| spec.name == *name))
            .find(|spec| {
                let applied = applied_statuses(spells, spec);
                !applied.is_empty()
                    && applied.iter().all(|id| !named.contains(id))
                    && applied.iter().any(|id| {
                        spells.status(*id).is_some_and(|status| {
                            status
                                .spec
                                .presentation
                                .iter()
                                .any(|kind| kinds.contains(kind))
                        })
                    })
            })
            .cloned()
    })
}

/// Gives a presentable ground unit type copies of every ability a shipped block names a
/// `Missile` look for, with those looks, and of the [`storm_stand_in`] without its look (its
/// victims are what is measured); returns it, the missile abilities' indices and the storm
/// stand-in's.
fn missile_caster_type(world: &mut SimWorld) -> (UnitTypeId, Vec<u8>, u8) {
    let root = client::ResolvedAssetsRoot::resolve().expect("the assets root resolves");
    let looks = EffectCatalog::load(
        &root
            .as_path()
            .join(client::effects::catalog::EFFECTS_CATALOG_PATH),
        root.as_path(),
    )
    .expect("the shipped vocabulary loads");
    let missile = |look: &str| {
        looks
            .effect_id(look)
            .and_then(|id| looks.effect(id))
            .is_some_and(|effect| {
                effect.event == client::effects::catalog::schema::EventKind::Missile
            })
    };
    let copied: Vec<(sim_types::AbilitySpec, String)> = world
        .catalog
        .archetypes()
        .flat_map(|arch| {
            arch.effects
                .abilities
                .iter()
                .filter(|(_, look)| missile(look))
                .filter_map(|(name, look)| {
                    arch.abilities
                        .iter()
                        .find(|spec| spec.name == *name)
                        .map(|spec| (spec.clone(), look.clone()))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!copied.is_empty(), "a shipped block names a missile look");
    let storm = storm_stand_in(world, &looks)
        .expect("a shipped area applies a status of the named status's kind");
    let id = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == MoverType::Ground
                && arch.modes.is_empty()
                && arch.abilities.is_empty()
                && presentable(&assets(), &arch.slug)
        })
        .map(|arch| arch.unit_type_id)
        .next()
        .expect("the catalog ships a presentable ground unit");
    let archetype = world
        .catalog
        .get_mut(id)
        .expect("invariant: the type was just found in this catalog");
    archetype.max_energy = SimScalar::from_num(1000);
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    let mut indices = Vec::new();
    for (spec, look) in copied {
        indices.push(u8::try_from(archetype.abilities.len()).expect("a few abilities"));
        archetype.effects.abilities.insert(spec.name.clone(), look);
        archetype.abilities.push(spec);
    }
    let storm_index = u8::try_from(archetype.abilities.len()).expect("a few abilities");
    archetype.abilities.push(storm);
    (id, indices, storm_index)
}

/// Sets the Fungal Growth child up once the camera is still, and orders both casts.
fn set_up_fungal(
    staging: &mut Staging,
    session: &mut BattleSession,
    fog: &BattleFog,
    camera: (&Camera, &GlobalTransform),
    target: Vec2,
) {
    let sim = session.world_mut().expect("a ready session has a world");
    let (kind, indices, storm) = missile_caster_type(sim);
    // The staged casters' own sight (plan `2026-11-20-resource-footprints` Amendment 4): see
    // the fog edge below. The victims are of the same type and the enemy's; their sight does
    // not change the viewer's fog.
    sim.catalog
        .get_mut(kind)
        .expect("invariant: the stand-in type was just made in this catalog")
        .sight_radius = SimScalar::from_num(FUNGAL_CASTER_SIGHT);
    let ability = indices[0];
    staging.caster_type = Some(kind);
    let visible = on_screen(sim, camera);
    // WP5: the storm stand-in's victims, cast on by a second caster of the viewer at once. The
    // caster stands within the ability's range of its target, so it does not walk.
    let storm_range = sim
        .catalog
        .get(kind)
        .ok()
        .and_then(|arch| arch.abilities.get(usize::from(storm)))
        .map_or(4.0, |spec| spec.cast_range.to_f32());
    let storm_place = |spots: &[Vec2]| {
        let towards = (spots[3] - spots[1]).normalize_or_zero();
        spots[1] + towards * spots[1].distance(spots[3]).min(storm_range - 1.0).max(2.5)
    };
    let spots = find_spots(sim, fog, target, 4, 5.0, &visible);
    let storm_at = storm_place(&spots);
    // The fog is measured before the viewer's two casters stand, so neither caster's sight may
    // reach the ground sampled round the edge (plan `2026-11-20-resource-footprints`
    // Amendment 4): the Fungal Growth caster anywhere on its way from its place towards its
    // target, the storm caster at its place. On the re-laid base the only fog edge on screen is
    // at (18.88, 7.26), 5.73 world units from the storm caster's place, so the stand-in's
    // shipped sight of 8 would cross it; the staged casters see FUNGAL_CASTER_SIGHT world units,
    // and the edge is kept FUNGAL_CASTER_SIGHT + FUNGAL_FOG_REACH + SIGHT_CELL_MARGIN = 4.41
    // world units clear of them. The viewer's sight at the edge is the shipped battle's.
    let radius = staged_sight_radius(sim, kind);
    let sight = [(spots[2], spots[0]), (storm_at, storm_at)].map(|(from, to)| StagedSight {
        from,
        to,
        radius,
    });
    let edge = fog_edges(sim, fog, target, false, |point| {
        visible(point) && sight.iter().all(|reach| reach.clear_of(point))
    })
    .next()
    .expect("the viewer's sight ends on screen beyond the staged casters' sight");
    drop(visible);
    staging.report.fungal_sight = sight
        .iter()
        .map(|reach| (reach.from.to_array(), reach.to.to_array(), reach.radius))
        .collect();
    let caster = spawn_still(sim, kind, VIEWER, spots[2]);
    for index in 0..FUNGAL_VICTIMS {
        let angle = index as f32 * std::f32::consts::TAU / FUNGAL_VICTIMS as f32;
        let victim = spawn_still(sim, kind, ENEMY, spots[0] + Vec2::from_angle(angle) * 0.9);
        staging.fungal_victims.push(victim);
    }
    let storm_caster = spawn_still(sim, kind, VIEWER, storm_at);
    for index in 0..STORM_VICTIMS {
        let angle = index as f32 * std::f32::consts::TAU / STORM_VICTIMS as f32;
        let victim = spawn_still(sim, kind, ENEMY, spots[1] + Vec2::from_angle(angle) * 0.6);
        staging.storm_victims.push(victim);
    }
    let cast_at = |sim: &mut SimWorld, unit: EntityId, ability: u8, at: Vec2| {
        sim.entities
            .get_mut(&unit)
            .expect("the caster stands")
            .issue_order(
                UnitOrder::CastAbility {
                    ability_index: ability,
                    target_pos: Some(sim_position(at)),
                    target_entity: None,
                },
                false,
            )
            .expect("the cast is admitted");
    };
    let cast = |sim: &mut SimWorld, unit: EntityId, at: Vec2| cast_at(sim, unit, ability, at);
    cast(sim, caster, spots[0]);
    cast_at(sim, storm_caster, storm, spots[1]);
    let (edge, enemy_at, _) = edge;
    let enemy = spawn_still(sim, kind, ENEMY, enemy_at);
    cast(sim, enemy, edge);
    staging.fungal_edge = Some(edge);
    staging.report.fungal_fog_edge = Some(edge.to_array());
    staging.report.fungal_fog_ground = fog_ground(sim, fog, camera, edge);
    staging.caster = Some(caster);
    staging.spots = spots;
}

/// World units round the enemy's missile's target sampled for the fog check (review 1, E1-3):
/// the impact's reach and a margin.
const FUNGAL_FOG_REACH: f32 = 2.0;

/// Sight radius of the Fungal Growth child's staged casters, world units (plan
/// `2026-11-20-resource-footprints` Amendment 4): below the shipped stand-in's 8, so the storm
/// caster's sight stays off the only fog edge on screen of the re-laid base.
const FUNGAL_CASTER_SIGHT: i32 = 1;

/// World units added to a staged viewer unit's sight radius when the fog edge is kept clear of
/// it: the diagonal of one vision cell (the fog is kept per cell), so a cell the sight circle
/// touches is counted seen.
const SIGHT_CELL_MARGIN: f32 = std::f32::consts::SQRT_2;

/// Where a staged viewer unit's sight may reach (plan `2026-11-20-resource-footprints`
/// Amendment 4): a disc of `radius` world units round any point of the segment from `from` to
/// `to`, map `x, y`.
struct StagedSight {
    from: Vec2,
    to: Vec2,
    radius: f32,
}

impl StagedSight {
    /// Whether the fog samples round an edge at `point` ([`FUNGAL_FOG_REACH`]) lie beyond this
    /// sight by at least [`SIGHT_CELL_MARGIN`].
    fn clear_of(&self, point: Vec2) -> bool {
        self.distance_to(point) > self.radius + FUNGAL_FOG_REACH + SIGHT_CELL_MARGIN
    }

    /// World units from `point` to the nearest point of the segment.
    fn distance_to(&self, point: Vec2) -> f32 {
        let span = self.to - self.from;
        let along = if span.length_squared() > 0.0 {
            ((point - self.from).dot(span) / span.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self.from + span * along).distance(point)
    }
}

/// World units of sight of a viewer unit of `kind`: the type's sight radius with the viewer's
/// upgrades.
fn staged_sight_radius(world: &SimWorld, kind: UnitTypeId) -> f32 {
    let archetype = world
        .catalog
        .get(kind)
        .expect("the caster type is in the catalog");
    world.effective_sight_radius(archetype, VIEWER).to_f32()
}

/// Ground samples every 0.1 world units within [`FUNGAL_FOG_REACH`] of `centre`: window pixel
/// and whether the viewer sees the ground there, `None` within [`FOG_MARGIN`] of a fog cell
/// edge.
fn fog_ground(
    world: &SimWorld,
    fog: &BattleFog,
    camera: (&Camera, &GlobalTransform),
    centre: Vec2,
) -> Vec<([f32; 2], Option<bool>)> {
    let step = 0.1;
    let reach = (FUNGAL_FOG_REACH / step) as i32;
    let mut ground = Vec::new();
    for row in -reach..=reach {
        for column in -reach..=reach {
            let offset = Vec2::new(column as f32, row as f32) * step;
            if offset.length() > FUNGAL_FOG_REACH {
                continue;
            }
            let point = centre + offset;
            let seen = fog.sees(point.x, point.y);
            let firm = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .iter()
                .all(|(dx, dy)| {
                    fog.sees(point.x + dx * FOG_MARGIN, point.y + dy * FOG_MARGIN) == seen
                });
            ground.push((project(world, camera, point), firm.then_some(seen)));
        }
    }
    ground
}

/// What the enemy's missile changed round its target over the sequence (review 1, E1-3): the
/// most seen and unseen ground samples any frame changed against the first, the frame of the
/// most seen ones, and the samples in crop pixels.
struct FogChange {
    seen: usize,
    unseen: usize,
    total: (usize, usize),
    peak_frame: usize,
}

/// Measures [`FogChange`] over the `fungal_fog` crops and writes the overlay of the fog cells
/// (seen samples green, unseen red, changed ones bright) on the peak frame.
fn fungal_fog_change(
    directory: &Path,
    report: &Report,
    driver: &str,
) -> TestResult<Option<FogChange>> {
    let (Some(origin), Some(files)) = (
        report.fungal_fog_crop,
        report
            .sequences
            .iter()
            .find(|(key, _)| key == "fungal_fog")
            .map(|(_, files)| files),
    ) else {
        return Ok(None);
    };
    let local = |at: [f32; 2]| [at[0] - origin[0] as f32, at[1] - origin[1] as f32];
    let first = image::open(directory.join(&files[0]))?.to_rgb8();
    let mut change = FogChange {
        seen: 0,
        unseen: 0,
        total: (0, 0),
        peak_frame: 0,
    };
    change.total = report
        .fungal_fog_ground
        .iter()
        .fold((0, 0), |(seen, unseen), (_, sight)| match sight {
            Some(true) => (seen + 1, unseen),
            Some(false) => (seen, unseen + 1),
            None => (seen, unseen),
        });
    for (index, file) in files.iter().enumerate().skip(1) {
        let frame = image::open(directory.join(file))?.to_rgb8();
        let (mut seen, mut unseen) = (0, 0);
        for (at, sight) in &report.fungal_fog_ground {
            let changed = changed_at(&frame, &first, local(*at));
            match sight {
                Some(true) => seen += usize::from(changed),
                Some(false) => unseen += usize::from(changed),
                None => {}
            }
        }
        if seen > change.seen {
            change.seen = seen;
            change.peak_frame = index;
        }
        change.unseen = change.unseen.max(unseen);
    }
    let peak = image::open(directory.join(&files[change.peak_frame]))?.to_rgb8();
    let mut overlay = peak.clone();
    for (at, sight) in &report.fungal_fog_ground {
        let [x, y] = local(*at);
        if x < 0.0 || y < 0.0 || x >= overlay.width() as f32 || y >= overlay.height() as f32 {
            continue;
        }
        let changed = changed_at(&peak, &first, [x, y]);
        let colour = match (sight, changed) {
            (Some(true), false) => [40, 140, 40],
            (Some(true), true) => [80, 255, 80],
            (Some(false), false) => [140, 40, 40],
            (Some(false), true) => [255, 60, 60],
            (None, _) => continue,
        };
        overlay.put_pixel(x as u32, y as u32, image::Rgb(colour));
    }
    overlay.save(directory.join(format!("sheet_fungal_fog_overlay_{driver}.png")))?;
    Ok(Some(change))
}

/// The crops the Fungal Growth child writes this frame: round the viewer's target and round the
/// fog edge every frame, the whole window every [`FUNGAL_BATTLE_EVERY`] frames.
fn fungal_frame(
    staging: &mut Staging,
    session: &BattleSession,
    camera: (&Camera, &GlobalTransform),
    frame: u32,
) -> Vec<(PathBuf, [u32; 4])> {
    let sim = session.world().expect("a ready session has a world");
    let mut wanted = vec![("fungal_own".to_owned(), staging.spots[0])];
    if let Some(edge) = staging.fungal_edge {
        wanted.push(("fungal_fog".to_owned(), edge));
    }
    let mut crops = Vec::new();
    for (key, at) in wanted {
        let [x, y] = project(sim, camera, at);
        let file = format!("seq_{key}_{frame:03}.png");
        let left = (x - CROP[0] as f32 / 2.0).max(0.0) as u32;
        let top = (y - CROP[1] as f32 / 2.0).max(0.0) as u32;
        crops.push((staging.directory.join(&file), [left, top, CROP[0], CROP[1]]));
        if key == "fungal_fog" {
            staging.report.fungal_fog_crop = Some([left, top]);
        }
        note(&mut staging.report, &key, file);
    }
    if frame.is_multiple_of(FUNGAL_BATTLE_EVERY) {
        let file = format!("seq_fungal_battle_{frame:03}.png");
        crops.push((
            staging.directory.join(&file),
            [0, 0, u32::MAX / 4, u32::MAX / 4],
        ));
        note(&mut staging.report, "fungal_battle", file);
    }
    crops
}

/// Records, every frame of the Fungal Growth child's sequence, the missile looks held, the
/// missile impacts laid and the named status looks held so far, and each victim's shell
/// (WP5).
fn record_fungal(
    mut staging: ResMut<'_, Staging>,
    looks: Res<'_, AreaLooks>,
    runtime: Option<Res<'_, EffectRuntime>>,
    catalog: Option<Res<'_, EffectCatalog>>,
    tables: Option<Res<'_, UnitEffectTables>>,
    time: Res<'_, Time<Virtual>>,
    shells: VictimShells<'_, '_>,
) {
    let Phase::Sequence { since, .. } = staging.phase else {
        return;
    };
    if !staging.fungal {
        return;
    }
    let (Some(runtime), Some(catalog), Some(tables)) = (runtime, catalog, tables) else {
        return;
    };
    let kind = staging.caster_type.expect("made");
    let impacts: u32 = catalog
        .effects
        .iter()
        .filter_map(|effect| effect.impact)
        .map(|impact| runtime.spawned_of(impact))
        .sum();
    // The named status looks held so far (WP5: Fungal Growth's look is named by its status).
    let afflictions: u32 = catalog
        .defaults
        .status_by_name
        .values()
        .map(|look| runtime.spawned_of(*look))
        .sum();
    debug_assert!(tables
        .status(kind, sim_types::StatusKind::DamageOverTime)
        .is_none());
    let at = (time.elapsed_secs_f64() - since) as f32;
    staging
        .report
        .fungal
        .push((at, looks.missiles().0, impacts, afflictions));
    if let Some(rim) = catalog
        .defaults
        .status_by_name
        .values()
        .next()
        .and_then(|look| catalog.effect(*look))
        .and_then(|effect| {
            effect.layers.iter().find_map(|layer| match &layer.block {
                client::effects::catalog::Block::Shell(look) if layer.held => Some(look.rim),
                _ => None,
            })
        })
    {
        staging.report.named_rim = rim.to_array();
    }
    let victims: Vec<(bool, EntityId)> = staging
        .fungal_victims
        .iter()
        .map(|id| (true, *id))
        .chain(staging.storm_victims.iter().map(|id| (false, *id)))
        .collect();
    let frame = victims
        .into_iter()
        .map(|(fungal, id)| shells.of(id, fungal, &tables))
        .collect();
    staging.report.victim_shells.push((at, frame));
}

/// What [`record_fungal`] reads of a victim's bubble (WP5).
#[derive(bevy::ecs::system::SystemParam)]
struct VictimShells<'w, 's> {
    session: Option<Res<'w, BattleSession>>,
    entities: Option<Res<'w, client::scene_controller::RenderEntityMap>>,
    bubbles: Query<
        'w,
        's,
        (
            &'static MeshMaterial3d<client::bubble_shader::BubbleDomeMaterial>,
            Option<&'static client::effects::stance::StanceTrack>,
        ),
    >,
    materials: Option<Res<'w, Assets<client::bubble_shader::BubbleDomeMaterial>>>,
}

impl VictimShells<'_, '_> {
    /// The shell victim `id` draws now, and what the presented frame publishes on it.
    fn of(&self, id: EntityId, fungal: bool, tables: &UnitEffectTables) -> VictimShell {
        let statuses = self
            .session
            .as_deref()
            .map_or(&[][..], |session| session.frames.presented_statuses());
        let borne: Vec<_> = statuses.iter().filter(|view| view.entity == id).collect();
        let bubble = self
            .entities
            .as_deref()
            .and_then(|map| map.get(id))
            .and_then(|entity| self.bubbles.get(entity).ok());
        let rim = bubble
            .and_then(|(material, _)| {
                self.materials
                    .as_deref()
                    .and_then(|materials| materials.get(&material.0))
            })
            .map_or([0.0; 4], |material| material.shell.rim.to_array());
        VictimShell {
            fungal,
            named: borne
                .iter()
                .any(|view| tables.named_status(view.status).is_some()),
            any_status: !borne.is_empty(),
            rim,
            held: bubble
                .and_then(|(_, track)| track)
                .map_or(0, |track| track.named.iter().flatten().count()),
        }
    }
}

/// Age, in seconds, at which the viewer's Fungal Growth impact is pictured with the clock
/// stopped (WP6): its `Critical` ring has reached the search's radius (its `front` curve gets
/// there at 0.18 s of 0.45) and is still at nine tenths of its strength.
const IMPACT_AGE: f64 = 0.18;
/// World units from the aimed point within which a laid impact counts as the viewer's.
const IMPACT_NEAR: f32 = 1.0;
/// Nearest sample of an impact's ray, in radii (the ring starts at 0.35 radii).
const IMPACT_RAY_FROM: f32 = 0.2;
/// Radii from which a ray's samples count towards the ring's band: beyond the victims' own
/// looks, which reach about 0.62 radii (0.9 out plus a body of 0.5, over 2.25).
const IMPACT_BAND_FROM: f32 = 0.7;
/// The plan's tolerance on the impact's centre, window pixels (WP6).
const IMPACT_CENTRE_TOLERANCE_PX: f32 = 2.0;
/// The impact shots' files.
const IMPACT_CRITICAL_FILE: &str = "shot_fungal_impact_critical.png";
const IMPACT_BARE_FILE: &str = "shot_fungal_impact_bare.png";

/// The viewer's Fungal Growth impact once it is [`IMPACT_AGE`] old: where it was laid (map
/// `x, y`), its `AreaRadius` and its age.
fn viewer_impact(
    staging: &Staging,
    runtime: &EffectRuntime,
    catalog: &EffectCatalog,
    now: f64,
) -> Option<(Vec2, f32, f32)> {
    let aimed = *staging.spots.first()?;
    let impacts: Vec<_> = catalog
        .effects
        .iter()
        .filter_map(|effect| effect.impact)
        .collect();
    runtime.pool().iter().find_map(|(_, instance)| {
        let at = Vec2::new(instance.anchor.x, instance.anchor.z);
        let age = now - instance.birth;
        (impacts.contains(&instance.effect)
            && at.distance(aimed) <= IMPACT_NEAR
            && age >= IMPACT_AGE)
            .then(|| {
                (
                    at,
                    instance
                        .bound
                        .get(client::effects::catalog::schema::Binding::AreaRadius),
                    age as f32,
                )
            })
    })
}

/// The impact's picture through `camera`: rays out of the aimed point `aimed` on the ground.
fn impact_shot(
    world: &SimWorld,
    camera: (&Camera, &GlobalTransform),
    aimed: Vec2,
    (anchor, radius, age): (Vec2, f32, f32),
) -> ImpactShot {
    let rays = (0..RAYS)
        .map(|ray| {
            let direction = Vec2::from_angle(ray as f32 * std::f32::consts::TAU / RAYS as f32);
            (0..RAY_SAMPLES)
                .map(|sample| {
                    let share = IMPACT_RAY_FROM
                        + (RAY_TO - IMPACT_RAY_FROM) * sample as f32 / (RAY_SAMPLES - 1) as f32;
                    project(world, camera, aimed + direction * radius * share)
                })
                .collect()
        })
        .collect();
    let at = project(world, camera, aimed);
    let axis = |step: Vec2| {
        let [x, y] = project(world, camera, aimed + step);
        [x - at[0], y - at[1]]
    };
    ImpactShot {
        aimed: aimed.to_array(),
        aimed_px: at,
        radius,
        age,
        anchor: anchor.to_array(),
        axes_px: [axis(Vec2::X), axis(Vec2::Y)],
        rays,
    }
}

/// Moves on once an impact shot is written: to the bare shot, or back to the sequence with
/// the clock running.
fn after_impact_shot(world: &mut World, bare: bool) {
    if bare {
        world.resource_mut::<EffectView>().bare = false;
        world.resource_mut::<Time<Virtual>>().unpause();
        world.resource_scope(|_, mut staging: Mut<'_, Staging>| {
            let (frame, since) = staging
                .resume
                .take()
                .expect("invariant: the sequence was kept when the impact shots began");
            staging.phase = Phase::Sequence { frame, since };
        });
        return;
    }
    world.resource_mut::<EffectView>().bare = true;
    if let Some(mut runtime) = world.get_resource_mut::<EffectRuntime>() {
        runtime.set_only(None);
    }
    world.resource_mut::<Staging>().phase = Phase::ImpactShot {
        bare: true,
        frames: 0,
    };
}

/// The offset of the impact's `Critical` ring from the aimed point, in window pixels, from its
/// shots (WP6): along each ray the mean distance of the samples the ring changes in its band,
/// then, for each pair of opposite rays both reaching the ring, half the difference of their
/// reaches along the pair's axis, fitted to one offset on the ground and projected. Returns
/// the offset and the pairs used.
fn impact_offset(
    shot: &ImpactShot,
    critical: &image::RgbImage,
    bare: &image::RgbImage,
) -> (Vec2, usize) {
    // The pixel a window point lies in is the one whose square holds it (`floor`; the edge
    // tests' `changed_at` rounds, which shifts every sample half a pixel right and down).
    let changed = |at: [f32; 2]| {
        let (x, y) = (at[0].floor(), at[1].floor());
        x >= 0.0
            && y >= 0.0
            && x < critical.width() as f32
            && y < critical.height() as f32
            && change(
                critical.get_pixel(x as u32, y as u32).0,
                bare.get_pixel(x as u32, y as u32).0,
            ) >= CHANGE_LEVEL
    };
    // A ray's reach to the ring: the mean distance of the samples it changes in the ring's
    // band, from IMPACT_BAND_FROM radii out (inside lie the victims' own looks), which the
    // ring's eroded, broken edge moves less than its outermost sample.
    let reach = |ray: &Vec<[f32; 2]>| {
        let (sum, count) = ray
            .iter()
            .enumerate()
            .map(|(index, at)| {
                (
                    IMPACT_RAY_FROM
                        + (RAY_TO - IMPACT_RAY_FROM) * index as f32 / (RAY_SAMPLES - 1) as f32,
                    *at,
                )
            })
            .filter(|(share, at)| *share >= IMPACT_BAND_FROM && changed(*at))
            .fold((0.0, 0_u32), |(sum, count), (share, _)| {
                (sum + share, count + 1)
            });
        (count > 0).then(|| shot.radius * sum / count as f32)
    };
    let reaches: Vec<Option<f32>> = shot.rays.iter().map(reach).collect();
    // Least squares over the pairs: the offset `d` with `d . axis = (near - far) / 2` for each.
    let half = RAYS / 2;
    let (mut normal, mut sum) = (Mat2::ZERO, Vec2::ZERO);
    let mut pairs = 0;
    for ray in 0..half {
        if let (Some(near), Some(far)) = (reaches[ray], reaches[ray + half]) {
            let axis = Vec2::from_angle(ray as f32 * std::f32::consts::TAU / RAYS as f32);
            normal += Mat2::from_cols(axis * axis.x, axis * axis.y);
            sum += axis * (near - far) / 2.0;
            pairs += 1;
        }
    }
    if normal.determinant().abs() < 1e-3 {
        return (Vec2::splat(f32::INFINITY), pairs);
    }
    let ground = normal.inverse() * sum;
    let [x, y] = shot.axes_px;
    (
        Vec2::from_array(x) * ground.x + Vec2::from_array(y) * ground.y,
        pairs,
    )
}

/// Window pixels of the impact sheet's crop round the aimed point.
const IMPACT_CROP: [u32; 2] = [220, 150];

/// Writes the impact's evidence sheet: its `Critical` shot round the aimed point at 1:1 and
/// 2x, the aimed point marked by a white cross and the fitted ring centre by a cyan one.
fn impact_sheet(
    directory: &Path,
    shot: &ImpactShot,
    critical: &image::RgbImage,
    offset: Vec2,
    driver: &str,
) -> TestResult {
    let [x, y] = shot.aimed_px;
    let left = (x - IMPACT_CROP[0] as f32 / 2.0).max(0.0) as u32;
    let top = (y - IMPACT_CROP[1] as f32 / 2.0).max(0.0) as u32;
    let mut crop =
        image::imageops::crop_imm(critical, left, top, IMPACT_CROP[0], IMPACT_CROP[1]).to_image();
    let local = [x - left as f32, y - top as f32];
    let mark = |picture: &mut image::RgbImage, at: [f32; 2], colour: [u8; 3]| {
        draw_line(picture, [at[0] - 4.0, at[1]], [at[0] + 4.0, at[1]], colour);
        draw_line(picture, [at[0], at[1] - 4.0], [at[0], at[1] + 4.0], colour);
    };
    mark(&mut crop, local, [255, 255, 255]);
    if offset.is_finite() {
        mark(
            &mut crop,
            [local[0] + offset.x, local[1] + offset.y],
            [0, 230, 255],
        );
    }
    let (width, height) = (crop.width(), crop.height());
    let mut sheet = image::RgbImage::new(width * 3, height * 2);
    image::imageops::replace(&mut sheet, &crop, 0, 0);
    let doubled = image::imageops::resize(
        &crop,
        width * 2,
        height * 2,
        image::imageops::FilterType::Nearest,
    );
    image::imageops::replace(&mut sheet, &doubled, i64::from(width), 0);
    sheet.save(directory.join(format!("sheet_fungal_impact_{driver}.png")))?;
    Ok(())
}

/// WP5 (B-122): each of the viewer's Fungal Growth victims, once it has borne the named status
/// for [`NAMED_COME_IN`], holds the named look and its bubble's rim is the look's rim, pulsing at
/// [`NAMED_RIM_FLOOR`] or more; each storm stand-in victim bears its status, holds no named
/// look, and its rim is never the named look's.
fn check_named_shells(report: &Report, driver: &str) {
    let named = report.named_rim;
    assert!(named[3] > 0.0, "the named look has a rim");
    let is_named = |rim: [f32; 4]| {
        rim[3] >= NAMED_RIM_FLOOR
            && (0..3).all(|channel| (rim[channel] - named[channel]).abs() <= NAMED_RIM_TOLERANCE)
    };
    let victims = report
        .victim_shells
        .first()
        .map_or(0, |(_, frame)| frame.len());
    assert!(victims > 0, "victims were recorded");
    for victim in 0..victims {
        let frames: Vec<(f32, VictimShell)> = report
            .victim_shells
            .iter()
            .filter_map(|(at, frame)| frame.get(victim).map(|shell| (*at, *shell)))
            .collect();
        let fungal = frames.first().is_some_and(|(_, shell)| shell.fungal);
        let bearing: Vec<&(f32, VictimShell)> = frames
            .iter()
            .filter(|(_, shell)| {
                if fungal {
                    shell.named
                } else {
                    shell.any_status
                }
            })
            .collect();
        let first = bearing.first().map(|(at, _)| *at);
        let worn = bearing
            .iter()
            .filter(|(at, _)| first.is_some_and(|first| *at >= first + NAMED_COME_IN))
            .filter(|(_, shell)| shell.held > 0 && is_named(shell.rim))
            .count();
        let rims: Vec<f32> = bearing.iter().map(|(_, shell)| shell.rim[3]).collect();
        let (low, high) = rims.iter().fold((f32::MAX, 0.0_f32), |(low, high), rim| {
            (low.min(*rim), high.max(*rim))
        });
        eprintln!(
            "driver {driver}: victim {victim} ({}): bears its status on {} frames from {first:?} \
             s, wears the named look on {worn}, rim strength {low:.3} to {high:.3}",
            if fungal {
                "Fungal Growth"
            } else {
                "storm stand-in"
            },
            bearing.len(),
        );
        assert!(!bearing.is_empty(), "victim {victim} bears its status");
        if fungal {
            let settled = bearing
                .iter()
                .filter(|(at, _)| first.is_some_and(|first| *at >= first + NAMED_COME_IN))
                .count();
            assert!(
                settled > 0,
                "victim {victim} bears Fungal Growth long enough"
            );
            assert_eq!(
                worn, settled,
                "victim {victim} wears the named look on every frame it bears the status"
            );
        } else {
            assert!(
                frames
                    .iter()
                    .all(|(_, shell)| shell.held == 0 && !is_named(shell.rim) && !shell.named),
                "storm stand-in victim {victim} wears no named look"
            );
        }
    }
}

/// The Fungal Growth child.
#[test]
#[ignore = "launched by the test below on a virtual display"]
fn area_link_fungal_child() {
    let directory = std::env::var_os(CHILD_OUT_VAR).expect("the parent names a directory");
    run_child(Staging {
        directory: PathBuf::from(directory),
        fungal: true,
        ..Staging::default()
    });
}

/// Plan WP11, F1: a Fungal Growth missile holds its look in flight and lands its impact where
/// it ends, its victims wear the affliction, and an enemy's missile out of the fog lands where
/// the viewer sees its target.
#[test]
fn fungal_growth_flies_lands_and_afflicts() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let driver = gpu_run::selected_driver().driver;
    let directory = tempfile::tempdir()?;
    let report = run_gpu_child("area_link_fungal_child", directory.path())?;
    let fog_change = fungal_fog_change(directory.path(), &report, &driver.to_string())?;
    // WP6 (plan `2026-11-17-effect-snapshot-identity`, B-124): the impact is laid where the
    // simulation ran it, the aimed point, so its `Critical` ring is centred there.
    let shot = report
        .fungal_impact
        .as_ref()
        .ok_or("the viewer's impact was pictured with the clock stopped")?;
    let critical = image::open(directory.path().join(IMPACT_CRITICAL_FILE))?.to_rgb8();
    let bare = image::open(directory.path().join(IMPACT_BARE_FILE))?.to_rgb8();
    let (offset, pairs) = impact_offset(shot, &critical, &bare);
    impact_sheet(
        directory.path(),
        shot,
        &critical,
        offset,
        &driver.to_string(),
    )?;
    keep_evidence(directory.path(), &report, &driver.to_string())?;
    eprintln!(
        "driver {driver}: Fungal Growth impact at age {:.2} s, radius {:.3}: laid at {:?} for the \
         aimed point {:?} ({:.5} world units apart); its Critical ring centred {:.2} px from the \
         projected aimed point ({:.2}, {:.2}) over {pairs} ray pairs",
        shot.age,
        shot.radius,
        shot.anchor,
        shot.aimed,
        Vec2::from_array(shot.anchor).distance(Vec2::from_array(shot.aimed)),
        offset.length(),
        offset.x,
        offset.y
    );
    assert!(
        pairs >= RAYS / 4,
        "the ring is found on {pairs} of {} ray pairs",
        RAYS / 2
    );
    assert!(
        offset.length() <= IMPACT_CENTRE_TOLERANCE_PX,
        "the impact's Critical ring is centred within {IMPACT_CENTRE_TOLERANCE_PX} px of the \
         aimed point: {offset:?}"
    );
    let flying = report.fungal.iter().filter(|frame| frame.1 > 0).count();
    let landed = report.fungal.last().map_or(0, |frame| frame.2);
    let afflicted = report.fungal.last().map_or(0, |frame| frame.3);
    let first_flying = report
        .fungal
        .iter()
        .find(|frame| frame.1 > 0)
        .map(|frame| frame.0);
    let first_landed = report
        .fungal
        .iter()
        .find(|frame| frame.2 > 0)
        .map(|frame| frame.0);
    eprintln!(
        "driver {driver}: Fungal Growth: missile looks held on {flying} of {} frames (first at \
         {first_flying:?} s), impacts laid {landed} (first at {first_landed:?} s), named \
         status looks held {afflicted}; fog edge {:?}",
        report.fungal.len(),
        report.fungal_fog_edge
    );
    assert!(flying > 0, "a missile look is held in flight");
    // Review 1, E1-3: the enemy's missile and its impact, cut at the viewer's sight, change no
    // unseen ground sample round its target and change some seen ones.
    if let Some(change) = &fog_change {
        eprintln!(
            "driver {driver}: Fungal Growth at the fog edge: at most {} of {} seen and {} of {} \
             unseen ground samples changed against the first frame (most seen on frame {})",
            change.seen, change.total.0, change.unseen, change.total.1, change.peak_frame
        );
        // The edge was chosen where no staged viewer caster's sight reaches the samples.
        let edge = Vec2::from_array(
            report
                .fungal_fog_edge
                .ok_or("the fog samples belong to an edge")?,
        );
        for &(from, to, radius) in &report.fungal_sight {
            let reach = StagedSight {
                from: Vec2::from_array(from),
                to: Vec2::from_array(to),
                radius,
            };
            eprintln!(
                "driver {driver}: viewer caster from {from:?} towards {to:?}, sight radius \
                 {radius:.2}: {:.2} world units from the fog edge {:?}",
                reach.distance_to(edge),
                edge.to_array()
            );
            assert!(
                reach.clear_of(edge),
                "a staged viewer caster's sight stays off the fog edge's samples"
            );
        }
        assert_eq!(change.unseen, 0, "no unseen ground sample changes");
        assert!(change.seen > 0, "the seen part of the impact is drawn");
    }
    assert!(
        first_landed > first_flying,
        "the impact is laid after the flight"
    );
    let expected = 1 + usize::from(report.fungal_fog_edge.is_some());
    assert_eq!(
        landed as usize, expected,
        "each missile lands one impact, the enemy's where the viewer sees it"
    );
    // B-122 (plan `2026-11-17-effect-snapshot-identity` WP5): no look is keyed on the
    // `DamageOverTime` kind; Fungal Growth's victims wear the look the vocabulary names for its
    // status, and the storm stand-in's victims, whose status is published as the same kind, do
    // not.
    let kind_keyed = {
        let root = client::ResolvedAssetsRoot::resolve()?;
        EffectCatalog::load(
            &root
                .as_path()
                .join(client::effects::catalog::EFFECTS_CATALOG_PATH),
            root.as_path(),
        )?
        .defaults
        .status
        .contains_key(&sim_types::StatusKind::DamageOverTime)
    };
    assert!(!kind_keyed, "no look is keyed on the damage-over-time kind");
    assert!(
        afflicted as usize >= FUNGAL_VICTIMS,
        "each Fungal victim held the named look ({afflicted} held)"
    );
    check_named_shells(&report, &driver.to_string());
    Ok(())
}
