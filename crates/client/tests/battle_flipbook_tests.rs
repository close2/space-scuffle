//! The battle animates its flipbooks on the presented simulation clock (plan
//! `docs/plans/2026-11-04-battle-flipbook-animation.md`, WP5).
//!
//! # Responsibility
//! Boots the production client on the shipped scenarios and proves, from the ECS state the GPU
//! reads, that each live bubble shows the layer the plan's display rules (D-5) ask for: the
//! layer a bubble shows is `flipbook_layer(FlipbookClock, lanes of its material)`, the Rust mirror
//! of the shader's frame function, whose parity with the GPU `flipbook_clock_gpu_tests.rs` proves.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer. The harness steps
//! 40 ms of manual time per frame, so each frame runs one tick and presents the previous one at
//! interpolation fraction 0, the regime of the capture tool.
//!
//! # Invariants
//! - Setup may fund a player or spawn a unit or structure through `world_mut`, as the harness
//!   allows. Every order under test arrives through an input event.
//! - Identities are found by capability or by the scenario's composition, except the attacker and
//!   target of the sustained-fire window, which name shipped catalog entries as test data.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use client::battle_hud::card::{CardAction, CardLabel, CommandCard};
use client::battle_input::command_mode::CommandMode;
use client::battle_pipeline::session::BattleSession;
use client::bubble_shader::{BubbleDomeMaterial, BubbleUniformGpu, FlipbookRegistry};
use client::flipbook_clock::{
    flipbook_layer, FlipbookClock, FlipbookLanes, FlipbookPhase, CLOCK_UNITS_PER_TICK,
};
use client::runtime_battle::{DEFAULT_BATTLE_SCENARIO, SKIRMISH_SCENARIO};
use client::scene_controller::RenderEntityMap;
use client::ClientMode;
use sim_types::{
    AnimState, AttackSwing, BubbleRenderInstance, EntityId, PlayerId, SimScalar, Tick,
};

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
#[path = "support/fixture_root.rs"]
mod fixture_root;

use battle_harness::{Harness, LOCAL_PLAYER};

/// Frames a battle gets to load its media before a test gives up.
const READY_FRAMES: usize = 600;

/// The opponent in both shipped scenarios.
const ENEMY: PlayerId = PlayerId(1);

/// Shipped identity of the sustained-fire attacker: armed, with an Attack slice.
const ATTACKER: &str = "pulse_bot";

/// Shipped unarmed structure with media: the sustained-fire target and the foundation built.
const TARGET: &str = "assembly_bay_dome";

/// Minimum corner cell of open plateau in the skirmish, clear of both players' starts and of the
/// home player's nodes. It moved from (2, 2) to (12, 2) when plan 2026-11-20-resource-footprints
/// Amendment 2 put a geyser at (1, 1), whose 3×3 covers (0..2, 0..2).
const TARGET_CELL: (u32, u32) = (12, 2);

/// More minerals than any test spends.
const RICH: u32 = 100_000;

/// Modifications of each bubble material, counted in `Last` from Bevy's asset events.
#[derive(Resource, Default)]
struct Modified(BTreeMap<AssetId<BubbleDomeMaterial>, u64>);

fn count_modified(
    mut events: EventReader<'_, '_, AssetEvent<BubbleDomeMaterial>>,
    mut modified: ResMut<'_, Modified>,
) {
    for event in events.read() {
        if let AssetEvent::Modified { id } = event {
            *modified.0.entry(*id).or_default() += 1;
        }
    }
}

/// Boots `scenario` paused in the video look, the one that plays the flipbooks, installs the
/// modification counter and waits until every live bubble is drawn with its media.
fn boot(mode: ClientMode, scenario: &str) -> Harness {
    boot_from(&battle_harness::assets(), mode, scenario)
}

/// [`boot`] from the assets root `directory`.
fn boot_from(directory: &std::path::Path, mode: ClientMode, scenario: &str) -> Harness {
    let mut harness = Harness::boot_root(directory, mode, scenario);
    harness
        .app
        .insert_resource(client::bubble_look::BubbleLook::Video)
        .init_resource::<Modified>()
        .add_systems(Last, count_modified);
    harness.finish_media();
    let mut frames = 0;
    while !ready(&harness) {
        harness.step(1);
        frames += 1;
        assert!(frames < READY_FRAMES, "the battle never became ready");
    }
    harness.step(10);
    harness
}

fn ready(harness: &Harness) -> bool {
    let world = harness.app.world();
    let registry = world.resource::<FlipbookRegistry>();
    !registry.textures_by_id.is_empty()
        && registry
            .textures_by_id
            .values()
            .all(|image| registry.atlas_source(image).is_some())
        && world.resource::<BattleSession>().is_ready()
        && !world.resource::<RenderEntityMap>().is_empty()
}

/// The local player's harvesters, ordered by ID.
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
                    .is_ok_and(|archetype| archetype.capabilities.harvester.is_some())
        })
        .map(|unit| unit.id)
        .collect()
}

/// The material handle of unit `id`'s live bubble.
fn material(harness: &Harness, id: EntityId) -> AssetId<BubbleDomeMaterial> {
    let world = harness.app.world();
    let entity = world
        .resource::<RenderEntityMap>()
        .get(id)
        .expect("the unit has a live bubble");
    world
        .get::<MeshMaterial3d<BubbleDomeMaterial>>(entity)
        .expect("a live bubble has a material")
        .0
        .id()
}

/// The uniform unit `id`'s material holds now.
fn uniform(harness: &Harness, id: EntityId) -> BubbleUniformGpu {
    harness
        .app
        .world()
        .resource::<Assets<BubbleDomeMaterial>>()
        .get(material(harness, id))
        .expect("bubble material")
        .uniform
}

fn clock(harness: &Harness) -> u32 {
    harness.app.world().resource::<FlipbookClock>().now
}

fn modifications(harness: &Harness, id: EntityId) -> u64 {
    let handle = material(harness, id);
    harness
        .app
        .world()
        .resource::<Modified>()
        .0
        .get(&handle)
        .copied()
        .unwrap_or(0)
}

/// The presented record of unit `id`, if it is presented.
fn try_record(harness: &Harness, id: EntityId) -> Option<BubbleRenderInstance> {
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

/// The presented record of unit `id`.
fn record(harness: &Harness, id: EntityId) -> BubbleRenderInstance {
    try_record(harness, id).expect("the unit is presented")
}

fn presented_tick(harness: &Harness) -> Tick {
    harness
        .app
        .world()
        .resource::<BattleSession>()
        .frames
        .presented()
        .tick
}

/// The flipbook phase of unit `id`'s live bubble.
fn phase(harness: &Harness, id: EntityId) -> FlipbookPhase {
    let world = harness.app.world();
    let entity = world
        .resource::<RenderEntityMap>()
        .get(id)
        .expect("the unit has a live bubble");
    *world
        .get::<FlipbookPhase>(entity)
        .expect("a live bubble has a flipbook phase")
}

/// What one live bubble draws on one frame: its phase and its whole material uniform.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Observed {
    phase: FlipbookPhase,
    lanes: FlipbookLanes,
    uniform: BubbleUniformGpu,
}

/// The clock and every live bubble's phase and uniform.
fn observe_all(harness: &Harness) -> (u32, BTreeMap<EntityId, Observed>) {
    let ids: Vec<EntityId> = harness
        .app
        .world()
        .resource::<RenderEntityMap>()
        .iter()
        .map(|(id, _)| id)
        .collect();
    let bubbles = ids
        .into_iter()
        .map(|id| {
            let uniform = uniform(harness, id);
            (
                id,
                Observed {
                    phase: phase(harness, id),
                    lanes: uniform.flipbook_lanes(),
                    uniform,
                },
            )
        })
        .collect();
    (clock(harness), bubbles)
}

/// Runs the default battle for `ticks` ticks at `frame` of manual time per frame, and returns
/// what every live bubble drew at each presented tick.
fn record_run(frame: Duration, ticks: u32) -> BTreeMap<Tick, BTreeMap<EntityId, Observed>> {
    let mut harness = boot(ClientMode::LiveBattle, DEFAULT_BATTLE_SCENARIO);
    harness
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(frame));
    harness.resume();
    let mut run = BTreeMap::new();
    while harness.world().current_tick < ticks {
        harness.step(1);
        run.insert(presented_tick(&harness), observe_all(&harness).1);
    }
    run
}

/// Steps the resumed default battle until a local unit whose atlas has an Attack slice is in a
/// swing, and returns it.
fn first_swing(harness: &mut Harness) -> EntityId {
    let (found, _) = next_swing(harness, 2_000);
    found.unwrap_or_else(|| panic!("no local unit with an Attack slice ever swung"))
}

/// Steps the battle at most `ticks` times until a local unit whose atlas has an Attack slice is
/// in a swing. Returns that unit, or `None` when none swings within `ticks`, and the ticks taken.
fn next_swing(harness: &mut Harness, ticks: u32) -> (Option<EntityId>, u32) {
    for taken in 1..=ticks {
        harness.step(1);
        let registry = harness.app.world().resource::<FlipbookRegistry>();
        let found = harness
            .app
            .world()
            .resource::<BattleSession>()
            .frames
            .presented()
            .bubbles
            .iter()
            .find(|bubble| {
                bubble.owner == LOCAL_PLAYER
                    && bubble.attack_swing.is_some()
                    && registry
                        .get_meta(bubble.unit_type)
                        .is_some_and(|meta| meta.actions.contains_key(&AnimState::Attack))
            })
            .map(|bubble| bubble.entity_id);
        if found.is_some() {
            return (found, taken);
        }
    }
    (None, ticks)
}

fn card(harness: &Harness) -> &CommandCard {
    harness.app.world().resource::<CommandCard>()
}

fn position_of(harness: &Harness, wanted: impl Fn(&CardAction) -> bool) -> Option<usize> {
    card(harness)
        .slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|slot| wanted(&slot.action)))
}

/// Taps the key of the card slot labelled `label`.
fn tap_label(harness: &mut Harness, label: CardLabel) {
    let position = position_of_label(harness, label);
    let key = card(harness).slots[position]
        .as_ref()
        .expect("a filled slot")
        .key;
    harness.tap_key(key);
}

fn position_of_label(harness: &Harness, label: CardLabel) -> usize {
    card(harness)
        .slots
        .iter()
        .position(|slot| slot.as_ref().is_some_and(|slot| slot.label == label))
        .unwrap_or_else(|| panic!("{label:?} is not on the card: {:?}", card(harness).slots))
}

/// First atlas layer and layer count of `action` in unit `id`'s atlas.
fn slice(harness: &Harness, id: EntityId, action: AnimState) -> (u32, u32) {
    let unit_type = record(harness, id).unit_type;
    let meta = harness
        .app
        .world()
        .resource::<FlipbookRegistry>()
        .get_meta(unit_type)
        .expect("the unit has an atlas");
    let slice = meta.actions.get(&action).expect("the atlas has the slice");
    (slice.start_frame, slice.frame_count)
}

// --- Tests ---------------------------------------------------------------------------------------

/// The committed form of the plan's §2.6 probe: an idle worker plays its Idle slice in order.
#[test]
fn idle_unit_frames_advance() {
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = local_workers(&harness)[0];
    let (start, count) = slice(&harness, worker, AnimState::Idle);
    harness.resume();
    harness.step(5);
    let before = modifications(&harness, worker);
    // Four seconds of game time at one tick per frame.
    let mut shown: Vec<(u32, u32)> = Vec::new();
    for _ in 0..100 {
        harness.step(1);
        assert_eq!(record(&harness, worker).anim_state, AnimState::Idle);
        let now = clock(&harness);
        let layer = flipbook_layer(now, &uniform(&harness, worker).flipbook_lanes());
        shown.push((now, layer));
    }
    let excerpt: Vec<_> = shown.iter().take(12).collect();
    println!("idle worker (clock, layer), first 12 frames: {excerpt:?}");
    // Runs of equal layers, in order of appearance.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for &(now, layer) in &shown {
        if runs.last().is_none_or(|&(_, last)| last != layer) {
            runs.push((now, layer));
        }
    }
    for pair in runs.windows(2) {
        let (from, to) = (pair[0].1, pair[1].1);
        assert_eq!(
            to - start,
            (from - start + 1) % count,
            "layers advance one at a time, in order: {runs:?}"
        );
    }
    let seen: BTreeSet<u32> = runs.iter().map(|&(_, layer)| layer).collect();
    assert_eq!(
        seen,
        (start..start + count).collect(),
        "every layer of the Idle slice is shown: {runs:?}"
    );
    let period = uniform(&harness, worker).anim_period;
    let step = f64::from(period) / f64::from(count);
    for pair in runs.windows(2).skip(1) {
        let lasted = f64::from(pair[1].0 - pair[0].0);
        assert!(
            (lasted - step).abs() <= 1024.0,
            "each layer shows for period / count = {step} units within one tick, saw {lasted}"
        );
    }
    assert_eq!(
        modifications(&harness, worker) - before,
        0,
        "time alone modifies no material"
    );
}

/// A unit ordered to move shows its Walk slice's first layer on the first presented tick of
/// `Walk`, and the second layer `period / count` later.
#[test]
fn state_change_resets_the_loop() {
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = local_workers(&harness)[0];
    let (start, count) = slice(&harness, worker, AnimState::Walk);
    harness.look_at_unit(worker);
    harness.resume();
    // Let the idle loop run, so its phase is not the walk's by accident.
    harness.step(7);
    harness.select(worker);
    let destination = harness.open_ground(harness.simulated_position(worker), 6.0);
    let on_screen = harness.ground_on_screen(destination);
    harness.click(MouseButton::Right, on_screen);
    let mut frames = 0;
    while record(&harness, worker).anim_state != AnimState::Walk {
        harness.step(1);
        frames += 1;
        assert!(frames < 100, "the worker never walked");
    }
    let began = presented_tick(&harness);
    let walk = phase(&harness, worker);
    assert_eq!((walk.action, walk.since), (AnimState::Walk, began));
    let lanes = uniform(&harness, worker).flipbook_lanes();
    assert_eq!(
        flipbook_layer(clock(&harness), &lanes),
        start,
        "the first presented tick of Walk shows the slice's first layer"
    );
    let step = lanes.period.div_ceil(count);
    let origin = began.0 * CLOCK_UNITS_PER_TICK;
    loop {
        harness.step(1);
        assert_eq!(record(&harness, worker).anim_state, AnimState::Walk);
        assert_eq!(
            phase(&harness, worker).since,
            began,
            "the walk keeps its start"
        );
        let now = clock(&harness);
        let layer = flipbook_layer(now, &uniform(&harness, worker).flipbook_lanes());
        if now - origin < step {
            assert_eq!(layer, start, "the first layer lasts period / count");
        } else {
            assert_eq!(layer, start + 1, "then the second layer shows");
            break;
        }
    }
}

/// On the default battle, every release of a local attacker shows its Attack slice's first
/// layer, the tick before it the last layer, and the whole cycle displays `Attack`. When the
/// followed attacker's record ends (it died), the test follows the next local unit that swings;
/// over the 600-tick window at least 3 releases are checked.
///
/// Restated test-only by plan `2026-11-20-tastar-budget` Amendment 2. The test followed one
/// attacker and ended its window when that attacker's record ended. With that plan's D-1, player
/// 1's group lane in this scenario, (58.5, 53.5) -> (5.5, 5.5) at r 0.375, is the west side of the
/// plateau (92.061, against 92.419 for the east side `main` takes, a channel `main` loses to the
/// visit cap, B-149), player 0's own lane: the armies meet head-on, and the first local unit to
/// swing, `EntityId(13)`, dies 83 ticks into the window after 2 releases, where on `main` it stood
/// at player 1's start for the whole window. The subject is the release frame, not the battle.
#[test]
fn attack_release_shows_the_release_frame() {
    let mut harness = boot(ClientMode::LiveBattle, DEFAULT_BATTLE_SCENARIO);
    // The window pins one fixed period per cycle; the random firing delay (WP11, B-3) spreads it.
    sim_fixtures::without_random_delays(&mut harness.world_mut().catalog);
    harness.resume();
    let mut attacker = first_swing(&mut harness);
    let (mut start, mut count) = slice(&harness, attacker, AnimState::Attack);
    let mut releases = 0;
    let mut previous: Option<(u32, AttackSwing)> = None;
    let mut ticks = 0;
    while ticks < 600 {
        harness.step(1);
        ticks += 1;
        let Some(bubble) = try_record(&harness, attacker) else {
            // The followed attacker died: follow the next local unit that swings, within the
            // window; the window ends when no local unit swings again (the army has fallen).
            let (next, taken) = next_swing(&mut harness, 600 - ticks);
            ticks += taken;
            let Some(next) = next else {
                break;
            };
            attacker = next;
            (start, count) = slice(&harness, attacker, AnimState::Attack);
            previous = None;
            continue;
        };
        let layer = flipbook_layer(
            clock(&harness),
            &uniform(&harness, attacker).flipbook_lanes(),
        );
        // A unit that walks during its cooldown (a stutter step) displays Walk (D-5); the
        // window checks the cycles it stands through.
        let standing = matches!(bubble.anim_state, AnimState::Attack | AnimState::Idle);
        if let Some(swing) = bubble.attack_swing.filter(|_| standing) {
            assert_eq!(
                phase(&harness, attacker).action,
                AnimState::Attack,
                "the whole cycle displays Attack, cooldown included: {swing:?}"
            );
            assert_eq!(
                uniform(&harness, attacker).anim_state,
                AnimState::Attack as u32
            );
            if swing.elapsed_ticks == swing.damage_point_ticks {
                releases += 1;
                assert_eq!(layer, start, "the release tick shows the first layer");
                if let Some((before, _)) =
                    previous.filter(|_| u32::from(swing.period_ticks) > count)
                {
                    assert_eq!(before, start + count - 1, "the tick before shows the last");
                }
            }
            previous = Some((layer, swing));
        } else {
            previous = None;
        }
    }
    assert!(releases >= 3, "the attacker released only {releases} times");
}

/// A stationary attacker firing at an unarmed structure: over ten consecutive swings at one
/// period its material is not modified once, because the lanes repeat (D-5).
#[test]
fn sustained_fire_changes_no_material() {
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    // Ten swings at one period: the random firing delay (WP11, B-3) would vary it.
    sim_fixtures::without_random_delays(&mut harness.world_mut().catalog);
    let attacker_type = harness
        .world()
        .catalog
        .id_by_slug(ATTACKER)
        .expect("the catalog ships the attacker");
    let target_type = harness
        .world()
        .catalog
        .id_by_slug(TARGET)
        .expect("the catalog ships the target");
    let target = harness
        .world_mut()
        .spawn_structure(target_type, ENEMY, TARGET_CELL.0, TARGET_CELL.1)
        .expect("the corner plateau is open");
    let at = harness.open_ground(harness.simulated_position(target), 3.0);
    let attacker = harness
        .world_mut()
        .spawn_unit(
            attacker_type,
            LOCAL_PLAYER,
            battle_harness::sim_position(at),
        )
        .expect("open ground beside the structure");
    harness.look_at_unit(target);
    harness.resume();
    let mut frames = 0;
    // The first swing begins and the attacker settles into its stance.
    while try_record(&harness, attacker).is_none_or(|bubble| bubble.attack_swing.is_none()) {
        harness.step(1);
        frames += 1;
        assert!(
            frames < 200,
            "the attacker never fired: {}",
            harness.status()
        );
    }
    harness.step(1);
    let before = modifications(&harness, attacker);
    let lanes = uniform(&harness, attacker);
    let period = record(&harness, attacker)
        .attack_swing
        .expect("in a swing")
        .period_ticks;
    let mut swings = 0;
    while swings < 10 {
        harness.step(1);
        let bubble = record(&harness, attacker);
        let swing = bubble.attack_swing.expect("sustained fire leaves no gap");
        assert_eq!(swing.period_ticks, period, "one period throughout");
        if swing.elapsed_ticks == 0 {
            swings += 1;
        }
        assert_eq!(uniform(&harness, attacker), lanes, "the uniform repeats");
    }
    assert!(
        harness.world().entities.contains_key(&target),
        "the target outlasts the window"
    );
    assert_eq!(
        modifications(&harness, attacker) - before,
        0,
        "ten swings modified the attacker's material"
    );
}

/// A foundation shows the layer of its build progress on every tick, and holds it while no
/// worker builds.
#[test]
fn construction_follows_progress() {
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = local_workers(&harness)[0];
    let structure = harness
        .world()
        .catalog
        .id_by_slug(TARGET)
        .expect("the catalog ships the structure");
    harness
        .world_mut()
        .player_resources
        .get_mut(LOCAL_PLAYER)
        .expect("invariant: LOCAL_PLAYER has a player slot")
        .minerals = RICH;
    let site = Vec2::new(TARGET_CELL.0 as f32 + 1.5, TARGET_CELL.1 as f32 + 1.5);
    let worker_at = harness.simulated_position(worker);
    harness.look_at((worker_at + site) * 0.5);
    harness.select(worker);
    harness.tap_key(client::input_bindings::BUILD_KEY);
    let wanted = CardAction::Mode(CommandMode::Place(structure));
    let position = loop {
        if let Some(position) = position_of(&harness, |action| *action == wanted) {
            break position;
        }
        tap_label(&mut harness, CardLabel::More);
    };
    let key = card(&harness).slots[position]
        .as_ref()
        .expect("a filled slot")
        .key;
    harness.tap_key(key);
    let on_screen = harness.ground_on_screen(site);
    harness.click(MouseButton::Left, on_screen);
    harness.resume();
    let mut frames = 0;
    let foundation = loop {
        harness.step(1);
        if let Some(id) = harness
            .app
            .world()
            .resource::<BattleSession>()
            .frames
            .presented()
            .bubbles
            .iter()
            .find(|bubble| bubble.anim_state == AnimState::Constructing)
            .map(|bubble| bubble.entity_id)
        {
            break id;
        }
        frames += 1;
        assert!(frames < 900, "no foundation was laid: {}", harness.status());
    };
    let (start, count) = slice(&harness, foundation, AnimState::Constructing);
    let expected = |progress: f32| {
        start + ((f64::from(progress) * f64::from(count)).floor() as u32).min(count - 1)
    };
    let mut layers = BTreeSet::new();
    for _ in 0..120 {
        harness.step(1);
        let bubble = record(&harness, foundation);
        let progress = bubble
            .build_or_queue_progress
            .expect("a foundation has progress");
        let lanes = uniform(&harness, foundation).flipbook_lanes();
        let layer = flipbook_layer(clock(&harness), &lanes);
        assert_eq!(layer, expected(progress), "progress {progress}");
        assert_eq!(
            lanes,
            FlipbookLanes::fixed(layer),
            "time alone moves nothing"
        );
        layers.insert(layer);
    }
    assert!(layers.len() > 1, "the foundation advanced: {layers:?}");
    // The builder leaves: the foundation stalls and keeps its layer.
    harness.select(worker);
    let away = harness.open_ground(harness.simulated_position(worker), 8.0);
    let on_screen = harness.ground_on_screen(away);
    harness.click(MouseButton::Right, on_screen);
    harness.step(40);
    let stalled = record(&harness, foundation);
    let layer = flipbook_layer(
        clock(&harness),
        &uniform(&harness, foundation).flipbook_lanes(),
    );
    let before = modifications(&harness, foundation);
    harness.step(30);
    assert_eq!(
        record(&harness, foundation).build_or_queue_progress,
        stalled.build_or_queue_progress,
        "nobody builds"
    );
    assert_eq!(
        flipbook_layer(
            clock(&harness),
            &uniform(&harness, foundation).flipbook_lanes()
        ),
        layer
    );
    assert_eq!(modifications(&harness, foundation), before);
}

/// Guard: paused frames leave the clock and every lane as they are.
#[test]
fn paused_frames_freeze_the_clock() {
    let mut harness = boot(ClientMode::LiveBattle, DEFAULT_BATTLE_SCENARIO);
    harness.resume();
    harness.step(80);
    harness.pause();
    let frozen = observe_all(&harness);
    harness.step(100);
    assert_eq!(
        observe_all(&harness),
        frozen,
        "a paused battle animates nothing"
    );
}

/// At speed 2, one second of manual time advances the clock by 50 ticks.
#[test]
fn speed_scales_the_clock() {
    let mut harness = boot(ClientMode::LiveBattle, DEFAULT_BATTLE_SCENARIO);
    harness
        .app
        .world_mut()
        .resource_mut::<client::LabState>()
        .simulation_speed = 2;
    harness.resume();
    harness.step(3);
    let before = clock(&harness);
    // 25 frames of 40 ms.
    harness.step(25);
    assert_eq!(clock(&harness) - before, 50 * CLOCK_UNITS_PER_TICK);
}

/// Ticks of the default battle the grouping test compares: the armies meet within them.
const GROUPING_TICKS: u32 = 1_200;

/// The same ticks at one and at five ticks per frame give the same Attack and Constructing
/// lanes, which come from the record alone (D-5).
///
/// A free loop's start and the end of a hold (`client::held_action`) are observed per rendered frame.
/// The grouped run sees every fifth tick, so it notices a change, and then the end of its wait, up to
/// four ticks late each. An interruption between two of its frames it never sees, and it keeps the
/// earlier start.
#[test]
fn frame_grouping_does_not_change_attack() {
    /// Most ticks by which the grouped run shows a change after the exact one.
    const LATEST: u32 = 8;
    let one = record_run(Duration::from_millis(40), GROUPING_TICKS);
    let five = record_run(Duration::from_millis(200), GROUPING_TICKS);
    let (mut compared, mut attacks, mut late, mut unseen, mut waiting) = (0, 0, 0, 0, 0);
    for (tick, grouped) in &five {
        let Some(single) = one.get(tick) else {
            continue;
        };
        for (id, observed) in grouped {
            let reference = single.get(id).expect("the same entities at the same tick");
            let action = observed.phase.action;
            if action != reference.phase.action {
                waiting += 1;
                let recently = Tick(tick.0.saturating_sub(LATEST))..*tick;
                assert!(
                    one.range(recently).any(|(_, frame)| frame
                        .get(id)
                        .is_some_and(|seen| seen.phase.action == action)),
                    "{id:?} at {tick:?}: {action:?} for {:?}",
                    reference.phase.action
                );
                continue;
            }
            compared += 1;
            if matches!(action, AnimState::Attack | AnimState::Constructing) {
                // Where a held attack stands still depends on the frame that saw its swing end.
                let stands = |seen: &Observed| seen.phase.hold.stopped_swing().is_some();
                if !stands(observed) && !stands(reference) {
                    attacks += u32::from(action == AnimState::Attack);
                    assert_eq!(observed.lanes, reference.lanes, "{id:?} at {tick:?}");
                }
                continue;
            }
            let (grouped_since, exact_since) = (observed.phase.since, reference.phase.since);
            if grouped_since >= exact_since {
                late += 1;
                assert!(
                    grouped_since.0 - exact_since.0 <= LATEST,
                    "{id:?} at {tick:?}: starts {grouped_since:?} and {exact_since:?}"
                );
            } else {
                unseen += 1;
            }
        }
    }
    println!(
        "{compared} (bubble, tick) pairs compared: {attacks} attacking, {late} free loops started \
         late, {unseen} kept across an unseen interruption; {waiting} actions held longer"
    );
    assert!(
        compared > 0 && attacks > 0 && waiting * 20 < compared && unseen * 20 < compared,
        "{compared} compared, {attacks} attacks, {waiting} waiting, {unseen} unseen"
    );
}

/// Two captures in the capture tool's regime (one tick per 40 ms frame, then frozen time) give
/// the same clock and lanes on every frame.
#[test]
fn capture_frames_are_reproducible() {
    let capture = || {
        let mut harness = boot(ClientMode::LiveBattle, DEFAULT_BATTLE_SCENARIO);
        harness.resume();
        let mut frames = Vec::new();
        for _ in 0..150 {
            harness.step(1);
            frames.push(observe_all(&harness));
        }
        harness
            .app
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        harness.pause();
        for _ in 0..10 {
            harness.step(1);
            frames.push(observe_all(&harness));
        }
        frames
    };
    let first = capture();
    let second = capture();
    assert_eq!(first.len(), second.len());
    for (frame, (a, b)) in first.iter().zip(&second).enumerate() {
        assert_eq!(a, b, "frame {frame}");
    }
}

// --- Damaged clips (plan `docs/plans/2026-12-16-damaged-media-state.md`, WP3) -------------------

/// Sets unit `id`'s life to `fraction` of its maximum in the simulation (setup through
/// `world_mut`, as the harness allows).
fn set_life(harness: &mut Harness, id: EntityId, fraction: f32) {
    let unit = harness
        .world_mut()
        .entities
        .get_mut(&id)
        .expect("the unit lives");
    unit.hp = unit
        .max_hp
        .saturating_mul(SimScalar::from_f32_lossy(fraction));
}

/// The shipped damaged-look rule the client loaded.
fn damaged_rule(harness: &Harness) -> client::damaged_look::DamagedLook {
    *harness
        .app
        .world()
        .resource::<client::damaged_look::DamagedLook>()
}

/// D-3, D-4 and §6: a worker whose atlas has a damaged Idle (a fixture: a copy of its Walk
/// slice, so its layers differ from the undamaged Idle's) switches to it when its life drops
/// below `enter_below`, keeps its undamaged Walk while it walks damaged, stays damaged when
/// healed into the hysteresis band and turns back at `leave_at`; a structure whose atlas has no
/// damaged slice latches but never switches its slice.
#[test]
fn a_hit_unit_shows_its_damaged_idle_and_turns_back_when_healed() {
    let shipped = battle_harness::assets();
    let definition =
        client::runtime_battle::BattleDefinition::load(&shipped, SKIRMISH_SCENARIO.as_ref())
            .expect("the skirmish loads");
    let harvesters: Vec<String> = definition
        .catalogs
        .units
        .archetypes()
        .filter(|archetype| {
            archetype.capabilities.harvester.is_some()
                && shipped
                    .join("textures")
                    .join(format!("{}.flipbook.ron", archetype.slug))
                    .exists()
        })
        .map(|archetype| archetype.slug.clone())
        .collect();
    let slugs: Vec<&str> = harvesters.iter().map(String::as_str).collect();
    let root = fixture_root::root_with_damaged_idle(&shipped, &slugs, AnimState::Walk);
    let mut harness = boot_from(root.path(), ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let rule = damaged_rule(&harness);
    let worker = local_workers(&harness)[0];
    let structure = harness.local_structure();
    let (idle_start, _) = slice(&harness, worker, AnimState::Idle);
    let (walk_start, _) = slice(&harness, worker, AnimState::Walk);
    let (structure_idle, _) = slice(&harness, structure, AnimState::Idle);
    assert_ne!(idle_start, walk_start);
    harness.look_at_unit(worker);
    harness.resume();
    harness.step(3);
    let healthy = phase(&harness, worker);
    assert!(!healthy.damaged && !healthy.shows_damaged, "{healthy:?}");
    assert_eq!(uniform(&harness, worker).flipbook_lanes().base, idle_start);

    // Hit below the threshold: the Idle bubble shows its damaged slice from that tick.
    set_life(&mut harness, worker, rule.enter_below * 0.9);
    set_life(&mut harness, structure, rule.enter_below * 0.5);
    harness.step(2);
    assert!(record(&harness, worker).damage_look_ratio() < rule.enter_below);
    let hurt = phase(&harness, worker);
    assert_eq!(hurt.action, AnimState::Idle);
    assert!(hurt.damaged && hurt.shows_damaged, "{hurt:?}");
    let lanes = uniform(&harness, worker).flipbook_lanes();
    assert_eq!(lanes.base, walk_start, "the damaged Idle's layers");
    assert_eq!(
        flipbook_layer(hurt.since.0 * CLOCK_UNITS_PER_TICK, &lanes),
        walk_start,
        "the damaged clip starts at its first layer"
    );
    // An atlas without a damaged slice latches but keeps its undamaged slice.
    let structure_phase = phase(&harness, structure);
    assert!(
        structure_phase.damaged && !structure_phase.shows_damaged,
        "{structure_phase:?}"
    );
    assert_eq!(
        uniform(&harness, structure).flipbook_lanes().base,
        structure_idle
    );

    // Healed into the band between the edges: still damaged, the clip keeps its start.
    let band = f32::midpoint(rule.enter_below, rule.leave_at);
    set_life(&mut harness, worker, band);
    harness.step(2);
    assert_eq!(
        phase(&harness, worker),
        hurt,
        "the band keeps the damaged look"
    );

    // Walking damaged shows the undamaged Walk (no damaged Walk exists).
    harness.select(worker);
    let destination = harness.open_ground(harness.simulated_position(worker), 6.0);
    let on_screen = harness.ground_on_screen(destination);
    harness.click(MouseButton::Right, on_screen);
    let mut frames = 0;
    while record(&harness, worker).anim_state != AnimState::Walk {
        harness.step(1);
        frames += 1;
        assert!(frames < 100, "the worker never walked");
    }
    let walking = phase(&harness, worker);
    assert_eq!(walking.action, AnimState::Walk);
    assert!(walking.damaged && !walking.shows_damaged, "{walking:?}");
    assert_eq!(uniform(&harness, worker).flipbook_lanes().base, walk_start);

    // Healed to `leave_at` and above: undamaged again.
    set_life(&mut harness, worker, rule.leave_at + 0.05);
    harness.step(2);
    let healed = phase(&harness, worker);
    assert!(!healed.damaged && !healed.shows_damaged, "{healed:?}");
}

/// Plan `2026-12-16-flipbook-media-memory.md` Amendment 3: a unit of a faction outside the
/// session's start loadouts that appears mid-match keeps the match running; the residency
/// requests its faction on the next frame, and the unit is drawn with its own atlas, never with
/// another identity's, after at most one frame drawn with no flipbook texture.
#[test]
fn a_unit_of_a_faction_new_to_the_session_is_made_resident_and_drawn_with_its_atlas() {
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let unit_type = {
        let world = harness.app.world();
        let session = world.resource::<BattleSession>();
        let registry = world.resource::<FlipbookRegistry>();
        let media = world.resource::<client::media::ClientMediaStatus>();
        assert!(
            media.has_gpu_atlases(),
            "the shipped bundle ships GPU files"
        );
        harness
            .world()
            .catalog
            .archetypes()
            .find(|archetype| {
                !session.metadata.factions.contains(&archetype.faction)
                    && !archetype.is_immobile_by_default()
                    && media
                        .admits(archetype.unit_type_id, AnimState::Idle)
                        .is_ok()
                    && registry.get_texture(archetype.unit_type_id).is_none()
            })
            .expect("the catalog holds a mobile unit of a faction no start loadout names")
            .unit_type_id
    };
    let near = local_workers(&harness)[0];
    let at = harness.open_ground(harness.simulated_position(near), 3.0);
    let id = harness
        .world_mut()
        .spawn_unit(unit_type, LOCAL_PLAYER, battle_harness::sim_position(at))
        .expect("open ground beside a worker");
    harness.resume();
    let mut untextured = 0;
    let mut frames = 0;
    let bound = loop {
        // `step` asserts that the battle keeps running.
        harness.step(1);
        frames += 1;
        assert!(frames < 20, "the new unit is never drawn with its atlas");
        let world = harness.app.world();
        let Some(entity) = world.resource::<RenderEntityMap>().get(id) else {
            continue;
        };
        let Some(material) = world
            .get::<MeshMaterial3d<BubbleDomeMaterial>>(entity)
            .and_then(|handle| {
                world
                    .resource::<Assets<BubbleDomeMaterial>>()
                    .get(&handle.0)
            })
        else {
            continue;
        };
        match &material.video_texture {
            Some(texture) => break texture.clone(),
            None => untextured += 1,
        }
    };
    harness.pause();
    let registry = harness.app.world().resource::<FlipbookRegistry>();
    assert_eq!(
        registry.get_texture(unit_type).as_ref(),
        Some(&bound),
        "the unit is drawn with its own resident atlas"
    );
    assert!(
        untextured <= 1,
        "the unit waits at most one frame for its upload, waited {untextured}"
    );
}

/// Two bands of the shipped melee unit fight in the video look. No clip but the strike's beginning
/// interrupts another within the hold, and a strike is drawn from its first tick on.
#[test]
fn a_melee_shows_no_clip_for_a_moment_and_no_strike_late() {
    /// Ticks a clip that is not cut off by a strike is shown at the least.
    const LEAST: u32 = 6;
    let mut harness = boot(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let home = harness.simulated_position(harness.local_army()[0]);
    let kind = harness
        .world()
        .catalog
        .id_by_slug("razor_mantis")
        .expect("the shipped melee unit");
    let mut band = Vec::new();
    for index in 0..16_u8 {
        let (side, row) = (index % 2, f32::from(index / 2));
        let at = home + Vec2::new(f32::from(side) * 5.0 - 2.5, 0.9 * row - 7.0);
        let spawned =
            harness
                .world_mut()
                .spawn_unit(kind, PlayerId(side), battle_harness::sim_position(at));
        band.extend(spawned);
    }
    harness.resume();
    let mut shown: BTreeMap<EntityId, FlipbookPhase> = BTreeMap::new();
    let (mut strikes, mut changes) = (0, 0);
    for _ in 0..250 {
        harness.step(1);
        let now = presented_tick(&harness);
        for &id in &band {
            let Some(record) = try_record(&harness, id) else {
                continue;
            };
            let phase = phase(&harness, id);
            let struck = record
                .attack_swing
                .is_some_and(|swing| swing.elapsed_ticks <= swing.damage_point_ticks);
            if struck && record.anim_state == AnimState::Attack {
                strikes += 1;
                assert_eq!(phase.action, AnimState::Attack, "{id:?} at {now:?}");
            }
            let before = shown
                .insert(id, phase)
                .filter(|old| old.action != phase.action);
            if let Some(before) = before {
                changes += 1;
                let lasted = now.0 - before.since.0;
                assert!(
                    lasted >= LEAST || struck,
                    "{id:?} showed {:?} for {lasted} ticks before {:?} at {now:?}",
                    before.action,
                    phase.action
                );
            }
        }
    }
    assert!(
        strikes > 50 && changes > 20,
        "{strikes} strikes, {changes} changes"
    );
}
