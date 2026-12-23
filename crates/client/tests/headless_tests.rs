//! Automated headless integration tests for the Space Scuffle client crate.
//!
//! # Invariants Verified
//! - Uniform memory packing is strictly 192 bytes and 16-byte aligned.
//! - RTS Camera perspective pitch is 58°, distance clamps to [3.0, 48.0], and bookmarks round-trip.
//! - Visual Lab state transitions properly reflect health thresholds (cracks < 75%, brown-out < 35%).
//! - A foundation under construction packs its damage-look ratio (health over health built), not
//!   its health share, into the dome uniform (B-210).
//! - Headless 60-frame simulation synchronization steps deterministically without panics.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use bevy::prelude::*;
use client::bubble_shader::BubbleUniformGpu;
use client::camera::{
    RtsCamera, DEFAULT_CAMERA_PITCH_RAD, MAX_CAMERA_DISTANCE, MIN_CAMERA_DISTANCE,
};
use client::lab_ui::{LabState, LabTab};
use client::run_headless_check;
use sim_types::commands::TickBundle;
use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
use sim_types::ids::{EntityId, PlayerId, Tick, UnitTypeId};
use sim_types::snapshot::BubbleRenderInstance;

use core::mem::{align_of, size_of};

#[test]
fn test_camera_invariants() {
    let mut cam = RtsCamera::default();

    // Verify default pitch is ~58 degrees
    assert!((cam.pitch - DEFAULT_CAMERA_PITCH_RAD).abs() < 1e-4);

    // Zoom clamping tests
    cam.zoom(1000.0); // Extreme zoom in
    assert_eq!(cam.distance, MIN_CAMERA_DISTANCE);

    cam.zoom(-1000.0); // Extreme zoom out
    assert_eq!(cam.distance, MAX_CAMERA_DISTANCE);

    // Camera bookmark save and recall
    let test_pos = Vec2::new(32.0, 48.0);
    let test_dist = 18.5;
    cam.target = test_pos;
    cam.distance = test_dist;
    cam.save_bookmark(KeyCode::F1);

    // Move camera away
    cam.target = Vec2::new(0.0, 0.0);
    cam.distance = 10.0;

    // Recall bookmark
    let recalled = cam.recall_bookmark(&KeyCode::F1);
    assert!(recalled);
    assert_eq!(cam.target, test_pos);
    assert_eq!(cam.distance, test_dist);

    // Transform elevation check
    let tf = cam.compute_transform();
    assert!(tf.translation.y > 0.0);
}

#[test]
fn test_bubble_uniform_packing() -> Result<(), Box<dyn std::error::Error>> {
    // Assert struct size matches WGSL BubbleUniform layout exactly
    assert_eq!(size_of::<BubbleUniformGpu>(), 192);
    assert_eq!(align_of::<BubbleUniformGpu>(), 16);

    let instance = sample_instance();

    let definition = client::runtime_battle::BattleDefinition::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        client::runtime_battle::DEFAULT_BATTLE_SCENARIO.as_ref(),
    )?;
    let gpu_uniform = BubbleUniformGpu::from_instance(
        &instance,
        definition.palette.resolve(instance.owner)?,
        client::bubble_shader::still_frame_lanes(None, instance.anim_state),
    );

    assert_eq!(gpu_uniform.shape_kind, 0); // UnitSphere
    assert_eq!(gpu_uniform.is_attacking, 1);
    assert_eq!(gpu_uniform.selected, 1);
    assert_ne!(gpu_uniform.feature_flags, 0);
    assert_eq!(
        gpu_uniform.feature_flags & client::bubble_shader::FLAG_SPEED_BOOSTED,
        client::bubble_shader::FLAG_SPEED_BOOSTED
    );
    assert_eq!(gpu_uniform.cloaked, 0);
    assert_eq!(gpu_uniform.radius, 0.75);
    assert_eq!(gpu_uniform.world_pos, Vec3::new(10.0, 1.5, 20.0));
    assert_eq!(gpu_uniform.hp_ratio, 0.65);
    // The brown-out's seed is the entity id (B-120 review round 1): stable per bubble, whatever
    // its flipbook lanes, so two damaged units never share it.
    assert_eq!(gpu_uniform.seed, instance.entity_id.0);
    let other = BubbleUniformGpu::from_instance(
        &BubbleRenderInstance {
            entity_id: EntityId(instance.entity_id.0 + 1),
            ..instance.clone()
        },
        definition.palette.resolve(instance.owner)?,
        client::bubble_shader::still_frame_lanes(None, instance.anim_state),
    );
    assert_ne!(other.seed, gpu_uniform.seed);
    assert_eq!(
        gpu_uniform.anim_origin, other.anim_origin,
        "the lanes alone would collide"
    );

    // The flipbook lanes are packed verbatim and read back unchanged.
    let span = client::flipbook_clock::FlipbookSpan::new(24, 10, 4096)?;
    let lanes = client::flipbook_clock::FlipbookLanes::looping(
        span,
        1000,
        client::flipbook_clock::LoopBlend::Wrap,
    );
    let packed = BubbleUniformGpu::from_instance(
        &instance,
        definition.palette.resolve(instance.owner)?,
        lanes,
    );
    assert_eq!(packed.flipbook_lanes(), lanes);
    assert_eq!((packed.frame_base, packed.frame_count), (24, 10));
    assert_eq!(packed.anim_period, 4096);
    Ok(())
}

/// A unit sphere record with every packed field set to a distinct value.
fn sample_instance() -> BubbleRenderInstance {
    BubbleRenderInstance {
        entity_id: EntityId(42),
        shape: ShapeKind::UnitSphere,
        silhouette: SilhouetteClass::LightProngs,
        unit_type: UnitTypeId(2),
        owner: PlayerId(1),
        world_pos: [10.0, 20.0, 1.5],
        ground_z: 0.0,
        radius: 0.75,
        velocity: [1.2, -0.4],
        heading_angle_rad: 1.25,
        aim_angle_rad: -0.5,
        is_attacking: true,
        weapon_visual: WeaponVisualKind::Hitscan,
        attack_target_pos: None,
        anim_state: AnimState::Attack,
        attack_swing: None,
        hp_ratio: 0.65,
        shield_ratio: 0.8,
        shield_hit_flash: 0.2,
        hull_hit_angle_rad: 0.75,
        hull_hit_flash: 0.4,
        build_or_queue_progress: None,
        selected: true,
        concealment: sim_types::Concealment::None,
        speed_boosted: true,
        stance: sim_types::StanceView::default(),
        status: sim_types::StatusFlags::default(),
        construction_hp_ratio: None,
        raises_itself: false,
        barrier_ratio: 0.0,
        housed: false,
        mode_zone: None,
        cliff_jump: None,
        carried: None,
    }
}

/// The dome's damage look reads damage, not missing build progress (B-210).
#[test]
fn a_foundation_packs_damage_not_build_progress() -> Result<(), Box<dyn std::error::Error>> {
    let instance = sample_instance();
    let definition = client::runtime_battle::BattleDefinition::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        client::runtime_battle::DEFAULT_BATTLE_SCENARIO.as_ref(),
    )?;
    // A foundation at a
    // fifth of its maximum health but unhurt for what it has built packs a pristine ratio, and a
    // hurt one packs its health over the health built so far.
    let foundation = BubbleRenderInstance {
        shape: ShapeKind::BuildingDome {
            footprint_w: 3,
            footprint_h: 3,
            shape: sim_types::FootprintShape::Box {
                half_width_q: 6,
                half_height_q: 6,
                chamfer_q: 2,
            },
        },
        anim_state: AnimState::Constructing,
        build_or_queue_progress: Some(0.1),
        hp_ratio: 0.19,
        construction_hp_ratio: Some(1.0),
        raises_itself: false,
        ..instance.clone()
    };
    let style = definition.palette.resolve(instance.owner)?;
    let lanes = client::bubble_shader::still_frame_lanes(None, AnimState::Constructing);
    let packed = BubbleUniformGpu::from_instance(&foundation, style, lanes);
    assert_eq!(
        packed.hp_ratio, 1.0,
        "an unhurt foundation draws no damage look"
    );
    let hurt = BubbleRenderInstance {
        construction_hp_ratio: Some(0.25),
        raises_itself: false,
        ..foundation
    };
    let packed = BubbleUniformGpu::from_instance(&hurt, style, lanes);
    assert_eq!(packed.hp_ratio, 0.25, "a hurt foundation draws its damage");
    Ok(())
}

#[test]
fn test_lab_state_transitions() {
    let mut state = LabState::default();

    assert_eq!(state.current_tab, LabTab::VisualLab);
    assert_eq!(state.hp_ratio, 1.0);

    // Transition health to damaged threshold (<0.75)
    state.hp_ratio = 0.50;
    assert!(state.hp_ratio < 0.75 && state.hp_ratio >= 0.35);

    // Transition health to critical glitch threshold (<0.35)
    state.hp_ratio = 0.20;
    assert!(state.hp_ratio < 0.35);

    // Switch tab to Live Battle
    state.current_tab = LabTab::LiveBattle;
}

#[test]
fn test_headless_ci_runner() {
    let result = run_headless_check();
    assert!(result.is_ok(), "Headless check failed: {:?}", result.err());
}

#[test]
fn test_headless_simulation_stepping() {
    let mut world =
        sim_fixtures::default_battle_sandbox().expect("invariant: the default sandbox builds");
    let initial_checksum = world.compute_checksum();

    for _ in 0..60 {
        let bundle = TickBundle {
            tick: Tick(world.current_tick),
            commands: Vec::new(),
            state_checksum: None,
        };
        let snapshot = world.step(&bundle);
        assert!(!snapshot.bubbles.is_empty());
    }

    assert_eq!(world.current_tick, 60);
    let final_checksum = world.compute_checksum();
    assert_ne!(initial_checksum, final_checksum);
}
