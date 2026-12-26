//! The looks of a bubble with a still picture (`client::bubble_look`) on a real GPU.
//!
//! # Responsibility
//! One offscreen child boots the production client, stages one shooter of the viewer's and one
//! enemy target on open ground and captures the shooter in every look on the tick before its shot
//! is released and on the release tick. The parent reads the captures and holds that
//! - the videos are what they were once the still looks were worn and left;
//! - each still look draws another picture than the videos and than the other two, inside the
//!   bubble only by its outline's colour: the owner's palette colour still leads there;
//! - a shot lights the side of the bubble towards the target and flares beyond its outline there,
//!   and hardly the far side.
//!
//! A second child holds that the overhead bar of a unit, a flyer and a building, each with a mesh that
//! reaches beyond its outline, and of every unit with a 3D model, is whole in every look at three
//! heights of the view.
//!
//! # How it fits
//! The child runs under `support/gpu_run.rs` (charter §7) on `support/gpu_battle.rs`. The lanes
//! behind the pictures, their timing and the flash limit are `bubble_look`'s unit tests.

#![allow(
    clippy::expect_used,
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
use client::battle_pipeline::session::BattleSession;
use client::battle_selection::BattleSelection;
use client::bubble_look::BubbleLook;
use client::player_presentation::PlayerPalette;
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::unit_models::data::UnitModelsData;
use image::RgbImage;
use serde::{Deserialize, Serialize};
use sim_types::{AttackSwing, EntityId, MoverType, PlayerId, ResourceKind, ShapeKind, SimScalar};

/// Environment variable carrying the child's output directory.
const CHILD_OUT_VAR: &str = "SPACE_SCUFFLE_BUBBLE_LOOK_CHILD_OUT";
/// The child's libtest name.
const CHILD_TEST: &str = "bubble_look_child";
/// The libtest name of the child that draws the bars.
const BARS_CHILD_TEST: &str = "bars_child";
/// File that child writes its [`BarPoints`] to.
const BARS_FILE: &str = "bars.ron";
/// Heights of the view, in world units towards its foot, at which the bars are drawn.
const BAR_HEIGHTS: [f32; 3] = [-6.0, 0.0, 6.0];
/// File the child writes its [`Staged`] to.
const REPORT_FILE: &str = "staged.ron";
/// The capture of the first frame that shows the 3D models, in the child's output directory.
const FIRST_MODELS: &str = "first-models";
/// File the child writes the foundation's [`Staged`] to.
const FOUNDATION_FILE: &str = "foundation.ron";
/// Canvas size in physical pixels, kept small for `lavapipe`.
const SIZE: UVec2 = UVec2::new(1280, 720);
/// The camera's distance in world units: a close look, so the bubble has pixels to read.
const DISTANCE: f32 = 9.0;
/// Where the units with a 3D model stand about the hall while the bars are drawn: the middle of their
/// row, behind everything else staged, and the step from one to the next.
const MODEL_ROW: (Vec2, f32) = (Vec2::new(0.0, -4.6), 2.0);
/// The camera's distance in world units while it draws the bars: they are some pixels high.
const BARS_DISTANCE: f32 = 18.0;
/// Frames the camera's look height gets to settle.
const SETTLE_FRAMES: usize = 20;
/// Ticks the shooter gets to come to its second swing.
const MOST_TICKS: u32 = 400;

/// Mean channel difference, in levels of 255, two looks lie at least apart inside a bubble.
const LOOKS_APART: f32 = 2.5;
/// The most the videos differ inside a bubble before and after the still looks were worn: the few
/// frames between move the facing arc's pulse.
const SAME_LOOK: f32 = 1.0;
/// Levels a shot adds at least to the red channel of the target's side.
const FLASH_LEVELS: f32 = 12.0;

/// Where the shooter stands on the screen, for the parent.
#[derive(Debug, Serialize, Deserialize)]
struct Staged {
    /// The projected centre, in pixels.
    centre: [f32; 2],
    /// The projected radius, in pixels.
    radius: f32,
    /// Direction to the target on the screen, a unit vector.
    aim: [f32; 2],
    /// The owner's palette colour, 8-bit sRGB levels.
    palette: [f32; 3],
}

impl Staged {
    /// The mean colour of the bubble's pixels whose offset from its centre, in radii, `chosen`
    /// takes.
    fn mean(&self, image: &RgbImage, chosen: impl Fn(Vec2) -> bool) -> Vec3 {
        let (mut sum, mut count) = (Vec3::ZERO, 0.0);
        for (x, y, pixel) in image.enumerate_pixels() {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - Vec2::from(self.centre);
            if chosen(at / self.radius) {
                sum += Vec3::from(pixel.0.map(f32::from));
                count += 1.0;
            }
        }
        assert!(count > 0.0, "the bubble is on screen: {self:?}");
        sum / count
    }

    /// The mean absolute channel difference of two captures inside the bubble.
    fn apart(&self, a: &RgbImage, b: &RgbImage) -> f32 {
        let mut difference = a.clone();
        for (pixel, other) in difference.pixels_mut().zip(b.pixels()) {
            for (channel, other) in pixel.0.iter_mut().zip(other.0) {
                *channel = channel.abs_diff(other);
            }
        }
        self.mean(&difference, |at| at.length() < 0.95)
            .element_sum()
            / 3.0
    }
}

#[test]
fn still_looks_differ_flash_at_the_target_raise_a_foundation_and_leave_the_videos_as_they_were() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let directory = tempfile::tempdir().expect("a directory");
    let out = directory.path();
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe().expect("this test"));
    command.args(["--ignored", "--exact", "--nocapture", CHILD_TEST]);
    command.env(CHILD_OUT_VAR, out);
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("bubble looks");
    let staged: Staged =
        ron::from_str(&std::fs::read_to_string(out.join(REPORT_FILE)).expect("a report"))
            .expect("the child's report");
    let shot = |name: &str| {
        image::open(out.join(format!("{name}.png")))
            .expect("a capture")
            .to_rgb8()
    };

    let video = shot("before-video");
    let again = staged.apart(&video, &shot("before-again"));
    assert!(again < SAME_LOOK, "the videos after the switch: {again}");
    let first = staged.apart(&shot(FIRST_MODELS), &shot("before-models"));
    assert!(
        first < SAME_LOOK,
        "the first picture of the models: {first}"
    );
    let looks = BubbleLook::ALL.map(|look| (look, shot(&format!("before-{}", look.name()))));
    for (index, (look, image)) in looks.iter().enumerate() {
        for (other, other_image) in &looks[index + 1..] {
            let apart = staged.apart(image, other_image);
            eprintln!("{look:?} and {other:?}: {apart:.1} apart");
            assert!(apart > LOOKS_APART, "{look:?} and {other:?}: {apart}");
        }
    }

    check_foundation(out);
    let aim = Vec2::from(staged.aim);
    let palette = Vec3::from(staged.palette);
    for look in BubbleLook::STILL {
        let before = shot(&format!("before-{}", look.name()));
        let after = shot(&format!("release-{}", look.name()));
        let line = staged.mean(&before, |at| (0.93..0.98).contains(&at.length()));
        assert!(
            line.distance(palette) < 90.0,
            "{look:?}: the outline {line} is the owner's {palette}"
        );
        let gain = |ring: std::ops::Range<f32>, side: f32| {
            let part =
                |at: Vec2| ring.contains(&at.length()) && at.normalize().dot(aim) * side > 0.9;
            (staged.mean(&after, part) - staged.mean(&before, part)).x
        };
        for (place, ring) in [("inside", 0.7..0.85), ("beyond", 1.08..1.25)] {
            let (near, far) = (gain(ring.clone(), 1.0), gain(ring, -1.0));
            eprintln!("{look:?}: {place} the outline the shot adds {near:.1} towards the target, {far:.1} away from it");
            assert!(
                near > FLASH_LEVELS && near > 2.0 * far.abs(),
                "{look:?} {place}: {near}, {far}"
            );
        }
    }
}

/// A foundation raised by half: its gauge is full on the right and empty on the left, its picture
/// stands below and is a pale plan above, and the ground covers no part of its tile.
fn check_foundation(out: &Path) {
    let staged: Staged =
        ron::from_str(&std::fs::read_to_string(out.join(FOUNDATION_FILE)).expect("a report"))
            .expect("the child's report");
    let palette = Vec3::from(staged.palette);
    for look in BubbleLook::STILL {
        let image = image::open(out.join(format!("foundation-{}.png", look.name())))
            .expect("a capture")
            .to_rgb8();
        let gauge = |side: f32| {
            let part = |at: Vec2| (0.88..0.92).contains(&(at.x * side)) && at.y.abs() < 0.3;
            staged.mean(&image, part).element_sum() / 3.0
        };
        let (full, empty) = (gauge(1.0), gauge(-1.0));
        eprintln!("{look:?}: the gauge is {full:.0} on the right, {empty:.0} on the left");
        assert!(full > empty + 60.0, "{look:?}: {full}, {empty}");
        for side in [-1.0, 1.0] {
            let line = staged.mean(&image, |at| {
                at.x.abs() < 0.3 && (0.73..0.75).contains(&(at.y * side))
            });
            // The bevel lights the upper line and darkens the lower one, so only the hue is held.
            assert!(
                line.normalize().dot(palette.normalize()) > 0.97,
                "{look:?}: the outline {line} is the owner's {palette}"
            );
        }
    }
}

/// For each of [`BAR_HEIGHTS`], each staged bubble's points along its overhead bar, in pixels.
type BarPoints = Vec<Vec<Vec<[f32; 2]>>>;

#[test]
fn no_look_covers_the_bar_above_its_own_bubble() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let directory = tempfile::tempdir().expect("a directory");
    let out = directory.path();
    let mut command = gpu_run::offscreen_gpu_command(&std::env::current_exe().expect("this test"));
    command.args(["--ignored", "--exact", "--nocapture", BARS_CHILD_TEST]);
    command.env(CHILD_OUT_VAR, out);
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("bubble bars");
    let heights: BarPoints =
        ron::from_str(&std::fs::read_to_string(out.join(BARS_FILE)).expect("a report"))
            .expect("the child's report");
    assert_eq!(heights.len(), BAR_HEIGHTS.len());
    let mut covered = Vec::new();
    for (height, bubbles) in heights.iter().enumerate() {
        for look in BubbleLook::ALL {
            let image = image::open(out.join(format!("bars-{height}-{}.png", look.name())))
                .expect("a capture")
                .to_rgb8();
            for (bubble, points) in bubbles.iter().enumerate() {
                for [x, y] in points {
                    let [red, green, blue] = image.get_pixel(*x as u32, *y as u32).0.map(f32::from);
                    if green < 1.5 * red.max(blue) {
                        covered.push(format!(
                            "{look:?}, height {height}, bubble {bubble}: {red}, {green}, {blue}"
                        ));
                    }
                }
            }
        }
    }
    assert!(covered.is_empty(), "covered bars: {covered:#?}");
}

/// The child of the test above.
#[test]
#[ignore = "a GPU child of the test above"]
fn bars_child() {
    let Some(out) = std::env::var_os(CHILD_OUT_VAR).map(PathBuf::from) else {
        eprintln!("{CHILD_OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mut harness = gpu_battle::boot_on_gpu(SKIRMISH_SCENARIO, SIZE);
    gpu_battle::ready(&mut harness);
    let hall = harness.local_structure();
    let at = harness.simulated_position(hall);
    let mut staged = vec![hall];
    for (mover, side) in [(MoverType::Ground, -6.0), (MoverType::Air, 6.0)] {
        staged.push(stage_laden(&mut harness, mover, at + Vec2::new(side, 0.0)));
    }
    staged.extend(stage_models(&mut harness, at));
    gpu_battle::run_ticks(&mut harness, 2);
    let mut selection = harness.app.world_mut().resource_mut::<BattleSelection>();
    selection.clear();
    selection.extend(staged.iter().copied());
    let mut heights = BarPoints::new();
    for (height, offset) in BAR_HEIGHTS.into_iter().enumerate() {
        {
            let world = harness.app.world_mut();
            let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
            camera.target = at - Vec2::new(0.0, offset);
            camera.distance = BARS_DISTANCE;
        }
        settle(&mut harness);
        for look in BubbleLook::ALL {
            wear(&mut harness, look);
            gpu_battle::capture(
                &mut harness,
                &out,
                &format!("bars-{height}-{}", look.name()),
            );
        }
        heights.push(
            staged
                .iter()
                .map(|&id| {
                    let (centre, radius) = pose(&harness, id);
                    // The health bar: full, one world unit wide, its front face.
                    let bar = centre + Vec3::new(0.0, 1.35 * radius + 0.025, 0.025);
                    (-4_i8..=4)
                        .map(|step| bar + Vec3::X * f32::from(step) * 0.11)
                        .map(|point| harness.screen_position(point).to_array())
                        .collect()
                })
                .collect(),
        );
    }
    std::fs::write(
        out.join(BARS_FILE),
        ron::to_string(&heights).expect("plain data"),
    )
    .expect("the parent's directory is writable");
}

/// Stages the smallest unit with media that moves by `mover` at `at`, laden: the sign of its load
/// makes a still look draw it beyond its outline while it stands.
fn stage_laden(harness: &mut Harness, mover: MoverType, at: Vec2) -> EntityId {
    let assets = battle_harness::assets();
    let world = harness.world_mut();
    let kind = world
        .catalog
        .archetypes()
        .filter(|kind| {
            !matches!(kind.shape, ShapeKind::BuildingDome { .. })
                && kind.selectable
                && kind.default_locomotion.mover_type == mover
                && kind.drawn_radius() >= SimScalar::HALF
                && battle_harness::presentable(&assets, &kind.slug)
        })
        .min_by_key(|kind| (kind.drawn_radius(), kind.unit_type_id))
        .expect("the catalog ships such a unit with media")
        .unit_type_id;
    let id = world
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(at))
        .expect("room beside the hall");
    world.entities.get_mut(&id).expect("spawned").cargo = Some(sim_core::entity::Cargo {
        kind: ResourceKind::Mineral,
        amount: 5,
    });
    id
}

/// Stages one unit of every type with a 3D model about `at`, in [`MODEL_ROW`].
fn stage_models(harness: &mut Harness, at: Vec2) -> Vec<EntityId> {
    let models = UnitModelsData::load(&battle_harness::assets()).expect("the shipped models");
    let (middle, step) = MODEL_ROW;
    let first = at + middle - Vec2::X * step * (models.models.len() - 1) as f32 / 2.0;
    let world = harness.world_mut();
    let staged = models.models.keys().enumerate().map(|(place, slug)| {
        let kind = world.catalog.id_by_slug(slug).expect("a unit's slug");
        let spot = first + Vec2::X * step * place as f32;
        world
            .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(spot))
            .expect("room behind the hall")
    });
    staged.collect()
}

/// Steps until the camera's look height rests, [`SETTLE_FRAMES`] at most: a frame of `lavapipe` on a busy
/// machine takes seconds.
fn settle(harness: &mut Harness) {
    let mut height = f32::NAN;
    for _ in 0..SETTLE_FRAMES {
        harness.step(1);
        let world = harness.app.world_mut();
        let now = world.query::<&client::RtsCamera>().single(world).look_at_y;
        if (now - height).abs() < 1e-4 {
            break;
        }
        height = now;
    }
}

/// Wears `look` and draws it.
fn wear(harness: &mut Harness, look: BubbleLook) {
    if look == BubbleLook::Models {
        harness.wear_models();
    }
    *harness.app.world_mut().resource_mut::<BubbleLook>() = look;
    harness.step(3);
}

/// The swing of `id` in the presented snapshot.
fn swing(harness: &Harness, id: EntityId) -> Option<AttackSwing> {
    let session = harness.app.world().resource::<BattleSession>();
    let bubbles = &session.frames.presented().bubbles;
    bubbles
        .iter()
        .find(|bubble| bubble.entity_id == id)?
        .attack_swing
}

/// Stages a shooter and its target and returns the shooter: the smallest armed ground unit with
/// media whose wind-up shows a tick before its shot, chosen by catalog property.
fn stage(harness: &mut Harness) -> (EntityId, EntityId) {
    let assets = battle_harness::assets();
    let at = harness.open_ground(harness.simulated_position(harness.local_structure()), 9.0);
    let world = harness.world_mut();
    let kind = world
        .catalog
        .archetypes()
        .filter(|kind| {
            !matches!(kind.shape, ShapeKind::BuildingDome { .. })
                && kind.selectable
                && kind.default_locomotion.mover_type == MoverType::Ground
                && battle_harness::presentable(&assets, &kind.slug)
                && kind.weapon.as_ref().is_some_and(|weapon| {
                    weapon.max_range > SimScalar::from_i32(4)
                        && weapon.max_range < SimScalar::from_i32(7)
                })
        })
        .min_by_key(|kind| (kind.drawn_radius(), kind.unit_type_id))
        .expect("the catalog ships a ranged unit with media")
        .unit_type_id;
    let shooter = world
        .spawn_unit(kind, LOCAL_PLAYER, battle_harness::sim_position(at))
        .expect("open ground");
    let target = at + Vec2::new(3.0, 0.0);
    let target = world
        .spawn_unit(kind, PlayerId(1), battle_harness::sim_position(target))
        .expect("open ground beside it");
    let archetype = world.catalog.get(kind).expect("picked").clone();
    eprintln!("the shooter is {}", archetype.slug);
    for id in [shooter, target] {
        let unit = world.entities.get_mut(&id).expect("spawned");
        unit.max_hp = SimScalar::from_i32(100_000);
        unit.hp = unit.max_hp;
    }
    (shooter, target)
}

/// The child of the test above.
#[test]
#[ignore = "a GPU child of the test above"]
fn bubble_look_child() {
    let Some(out) = std::env::var_os(CHILD_OUT_VAR).map(PathBuf::from) else {
        eprintln!("{CHILD_OUT_VAR} is not set: this child runs only under its parent");
        return;
    };
    let mut harness = gpu_battle::boot_on_gpu(SKIRMISH_SCENARIO, SIZE);
    gpu_battle::ready(&mut harness);
    let (shooter, target) = stage(&mut harness);
    gpu_battle::run_ticks(&mut harness, 2);
    let at = harness.simulated_position(shooter);
    {
        let world = harness.app.world_mut();
        let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
        camera.target = at;
        camera.distance = DISTANCE;
    }
    harness.step(SETTLE_FRAMES);
    // To the tick before a release, in the shooter's own rhythm.
    let mut ticks = 0;
    while !swing(&harness, shooter).is_some_and(|swing| {
        let next = swing.elapsed_ticks + 1;
        next % swing.period_ticks == swing.damage_point_ticks % swing.period_ticks
    }) {
        gpu_battle::run_ticks(&mut harness, 1);
        ticks += 1;
        assert!(ticks < MOST_TICKS, "the shooter fires");
    }
    report(&mut harness, shooter, target, &out.join(REPORT_FILE));
    harness.wear_models();
    gpu_battle::capture(&mut harness, &out, FIRST_MODELS);
    for look in BubbleLook::ALL {
        wear(&mut harness, look);
        gpu_battle::capture(&mut harness, &out, &format!("before-{}", look.name()));
    }
    wear(&mut harness, BubbleLook::Video);
    gpu_battle::capture(&mut harness, &out, "before-again");
    gpu_battle::run_ticks(&mut harness, 1);
    for look in BubbleLook::STILL {
        wear(&mut harness, look);
        gpu_battle::capture(&mut harness, &out, &format!("release-{}", look.name()));
    }
    let foundation = stage_foundation(&mut harness, at);
    gpu_battle::run_ticks(&mut harness, 1);
    let at = harness.simulated_position(foundation);
    {
        let world = harness.app.world_mut();
        let mut camera = world.query::<&mut client::RtsCamera>().single_mut(world);
        camera.target = at;
    }
    harness.step(SETTLE_FRAMES);
    report(&mut harness, foundation, target, &out.join(FOUNDATION_FILE));
    for look in BubbleLook::STILL {
        wear(&mut harness, look);
        gpu_battle::capture(&mut harness, &out, &format!("foundation-{}", look.name()));
    }
}

/// Stages the smallest producer with media near `near` as a foundation raised by half.
fn stage_foundation(harness: &mut Harness, near: Vec2) -> EntityId {
    let assets = battle_harness::assets();
    let at = harness.open_ground(near, 7.0);
    let world = harness.world_mut();
    let kind = world
        .catalog
        .archetypes()
        .filter(|kind| {
            matches!(kind.shape, ShapeKind::BuildingDome { .. })
                && !kind.trains_units.is_empty()
                && kind.supply_provided.is_zero()
                && battle_harness::presentable(&assets, &kind.slug)
        })
        .min_by_key(|kind| (kind.drawn_radius(), kind.unit_type_id))
        .expect("the catalog ships a producer with media")
        .unit_type_id;
    let id = (0..12_u32)
        .flat_map(|x| (0..12_u32).map(move |y| (x, y)))
        .find_map(|(x, y)| {
            let cell = (at.x as u32 + x - 6, at.y as u32 + y - 6);
            world
                .spawn_structure(kind, LOCAL_PLAYER, cell.0, cell.1)
                .ok()
        })
        .expect("room for a structure");
    let entity = world.entities.get_mut(&id).expect("spawned");
    entity.construction = Some(sim_core::production::construction::Construction {
        remaining_ticks: 5_000,
        total_ticks: 10_000,
        hp_per_tick: SimScalar::ZERO,
        final_hp_residue: SimScalar::ZERO,
        paid_minerals: 0,
        paid_gas: 0,
        last_worked_tick: None,
        raising: sim_core::production::construction::Raising::Builders,
        consumed_builder: None,
        shields_per_tick: SimScalar::ZERO,
        final_shields_residue: SimScalar::ZERO,
    });
    entity.current_anim = sim_types::AnimState::Constructing;
    id
}

/// The centre of the bubble of `id` in the presented snapshot and its radius, in world units.
fn pose(harness: &Harness, id: EntityId) -> (Vec3, f32) {
    let session = harness.app.world().resource::<BattleSession>();
    let bubbles = &session.frames.presented().bubbles;
    let bubble = bubbles
        .iter()
        .find(|bubble| bubble.entity_id == id)
        .expect("presented");
    let [x, z, ground] = bubble.world_pos;
    let dome = matches!(bubble.shape, ShapeKind::BuildingDome { .. });
    let lift = if dome { 0.0 } else { bubble.radius };
    (Vec3::new(x, ground + lift, z), bubble.radius)
}

/// Writes where `shooter` and its target stand on the screen into the file `out`.
fn report(harness: &mut Harness, shooter: EntityId, target: EntityId, out: &Path) {
    let (centre, radius) = pose(harness, shooter);
    let (other, _) = pose(harness, target);
    let middle = harness.screen_position(centre);
    let edge = harness.screen_position(centre + Vec3::X * radius);
    let aim = (harness.screen_position(other) - middle).normalize();
    let style = harness
        .app
        .world()
        .resource::<PlayerPalette>()
        .resolve(LOCAL_PLAYER)
        .expect("a seated owner");
    let staged = Staged {
        centre: middle.to_array(),
        radius: middle.distance(edge),
        aim: aim.to_array(),
        palette: style.srgb.map(|channel| channel * 255.0),
    };
    std::fs::write(out, ron::to_string(&staged).expect("plain data"))
        .expect("the parent's directory is writable");
}
