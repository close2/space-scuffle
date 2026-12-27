//! A unit in the 3D look (`client::unit_models`), in the production client without a GPU: its model
//! shows where its bubble does, turns with its heading and plays the clip of what it does, and goes
//! when another look is worn. `bubble_look_gpu_tests.rs` draws it.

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

use battle_harness::{Harness, LOCAL_PLAYER};
use bevy::prelude::*;
use client::bubble_look::{still_sign, BubbleLook};
use client::bubble_shader::{BubbleDomeMaterial, BubbleInstance, FLAG_MODEL};
use client::unit_models::drawable::ModelsDrawable;
use client::unit_models::material::ModelInstanceGpu;
use client::unit_models::pose::{Act, ModelClips};
use client::unit_models::present::{ModelInstances, WornModel};
use client::unit_models::UnitModels;
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};

/// The rendered unit `id`: its record and its model, if it ever wore one.
fn rendered(harness: &mut Harness, id: EntityId) -> (BubbleInstance, Option<WornModel>) {
    let world = harness.app.world_mut();
    let mut bubbles = world.query::<(&BubbleInstance, Option<&WornModel>)>();
    let (bubble, worn) = bubbles
        .iter(world)
        .find(|(bubble, _)| bubble.0.entity_id == id)
        .expect("the unit is rendered");
    (bubble.clone(), worn.cloned())
}

/// Whether the model of `id` shows, and which way it looks on the map plane.
fn model_of(harness: &mut Harness, id: EntityId) -> (bool, Vec2) {
    let (_, worn) = rendered(harness, id);
    let model = worn.expect("the unit has a model").model;
    let entity = harness.app.world().entity(model);
    let shows = entity.get::<Visibility>() != Some(&Visibility::Hidden);
    let ahead = entity.get::<Transform>().expect("placed").rotation * Vec3::X;
    (shows, Vec2::new(ahead.x, ahead.z))
}

/// The least unit type with a model whose weapon reaches farther than its arm, and its clips.
fn shooter(harness: &Harness) -> (UnitTypeId, ModelClips) {
    let models = &harness.app.world().resource::<UnitModels>().models;
    models
        .iter()
        .find(|(kind, _)| {
            let kind = harness.world().catalog.get(**kind).expect("a unit");
            let weapon = kind.weapon.as_ref();
            weapon.is_some_and(|weapon| weapon.max_range > SimScalar::from_i32(3))
        })
        .map(|(kind, model)| (*kind, model.clips))
        .expect("a ranged unit has a model")
}

fn spawn(harness: &mut Harness, kind: UnitTypeId, owner: PlayerId, at: Vec2) -> EntityId {
    let world = harness.world_mut();
    let id = world
        .spawn_unit(kind, owner, battle_harness::sim_position(at))
        .expect("open ground");
    let unit = world.entities.get_mut(&id).expect("spawned");
    unit.max_hp = SimScalar::from_i32(10_000);
    unit.hp = unit.max_hp;
    id
}

/// Whether the bubble of `id` leaves its body to a model.
fn bubble_makes_way(harness: &mut Harness, id: EntityId) -> bool {
    let world = harness.app.world_mut();
    let mut bubbles = world.query::<(&BubbleInstance, &MeshMaterial3d<BubbleDomeMaterial>)>();
    let (_, material) = bubbles
        .iter(world)
        .find(|(bubble, _)| bubble.0.entity_id == id)
        .expect("the unit is rendered");
    let materials = world.resource::<Assets<BubbleDomeMaterial>>();
    let shown = materials.get(&material.0).expect("a material");
    shown.uniform.feature_flags & FLAG_MODEL != 0
}

#[test]
fn a_unit_keeps_the_solid_look_until_the_renderer_can_draw_its_model() {
    let mut harness = Harness::battle();
    harness.wear_models();
    let (kind, _) = shooter(&harness);
    // A renderer that is not there yet: the harness has none of its own.
    harness.app.init_resource::<ModelsDrawable>();
    let home = harness.simulated_position(harness.local_structure());
    let at = harness.open_ground(home, 9.0);
    let unit = spawn(&mut harness, kind, LOCAL_PLAYER, at);
    harness.resume();
    harness.step(4);
    assert!(!bubble_makes_way(&mut harness, unit), "the token stays");
    assert!(rendered(&mut harness, unit).1.is_none(), "without a model");

    harness.app.world().resource::<ModelsDrawable>().note();
    harness.step(1);
    assert!(bubble_makes_way(&mut harness, unit), "the token goes");
    assert!(
        model_of(&mut harness, unit).0,
        "in the frame its model comes"
    );
}

#[test]
fn a_model_shows_turns_and_changes_its_clip_with_what_its_unit_does() {
    let mut harness = Harness::battle();
    assert!(!harness.app.world().contains_resource::<UnitModels>());
    harness.wear_models();
    harness.step(1);
    let (kind, clips) = shooter(&harness);
    let home = harness.simulated_position(harness.local_structure());
    let at = harness.open_ground(home, 9.0);
    let unit = spawn(&mut harness, kind, LOCAL_PLAYER, at);
    harness.resume();
    harness.step(4);
    let (_, worn) = rendered(&mut harness, unit);
    assert_eq!(worn.expect("a model").act, Act::Rest);
    assert!(model_of(&mut harness, unit).0, "the model shows");

    // It walks: its loop runs on, and it looks where it goes.
    let target = battle_harness::sim_position(at + Vec2::new(-4.0, 3.0));
    let tick = Tick(harness.world().current_tick);
    harness.world_mut().process_commands(&TickBundle {
        tick,
        commands: vec![PlayerCommand {
            player_id: LOCAL_PLAYER,
            entities: vec![unit],
            order: UnitOrder::Move { target },
            queue: false,
        }],
        state_checksum: None,
    });
    let mut poses = Vec::new();
    for _ in 0..25 {
        harness.step(1);
        let worn = rendered(&mut harness, unit).1.expect("a model");
        if matches!(worn.act, Act::Walk(_)) {
            poses.push(worn.pose.to);
        }
    }
    assert!(poses.iter().all(|&pose| pose < clips.attack.first));
    poses.dedup();
    assert!(poses.len() > 5, "the feet move: {poses:?}");
    let heading = Vec2::from_angle(rendered(&mut harness, unit).0 .0.heading_angle_rad);
    let (_, ahead) = model_of(&mut harness, unit);
    assert!(ahead.distance(heading) < 1e-3, "{ahead} is not {heading}");

    // An enemy in reach: the attack clip plays.
    let near = harness.simulated_position(unit) + Vec2::new(2.5, 0.0);
    spawn(&mut harness, kind, PlayerId(1), near);
    let strikes = (0..200).any(|_| {
        harness.step(1);
        let worn = rendered(&mut harness, unit).1.expect("a model");
        matches!(worn.act, Act::Strike(..)) && worn.pose.to >= clips.attack.first
    });
    assert!(strikes, "the unit fires");

    *harness.app.world_mut().resource_mut::<BubbleLook>() = BubbleLook::Solid;
    harness.step(2);
    assert!(!model_of(&mut harness, unit).0, "another look hides it");
}

/// The row of the model of `id`, which its transform names, and the lane of its bubble's signs.
fn row_and_lane(harness: &mut Harness, id: EntityId) -> (ModelInstanceGpu, u32) {
    let world = harness.app.world_mut();
    let mut bubbles = world.query::<(
        &BubbleInstance,
        &MeshMaterial3d<BubbleDomeMaterial>,
        &WornModel,
    )>();
    let (_, material, worn) = bubbles
        .iter(world)
        .find(|(bubble, ..)| bubble.0.entity_id == id)
        .expect("the unit is rendered");
    let materials = world.resource::<Assets<BubbleDomeMaterial>>();
    let signs = materials.get(&material.0).expect("a material");
    let placed = world.entity(worn.model).get::<Transform>();
    let scale = placed.expect("a placed model").scale;
    let slot = (scale.y / scale.x).round() as usize - 1;
    let rows = world.resource::<ModelInstances>().rows();
    (
        rows.get(slot).copied().unwrap_or_default(),
        signs.uniform.is_attacking,
    )
}

#[test]
fn hits_and_channels_of_both_sides_reach_the_shaders_of_models_and_videos() {
    let mut harness = Harness::boot(client::ClientMode::Skirmish);
    harness.start_south();
    harness.finish_loading();
    harness.wear_models();
    let home = harness.simulated_position(harness.local_structure());
    let at = harness.open_ground(home, 6.0);
    let (kind, _) = shooter(&harness);
    {
        // No unit with a model channels in the shipped catalog: this one borrows the ability.
        let catalog = &mut harness.world_mut().catalog;
        let lender = catalog.archetypes().find(|kind| {
            let first = kind.abilities.first();
            first.is_some_and(|ability| ability.channel.is_some())
        });
        let abilities = lender.expect("a unit channels").abilities.clone();
        let borrower = catalog.get_mut(kind).expect("the shooter");
        borrower.abilities = abilities;
        (borrower.weapon, borrower.ground_weapon, borrower.air_weapon) = (None, None, None);
    }
    let own = spawn(&mut harness, kind, LOCAL_PLAYER, at);
    let enemy = spawn(&mut harness, kind, PlayerId(1), at + Vec2::new(2.0, 0.0));
    harness.resume();
    harness.step(4);
    for id in [own, enemy] {
        let row = row_and_lane(&mut harness, id).0;
        assert_eq!(row.state.truncate().truncate(), Vec2::ZERO, "no hit");
        assert_eq!(row.signs & still_sign::CHANNEL, 0, "no channel");
    }

    // The hull of the one and the shield of the other.
    let world = harness.world_mut();
    let unit = world.entities.get_mut(&own).expect("own");
    unit.hull_hit_flash_ticks = 8;
    let unit = world.entities.get_mut(&enemy).expect("enemy");
    unit.shield_hit_flash_ticks = 8;
    // The blinks last a few ticks and begin when the presented clock reaches the hit.
    let (mut hull, mut shield) = (Vec4::ZERO, Vec4::ZERO);
    for _ in 0..12 {
        harness.step(1);
        let state = |harness: &mut Harness, id| row_and_lane(harness, id).0.state;
        hull = hull.max(state(&mut harness, own));
        shield = shield.max(state(&mut harness, enemy));
    }
    assert!(hull.x > 0.0 && hull.y == 0.0, "{hull}");
    assert!(shield.y > 0.0 && shield.x == 0.0, "{shield}");

    // Each channels at a light unit of the other side.
    let bystander = {
        let assets = battle_harness::assets();
        let kinds = harness.world().catalog.archetypes();
        let plain = kinds.filter(|kind| {
            !matches!(kind.shape, ShapeKind::BuildingDome { .. })
                && kind.selectable
                && kind.default_locomotion.mover_type == MoverType::Ground
                && battle_harness::presentable(&assets, &kind.slug)
        });
        let light = plain.min_by_key(|kind| (kind.drawn_radius(), kind.unit_type_id));
        light.expect("a light unit").unit_type_id
    };
    for (caster, foe, aside) in [(own, PlayerId(1), 0.0), (enemy, LOCAL_PLAYER, 2.0)] {
        let spot = at + Vec2::new(aside, 2.0);
        let target = spawn(&mut harness, bystander, foe, spot);
        let world = harness.world_mut();
        world.entities.get_mut(&caster).expect("alive").energy = SimScalar::from_i32(200);
        assert!(world.execute_ability(caster, 0, None, Some(target)));
        for look in [BubbleLook::Models, BubbleLook::Video] {
            *harness.app.world_mut().resource_mut::<BubbleLook>() = look;
            harness.step(3);
            let (row, lane) = row_and_lane(&mut harness, caster);
            let signs = if look == BubbleLook::Models {
                row.signs
            } else {
                lane
            };
            assert_ne!(signs & still_sign::CHANNEL, 0, "{look:?}: {caster:?}");
        }
    }
}
