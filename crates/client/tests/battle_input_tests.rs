//! Drives selection and orders through the real client plugin with real input events.
//!
//! # Responsibility
//! Boots the production [`client::ClientAppPlugin`] on the real default scenario, sends Bevy the
//! same keyboard, mouse and cursor events the window backend would, and asserts on the resulting
//! ECS state and on the simulation itself: units moved, stopped or received the attack order.
//!
//! # Limits
//! There is no window and no renderer here. Bevy's input, egui, camera and scheduling systems all
//! run, but pixels are not drawn and the operating system delivers nothing. Rings are checked by
//! their ECS visibility and material uniforms.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

use bevy::input::ButtonState;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use client::battle_input::gesture::SelectionGesture;
use client::battle_input::order_marker::OrderMarkerKind;
use client::battle_input::order_path_marker::OrderPathMarker;
use client::battle_pipeline::session::BattleSession;
use client::battle_presentation::BattlePresentation;
use client::bubble_shader::{BubbleDomeMaterial, BubbleInstance, FLAG_SELECTED};
use client::indicators::SelectionRingMaterial;
use client::input_bindings::{ARMY_KEY, HOLD_POSITION_KEY, STOP_KEY};
use client::runtime_battle::SKIRMISH_SCENARIO;
use client::scene_controller::SwarmBubble;
use client::{ClientMode, LabState, LabTab, RtsCamera, SelectionState};
use sim_core::UnitArchetype;
use sim_types::{AttackOrigin, Concealment, EntityId, PlayerId, SimScalar, UnitOrder};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{sim_position, Harness, PointerInput, LOCAL_PLAYER};

/// A window position over the inspector panel.
const OVER_THE_PANEL: Vec2 = Vec2::new(100.0, 300.0);

// --- 5.1 Selection ---------------------------------------------------------------------------

#[test]
fn a_clicked_unit_keeps_its_ring_and_bar_while_the_battle_runs() {
    let mut harness = Harness::battle();
    let [unit, other, ..] = harness.local_army()[..] else {
        panic!("the scenario gives the player an army");
    };

    harness.select(unit);
    assert_eq!(harness.selection().ids(), [unit]);
    assert!(harness.draws_selected(unit), "shown on the same frame");

    harness.resume();
    harness.step(30);
    assert!(harness.world().current_tick > 0, "the battle must advance");
    assert!(harness.draws_selected(unit), "snapshots must not clear it");
    assert!(!harness.draws_selected(other));
}

/// The shadow maps draw a whole mesh whatever its shader leaves clear, so a symbol that casts shows
/// as a black shape on the ground: the ring quad of a selected flyer lay beside it as a square.
#[test]
fn no_battle_symbol_casts_a_shadow() {
    // The void's backdrop is unlit too, but lies far below the map, where a shadow meets nothing.
    const BELOW_THE_MAP: f32 = -20.0;
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let unit = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .expect("the skirmish gives the player a mobile unit")
        .id;
    harness.look_at_unit(unit);
    harness.select(unit);
    let first = harness.open_ground(harness.simulated_position(unit), 3.0);
    let second = harness.open_ground(first, 3.0);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        for place in [first, second] {
            let on_screen = harness.ground_on_screen(place);
            harness.click(MouseButton::Right, on_screen);
        }
    });
    harness.resume();
    harness.step(5);

    let world = harness.app.world_mut();
    let casters: Vec<bool> = world
        .query_filtered::<Has<NotShadowCaster>, With<MeshMaterial3d<SelectionRingMaterial>>>()
        .iter(world)
        .map(|shadowless| !shadowless)
        .collect();
    assert!(!casters.is_empty(), "every unit has a ring");
    let rings = casters.iter().filter(|caster| **caster).count();
    assert_eq!(rings, 0, "of {} reticles", casters.len());

    let mut drawn = world.query::<(
        Entity,
        &MeshMaterial3d<StandardMaterial>,
        &GlobalTransform,
        Has<NotShadowCaster>,
    )>();
    let materials = world.resource::<Assets<StandardMaterial>>();
    let unlit: Vec<(Entity, bool)> = drawn
        .iter(world)
        .filter(|(_, material, place, _)| {
            place.translation().y > BELOW_THE_MAP
                && materials.get(&material.0).is_some_and(|found| found.unlit)
        })
        .map(|(entity, _, _, shadowless)| (entity, shadowless))
        .collect();
    assert!(
        world
            .query::<&OrderPathMarker>()
            .iter(world)
            .next()
            .is_some(),
        "the queued orders show their path"
    );
    assert!(!unlit.is_empty(), "every unit has bars");
    for (entity, shadowless) in unlit {
        assert!(
            shadowless,
            "an unlit symbol casts: {:?}",
            world
                .inspect_entity(entity)
                .map(|info| info.name().to_owned())
                .collect::<Vec<_>>()
        );
    }
}

/// The ends, on the map plane, of the order-path lines the frame shows.
fn order_lines(harness: &mut Harness) -> Vec<Vec2> {
    let world = harness.app.world_mut();
    world
        .query::<(&OrderPathMarker, &Transform, &Visibility)>()
        .iter(world)
        .filter(|(marker, _, visibility)| {
            matches!(marker, OrderPathMarker::Line(_)) && **visibility != Visibility::Hidden
        })
        // The unit plane's far end is at local x = 0.5.
        .map(|(_, line, _)| line.transform_point(Vec3::new(0.5, 0.0, 0.0)).xz())
        .collect()
}

/// Q0289: the order lines of a selected army must not cover its fight. Units that fight a target
/// they found themselves draw none; the player's attack on that target draws one for the group.
#[test]
fn only_an_ordered_attack_draws_a_line_and_a_group_shares_it() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = harness.local_army()[0];
    let meeting = harness.open_ground(harness.simulated_position(worker), 8.0);
    let world = harness.world_mut();
    let soldier = world
        .catalog
        .archetypes()
        .find(|unit| unit.slug == "pulse_bot")
        .expect("the catalog has a soldier")
        .unit_type_id;
    let mut place = |owner, at: Vec2| {
        let id = world
            .spawn_unit(soldier, owner, sim_position(at))
            .expect("open ground");
        let unit = world.entities.get_mut(&id).expect("spawned");
        // Nobody dies during the test.
        unit.max_hp = SimScalar::from_num(10_000);
        unit.hp = unit.max_hp;
        id
    };
    let enemy = place(PlayerId(1), meeting);
    let army = [-1.5, 0.0, 1.5].map(|x| place(LOCAL_PLAYER, meeting + Vec2::new(x, 3.0)));
    harness.look_at(meeting);
    harness
        .app
        .world_mut()
        .resource_mut::<client::battle_selection::BattleSelection>()
        .extend(army.iter().copied());
    harness.resume();
    let attacks = |harness: &Harness, wanted: AttackOrigin| {
        army.iter().all(|id| {
            matches!(
                harness.world().entities[id].order_queue.front(),
                Some(UnitOrder::AttackTarget { target, origin })
                    if *target == enemy && *origin == wanted
            )
        })
    };
    let mut frames = 0;
    while !attacks(&harness, AttackOrigin::Acquired) {
        frames += 1;
        assert!(frames < 200, "the army never found the enemy");
        harness.step(1);
    }
    harness.step(3);
    assert!(attacks(&harness, AttackOrigin::Acquired), "still fighting");
    assert_eq!(order_lines(&mut harness), [], "nobody ordered this attack");

    let at = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Right, at);
    harness.step(5);
    assert!(
        attacks(&harness, AttackOrigin::Explicit),
        "the click's order"
    );
    let lines = order_lines(&mut harness);
    assert_eq!(lines.len(), 1, "one line for the group: {lines:?}");
    let target = harness.simulated_position(enemy);
    assert!(lines[0].distance(target) < 1.0, "{lines:?} to {target}");
}

#[test]
fn a_click_on_nothing_clears_the_selection() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);

    let empty_ground = harness.ground_on_screen(harness.near(unit, Vec2::new(-5.0, -5.0)));
    harness.click(MouseButton::Left, empty_ground);

    assert_eq!(harness.selection().ids().len(), 0);
    assert!(!harness.draws_selected(unit));
}

#[test]
fn a_shift_click_on_nothing_keeps_the_selection() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);

    let empty_ground = harness.ground_on_screen(harness.near(unit, Vec2::new(-5.0, -5.0)));
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Left, empty_ground);
    });

    assert_eq!(harness.selection().ids(), [unit]);
}

#[test]
fn a_click_on_the_inspector_leaves_the_selection_alone() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);

    harness.click(MouseButton::Left, OVER_THE_PANEL);

    assert_eq!(harness.selection().ids(), [unit]);
}

/// The id of the unit [`hide_the_marked_bubble`] hides.
#[derive(Resource)]
struct HiddenUnit(EntityId);

/// Hides the bubble of [`HiddenUnit`] on every frame, after
/// [`apply_battle_fog`](client::battle_hud::fog::apply_battle_fog), which owns a live bubble's
/// visibility under every profile and would show it again on the next frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn hide_the_marked_bubble(
    hidden: Res<'_, HiddenUnit>,
    mut bubbles: Query<'_, '_, (&BubbleInstance, &mut Visibility)>,
) {
    for (bubble, mut visibility) in &mut bubbles {
        if bubble.0.entity_id == hidden.0 {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// The picker reads the bubble's drawn visibility, whichever presentation rule hid it.
#[test]
fn a_hidden_bubble_is_clicked_through() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let position = harness.unit_on_screen(unit);
    harness.app.insert_resource(HiddenUnit(unit));
    harness.app.add_systems(
        Update,
        hide_the_marked_bubble.after(client::battle_hud::fog::apply_battle_fog),
    );
    harness.step(2);
    let world = harness.app.world_mut();
    let drawn = world
        .query::<(&BubbleInstance, &InheritedVisibility)>()
        .iter(world)
        .find(|(bubble, _)| bubble.0.entity_id == unit)
        .map(|(_, visibility)| visibility.get())
        .expect("unit bubble");
    assert!(!drawn, "the bubble stays hidden");

    harness.click(MouseButton::Left, position);

    assert_eq!(harness.selection().ids().len(), 0);
}

#[test]
fn a_unit_behind_a_cliff_is_picked_through_it() {
    let mut harness = Harness::battle();
    let enemy = harness.enemy_units()[0];

    // The camera looks toward -Z, so ground just north of a plateau's edge is behind that edge.
    let map = &harness.world().map;
    let level = |x: u32, y: u32| map.cell(x, y).ok().map(|cell| cell.cliff_level.0);
    let (x, y) = (2..map.width() - 2)
        .flat_map(|x| (3..map.height() - 2).map(move |y| (x, y)))
        .find(|&(x, y)| {
            let edge_is_straight = (x - 1..=x + 1).all(|side| {
                level(side, y) > level(side, y - 1)
                    && level(side, y - 1) == level(side, y - 2)
                    && level(side, y + 1) == level(side, y)
                    && map.ramp_profile(side, y).is_none()
                    && map.ramp_profile(side, y - 1).is_none()
            });
            edge_is_straight && level(x, y - 1) != Some(0)
        })
        .expect("the map must have a plateau");
    let behind = Vec2::new(x as f32 + 0.5, y as f32 - 0.4);
    harness
        .world_mut()
        .entities
        .get_mut(&enemy)
        .expect("enemy")
        .position = sim_position(behind);
    harness.resume();
    harness.step(1);
    harness.pause();
    harness.look_at(behind);
    let on_plateau = harness.unit_on_screen(enemy);

    harness.click(MouseButton::Left, on_plateau);

    assert_eq!(
        harness.selection().inspected(),
        Some(enemy),
        "it is drawn through the cliff, so it can be clicked there"
    );
}

#[test]
fn a_cloaked_enemy_cannot_be_selected_or_targeted() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let enemy = harness.enemy_units()[0];
    let beside = harness.near(unit, Vec2::new(0.0, 4.0));
    let entity = harness.world_mut().entities.get_mut(&enemy).expect("enemy");
    entity.position = sim_position(beside);
    entity.is_cloaked = true;
    harness.step(1);
    harness.resume();
    harness.step(2);
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_paused = true;
    harness.step(2);

    let enemy_position = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Left, enemy_position);
    assert_eq!(harness.selection().inspected(), None);

    harness.select(unit);
    harness.click(MouseButton::Right, enemy_position);
    let session = harness.app.world().resource::<BattleSession>();
    let (_, command) = session
        .commands
        .pending_commands()
        .next()
        .expect("an order");
    assert!(
        matches!(command.order, UnitOrder::Move { .. }),
        "the order must pass through to the ground, not reveal the target"
    );
}

/// The order a right click on a concealed enemy beside the local army sends, under the skirmish's
/// fog, after a left click on it has been tried; `detected` stands a detector of the player
/// beside it.
fn click_a_concealed_enemy(
    concealment: Concealment,
    detected: bool,
) -> (Option<EntityId>, UnitOrder, EntityId) {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    harness.resume();
    harness.step(2);
    harness.pause();
    // A unit of the army's own type, apart from the crowd so that a click on it picks it alone.
    let worker = harness.local_army()[0];
    let spot = harness.open_ground(harness.simulated_position(worker), 6.0);
    let unit_type = harness.world().entities[&worker].unit_type_id;
    let soldier = harness
        .world_mut()
        .spawn_unit(unit_type, LOCAL_PLAYER, sim_position(spot))
        .expect("open ground");
    let place = harness.open_ground(spot, 3.0);
    let enemy = harness.spawn_concealed(PlayerId(1), place, concealment);
    if detected {
        let beside = harness.open_ground(place, 3.0);
        let detector = harness.detector();
        harness
            .world_mut()
            .spawn_unit(detector, LOCAL_PLAYER, sim_position(beside))
            .expect("open ground");
    }
    harness.resume();
    harness.step(3);
    harness.pause();
    assert_eq!(harness.published_concealment(enemy), concealment);
    harness.look_at(place);

    let on_screen = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Left, on_screen);
    let inspected = harness.selection().inspected();

    harness.select(soldier);
    assert_eq!(harness.selection().ids(), [soldier]);
    harness.click(MouseButton::Right, on_screen);
    let session = harness.app.world().resource::<BattleSession>();
    let (_, command) = session
        .commands
        .pending_commands()
        .next()
        .expect("an order");
    (inspected, command.order.clone(), enemy)
}

#[test]
fn an_undetected_enemy_cannot_be_selected_or_targeted_by_click_under_fog() {
    for concealment in [Concealment::Burrowed, Concealment::Cloaked] {
        let (inspected, order, _) = click_a_concealed_enemy(concealment, false);
        assert_eq!(inspected, None, "{concealment:?}");
        assert!(
            matches!(order, UnitOrder::Move { .. }),
            "{concealment:?}: the click must pass through to the ground, not target: {order:?}"
        );
    }
}

#[test]
fn a_detected_enemy_is_selected_and_targeted_by_click_under_fog() {
    for concealment in [Concealment::Burrowed, Concealment::Cloaked] {
        let (inspected, order, enemy) = click_a_concealed_enemy(concealment, true);
        assert_eq!(inspected, Some(enemy), "{concealment:?}");
        assert_eq!(
            order,
            UnitOrder::AttackTarget {
                target: enemy,
                origin: AttackOrigin::Explicit,
            },
            "{concealment:?}"
        );
    }
}

#[test]
fn selecting_one_unit_leaves_every_other_material_unchanged() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    harness.select(army[0]);
    for other in &army[1..] {
        assert!(!harness.draws_selected(*other));
    }
}

#[test]
fn a_dead_unit_leaves_the_selection_and_its_control_group() {
    let mut harness = Harness::battle();
    let [unit, survivor, ..] = harness.local_army()[..] else {
        panic!("the scenario gives the player an army");
    };
    harness.select(unit);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        let position = harness.unit_on_screen(survivor);
        harness.click(MouseButton::Left, position);
    });
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    assert_eq!(harness.selection().group(0).len(), 2);

    harness
        .world_mut()
        .entities
        .get_mut(&unit)
        .expect("unit")
        .hp = SimScalar::ZERO;
    harness.resume();
    harness.step(4);

    assert_eq!(harness.selection().ids(), [survivor]);
    assert_eq!(harness.selection().group(0), [survivor]);
}

#[test]
fn a_battle_reset_clears_selection_and_control_groups() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });

    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_reset_requested = true;
    harness.step(3);

    assert_eq!(harness.selection().ids().len(), 0);
    assert_eq!(harness.selection().group(0).len(), 0);
    assert!(
        !harness.draws_selected(unit),
        "IDs restart with the session"
    );
}

#[test]
fn the_selection_survives_a_visit_to_another_tab() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);

    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .current_tab = LabTab::VisualLab;
    harness.step(3);
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .current_tab = LabTab::LiveBattle;
    harness.step(3);

    assert!(
        harness.draws_selected(unit),
        "respawned bubbles must draw it"
    );
}

#[test]
fn a_swarm_click_touches_no_shared_material_and_selects_nothing() {
    let mut harness = Harness::boot(ClientMode::SwarmStressTest);
    harness.step(3);
    let world = harness.app.world_mut();
    let (center, material) = world
        .query_filtered::<(&GlobalTransform, &MeshMaterial3d<BubbleDomeMaterial>), With<SwarmBubble>>()
        .iter(world)
        .next()
        .map(|(transform, material)| (transform.translation(), material.0.clone()))
        .expect("swarm bubble");
    let position = harness.screen_position(center);

    harness.click(MouseButton::Left, position);
    harness.step(2);

    let uniform = harness
        .app
        .world()
        .resource::<Assets<BubbleDomeMaterial>>()
        .get(&material)
        .expect("shared material")
        .uniform;
    assert_eq!(uniform.selected, 0, "all bubbles sharing it would light up");
    assert_eq!(uniform.feature_flags & FLAG_SELECTED, 0);
    let selection = harness.app.world().resource::<SelectionState>();
    assert_eq!(selection.selected_entity, None);
}

#[test]
fn a_hidden_lab_actor_is_clicked_through() {
    let mut harness = Harness::boot(ClientMode::VisualLab);
    harness.step(6);
    let mut actor_at = |index: usize| {
        let world = harness.app.world_mut();
        let center = world
            .query::<(&GlobalTransform, &client::HeroLineupIndex)>()
            .iter(world)
            .find(|(_, hero)| hero.0 == index)
            .map(|(transform, _)| transform.translation())
            .expect("lineup actor");
        harness.screen_position(center)
    };
    let second = actor_at(1);
    let third = actor_at(2);

    harness.click(MouseButton::Left, second);
    harness.step(2);
    let hero = |harness: &Harness| {
        harness
            .app
            .world()
            .resource::<SelectionState>()
            .selected_hero_index
    };
    assert_eq!(hero(&harness), Some(1), "a visible actor is picked");

    // The bouncing showcase hides the whole lineup.
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .smog_bouncing_active = true;
    harness.step(3);
    harness.click(MouseButton::Left, third);
    harness.step(2);

    assert_ne!(hero(&harness), Some(2), "a hidden actor must not be picked");
}

// --- 5.2 Right-click orders ------------------------------------------------------------------

#[test]
fn right_click_on_terrain_moves_the_unit_there_and_marks_the_spot() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let destination = harness.open_ground(harness.simulated_position(unit), 4.0);
    let position = harness.ground_on_screen(destination);
    let start_distance = harness.simulated_position(unit).distance(destination);

    harness.click(MouseButton::Right, position);

    let (kind, marker) = harness.marker().expect("the order must show a marker");
    assert_eq!(kind, OrderMarkerKind::Move);
    assert!(
        Vec2::new(marker.x, marker.z).distance(destination) < 0.5,
        "marker at {marker} must sit on the destination {destination}"
    );
    assert_eq!(harness.status(), "1 order queued");

    harness.resume();
    harness.step(120);
    let session = harness.app.world().resource::<BattleSession>();
    assert!(session.outcome_count > 0, "the simulation received it");
    let end_distance = harness.simulated_position(unit).distance(destination);
    assert!(
        end_distance < 1.0 && end_distance < start_distance,
        "the unit must arrive: {start_distance} -> {end_distance}"
    );
}

/// Plan `2026-12-03-harvest-yields-to-queued-orders` P-15 (D-7): two right presses at different
/// ground points within one rendered frame issue two orders, each at its own point. With Shift
/// held they are queued in press order; without it the second replaces the first, as two
/// presses in separate frames would.
#[test]
fn two_right_presses_in_one_frame_issue_two_orders() {
    for shift in [true, false] {
        let mut harness = Harness::battle();
        let unit = harness.local_army()[0];
        harness.select(unit);
        let origin = harness.simulated_position(unit);
        let points = [
            harness.open_ground(origin, 6.0),
            harness.open_ground(origin, 10.0),
        ];
        assert!(points[0].distance(points[1]) > 1.0, "two distinct points");
        let pixels = points.map(|point| harness.ground_on_screen(point));
        if shift {
            harness.with_key_held(KeyCode::ShiftLeft, |harness| {
                harness.right_clicks_in_one_frame(&pixels);
            });
        } else {
            harness.right_clicks_in_one_frame(&pixels);
        }
        assert_eq!(
            harness.pending_orders(),
            2,
            "shift {shift}: one order per press"
        );

        harness.resume();
        harness.step(1);
        let targets: Vec<Vec2> = harness.world().entities[&unit]
            .order_queue
            .iter()
            .filter_map(|order| match order {
                UnitOrder::Move { target } => Some(Vec2::from_array(target.to_f32_array())),
                _ => None,
            })
            .collect();
        let expected: &[Vec2] = if shift { &points } else { &points[1..] };
        assert_eq!(targets.len(), expected.len(), "shift {shift}: {targets:?}");
        for (target, point) in targets.iter().zip(expected) {
            assert!(
                target.distance(*point) < 0.5,
                "shift {shift}: {target} must sit on {point}"
            );
        }
    }
}

/// At four pictures a second a gesture and the move after it share frames. Every gesture acts
/// where its buttons went down and up, wherever the cursor stands at the end of the frame, and
/// a gesture that began over the inspector leaves the world alone.
#[test]
fn a_gesture_acts_where_the_buttons_changed_however_slow_the_picture_is() {
    use PointerInput::{Down, RightDown, RightUp, To, Up};
    let mut harness = Harness::battle();
    let army = harness.local_army();
    let unit = army[0];
    let at = harness.unit_on_screen(unit);
    let origin = harness.simulated_position(unit);
    let goal = harness.open_ground(origin, 6.0);
    let there = harness.ground_on_screen(goal);
    let corner = harness.near(unit, Vec2::new(-6.0, -6.0));
    let away = harness.ground_on_screen(corner);
    let panel = OVER_THE_PANEL;
    let (low, high) = (at - Vec2::splat(14.0), at + Vec2::splat(14.0));

    let mut wrong = Vec::new();
    // Each left gesture selects the unit; its cursor ends over empty ground or the inspector.
    let selecting: [(&str, &[&[PointerInput]]); 9] = [
        ("click, one frame", &[&[To(at), Down, Up, To(away)]]),
        ("click, two frames", &[&[To(at), Down], &[Up, To(away)]]),
        (
            "click, moving on in the frame of the press",
            &[&[To(at), Down, To(at + Vec2::X)], &[Up, To(away)]],
        ),
        (
            "click, gone over the panel",
            &[&[To(at), Down, Up, To(panel)]],
        ),
        (
            "box, one frame",
            &[&[To(low), Down, To(high), Up, To(away)]],
        ),
        (
            "box, two frames",
            &[&[To(low), Down, To(at)], &[To(high), Up, To(away)]],
        ),
        (
            "box, begun as the cursor moves",
            &[&[To(low), Down, To(high)], &[Up, To(away)]],
        ),
        (
            "box, gone over the panel",
            &[&[To(low), Down, To(high), Up, To(panel)]],
        ),
        (
            "two clicks, one frame",
            &[&[To(away), Down, Up, To(at), Down, Up, To(away)]],
        ),
    ];
    for (name, frames) in selecting {
        harness.click(MouseButton::Left, away);
        assert!(harness.selection().ids().is_empty(), "{name}: cleared");
        harness.play_slowly(250, frames);
        let selected = harness.selection().ids();
        // A box may take a neighbour too; a click takes the unit alone.
        if !selected.contains(&unit) || (name.contains("click") && selected.len() != 1) {
            wrong.push(name);
        }
    }
    // A press on the inspector is not the world's, though the cursor ends over empty ground.
    let refused: [(&str, &[&[PointerInput]]); 2] = [
        (
            "panel click, one frame",
            &[&[To(panel), Down, Up, To(away)]],
        ),
        (
            "panel click, two frames",
            &[&[To(panel), Down, To(away)], &[Up]],
        ),
    ];
    for (name, frames) in refused {
        harness.select(unit);
        harness.play_slowly(250, frames);
        if harness.selection().ids() != [unit] {
            wrong.push(name);
        }
    }
    // Each right press orders the selected unit to the ground it was made at.
    let ordering: [(&str, usize, &[&[PointerInput]]); 6] = [
        (
            "order, one frame",
            1,
            &[&[To(there), RightDown, RightUp, To(away)]],
        ),
        (
            "order, two frames",
            1,
            &[&[To(there), RightDown], &[RightUp, To(away)]],
        ),
        (
            "order, gone over the panel",
            1,
            &[&[To(there), RightDown, RightUp, To(panel)]],
        ),
        (
            "right press on the panel",
            0,
            &[&[To(panel), RightDown, RightUp, To(away)]],
        ),
        (
            "select and order, one frame",
            1,
            &[&[To(at), Down, Up, To(there), RightDown, RightUp, To(away)]],
        ),
        (
            "order and deselect, one frame",
            1,
            &[&[To(there), RightDown, RightUp, To(away), Down, Up]],
        ),
    ];
    for (name, orders, frames) in ordering {
        if name.starts_with("select") {
            harness.click(MouseButton::Left, away);
        } else {
            harness.select(unit);
        }
        let before = harness.pending_orders();
        harness.play_slowly(250, frames);
        let given = pending_commands(&harness).split_off(before);
        let aimed = given.iter().all(|command| match command.order {
            UnitOrder::Move { target } => {
                Vec2::from_array(target.to_f32_array()).distance(goal) < 0.5
            }
            _ => false,
        });
        if given.len() != orders || !aimed {
            wrong.push(name);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

/// Each frame begins with `first` selected and in group 1, and `second` in group 2. It ends
/// with as many units selected, with `second` or not, and one order to the unit named.
type InputCase<'a> = (&'a str, &'a [PointerInput], usize, bool, Option<EntityId>);

/// At four pictures a second a click means what the modifiers held at that moment make of it, and a
/// control group's key and a click act in the order the player made them.
#[test]
fn modifiers_and_group_keys_act_in_order_with_the_clicks_of_a_slow_frame() {
    use PointerInput::{Down, KeyDown, KeyUp, RightDown, RightUp, Tap, To, Up};
    let mut harness = Harness::battle();
    let army = harness.local_army();
    let (first, second) = (army[0], army[1]);
    let (at, other) = (
        harness.unit_on_screen(first),
        harness.unit_on_screen(second),
    );
    let corner = harness.near(first, Vec2::new(-6.0, -6.0));
    let empty = harness.ground_on_screen(corner);
    let (shift, control) = (KeyCode::ShiftLeft, KeyCode::ControlLeft);
    let (one, two) = (KeyCode::Digit1, KeyCode::Digit2);
    let same_type = {
        let world = harness.world();
        let kind = world.entities[&first].unit_type_id;
        let same = |id: &&EntityId| world.entities[*id].unit_type_id == kind;
        army.iter().filter(same).count()
    };
    assert!(same_type > 1, "Ctrl takes more than the clicked unit");

    harness.select(second);
    harness.with_key_held(control, |harness| harness.tap_key(two));

    let cases: [InputCase<'_>; 11] = [
        (
            "Shift around a click",
            &[To(other), KeyDown(shift), Down, Up, KeyUp(shift)],
            2,
            true,
            None,
        ),
        (
            "Shift tapped before a click",
            &[To(other), Tap(shift), Down, Up],
            1,
            true,
            None,
        ),
        (
            "Shift pressed after a click",
            &[To(other), Down, Up, KeyDown(shift)],
            1,
            true,
            None,
        ),
        (
            "Ctrl around a click",
            &[To(at), KeyDown(control), Down, Up, KeyUp(control)],
            same_type,
            true,
            None,
        ),
        (
            "Ctrl pressed after a click",
            &[To(at), Down, Up, KeyDown(control)],
            1,
            false,
            None,
        ),
        (
            "group key, order",
            &[To(empty), Down, Up, Tap(one), RightDown, RightUp],
            1,
            false,
            Some(first),
        ),
        (
            "order, other group's key",
            &[To(empty), RightDown, RightUp, Tap(two)],
            1,
            true,
            Some(first),
        ),
        (
            "other group's key, order",
            &[To(empty), Tap(two), RightDown, RightUp],
            1,
            true,
            Some(second),
        ),
        (
            "group key, click away",
            &[To(empty), Tap(one), Down, Up],
            0,
            false,
            None,
        ),
        (
            "click away, group key",
            &[To(empty), Down, Up, Tap(one)],
            1,
            false,
            None,
        ),
        (
            "group key, Shift around a click",
            &[
                To(empty),
                Down,
                Up,
                Tap(one),
                To(other),
                KeyDown(shift),
                Down,
                Up,
                KeyUp(shift),
            ],
            2,
            true,
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, frame, selected, with_second, ordered) in cases {
        harness.step(8);
        harness.select(first);
        harness.with_key_held(control, |harness| harness.tap_key(one));
        let before = harness.pending_orders();
        harness.play_slowly(250, &[frame]);
        let given = pending_commands(&harness).split_off(before);
        let units: Vec<EntityId> = given
            .into_iter()
            .flat_map(|command| command.entities)
            .collect();
        let ids = harness.selection().ids().to_vec();
        if ids.len() != selected
            || ids.contains(&second) != with_second
            || units != Vec::from_iter(ordered)
        {
            wrong.push(format!("{name}: {ids:?} selected, {units:?} ordered"));
        }
        harness.send_key(shift, ButtonState::Released);
        harness.send_key(control, ButtonState::Released);
    }

    // An assignment takes what was clicked before it, not after.
    harness.select(first);
    let two_groups = [
        To(other),
        KeyDown(control),
        Tap(one),
        KeyUp(control),
        Down,
        Up,
        KeyDown(control),
        Tap(two),
        KeyUp(control),
    ];
    harness.play_slowly(250, &[&two_groups]);
    let groups = [0, 1].map(|group| harness.selection().group(group).to_vec());
    if groups != [vec![first], vec![second]] {
        wrong.push(format!("groups around a click: {groups:?}"));
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// The wheel and the middle button act on the world when they were used over it, wherever the
/// cursor stands at the end of the frame.
#[test]
fn the_wheel_and_a_middle_drag_belong_to_what_lay_under_them() {
    use PointerInput::{MiddleDown, MiddleUp, To, Wheel};
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let at = harness.unit_on_screen(unit);
    let there = at + Vec2::new(60.0, 20.0);
    let panel = OVER_THE_PANEL;
    let camera = |harness: &mut Harness| {
        let world = harness.app.world_mut();
        let camera = world.query::<&RtsCamera>().single(world);
        (camera.target, camera.distance)
    };
    let cases: [(&str, &[&[PointerInput]], bool, bool); 6] = [
        (
            "wheel, gone over the panel",
            &[&[To(at), Wheel(1.0), To(panel)]],
            false,
            true,
        ),
        (
            "wheel on the panel",
            &[&[To(panel), Wheel(1.0), To(at)]],
            false,
            false,
        ),
        (
            "drag, one frame",
            &[&[To(at), MiddleDown, To(there), MiddleUp]],
            true,
            false,
        ),
        (
            "drag, gone over the panel",
            &[&[To(at), MiddleDown, To(there), MiddleUp, To(panel)]],
            true,
            false,
        ),
        (
            "drag begun on the panel, one frame",
            &[&[To(panel), MiddleDown, To(at), To(there), MiddleUp]],
            false,
            false,
        ),
        (
            "drag begun on the panel, two frames",
            &[&[To(panel), MiddleDown, To(at)], &[To(there), MiddleUp]],
            false,
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, frames, moves, zooms) in cases {
        harness.play_slowly(250, &[&[To(at)]]);
        let before = camera(&mut harness);
        harness.play_slowly(250, frames);
        let after = camera(&mut harness);
        let moved = after.0.distance(before.0) > 0.1;
        let zoomed = (after.1 - before.1).abs() > 0.1;
        if (moved, zoomed) != (moves, zooms) {
            wrong.push(format!("{name}: moved {moved}, zoomed {zoomed}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn the_order_marker_hides_itself() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let position = harness.ground_on_screen(harness.near(unit, Vec2::new(4.0, 2.0)));
    harness.click(MouseButton::Right, position);
    assert!(harness.marker().is_some());

    harness.step(20);

    assert_eq!(harness.marker(), None);
}

#[test]
fn right_click_on_an_enemy_orders_the_attack_and_it_lands() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let enemy = harness.enemy_units()[0];
    let beside = harness.near(unit, Vec2::new(0.0, 3.0));
    harness
        .world_mut()
        .entities
        .get_mut(&enemy)
        .expect("enemy")
        .position = sim_position(beside);
    harness.resume();
    harness.step(2);
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_paused = true;
    harness.step(2);
    let vitals = |harness: &Harness| {
        let target = &harness.world().entities[&enemy];
        target.hp + target.shields
    };
    let before = vitals(&harness);

    harness.select(unit);
    let target = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Right, target);

    let (kind, _) = harness.marker().expect("the order must show a marker");
    assert_eq!(kind, OrderMarkerKind::Attack);
    harness.resume();
    harness.step(1);
    let orders = &harness.world().entities[&unit].order_queue;
    assert!(
        orders.iter().any(
            |order| matches!(order, UnitOrder::AttackTarget { target, .. } if *target == enemy)
        ),
        "the simulation must hold the attack order: {orders:?}"
    );
    harness.step(60);
    let damaged = harness
        .world()
        .entities
        .get(&enemy)
        .is_none_or(|target| target.hp + target.shields < before);
    assert!(damaged, "the target must take damage");
}

/// Plan `2026-12-01-rallies-and-smart-command` P-2 (B-222): an armed unit and an unarmed one
/// right-click an enemy. The armed one attacks it and the unarmed one follows it, in the same
/// tick (5.0.14 resolves the smart command per unit; the unarmed unit's `move` takes it as a
/// follow, S2). Before, the unarmed one was given nothing. The follower's front order is the
/// follow on the next tick.
#[test]
fn an_unarmed_member_right_clicking_an_enemy_follows_it_while_the_armed_attack() {
    let mut harness = Harness::battle();
    let armed = harness.local_army()[0];
    let enemy = harness.enemy_units()[0];
    let assets = battle_harness::assets();
    let unarmed_type = harness
        .world()
        .catalog
        .archetypes()
        .find(|archetype| {
            !archetype.is_immobile_by_default()
                && !client::battle_pipeline::commands::is_armed(archetype)
                && battle_harness::presentable(&assets, &archetype.slug)
        })
        .map(|archetype| archetype.unit_type_id)
        .expect("the catalog ships a presentable unarmed unit");
    let beside = harness.near(armed, Vec2::new(1.5, 0.0));
    let unarmed = harness
        .world_mut()
        .spawn_unit(unarmed_type, LOCAL_PLAYER, sim_position(beside))
        .expect("open ground beside the army");
    let ahead = harness.near(armed, Vec2::new(0.0, 4.0));
    harness
        .world_mut()
        .entities
        .get_mut(&enemy)
        .expect("enemy")
        .position = sim_position(ahead);
    harness.resume();
    harness.step(2);
    harness.pause();
    harness.select(armed);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        let position = harness.unit_on_screen(unarmed);
        harness.click(MouseButton::Left, position);
    });
    let mut expected = vec![armed, unarmed];
    expected.sort();
    assert_eq!(harness.selection().ids(), expected);

    let target = harness.unit_on_screen(enemy);
    harness.click(MouseButton::Right, target);

    let follow = UnitOrder::Follow {
        target: enemy,
        kind: sim_types::FollowKind::Move,
    };
    let captured: Vec<_> = harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| (command.order.clone(), command.entities.clone()))
        .collect();
    assert_eq!(
        captured,
        [
            (UnitOrder::attack(enemy), vec![armed]),
            (follow.clone(), vec![unarmed]),
        ],
        "status: {}",
        harness.status()
    );
    let (kind, _) = harness.marker().expect("the order must show a marker");
    assert_eq!(kind, OrderMarkerKind::Attack);
    harness.resume();
    harness.step(1);
    let world = harness.world();
    assert_eq!(world.entities[&unarmed].order_queue.front(), Some(&follow));
    assert!(
        matches!(
            world.entities[&armed].order_queue.front(),
            Some(UnitOrder::AttackTarget { target, .. }) if *target == enemy
        ),
        "{:?}",
        world.entities[&armed].order_queue
    );
}

#[test]
fn right_click_with_a_foreign_unit_selected_issues_nothing() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let enemy = harness.enemy_units()[0];
    let beside = harness.near(unit, Vec2::new(0.0, 3.0));
    harness
        .world_mut()
        .entities
        .get_mut(&enemy)
        .expect("enemy")
        .position = sim_position(beside);
    harness.resume();
    harness.step(2);
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_paused = true;
    harness.step(2);

    harness.select(enemy);
    assert_eq!(harness.selection().inspected(), Some(enemy));
    assert!(harness.draws_selected(enemy), "an enemy can be looked at");

    let ground = harness.ground_on_screen(harness.near(unit, Vec2::new(4.0, 2.0)));
    harness.click(MouseButton::Right, ground);

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(harness.marker(), None);
}

#[test]
fn a_shift_click_cannot_add_a_foreign_unit_to_an_army() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let enemy = harness.enemy_units()[0];
    let beside = harness.near(unit, Vec2::new(0.0, 3.0));
    harness
        .world_mut()
        .entities
        .get_mut(&enemy)
        .expect("enemy")
        .position = sim_position(beside);
    harness.resume();
    harness.step(2);
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_paused = true;
    harness.step(2);

    harness.select(unit);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        let position = harness.unit_on_screen(enemy);
        harness.click(MouseButton::Left, position);
    });

    assert_eq!(harness.selection().ids(), [unit]);
    assert_eq!(harness.selection().inspected(), None);
}

#[test]
fn only_capable_units_of_a_mixed_selection_receive_an_order() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    let base = harness.local_structure();
    harness.select(unit);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        let position = harness.unit_on_screen(base);
        harness.click(MouseButton::Left, position);
    });
    let mut expected = vec![unit, base];
    expected.sort();
    assert_eq!(harness.selection().ids(), expected);

    let ground = harness.ground_on_screen(harness.near(unit, Vec2::new(-4.0, 2.0)));
    harness.click(MouseButton::Right, ground);

    let session = harness.app.world().resource::<BattleSession>();
    let (_, command) = session
        .commands
        .pending_commands()
        .next()
        .expect("an order");
    assert_eq!(command.entities, [unit], "a structure cannot move");
}

/// A completed local structure whose archetype trains units.
fn local_producer(harness: &Harness) -> EntityId {
    let world = harness.world();
    world
        .entities
        .values()
        .find(|entity| {
            entity.owner == LOCAL_PLAYER
                && entity.is_immobile
                && world
                    .catalog
                    .get(entity.unit_type_id)
                    .is_ok_and(|arch| !arch.trains_units.is_empty())
        })
        .expect("the battle gives the player a producer")
        .id
}

/// Places a completed local structure that trains nothing, the smallest of the base's
/// faction, on open ground near the base, and shows its bubble.
fn place_structure_that_trains_nothing(harness: &mut Harness) -> EntityId {
    place_structure(harness, |arch| {
        arch.trains_units.is_empty() && !arch.capabilities.is_gas_extractor
    })
}

/// Places the smallest completed local structure of the base's faction that `wanted` accepts, on
/// open ground near the base, and shows its bubble.
fn place_structure(harness: &mut Harness, wanted: fn(&UnitArchetype) -> bool) -> EntityId {
    let base = harness.local_structure();
    let ground = harness.open_ground(harness.simulated_position(base), 8.0);
    let world = harness.world_mut();
    let faction = world
        .catalog
        .get(world.entities[&base].unit_type_id)
        .expect("the base's archetype")
        .faction;
    let structure_type = world
        .catalog
        .archetypes()
        .filter(|arch| arch.faction == faction && wanted(arch))
        .filter_map(|arch| {
            arch.shape
                .footprint()
                .map(|(w, h)| (u32::from(w) * u32::from(h), arch.unit_type_id))
        })
        .min()
        .expect("the faction has such a structure")
        .1;
    let (cell_x, cell_y) = world
        .map
        .world_to_cell(sim_position(ground))
        .expect("open ground lies on the map");
    let structure = world
        .spawn_structure(structure_type, LOCAL_PLAYER, cell_x, cell_y)
        .expect("open ground near the base");
    harness.resume();
    harness.step(3);
    harness.pause();
    structure
}

/// Plan `2026-11-23-production-queue` D-10 (Amendment 1): a right click with only a structure
/// that trains units selected sets its rally at the ground clicked, the one order it takes, and
/// marks it as a rally.
#[test]
fn a_producer_alone_takes_a_right_click_as_its_rally() {
    let mut harness = Harness::battle();
    let base = local_producer(&harness);
    harness.select(base);
    assert_eq!(harness.selection().ids(), [base]);
    let position = harness.simulated_position(base);
    let ground = harness.ground_on_screen(position + Vec2::new(-5.0, 0.0));

    harness.click(MouseButton::Right, ground);

    assert_eq!(harness.pending_orders(), 1, "status: {}", harness.status());
    let command = harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| command.clone())
        .next()
        .expect("an order");
    assert_eq!(command.entities, [base]);
    assert!(
        matches!(
            command.order,
            UnitOrder::SetRally {
                target: sim_types::RallyTarget::Point(_),
                slot: None,
            }
        ),
        "{:?}",
        command.order
    );
    assert!(matches!(
        harness.marker(),
        Some((OrderMarkerKind::Rally, _))
    ));
}

/// A structure that trains nothing has no rally and cannot move, so a right click with it alone
/// selected is refused and says why (unchanged by plan `2026-11-23-production-queue`, whose D-3
/// gives a rally only to structures that train units; Amendment 1).
#[test]
fn a_structure_alone_reports_why_it_cannot_move() {
    let mut harness = Harness::battle();
    let structure = place_structure_that_trains_nothing(&mut harness);
    harness.select(structure);
    assert_eq!(harness.selection().ids(), [structure]);
    let position = harness.simulated_position(structure);
    let ground = harness.ground_on_screen(position + Vec2::new(-5.0, 0.0));

    harness.click(MouseButton::Right, ground);

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(harness.marker(), None);
    assert!(
        harness.status().starts_with("Order rejected"),
        "the player must see why: {:?}",
        harness.status()
    );
}

#[test]
fn right_click_over_the_abyss_reports_no_destination() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let world = harness.app.world_mut();
    let mut cameras = world.query::<&mut RtsCamera>();
    cameras.single_mut(world).target = Vec2::new(-30.0, -30.0);
    // Live clamping keeps the focus on the map, so aim off its edge from a corner instead.
    harness.step(40);

    harness.click(MouseButton::Right, Vec2::new(420.0, 20.0));

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(
        harness.status(),
        "Order rejected: there is no walkable ground there"
    );
}

#[test]
fn orders_issued_while_paused_wait_for_the_battle_to_resume() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let start = harness.simulated_position(unit);
    let ground = harness.ground_on_screen(harness.near(unit, Vec2::new(4.0, 2.0)));

    harness.click(MouseButton::Right, ground);
    harness.step(10);

    assert_eq!(harness.pending_orders(), 1);
    assert_eq!(harness.simulated_position(unit), start);
    harness.resume();
    harness.step(30);
    assert_eq!(harness.pending_orders(), 0);
    assert_ne!(harness.simulated_position(unit), start);
}

// --- 5.3 Box selection, control groups, Hold, Stop, queued orders ----------------------------

#[test]
fn a_box_drag_selects_the_players_units_inside_it() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    let positions: Vec<Vec2> = army.iter().map(|id| harness.unit_on_screen(*id)).collect();
    let from = positions.iter().fold(Vec2::MAX, |low, p| low.min(*p)) - Vec2::splat(12.0);
    let to = positions.iter().fold(Vec2::MIN, |high, p| high.max(*p)) + Vec2::splat(12.0);

    harness.drag(from, to);

    let selected = harness.selection().ids();
    assert!(
        army.iter().all(|id| selected.contains(id)),
        "{selected:?} must contain the whole army {army:?}"
    );
    let base = harness.local_structure();
    assert!(
        !selected.contains(&base),
        "mobile units win over structures"
    );
    for id in selected {
        assert_eq!(harness.world().entities[id].owner, LOCAL_PLAYER);
    }
}

#[test]
fn a_box_with_only_a_structure_selects_the_structure() {
    let mut harness = Harness::battle();
    let base = harness.local_structure();
    let center = harness.unit_on_screen(base);
    harness.drag(center - Vec2::splat(10.0), center + Vec2::splat(10.0));

    assert_eq!(harness.selection().ids(), [base]);
}

#[test]
fn a_box_over_nothing_clears_the_selection_and_shift_keeps_it() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let corner = harness.ground_on_screen(harness.near(unit, Vec2::new(-6.0, -6.0)));

    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.drag(corner, corner + Vec2::splat(20.0));
    });
    assert_eq!(harness.selection().ids(), [unit]);

    harness.drag(corner, corner + Vec2::splat(20.0));
    assert_eq!(harness.selection().ids().len(), 0);
}

#[test]
fn a_box_finishes_on_release_over_the_inspector() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    let unit = army[0];
    let position = harness.unit_on_screen(unit);
    let start = position + Vec2::new(20.0, 20.0);
    harness.move_cursor(start);
    harness.send_mouse(MouseButton::Left, ButtonState::Pressed);
    harness.move_cursor(position);
    let drawing = harness
        .app
        .world()
        .resource::<SelectionGesture>()
        .drag_rect();
    assert!(drawing.is_some(), "the box shows while dragging");

    // Crossing the panel clamps the box to the viewport edge instead of dropping it.
    harness.move_cursor(Vec2::new(OVER_THE_PANEL.x, position.y));
    harness.send_mouse(MouseButton::Left, ButtonState::Released);

    assert!(harness.selection().ids().contains(&unit));
    let gesture = harness.app.world().resource::<SelectionGesture>();
    assert_eq!(gesture.drag_rect(), None);
}

#[test]
fn losing_focus_abandons_a_box_drag() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let start = harness.ground_on_screen(harness.near(unit, Vec2::new(-6.0, -6.0)));
    harness.move_cursor(start);
    harness.send_mouse(MouseButton::Left, ButtonState::Pressed);
    harness.move_cursor(start + Vec2::splat(30.0));

    harness
        .app
        .world_mut()
        .query::<&mut Window>()
        .single_mut(harness.app.world_mut())
        .focused = false;
    harness.step(1);
    harness.send_mouse(MouseButton::Left, ButtonState::Released);

    assert_eq!(harness.selection().ids(), [unit], "nothing was committed");
}

// --- 5.4 Selecting many units at once --------------------------------------------------------

fn is_mobile(arch: &UnitArchetype) -> bool {
    !arch.is_immobile_by_default() && arch.selectable
}

fn is_fighter(arch: &UnitArchetype) -> bool {
    is_mobile(arch)
        && arch.capabilities.harvester.is_none()
        && client::battle_pipeline::commands::is_armed(arch)
}

fn is_worker(arch: &UnitArchetype) -> bool {
    is_mobile(arch) && arch.capabilities.harvester.is_some()
}

fn is_larva(arch: &UnitArchetype) -> bool {
    arch.capabilities.larva_body.is_some()
}

fn is_unarmed_supply(arch: &UnitArchetype) -> bool {
    is_mobile(arch)
        && arch.supply_provided > sim_types::Supply::ZERO
        && !client::battle_pipeline::commands::is_armed(arch)
}

/// Spawns a local unit of the first type `wanted` accepts at `place`; [`present`] shows it.
fn spawn_local(harness: &mut Harness, wanted: fn(&UnitArchetype) -> bool, place: Vec2) -> EntityId {
    let world = harness.world_mut();
    let unit_type = world
        .catalog
        .archetypes()
        .filter(|arch| wanted(arch))
        .map(|arch| arch.unit_type_id)
        .min()
        .expect("the shipped catalog has such a unit");
    world
        .spawn_unit(unit_type, LOCAL_PLAYER, sim_position(place))
        .expect("open ground")
}

/// Runs the battle long enough for spawned units to have bubbles.
fn present(harness: &mut Harness) {
    harness.resume();
    harness.step(3);
    harness.pause();
}

/// Open ground near the local base.
fn muster(harness: &Harness) -> Vec2 {
    let base = harness.simulated_position(harness.local_structure());
    harness.open_ground(base, 8.0)
}

/// Every local unit of the type of `unit`.
fn local_of_type(harness: &Harness, unit: EntityId) -> Vec<EntityId> {
    let world = harness.world();
    let unit_type = world.entities[&unit].unit_type_id;
    world
        .entities
        .values()
        .filter(|other| other.owner == LOCAL_PLAYER && other.unit_type_id == unit_type)
        .map(|other| other.id)
        .collect()
}

/// A box round every one of `units` on screen.
fn drag_round(harness: &mut Harness, units: &[EntityId]) {
    let positions: Vec<Vec2> = units.iter().map(|id| harness.unit_on_screen(*id)).collect();
    let low = positions.iter().fold(Vec2::MAX, |low, p| low.min(*p)) - Vec2::splat(12.0);
    let high = positions.iter().fold(Vec2::MIN, |high, p| high.max(*p)) + Vec2::splat(12.0);
    harness.drag(low, high);
}

#[test]
fn a_double_or_ctrl_click_selects_the_units_of_one_type_in_view() {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let first = spawn_local(&mut harness, is_fighter, place);
    let second = spawn_local(&mut harness, is_fighter, place + Vec2::new(1.0, 0.0));
    let other = spawn_local(&mut harness, is_worker, place + Vec2::new(0.0, 1.0));
    let base = harness.simulated_position(harness.local_structure());
    let far_place = harness.open_ground(base, 45.0);
    let far = spawn_local(&mut harness, is_fighter, far_place);
    present(&mut harness);
    harness.look_at(place);
    let off_screen = harness.unit_on_screen(far);
    assert!(
        !Rect::new(0.0, 0.0, 1280.0, 720.0).contains(off_screen),
        "the far unit must be out of view: {off_screen}"
    );
    let mut in_view = local_of_type(&harness, first);
    in_view.retain(|id| *id != far);
    assert!(in_view.contains(&second));

    let position = harness.unit_on_screen(first);
    harness.click(MouseButton::Left, position);
    assert_eq!(harness.selection().ids(), [first], "one click, one unit");
    harness.click(MouseButton::Left, position);
    assert_eq!(harness.selection().ids(), in_view, "double click");

    harness.step(20);
    harness.select(other);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.click(MouseButton::Left, position);
    });
    assert_eq!(harness.selection().ids(), in_view, "Ctrl+click replaces");

    harness.step(20);
    harness.select(other);
    harness.step(20);
    let mut added = in_view.clone();
    added.push(other);
    added.sort_unstable();
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Left, position);
        harness.click(MouseButton::Left, position);
    });
    assert_eq!(harness.selection().ids(), added, "Shift+double click adds");
}

#[test]
fn a_double_click_on_a_structure_selects_the_structures_of_its_type() {
    let mut harness = Harness::battle();
    let first = place_structure_that_trains_nothing(&mut harness);
    let second = place_structure_that_trains_nothing(&mut harness);
    harness.look_at_unit(first);
    let position = harness.unit_on_screen(first);

    harness.click(MouseButton::Left, position);
    harness.click(MouseButton::Left, position);

    let selected = harness.selection().ids();
    assert!(
        selected.contains(&first) && selected.contains(&second),
        "{selected:?}"
    );
    assert_eq!(selected, local_of_type(&harness, first));
}

#[test]
fn two_slow_clicks_select_one_unit() {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let first = spawn_local(&mut harness, is_fighter, place);
    spawn_local(&mut harness, is_fighter, place + Vec2::new(1.0, 0.0));
    present(&mut harness);
    harness.look_at(place);
    let position = harness.unit_on_screen(first);

    harness.click(MouseButton::Left, position);
    // 40 ms a frame: well over the double-click time.
    harness.step(20);
    harness.click(MouseButton::Left, position);

    assert_eq!(harness.selection().ids(), [first]);
}

#[test]
fn the_army_key_selects_the_whole_army_and_nothing_else() {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let worker = spawn_local(&mut harness, is_worker, place);
    let larva = spawn_local(&mut harness, is_larva, place + Vec2::new(1.0, 0.0));
    let supply = spawn_local(&mut harness, is_unarmed_supply, place + Vec2::new(0.0, 1.0));
    let base = harness.simulated_position(harness.local_structure());
    let far_place = harness.open_ground(base, 45.0);
    let far = spawn_local(&mut harness, is_fighter, far_place);
    present(&mut harness);
    harness.select(worker);

    harness.tap_key(ARMY_KEY);

    let mut army = harness.local_army();
    army.retain(|id| {
        let world = harness.world();
        let arch = world.catalog.get(world.entities[id].unit_type_id).unwrap();
        is_fighter(arch)
    });
    let selected = harness.selection().ids();
    assert!(army.contains(&far));
    assert!(
        army.iter().all(|id| selected.contains(id)),
        "{army:?} in {selected:?}"
    );
    for id in [worker, larva, supply, harness.local_structure()] {
        assert!(!selected.contains(&id), "{id:?} is not army");
    }
}

/// Where the camera looks, on the ground.
fn camera_target(harness: &mut Harness) -> Vec2 {
    let world = harness.app.world_mut();
    let mut cameras = world.query::<&RtsCamera>();
    cameras.single(world).target
}

/// A battle with a fighter in control group 1, the camera far from the whole army.
fn away_from_the_army() -> Harness {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let fighter = spawn_local(&mut harness, is_fighter, place);
    present(&mut harness);
    harness.select(fighter);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    let base = harness.simulated_position(harness.local_structure());
    let far = harness.open_ground(base, 45.0);
    harness.look_at(far);
    harness
}

#[test]
fn the_army_key_pressed_twice_looks_at_the_army() {
    let mut harness = away_from_the_army();
    let away = camera_target(&mut harness);

    harness.tap_key(ARMY_KEY);
    assert_eq!(camera_target(&mut harness), away, "one press only selects");
    harness.tap_key(ARMY_KEY);

    let target = camera_target(&mut harness);
    let army = harness.selection().ids().to_vec();
    assert!(
        army.iter()
            .any(|id| harness.simulated_position(*id).distance(target) < 1.0),
        "{target} is at none of the army"
    );
}

#[test]
fn a_late_second_press_of_the_army_key_does_not_move_the_view() {
    let mut harness = away_from_the_army();
    let away = camera_target(&mut harness);

    harness.tap_key(ARMY_KEY);
    // 40 ms a frame: well over the double-press time.
    harness.step(20);
    harness.tap_key(ARMY_KEY);

    assert_eq!(camera_target(&mut harness), away);
}

#[test]
fn the_army_key_and_a_group_key_are_not_a_double_press() {
    let mut harness = away_from_the_army();
    let away = camera_target(&mut harness);

    harness.tap_key(ARMY_KEY);
    harness.tap_key(KeyCode::Digit1);
    harness.tap_key(ARMY_KEY);
    harness.tap_key(KeyCode::Digit1);

    assert_eq!(camera_target(&mut harness), away);
}

#[test]
fn the_army_key_pressed_twice_without_an_army_does_not_move_the_view() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    let world = harness.world_mut();
    for id in army {
        let unit_type = world.entities[&id].unit_type_id;
        let arch = world.catalog.get(unit_type).expect("a unit of the catalog");
        if arch.capabilities.harvester.is_none() {
            world.entities.get_mut(&id).expect("the unit lives").hp = SimScalar::ZERO;
        }
    }
    present(&mut harness);
    let worker = harness.local_army()[0];
    harness.select(worker);
    let base = harness.simulated_position(harness.local_structure());
    let far = harness.open_ground(base, 45.0);
    harness.look_at(far);
    let away = camera_target(&mut harness);

    harness.tap_key(ARMY_KEY);
    harness.tap_key(ARMY_KEY);

    assert_eq!(camera_target(&mut harness), away);
    assert_eq!(harness.selection().ids(), [worker], "the selection stays");
}

#[test]
fn a_box_leaves_larvae_out_of_an_army() {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let fighter = spawn_local(&mut harness, is_fighter, place);
    let larva = spawn_local(&mut harness, is_larva, place + Vec2::new(1.0, 0.0));
    let worker = spawn_local(&mut harness, is_worker, place + Vec2::new(0.0, 1.0));
    let supply = spawn_local(
        &mut harness,
        is_unarmed_supply,
        place + Vec2::new(-1.0, 0.0),
    );
    present(&mut harness);
    harness.look_at(place);

    drag_round(&mut harness, &[fighter, larva, worker, supply]);

    let selected = harness.selection().ids();
    assert!(!selected.contains(&larva), "{selected:?}");
    for id in [fighter, worker, supply] {
        assert!(selected.contains(&id), "{id:?} in {selected:?}");
    }
}

#[test]
fn a_box_over_larvae_only_selects_them() {
    let mut harness = Harness::battle();
    let place = muster(&harness);
    let first = spawn_local(&mut harness, is_larva, place);
    let second = spawn_local(&mut harness, is_larva, place + Vec2::new(1.0, 0.0));
    present(&mut harness);
    harness.look_at(place);
    let low = harness
        .unit_on_screen(first)
        .min(harness.unit_on_screen(second));
    let high = harness
        .unit_on_screen(first)
        .max(harness.unit_on_screen(second));

    harness.drag(low - Vec2::splat(8.0), high + Vec2::splat(8.0));

    let selected = harness.selection().ids();
    assert!(
        selected.contains(&first) && selected.contains(&second),
        "{selected:?}"
    );
}

#[test]
fn control_groups_store_and_recall_selections_in_every_digit() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    harness.select(army[0]);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    harness.select(army[1]);
    harness.with_key_held(KeyCode::ControlRight, |harness| {
        harness.tap_key(KeyCode::Digit0);
    });

    harness.tap_key(KeyCode::Digit1);
    assert_eq!(harness.selection().ids(), [army[0]]);
    assert!(harness.draws_selected(army[0]));
    assert!(!harness.draws_selected(army[1]));

    harness.tap_key(KeyCode::Digit0);
    assert_eq!(harness.selection().ids(), [army[1]]);

    harness.tap_key(KeyCode::Digit5);
    assert_eq!(harness.selection().ids(), [army[1]], "group 5 is empty");
}

#[test]
fn a_whole_chord_delivered_within_one_frame_still_assigns_the_group() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    harness.select(army[0]);

    // A slow frame delivers press and release of both keys together.
    for (key_code, state) in [
        (KeyCode::ControlLeft, ButtonState::Pressed),
        (KeyCode::Digit1, ButtonState::Pressed),
        (KeyCode::Digit1, ButtonState::Released),
        (KeyCode::ControlLeft, ButtonState::Released),
    ] {
        harness.queue_key(key_code, state);
    }
    harness.step(1);

    assert_eq!(harness.selection().group(0), [army[0]]);
}

#[test]
fn keys_work_right_after_clicking_an_inspector_button() {
    let mut harness = Harness::battle();
    let army = harness.local_army();
    harness.select(army[0]);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    harness.select(army[1]);

    let pause = harness
        .app
        .world()
        .resource::<client::input_policy::UiGeometry>()
        .targets[client::input_policy::UiTarget::Pause as usize]
        .expect("the battle tab shows a pause button")
        .center();
    harness.click(MouseButton::Left, Vec2::new(pause.x, pause.y));
    harness.step(2);
    assert!(
        !harness.app.world().resource::<LabState>().battle_paused,
        "the click must reach the button"
    );

    harness.move_cursor(Vec2::new(700.0, 100.0));
    harness.tap_key(KeyCode::Digit1);

    assert_eq!(harness.selection().ids(), [army[0]]);
}

#[test]
fn hold_position_key_reaches_the_simulation_without_panning_the_camera() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    harness.resume();
    let camera_before = harness
        .app
        .world_mut()
        .query::<&RtsCamera>()
        .single(harness.app.world())
        .target;

    harness.tap_key(HOLD_POSITION_KEY);
    harness.step(2);

    let orders = &harness.world().entities[&unit].order_queue;
    assert!(
        matches!(orders.front(), Some(UnitOrder::HoldPosition)),
        "the simulation must hold the order: {orders:?}"
    );
    let camera_after = harness
        .app
        .world_mut()
        .query::<&RtsCamera>()
        .single(harness.app.world())
        .target;
    assert_eq!(camera_before, camera_after);
}

#[test]
fn stop_key_halts_a_moving_unit() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let far = harness.ground_on_screen(harness.near(unit, Vec2::new(5.0, 3.0)));
    harness.click(MouseButton::Right, far);
    harness.resume();
    harness.step(10);
    let moving_from = harness.simulated_position(unit);
    harness.step(5);
    assert_ne!(
        harness.simulated_position(unit),
        moving_from,
        "it was moving"
    );

    harness.tap_key(STOP_KEY);
    harness.step(15);
    let stopped_at = harness.simulated_position(unit);
    harness.step(15);

    assert!(
        harness.simulated_position(unit).distance(stopped_at) < 0.05,
        "the unit must stay put"
    );
}

#[test]
fn order_keys_with_nothing_selected_issue_nothing() {
    let mut harness = Harness::battle();
    harness.tap_key(HOLD_POSITION_KEY);
    harness.tap_key(STOP_KEY);
    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(harness.status(), "");
}

#[test]
fn shift_right_click_queues_a_second_destination() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    let first = harness.open_ground(harness.simulated_position(unit), 3.0);
    let second = harness.open_ground(first, 3.0);
    let first_on_screen = harness.ground_on_screen(first);
    let second_on_screen = harness.ground_on_screen(second);

    harness.click(MouseButton::Right, first_on_screen);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        harness.click(MouseButton::Right, second_on_screen);
    });
    {
        let session = harness.app.world().resource::<BattleSession>();
        let flags: Vec<bool> = session
            .commands
            .pending_commands()
            .map(|(_, command)| command.queue)
            .collect();
        assert_eq!(flags, [false, true]);
    }

    harness.resume();
    harness.step(200);

    assert!(
        harness.simulated_position(unit).distance(second) < 1.0,
        "the unit must finish at the queued destination"
    );
}

#[test]
fn changing_the_controlled_player_drops_the_old_players_selection() {
    let mut harness = Harness::battle();
    let unit = harness.local_army()[0];
    harness.select(unit);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });

    harness
        .app
        .world_mut()
        .resource_mut::<BattlePresentation>()
        .controlled = Some(PlayerId(1));
    harness.step(1);

    assert_eq!(harness.selection().ids().len(), 0);
    assert_eq!(harness.selection().group(0).len(), 0);
}

/// The commands waiting in the battle's queue, in submission order.
fn pending_commands(harness: &Harness) -> Vec<sim_types::PlayerCommand> {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .commands
        .pending_commands()
        .map(|(_, command)| command.clone())
        .collect()
}

/// Plan `2026-11-25-rallies` D-8 (B-165): a structure alone, right-clicked and then
/// Shift-right-clicked, submits two rallies, the second queued, and the simulation keeps both
/// as waypoints of one route.
#[test]
fn shift_right_clicks_append_rally_waypoints() {
    let mut harness = Harness::battle();
    let base = local_producer(&harness);
    harness.select(base);
    let position = harness.simulated_position(base);
    let first = harness.ground_on_screen(harness.open_ground(position, 6.0));
    let second = harness.ground_on_screen(harness.open_ground(position, 9.0));
    harness.click(MouseButton::Right, first);
    harness.with_key_held(client::input_bindings::SHIFT_MODIFIERS[0], |harness| {
        harness.click(MouseButton::Right, second);
    });
    let commands = pending_commands(&harness);
    let rallies: Vec<bool> = commands
        .iter()
        .filter(|command| {
            command.entities == [base]
                && matches!(
                    command.order,
                    UnitOrder::SetRally {
                        target: sim_types::RallyTarget::Point(_),
                        slot: None,
                    }
                )
        })
        .map(|command| command.queue)
        .collect();
    assert_eq!(rallies, [false, true], "{commands:?}");
    harness.resume();
    harness.step(3);
    let routes = &harness.world().entities[&base].rallies;
    assert_eq!(routes.len(), 1, "{routes:?}");
    assert_eq!(routes[0].waypoints.len(), 2, "{routes:?}");
}

/// Plan `2026-11-25-rallies` D-8 (S8: "press the G key and left-click"): with a structure that
/// has a worker rally slot selected, the card's entry for that slot arms the rally mode, and a
/// left click on the ground then submits `SetRally` naming the slot and leaves the mode. The
/// shipped structures with a worker slot have no media, so the battle's own producer is given
/// that ability in a temporary catalog ([`battle_harness::root_with_two_rally_slots`]).
#[cfg(unix)]
#[test]
fn the_worker_rally_entry_then_a_left_click_sets_the_worker_slot() {
    use client::battle_hud::card::{CardAction, CommandCard};
    use client::battle_input::command_mode::CommandMode;
    let slug = {
        let shipped = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
        let base = local_producer(&shipped);
        let world = shipped.world();
        world
            .catalog
            .get(world.entities[&base].unit_type_id)
            .expect("the producer's archetype")
            .slug
            .clone()
    };
    let root = battle_harness::root_with_two_rally_slots(&slug);
    // The command card belongs to the skirmish's HUD.
    let mut harness = Harness::boot_root(root.path(), ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let base = local_producer(&harness);
    let position = harness.simulated_position(base);
    harness.look_at(position);
    let worker_slot = {
        let world = harness.world();
        let rally = world
            .catalog
            .get(world.entities[&base].unit_type_id)
            .expect("the producer's archetype")
            .rally
            .clone()
            .expect("the edited rally ability");
        let slot = rally
            .slots
            .iter()
            .position(|slot| slot.used_by == sim_types::RallyUsers::Workers)
            .expect("a worker slot");
        u8::try_from(slot).expect("few slots")
    };
    harness.select(base);
    harness.step(1);
    let key = harness
        .app
        .world()
        .resource::<CommandCard>()
        .fixed
        .iter()
        .flatten()
        .find(|slot| slot.action == CardAction::Mode(CommandMode::Rally { slot: worker_slot }))
        .unwrap_or_else(|| {
            panic!(
                "the worker rally entry on the card: selection {:?}, card {:?}",
                harness.selection().ids(),
                harness.app.world().resource::<CommandCard>().fixed
            )
        })
        .key;
    harness.tap_key(key);
    assert_eq!(
        *harness.app.world().resource::<CommandMode>(),
        CommandMode::Rally { slot: worker_slot }
    );
    let target =
        harness.ground_on_screen(harness.open_ground(harness.simulated_position(base), 6.0));
    harness.click(MouseButton::Left, target);
    let commands = pending_commands(&harness);
    assert!(
        commands.iter().any(|command| command.entities == [base]
            && !command.queue
            && matches!(
                command.order,
                UnitOrder::SetRally {
                    target: sim_types::RallyTarget::Point(_),
                    slot: Some(slot),
                } if slot == worker_slot
            )),
        "{commands:?}"
    );
    assert_eq!(
        *harness.app.world().resource::<CommandMode>(),
        CommandMode::Normal
    );
    assert_eq!(
        harness.selection().ids(),
        [base],
        "the click selected nothing"
    );
    harness.resume();
    harness.step(3);
    assert!(
        harness.world().entities[&base]
            .rallies
            .iter()
            .any(|route| route.slot == worker_slot
                && matches!(route.waypoints[..], [sim_types::RallyTarget::Point(_)])),
        "{:?}",
        harness.world().entities[&base].rallies
    );
}

/// 5.0.14 rallies a building under construction: a right click with a foundation of a producer
/// selected sets its rally, as with the finished structure; with a mobile unit selected beside
/// it, that unit still takes the click as its move.
#[test]
fn a_foundation_takes_a_right_click_as_its_rally() {
    let mut harness = Harness::battle();
    // A producer that provides no supply, so unfinishing it leaves the ledger sound.
    let foundation = place_structure(&mut harness, |arch| {
        !arch.trains_units.is_empty() && arch.supply_provided.is_zero()
    });
    harness
        .world_mut()
        .entities
        .get_mut(&foundation)
        .expect("the producer")
        .is_completed = false;
    let unit = {
        let world = harness.world();
        world
            .entities
            .values()
            .find(|entity| entity.owner == LOCAL_PLAYER && !entity.is_immobile)
            .expect("a mobile unit of the player")
            .id
    };
    harness.select(foundation);
    let position = harness.simulated_position(foundation);
    let ground = harness.ground_on_screen(position + Vec2::new(-5.0, 0.0));
    harness.with_key_held(client::input_bindings::SHIFT_MODIFIERS[0], |harness| {
        harness.select(unit);
    });
    assert_eq!(harness.selection().ids().len(), 2, "{}", harness.status());

    harness.click(MouseButton::Right, ground);

    let commands = pending_commands(&harness);
    assert!(
        commands
            .iter()
            .any(|command| command.entities == [foundation]
                && matches!(command.order, UnitOrder::SetRally { slot: None, .. })),
        "{commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|command| command.entities == [unit]
                && matches!(command.order, UnitOrder::Move { .. })),
        "{commands:?}"
    );
    harness.resume();
    harness.step(3);
    assert_eq!(harness.world().entities[&foundation].rallies.len(), 1);
}
