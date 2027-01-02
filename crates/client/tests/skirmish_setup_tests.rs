//! From the setup screen to a match, its end, and the next match, through the real client plugin.
//!
//! # Responsibility
//! Boots the production client as `--play` does and proves that the choices on screen become the
//! match that runs, that a match can be left from the result window, the match menu and the
//! failure path, and that nothing of one match reaches the next one on other factions and
//! another map.
//!
//! # How it fits
//! Ends are staged by zeroing structures, as in `battle_result_tests.rs`; every choice and button
//! is a real pointer event aimed with [`SetupGeometry`] and [`HudGeometry`]. The parts that need
//! no client (discovery, scenario building) have unit tests in `src/skirmish/`.
//!
//! # Limits
//! Shares the limits of `support/battle_harness.rs`: no window and no renderer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use bevy::input::keyboard::Key;
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_egui::egui::epaint::Primitive;
use bevy_egui::egui::{self, Order};
use bevy_egui::{EguiContext, EguiRenderOutput};
use client::battle_hud::card::{CardLabel, CardPage, CommandCard};
use client::battle_hud::feed::BattleFeed;
use client::battle_hud::model::HudModel;
use client::battle_hud::result::{ResultScreen, ViewerResult};
use client::battle_hud::HudGeometry;
use client::battle_input::command_mode::CommandMode;
use client::battle_pipeline::commands::SubmissionError;
use client::battle_pipeline::fog::BattleFog;
use client::battle_pipeline::session::BattleSession;
use client::bubble_look::BubbleLook;
use client::bubble_shader::BubbleDomeMaterial;
use client::bubble_shader::BubbleInstance;
use client::effects::catalog::{EffectCatalog, EffectId};
use client::effects::pool::EffectHandle;
use client::effects::runtime::{EffectRuntime, SpawnRequest};
use client::input_bindings::{BUILD_KEY, CANCEL_KEY, CONTROL_GROUP_KEYS, STOP_KEY};
use client::input_policy::{InputOwnership, UiGeometry};
use client::log_file::LogFile;
use client::runtime_battle::{
    BattleDefinition, BattleScenarioFile, BattleSceneRoot, MapPresentation, MatchLoad,
    SKIRMISH_SCENARIO,
};
use client::scene_controller::LiveBattleBubble;
use client::skirmish::faces::FactionFaces;
use client::skirmish::loading_screen::LoadingGeometry;
use client::skirmish::screen::SetupGeometry;
use client::skirmish::{Notice, SetupPhase, SkirmishSetup};
use client::terrain::{KeptTextures, TerrainMaterial, TerrainMaterialHandle, TerrainState};
use client::{ClientMode, LabState, RtsCamera};
use opponent::LevelSet;
use sim_map::MapFile;
use sim_types::{FactionId, MatchResult, PlayerId, SimScalar};

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;

use battle_harness::{assets, Harness, LOCAL_PLAYER};

const ENEMY: PlayerId = PlayerId(1);

/// Turns to the next page of the build list.
const MORE_KEY: KeyCode = KeyCode::KeyB;

/// Frames allowed for a staged end to reach the screen.
const END_FRAMES: usize = 200;

/// Frames of at least 5 ms each allowed for the factions' pictures to be read.
const FACE_LIMIT: usize = 2_000;

/// Frames of the harness's 40 ms after which the result window's buttons take input.
const ARM_FRAMES: usize = 26;

fn setup(harness: &Harness) -> &SkirmishSetup {
    harness.app.world().resource::<SkirmishSetup>()
}

fn controls(harness: &Harness) -> &SetupGeometry {
    harness.app.world().resource::<SetupGeometry>()
}

fn hud(harness: &Harness) -> &HudGeometry {
    harness.app.world().resource::<HudGeometry>()
}

fn session(harness: &Harness) -> &BattleSession {
    harness.app.world().resource::<BattleSession>()
}

fn definition(harness: &Harness) -> &BattleDefinition {
    harness.app.world().resource::<BattleDefinition>()
}

fn mode(harness: &Harness) -> CommandMode {
    *harness.app.world().resource::<CommandMode>()
}

fn press(harness: &mut Harness, control: Option<egui::Rect>) {
    let center = control.expect("the control must be drawn").center();
    harness.click(MouseButton::Left, Vec2::new(center.x, center.y));
}

/// Picks the strength of the computer, by content index.
fn choose_level(harness: &mut Harness, level: usize) {
    let button = controls(harness).levels[level];
    press(harness, Some(button));
}

/// Picks the given rows of the setup screen, by content index.
fn choose(harness: &mut Harness, own: usize, opponent: usize, map: usize) {
    let row = controls(harness).own[own];
    press(harness, Some(row));
    let row = controls(harness).opponent[opponent];
    press(harness, Some(row));
    let row = controls(harness).maps[map];
    press(harness, Some(row));
}

/// Keeps a loading match from being committed, or lets it go on.
fn hold_loading(harness: &mut Harness, held: bool) {
    let mut load = harness.app.world_mut().resource_mut::<MatchLoad>();
    load.hold(held);
}

fn start(harness: &mut Harness) {
    let button = controls(harness).start;
    press(harness, button);
    harness.step(1);
    harness.finish_loading();
    harness.step(2);
}

/// Ends the match with the local player's victory and waits for the result window to settle.
fn win(harness: &mut Harness) {
    for unit in harness.world_mut().entities.values_mut() {
        if unit.owner == ENEMY && unit.is_immobile {
            unit.hp = SimScalar::ZERO;
        }
    }
    harness.resume();
    for _ in 0..END_FRAMES {
        harness.step(1);
        let screen = harness.app.world().resource::<ResultScreen>();
        if screen.verdict().is_some() {
            harness.pause();
            harness.step(ARM_FRAMES);
            return;
        }
    }
    panic!("the staged end must reach the screen");
}

/// Asserts that the setup screen is up and nothing of a match is.
fn assert_in_setup(harness: &mut Harness) {
    assert_eq!(setup(harness).phase(), SetupPhase::Open);
    assert!(controls(harness).start.is_some(), "the screen is drawn");
    assert!(session(harness).world().is_none());
    let geometry = hud(harness);
    assert_eq!(
        (geometry.top, geometry.bottom, geometry.result),
        (None, None, None)
    );
    let world = harness.app.world_mut();
    assert!(world.get_resource::<BattleDefinition>().is_none());
    assert!(world.get_resource::<MapPresentation>().is_none());
    assert!(!world.resource::<InputOwnership>().pointer);
    let camera = world
        .query_filtered::<&Camera, With<RtsCamera>>()
        .single(world);
    assert!(!camera.is_active, "no world behind it");
    let roots = world
        .query_filtered::<(), With<BattleSceneRoot>>()
        .iter(world)
        .count();
    let bubbles = world
        .query_filtered::<(), With<LiveBattleBubble>>()
        .iter(world)
        .count();
    assert_eq!((roots, bubbles), (0, 0));
}

/// Asserts that the running match is the one the current choices describe, and that everything
/// the client shows of it belongs to it.
fn assert_plays_the_choices(harness: &mut Harness) {
    let setup = setup(harness);
    assert_eq!(setup.notice, None);
    assert_eq!(setup.phase(), SetupPhase::Closed);
    let choices = setup.choices.clone();
    let scenario = definition(harness).scenario.clone();
    assert_eq!(Some(scenario.map.clone()), choices.map);
    let sides: Vec<_> = scenario
        .players
        .iter()
        .map(|side| (side.player_slot, Some(side.loadout_slug.clone())))
        .collect();
    assert_eq!(sides, [(0, choices.own), (1, choices.opponent)]);
    let computer: Vec<_> = scenario
        .opponents
        .iter()
        .map(|slot| (slot.player_slot, slot.level.clone()))
        .collect();
    assert_eq!(computer, [(1, choices.level.clone())]);
    let levels: Vec<_> = definition(harness)
        .opponents
        .iter()
        .map(|played| Some(played.level_name.clone()))
        .collect();
    let offered = &self::setup(harness).content.levels;
    let named = offered
        .iter()
        .find(|level| Some(&level.slug) == choices.level.as_ref());
    assert_eq!(levels, [named.map(|level| level.label.clone())]);

    // The world is the one this definition describes: in its first ticks nobody has died or
    // finished anything, so it holds the units of a world built anew.
    let fresh = definition(harness).instantiate().expect("a valid match");
    let units = |world: &sim_core::SimWorld| -> Vec<_> {
        let units = world.entities.values();
        units.map(|u| (u.id, u.owner, u.unit_type_id)).collect()
    };
    assert_eq!(units(harness.world()), units(&fresh));

    let factions = session(harness).metadata.factions.clone();
    let cells = fresh.map.width() as usize * fresh.map.height() as usize;
    let objects = fresh.map.resources().len() + fresh.map.watchtowers().len();
    let world = harness.app.world_mut();
    let terrain = &world.resource::<TerrainState>().map;
    assert_eq!(
        (terrain.width(), terrain.height()),
        (fresh.map.width(), fresh.map.height())
    );
    assert_eq!(world.resource::<BattleFog>().cell_states().len(), cells);
    assert_eq!(world.resource::<MapPresentation>().objects.len(), objects);
    let roots = world
        .query_filtered::<(), With<BattleSceneRoot>>()
        .iter(world)
        .count();
    assert_eq!(roots, 1);
    let drawn: BTreeSet<FactionId> = world
        .query_filtered::<&BubbleInstance, With<LiveBattleBubble>>()
        .iter(world)
        .map(|bubble| fresh.catalog.get(bubble.0.unit_type).unwrap().faction)
        .collect();
    assert_eq!(drawn, factions, "only this match's factions are drawn");

    // The camera starts at the player's base, which is in view. It looks past a base in a corner
    // of the map, because it does not look out over the edge.
    let approach = world.resource::<LabState>().battle_start_positions[&LOCAL_PLAYER];
    let approach = Vec2::new(approach.x.to_f32(), approach.y.to_f32());
    let shown = harness.ground_on_screen(approach);
    let room = harness.app.world().resource::<UiGeometry>().world.unwrap();
    assert!(
        room.contains(egui::pos2(shown.x, shown.y)),
        "{shown} in {room}"
    );
}

/// Holds an effect at the origin, as a match's scorch mark or held look would lie there.
fn hold_effect(harness: &mut Harness) -> EffectHandle {
    harness
        .app
        .world_mut()
        .resource_scope(|world, mut runtime: Mut<'_, EffectRuntime>| {
            let request = SpawnRequest {
                effect: EffectId(0),
                anchor: Vec3::ZERO,
                bound: client::effects::binding::BoundValues::default(),
                line: None,
                delay: 0.0,
            };
            runtime.hold(world.resource::<EffectCatalog>(), &request, 0.0, false)
        })
        .expect("room for one effect")
}

fn effect_held(harness: &Harness, handle: EffectHandle) -> bool {
    let runtime = harness.app.world().resource::<EffectRuntime>();
    runtime.held(handle).is_some()
}

/// The screen opens on the preselected map and the default strength; what is picked instead is
/// what runs, stays in a rematch and is named by the logged scenario. Before any pick the screen
/// offers the first game's level and describes it, and a picked one is offered again.
#[test]
fn the_picked_strength_is_played_and_kept_by_a_rematch() {
    let mut harness = Harness::boot_setup(&assets());
    let offered = setup(&harness).content.clone();
    assert_eq!(controls(&harness).levels.len(), offered.levels.len());
    let choices = &setup(&harness).choices;
    assert_eq!(choices.map, offered.default_map);
    assert!(choices.map.is_some());
    assert_eq!(choices.level, offered.first_level);
    let usual = LevelSet::load(&assets())
        .unwrap()
        .get(None)
        .unwrap()
        .slug
        .clone();
    assert_ne!(
        offered.first_level.as_ref(),
        Some(&usual),
        "a first game is not offered the level scenarios default to"
    );
    let first_line = controls(&harness).level_description.unwrap();
    assert!(first_line.min.y > controls(&harness).levels[0].max.y);
    let strongest = offered.levels.len() - 1;
    let picked = Some(offered.levels[strongest].slug.clone());
    assert_ne!(picked, offered.first_level);

    choose_level(&mut harness, strongest);
    start(&mut harness);
    harness.pause();
    assert_plays_the_choices(&mut harness);
    let first = definition(&harness).scenario.clone();
    assert_eq!(Some(&first.map), offered.default_map.as_ref());
    assert_eq!(first.opponents[0].level, picked);

    let materials = standard_materials(&harness);
    win(&mut harness);
    harness.play_again();
    harness.pause();
    assert_eq!(
        standard_materials(&harness),
        materials,
        "a rematch keeps no material of the match before"
    );
    let second = definition(&harness).scenario.clone();
    assert_eq!(second.opponents, first.opponents);
    let logged = client::skirmish::match_up::replay_text(&second).unwrap();
    let read: BattleScenarioFile = ron::from_str(&logged).unwrap();
    assert_eq!(read.opponents[0].level, picked);
    assert_plays_the_choices(&mut harness);

    win(&mut harness);
    let button = hud(&harness).setup;
    press(&mut harness, button);
    harness.step(2);
    assert_in_setup(&mut harness);
    assert_eq!(setup(&harness).choices.level, picked, "a pick is kept");
}

#[test]
fn a_second_match_on_other_factions_and_another_map_keeps_nothing_of_the_first() {
    let mut harness = Harness::boot_setup(&assets());
    assert_in_setup(&mut harness);
    let offered = setup(&harness).content.clone();
    assert!(offered.factions.len() >= 4 && offered.maps.len() >= 2);
    assert_eq!(controls(&harness).own.len(), offered.factions.len());
    assert_eq!(controls(&harness).maps.len(), offered.maps.len());

    choose(&mut harness, 1, 0, 0);
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
    assert!(controls(&harness).start.is_none(), "the screen is gone");
    assert!(hud(&harness).top.is_some(), "the HUD is up");
    let first_seed = definition(&harness).scenario.seed;
    let first_generation = session(&harness).commands.generation();
    let first_factions = session(&harness).metadata.factions.clone();

    // Leave something in every buffer a player fills: a selection with its control group, a
    // refusal in the feed, an effect, the speed and the pause.
    let unit = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .map(|unit| unit.id)
        .unwrap();
    harness.look_at_unit(unit);
    harness.select(unit);
    harness.with_key_held(KeyCode::ControlLeft, |harness| {
        harness.tap_key(CONTROL_GROUP_KEYS[0]);
    });
    assert_eq!(harness.selection().group(0), [unit]);
    harness
        .app
        .world_mut()
        .resource_mut::<BattleSession>()
        .commands
        .reject(&SubmissionError::NoDestination);
    let effect = hold_effect(&mut harness);
    win(&mut harness);
    assert!(effect_held(&harness, effect));
    harness
        .app
        .world_mut()
        .resource_mut::<LabState>()
        .simulation_speed = 3;
    assert_eq!(
        harness.app.world().resource::<BattleFeed>().lines().count(),
        1
    );

    let button = hud(&harness).setup;
    press(&mut harness, button);
    harness.step(2);
    assert_in_setup(&mut harness);

    choose(&mut harness, 2, 3, 1);
    start(&mut harness);
    harness.pause();
    assert_plays_the_choices(&mut harness);
    assert_ne!(definition(&harness).scenario.seed, first_seed);
    assert!(session(&harness).commands.generation() > first_generation);
    assert!(session(&harness)
        .metadata
        .factions
        .is_disjoint(&first_factions));
    assert_eq!(harness.world().match_state.result, MatchResult::InProgress);
    assert_eq!(harness.selection().ids().len(), 0);
    assert_eq!(harness.selection().group(0).len(), 0);
    assert_eq!(harness.pending_orders(), 0);
    let world = harness.app.world();
    assert_eq!(world.resource::<ResultScreen>().verdict(), None);
    assert_eq!(world.resource::<BattleFeed>().lines().count(), 0);
    assert_eq!(world.resource::<HudModel>().selection_groups().len(), 0);
    assert_eq!(world.resource::<LabState>().simulation_speed, 1);
    assert!(!effect_held(&harness, effect), "no effect outlives its map");
}

/// The started opponent plays: with no order from the player, only its side grows.
#[test]
fn the_opponent_of_a_started_match_is_played_by_the_computer() {
    let mut harness = Harness::boot_setup(&assets());
    choose(&mut harness, 0, 0, 0);
    start(&mut harness);
    let count = |harness: &Harness, owner| {
        let units = harness.world().entities.values();
        units.filter(|unit| unit.owner == owner).count()
    };
    let (own, enemy) = (count(&harness, LOCAL_PLAYER), count(&harness, ENEMY));
    assert_eq!(own, enemy, "the same start for both");
    harness.resume();
    for _ in 0..1_500 {
        harness.step(1);
        if count(&harness, ENEMY) > enemy {
            break;
        }
    }
    assert!(count(&harness, ENEMY) > enemy, "the opponent trains");
    assert_eq!(count(&harness, LOCAL_PLAYER), own);
}

#[test]
fn a_rematch_keeps_the_match_up_and_draws_a_new_seed() {
    let mut harness = Harness::boot_setup(&assets());
    choose(&mut harness, 0, 1, 1);
    start(&mut harness);
    let first = definition(&harness).scenario.clone();
    assert!(setup(&harness).match_line.contains(&first.seed.to_string()));
    win(&mut harness);

    harness.play_again();
    harness.pause();

    let second = definition(&harness).scenario.clone();
    assert_ne!(second.seed, first.seed);
    assert_eq!((&second.map, &second.players), (&first.map, &first.players));
    assert!(setup(&harness)
        .match_line
        .contains(&second.seed.to_string()));
    assert_plays_the_choices(&mut harness);
}

/// Frames go on while a match loads: they show the loading screen, the world takes no input and the
/// finished match stands still. The game can be left meanwhile. A rematch uses the ground's
/// textures of the match before.
///
/// Each load is held while its loading screen is looked at: the loading thread may otherwise be done
/// before the few frames are.
#[test]
fn the_window_lives_while_a_match_loads_and_a_rematch_keeps_the_textures() {
    let mut harness = Harness::boot_setup(&assets());
    choose(&mut harness, 0, 1, 0);
    hold_loading(&mut harness, true);
    let button = controls(&harness).start;
    press(&mut harness, button);
    harness.step(1);
    assert!(harness.is_loading());
    let loading = harness.app.world().resource::<LoadingGeometry>();
    assert!(loading.screen.is_some() && loading.exit.is_some());
    assert!(controls(&harness).start.is_none(), "it replaces the setup");
    assert!(session(&harness).world().is_none(), "and nothing plays yet");
    hold_loading(&mut harness, false);
    harness.finish_loading();
    harness.step(1);
    let loading = harness.app.world().resource::<LoadingGeometry>();
    assert!(loading.screen.is_none() && loading.exit.is_none());

    let ground = |harness: &Harness| {
        let world = harness.app.world();
        let material = &world.resource::<TerrainMaterialHandle>().0;
        let material = world.resource::<Assets<TerrainMaterial>>().get(material);
        let extension = &material.expect("the match has a ground").extension;
        (extension.albedo.id(), extension.decal_albedo.id())
    };
    let first = ground(&harness);
    win(&mut harness);
    harness.resume();
    hold_loading(&mut harness, true);
    let button = hud(&harness).play_again;
    press(&mut harness, button);
    let ended = harness.world().current_tick;
    harness.step(3);
    assert!(harness.is_loading());
    assert_eq!(harness.world().current_tick, ended, "the old match waits");
    assert!(!harness.app.world().resource::<InputOwnership>().keyboard);
    hold_loading(&mut harness, false);
    harness.finish_loading();
    assert_eq!(harness.world().current_tick, 1);
    assert_eq!(ground(&harness), first);

    win(&mut harness);
    hold_loading(&mut harness, true);
    let button = hud(&harness).play_again;
    press(&mut harness, button);
    harness.step(1);
    let exit = harness.app.world().resource::<LoadingGeometry>().exit;
    press(&mut harness, exit);
    assert_eq!(harness.app.should_exit(), Some(AppExit::Success));
}

/// Every frame's picture covers the window, from the setup screen through the loading screen to the
/// match, into another one and back: where nothing is drawn the window shows the bare clear colour.
/// Only what egui paints is looked at, so the match itself, which the world draws, is not.
#[test]
fn a_loading_match_never_leaves_the_window_bare() {
    /// Steps one frame at a time until the load begun by the press before has ended.
    fn watch(harness: &mut Harness, what: &str) {
        for frame in 0..4 {
            harness.step(1);
            assert!(paints_the_window(harness), "{what}: frame {frame} is bare");
        }
        assert!(harness.is_loading());
        hold_loading(harness, false);
        harness.finish_loading();
        harness.step(2);
    }
    let mut harness = Harness::boot_setup(&assets());
    choose(&mut harness, 0, 1, 0);
    assert!(paints_the_window(&mut harness), "the setup screen");
    hold_loading(&mut harness, true);
    let button = controls(&harness).start;
    press(&mut harness, button);
    assert!(paints_the_window(&mut harness), "the frame of the click");
    watch(&mut harness, "start");
    assert!(!paints_the_window(&mut harness), "the match is seen");

    win(&mut harness);
    harness.resume();
    hold_loading(&mut harness, true);
    let button = hud(&harness).play_again;
    press(&mut harness, button);
    watch(&mut harness, "play again");

    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    assert_leaves_covered(&mut harness, |hud| hud.menu_setup);
    start(&mut harness);
    win(&mut harness);
    harness.resume();
    assert_leaves_covered(&mut harness, |hud| hud.setup);
}

/// Presses `button`, which leads back to the setup screen, and checks each frame: there is the world
/// or the interface covers the window.
fn assert_leaves_covered(
    harness: &mut Harness,
    button: impl Fn(&HudGeometry) -> Option<egui::Rect>,
) {
    let place = button(hud(harness)).expect("the button is drawn").center();
    harness.move_cursor(Vec2::new(place.x, place.y));
    harness.send_mouse(MouseButton::Left, ButtonState::Pressed);
    for frame in 0..6 {
        if frame == 0 {
            harness.send_mouse(MouseButton::Left, ButtonState::Released);
        } else {
            harness.step(1);
        }
        assert!(
            session(harness).world().is_some() || paints_the_window(harness),
            "back to the setup: frame {frame} is bare"
        );
    }
    assert_in_setup(harness);
}

/// Whether one mesh of the last frame's interface covers the whole window opaquely.
fn paints_the_window(harness: &mut Harness) -> bool {
    let window = harness.window();
    let world = harness.app.world();
    let size = world.get::<Window>(window).expect("the window").size();
    let output = world
        .get::<EguiRenderOutput>(window)
        .expect("the window has an interface");
    output.paint_jobs.iter().any(|job| {
        let Primitive::Mesh(mesh) = &job.primitive else {
            return false;
        };
        // A plate is two triangles, one after the other in the mesh.
        let (triangles, _) = mesh.indices.as_chunks::<3>();
        triangles.windows(2).any(|pair| {
            let has = |x: f32, y: f32| {
                pair.iter().flatten().any(|&index| {
                    let v = mesh.vertices[index as usize];
                    (v.pos.x - x).abs() < 1.0 && (v.pos.y - y).abs() < 1.0 && v.color.a() == 255
                })
            };
            has(0.0, 0.0) && has(size.x, 0.0) && has(0.0, size.y) && has(size.x, size.y)
        })
    })
}

/// A client booted on a scenario file replays the file's seed, and can still reach the screen.
#[test]
fn a_scenario_match_keeps_its_seed_and_its_menu_leads_to_the_setup_screen() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    assert_eq!(setup(&harness).phase(), SetupPhase::Closed);
    let seed = definition(&harness).scenario.seed;
    win(&mut harness);
    harness.play_again();
    harness.pause();
    assert_eq!(definition(&harness).scenario.seed, seed);

    // The menu opens over a running match, closes, and leaves it only when told to.
    let generation = session(&harness).commands.generation();
    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    assert!(hud(&harness).menu_window.is_some());
    let button = hud(&harness).menu_close;
    press(&mut harness, button);
    harness.step(1);
    assert!(hud(&harness).menu_window.is_none());
    assert_eq!(session(&harness).commands.generation(), generation);
    assert!(session(&harness).world().is_some());

    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    let button = hud(&harness).menu_setup;
    press(&mut harness, button);
    harness.step(2);
    assert_in_setup(&mut harness);

    start(&mut harness);
    assert_plays_the_choices(&mut harness);
}

/// A match starts in the solid look. The match menu switches the look during the match: every live
/// bubble wears it, in the atlas it had, and the next match starts in the look chosen last.
#[test]
fn the_match_menu_switches_the_bubbles_look() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worn = |harness: &mut Harness| -> Vec<(BubbleLook, Option<AssetId<Image>>)> {
        let world = harness.app.world_mut();
        let mut bubbles =
            world.query_filtered::<&MeshMaterial3d<BubbleDomeMaterial>, With<LiveBattleBubble>>();
        let materials = world.resource::<Assets<BubbleDomeMaterial>>();
        bubbles
            .iter(world)
            .filter_map(|handle| materials.get(&handle.0))
            .map(|material| {
                (
                    BubbleLook::of_flags(material.uniform.feature_flags),
                    material.video_texture.as_ref().map(Handle::id),
                )
            })
            .collect()
    };
    let before = worn(&mut harness);
    assert_ne!(before.len(), 0, "the match shows bubbles");
    assert!(before.iter().all(|(look, _)| *look == BubbleLook::Solid));
    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    for (index, look) in BubbleLook::ALL.into_iter().enumerate().rev() {
        let option = hud(&harness).menu_looks[index];
        press(&mut harness, option);
        harness.step(2);
        assert_eq!(*harness.app.world().resource::<BubbleLook>(), look);
        // What has no 3D model is a solid token in the look of the models.
        let drawn = BubbleLook::of_flags(look.flag_bits());
        let expected: Vec<_> = before.iter().map(|(_, atlas)| (drawn, *atlas)).collect();
        assert_eq!(worn(&mut harness), expected);
    }

    let chosen = BubbleLook::ALL[0];
    let button = hud(&harness).menu_setup;
    press(&mut harness, button);
    harness.step(2);
    start(&mut harness);
    assert_eq!(*harness.app.world().resource::<BubbleLook>(), chosen);
    let next = worn(&mut harness);
    assert_ne!(next.len(), 0, "the next match shows bubbles");
    assert!(next.iter().all(|(look, _)| *look == chosen));
}

/// The open menu takes the keys and the clicks meant for the battle, and
/// Escape closes it, after what an armed mode needs it for.
#[test]
fn the_match_menu_shuts_the_battle_out_until_it_closes() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let worker = harness
        .world()
        .entities
        .values()
        .find(|unit| unit.owner == LOCAL_PLAYER && !unit.is_immobile)
        .expect("a worker")
        .id;
    let position = harness.simulated_position(worker);
    harness.look_at(position);
    harness.select(worker);
    harness.step(2);
    let world = harness.app.world().resource::<UiGeometry>().world.unwrap();
    let corner = Vec2::new(world.left() + 40.0, world.top() + 40.0);
    let card = hud(&harness).card.into_iter().flatten().next();

    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    assert!(hud(&harness).menu_window.is_some());
    // `Q` is the worker's Attack, `X` its Stop.
    for key in [KeyCode::KeyQ, STOP_KEY] {
        harness.tap_key(key);
    }
    harness.click(MouseButton::Right, corner);
    harness.click(MouseButton::Left, corner);
    press(&mut harness, card);
    harness.step(1);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(harness.selection().ids(), [worker]);

    harness.tap_key(CANCEL_KEY);
    harness.step(1);
    assert!(hud(&harness).menu_window.is_none(), "Escape closes it");

    // With a target armed, Escape cancels that first and closes the menu next.
    harness.tap_key(KeyCode::KeyQ);
    assert_eq!(mode(&harness), CommandMode::AttackMove);
    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    harness.tap_key(CANCEL_KEY);
    harness.step(1);
    assert_eq!(mode(&harness), CommandMode::Normal);
    assert!(hud(&harness).menu_window.is_some());
    harness.tap_key(CANCEL_KEY);
    harness.step(1);
    assert!(hud(&harness).menu_window.is_none());
}

/// A match against the computer stands while its menu is open. Closing the menu lets it go on,
/// unless the player had paused it before. (`net_session_tests.rs` has the network match, which
/// goes on under the menu.)
#[test]
fn the_open_menu_holds_a_match_against_the_computer() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let ticks_in = |harness: &mut Harness, frames| {
        let before = harness.world().current_tick;
        harness.step(frames);
        harness.world().current_tick - before
    };
    for paused_before in [false, true] {
        if paused_before {
            harness.pause();
        } else {
            harness.resume();
        }
        assert_eq!(ticks_in(&mut harness, 10) > 0, !paused_before);
        open_menu(&mut harness);
        assert_eq!(ticks_in(&mut harness, 10), 0, "{paused_before}");
        harness.tap_key(CANCEL_KEY);
        harness.step(1);
        assert!(hud(&harness).menu_window.is_none());
        assert_eq!(ticks_in(&mut harness, 10) > 0, !paused_before);
    }
}

/// The place of the one tooltip on screen, in egui points.
fn tooltip(harness: &mut Harness) -> Option<egui::Rect> {
    let world = harness.app.world_mut();
    let mut contexts = world.query::<&mut EguiContext>();
    let mut context = contexts.single_mut(world);
    context.get_mut().memory(|memory| {
        let shown = memory.areas().visible_layer_ids();
        let mut tips = shown.iter().filter(|area| area.order == Order::Tooltip);
        let tip = tips.next()?;
        assert!(tips.next().is_none(), "one at a time");
        memory.area_rect(tip.id)
    })
}

/// Lets every further frame take `milliseconds`.
fn frames_of(harness: &mut Harness, milliseconds: u64) {
    let frame = Duration::from_millis(milliseconds);
    let clock = TimeUpdateStrategy::ManualDuration(frame);
    harness.app.insert_resource(clock);
}

/// Rests the pointer on every button of the card in turn and checks the place of its tooltip.
/// Returns how many buttons there were.
fn check_tooltips(harness: &mut Harness, window: Vec2, page: &str) -> usize {
    let geometry = hud(harness);
    let panel = geometry.bottom.expect("the panel is drawn");
    let buttons: Vec<_> = geometry.card.iter().chain(&geometry.card_fixed).collect();
    let buttons: Vec<_> = buttons.into_iter().copied().flatten().collect();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(window.x, window.y));
    for (index, button) in buttons.iter().enumerate() {
        harness.move_cursor(window / 2.0);
        let center = button.center();
        harness.move_cursor(Vec2::new(center.x, center.y));
        // egui sees the pointer move in short frames only, and shows a tooltip half a second later.
        harness.step(3);
        frames_of(harness, 250);
        harness.step(4);
        frames_of(harness, 40);
        let place = tooltip(harness);
        let tip = place.unwrap_or_else(|| panic!("{page}: button {index} has no tooltip"));
        let case = format!("{page}, {window}: button {index}, tooltip {tip}");
        assert!(screen.contains_rect(tip), "{case}");
        assert!(tip.bottom() <= panel.top(), "{case}: over the panel");
        assert!(tip.width() > tip.height(), "{case}: a column");
    }
    buttons.len()
}

/// Every tooltip of every faction's worker stands whole on the screen above the panel, on the first
/// page of the card and then, where the same places hold other buttons, on both build pages.
#[test]
fn every_tooltip_of_the_build_menus_stands_whole_above_the_panel() {
    let mut harness = Harness::boot_setup(&assets());
    let factions = setup(&harness).content.factions.len();
    assert!(factions > 1);
    for own in 0..factions {
        choose(&mut harness, own, 0, 0);
        start(&mut harness);
        harness.pause();
        for size in [Vec2::new(1280.0, 720.0), Vec2::new(1920.0, 1080.0)] {
            let window = harness.window();
            let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
            window.resolution.set(size.x, size.y);
            harness.step(3);
            let viewer = harness.app.world().resource::<HudModel>().viewer;
            let units = harness.world().entities.values();
            let mut workers = units.filter(|unit| Some(unit.owner) == viewer && !unit.is_immobile);
            let worker = workers.next().expect("a worker").id;
            let position = harness.simulated_position(worker);
            harness.look_at(position);
            harness.select(worker);
            harness.step(2);
            assert!(check_tooltips(&mut harness, size, &format!("{own} home")) > 2);
            harness.tap_key(BUILD_KEY);
            harness.step(2);
            for page in 0.. {
                let card = harness.app.world().resource::<CommandCard>();
                assert_eq!(card.page, CardPage::Build { page });
                let mut slots = card.slots.iter().flatten();
                let more = slots.any(|slot| slot.label == CardLabel::More);
                let name = format!("{own} build {page}");
                assert!(check_tooltips(&mut harness, size, &name) > 2);
                if !more {
                    break;
                }
                harness.tap_key(MORE_KEY);
                harness.step(2);
            }
            harness.tap_key(CANCEL_KEY);
            harness.step(2);
        }
        open_menu(&mut harness);
        let button = hud(&harness).menu_setup;
        press(&mut harness, button);
        harness.step(2);
    }
}

/// Opens the match menu.
fn open_menu(harness: &mut Harness) {
    let button = hud(harness).menu;
    press(harness, button);
    harness.step(2);
    assert!(hud(harness).menu_window.is_some());
}

/// Opens the match menu and presses its Surrender, which only asks.
fn ask_to_surrender(harness: &mut Harness) {
    open_menu(harness);
    let button = hud(harness).menu_surrender;
    press(harness, button);
    harness.step(1);
    assert!(hud(harness).menu_surrender_confirm.is_some(), "it asks");
    assert_eq!(harness.pending_orders(), 0);
}

fn paused(harness: &Harness) -> bool {
    harness.app.world().resource::<LabState>().battle_paused
}

/// A confirmed surrender is one command of the viewer. It ends the pause, because a paused match
/// has no tick for it, and the result window shows the defeat.
#[test]
fn a_confirmed_surrender_ends_a_paused_match_in_defeat() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    harness.pause();
    ask_to_surrender(&mut harness);
    let tick = harness.world().current_tick;
    let confirm = hud(&harness).menu_surrender_confirm;
    press(&mut harness, confirm);
    // Read from the frame of the press on, whose own tick may already be the surrender's.
    let mut surrenders = session(&harness).surrenders.clone();
    for _ in 0..END_FRAMES {
        let screen = harness.app.world().resource::<ResultScreen>();
        if screen.verdict().is_some() {
            break;
        }
        harness.step(1);
        surrenders.extend_from_slice(&session(&harness).surrenders);
    }
    assert_eq!(surrenders, [LOCAL_PLAYER]);
    assert_eq!(session(&harness).outcome_count, 1, "and nothing else");
    assert!(harness.world().current_tick > tick);
    assert!(!paused(&harness));
    let verdict = harness.app.world().resource::<ResultScreen>().verdict();
    assert_eq!(verdict, Some(ViewerResult::Defeat));
    harness.step(1);
    assert!(hud(&harness).menu_window.is_none());
    assert!(hud(&harness).result.is_some());

    // The next match's menu starts without the question.
    harness.step(ARM_FRAMES);
    harness.play_again();
    harness.pause();
    open_menu(&mut harness);
    assert!(hud(&harness).menu_surrender.is_some());
    assert!(hud(&harness).menu_surrender_confirm.is_none());
}

/// Taking the question back, a double click on Surrender and every way to close the menu give
/// nothing up, and the menu opens without the question again.
#[test]
fn an_unconfirmed_surrender_sends_nothing_and_is_forgotten() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    harness.pause();

    open_menu(&mut harness);
    let button = hud(&harness).menu_surrender;
    press(&mut harness, button);
    press(&mut harness, button);
    harness.step(1);
    assert!(hud(&harness).menu_surrender.is_some(), "the second is Back");
    harness.tap_key(CANCEL_KEY);
    harness.step(1);

    let closers: [fn(&mut Harness); 2] = [
        |harness| harness.tap_key(CANCEL_KEY),
        |harness| {
            let button = hud(harness).menu;
            press(harness, button);
        },
    ];
    for close in closers {
        ask_to_surrender(&mut harness);
        close(&mut harness);
        harness.step(1);
        assert!(hud(&harness).menu_window.is_none());
        open_menu(&mut harness);
        assert!(hud(&harness).menu_surrender_confirm.is_none());
        let button = hud(&harness).menu_close;
        press(&mut harness, button);
        harness.step(1);
    }

    assert_eq!(harness.pending_orders(), 0);
    assert_eq!(session(&harness).outcome_count, 0);
    assert!(paused(&harness), "an unanswered question leaves the pause");
}

/// While a surrender waits for its tick, as when the match is paused again at once, the menu
/// offers no second one.
#[test]
fn a_waiting_surrender_is_not_offered_again() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    harness.pause();
    let (world, queue) = {
        let session = harness.app.world_mut().resource_mut::<BattleSession>();
        session.into_inner().world_and_commands()
    };
    let world = world.expect("a match");
    assert!(queue.can_surrender(world, LOCAL_PLAYER));
    let first = queue.submit_surrender(world, LOCAL_PLAYER);
    assert_eq!(queue.submit_surrender(world, LOCAL_PLAYER), first);
    assert!(!queue.can_surrender(world, LOCAL_PLAYER));
    assert!(queue.can_surrender(world, ENEMY), "it is the player's own");
    assert_eq!(harness.pending_orders(), 1);

    open_menu(&mut harness);
    assert!(hud(&harness).menu_surrender.is_none());
    assert!(hud(&harness).menu_setup.is_some());
}

/// The setup screen has a picture of each faction, and everything on it fits a window of 1280 × 720
/// with a long reason below it. The list of controls takes the place of the choices and gives it back.
#[test]
fn the_setup_screen_fits_a_small_window_and_folds_its_controls_away() {
    let mut harness = Harness::boot_setup(&assets());
    let window = harness.window();
    let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
    window.resolution.set(1280.0, 720.0);
    let mut setup_state = harness.app.world_mut().resource_mut::<SkirmishSetup>();
    setup_state.notice = Some(Notice::fault(
        "A long reason with an address in it. ".repeat(7),
    ));
    setup_state.content.problems = vec!["a map: why it is not offered".into(); 2];
    let halls: Vec<_> = setup(&harness)
        .content
        .factions
        .iter()
        .map(|it| it.hall)
        .collect();
    let pictured = |harness: &Harness| {
        let faces = harness.app.world().resource::<FactionFaces>();
        halls.iter().all(|hall| faces.of(*hall).is_some())
    };
    for _ in 0..FACE_LIMIT {
        if pictured(&harness) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        harness.step(1);
    }
    assert!(pictured(&harness), "every faction has its picture");
    harness.step(3);

    let drawn = controls(&harness);
    let places = [&drawn.own, &drawn.opponent, &drawn.levels, &drawn.maps];
    let single = [
        drawn.start,
        drawn.exit,
        drawn.controls,
        drawn.notice,
        drawn.problems,
        drawn.map_picture,
        drawn.sheet,
    ];
    let all: Vec<_> = places.into_iter().flatten().copied().collect();
    let all = all
        .into_iter()
        .chain(single.map(|place| place.expect("drawn")));
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    for place in all {
        assert!(screen.contains_rect(place), "{place:?}");
    }
    let cards = &drawn.own;
    assert!(
        cards
            .iter()
            .all(|card| (card.height() - cards[0].height()).abs() < 0.5),
        "none cut off"
    );

    let (button, start) = (drawn.controls, drawn.start);
    press(&mut harness, button);
    harness.step(1);
    assert!(controls(&harness).control_list.is_some());
    assert!(controls(&harness).own.is_empty(), "in their place");
    assert_eq!(controls(&harness).start, start, "no button moved");
    press(&mut harness, button);
    harness.step(1);
    assert!(controls(&harness).control_list.is_none());
    assert_eq!(controls(&harness).own.len(), halls.len());
}

/// Whatever the window's proportions, the sheet is in the middle of it and wholly inside, and the
/// chosen map has a picture's room on it.
#[test]
fn the_setup_screen_stands_in_the_middle_of_any_window() {
    let mut harness = Harness::boot_setup(&assets());
    let window = harness.window();
    for (width, height) in [
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (1024.0, 768.0),
        (3840.0, 1080.0),
    ] {
        let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
        window.resolution.set(width, height);
        harness.step(4);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        let drawn = controls(&harness);
        let sheet = drawn.sheet.expect("the sheet");
        assert!(screen.contains_rect(sheet), "{sheet:?} in {screen:?}");
        let off = sheet.center() - screen.center();
        assert!(
            off.x.abs() <= 1.5 && off.y.abs() <= 1.5,
            "{off:?} in {screen:?}"
        );
        let picture = drawn.map_picture.expect("the map's picture");
        assert!(sheet.contains_rect(picture) && picture.width() > 150.0);
        let start = drawn.start.expect("the start button");
        assert!(
            picture.bottom() < start.top(),
            "{picture:?} above {start:?}"
        );
    }
}

/// A laptop of 1920 × 1080 at twice the scale has 960 × 540 points, and 480 of them high without its
/// title and task bars: everything is in the window there, on both pages, and the controls stay in
/// their sheet. Text is rounded to whole points, so sizes between are looked at too. In a smaller
/// window the button that starts can still be scrolled to.
#[test]
fn the_setup_screen_shrinks_with_the_window_and_then_scrolls() {
    let mut harness = Harness::boot_setup(&assets());
    let window = harness.window();
    let resize = |harness: &mut Harness, size: egui::Vec2| {
        let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
        window.resolution.set(size.x, size.y);
        harness.step(4);
        egui::Rect::from_min_size(egui::Pos2::ZERO, size)
    };
    // The controls end with the name of the file, which is below them.
    let folder = tempfile::tempdir().unwrap();
    let log = LogFile::within(folder.path(), std::time::SystemTime::now()).unwrap();
    harness.app.insert_resource(log);
    for (width, height) in [
        (960.0, 540.0),
        (960.0, 480.0),
        (1000.0, 562.0),
        (1024.0, 600.0),
        (1100.0, 620.0),
        (1180.0, 664.0),
        (1250.0, 704.0),
    ] {
        let screen = resize(&mut harness, egui::vec2(width, height));
        for _ in 0..2 {
            let drawn = controls(&harness);
            let sheet = drawn.sheet.expect("the sheet");
            assert!(screen.contains_rect(sheet), "{sheet:?} in {screen:?}");
            let single = [drawn.start, drawn.exit, drawn.controls];
            let whole = single.map(|place| place.expect("a button of the foot"));
            let rows = [&drawn.own, &drawn.opponent, &drawn.levels, &drawn.maps];
            let rows = rows.into_iter().flatten().copied();
            let other = [drawn.map_picture, drawn.control_list]
                .into_iter()
                .flatten();
            for place in whole.into_iter().chain(rows).chain(other) {
                assert!(sheet.contains_rect(place), "{place:?} in {sheet:?}");
            }
            assert!(whole[0].height() >= 34.0, "none cut off: {whole:?}");
            if let Some(list) = drawn.control_list {
                assert!(list.bottom() < whole[0].top(), "{list:?} in its well");
            }
            // The other page, and back.
            let button = drawn.controls;
            press(&mut harness, button);
            harness.step(10);
        }
        assert!(controls(&harness).control_list.is_none());
    }

    let screen = resize(&mut harness, egui::vec2(640.0, 360.0));
    assert!(controls(&harness).start.is_none(), "out of sight");
    harness.move_cursor(Vec2::new(320.0, 20.0));
    harness.queue_wheel(-1_000.0);
    harness.step(30);
    // With Shift the wheel goes to the right.
    harness.queue_typed(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed);
    harness.step(1);
    harness.queue_wheel(-1_000.0);
    harness.step(30);
    let start = controls(&harness).start.expect("scrolled to");
    assert!(
        screen.contains_rect(start) && start.width() >= 179.0,
        "{start:?}"
    );
}

/// The menu and its question fit between the panels of a small window (playtest 9, F5). Its buttons are
/// whole in 960 × 540, a laptop's at twice the scale, and in the 480 its title and task bars leave; what is
/// below them scrolls there.
#[test]
fn the_match_menu_fits_a_small_window() {
    let mut harness = Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    open_menu(&mut harness);
    for (width, height) in [
        (1024.0, 768.0),
        (1280.0, 720.0),
        (1100.0, 620.0),
        (960.0, 540.0),
        (960.0, 480.0),
    ] {
        let window = harness.window();
        let mut window = harness.app.world_mut().get_mut::<Window>(window).unwrap();
        window.resolution.set(width, height);
        harness.step(4);
        let fits = |harness: &Harness, buttons: &[Option<egui::Rect>]| {
            let geometry = hud(harness);
            let menu = geometry.menu_window.expect("the menu");
            let (top, bottom) = (geometry.top.unwrap(), geometry.bottom.unwrap());
            assert!(menu.top() >= top.bottom(), "{menu:?} {top:?}");
            assert!(menu.bottom() <= bottom.top(), "{menu:?} {bottom:?}");
            assert!(menu.left() >= 0.0 && menu.right() <= width, "{menu:?}");
            for button in buttons {
                let button = button.expect("in sight");
                assert!(menu.contains_rect(button), "{button:?} in {menu:?}");
                assert!(
                    button.width() >= 194.9 && button.height() >= 23.9,
                    "none cut off: {button:?}"
                );
            }
        };
        let shown = hud(&harness);
        let (surrender, close) = (shown.menu_surrender, shown.menu_close);
        fits(&harness, &[shown.menu_setup, surrender, close]);
        let menu = shown.menu_window;
        let button = hud(&harness).menu_surrender;
        press(&mut harness, button);
        harness.step(1);
        let shown = hud(&harness);
        let (back, confirm) = (shown.menu_surrender_back, shown.menu_surrender_confirm);
        fits(&harness, &[back, confirm]);
        assert_eq!((back, confirm), (surrender, close), "no button moved");
        assert_eq!(shown.menu_window, menu, "nor the menu");
        press(&mut harness, back);
        harness.step(1);
    }

    // What does not fit is reached with the wheel, and the buttons stay.
    let (looks, close) = (hud(&harness).menu_looks, hud(&harness).menu_close);
    let over = looks[0].expect("below the buttons").center();
    harness.move_cursor(Vec2::new(over.x, over.y));
    harness.queue_wheel(-1_000.0);
    harness.step(30);
    assert_ne!(hud(&harness).menu_looks, looks, "scrolled");
    assert_eq!(hud(&harness).menu_close, close);
}

/// An assets root linking every shipped entry but `maps/`, which the caller fills.
#[cfg(unix)]
fn root_with_own_maps() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary root");
    link_all_but(&assets(), root.path(), &["maps"]);
    std::fs::create_dir(root.path().join("maps")).expect("map directory");
    root
}

/// Links every entry of the directory `from` into the directory `to`, except those named `own`.
#[cfg(unix)]
fn link_all_but(from: &Path, to: &Path, own: &[&str]) {
    for entry in std::fs::read_dir(from).expect("shipped directory") {
        let entry = entry.expect("shipped entry");
        if !own.iter().any(|own| entry.file_name() == *own) {
            std::os::unix::fs::symlink(entry.path(), to.join(entry.file_name()))
                .expect("link to a shipped entry");
        }
    }
}

/// The shipped assets with `textures/` a directory of its own whose files, given beneath it, are
/// copies the test may damage.
#[cfg(unix)]
fn root_with_own_textures(directory: &str, files: &[String]) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary root");
    link_all_but(&assets(), root.path(), &["textures"]);
    let mut from = assets().join("textures");
    let mut to = root.path().join("textures");
    std::fs::create_dir(&to).expect("texture directory");
    if !directory.is_empty() {
        link_all_but(&from, &to, &[directory]);
        from = from.join(directory);
        to = to.join(directory);
        std::fs::create_dir(&to).expect("nested texture directory");
    }
    let own: Vec<&str> = files.iter().map(String::as_str).collect();
    link_all_but(&from, &to, &own);
    for file in own {
        std::fs::copy(from.join(file), to.join(file)).expect("copy of a shipped file");
    }
    root
}

/// The GPU files of the first offered faction's units: those it starts with, or the others.
#[cfg(unix)]
fn gpu_files(starting: bool) -> Vec<String> {
    let rules = sim_core::catalog::RuntimeCatalogs::load_from_directory(assets().join("catalog"));
    let units = rules.expect("shipped rules").units;
    let content = client::skirmish::content::SkirmishContent::discover(&assets(), &units);
    let loadouts =
        sim_core::scenario::StartLoadoutCatalog::load(assets().join("catalog/start_loadouts.ron"))
            .expect("shipped loadouts");
    let chosen = &content.factions[0].loadout_slug;
    let mut loadouts = loadouts.loadouts.iter();
    let loadout = loadouts.find(|one| &one.slug == chosen).unwrap();
    let starts: Vec<_> = loadout.units.iter().map(|unit| &unit.slug).collect();
    let hall = units.id_by_slug(&loadout.town_hall).unwrap();
    let faction = units.get(hall).unwrap().faction;
    units
        .archetypes()
        .filter(|unit| unit.faction == faction && unit.unit_type_id != hall)
        .filter(|unit| starts.contains(&&unit.slug) == starting)
        .map(|unit| format!("{}.ktx2", unit.slug))
        .filter(|file| assets().join("textures").join(file).is_file())
        .collect()
}

/// Bytes the client reads of a GPU file for its header, before it opens the file again for the
/// levels.
#[cfg(unix)]
const HEADER_READ_BYTES: usize = 16 * 1024;

/// Overwrites everything behind the header of the GPU file at `path`, as an interrupted copy
/// leaves it.
#[cfg(unix)]
fn damage_levels(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    bytes[HEADER_READ_BYTES..].fill(0);
    std::fs::write(path, bytes).unwrap();
}

/// A GPU file replaced by a named pipe, so that the thread that comes to read it waits.
#[cfg(unix)]
struct HeldFile {
    path: std::path::PathBuf,
    /// The file with its levels damaged, on the same file system as `path`.
    damaged: std::path::PathBuf,
}

#[cfg(unix)]
impl HeldFile {
    /// Holds the file at `path`; `damaged` is where its damaged copy is kept meanwhile.
    fn hold(path: std::path::PathBuf, damaged: std::path::PathBuf) -> Self {
        std::fs::rename(&path, &damaged).expect("the held file set aside");
        damage_levels(&damaged);
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(
            made.expect("mkfifo runs").success(),
            "a pipe at {}",
            path.display()
        );
        Self { path, damaged }
    }

    /// Lets the reader go on, now or when it comes: it gets the whole header from the pipe, and
    /// then finds the damaged file in the pipe's place.
    fn release_damaged(self) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let bytes = std::fs::read(&self.damaged).expect("the damaged file");
            // Opening the pipe waits for its reader, which has then resolved the path.
            let pipe = std::fs::OpenOptions::new().write(true).open(&self.path);
            let mut pipe = pipe.expect("the pipe");
            std::fs::rename(&self.damaged, &self.path).expect("the damaged file in place");
            std::io::Write::write_all(&mut pipe, &bytes[..HEADER_READ_BYTES]).expect("the header");
        })
    }
}

/// Asserts that the last start failed because of a file whose name contains one of `files`.
#[cfg(unix)]
fn assert_blames(harness: &Harness, files: &[String]) {
    let failure = setup(harness).notice.clone().expect("a reason");
    assert!(
        files.iter().any(|file| failure.contains(file)),
        "{failure} names one of {files:?}"
    );
    assert!(controls(harness).notice.is_some(), "and shown");
    assert_eq!(hud(harness).failure, None, "no banner of a dead match");
}

/// An atlas damaged after startup, where only its header was read, ends the load on the setup
/// screen. Once the file is whole again the same match starts.
#[cfg(unix)]
#[test]
fn a_damaged_atlas_fails_the_load_and_not_the_client() {
    let files = gpu_files(true);
    assert!(!files.is_empty(), "the start has units with GPU files");
    let root = root_with_own_textures("", &files);
    let mut harness = Harness::boot_setup(root.path());
    let own = |file: &String| root.path().join("textures").join(file);
    for file in &files {
        damage_levels(&own(file));
    }
    choose(&mut harness, 0, 0, 0);
    start(&mut harness);
    assert_in_setup(&mut harness);
    assert_blames(&harness, &files);

    for file in &files {
        std::fs::copy(assets().join("textures").join(file), own(file)).unwrap();
    }
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
}

/// An atlas the match does not start with is read while it is played. Its damage stops the match,
/// and the banner leads back to a setup screen that can start the next one.
#[cfg(unix)]
#[test]
fn an_atlas_found_damaged_in_play_leaves_the_way_back_open() {
    let files = gpu_files(false);
    let file = files.first().expect("the faction has more GPU files");
    let root = root_with_own_textures("", std::slice::from_ref(file));
    let mut harness = Harness::boot_setup(root.path());
    let own = root.path().join("textures").join(file);
    // The threads may read every other atlas before the match begins, but not this one.
    let held = HeldFile::hold(own.clone(), root.path().join("damaged.ktx2"));
    choose(&mut harness, 0, 0, 0);
    let button = controls(&harness).start;
    press(&mut harness, button);
    harness.app.update();
    harness.finish_loading();
    let media = harness
        .app
        .world()
        .resource::<client::media::ClientMediaStatus>();
    assert!(media.is_reading(), "the held atlas is still to come");
    let released = held.release_damaged();
    let begun = std::time::Instant::now();
    while hud(&harness).failure_setup.is_none() {
        assert!(
            begun.elapsed() < battle_harness::HANG_LIMIT,
            "the damage must be found: no failure reached the HUD"
        );
        std::thread::sleep(Duration::from_millis(1));
        harness.app.update();
    }
    released.join().expect("the held atlas was read");
    let media = harness
        .app
        .world()
        .resource::<client::media::ClientMediaStatus>();
    let failure = media.failure_text().expect("a reason");
    assert!(failure.contains(file.as_str()), "{failure} names {file}");
    assert!(session(&harness).world().is_some(), "the match had begun");
    assert_eq!(hud(&harness).reset, None, "a new world cannot repair it");

    std::fs::copy(assets().join("textures").join(file), own).unwrap();
    let button = hud(&harness).failure_setup.unwrap().center();
    harness.click_during_failure(Vec2::new(button.x, button.y));
    harness.app.update();
    harness.step(2);
    assert_in_setup(&mut harness);
    assert_eq!(hud(&harness).failure, None);
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
}

/// A map picture that breaks after the map was checked ends the load instead of keeping the
/// loading screen up.
#[cfg(unix)]
#[test]
fn an_undecodable_map_picture_ends_the_load() {
    let catalog = assets().join("catalog/map_entity_visuals.ron");
    let visuals: client::runtime_battle::MapVisualCatalog =
        ron::from_str(&std::fs::read_to_string(catalog).unwrap()).unwrap();
    let sprite = Path::new(&visuals.gas.sprites[0]).to_owned();
    let file = sprite.file_name().unwrap().to_str().unwrap().to_owned();
    let directory = sprite.parent().unwrap().file_name().unwrap();
    let root = root_with_own_textures(directory.to_str().unwrap(), std::slice::from_ref(&file));
    let mut harness = Harness::boot_setup(root.path());
    choose(&mut harness, 0, 1, 0);
    let button = controls(&harness).start;
    press(&mut harness, button);
    // The bar moves once the definition, and with it the picture, has been checked.
    let progress = |harness: &Harness| {
        let load = harness.app.world().resource::<MatchLoad>();
        load.progress().map(|now| now.fraction)
    };
    while progress(&harness).is_none_or(|fraction| fraction <= 0.0) {
        assert_eq!(setup(&harness).notice, None);
        harness.app.update();
    }
    let path = root.path().join(&sprite);
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..64]).unwrap();
    harness.finish_loading();
    harness.step(2);
    assert_in_setup(&mut harness);
    assert_blames(&harness, &[file]);
}

/// The first theme of the catalog file `name` a second time as `other`. `entry` is where the
/// theme begins in it, up to and including its slug, and `end` closes the list of themes.
#[cfg(unix)]
fn with_second_theme(name: &str, entry: &str, end: &str, theme: &str, other: &str) -> String {
    let text = std::fs::read_to_string(assets().join("catalog").join(name)).unwrap();
    let from = text.find(entry).expect("the theme's entry");
    let to = text.rfind(end).expect("the end of the themes");
    let second = text[from..to].replacen(theme, other, 1);
    format!("{}{second}{}", &text[..to], &text[to..])
}

/// A match on the theme of the match before uses its textures again, although another theme is being
/// prepared because its map was looked at.
#[cfg(unix)]
#[test]
fn a_look_at_a_map_of_another_theme_does_not_cost_the_kept_textures() {
    const OTHER: &str = "another_theme";
    let map = definition_map();
    let theme = map.metadata.theme.clone();
    let root = tempfile::tempdir().expect("temporary root");
    link_all_but(&assets(), root.path(), &["maps", "catalog"]);
    let catalog = root.path().join("catalog");
    let maps = root.path().join("maps");
    std::fs::create_dir(&catalog).unwrap();
    std::fs::create_dir(&maps).unwrap();
    let own = ["terrain_themes.ron", "doodads.ron"];
    link_all_but(&assets().join("catalog"), &catalog, &own);
    let entry = format!("        (\n            slug: \"{theme}\"");
    let themes = with_second_theme(own[0], &entry, "    ],\n)", &theme, OTHER);
    std::fs::write(catalog.join(own[0]), themes).unwrap();
    let entry = format!("        \"{theme}\": (");
    let doodads = with_second_theme(own[1], &entry, "    },\n)", &theme, OTHER);
    std::fs::write(catalog.join(own[1]), doodads).unwrap();
    let mut other = map.clone();
    other.metadata.theme = OTHER.into();
    for (name, map) in [("a.scmap.ron", &map), ("b.scmap.ron", &other)] {
        std::fs::write(maps.join(name), map.to_ron_string().unwrap()).unwrap();
    }

    let mut harness = Harness::boot_setup(root.path());
    choose(&mut harness, 0, 1, 0);
    start(&mut harness);
    let ground = |harness: &Harness| {
        let world = harness.app.world();
        let material = &world.resource::<TerrainMaterialHandle>().0;
        let material = world.resource::<Assets<TerrainMaterial>>().get(material);
        material.expect("a ground").extension.albedo.id()
    };
    let first = ground(&harness);
    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    let button = hud(&harness).menu_setup;
    press(&mut harness, button);
    harness.step(2);
    let row = controls(&harness).maps[1];
    press(&mut harness, Some(row));
    harness.step(1);
    assert_eq!(setup(&harness).chosen_theme(), Some(OTHER));
    let row = controls(&harness).maps[0];
    press(&mut harness, Some(row));
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
    assert_eq!(ground(&harness), first);
    let kept = harness.app.world().resource::<KeptTextures>();
    assert!(kept.holds(&theme) && !kept.holds(OTHER));
}

/// `map` with `extra` columns and rows repeated from its east and north edges. A layer's first
/// row is the northmost, with the highest `y`, so every authored cell keeps its coordinates.
#[cfg(unix)]
fn widened(mut map: MapFile, extra: u32) -> MapFile {
    map.width += extra;
    map.height += extra;
    for layer in [
        &mut map.levels,
        &mut map.terrain,
        &mut map.ramps,
        &mut map.flags,
    ] {
        for row in layer.iter_mut() {
            let edge = row.chars().last().unwrap();
            row.extend(std::iter::repeat_n(edge, extra as usize));
        }
        let edge = layer.first().unwrap().clone();
        layer.splice(0..0, std::iter::repeat_n(edge, extra as usize));
    }
    map
}

#[cfg(unix)]
#[test]
fn invalid_maps_are_explained_and_the_next_match_can_be_on_a_larger_map() {
    let root = root_with_own_maps();
    let maps = root.path().join("maps");
    let write = |name: &str, map: &MapFile| {
        std::fs::write(maps.join(name), map.to_ron_string().unwrap()).unwrap();
    };
    let shipped = definition_map();
    write("a_small.scmap.ron", &shipped);
    write("b_large.scmap.ron", &widened(shipped.clone(), 24));
    let mut unthemed = shipped;
    unthemed.metadata.theme = "no_such_theme".into();
    write("c_unthemed.scmap.ron", &unthemed);
    std::fs::write(maps.join("d_broken.scmap.ron"), "(").unwrap();

    let mut harness = Harness::boot_setup(root.path());
    assert_eq!(setup(&harness).content.maps.len(), 3);
    let problems = &setup(&harness).content.problems;
    assert!(
        matches!(&problems[..], [one] if one.contains("d_broken")),
        "{problems:?}"
    );
    assert!(controls(&harness).problems.is_some(), "and shown");

    // The unknown theme is only found when the match is built: the screen stays and says so.
    choose(&mut harness, 0, 1, 2);
    start(&mut harness);
    assert_in_setup(&mut harness);
    let failure = setup(&harness).notice.clone().expect("a reason");
    assert!(failure.contains("no_such_theme"), "{failure}");
    assert!(controls(&harness).notice.is_some(), "and shown");

    choose(&mut harness, 0, 1, 0);
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
    assert_eq!(setup(&harness).notice, None);
    let small = harness.world().map.width();

    let button = hud(&harness).menu;
    press(&mut harness, button);
    harness.step(2);
    let button = hud(&harness).menu_setup;
    press(&mut harness, button);
    harness.step(2);
    choose(&mut harness, 1, 0, 1);
    start(&mut harness);
    assert_plays_the_choices(&mut harness);
    assert_eq!(harness.world().map.width(), small + 24);
}

/// The map of the shipped skirmish.
#[cfg(unix)]
fn definition_map() -> MapFile {
    let definition = BattleDefinition::load(&assets(), Path::new(SKIRMISH_SCENARIO)).unwrap();
    MapFile::load(&assets().join(definition.scenario.map)).unwrap()
}

/// The live materials of Bevy's standard kind, each of which holds six samplers on the GPU.
fn standard_materials(harness: &Harness) -> usize {
    harness
        .app
        .world()
        .resource::<Assets<StandardMaterial>>()
        .len()
}
