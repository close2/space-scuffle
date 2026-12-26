//! Fog of war as the player meets it, proved on the real client with real input events.
//!
//! # Responsibility
//! Boots the production client on the shipped skirmish, as `client --skirmish` does, and proves what
//! reaches the screen under `BattleProfile::Player`: enemy bubbles outside `Visible` cells are not
//! drawn and not pickable, their combat events are not delivered, resource nodes keep their last
//! seen state, and a unit that has left sight leaves the selection panel. A concealed enemy the
//! viewer does not detect shows nothing if burrowed and only its shimmer if cloaked, and is never
//! picked, inspected or given a health bar (plan `2026-11-09-effect-visualization` D-5). The same
//! gestures under `Sandbox` must change nothing, except that a unit housed in a structure is hidden
//! under every profile (plan `2026-11-24-hidden-harvesters` D-10, Amendment 2, B-357).
//!
//! # How it fits
//! The policy of a single cell, node or event lives in `battle_pipeline::fog`, tested there.
//! This file proves the policy reaches Bevy: every claim about the picture is read from
//! `InheritedVisibility`, the component the renderer and the picker both obey, and never from the
//! fog's own data.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer. No test here can
//! see a pixel, so "drawn" means Bevy would submit the entity to a view.
//!
//! # Invariants
//! - Setup may write the world through `world_mut`, as the harness allows, and may order the
//!   enemy through the battle queue. An order under test arrives through an input event.
//! - Each negative claim has a control in the same file showing that the gesture or the event does
//!   work when the enemy is in sight, so no test passes because nothing was happening.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_precision_loss
)]

use bevy::prelude::*;
use client::battle_hud::card::CommandCard;
use client::battle_hud::model::HudModel;
use client::battle_hud::result::ResultScreen;
use client::battle_pipeline::commands::ModeDirection;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::BattleSession;
use client::battle_presentation::{BattlePresentation, PlayerPresentation};
use client::bubble_look::{BubbleLook, BubbleStills};
use client::bubble_shader::{BubbleDomeMaterial, BubbleInstance};
use client::effects::catalog::EffectCatalog;
use client::effects::stance::StanceTrack;
use client::glass_shadow::{
    GlassShadowChild, GlassShadowMaterial, GlassShadowPose, GlassShadowUniformGpu,
};
use client::runtime_battle::{MapObject, MapPresentation, SKIRMISH_SCENARIO};
use client::scene_controller::RenderEntityMap;
use client::smog::SmogStats;
use client::unit_haze::UnitHaze;
use client::vfx::{
    BeamVisualComponent, CombatVisualEvent, MeleeSlashComponent, ProjectileVisual, ShatterShard,
};
use client::{ClientMode, LabState};
use sim_types::{
    AttackOrigin, CombatEventVisual, Concealment, EntityId, PlayerCommand, PlayerId, ResourceKind,
    ResourceNodeId, SimScalar, UnitOrder, UnitTypeId,
};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{sim_position, Harness, LOCAL_PLAYER};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/attack_snapshot_stage.rs"]
mod attack_snapshot_stage;

use attack_snapshot_stage::{cast_storm, stage, stage_caster, stage_missile, SnapshotStage};
use client::battle_hud::attack_snapshots::{AttackSnapshotBubble, AttackSnapshotPool};
use client::scene_controller::LiveBattleBubble;

const ENEMY: PlayerId = PlayerId(1);

/// A slot the skirmish does not seat, for fights the viewer takes no part in.
const THIRD_PARTY: PlayerId = PlayerId(2);

/// A soldier with shipped media and a weapon.
const SOLDIER: &str = "pulse_bot";

/// Frames allowed for any walk here, at one tick a frame.
const WALK_FRAMES: usize = 3_000;

/// More than a soldier's sight, in world units, so its spawn shows nothing of the target.
const OUT_OF_SIGHT: f32 = 14.0;

/// Nodes closer together than this, in world units, are one mineral line.
const MINERAL_LINE_REACH: f32 = 4.0;

/// Boots the skirmish and runs the first ticks, because vision is first computed by a tick.
fn skirmish() -> Harness {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    run_ticks(&mut harness, 2);
    harness
}

/// The same map and armies under the developer profile.
fn sandbox_skirmish() -> Harness {
    Harness::boot_scenario(ClientMode::LiveBattle, SKIRMISH_SCENARIO)
}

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

fn model(harness: &Harness) -> &HudModel {
    harness.app.world().resource::<HudModel>()
}

fn soldier_type(harness: &Harness) -> UnitTypeId {
    harness
        .world()
        .catalog
        .id_by_slug(SOLDIER)
        .expect("the catalog ships this unit")
}

/// Spawns a soldier of `owner` at `place`, and runs the ticks that show its bubble.
fn spawn_soldier(harness: &mut Harness, owner: PlayerId, place: Vec2) -> EntityId {
    let unit_type = soldier_type(harness);
    let soldier = harness
        .world_mut()
        .spawn_unit(unit_type, owner, sim_position(place))
        .expect("open ground");
    run_ticks(harness, 2);
    soldier
}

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

/// Steps until `done`, one frame at a time, and fails rather than wait forever.
fn run_until(harness: &mut Harness, what: &str, done: impl Fn(&mut Harness) -> bool) {
    harness.resume();
    for _ in 0..WALK_FRAMES {
        if done(harness) {
            harness.pause();
            return;
        }
        harness.step(1);
    }
    panic!("gave up waiting until {what}");
}

/// The bubble entity of unit `id`.
fn bubble(harness: &Harness, id: EntityId) -> Entity {
    harness
        .app
        .world()
        .resource::<RenderEntityMap>()
        .get(id)
        .expect("unit must have a bubble")
}

/// Whether Bevy would draw and pick the bubble of unit `id`.
fn drawn(harness: &Harness, id: EntityId) -> bool {
    harness
        .app
        .world()
        .get::<InheritedVisibility>(bubble(harness, id))
        .expect("a bubble has visibility")
        .get()
}

/// Asserts that neither the bubble of `id` nor anything hanging from it would be drawn.
fn assert_nothing_of_it_is_drawn(harness: &Harness, id: EntityId) {
    let world = harness.app.world();
    let mut pending = vec![bubble(harness, id)];
    let mut checked = 0;
    while let Some(entity) = pending.pop() {
        checked += 1;
        assert!(
            !world.get::<InheritedVisibility>(entity).unwrap().get(),
            "entity {checked} of {id:?} would be drawn"
        );
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter().copied());
        }
    }
    assert!(checked > 1, "a bubble carries its ring and bars");
}

/// Commands waiting in the queue, while the battle is paused.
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

/// Queues `order` for `recipients` of `player`, as that player's own interface would.
fn submit(harness: &mut Harness, player: PlayerId, recipients: &[EntityId], order: UnitOrder) {
    let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
    let (world, queue) = session.world_and_commands();
    queue
        .submit_selection(
            world.expect("committed battle"),
            player,
            recipients,
            order,
            false,
        )
        .expect("the client must admit this order");
}

/// Map position of the local player's first worker, the middle of home.
fn home(harness: &Harness) -> Vec2 {
    let worker = mobile(harness, LOCAL_PLAYER)[0];
    harness.simulated_position(worker)
}

// --- Bubbles (G-20, G-21) ------------------------------------------------------------------------

#[test]
fn an_enemy_outside_vision_is_hidden_and_cannot_be_picked() {
    let mut harness = skirmish();
    let foes = mobile(&harness, ENEMY);
    assert!(!foes.is_empty(), "the scenario gives the enemy workers");
    for foe in &foes {
        assert_nothing_of_it_is_drawn(&harness, *foe);
    }
    for own in mobile(&harness, LOCAL_PLAYER) {
        assert!(drawn(&harness, own), "the player sees their own units");
    }

    let foe = foes[0];
    let at = harness.simulated_position(foe);
    harness.look_at(at);
    harness.select(foe);
    assert_eq!(harness.selection().inspected(), None);
    assert_eq!(model(&harness).focus, None);
}

#[test]
fn an_enemy_structure_outside_vision_is_hidden_too() {
    let harness = skirmish();
    let world = harness.world();
    let base = world
        .entities
        .values()
        .find(|unit| unit.owner == ENEMY && unit.is_immobile)
        .expect("the scenario gives each player a base")
        .id;
    assert_nothing_of_it_is_drawn(&harness, base);
}

#[test]
fn an_enemy_born_in_the_fog_is_hidden_from_its_first_frame() {
    let mut harness = skirmish();
    let foe = mobile(&harness, ENEMY)[0];
    let place = harness.open_ground(harness.simulated_position(foe), 4.0);
    let unit_type = soldier_type(&harness);
    let born = harness
        .world_mut()
        .spawn_unit(unit_type, ENEMY, sim_position(place))
        .expect("open ground");
    run_until(&mut harness, "the new unit has a bubble", |harness| {
        harness
            .app
            .world()
            .resource::<RenderEntityMap>()
            .get(born)
            .is_some()
    });
    assert_eq!(
        *harness
            .app
            .world()
            .get::<Visibility>(bubble(&harness, born))
            .unwrap(),
        Visibility::Hidden,
        "a frame with this bubble shown would flash the enemy"
    );
}

#[test]
fn an_enemy_in_vision_appears_and_can_be_attacked() {
    let mut harness = skirmish();
    let foe = mobile(&harness, ENEMY)[0];
    let at = harness.simulated_position(foe);
    let start = harness.open_ground(at, OUT_OF_SIGHT);
    let soldier = spawn_soldier(&mut harness, LOCAL_PLAYER, start);
    assert!(!drawn(&harness, foe), "the walk starts out of sight");

    // Walk there by input.
    harness.look_at((start + at) * 0.5);
    harness.select(soldier);
    assert_eq!(harness.selection().ids(), [soldier]);
    let ground = harness.ground_on_screen(at.lerp(start, 0.3));
    harness.click(MouseButton::Right, ground);
    run_until(&mut harness, "the enemy comes into view", |harness| {
        drawn(harness, foe)
    });

    let at = harness.simulated_position(foe);
    harness.look_at(at);
    let position = harness.unit_on_screen(foe);
    harness.click(MouseButton::Right, position);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert_eq!(
        orders[0].order,
        UnitOrder::AttackTarget {
            target: foe,
            origin: AttackOrigin::Explicit,
        }
    );

    let health = harness.world().entities[&foe].hp;
    run_until(&mut harness, "the soldier hits", |harness| {
        harness
            .world()
            .entities
            .get(&foe)
            .is_none_or(|unit| unit.hp < health)
    });
}

#[test]
fn a_right_click_on_a_hidden_enemy_moves_there() {
    let mut harness = skirmish();
    let own = mobile(&harness, LOCAL_PLAYER)[0];
    let foe = mobile(&harness, ENEMY)[0];
    harness.look_at(home(&harness));
    harness.select(own);
    assert_eq!(harness.selection().ids(), [own]);

    let at = harness.simulated_position(foe);
    harness.look_at(at);
    let position = harness.unit_on_screen(foe);
    harness.click(MouseButton::Right, position);

    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(orders[0].order, UnitOrder::Move { .. }),
        "a click on fog is a click on the ground: {:?}",
        orders[0].order
    );
}

#[test]
fn own_units_stay_drawn_wherever_they_walk() {
    let mut harness = skirmish();
    let soldier = spawn_soldier(&mut harness, LOCAL_PLAYER, Vec2::new(32.0, 20.0));
    for _ in 0..4 {
        run_ticks(&mut harness, 5);
        assert!(drawn(&harness, soldier));
    }
}

#[test]
fn a_hidden_enemy_stirs_no_smog() {
    let mut harness = skirmish();
    harness.app.insert_resource(UnitHaze::Coloured);
    let foe = mobile(&harness, ENEMY)[0];
    let at = harness.simulated_position(foe);
    harness.look_at(at);
    let away = harness.open_ground(at, 6.0);
    submit(
        &mut harness,
        ENEMY,
        &[foe],
        UnitOrder::Move {
            target: sim_position(away),
        },
    );
    run_ticks(&mut harness, 10);
    assert_eq!(
        harness.app.world().resource::<SmogStats>().active_bubbles,
        0,
        "only enemy workers stand under this camera, and none may stir the fog volume"
    );

    // Control: the developer view of the same place does stir it.
    let mut sandbox = sandbox_skirmish();
    sandbox.app.insert_resource(UnitHaze::Coloured);
    let foe = mobile(&sandbox, ENEMY)[0];
    let at = sandbox.simulated_position(foe);
    sandbox.look_at(at);
    run_ticks(&mut sandbox, 10);
    assert!(sandbox.app.world().resource::<SmogStats>().active_bubbles > 0);
}

// --- Selection and focus ---------------------------------------------------------------------------

/// An enemy soldier beside the local army, inspected by a click, and where it stands.
fn inspect_a_foe(harness: &mut Harness) -> (EntityId, Vec2) {
    let place = harness.open_ground(home(harness), 4.0);
    let foe = spawn_soldier(harness, ENEMY, place);
    harness.look_at(place);
    assert!(drawn(harness, foe), "the enemy stands beside the workers");
    harness.select(foe);
    assert_eq!(harness.selection().inspected(), Some(foe));
    assert!(model(harness).focus.is_some(), "the panel shows the enemy");
    // Armed workers would chase it, and their own sight would keep it on screen until it died.
    let own = mobile(harness, LOCAL_PLAYER);
    submit(harness, LOCAL_PLAYER, &own, UnitOrder::HoldPosition);
    (foe, place)
}

/// Sends `foe` to `target`, and asserts on every frame that hidden means gone from the panel.
fn walk_foe_until(harness: &mut Harness, foe: EntityId, target: Vec2, wanted_in_view: bool) {
    submit(
        harness,
        ENEMY,
        &[foe],
        UnitOrder::Move {
            target: sim_position(target),
        },
    );
    harness.resume();
    for _ in 0..WALK_FRAMES {
        harness.step(1);
        if !drawn(harness, foe) {
            assert_eq!(harness.selection().inspected(), None);
            assert_eq!(model(harness).focus, None, "the panel kept a hidden enemy");
            assert!(!harness.selection().contains(foe));
        }
        if drawn(harness, foe) == wanted_in_view {
            harness.pause();
            return;
        }
    }
    panic!("the enemy never reached the wanted side of the fog");
}

#[test]
fn an_inspected_enemy_that_leaves_vision_leaves_the_panel() {
    let mut harness = skirmish();
    let (foe, _) = inspect_a_foe(&mut harness);
    let enemy_base = harness.simulated_position(mobile(&harness, ENEMY)[0]);
    walk_foe_until(&mut harness, foe, enemy_base, false);
    assert_eq!(harness.selection().inspected(), None);
    assert_eq!(model(&harness).focus, None);
    assert_eq!(model(&harness).selection_groups().len(), 0);
    let card = harness.app.world().resource::<CommandCard>();
    assert!(
        card.slots.iter().chain(&card.fixed).all(Option::is_none),
        "the card offers nothing for an enemy the fog took away"
    );
}

#[test]
fn an_enemy_that_returns_to_vision_is_not_inspected_again() {
    let mut harness = skirmish();
    let (foe, place) = inspect_a_foe(&mut harness);
    let enemy_base = harness.simulated_position(mobile(&harness, ENEMY)[0]);
    walk_foe_until(&mut harness, foe, enemy_base, false);
    walk_foe_until(&mut harness, foe, place, true);
    assert_eq!(
        harness.selection().inspected(),
        None,
        "following a unit back out of the fog would reveal it was being tracked"
    );
    assert_eq!(model(&harness).focus, None);
}

#[test]
fn an_enemy_in_sight_stays_inspected() {
    let mut harness = skirmish();
    let (foe, _) = inspect_a_foe(&mut harness);
    run_ticks(&mut harness, 25);
    assert_eq!(harness.selection().inspected(), Some(foe));
    assert!(model(&harness).focus.is_some());
}

// --- Concealment and detection (plan 2026-11-09-effect-visualization D-5) ----------------------

/// Whose unit is hidden, and what the viewer has to find it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watcher {
    /// The viewer's own concealed unit.
    Own,
    /// An enemy's, in sight but with no detector of the viewer over it.
    EnemyUndetected,
    /// An enemy's, in sight and under a detector of the viewer.
    EnemyRevealed,
    /// An enemy's, undetected, in the developer view, which keeps no fog.
    NoFog,
}

/// What the viewer gets of the unit: whether its bubble is drawn, the concealment look the
/// effect system holds on it (by effect name), and whether a click inspects or selects it with
/// its ring and health bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    drawn: bool,
    cover: Option<&'static str>,
    picked: bool,
}

/// The name of the concealment look held on unit `id`, if any (plan WP8).
fn cover(harness: &Harness, id: EntityId) -> Option<&'static str> {
    let world = harness.app.world();
    let look = world.get::<StanceTrack>(bubble(harness, id))?.cover?;
    let catalog = world.resource::<EffectCatalog>();
    let name = catalog.effect(look.effect)?.name.as_str();
    // The shipped defaults name each look once; the test compares against them.
    ["cloak_own", "cloak_shimmer", "detected_mark"]
        .into_iter()
        .find(|known| *known == name)
}

/// Spawns a concealed unit beside home, as `watcher` says, and returns it with the detector.
fn stage_concealed(
    harness: &mut Harness,
    watcher: Watcher,
    concealment: Concealment,
) -> (EntityId, Option<EntityId>) {
    let place = harness.open_ground(home(harness), 4.0);
    let owner = if watcher == Watcher::Own {
        LOCAL_PLAYER
    } else {
        ENEMY
    };
    let hidden = harness.spawn_concealed(owner, place, concealment);
    let detector = (watcher == Watcher::EnemyRevealed).then(|| {
        let beside = harness.open_ground(place, 3.0);
        let detector = harness.detector();
        harness
            .world_mut()
            .spawn_unit(detector, LOCAL_PLAYER, sim_position(beside))
            .expect("open ground")
    });
    // The workers are armed, and a fight would end the case before it is looked at.
    let own = mobile(harness, LOCAL_PLAYER);
    if watcher != Watcher::NoFog {
        submit(harness, LOCAL_PLAYER, &own, UnitOrder::HoldPosition);
    }
    run_ticks(harness, 3);
    assert_eq!(
        harness.published_concealment(hidden),
        concealment,
        "the staging must publish the concealment under test"
    );
    harness.look_at(place);
    (hidden, detector)
}

/// What a viewer gets of a unit concealed as `concealment`, seen by `watcher`.
fn seen(watcher: Watcher, concealment: Concealment) -> Seen {
    let mut harness = if watcher == Watcher::NoFog {
        let mut harness = sandbox_skirmish();
        run_ticks(&mut harness, 2);
        harness
    } else {
        skirmish()
    };
    let (hidden, _) = stage_concealed(&mut harness, watcher, concealment);
    let drawn = drawn(&harness, hidden);
    harness.select(hidden);
    let picked = harness.selection().contains(hidden);
    assert_eq!(
        harness.draws_selected(hidden),
        picked,
        "the ring and the health bar follow the pick"
    );
    if watcher != Watcher::NoFog {
        assert_eq!(
            model(&harness).focus.is_some(),
            picked,
            "the panel follows the pick"
        );
    }
    Seen {
        drawn,
        cover: cover(&harness, hidden),
        picked,
    }
}

/// A snapshot image has no ring and no bars: its one child is its glass shadow (plan
/// `2026-12-09-grey-backdrop-ml-matting` Amendment 4: every bubble casts one).
fn assert_only_glass_shadow(world: &World, entity: Entity) {
    let decal = world
        .get::<GlassShadowChild>(entity)
        .expect("the image casts its glass shadow")
        .0;
    let children: Vec<Entity> = world
        .get::<Children>(entity)
        .map_or_else(Vec::new, |children| children.iter().copied().collect());
    assert_eq!(children, vec![decal], "no ring, no bars");
}

/// What one frame of the glass shadow check saw of unit `id`'s bubble: its shell's shadow lane
/// and sink, the pose [`GlassShadowPose::of`] gives for its record, light and shell, and the
/// decal as drawn (its visibility and, while shown, its uniform).
fn glass_shadow_now(
    harness: &Harness,
    id: EntityId,
) -> (f32, GlassShadowPose, Visibility, GlassShadowUniformGpu) {
    let world = harness.app.world();
    let entity = bubble(harness, id);
    let material = world
        .get::<MeshMaterial3d<BubbleDomeMaterial>>(entity)
        .expect("a bubble has its material");
    let shown = world
        .resource::<Assets<BubbleDomeMaterial>>()
        .get(&material.0)
        .expect("the bubble's material is loaded");
    let token = world
        .resource::<BubbleStills>()
        .look(BubbleLook::Solid)
        .expect("the look a match starts in has its own shadow");
    // The decal's light is the primary light the bubble's glass shows (`sync_optics` wrote it
    // last frame, from the same scene light the decal reads).
    let instance = &world.get::<BubbleInstance>(entity).expect("a bubble").0;
    let pose = GlassShadowPose::of(
        instance,
        shown.uniform.optics_light.truncate(),
        &shown.shell,
        &token.shadow,
    );
    let decal = world
        .get::<GlassShadowChild>(entity)
        .expect("every bubble has its glass shadow")
        .0;
    let visibility = *world
        .get::<Visibility>(decal)
        .expect("the decal's visibility");
    let decal_material = world
        .get::<MeshMaterial3d<GlassShadowMaterial>>(decal)
        .expect("the decal's material");
    let uniform = world
        .resource::<Assets<GlassShadowMaterial>>()
        .get(&decal_material.0)
        .expect("the decal's material is loaded")
        .uniform;
    (shown.shell.driven.z, pose, visibility, uniform)
}

/// Steps `frames` frames, checking on every one that unit `id`'s glass shadow is the pose of its
/// shell of that frame, and counts the frames its shadow was partly and wholly taken away.
fn step_checking_glass_shadow(
    harness: &mut Harness,
    id: EntityId,
    frames: usize,
    seen: &mut GlassShadowSeen,
) {
    harness.resume();
    for frame in 0..frames {
        harness.step(1);
        let (lane, pose, visibility, uniform) = glass_shadow_now(harness, id);
        assert_eq!(
            visibility, pose.visibility,
            "frame {frame} of {}: lane {lane}",
            seen.phase
        );
        if pose.visibility != Visibility::Hidden {
            assert_eq!(
                uniform, pose.uniform,
                "frame {frame} of {}: lane {lane}",
                seen.phase
            );
            assert!(
                (uniform.light.z - (1.0 - lane)).abs() < 1e-6,
                "frame {frame} of {}: strength {} for lane {lane}",
                seen.phase,
                uniform.light.z
            );
        }
        seen.partial += usize::from(lane > 0.0 && lane < 1.0);
        seen.faded += usize::from(lane > 0.0);
        seen.last = lane;
    }
    harness.pause();
}

/// What [`step_checking_glass_shadow`] counted.
#[derive(Debug, Default)]
struct GlassShadowSeen {
    phase: &'static str,
    last: f32,
    partial: usize,
    faded: usize,
}

/// I-GS2 (plan `2026-12-09-grey-backdrop-ml-matting` Amendment 4; it replaces WP8 review 3's
/// E3-2 check of the shadow caster's batching): through a cloak (shadow lane only) and a burrow
/// and emerge (sink and shadow lane), on every frame, the bubble's glass shadow is exactly the
/// pose of the shell written on that frame, its strength `1 − driven.z`; the shadow fades in and
/// out over several frames, never popping, and ends whole.
#[test]
fn the_glass_shadow_follows_the_shell_on_every_frame() {
    let mut harness = skirmish();
    let own = mobile(&harness, LOCAL_PLAYER);
    submit(&mut harness, LOCAL_PLAYER, &own, UnitOrder::HoldPosition);
    let place = harness.open_ground(home(&harness), 4.0);
    let id = harness.spawn_concealed(LOCAL_PLAYER, place, Concealment::None);
    let (_, mode) = harness.burrower();
    run_ticks(&mut harness, 3);
    harness.look_at(place);
    let mut seen = GlassShadowSeen::default();
    let set_cloak = |harness: &mut Harness, cloaked: bool| {
        harness
            .world_mut()
            .entities
            .get_mut(&id)
            .expect("it stands")
            .is_cloaked = cloaked;
    };
    let switch = |harness: &mut Harness, direction: ModeDirection| {
        let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
        let (world, queue) = session.world_and_commands();
        queue
            .submit_mode_switch(
                world.expect("committed battle"),
                LOCAL_PLAYER,
                &[id],
                &mode,
                (direction, None),
                false,
            )
            .expect("the unit can switch now");
    };
    seen.phase = "neutral";
    step_checking_glass_shadow(&mut harness, id, 20, &mut seen);
    assert_eq!(seen.faded, 0, "a neutral unit casts its whole shadow");
    seen.phase = "cloaked";
    set_cloak(&mut harness, true);
    step_checking_glass_shadow(&mut harness, id, 40, &mut seen);
    seen.phase = "uncloaked";
    set_cloak(&mut harness, false);
    step_checking_glass_shadow(&mut harness, id, 40, &mut seen);
    assert!(seen.faded > 0, "the cloak takes the shadow away: {seen:?}");
    assert!(
        seen.partial >= 2,
        "the cloak fades the shadow out and in: {seen:?}"
    );
    assert!(
        seen.last.abs() < f32::EPSILON,
        "uncloaked, the shadow is whole: {seen:?}"
    );
    let cloak_partial = seen.partial;
    seen.phase = "burrowing and burrowed";
    switch(&mut harness, ModeDirection::Enter);
    step_checking_glass_shadow(&mut harness, id, 120, &mut seen);
    seen.phase = "emerging and up";
    switch(&mut harness, ModeDirection::Leave);
    step_checking_glass_shadow(&mut harness, id, 120, &mut seen);
    assert!(
        seen.partial >= cloak_partial + 2,
        "the burrow fades the shadow out and the emerge in: {seen:?}"
    );
    assert!(
        seen.last.abs() < f32::EPSILON,
        "the unit ends with its whole shadow: {seen:?}"
    );
}

/// A shipped unit that flies and can be told to land, with media, and the name of its landed
/// mode.
fn lander(harness: &Harness) -> (UnitTypeId, String) {
    let textures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    harness
        .world()
        .catalog
        .archetypes()
        .filter(|arch| arch.default_locomotion.mover_type == sim_types::MoverType::Air)
        .filter(|arch| battle_harness::presentable(&textures, &arch.slug))
        .find_map(|arch| {
            let mode = arch.modes.iter().find(|mode| {
                mode.landing.is_some()
                    && arch.locomotion_in(Some(mode)).mover_type == sim_types::MoverType::Ground
            })?;
            Some((arch.unit_type_id, mode.mode_name.clone()))
        })
        .expect("the shipped catalog has a unit that flies and lands")
}

/// The strength unit `id`'s glass shadow is drawn with: 0 while it is hidden.
fn glass_shadow_strength(harness: &Harness, id: EntityId) -> f32 {
    let (_, _, visibility, uniform) = glass_shadow_now(harness, id);
    if visibility == Visibility::Hidden {
        0.0
    } else {
        uniform.light.z
    }
}

/// A unit in the air casts no glass shadow and one on the ground does; landing fades the shadow
/// in and taking off fades it out, over several frames.
#[test]
fn a_flyer_casts_a_glass_shadow_only_once_it_has_landed() {
    let mut harness = skirmish();
    let (unit_type, mode) = lander(&harness);
    let place = harness.open_ground(home(&harness), 4.0);
    let id = harness
        .world_mut()
        .spawn_unit(unit_type, LOCAL_PLAYER, sim_position(place))
        .expect("open air");
    let soldier = spawn_soldier(&mut harness, LOCAL_PLAYER, place + Vec2::new(3.0, 0.0));
    harness.look_at(place);
    run_ticks(&mut harness, 3);
    assert!(
        glass_shadow_strength(&harness, id) < f32::EPSILON,
        "it flies"
    );
    assert!(
        (glass_shadow_strength(&harness, soldier) - 1.0).abs() < 1e-6,
        "a ground unit has its shadow"
    );
    for (direction, end) in [(ModeDirection::Enter, 1.0), (ModeDirection::Leave, 0.0)] {
        {
            let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
            let (world, queue) = session.world_and_commands();
            queue
                .submit_mode_switch(
                    world.expect("committed battle"),
                    LOCAL_PLAYER,
                    &[id],
                    &mode,
                    (direction, None),
                    false,
                )
                .expect("the unit can switch now");
        }
        harness.resume();
        let mut last = glass_shadow_strength(&harness, id);
        let mut between = 0;
        for frame in 0..150 {
            harness.step(1);
            let strength = glass_shadow_strength(&harness, id);
            assert!(
                (strength - last).abs() < 0.25,
                "{direction:?} frame {frame}: {last} to {strength}"
            );
            between += usize::from(strength > 0.0 && strength < 1.0);
            last = strength;
        }
        harness.pause();
        assert!(between >= 3, "{direction:?}: {between} frames in between");
        assert!((last - end).abs() < 1e-6, "{direction:?} ends at {last}");
    }
}

#[test]
fn a_concealed_unit_reaches_each_viewer_as_detection_allows() {
    // A burrowed unit shown at all shows its burrow by its stance, with no cover look.
    const SHOWN: Seen = Seen {
        drawn: true,
        cover: None,
        picked: true,
    };
    // A cloaked unit of the viewer's own wears its owner's cloak; a detected cloaked enemy the
    // detected mark (plan WP8).
    const OWN_CLOAK: Seen = Seen {
        cover: Some("cloak_own"),
        ..SHOWN
    };
    const DETECTED: Seen = Seen {
        cover: Some("detected_mark"),
        ..SHOWN
    };
    // The developer view draws the truth with the owner's look; who may be clicked stays the
    // simulation's targeting, which no player without detection has
    // (`a_cloaked_enemy_cannot_be_selected_or_targeted`).
    const DRAWN_ONLY: Seen = Seen {
        drawn: true,
        cover: None,
        picked: false,
    };
    const NOTHING: Seen = Seen {
        drawn: false,
        cover: None,
        picked: false,
    };
    // An undetected cloaked enemy: its bubble is not drawn; all the viewer gets is its shimmer,
    // a colourless distortion held where it stands (Q0076, plan WP8).
    const SHIMMER_ONLY: Seen = Seen {
        cover: Some("cloak_shimmer"),
        ..NOTHING
    };
    let expected = [
        (Watcher::Own, Concealment::Burrowed, SHOWN),
        (Watcher::Own, Concealment::Cloaked, OWN_CLOAK),
        (Watcher::EnemyUndetected, Concealment::Burrowed, NOTHING),
        (Watcher::EnemyUndetected, Concealment::Cloaked, SHIMMER_ONLY),
        (Watcher::EnemyRevealed, Concealment::Burrowed, SHOWN),
        (Watcher::EnemyRevealed, Concealment::Cloaked, DETECTED),
        (Watcher::NoFog, Concealment::Burrowed, DRAWN_ONLY),
        (
            Watcher::NoFog,
            Concealment::Cloaked,
            Seen {
                cover: Some("cloak_own"),
                ..DRAWN_ONLY
            },
        ),
    ];
    let mut wrong = Vec::new();
    for (watcher, concealment, wanted) in expected {
        let got = seen(watcher, concealment);
        if got != wanted {
            wrong.push(format!(
                "{watcher:?} {concealment:?}: {got:?}, wanted {wanted:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_undetected_burrowed_enemy_draws_nothing_at_all() {
    let mut harness = skirmish();
    let (hidden, _) = stage_concealed(
        &mut harness,
        Watcher::EnemyUndetected,
        Concealment::Burrowed,
    );
    assert_nothing_of_it_is_drawn(&harness, hidden);
}

/// Kills `detector`, and checks on every frame until it is gone and the fog has caught up that
/// `hidden` is inspected only while the view lists it as revealed.
fn lose_detection(harness: &mut Harness, hidden: EntityId, detector: EntityId) {
    harness
        .world_mut()
        .entities
        .get_mut(&detector)
        .expect("the detector stands")
        .hp = SimScalar::ZERO;
    harness.resume();
    let mut settled = 0;
    for _ in 0..WALK_FRAMES {
        harness.step(1);
        let revealed = model(harness).view.revealed.contains(&hidden);
        if !revealed {
            assert_eq!(
                harness.selection().inspected(),
                None,
                "inspected undetected"
            );
            assert_eq!(
                model(harness).focus,
                None,
                "the panel kept an undetected enemy"
            );
            settled += 1;
        }
        if settled > 3 {
            harness.pause();
            return;
        }
    }
    panic!("the detector never died");
}

#[test]
fn an_inspected_enemy_that_goes_undetected_stops_being_inspected() {
    // Undetected, neither bubble is drawn; the cloaked one leaves only its shimmer (plan WP8).
    for (concealment, look) in [
        (Concealment::Burrowed, None),
        (Concealment::Cloaked, Some("cloak_shimmer")),
    ] {
        let mut harness = skirmish();
        let (hidden, detector) = stage_concealed(&mut harness, Watcher::EnemyRevealed, concealment);
        harness.select(hidden);
        assert_eq!(
            harness.selection().inspected(),
            Some(hidden),
            "{concealment:?}"
        );
        assert!(harness.draws_selected(hidden));

        lose_detection(&mut harness, hidden, detector.expect("a revealed case"));
        assert!(!drawn(&harness, hidden), "{concealment:?}");
        assert_eq!(cover(&harness, hidden), look, "{concealment:?}");
        assert!(
            !harness.draws_selected(hidden),
            "{concealment:?}: no ring or health bar on an undetected enemy"
        );

        // It is dropped for good: being detected again does not fill the panel by itself.
        let place = harness.simulated_position(hidden);
        let beside = harness.open_ground(place, 3.0);
        let detector = harness.detector();
        harness
            .world_mut()
            .spawn_unit(detector, LOCAL_PLAYER, sim_position(beside))
            .expect("open ground");
        run_ticks(&mut harness, 3);
        assert!(drawn(&harness, hidden), "{concealment:?}: detected again");
        assert_eq!(harness.selection().inspected(), None, "{concealment:?}");
    }
}

// --- Combat events (G-22) -------------------------------------------------------------------------

/// What reached the visual layer, recorded on every frame.
#[derive(Resource, Default)]
struct Delivered {
    events: Vec<CombatEventVisual>,
    /// Largest number of live effect entities seen on any frame.
    peak_effects: usize,
    /// Effects the effect system spawned (plan WP11: it draws the shipped units' shots and
    /// deaths in place of the legacy entities).
    effects_spawned: u64,
}

type EffectFilter = Or<(
    With<ProjectileVisual>,
    With<BeamVisualComponent>,
    With<MeleeSlashComponent>,
    With<ShatterShard>,
)>;

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn record_delivery(
    mut events: EventReader<'_, '_, CombatVisualEvent>,
    effects: Query<'_, '_, (), EffectFilter>,
    runtime: Option<Res<'_, client::effects::runtime::EffectRuntime>>,
    mut delivered: ResMut<'_, Delivered>,
) {
    delivered
        .events
        .extend(events.read().map(|event| event.0.clone()));
    delivered.peak_effects = delivered.peak_effects.max(effects.iter().count());
    if let Some(runtime) = runtime {
        delivered.effects_spawned = runtime.stats.spawned;
    }
}

fn recording(mut harness: Harness) -> Harness {
    harness
        .app
        .init_resource::<Delivered>()
        .add_systems(PostUpdate, record_delivery);
    harness
}

fn delivered(harness: &Harness) -> &Delivered {
    harness.app.world().resource::<Delivered>()
}

/// Has an enemy soldier kill a soldier of a third player at `place`, by the real weapon path.
///
/// Neither party is the viewer, so the viewer's own units cannot lend the fight any sight. The
/// skirmish seats two players, so setup seats the third in the session's metadata.
fn fight_at(harness: &mut Harness, place: Vec2) {
    let mut session = harness.app.world_mut().resource_mut::<BattleSession>();
    if session.metadata.players.len() == 2 {
        let mut third = session.metadata.players[1].clone();
        third.owner = THIRD_PARTY;
        session.metadata.players.push(third.clone());
        let mut presentation = harness.app.world_mut().resource_mut::<BattlePresentation>();
        presentation.players.push(PlayerPresentation {
            owner: THIRD_PARTY,
            label: third.label,
            color: third.color,
            roster: Vec::new(),
            mobile: 0,
            armed: 0,
            overclock: 0,
        });
    }
    let beside = harness.open_ground(place, 2.0);
    let shooter = spawn_soldier(harness, ENEMY, place);
    let victim = spawn_soldier(harness, THIRD_PARTY, beside);
    let unit = harness.world_mut().entities.get_mut(&victim).unwrap();
    unit.hp = SimScalar::from_i32(1);
    submit(
        harness,
        ENEMY,
        &[shooter],
        UnitOrder::AttackTarget {
            target: victim,
            origin: AttackOrigin::Explicit,
        },
    );
    run_until(harness, "the victim dies", |harness| {
        !harness.world().entities.contains_key(&victim)
    });
    run_ticks(harness, 3);
}

#[test]
fn combat_out_of_sight_sends_no_visual_events_and_the_queue_still_drains() {
    let mut harness = recording(skirmish());
    let foe = mobile(&harness, ENEMY)[0];
    let far = harness.open_ground(harness.simulated_position(foe), 5.0);
    fight_at(&mut harness, far);

    assert_eq!(delivered(&harness).events, []);
    assert_eq!(delivered(&harness).peak_effects, 0, "tracers and shatters");
    let session = harness.app.world().resource::<BattleSession>();
    assert_eq!(session.frames.pending_event_count(), 0);
}

#[test]
fn combat_in_sight_is_delivered() {
    let mut harness = recording(skirmish());
    let place = harness.open_ground(home(&harness), 4.0);
    fight_at(&mut harness, place);

    let seen = delivered(&harness);
    assert!(
        seen.events
            .iter()
            .any(|event| matches!(event, CombatEventVisual::BubbleShatter { .. })),
        "{:?}",
        seen.events
    );
    // Plan WP11, re-baselined with that cause only: the shipped units' shots and deaths are the
    // effect system's, so either it or (without it) the legacy cards drew them.
    assert!(
        seen.peak_effects > 0 || seen.effects_spawned > 0,
        "the effects must have been spawned"
    );
}

/// Publishes `events` through the world's real queue and returns what was delivered of them.
fn deliver(harness: &mut Harness, events: &[CombatEventVisual]) -> Vec<CombatEventVisual> {
    harness.world_mut().pending_events.extend_from_slice(events);
    run_ticks(harness, 3);
    let session = harness.app.world().resource::<BattleSession>();
    assert_eq!(session.frames.pending_event_count(), 0, "the queue drains");
    harness
        .app
        .world()
        .resource::<Delivered>()
        .events
        .iter()
        .filter(|event| events.contains(event))
        .cloned()
        .collect()
}

#[test]
fn each_kind_of_event_is_judged_where_it_lands() {
    let mut harness = recording(skirmish());
    let seen = home(&harness);
    let fog = harness.simulated_position(mobile(&harness, ENEMY)[0]);
    let foe_tracer = |from: Vec2, to: Vec2| CombatEventVisual::HitscanTracer {
        from: [from.x, from.y, 0.5],
        to: [to.x, to.y, 0.5],
        owner: ENEMY,
        source: sim_types::EffectSource::default(),
        ends: None,
    };
    let foe_beam = |to: Vec2| CombatEventVisual::BeamVisual {
        from: [fog.x, fog.y, 0.5],
        to: [to.x, to.y, 0.5],
        is_lightning: false,
        owner: ENEMY,
        source: sim_types::EffectSource::default(),
        ends: None,
    };
    let foe_shatter = |at: Vec2| CombatEventVisual::BubbleShatter {
        pos: [at.x, at.y, 0.5],
        radius: 0.5,
        is_dome: false,
        owner: ENEMY,
        unit_type: UnitTypeId::default(),
    };
    let foe_slash = |at: Vec2| CombatEventVisual::MeleeSlashVisual {
        pos: [at.x, at.y, 0.5],
        angle_rad: 0.0,
        radius: 0.5,
        owner: ENEMY,
        source: sim_types::EffectSource::default(),
        ends: None,
    };
    let foe_shot = |from: Vec2, to: Vec2| CombatEventVisual::ProjectileVisual {
        pos: [from.x, from.y, 0.5],
        vel: [(to.x - from.x) * 2.0, (to.y - from.y) * 2.0, 0.0],
        owner: ENEMY,
        duration_secs: Some(0.5),
        source: sim_types::EffectSource::default(),
        ends: None,
        bend: None,
    };
    let own_tracer = CombatEventVisual::HitscanTracer {
        from: [seen.x, seen.y, 0.5],
        to: [fog.x, fog.y, 0.5],
        owner: LOCAL_PLAYER,
        source: sim_types::EffectSource::default(),
        ends: None,
    };
    let landing_in_sight = vec![
        foe_tracer(fog, seen),
        foe_beam(seen),
        foe_shatter(seen),
        foe_slash(seen),
        foe_shot(fog, seen),
        own_tracer,
    ];
    let landing_in_fog = vec![
        foe_tracer(seen, fog),
        foe_beam(fog),
        foe_shatter(fog),
        foe_slash(fog),
        foe_shot(seen, fog),
    ];
    let mut all = landing_in_fog;
    all.extend_from_slice(&landing_in_sight);
    assert_eq!(deliver(&mut harness, &all), landing_in_sight);
}

// --- Resource nodes (G-23) -------------------------------------------------------------------------

/// The mineral nearest home that the player cannot see, and every unseen mineral beside it.
///
/// Billboards of one mineral line overlap on screen, so a click cannot tell them apart, and
/// the tests exhaust a whole line. The first entry is the nearest.
fn unseen_mineral_line(harness: &Harness) -> Vec<ResourceNodeId> {
    let world = harness.world();
    let view = &model(harness).view;
    let origin = home(harness);
    let position =
        |node: &sim_map::ResourceNode| Vec2::new(node.pos.x.to_f32(), node.pos.y.to_f32());
    let unseen: Vec<(ResourceNodeId, Vec2)> = (0_u32..)
        .zip(world.map.resources())
        .filter(|(index, node)| {
            node.kind == ResourceKind::Mineral
                && view.visible_nodes.iter().all(|seen| seen.id.0 != *index)
        })
        .map(|(index, node)| (ResourceNodeId(index), position(node)))
        .collect();
    let (nearest, at) = *unseen
        .iter()
        .min_by(|a, b| a.1.distance(origin).total_cmp(&b.1.distance(origin)))
        .expect("the map has minerals beyond the start");
    let mut line = vec![nearest];
    line.extend(
        unseen
            .iter()
            .filter(|(id, position)| *id != nearest && position.distance(at) < MINERAL_LINE_REACH)
            .map(|(id, _)| *id),
    );
    line
}

/// Whether Bevy would draw the billboard of `node`.
fn billboard_drawn(harness: &mut Harness, node: ResourceNodeId) -> bool {
    let world = harness.app.world_mut();
    world
        .query::<(&MapObject, &InheritedVisibility)>()
        .iter(world)
        .find(|(object, _)| object.index() == node.0 as usize)
        .expect("every node has a billboard")
        .1
        .get()
}

fn billboard_position(harness: &Harness, node: ResourceNodeId) -> Vec3 {
    harness.app.world().resource::<MapPresentation>().objects[node.0 as usize].position
}

fn exhaust(harness: &mut Harness, nodes: &[ResourceNodeId]) {
    for node in nodes {
        harness.world_mut().map.resources_mut()[node.0 as usize].remaining = 0;
    }
    run_ticks(harness, 2);
}

/// Brings sight over `node` by standing a soldier beside it.
fn watch(harness: &mut Harness, node: ResourceNodeId) {
    let position = billboard_position(harness, node);
    let place = harness.open_ground(Vec2::new(position.x, position.z), 4.0);
    spawn_soldier(harness, LOCAL_PLAYER, place);
    run_ticks(harness, 2);
}

#[test]
fn a_node_exhausted_out_of_sight_stays_on_screen_until_seen() {
    let mut harness = skirmish();
    let line = unseen_mineral_line(&harness);
    exhaust(&mut harness, &line);
    assert!(
        billboard_drawn(&mut harness, line[0]),
        "the far node must look as it was last seen"
    );

    watch(&mut harness, line[0]);
    assert!(
        !billboard_drawn(&mut harness, line[0]),
        "now it has been seen"
    );
}

#[test]
fn a_hidden_exhausted_node_stays_pickable_and_the_worker_finds_out_on_arrival() {
    let mut harness = skirmish();
    let worker = mobile(&harness, LOCAL_PLAYER)[0];
    let line = unseen_mineral_line(&harness);
    let node = line[0];
    exhaust(&mut harness, &line);

    harness.look_at(home(&harness));
    harness.select(worker);
    assert_eq!(harness.selection().ids(), [worker]);
    let billboard = billboard_position(&harness, node);
    let node_at = Vec2::new(billboard.x, billboard.z);
    let start = harness.simulated_position(worker).distance(node_at);
    harness.look_at(node_at);
    let on_screen = harness.screen_position(billboard);
    harness.click(MouseButton::Right, on_screen);

    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    let UnitOrder::Harvest { target } = orders[0].order else {
        panic!(
            "the billboard on screen must take the order: {:?}",
            orders[0].order
        );
    };
    assert!(line.contains(&target), "{target:?} is not in {line:?}");

    // The admission of WP1 lets the order stand, so the worker goes and looks.
    run_ticks(&mut harness, 2);
    assert_eq!(
        harness.world().entities[&worker].order_queue.front(),
        Some(&UnitOrder::Harvest { target }),
        "the worker must not be redirected before it has seen the node"
    );
    assert!(billboard_drawn(&mut harness, target));
    run_until(&mut harness, "the worker sees the node", |harness| {
        !billboard_drawn(harness, target)
    });
    let walked_to = harness.simulated_position(worker).distance(node_at);
    assert!(
        walked_to < start - 4.0,
        "the worker walked from {start} to {walked_to}, and only then was the node known"
    );

    // A node seen empty offers nothing, whatever stands around it.
    // The re-laid line (plan `2026-11-20-resource-footprints` D-10) has fields 3 cells east of
    // the one the worker learns is empty from where it stops, beyond its sight; walk it to the
    // line's middle so it sees them all.
    let middle = line.iter().fold(Vec2::ZERO, |sum, node| {
        let at = billboard_position(&harness, *node);
        sum + Vec2::new(at.x, at.z)
    }) / line.len() as f32;
    let stand = harness.open_ground(middle, 4.0);
    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[worker],
        UnitOrder::Move {
            target: sim_position(stand),
        },
    );
    run_until(&mut harness, "the whole line is seen", |harness| {
        line.iter().all(|node| !billboard_drawn(harness, *node))
    });
    harness.look_at(node_at);
    let at_ground = harness.screen_position(billboard);
    harness.click(MouseButton::Right, at_ground);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(orders[0].order, UnitOrder::Move { .. }),
        "{:?}",
        orders[0].order
    );
}

#[test]
fn a_battle_reset_forgets_what_the_last_one_saw() {
    let mut harness = skirmish();
    let line = unseen_mineral_line(&harness);
    exhaust(&mut harness, &line);
    watch(&mut harness, line[0]);
    assert!(!billboard_drawn(&mut harness, line[0]));

    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .battle_reset_requested = true;
    harness.step(4);
    assert!(
        billboard_drawn(&mut harness, line[0]),
        "a new map, a new node"
    );
    // A new match starts unpaused (Phase 5 addendum A4), so its clock has run since the commit,
    // at most one tick for each of the four frames.
    assert!(harness.world().current_tick <= 4, "a new match's clock");
}

// --- The end of a match ------------------------------------------------------------------------

/// Destroys every structure of `owner`, which ends the match, and waits for the verdict.
fn lose(harness: &mut Harness) {
    for unit in harness.world_mut().entities.values_mut() {
        if unit.owner == LOCAL_PLAYER && unit.is_immobile {
            unit.hp = SimScalar::ZERO;
        }
    }
    run_until(harness, "the verdict shows", |harness| {
        harness
            .app
            .world()
            .resource::<ResultScreen>()
            .verdict()
            .is_some()
    });
    harness.step(2);
}

#[test]
fn a_defeat_shows_no_enemy() {
    let mut harness = skirmish();
    lose(&mut harness);
    for foe in mobile(&harness, ENEMY) {
        assert_nothing_of_it_is_drawn(&harness, foe);
    }
    run_ticks(&mut harness, 25);
    for foe in mobile(&harness, ENEMY) {
        assert_nothing_of_it_is_drawn(&harness, foe);
    }
}

#[test]
fn play_again_starts_with_a_fresh_memory_and_the_enemy_still_hidden() {
    let mut harness = skirmish();
    let line = unseen_mineral_line(&harness);
    exhaust(&mut harness, &line);
    watch(&mut harness, line[0]);
    assert!(!billboard_drawn(&mut harness, line[0]));
    let generation = {
        let session = harness.app.world().resource::<BattleSession>();
        session.commands.generation()
    };

    lose(&mut harness);
    // The window's buttons wait a second, in the harness's 40 ms frames, before they take input.
    harness.step(26);
    harness.play_again();
    harness.step(2);

    let session = harness.app.world().resource::<BattleSession>();
    assert_ne!(session.commands.generation(), generation, "a new session");
    assert!(
        billboard_drawn(&mut harness, line[0]),
        "a new map, a new node"
    );
    run_ticks(&mut harness, 2);
    assert!(billboard_drawn(&mut harness, line[0]));
    let fog = harness.app.world().resource::<BattleFog>();
    assert!(fog.node_present().iter().all(|present| *present));
    for foe in mobile(&harness, ENEMY) {
        assert_nothing_of_it_is_drawn(&harness, foe);
    }
}

// --- Attack reveal (plan 2026-11-23-vision-and-detection D-6, P-15) ------------------------------

/// Sets how many more ticks `foe`'s attacks reveal it to the local player.
fn reveal_to_viewer(harness: &mut Harness, foe: EntityId, ticks: u16) {
    let slot = LOCAL_PLAYER.slot().expect("the viewer is seated");
    harness
        .world_mut()
        .entities
        .get_mut(&foe)
        .expect("the foe exists")
        .attack_reveal_ticks[slot] = ticks;
}

#[test]
fn an_attack_revealed_enemy_is_drawn_and_pickable_in_fog() {
    let mut harness = skirmish();
    let place = home(&harness) + Vec2::new(OUT_OF_SIGHT, 0.0);
    let foe = spawn_soldier(&mut harness, ENEMY, place);
    assert_nothing_of_it_is_drawn(&harness, foe);

    reveal_to_viewer(&mut harness, foe, 1_000);
    run_ticks(&mut harness, 2);
    assert!(model(&harness).view.attack_revealed.contains(&foe));
    assert!(
        drawn(&harness, foe),
        "an attack-revealed enemy is drawn in fog"
    );
    let at = harness.simulated_position(foe);
    harness.look_at(at);
    harness.select(foe);
    assert_eq!(harness.selection().inspected(), Some(foe), "and pickable");

    reveal_to_viewer(&mut harness, foe, 0);
    run_ticks(&mut harness, 2);
    assert!(!model(&harness).view.attack_revealed.contains(&foe));
    assert_nothing_of_it_is_drawn(&harness, foe);
    assert_eq!(
        harness.selection().inspected(),
        None,
        "hidden again once the list drops it"
    );
}

#[test]
fn an_attack_revealed_cloaked_enemy_still_needs_detection() {
    let mut harness = skirmish();
    let place = home(&harness) + Vec2::new(OUT_OF_SIGHT, 0.0);
    let foe = spawn_soldier(&mut harness, ENEMY, place);
    harness
        .world_mut()
        .entities
        .get_mut(&foe)
        .expect("the foe exists")
        .is_cloaked = true;
    reveal_to_viewer(&mut harness, foe, 1_000);
    run_ticks(&mut harness, 2);
    assert!(model(&harness).view.attack_revealed.contains(&foe));
    assert!(!model(&harness).view.revealed.contains(&foe));
    let at = harness.simulated_position(foe);
    harness.look_at(at);
    harness.select(foe);
    assert_eq!(
        harness.selection().inspected(),
        None,
        "an undetected cloaked unit is never picked"
    );
}

// --- No allocation on the per-frame path (charter 3.3) -------------------------------------------

#[test]
fn the_fog_rewrites_only_on_a_tick_and_reuses_its_buffers() {
    let mut harness = skirmish();
    // A detected unit, so the list of revealed units is refilled on every tick too.
    let (hidden, _) = stage_concealed(&mut harness, Watcher::EnemyRevealed, Concealment::Burrowed);
    assert!(model(&harness).view.revealed.contains(&hidden));
    let fog = |harness: &Harness| {
        let fog = harness.app.world().resource::<BattleFog>();
        (fog.buffers(), fog.refills())
    };
    run_ticks(&mut harness, 5);
    let (warmed, refills) = fog(&harness);

    harness.step(100);
    assert_eq!(
        fog(&harness),
        (warmed, refills),
        "a paused frame writes nothing"
    );

    run_ticks(&mut harness, 100);
    let (buffers, ticking) = fog(&harness);
    assert_eq!(buffers, warmed, "a tick reuses every buffer");
    assert_eq!(ticking, refills + 100, "one refill for each tick");
}

// --- The Sandbox profile must not move -------------------------------------------------------------

#[test]
fn the_sandbox_profile_still_draws_everything() {
    let mut harness = recording(sandbox_skirmish());
    assert!(harness.app.world().get_resource::<BattleFog>().is_none());
    for foe in mobile(&harness, ENEMY) {
        assert!(drawn(&harness, foe), "the developer view shows every unit");
    }

    let foe = mobile(&harness, ENEMY)[0];
    let at = harness.simulated_position(foe);
    harness.look_at(at);
    harness.select(foe);
    assert_eq!(harness.selection().inspected(), Some(foe));

    let far = harness.open_ground(at, 5.0);
    fight_at(&mut harness, far);
    assert!(
        !delivered(&harness).events.is_empty(),
        "combat anywhere is delivered"
    );

    let node = ResourceNodeId(
        harness
            .world()
            .map
            .resources()
            .iter()
            .rposition(|node| node.kind == ResourceKind::Mineral)
            .and_then(|index| u32::try_from(index).ok())
            .expect("the map has minerals"),
    );
    assert!(billboard_drawn(&mut harness, node));
    exhaust(&mut harness, &[node]);
    assert!(
        !billboard_drawn(&mut harness, node),
        "the developer view shows the truth, wherever it is"
    );
}

// --- Named status looks (plan `2026-11-17-effect-snapshot-identity` WP5, D-5) -----------------

/// A mobile ground unit type nothing on the field uses, given (in the test world's catalog
/// only) copies of every ability a shipped block names a `Missile` look for, unarmed so it
/// fights nothing; returns it and the first copied ability's index. Found by data (C5).
fn missile_caster(harness: &mut Harness) -> (UnitTypeId, u8) {
    let catalog = harness.app.world().resource::<EffectCatalog>();
    let missile = |look: &str| {
        catalog
            .effect_id(look)
            .and_then(|id| catalog.effect(id))
            .is_some_and(|effect| {
                effect.event == client::effects::catalog::schema::EventKind::Missile
            })
    };
    let world = harness.world();
    let copied: Vec<sim_types::AbilitySpec> = world
        .catalog
        .archetypes()
        .flat_map(|arch| {
            arch.effects
                .abilities
                .iter()
                .filter(|(_, look)| missile(look))
                .filter_map(|(name, _)| arch.abilities.iter().find(|spec| spec.name == *name))
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!copied.is_empty(), "a shipped block names a missile look");
    let id = world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.modes.is_empty()
                && arch.abilities.is_empty()
                && !arch.is_detector()
                && !world
                    .entities
                    .values()
                    .any(|unit| unit.unit_type_id == arch.unit_type_id)
        })
        .map(|arch| arch.unit_type_id)
        .next()
        .expect("the catalog ships an unused mobile ground unit");
    let archetype = harness
        .world_mut()
        .catalog
        .get_mut(id)
        .expect("invariant: the type was just found in this catalog");
    archetype.max_energy = SimScalar::from_num(1000);
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    let first = u8::try_from(archetype.abilities.len()).expect("a few abilities");
    archetype.abilities.extend(copied);
    (id, first)
}

/// Spawns a unit of `kind` for `owner` at `place` that stands where it is put, full of energy.
fn spawn_still(harness: &mut Harness, kind: UnitTypeId, owner: PlayerId, place: Vec2) -> EntityId {
    let world = harness.world_mut();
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

/// The catalog statuses the presented frame publishes on unit `id` that the vocabulary names a
/// look for.
fn named_statuses_on(harness: &Harness, id: EntityId) -> Vec<sim_types::StatusId> {
    let world = harness.app.world();
    let tables = world.resource::<client::effects::catalog::UnitEffectTables>();
    world
        .resource::<BattleSession>()
        .frames
        .presented_statuses()
        .iter()
        .filter(|view| view.entity == id && tables.named_status(view.status).is_some())
        .map(|view| view.status)
        .collect()
}

/// The named status looks held on unit `id`'s bubble.
fn named_looks_on(harness: &Harness, id: EntityId) -> usize {
    harness
        .app
        .world()
        .get::<StanceTrack>(bubble(harness, id))
        .map_or(0, |track| track.named.iter().flatten().count())
}

/// D-5: a status's named look follows the bubble's fog rule. An enemy the viewer sees bears
/// its Fungal-Growth-like status's look; cloaked while it bears it, it is revealed by the
/// status (`reveal`, the game's `SuppressCloak`) and still bears it; out of the viewer's sight
/// it shows no look although the status is still published. The look and the status are found
/// by data: the vocabulary's `status_by_name` and the abilities the shipped blocks name a
/// missile look for.
#[test]
fn a_named_status_look_shows_only_on_a_unit_the_viewer_sees() {
    let mut harness = skirmish();
    let own = mobile(&harness, LOCAL_PLAYER);
    submit(&mut harness, LOCAL_PLAYER, &own, UnitOrder::HoldPosition);
    let (kind, ability) = missile_caster(&mut harness);
    let target = harness.open_ground(home(&harness), 5.0);
    let victim = spawn_still(&mut harness, kind, ENEMY, target);
    let beside = harness.open_ground(target, 3.0);
    let caster = spawn_still(&mut harness, kind, LOCAL_PLAYER, beside);
    run_ticks(&mut harness, 2);
    harness
        .world_mut()
        .entities
        .get_mut(&caster)
        .expect("the caster stands")
        .issue_order(
            UnitOrder::CastAbility {
                ability_index: ability,
                target_pos: Some(sim_position(target)),
                target_entity: None,
            },
            false,
        )
        .expect("the cast is admitted");
    harness.look_at(target);
    run_until(&mut harness, "the victim bears a named status", |harness| {
        !named_statuses_on(harness, victim).is_empty()
    });
    run_ticks(&mut harness, 1);
    assert!(
        drawn(&harness, victim),
        "the control: the victim is in sight"
    );
    assert_eq!(
        named_looks_on(&harness, victim),
        named_statuses_on(&harness, victim).len(),
        "a seen victim bears its named status's look"
    );
    assert!(named_looks_on(&harness, victim) > 0);

    // Cloaked while it bears the status: the status reveals it, so it is drawn and keeps the look.
    harness
        .world_mut()
        .entities
        .get_mut(&victim)
        .expect("it stands")
        .is_cloaked = true;
    run_ticks(&mut harness, 2);
    assert_ne!(
        named_statuses_on(&harness, victim).len(),
        0,
        "it still bears it"
    );
    assert_eq!(
        harness.published_concealment(victim),
        Concealment::None,
        "the status reveals the cloaked victim"
    );
    assert!(drawn(&harness, victim));
    assert!(
        named_looks_on(&harness, victim) > 0,
        "a revealed victim keeps its look"
    );

    // Out of the viewer's sight while the status lasts: no look at all.
    let far = harness.open_ground(home(&harness), 2.0 * OUT_OF_SIGHT);
    let unit = harness
        .world_mut()
        .entities
        .get_mut(&victim)
        .expect("it stands");
    unit.position = sim_position(far);
    run_ticks(&mut harness, 2);
    assert!(
        !named_statuses_on(&harness, victim).is_empty(),
        "the staging must still publish the status under test"
    );
    assert!(!drawn(&harness, victim), "the victim is out of sight");
    assert_eq!(
        named_looks_on(&harness, victim),
        0,
        "an unseen enemy shows no named status look"
    );
}

// --- Gatherers inside their extractor (plan 2026-11-24-hidden-harvesters P-10) ----------------

/// Places a completed extractor that hides its harvesters, of the local player, over the gas
/// node nearest home, and returns that node.
fn local_extractor(harness: &mut Harness) -> ResourceNodeId {
    let extractor = harness
        .world()
        .catalog
        .archetypes()
        .find(|a| a.capabilities.is_gas_extractor && a.capabilities.hides_harvesters)
        .expect("the catalog ships an extractor that hides its harvesters")
        .unit_type_id;
    let at = sim_position(home(harness));
    let mut gas: Vec<(SimScalar, usize, (u32, u32))> = harness
        .world()
        .map
        .resources()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == ResourceKind::Gas)
        .map(|(index, node)| (node.pos.distance_sq(at), index, node.cell))
        .collect();
    gas.sort_unstable();
    for (_, index, cell) in gas {
        if harness
            .world_mut()
            .spawn_structure(extractor, LOCAL_PLAYER, cell.0 - 1, cell.1 - 1)
            .is_ok()
        {
            run_ticks(harness, 2);
            return ResourceNodeId(u32::try_from(index).expect("few nodes"));
        }
    }
    panic!("no gas node near home takes an extractor");
}

/// The local player's harvesters, ordered by ID.
fn local_workers(harness: &Harness) -> Vec<EntityId> {
    harness
        .world()
        .entities
        .values()
        .filter(|unit| {
            unit.owner == LOCAL_PLAYER
                && harness
                    .world()
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|a| a.capabilities.harvester.is_some())
        })
        .map(|unit| unit.id)
        .collect()
}

fn housed(harness: &Harness, id: EntityId) -> bool {
    harness.world().entities[&id].is_housed()
}

/// P-10: a gas worker inside its extractor is not drawn, ringed, picked or box-selected; it
/// leaves the selection and stays in its control group; a recall while it is inside selects the
/// others, and an order then does not name it. Each claim has its control: the same gestures
/// reach it once it is out.
#[test]
fn a_worker_inside_its_extractor_is_not_drawn_picked_selected_or_ordered() {
    a_worker_inside_its_extractor_is_hidden(skirmish());
}

/// B-357: the same claims under the developer profile, which has no fog. A housed unit is hidden
/// for every viewer, with or without fog (plan `2026-11-24-hidden-harvesters` D-10, Amendment 2).
#[test]
fn a_worker_inside_its_extractor_is_hidden_under_the_sandbox_profile_too() {
    let harness = sandbox_skirmish();
    assert!(
        harness.app.world().get_resource::<BattleFog>().is_none(),
        "the sandbox runs without fog"
    );
    a_worker_inside_its_extractor_is_hidden(harness);
}

/// The P-10 claims, on a booted `harness` of either profile.
fn a_worker_inside_its_extractor_is_hidden(mut harness: Harness) {
    let node = local_extractor(&mut harness);
    let [gas, other, ..] = local_workers(&harness)[..] else {
        panic!("the skirmish gives the player workers");
    };
    harness.look_at(harness.simulated_position(gas));
    harness.select(gas);
    harness.with_key_held(KeyCode::ShiftLeft, |harness| {
        let position = harness.unit_on_screen(other);
        harness.click(MouseButton::Left, position);
    });
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(KeyCode::Digit1);
    });
    let mut both = vec![gas, other];
    both.sort_unstable();
    assert_eq!(harness.selection().group(0), both);
    let render = bubble(&harness, gas);

    submit(
        &mut harness,
        LOCAL_PLAYER,
        &[gas],
        UnitOrder::Harvest { target: node },
    );
    run_until(&mut harness, "the worker goes inside", |harness| {
        housed(harness, gas)
    });
    harness.step(1);
    assert!(housed(&harness, gas), "paused inside");
    assert_eq!(bubble(&harness, gas), render, "the render entity stays");
    assert_nothing_of_it_is_drawn(&harness, gas);
    assert!(!harness.draws_selected(gas), "no ring or health bar");
    assert_eq!(harness.selection().ids(), [other], "it left the selection");
    assert_eq!(harness.selection().group(0), both, "the group keeps it");

    // A click and a box over it select it not.
    let place = harness.simulated_position(gas);
    harness.look_at(place);
    let on_it = harness.unit_on_screen(gas);
    harness.click(MouseButton::Left, on_it);
    assert!(
        !harness.selection().ids().contains(&gas),
        "picked through a click"
    );
    let corner = harness.ground_on_screen(place - Vec2::splat(1.5));
    let across = harness.ground_on_screen(place + Vec2::splat(1.5));
    harness.drag(corner, across);
    assert!(!harness.selection().ids().contains(&gas), "picked by a box");

    // A recall selects the others, and an order then reaches only them.
    harness.tap_key(KeyCode::Digit1);
    assert_eq!(harness.selection().ids(), [other], "the recall drops it");
    let ground = harness.ground_on_screen(harness.open_ground(place, 6.0));
    harness.click(MouseButton::Right, ground);
    let orders = pending(&harness);
    assert!(!orders.is_empty(), "status: {}", harness.status());
    for order in &orders {
        assert!(!order.entities.contains(&gas), "{order:?}");
    }

    // Out again at the take: drawn, the same render entity, and the group selects it.
    run_until(&mut harness, "the worker comes out", |harness| {
        !housed(harness, gas)
    });
    harness.step(1);
    assert_eq!(
        bubble(&harness, gas),
        render,
        "one render entity through the gas cycle"
    );
    assert!(drawn(&harness, gas), "the control: drawn once out");
    harness.tap_key(KeyCode::Digit1);
    assert_eq!(
        harness.selection().ids(),
        both,
        "the control: the recall selects it again"
    );
}

// --- Attack snapshots (plan 2026-11-24-attacker-snapshot D-5, P-13 to P-15) ----------------------

/// The pooled snapshot entities the camera would draw, with their transforms.
fn drawn_snapshots(harness: &mut Harness) -> Vec<(Entity, Vec3)> {
    let world = harness.app.world_mut();
    world
        .query_filtered::<(Entity, &GlobalTransform, &InheritedVisibility), With<AttackSnapshotBubble>>()
        .iter(world)
        .filter(|(_, _, visible)| visible.get())
        .map(|(entity, transform, _)| (entity, transform.translation()))
        .collect()
}

/// Stages the fight and runs until the local view lists the attacker's snapshot, then a frame so
/// the pool draws it.
fn struck_unseen(harness: &mut Harness) -> SnapshotStage {
    let staged = stage(harness.world_mut());
    run_until(harness, "the attacker leaves a snapshot", |harness| {
        model(harness)
            .view
            .attack_snapshots
            .iter()
            .any(|entry| entry.entity == staged.attacker)
    });
    harness.step(1);
    staged
}

/// P-13: under the `Player` profile, an unseen attacker's strike draws exactly one snapshot
/// bubble where it stood, with the catalog's snapshot look, and nothing of the live attacker.
#[test]
fn an_unseen_attacker_is_drawn_as_one_snapshot_with_the_snapshot_look() {
    let mut harness = skirmish();
    let staged = struck_unseen(&mut harness);
    assert_nothing_of_it_is_drawn(&harness, staged.attacker);
    let view = &model(&harness).view;
    let [entry] = view.attack_snapshots.as_slice() else {
        panic!("one snapshot: {:?}", view.attack_snapshots);
    };
    let (x, y) = (entry.bubble.world_pos[0], entry.bubble.world_pos[1]);
    let drawn = drawn_snapshots(&mut harness);
    let [(entity, at)] = drawn.as_slice() else {
        panic!("one snapshot bubble drawn: {drawn:?}");
    };
    assert!(
        (at.x - x).abs() < 1e-4 && (at.z - y).abs() < 1e-4,
        "drawn where it stood: {at:?} for ({x}, {y})"
    );
    assert!(
        Vec2::new(x, y).distance(staged.high) < 1.0,
        "on the high ground"
    );
    let world = harness.app.world();
    let look = world
        .resource::<EffectCatalog>()
        .snapshot_look()
        .expect("the shipped catalog names a snapshot look");
    let handle = &world
        .get::<MeshMaterial3d<BubbleDomeMaterial>>(*entity)
        .expect("a snapshot bubble has a material")
        .0;
    let shell = world
        .resource::<Assets<BubbleDomeMaterial>>()
        .get(handle)
        .expect("its material exists")
        .shell;
    assert_eq!(shell.tint, look.tint, "the look's tint");
    assert_eq!(shell.shape.y, look.veil, "the look's veil");
    assert_eq!(shell.driven.y, look.matte, "the look's matte");
    assert_eq!(shell.driven.z, look.shadow, "the look's shadow");
    assert!(
        world.get::<LiveBattleBubble>(*entity).is_none(),
        "never a unit"
    );
    assert_only_glass_shadow(world, *entity);
}

/// P-14: a left click on the snapshot selects nothing, and a right click on it with the local
/// soldier selected issues a point order, never an attack on the attacker.
#[test]
fn a_snapshot_is_never_picked_or_targeted() {
    let mut harness = skirmish();
    let staged = struck_unseen(&mut harness);
    harness.look_at(staged.high);
    let (_, at) = drawn_snapshots(&mut harness)[0];
    let on_screen = harness.screen_position(at);
    harness.click(MouseButton::Left, on_screen);
    assert_eq!(harness.selection().ids(), [], "nothing selected");
    assert_eq!(harness.selection().inspected(), None, "nothing inspected");

    harness.look_at((staged.high + staged.low) * 0.5);
    harness.select(staged.victim);
    assert_eq!(harness.selection().ids(), [staged.victim]);
    let (_, at) = drawn_snapshots(&mut harness)[0];
    let on_screen = harness.screen_position(at);
    harness.click(MouseButton::Right, on_screen);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(
            orders[0].order,
            UnitOrder::Move { .. } | UnitOrder::AttackMove { .. }
        ),
        "a click on a snapshot is a click on the ground: {:?}",
        orders[0].order
    );
}

/// P-15: on the frame the view stops listing the snapshot, its pooled bubble is hidden.
#[test]
fn a_snapshot_is_hidden_on_the_frame_the_view_drops_it() {
    let mut harness = skirmish();
    let staged = struck_unseen(&mut harness);
    let pooled: Vec<Entity> = harness
        .app
        .world()
        .resource::<AttackSnapshotPool>()
        .entities()
        .collect();
    assert_eq!(pooled.len(), 1, "one pooled bubble");
    // A local air unit with shipped media above the attacker shows it, which drops its image.
    let registry = harness
        .app
        .world()
        .resource::<client::bubble_shader::FlipbookRegistry>();
    let flyer = harness
        .world()
        .catalog
        .archetypes()
        .filter(|arch| registry.get_meta(arch.unit_type_id).is_some())
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .map(|arch| arch.unit_type_id)
        .expect("the catalog ships an air unit with media");
    harness
        .world_mut()
        .spawn_unit(
            flyer,
            LOCAL_PLAYER,
            sim_position(staged.high + Vec2::new(0.0, 1.0)),
        )
        .expect("the air is open");
    run_until(&mut harness, "the view drops the snapshot", |harness| {
        model(harness).view.attack_snapshots.is_empty()
    });
    assert_eq!(
        *harness.app.world().get::<Visibility>(pooled[0]).unwrap(),
        Visibility::Hidden,
        "hidden on the frame the list lost it"
    );
    assert!(drawn_snapshots(&mut harness).is_empty(), "nothing drawn");
}

// --- Launch and spell images (plan 2026-11-27-launch-and-spell-visibility V-23, V-24) ----------

/// The pooled snapshot entities, drawn or hidden.
fn pooled_snapshots(harness: &Harness) -> usize {
    harness
        .app
        .world()
        .resource::<AttackSnapshotPool>()
        .entities()
        .count()
}

/// Life and shields of `id`.
fn vitals_of(harness: &Harness, id: EntityId) -> Option<(SimScalar, SimScalar)> {
    harness
        .world()
        .entities
        .get(&id)
        .map(|unit| (unit.hp, unit.shields))
}

/// Asserts that `harness` draws exactly one image, the view's only entry, through the snapshot
/// pool and nothing else: a pooled bubble where the entry stands, never a unit, with no ring or
/// bar, and nothing of the live unit `attacker`.
fn assert_one_pooled_image(harness: &mut Harness, attacker: EntityId) {
    assert_nothing_of_it_is_drawn(harness, attacker);
    let view = &model(harness).view;
    let [entry] = view.attack_snapshots.as_slice() else {
        panic!("one image: {:?}", view.attack_snapshots);
    };
    assert_eq!(entry.entity, attacker);
    let (x, y) = (entry.bubble.world_pos[0], entry.bubble.world_pos[1]);
    let drawn = drawn_snapshots(harness);
    let [(entity, at)] = drawn.as_slice() else {
        panic!("one image drawn: {drawn:?}");
    };
    assert!(
        (at.x - x).abs() < 1e-4 && (at.z - y).abs() < 1e-4,
        "drawn where it stood: {at:?} for ({x}, {y})"
    );
    assert_eq!(
        pooled_snapshots(harness),
        1,
        "the pool's entities are the view's list"
    );
    let world = harness.app.world();
    assert!(
        world.get::<LiveBattleBubble>(*entity).is_none(),
        "never a unit"
    );
    assert_only_glass_shadow(world, *entity);
}

/// Stages the missile soldier and runs until its release lists it to the local player, then a
/// frame so the pool draws it; the missile is still in flight. Returns the stage.
fn launched_unseen(harness: &mut Harness) -> SnapshotStage {
    let staged = stage_missile(harness.world_mut());
    let untouched = vitals_of(harness, staged.victim);
    run_until(harness, "the release lists its attacker", |harness| {
        model(harness)
            .view
            .attack_snapshots
            .iter()
            .any(|entry| entry.entity == staged.attacker)
    });
    assert!(
        harness
            .world()
            .projectiles
            .iter()
            .any(|missile| missile.attacker_id == Some(staged.attacker)),
        "premise: listed while its missile flies"
    );
    harness.step(1);
    assert_eq!(
        vitals_of(harness, staged.victim),
        untouched,
        "premise: the missile has not landed, so no hit has flashed"
    );
    staged
}

/// V-23: under the `Player` profile, a missile's release from where the local player does not
/// see its attacker draws one snapshot bubble before the missile lands, through the snapshot
/// pool: no other entity kind, and nothing of the live attacker.
#[test]
fn a_launch_image_is_drawn_by_the_pool_before_its_missile_lands() {
    let mut harness = skirmish();
    let staged = launched_unseen(&mut harness);
    assert_one_pooled_image(&mut harness, staged.attacker);
    let (_, at) = drawn_snapshots(&mut harness)[0];
    assert!(
        Vec2::new(at.x, at.z).distance(staged.high) < 1.0,
        "on the high ground"
    );
}

/// V-23: a storm cast from a cliff the local player does not see draws its caster as one
/// snapshot bubble through the same pool.
#[test]
fn a_spell_casters_image_is_drawn_by_the_pool() {
    let mut harness = skirmish();
    let staged = stage_caster(harness.world_mut());
    run_ticks(&mut harness, 2);
    let full = vitals_of(&harness, staged.victim);
    cast_storm(harness.world_mut(), &staged);
    assert_ne!(
        vitals_of(&harness, staged.victim),
        full,
        "premise: the storm struck"
    );
    run_until(&mut harness, "the storm lists its caster", |harness| {
        model(harness)
            .view
            .attack_snapshots
            .iter()
            .any(|entry| entry.entity == staged.attacker)
    });
    harness.step(1);
    assert_one_pooled_image(&mut harness, staged.attacker);
}

/// V-24: a left click on a launch image selects nothing, and a right click on it with the local
/// soldier selected issues a point order, never an attack on the attacker.
#[test]
fn a_launch_image_is_never_picked_or_targeted() {
    let mut harness = skirmish();
    let staged = launched_unseen(&mut harness);
    harness.look_at(staged.high);
    let (_, at) = drawn_snapshots(&mut harness)[0];
    let on_screen = harness.screen_position(at);
    harness.click(MouseButton::Left, on_screen);
    assert_eq!(harness.selection().ids(), [], "nothing selected");
    assert_eq!(harness.selection().inspected(), None, "nothing inspected");

    harness.look_at((staged.high + staged.low) * 0.5);
    harness.select(staged.victim);
    assert_eq!(harness.selection().ids(), [staged.victim]);
    let (_, at) = drawn_snapshots(&mut harness)[0];
    let on_screen = harness.screen_position(at);
    harness.click(MouseButton::Right, on_screen);
    let orders = pending(&harness);
    assert_eq!(orders.len(), 1, "status: {}", harness.status());
    assert!(
        matches!(
            orders[0].order,
            UnitOrder::Move { .. } | UnitOrder::AttackMove { .. }
        ),
        "a click on an image is a click on the ground: {:?}",
        orders[0].order
    );
}

// --- Remembered structures (plan 2026-12-01-minimap Amendment 1, M-13) --------------------------

/// The enemy's start structure and its map centre.
fn enemy_start_structure(harness: &Harness) -> (EntityId, Vec2) {
    let world = harness.world();
    let id = world
        .map
        .structures()
        .keys()
        .copied()
        .find(|id| {
            world
                .entities
                .get(id)
                .is_some_and(|unit| unit.owner == ENEMY)
        })
        .expect("the enemy starts with a structure");
    (id, harness.simulated_position(id))
}

/// Shows the enemy's start structure to a local scout, which then dies: the view remembers it.
fn remember_enemy_base(harness: &mut Harness) -> (EntityId, Vec2) {
    let (structure, at) = enemy_start_structure(harness);
    let spot = harness.open_ground(at, 5.0);
    let scout = spawn_soldier(harness, LOCAL_PLAYER, spot);
    run_ticks(harness, 2);
    harness
        .world_mut()
        .entities
        .get_mut(&scout)
        .expect("the scout lives")
        .hp = SimScalar::ZERO;
    run_until(harness, "the view remembers the structure", |harness| {
        model(harness)
            .view
            .remembered_structures
            .iter()
            .any(|entry| entry.entity == structure)
    });
    harness.step(1);
    (structure, at)
}

/// M-13: a remembered structure draws one pooled image, never a unit; a left click on it selects
/// nothing, a right click with a local unit selected issues the ground order, and it is hidden on
/// the frame the view stops listing it.
#[test]
fn a_remembered_structure_is_drawn_as_one_pooled_image_and_never_picked() {
    let mut harness = skirmish();
    let (structure, at) = remember_enemy_base(&mut harness);
    assert_nothing_of_it_is_drawn(&harness, structure);
    let drawn = drawn_snapshots(&mut harness);
    let [(entity, where_drawn)] = drawn.as_slice() else {
        panic!("one image drawn: {drawn:?}");
    };
    assert!(Vec2::new(where_drawn.x, where_drawn.z).distance(at) < 1e-3);
    let world = harness.app.world();
    assert!(world.get::<AttackSnapshotBubble>(*entity).is_some());
    assert!(
        world.get::<LiveBattleBubble>(*entity).is_none(),
        "never a unit"
    );
    let entity = *entity;
    // A left click on it selects nothing.
    harness.look_at(at);
    let on_screen = harness.screen_position(Vec3::new(at.x, where_drawn.y, at.y));
    harness.click(MouseButton::Left, on_screen);
    assert_eq!(harness.selection().ids(), [], "nothing selected");
    assert_eq!(harness.selection().inspected(), None, "nothing inspected");
    // A right click on it with a local unit selected is a ground order.
    let worker = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .map(|unit| unit.id)
        .expect("a local unit");
    harness
        .app
        .world_mut()
        .resource_mut::<client::battle_selection::BattleSelection>()
        .select_only(worker);
    harness.step(1);
    harness.click(MouseButton::Right, on_screen);
    let orders = pending(&harness);
    assert!(
        matches!(
            orders.last().map(|order| &order.order),
            Some(UnitOrder::Move { .. })
        ),
        "a click on the image is a click on the ground: {orders:?}"
    );
    // The spot seen again: hidden on the frame the view drops it.
    let spot = harness.open_ground(at, 5.0);
    spawn_soldier(&mut harness, LOCAL_PLAYER, spot);
    run_until(&mut harness, "the view drops the image", |harness| {
        model(harness).view.remembered_structures.is_empty()
    });
    assert_eq!(
        harness.app.world().get::<Visibility>(entity),
        Some(&Visibility::Hidden),
        "hidden on the frame the list lost it"
    );
}

/// M-13: with an attack snapshot and a remembered structure listed together, each pooled entity
/// shows its own image, and a frame on which neither changed changes neither.
#[test]
fn an_attack_snapshot_and_a_remembered_structure_share_the_pool() {
    let mut harness = skirmish();
    let (structure, _) = remember_enemy_base(&mut harness);
    let staged = struck_unseen(&mut harness);
    let view = &model(&harness).view;
    assert!(view
        .attack_snapshots
        .iter()
        .any(|e| e.entity == staged.attacker));
    assert!(view
        .remembered_structures
        .iter()
        .any(|e| e.entity == structure));
    let shown = |harness: &mut Harness| {
        let world = harness.app.world_mut();
        let mut images: Vec<(EntityId, [f32; 3])> = world
            .query_filtered::<(&BubbleInstance, &Visibility), With<AttackSnapshotBubble>>()
            .iter(world)
            .filter(|(_, visibility)| **visibility != Visibility::Hidden)
            .map(|(bubble, _)| (bubble.0.entity_id, bubble.0.world_pos))
            .collect();
        images.sort_by_key(|(id, _)| *id);
        images
    };
    let before = shown(&mut harness);
    let ids: Vec<EntityId> = before.iter().map(|(id, _)| *id).collect();
    assert!(
        ids.contains(&staged.attacker) && ids.contains(&structure),
        "each image on its own entity: {ids:?}"
    );
    assert_eq!(
        pooled_snapshots(&harness),
        before.len(),
        "one entity per image"
    );
    harness.step(3);
    assert_eq!(shown(&mut harness), before, "a held frame changes nothing");
}

// --- Fog of war on snapshots and billboards (plan 2026-12-02-fog-of-war-presentation WP2) -------

/// The fog's level of the cell under map point `at` in the HUD's view, as a share of the visible
/// level.
fn level_share_at(harness: &Harness, at: Vec2) -> f32 {
    use client::fog_of_war::look::FogOfWarLook;

    let view = &model(harness).view;
    let (x, y) = harness
        .world()
        .map
        .world_to_cell(sim_position(at))
        .expect("the point is on the map");
    let state = view.visibility[y as usize * view.map_width as usize + x as usize];
    let levels = harness.app.world().resource::<FogOfWarLook>().levels();
    f32::from(levels.of(state)) / f32::from(levels.visible)
}

/// The ground point a click at window position `on_screen` lands on, on the level plane at
/// `altitude` (world units): where the camera's ray through that pixel meets it.
fn ground_behind(harness: &mut Harness, on_screen: Vec2, altitude: f32) -> Vec2 {
    let ray = harness.pixel_ray(on_screen);
    let distance = ray
        .intersect_plane(Vec3::new(0.0, altitude, 0.0), InfinitePlane3d::new(Vec3::Y))
        .expect("the camera looks down onto the ground");
    let point = ray.get_point(distance);
    Vec2::new(point.x, point.z)
}

/// Q0167 (a), fog plan `2026-12-02-fog-of-war-presentation` WP4: an attack-move and a right
/// click aimed at the middle of a remembered structure's image pass through it to the ground
/// underneath. Each is a point order at the ground the cursor's ray meets behind the image,
/// never an order on the structure, and nothing is selected.
#[test]
fn an_order_aimed_at_a_remembered_image_reaches_the_ground_underneath() {
    let mut harness = skirmish();
    let (structure, at) = remember_enemy_base(&mut harness);
    let worker = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .map(|unit| unit.id)
        .expect("a local unit");
    harness
        .app
        .world_mut()
        .resource_mut::<client::battle_selection::BattleSelection>()
        .select_only(worker);
    harness.look_at(at);
    let drawn = drawn_snapshots(&mut harness);
    let [(image, where_drawn)] = drawn.as_slice() else {
        panic!("one image drawn: {drawn:?}");
    };
    // A dome stands on the ground at its translation, its radius its scale: half its height
    // above its centre is a pixel the image covers, above the ground.
    let radius = harness
        .app
        .world()
        .get::<BubbleInstance>(*image)
        .expect("a snapshot bubble carries its instance")
        .0
        .radius;
    let on_screen = harness.screen_position(Vec3::new(at.x, where_drawn.y + 0.5 * radius, at.y));
    let altitude = harness
        .world()
        .map
        .terrain_altitude_scalar(sim_position(at))
        .to_f32();
    let ground = ground_behind(&mut harness, on_screen, altitude);
    assert!(
        ground.distance(at) > 1e-2,
        "premise: the pixel shows the image, not the ground at its centre"
    );

    *harness
        .app
        .world_mut()
        .resource_mut::<client::battle_input::command_mode::CommandMode>() =
        client::battle_input::command_mode::CommandMode::AttackMove;
    harness.step(1);
    harness.click(MouseButton::Left, on_screen);
    let orders = pending(&harness);
    let Some(UnitOrder::AttackMove { target }) = orders.last().map(|order| order.order.clone())
    else {
        panic!("an attack-move on the image is an attack-move to the ground: {orders:?}");
    };
    let target = Vec2::new(target.x.to_f32(), target.y.to_f32());
    assert!(
        target.distance(ground) < 0.5,
        "attack-move reaches {target}, not the ground {ground} under the cursor"
    );

    harness.click(MouseButton::Right, on_screen);
    let orders = pending(&harness);
    let Some(UnitOrder::Move { target }) = orders.last().map(|order| order.order.clone()) else {
        panic!("a right click on the image is a move to the ground: {orders:?}");
    };
    let target = Vec2::new(target.x.to_f32(), target.y.to_f32());
    assert!(
        target.distance(ground) < 0.5,
        "the move reaches {target}, not the ground {ground} under the cursor"
    );
    assert!(
        orders.iter().all(|order| !matches!(
            order.order,
            UnitOrder::AttackTarget { target, .. } if target == structure
        )),
        "no order names the remembered structure: {orders:?}"
    );
    assert_eq!(harness.selection().ids(), [worker], "the selection stays");
}

/// D-5 (B-278): a remembered structure's image is opaque (no veil) and its shell carries the
/// fog darkening of its cell, `1 - level`, so the shader shades it as the ground round it; the
/// rest of its shell is the catalog's snapshot look.
#[test]
fn a_remembered_image_takes_its_cells_fog_level() {
    let mut harness = skirmish();
    let (_, at) = remember_enemy_base(&mut harness);
    let level = level_share_at(&harness, at);
    assert!(level < 1.0, "premise: the structure's cell is not visible");
    let drawn = drawn_snapshots(&mut harness);
    let [(entity, _)] = drawn.as_slice() else {
        panic!("one image drawn: {drawn:?}");
    };
    let world = harness.app.world();
    let handle = &world
        .get::<MeshMaterial3d<BubbleDomeMaterial>>(*entity)
        .expect("a snapshot bubble has a material")
        .0;
    let shell = world
        .resource::<Assets<BubbleDomeMaterial>>()
        .get(handle)
        .expect("its material exists")
        .shell;
    let look = world
        .resource::<EffectCatalog>()
        .snapshot_look()
        .expect("the shipped catalog names a snapshot look");
    assert!((shell.driven.w - (1.0 - level)).abs() < 1e-6, "{shell:?}");
    assert_eq!(look.veil, 0.0, "the shipped look is opaque");
    assert_eq!(shell.shape.y, look.veil, "the look's veil");
    assert_eq!(shell.tint, look.tint, "the look's tint");
}

/// D-4: every map billboard owns its material, and a resource node's colour is white times the
/// fog level of its cell: white where the viewer sees it, darker where it does not.
#[test]
fn a_map_billboard_owns_its_material_and_takes_its_cells_fog_level() {
    let mut harness = skirmish();
    harness.step(2);
    let objects: Vec<(usize, AssetId<StandardMaterial>)> = {
        let world = harness.app.world_mut();
        world
            .query::<(&MapObject, &MeshMaterial3d<StandardMaterial>)>()
            .iter(world)
            .map(|(object, material)| (object.index(), material.0.id()))
            .collect()
    };
    let distinct: std::collections::BTreeSet<_> = objects.iter().map(|(_, id)| *id).collect();
    assert_eq!(distinct.len(), objects.len(), "one material per billboard");
    let resources = harness.world().map.resources().len();
    let (mut seen, mut unseen) = (0, 0);
    for (index, id) in objects.iter().filter(|(index, _)| *index < resources) {
        let position = harness.app.world().resource::<MapPresentation>().objects[*index].position;
        let level = level_share_at(&harness, Vec2::new(position.x, position.z));
        let colour = harness
            .app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(*id)
            .expect("the billboard's material exists")
            .base_color
            .to_linear();
        for channel in [colour.red, colour.green, colour.blue] {
            assert!(
                (channel - level).abs() < 1e-5,
                "node {index}: colour {colour:?} for level {level}"
            );
        }
        if level < 1.0 {
            unseen += 1;
        } else {
            seen += 1;
        }
    }
    assert!(
        seen > 0 && unseen > 0,
        "premise: nodes in both states ({seen}, {unseen})"
    );
}

// --- Fog of war on the ground (plan 2026-12-02-fog-of-war-presentation WP1, F-1's sandbox half) ---

/// What the battle's terrain is drawn with: its overlay flags as the material holds them, and the
/// fog's look in the material.
fn terrain_fog(harness: &Harness) -> (u32, client::terrain::FogOfWarParams) {
    let world = harness.app.world();
    let state = world
        .resource::<client::terrain::TerrainParamsState>()
        .overlay_flags;
    let handle = world.resource::<client::terrain::TerrainMaterialHandle>();
    let material = world
        .resource::<Assets<client::terrain::TerrainMaterial>>()
        .get(&handle.0)
        .expect("the battle's terrain material exists");
    assert_eq!(
        material.extension.params.overlay_flags, state,
        "the material holds the flags the terrain state says"
    );
    (state, material.extension.fog_of_war)
}

/// Only a battle presented to a player shades the fog of war on the ground: the skirmish has the
/// look, the field and the flag, with the look's values in the material; the sandbox has none of
/// them and draws every cell as it is (its terrain shader never reads the field). The GPU test
/// `fog_of_war_gpu_tests.rs` shows that a frame without the flag is the visible frame.
#[test]
fn only_the_player_profile_shades_the_fog_of_war() {
    use client::battle_pipeline::fog_field::FogField;
    use client::fog_of_war::look::FogOfWarLook;
    use client::terrain::{FogOfWarParams, OVERLAY_FLAG_FOG_OF_WAR};

    let mut player = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    player.resume();
    player.step(6);
    let look = player
        .app
        .world()
        .get_resource::<FogOfWarLook>()
        .expect("the player's client loads the look")
        .params();
    let (flags, params) = terrain_fog(&player);
    assert_ne!(
        flags & OVERLAY_FLAG_FOG_OF_WAR,
        0,
        "the player's terrain shades the fog"
    );
    assert_eq!(params, look, "the material holds the shipped look");
    let field = player
        .app
        .world()
        .get_resource::<FogField>()
        .expect("the player's client keeps a fog field");
    let map = player.world().map.width() as usize * player.world().map.height() as usize;
    assert_eq!(field.levels().len(), map, "the field covers the map");
    assert!(field.generation() > 0, "the field was built from the view");

    let sandbox = Harness::boot_scenario(ClientMode::LiveBattle, SKIRMISH_SCENARIO);
    let world = sandbox.app.world();
    assert!(world.get_resource::<FogOfWarLook>().is_none(), "no look");
    assert!(world.get_resource::<FogField>().is_none(), "no field");
    let (flags, params) = terrain_fog(&sandbox);
    assert_eq!(
        flags & OVERLAY_FLAG_FOG_OF_WAR,
        0,
        "the sandbox's terrain is drawn as it is"
    );
    assert_eq!(params, FogOfWarParams::CLEAR);
}
