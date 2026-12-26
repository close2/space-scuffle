//! Own and enemy units of one type tell themselves apart on a real GPU, in the minimap's colours.
//!
//! # Responsibility
//! One offscreen child boots the production client, clears the field and stages a mirror match on
//! flat ground: a row of the viewer's units and, above it, the same row of the enemy's (the
//! smallest, the smallest armed and the largest ground unit, a flyer, a burrowed unit, the smallest and the
//! largest structure, all chosen by catalog property). It captures the scene at a close and at the
//! farthest distance a match allows, in the video look and in the solid look, the one a match starts
//! in. The parent reads each unit's outline (see [`outline_colour`])
//! and holds:
//! - the outline is the owner's palette colour, the one the minimap's dots use, within
//!   [`PALETTE_LEVELS`];
//! - the outlines of the two owners lie at least [`APART_LEVELS`] apart, and at least
//!   [`APART_COLOUR_BLIND_LEVELS`] as a protanope and a deuteranope see them.
//!
//! # How it fits
//! The child runs under `support/gpu_run.rs` (charter §7) on `support/gpu_battle.rs`. With
//! `SPACE_SCUFFLE_TEAM_COLOUR_OUT` naming a directory, the ignored [`team_colour_review`] writes
//! the same scene on one patch of every kind of ground the map offers, for a person to judge.
//! What an undetected unit gives away is `concealment_gpu_tests.rs` and `stance_gpu_tests.rs`.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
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
#[path = "support/gpu_battle.rs"]
mod gpu_battle;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

use std::path::{Path, PathBuf};

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::bubble_look::BubbleLook;
use client::bubble_shader::BubbleInstance;
use client::camera::MATCH_OPENING_DISTANCE;
use client::player_presentation::PlayerPalette;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::scene_controller::LiveBattleBubble;
use serde::{Deserialize, Serialize};
use sim_map::CellFlags;
use sim_types::{Concealment, EntityId, MoverType, PlayerId, ShapeKind, SimScalar, UnitTypeId};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_TEAM_COLOUR_CHILD_OUT";
/// Environment variable that makes the child capture every kind of ground, not only the first.
const CHILD_ALL_VAR: &str = "SPACE_SCUFFLE_TEAM_COLOUR_CHILD_ALL";
/// Environment variable naming the directory of the review captures.
const REVIEW_VAR: &str = "SPACE_SCUFFLE_TEAM_COLOUR_OUT";
/// The child's libtest name.
const CHILD_TEST: &str = "team_colour_child";
/// File the child writes its [`Outline`]s to.
const REPORT_FILE: &str = "outlines.ron";

/// The enemy of [`LOCAL_PLAYER`].
const ENEMY: PlayerId = PlayerId(1);
/// Canvas size of the test in physical pixels, kept small for `lavapipe`.
const SIZE: UVec2 = UVec2::new(1280, 720);
/// Canvas size of the review captures.
const REVIEW_SIZE: UVec2 = UVec2::new(1600, 900);
/// The two camera distances, in world units: a close one, and the farthest a match allows.
const DISTANCES: [(&str, f32); 2] = [("near", 15.0), ("far", MATCH_OPENING_DISTANCE)];
/// Frames the camera's look height gets to settle.
const SETTLE_FRAMES: usize = 20;
/// Clear flat ground the scene needs, in cells.
const FIELD: UVec2 = UVec2::new(18, 9);
/// Distance of each row from the field's middle line, in world units.
const ROW_OFFSET: f32 = 2.25;

/// Sectors an outline is read in.
const SECTORS: usize = 36;
/// The band of a disc the outline of the video look is sought in, in radii.
const BAND: (f32, f32) = (0.80, 1.02);
/// The same in the solid look: a building's tile is flatter than its disc, so its edge lies further
/// in.
const SOLID_BAND: (f32, f32) = (0.65, 1.02);
/// Least width of the solid look's ring in pixels (`edge.min_pixels` of `bubble_stills.ron`): on a
/// unit a few pixels wide the ring reaches further in than [`SOLID_BAND`].
const SOLID_RING_PIXELS: f32 = 2.5;
/// The role of the burrowed unit. The solid look draws its outline in dashes with ground between
/// them, which has no mean colour to hold.
const BURROWED: &str = "burrowed unit";

/// Largest distance of an outline from its owner's palette colour, in levels of 255 (Euclidean).
const PALETTE_LEVELS: f32 = 80.0;
/// Smallest distance between the two owners' outlines, in levels.
const APART_LEVELS: f32 = 140.0;
/// The same as a protanope and a deuteranope see them.
const APART_COLOUR_BLIND_LEVELS: f32 = 90.0;

/// One staged unit in one capture.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Outline {
    /// The capture's file stem.
    shot: String,
    /// What the unit is in the scene.
    role: String,
    /// Whether the viewer owns it.
    own: bool,
    /// The owner's palette colour, 8-bit sRGB levels.
    palette: [f32; 3],
    /// The projected centre, in pixels.
    centre: [f32; 2],
    /// The projected radius, in pixels.
    radius: f32,
    /// Whether only the upper half of the disc stands above the ground: a dome or a burrowed unit
    /// of the video look. The solid look draws both whole.
    sunk: bool,
    /// The band of the disc its outline lies in, in radii.
    band: (f32, f32),
}

// ---------------------------------------------------------------------------------------------
// Reading an outline
// ---------------------------------------------------------------------------------------------

/// Euclidean distance of two colours, in levels.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    Vec3::from(a).distance(Vec3::from(b))
}

/// The mean colour of an outline: in each sector of the disc's edge band the pixel nearest to the
/// owner's palette colour, averaged over the sectors. A unit without a mark yields whatever the
/// ground, the glass and its art hold there.
fn outline_colour(image: &image::RgbImage, unit: &Outline) -> [f32; 3] {
    let mut best: [Option<[f32; 3]>; SECTORS] = [None; SECTORS];
    let reach = (unit.radius * unit.band.1).ceil() as i32 + 1;
    let (x0, y0) = (unit.centre[0] as i32, unit.centre[1] as i32);
    for y in (y0 - reach)..=(y0 + reach) {
        for x in (x0 - reach)..=(x0 + reach) {
            if x < 0
                || y < 0
                || x >= image.width().cast_signed()
                || y >= image.height().cast_signed()
            {
                continue;
            }
            let offset = Vec2::new(
                x as f32 + 0.5 - unit.centre[0],
                y as f32 + 0.5 - unit.centre[1],
            );
            let r = offset.length() / unit.radius;
            if r < unit.band.0 || r > unit.band.1 || (unit.sunk && offset.y > -0.2 * unit.radius) {
                continue;
            }
            let turn = offset.y.atan2(offset.x) / std::f32::consts::TAU + 0.5;
            let sector = ((turn * SECTORS as f32) as usize).min(SECTORS - 1);
            let pixel = image.get_pixel(x as u32, y as u32).0.map(f32::from);
            if best[sector]
                .is_none_or(|held| distance(pixel, unit.palette) < distance(held, unit.palette))
            {
                best[sector] = Some(pixel);
            }
        }
    }
    let seen: Vec<Vec3> = best.iter().flatten().map(|c| Vec3::from(*c)).collect();
    assert!(
        seen.len() >= SECTORS / 3,
        "the outline is on screen: {unit:?}"
    );
    (seen.iter().sum::<Vec3>() / seen.len() as f32).to_array()
}

/// `colour` as a dichromat sees it: `matrix` (rows) applied to linear RGB, after Machado, Oliveira
/// and Fernandes 2009 at full severity.
fn seen_by(matrix: [[f32; 3]; 3], colour: [f32; 3]) -> [f32; 3] {
    let linear = Color::srgb(colour[0] / 255.0, colour[1] / 255.0, colour[2] / 255.0).to_linear();
    let linear = Vec3::new(linear.red, linear.green, linear.blue);
    let [r, g, b] = matrix.map(|row| Vec3::from(row).dot(linear).clamp(0.0, 1.0));
    let srgb = Color::linear_rgb(r, g, b).to_srgba();
    [srgb.red * 255.0, srgb.green * 255.0, srgb.blue * 255.0]
}

/// Protanopia and deuteranopia ([`seen_by`]).
const DICHROMATS: [[[f32; 3]; 3]; 2] = [
    [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ],
    [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ],
];

/// Runs the child into `directory` and returns what it staged.
fn run_child(directory: &Path, all_grounds: bool) -> TestResult<Vec<Outline>> {
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe()?);
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, directory);
    if all_grounds {
        command.env(CHILD_ALL_VAR, "1");
    }
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("team colours");
    Ok(ron::from_str(&std::fs::read_to_string(
        directory.join(REPORT_FILE),
    )?)?)
}

/// Prints and returns, for every pair of one role in one shot, the figures and whether they hold.
fn judge(directory: &Path, outlines: &[Outline]) -> TestResult<Vec<String>> {
    let mut failures = Vec::new();
    for own in outlines.iter().filter(|unit| unit.own) {
        let enemy = outlines
            .iter()
            .find(|unit| !unit.own && unit.shot == own.shot && unit.role == own.role)
            .expect("every own unit has its mirror");
        let image = image::open(directory.join(format!("{}.png", own.shot)))?.to_rgb8();
        let (a, b) = (outline_colour(&image, own), outline_colour(&image, enemy));
        let off = distance(a, own.palette).max(distance(b, enemy.palette));
        let apart = distance(a, b);
        let blind = DICHROMATS
            .iter()
            .map(|matrix| distance(seen_by(*matrix, a), seen_by(*matrix, b)))
            .fold(f32::MAX, f32::min);
        let line = format!(
            "{} {} (radius {:.0} px): own {a:.0?}, enemy {b:.0?}; {apart:.0} apart, {blind:.0} \
             colour-blind, {off:.0} off the palette",
            own.shot, own.role, own.radius
        );
        eprintln!("{line}");
        if apart < APART_LEVELS || blind < APART_COLOUR_BLIND_LEVELS || off > PALETTE_LEVELS {
            failures.push(line);
        }
    }
    Ok(failures)
}

#[test]
fn own_and_enemy_units_of_one_type_wear_their_owners_minimap_colours() -> TestResult {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let outlines = run_child(directory.path(), false)?;
    let failures = judge(directory.path(), &outlines)?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// The review captures: set [`REVIEW_VAR`] to a directory and run this ignored test.
#[test]
#[ignore = "review captures only: run with SPACE_SCUFFLE_TEAM_COLOUR_OUT set"]
fn team_colour_review() -> TestResult {
    let Some(out) = std::env::var_os(REVIEW_VAR).map(PathBuf::from) else {
        println!("{REVIEW_VAR} is not set: nothing to capture");
        return Ok(());
    };
    std::fs::create_dir_all(&out)?;
    let outlines = run_child(&out, true)?;
    judge(&out, &outlines)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The child
// ---------------------------------------------------------------------------------------------

/// The corner of the first clear, flat [`FIELD`] of each kind of ground (terrain of its
/// corner and cliff level) on the map.
fn fields(harness: &Harness) -> Vec<(String, UVec2)> {
    let map = &harness.world().map;
    let mut found: Vec<(String, UVec2)> = Vec::new();
    for y in 0..map.height().saturating_sub(FIELD.y) {
        for x in 0..map.width().saturating_sub(FIELD.x) {
            let first = map.cell(x, y).expect("inside the map");
            let kind = format!("{:?}{}", first.terrain_kind, first.cliff_level.0).to_lowercase();
            if found.iter().any(|(held, _)| *held == kind) {
                continue;
            }
            let clear = (0..FIELD.y).all(|dy| {
                (0..FIELD.x).all(|dx| {
                    map.cell(x + dx, y + dy).is_ok_and(|cell| {
                        cell.flags
                            .contains(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE)
                            && cell.cliff_level == first.cliff_level
                            && cell.ramp.is_none()
                            && cell.occupying_structure.is_none()
                            && cell.occupying_resource.is_none()
                    })
                })
            });
            if clear {
                found.push((kind, UVec2::new(x, y)));
            }
        }
    }
    found
}

/// The staged unit types: `(role, type)`, each picked by a catalog property. Structures stand
/// anywhere on open ground and fit between the rows.
fn cast(harness: &Harness) -> Vec<(&'static str, UnitTypeId)> {
    let assets = battle_harness::assets();
    let pick = |mover: Option<MoverType>, armed: bool, largest: bool| {
        let mut kinds: Vec<(SimScalar, UnitTypeId)> = harness
            .world()
            .catalog
            .archetypes()
            .filter(|a| {
                let dome = matches!(a.shape, ShapeKind::BuildingDome { .. });
                a.selectable
                    && battle_harness::presentable(&assets, &a.slug)
                    && a.placement_requires.is_empty()
                    && !a.is_resource_dropoff
                    && !a.capabilities.is_gas_extractor
                    && a.drawn_radius().to_f32() < ROW_OFFSET
                    && (!armed || a.weapon.is_some() || a.ground_weapon.is_some())
                    && mover.map_or(dome, |mover| {
                        !dome
                            && a.default_locomotion.mover_type == mover
                            && a.default_locomotion.max_speed > SimScalar::ZERO
                    })
            })
            .map(|a| (a.drawn_radius(), a.unit_type_id))
            .collect();
        kinds.sort();
        let kind = if largest { kinds.last() } else { kinds.first() };
        kind.expect("the catalog ships one with media").1
    };
    vec![
        ("smallest unit", pick(Some(MoverType::Ground), false, false)),
        ("soldier", pick(Some(MoverType::Ground), true, false)),
        (
            "large ground unit",
            pick(Some(MoverType::Ground), true, true),
        ),
        ("flyer", pick(Some(MoverType::Air), true, false)),
        ("small structure", pick(None, false, false)),
        ("large structure", pick(None, false, true)),
    ]
}

/// Stages both rows on the field at `corner` and returns each unit's role and side.
fn stage(
    harness: &mut Harness,
    corner: UVec2,
    cast: &[(&'static str, UnitTypeId)],
) -> Vec<(EntityId, &'static str, bool)> {
    let mut staged = Vec::new();
    let middle = corner.y as f32 + FIELD.y as f32 * 0.5;
    for (owner, row) in [
        (LOCAL_PLAYER, middle + ROW_OFFSET),
        (ENEMY, middle - ROW_OFFSET),
    ] {
        let own = owner == LOCAL_PLAYER;
        let mut x = corner.x as f32 + 3.0;
        let at = Vec2::new(x, row);
        staged.push((
            harness.spawn_concealed(owner, at, Concealment::Burrowed),
            "burrowed unit",
            own,
        ));
        x += 1.25;
        for (role, kind) in cast {
            let (dome, width) = {
                let kind = harness.world().catalog.get(*kind).expect("just picked");
                let dome = matches!(kind.shape, ShapeKind::BuildingDome { .. });
                (dome, kind.drawn_radius().to_f32() * 2.0 + 0.5)
            };
            let world = harness.world_mut();
            let id = if dome {
                // The corner cell of a footprint about as wide as the dome.
                let half = (width * 0.5).floor();
                world.spawn_structure(*kind, owner, x.ceil() as u32, (row - half) as u32)
            } else {
                let at = Vec2::new(x + width * 0.5, row);
                world.spawn_unit(*kind, owner, battle_harness::sim_position(at))
            };
            staged.push((id.expect("the field is clear"), role, own));
            x += width + if dome { 1.0 } else { 0.0 };
        }
    }
    staged
}

/// Records where `staged` stands in the capture `shot` of the look worn.
fn record(
    harness: &mut Harness,
    shot: &str,
    staged: &[(EntityId, &'static str, bool)],
    out: &mut Vec<Outline>,
) {
    let solid = *harness.app.world().resource::<BubbleLook>() == BubbleLook::Solid;
    for (id, role, own) in staged {
        if solid && *role == BURROWED {
            continue;
        }
        let world = harness.app.world_mut();
        let (centre, radius, sunk, owner) = world
            .query_filtered::<(&GlobalTransform, &BubbleInstance), With<LiveBattleBubble>>()
            .iter(world)
            .find(|(_, bubble)| bubble.0.entity_id == *id)
            .map(|(transform, bubble)| {
                (
                    transform.translation(),
                    bubble.0.radius,
                    matches!(bubble.0.shape, ShapeKind::BuildingDome { .. })
                        || bubble.0.concealment == Concealment::Burrowed,
                    bubble.0.owner,
                )
            })
            .expect("the unit has a bubble");
        let style = world
            .resource::<PlayerPalette>()
            .resolve(owner)
            .expect("a seated owner");
        // Bevy x runs along the screen's horizontal under the RTS camera.
        let middle = harness.screen_position(centre);
        let edge = harness.screen_position(centre + Vec3::X * radius);
        let radius = middle.distance(edge);
        let band = if solid {
            let inner = 1.0 - SOLID_RING_PIXELS / radius;
            (inner.min(SOLID_BAND.0), SOLID_BAND.1)
        } else {
            BAND
        };
        out.push(Outline {
            shot: shot.to_owned(),
            role: (*role).to_owned(),
            own: *own,
            palette: style.srgb.map(|channel| channel * 255.0),
            centre: middle.to_array(),
            radius,
            sunk: sunk && !solid,
            band,
        });
    }
}

/// The child of the tests above.
#[test]
#[ignore = "a GPU child of the tests above"]
fn team_colour_child() {
    let Some(directory) = std::env::var_os(CHILD_OUT_VAR).map(PathBuf::from) else {
        println!("{CHILD_OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let review = std::env::var_os(CHILD_ALL_VAR).is_some();
    let size = if review { REVIEW_SIZE } else { SIZE };
    let mut harness = gpu_battle::boot_on_gpu(SKIRMISH_SCENARIO, size);
    gpu_battle::ready(&mut harness);
    let cast = cast(&harness);
    // Unarmed, the two rows do not fight.
    let types: Vec<UnitTypeId> = cast.iter().map(|(_, kind)| *kind).collect();
    for kind in types {
        let archetype = harness.world_mut().catalog.get_mut(kind).expect("picked");
        archetype.weapon = None;
        archetype.ground_weapon = None;
        archetype.air_weapon = None;
    }
    let mut grounds = fields(&harness);
    assert!(!grounds.is_empty(), "the map has a clear field");
    if !review {
        grounds.truncate(1);
    }
    let mut outlines = Vec::new();
    for (ground, corner) in grounds {
        let staged = stage(&mut harness, corner, &cast);
        gpu_battle::run_ticks(&mut harness, 2);
        for look in [BubbleLook::Video, BubbleLook::Solid] {
            *harness.app.world_mut().resource_mut::<BubbleLook>() = look;
            for (name, distance) in DISTANCES {
                {
                    let world = harness.app.world_mut();
                    let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
                    camera.target = corner.as_vec2() + FIELD.as_vec2() * 0.5;
                    camera.distance = distance;
                }
                harness.step(SETTLE_FRAMES);
                let shot = format!("{ground}-{name}-{}", look.name());
                record(&mut harness, &shot, &staged, &mut outlines);
                gpu_battle::capture(&mut harness, &directory, &shot);
            }
        }
    }
    std::fs::write(
        directory.join(REPORT_FILE),
        ron::to_string(&outlines).expect("plain data"),
    )
    .expect("the parent's directory is writable");
}
