//! The production client without a window, driven by the events a window backend would send.
//!
//! # Responsibility
//! Boots the real [`client::ClientAppPlugin`] on a real scenario, then offers the keyboard, mouse
//! and cursor gestures that integration tests are written in, plus read-only views of the
//! simulation they assert on.
//!
//! # How tests use it
//! Include it with `#[path = "support/battle_harness.rs"]`. Each test binary uses a subset, so the
//! including module allows `dead_code`, as it does for `gpu_run.rs`.
//!
//! # Limits
//! There is no window and no renderer. Bevy's input, egui, camera and scheduling systems all run,
//! but pixels are not drawn and the operating system delivers nothing. Rendered results must be
//! checked by their ECS visibility and material uniforms.
//!
//! # Invariants
//! - `Harness::step` fails the test on the frame a battle failure appears, so no test can pass
//!   across a fatal media or simulation error.
//! - Gestures reach the client only as Bevy events, each pointer event both as its own event and
//!   as its `WindowEvent` copy, in the order winit sends them (plan
//!   `2026-12-03-harvest-yields-to-queued-orders` D-7: right presses are read from the ordered
//!   `WindowEvent`s). Only the setup helpers (`look_at`, `resume`,
//!   `pause`, `world_mut`) write state directly, and none of them issues an order.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::render::settings::{RenderCreation, WgpuSettings};
use bevy::render::RenderPlugin;
use bevy::time::TimeUpdateStrategy;
use bevy::window::{PrimaryWindow, WindowEvent};
use bevy::winit::WinitPlugin;
use client::battle_input::order_marker::{OrderMarker, OrderMarkerKind};
use client::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use client::battle_selection::BattleSelection;
use client::bubble_shader::{BubbleDomeMaterial, BubbleInstance, FLAG_SELECTED};
use client::indicators::{GroundRingMarker, OverheadBarRootMarker, SelectionRingMaterial};
use client::input_policy::world_to_window;
use client::runtime_battle::{BattleDefinition, MatchLoad, DEFAULT_BATTLE_SCENARIO};
use client::scene_controller::LiveBattleBubble;
use client::{LabState, ResolvedAssetsRoot, RtsCamera};
use sim_core::SimWorld;
use sim_map::CellFlags;
use sim_types::{
    Concealment, EntityId, MoverType, PlayerId, PlayerSlot, SimScalar, SimVec2, UnitTypeId,
};

/// Owner of the armies driven by these tests: the scenario's first participant.
pub const LOCAL_PLAYER: PlayerId = PlayerId(0);

/// Real time after which a wait for loading threads is taken for a hang. It is far beyond what a
/// debug build on a busy software renderer takes, so that only a hang reaches it.
pub const HANG_LIMIT: Duration = Duration::from_mins(10);

/// Frames after the last atlas is read that upload what still waits in the renderer's queue.
const UPLOAD_FRAMES: usize = 16;

/// Camera distance that fits a starting army on screen, in world units.
const OVERVIEW_DISTANCE: f32 = 26.0;

/// One input of a frame of [`Harness::play_slowly`]; positions are logical window pixels.
#[derive(Debug, Clone, Copy)]
pub enum PointerInput {
    /// The cursor moves here.
    To(Vec2),
    /// The left button goes down.
    Down,
    /// The left button goes up.
    Up,
    /// The right button goes down.
    RightDown,
    /// The right button goes up.
    RightUp,
    /// The middle button goes down.
    MiddleDown,
    /// The middle button goes up.
    MiddleUp,
    /// The wheel turns by this many lines.
    Wheel(f32),
    /// A key goes down.
    KeyDown(KeyCode),
    /// A key goes up.
    KeyUp(KeyCode),
    /// A key goes down and up.
    Tap(KeyCode),
}

/// A production client with no window or renderer, driven by real input events.
pub struct Harness {
    /// The running application, for assertions on any of its resources.
    pub app: App,
}

pub fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

impl Harness {
    /// Boots the production client on the default battle, paused.
    pub fn boot(mode: client::ClientMode) -> Self {
        Self::boot_scenario(mode, DEFAULT_BATTLE_SCENARIO)
    }

    /// Boots the production client on `scenario`, a path beneath the assets root, paused.
    pub fn boot_scenario(mode: client::ClientMode, scenario: &str) -> Self {
        Self::boot_root(&assets(), mode, scenario)
    }

    /// Boots the production client on `scenario`, a path beneath the assets root `directory`.
    ///
    /// The real loader reads `directory`, so a temporary root is held to the same rules as the
    /// shipped one.
    pub fn boot_root(directory: &Path, mode: client::ClientMode, scenario: &str) -> Self {
        Self::boot_root_with(directory, mode, scenario, |_| {})
    }

    /// Boots as [`Self::boot_root`], letting `configure` insert resources before the first
    /// update (an explicit effect vocabulary, for example).
    pub fn boot_root_with(
        directory: &Path,
        mode: client::ClientMode,
        scenario: &str,
        configure: impl FnOnce(&mut App),
    ) -> Self {
        let root = ResolvedAssetsRoot::from_directory(directory).expect("assets root");
        let definition =
            BattleDefinition::load(root.as_path(), scenario.as_ref()).expect("battle scenario");
        let mut app = App::new();
        app.insert_resource(client::CatalogResource(definition.catalogs.units.clone()))
            .insert_resource(definition.palette.clone())
            .insert_resource(definition);
        let mut harness = Self::boot_app(app, &root, mode, configure);
        harness.start_south();
        harness
    }

    /// Puts the starting units on the open side of their halls ([`sim_fixtures::start_south`]) and
    /// presents them there: most tests click, walk and stage fights on bare ground about them.
    ///
    /// The session is built again as the client builds it, before its first tick; the camera, which
    /// looks at the base and not at its units, stays. A battle that failed to start stays as it is. [`Self::boot_setup`] keeps the real start.
    pub fn start_south(&mut self) {
        let app = self.app.world_mut();
        let definition = app.resource::<BattleDefinition>();
        let Ok(mut battle) = definition.instantiate() else {
            return;
        };
        for slot in PlayerSlot::ALL {
            sim_fixtures::start_south(&mut battle, slot.id());
        }
        let metadata = CommittedBattleMetadata::from_definition(definition).expect("a battle");
        let opponents = definition.start_opponents();
        let mut session = app.resource_mut::<BattleSession>();
        let Some(generation) = session.commands.generation() else {
            return;
        };
        *session = BattleSession::prepare(generation, &mut battle, metadata)
            .expect("the committed battle builds again")
            .with_opponents(opponents)
            .with_world(battle);
        self.step(4);
    }

    /// Boots the production client into the setup screen on the assets root `directory`, as
    /// `--play` does.
    pub fn boot_setup(directory: &Path) -> Self {
        Self::boot_setup_with(directory, |_| {})
    }

    /// Boots as [`Self::boot_setup`], letting `configure` change the client before its first update.
    pub fn boot_setup_with(directory: &Path, configure: impl FnOnce(&mut App)) -> Self {
        let root = ResolvedAssetsRoot::from_directory(directory).expect("assets root");
        let mut app = App::new();
        client::skirmish::insert_rules(&mut app, &root).expect("rules and palette");
        Self::boot_app(app, &root, client::ClientMode::SkirmishSetup, configure)
    }

    /// Finishes booting `app`, which holds what its mode starts from: a battle or the rules.
    fn boot_app(
        mut app: App,
        root: &ResolvedAssetsRoot,
        mode: client::ClientMode,
        configure: impl FnOnce(&mut App),
    ) -> Self {
        app.insert_resource(root.clone())
            .add_plugins(
                client::presentation::GamePresentationPlugins
                    .set(RenderPlugin {
                        render_creation: RenderCreation::Automatic(WgpuSettings {
                            backends: None,
                            ..default()
                        }),
                        ..default()
                    })
                    .set(AssetPlugin {
                        file_path: root.bevy_file_path().expect("asset path").into(),
                        ..default()
                    })
                    .set(WindowPlugin {
                        primary_window: Some(Window {
                            resolution: (1280.0_f32, 720.0_f32).into(),
                            ..default()
                        }),
                        ..default()
                    })
                    .disable::<WinitPlugin>()
                    .disable::<bevy::log::LogPlugin>(),
            )
            .add_plugins(bevy_egui::EguiPlugin)
            .add_plugins(client::ClientAppPlugin {
                mode,
                max_frames: None,
                screenshot_out: None,
            })
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                40,
            )));
        configure(&mut app);
        app.finish();
        app.cleanup();
        app.world_mut().resource_mut::<LabState>().battle_paused = true;
        let mut harness = Self { app };
        harness.step(4);
        harness
    }

    /// Boots the default battle with the local army in view.
    pub fn battle() -> Self {
        let mut harness = Self::boot(client::ClientMode::LiveBattle);
        harness.frame_army();
        harness
    }

    pub fn step(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.update();
            let lab = self.app.world().resource::<LabState>();
            assert_eq!(lab.battle_failure, None, "the battle must keep running");
        }
    }

    pub fn resume(&mut self) {
        self.app
            .world_mut()
            .resource_mut::<LabState>()
            .battle_paused = false;
    }

    pub fn pause(&mut self) {
        self.app
            .world_mut()
            .resource_mut::<LabState>()
            .battle_paused = true;
        self.step(2);
    }

    pub fn world(&self) -> &SimWorld {
        self.app
            .world()
            .resource::<BattleSession>()
            .world()
            .expect("committed battle")
    }

    pub fn world_mut(&mut self) -> &mut SimWorld {
        self.app
            .world_mut()
            .resource_mut::<BattleSession>()
            .into_inner()
            .world_mut()
            .expect("committed battle")
    }

    /// Draws the creep of every faction without a creep look in the shipped look, as a
    /// `factions.ron` row naming it would (plan `2026-12-16-per-faction-creep` D-2): for a test
    /// that gives a row of such a faction a creep source in memory, after start-up resolved the
    /// looks. A setup helper, like [`Self::world_mut`].
    pub fn draw_unlooked_creep_in_the_shipped_look(&mut self) {
        let factions: Vec<_> = self
            .world()
            .catalog
            .factions()
            .factions()
            .map(|def| def.faction_id)
            .collect();
        let mut looks = self
            .app
            .world_mut()
            .resource_mut::<client::creep::look::CreepLooks>();
        let shipped = looks.layers()[0].name.clone();
        for faction in factions {
            if looks.layer_of(faction).is_none() {
                looks
                    .map_faction(faction, &shipped)
                    .expect("the shipped look is a layer");
            }
        }
    }

    /// A presentable burrowing unit type and its burrowed mode's name, see [`burrower`].
    pub fn burrower(&mut self) -> (UnitTypeId, String) {
        burrower(self.world_mut(), &assets())
    }

    /// A shipped mobile detector.
    pub fn detector(&self) -> UnitTypeId {
        self.world()
            .catalog
            .archetypes()
            .find(|arch| arch.is_detector() && arch.default_locomotion.max_speed > SimScalar::ZERO)
            .expect("the shipped catalog has a mobile detector")
            .unit_type_id
    }

    /// Spawns a [`Self::burrower`] of `owner` at `place`, hidden as `concealment`, and returns it.
    ///
    /// Burrowed, it stands in its burrowed mode as the end of the mode's channel leaves it, but
    /// without the mode's weapon, so it cannot fight and change what is on screen. Cloaked, it
    /// keeps its default stance, which has no weapon either.
    pub fn spawn_concealed(
        &mut self,
        owner: PlayerId,
        place: Vec2,
        concealment: Concealment,
    ) -> EntityId {
        let (unit_type, mode) = self.burrower();
        let world = self.world_mut();
        let id = world
            .spawn_unit(unit_type, owner, sim_position(place))
            .expect("open ground");
        let unit = world.entities.get_mut(&id).expect("just spawned");
        match concealment {
            Concealment::None => {}
            Concealment::Cloaked => unit.is_cloaked = true,
            Concealment::Burrowed => {
                unit.is_cloaked = true;
                unit.active_mode = Some(mode);
                unit.is_immobile = true;
                unit.unpushable = true;
            }
        }
        id
    }

    /// The concealment the bubble of unit `id` was last synchronized with.
    pub fn published_concealment(&mut self, id: EntityId) -> Concealment {
        let world = self.app.world_mut();
        world
            .query_filtered::<&BubbleInstance, With<LiveBattleBubble>>()
            .iter(world)
            .find(|bubble| bubble.0.entity_id == id)
            .map(|bubble| bubble.0.concealment)
            .expect("unit must have a bubble")
    }

    pub fn selection(&self) -> &BattleSelection {
        self.app.world().resource::<BattleSelection>()
    }

    pub fn window(&mut self) -> Entity {
        self.app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(self.app.world())
    }

    /// Mobile armed units of the local player, ordered by ID.
    pub fn local_army(&self) -> Vec<EntityId> {
        let world = self.world();
        world
            .entities
            .values()
            .filter(|unit| {
                let armed = world.catalog.get(unit.unit_type_id).is_ok_and(|archetype| {
                    archetype.weapon.is_some() || archetype.ground_weapon.is_some()
                });
                unit.owner == LOCAL_PLAYER && !unit.is_immobile && armed
            })
            .map(|unit| unit.id)
            .collect()
    }

    pub fn enemy_units(&self) -> Vec<EntityId> {
        self.world()
            .entities
            .values()
            .filter(|unit| unit.owner != LOCAL_PLAYER && !unit.is_immobile)
            .map(|unit| unit.id)
            .collect()
    }

    pub fn local_structure(&self) -> EntityId {
        self.world()
            .entities
            .values()
            .find(|unit| unit.owner == LOCAL_PLAYER && unit.is_immobile)
            .expect("the scenario gives each player a base")
            .id
    }

    /// Points the camera at the local army, from high enough to see all of it.
    pub fn frame_army(&mut self) {
        let army = self.local_army();
        let center = army
            .iter()
            .map(|id| self.simulated_position(*id))
            .sum::<Vec2>()
            / army.len() as f32;
        self.look_at(center);
    }

    pub fn look_at(&mut self, target: Vec2) {
        let world = self.app.world_mut();
        let mut cameras = world.query::<&mut RtsCamera>();
        let mut camera = cameras.single_mut(world);
        camera.target = target;
        camera.distance = OVERVIEW_DISTANCE;
        // The look height eases over several frames, and a test should not start mid-ease.
        self.step(40);
    }

    /// Points the camera at unit `id`.
    pub fn look_at_unit(&mut self, id: EntityId) {
        let position = self.simulated_position(id);
        self.look_at(position);
    }

    /// Current simulated position, in world units on the map plane.
    pub fn simulated_position(&self, id: EntityId) -> Vec2 {
        let position = self.world().entities[&id].position;
        Vec2::new(position.x.to_f32(), position.y.to_f32())
    }

    /// Window position showing world point `point`.
    pub fn screen_position(&mut self, point: Vec3) -> Vec2 {
        let world = self.app.world_mut();
        let (camera, transform) = world
            .query_filtered::<(&Camera, &GlobalTransform), With<RtsCamera>>()
            .single(world);
        world_to_window(camera, transform, point).expect("point must be in front of the camera")
    }

    /// The world-space ray of the RTS camera through window (or canvas) position `position`, in
    /// logical pixels from the top-left corner (a pixel's centre is its index plus one half): the
    /// inverse of [`Self::screen_position`]. The camera's viewport may not start at the window's
    /// corner (the battle view leaves room for its side panel), so the position is moved into
    /// the viewport first.
    pub fn pixel_ray(&mut self, position: Vec2) -> Ray3d {
        let world = self.app.world_mut();
        let (camera, transform) = world
            .query_filtered::<(&Camera, &GlobalTransform), With<RtsCamera>>()
            .single(world);
        let origin = camera
            .logical_viewport_rect()
            .map_or(Vec2::ZERO, |rect| rect.min);
        camera
            .viewport_to_world(transform, position - origin)
            .expect("the position lies in the camera's viewport")
    }

    /// Window position showing the center of unit `id`'s bubble.
    pub fn unit_on_screen(&mut self, id: EntityId) -> Vec2 {
        let world = self.app.world_mut();
        // A unit's own bubble, never the still image an attack snapshot draws of it.
        let point = world
            .query_filtered::<(&GlobalTransform, &BubbleInstance), With<LiveBattleBubble>>()
            .iter(world)
            .find(|(_, bubble)| bubble.0.entity_id == id)
            .map(|(transform, _)| transform.translation())
            .expect("unit must have a bubble");
        self.screen_position(point)
    }

    /// Map position of the ground shown at window position `position`, on ground as high as that
    /// under the camera's target.
    pub fn ground_under(&mut self, position: Vec2) -> Vec2 {
        let ray = self.pixel_ray(position);
        let world = self.app.world_mut();
        let target = world.query::<&RtsCamera>().single(world).target;
        let height = self
            .world()
            .map
            .terrain_altitude_scalar(sim_position(target))
            .to_f32();
        let along = (height - ray.origin.y) / ray.direction.y;
        let point = ray.get_point(along);
        Vec2::new(point.x, point.z)
    }

    /// Window position showing the ground at map position `position`.
    pub fn ground_on_screen(&mut self, position: Vec2) -> Vec2 {
        let altitude = self
            .world()
            .map
            .terrain_altitude_scalar(sim_position(position))
            .to_f32();
        self.screen_position(Vec3::new(position.x, altitude, position.y))
    }

    pub fn move_cursor(&mut self, position: Vec2) {
        let window = self.window();
        self.app
            .world_mut()
            .query::<&mut Window>()
            .single_mut(self.app.world_mut())
            .set_cursor_position(Some(position));
        self.queue_cursor(window, position);
        self.step(1);
    }

    /// Queues a cursor move for the next frame as winit delivers it: the event and its
    /// `WindowEvent` copy.
    pub fn queue_cursor(&mut self, window: Entity, position: Vec2) {
        let moved = CursorMoved {
            window,
            position,
            delta: None,
        };
        self.app.world_mut().send_event(moved.clone());
        self.app
            .world_mut()
            .send_event(WindowEvent::CursorMoved(moved));
    }

    /// Queues a button change for the next frame as winit delivers it: the event and its
    /// `WindowEvent` copy.
    pub fn queue_mouse(&mut self, button: MouseButton, state: ButtonState) {
        let window = self.window();
        let input = MouseButtonInput {
            button,
            state,
            window,
        };
        self.app.world_mut().send_event(input);
        self.app
            .world_mut()
            .send_event(WindowEvent::MouseButtonInput(input));
    }

    pub fn send_mouse(&mut self, button: MouseButton, state: ButtonState) {
        self.queue_mouse(button, state);
        self.step(1);
    }

    /// Right-clicks each of `positions` within one rendered frame, as a player can at a low
    /// frame rate: every press and release with the cursor moves between them, then one frame.
    /// The window's cursor ends at the last position, as winit leaves it.
    pub fn right_clicks_in_one_frame(&mut self, positions: &[Vec2]) {
        let window = self.window();
        for &position in positions {
            self.queue_cursor(window, position);
            self.queue_mouse(MouseButton::Right, ButtonState::Pressed);
            self.queue_mouse(MouseButton::Right, ButtonState::Released);
        }
        if let Some(&last) = positions.last() {
            self.app
                .world_mut()
                .query::<&mut Window>()
                .single_mut(self.app.world_mut())
                .set_cursor_position(Some(last));
        }
        self.step(1);
    }

    /// Plays `frames`, each a rendered frame `frame_ms` long holding its inputs in order, then
    /// lets the interface catch up. The window's cursor ends each frame at its last position, as
    /// winit leaves it.
    pub fn play_slowly(&mut self, frame_ms: u64, frames: &[&[PointerInput]]) {
        self.app
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                frame_ms,
            )));
        let window = self.window();
        for frame in frames {
            for &input in *frame {
                match input {
                    PointerInput::To(position) => {
                        self.app
                            .world_mut()
                            .query::<&mut Window>()
                            .single_mut(self.app.world_mut())
                            .set_cursor_position(Some(position));
                        self.queue_cursor(window, position);
                    }
                    PointerInput::Down => self.queue_mouse(MouseButton::Left, ButtonState::Pressed),
                    PointerInput::Up => self.queue_mouse(MouseButton::Left, ButtonState::Released),
                    PointerInput::RightDown => {
                        self.queue_mouse(MouseButton::Right, ButtonState::Pressed);
                    }
                    PointerInput::RightUp => {
                        self.queue_mouse(MouseButton::Right, ButtonState::Released);
                    }
                    PointerInput::MiddleDown => {
                        self.queue_mouse(MouseButton::Middle, ButtonState::Pressed);
                    }
                    PointerInput::MiddleUp => {
                        self.queue_mouse(MouseButton::Middle, ButtonState::Released);
                    }
                    PointerInput::Wheel(lines) => self.queue_wheel(lines),
                    PointerInput::KeyDown(key) => self.queue_key(key, ButtonState::Pressed),
                    PointerInput::KeyUp(key) => self.queue_key(key, ButtonState::Released),
                    PointerInput::Tap(key) => {
                        self.queue_key(key, ButtonState::Pressed);
                        self.queue_key(key, ButtonState::Released);
                    }
                }
            }
            self.step(1);
        }
        self.step(8);
    }

    pub fn click(&mut self, button: MouseButton, position: Vec2) {
        self.move_cursor(position);
        self.send_mouse(button, ButtonState::Pressed);
        self.send_mouse(button, ButtonState::Released);
    }

    /// [`Self::click`] with the left button, without the check that fails a test on a battle failure.
    pub fn click_during_failure(&mut self, position: Vec2) {
        let window = self.window();
        self.app
            .world_mut()
            .query::<&mut Window>()
            .single_mut(self.app.world_mut())
            .set_cursor_position(Some(position));
        self.queue_cursor(window, position);
        self.app.update();
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.queue_mouse(MouseButton::Left, state);
            self.app.update();
        }
    }

    /// Whether a match is loading under the loading screen.
    pub fn is_loading(&self) -> bool {
        let load = self.app.world().resource::<MatchLoad>();
        load.covers_window() || load.rematch_requested()
    }

    /// Runs frames until no match is loading any more, and stops on the frame that ends the load.
    ///
    /// The match is prepared on threads, which take their time while frames go by, so the wait is
    /// bounded by the clock and not by a frame count.
    pub fn finish_loading(&mut self) {
        let begun = std::time::Instant::now();
        while self.is_loading() {
            assert!(
                begun.elapsed() < HANG_LIMIT,
                "the match never loaded; after {HANG_LIMIT:?} it is still at {:?}",
                self.app.world().resource::<MatchLoad>().progress()
            );
            std::thread::sleep(Duration::from_millis(1));
            self.app.update();
        }
    }

    /// Wears the 3D look and stops on the first frame drawn in it.
    ///
    /// A thread reads the models and the renderer builds their pipelines while frames go by, so the wait
    /// is bounded by the clock and not by a frame count.
    pub fn wear_models(&mut self) {
        use client::unit_models::{drawable::ModelsDrawable, UnitModels};
        *self.app.world_mut().resource_mut() = client::bubble_look::BubbleLook::Models;
        let begun = std::time::Instant::now();
        loop {
            let world = self.app.world();
            let drawable = world.get_resource::<ModelsDrawable>();
            let read = world.contains_resource::<UnitModels>();
            if read && drawable.is_none_or(ModelsDrawable::get) {
                break;
            }
            assert!(
                self.app.should_exit().is_none(),
                "the app ended while the models loaded; its log says why"
            );
            assert!(
                begun.elapsed() < HANG_LIMIT,
                "the models never loaded; after {HANG_LIMIT:?} still missing: {}",
                if read {
                    "the renderer's pipelines (ModelsDrawable)"
                } else {
                    "UnitModels, which the reading thread delivers"
                }
            );
            std::thread::sleep(Duration::from_millis(1));
            self.step(1);
        }
        self.step(1);
    }

    /// Runs frames until every atlas of the working set is read and uploaded.
    ///
    /// Threads read the atlases while frames go by and only a few arrive a frame, so the wait is
    /// bounded by the clock and not by a frame count. The game's clock stands still meanwhile:
    /// how long the reading took shows in no picture.
    pub fn finish_media(&mut self) {
        let was_paused = self.app.world().resource::<Time<Virtual>>().is_paused();
        self.app.world_mut().resource_mut::<Time<Virtual>>().pause();
        let begun = std::time::Instant::now();
        while self
            .app
            .world()
            .resource::<client::media::ClientMediaStatus>()
            .is_reading()
        {
            assert!(
                begun.elapsed() < HANG_LIMIT,
                "the media never finished loading; after {HANG_LIMIT:?} atlases are still being \
                 read, first uploads outstanding: {:?}",
                self.app
                    .world()
                    .resource::<client::media::ClientMediaStatus>()
                    .first_reads_pending()
            );
            std::thread::sleep(Duration::from_millis(1));
            self.step(1);
        }
        self.step(UPLOAD_FRAMES);
        if !was_paused {
            self.app
                .world_mut()
                .resource_mut::<Time<Virtual>>()
                .unpause();
        }
    }

    /// Clicks `Play again` on the result window and stops on the frame that commits the new match,
    /// which has loaded in the background. A match that cannot be built again fails the test.
    pub fn play_again(&mut self) {
        let hud = self
            .app
            .world()
            .resource::<client::battle_hud::HudGeometry>();
        let button = hud.play_again.expect("the result window offers a rematch");
        let generation = |harness: &Self| {
            let session = harness.app.world().resource::<BattleSession>();
            session.commands.generation()
        };
        let finished = generation(self);
        self.click(
            MouseButton::Left,
            Vec2::new(button.center().x, button.center().y),
        );
        assert!(self.is_loading(), "the click must start a load");
        assert_eq!(generation(self), finished, "and the old match stays");
        self.finish_loading();
        let lab = self.app.world().resource::<LabState>();
        assert_eq!(lab.battle_failure, None, "the match must load again");
        assert_ne!(generation(self), finished, "a new session is committed");
    }

    pub fn drag(&mut self, from: Vec2, to: Vec2) {
        self.move_cursor(from);
        self.send_mouse(MouseButton::Left, ButtonState::Pressed);
        self.move_cursor((from + to) * 0.5);
        self.move_cursor(to);
        self.send_mouse(MouseButton::Left, ButtonState::Released);
    }

    /// Queues a key change for the next frame as winit delivers it: the event and its
    /// `WindowEvent` copy.
    pub fn queue_key(&mut self, key_code: KeyCode, state: ButtonState) {
        self.queue_typed(key_code, Key::Unidentified(NativeKey::Unidentified), state);
    }

    /// [`Self::queue_key`] for a key that means `logical_key` in a text field.
    pub fn queue_typed(&mut self, key_code: KeyCode, logical_key: Key, state: ButtonState) {
        let input = KeyboardInput {
            key_code,
            logical_key,
            state,
            repeat: false,
            window: self.window(),
        };
        self.app.world_mut().send_event(input.clone());
        self.app
            .world_mut()
            .send_event(WindowEvent::KeyboardInput(input));
    }

    /// Queues a turn of the wheel by `lines` as winit delivers it: the event and its
    /// `WindowEvent` copy.
    pub fn queue_wheel(&mut self, lines: f32) {
        let wheel = MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.0,
            y: lines,
            window: self.window(),
        };
        self.app.world_mut().send_event(wheel);
        self.app
            .world_mut()
            .send_event(WindowEvent::MouseWheel(wheel));
    }

    pub fn send_key(&mut self, key_code: KeyCode, state: ButtonState) {
        self.queue_key(key_code, state);
        self.step(1);
    }

    pub fn tap_key(&mut self, key: KeyCode) {
        self.send_key(key, ButtonState::Pressed);
        self.send_key(key, ButtonState::Released);
    }

    pub fn with_key_held(&mut self, modifier: KeyCode, action: impl FnOnce(&mut Self)) {
        self.send_key(modifier, ButtonState::Pressed);
        action(self);
        self.send_key(modifier, ButtonState::Released);
    }

    /// Left-clicks unit `id` and returns the window position clicked.
    pub fn select(&mut self, id: EntityId) -> Vec2 {
        let position = self.unit_on_screen(id);
        self.click(MouseButton::Left, position);
        position
    }

    /// Makes `target` take real damage in the simulation (plan `2026-12-02-small-fixes-round`
    /// N-3): `target` is made tough enough to live, a fresh unit `soldier` (a catalog slug of
    /// test data) of its opponent (player 1 for a local target, else the local player) is placed
    /// on open ground beside it and ordered to attack it, and the battle runs until `target`
    /// loses life or shields. The soldier is then killed, so it strikes no more, and the battle is
    /// paused, which presents the damage tick. Returns the simulation tick the damage landed on.
    pub fn damage(&mut self, target: EntityId, soldier: &str) -> u32 {
        let owner = self.world().entities[&target].owner;
        let opponent = if owner == LOCAL_PLAYER {
            PlayerId(1)
        } else {
            LOCAL_PLAYER
        };
        let at = self.open_ground(self.simulated_position(target), 4.5);
        let world = self.world_mut();
        let kind = world
            .catalog
            .id_by_slug(soldier)
            .expect("the catalog ships this unit");
        let attacker = world
            .spawn_unit(kind, opponent, sim_position(at))
            .expect("open ground beside the target");
        let unit = world.entities.get_mut(&target).expect("the target lives");
        unit.max_hp = SimScalar::from_i32(100_000);
        unit.hp = unit.max_hp;
        let full = unit.hp + unit.shields;
        world
            .entities
            .get_mut(&attacker)
            .expect("spawned")
            .issue_order(sim_types::UnitOrder::attack(target), false)
            .expect("an attack is admitted");
        self.resume();
        let mut frames = 0;
        let tick = loop {
            let world = self.world();
            let unit = &world.entities[&target];
            if unit.hp + unit.shields < full {
                break world.current_tick - u32::from(unit.ticks_since_last_damage);
            }
            frames += 1;
            assert!(frames < 2_000, "the soldier never damaged its target");
            self.step(1);
        };
        if let Some(unit) = self.world_mut().entities.get_mut(&attacker) {
            unit.hp = SimScalar::ZERO;
        }
        self.pause();
        tick
    }

    /// A map position `offset` from unit `id`.
    pub fn near(&self, id: EntityId, offset: Vec2) -> Vec2 {
        self.simulated_position(id) + offset
    }

    /// Walkable open ground `distance` world units from `origin`, clear of structures.
    ///
    /// The simulation redirects a destination inside a structure to the nearest free point, so a
    /// test of arrival needs one that is not.
    pub fn open_ground(&self, origin: Vec2, distance: f32) -> Vec2 {
        let map = &self.world().map;
        let open = |point: Vec2| {
            (-1..=1).all(|x: i32| {
                (-1..=1).all(|y: i32| {
                    let probe = point + Vec2::new(x as f32, y as f32);
                    map.world_to_cell(sim_position(probe))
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
        };
        (0..16)
            .map(|step| {
                origin + Vec2::from_angle(step as f32 * std::f32::consts::TAU / 16.0) * distance
            })
            .find(|point| open(*point))
            .expect("the start area must have open ground")
    }

    pub fn pending_orders(&self) -> usize {
        self.app
            .world()
            .resource::<BattleSession>()
            .commands
            .pending_len()
    }

    pub fn status(&self) -> String {
        self.app
            .world()
            .resource::<BattleSession>()
            .commands
            .status()
            .to_owned()
    }

    pub fn marker(&mut self) -> Option<(OrderMarkerKind, Vec3)> {
        let world = self.app.world_mut();
        world
            .query::<(&OrderMarker, &Transform, &Visibility)>()
            .iter(world)
            .find(|(marker, _, visibility)| {
                marker.remaining > 0.0 && **visibility != Visibility::Hidden
            })
            .map(|(marker, transform, _)| (marker.kind, transform.translation))
    }

    /// Whether unit `id` draws as selected: instance, bubble material, ring and overhead bar.
    pub fn draws_selected(&mut self, id: EntityId) -> bool {
        let world = self.app.world_mut();
        let (bubble, material, children) = world
            .query_filtered::<(
                &BubbleInstance,
                &MeshMaterial3d<BubbleDomeMaterial>,
                &Children,
            ), With<LiveBattleBubble>>()
            .iter(world)
            .find(|(bubble, _, _)| bubble.0.entity_id == id)
            .map(|(bubble, material, children)| {
                (bubble.0.selected, material.0.clone(), children.to_vec())
            })
            .expect("unit must have a bubble");
        let uniform = world
            .resource::<Assets<BubbleDomeMaterial>>()
            .get(&material)
            .expect("bubble material")
            .uniform;
        let shown = |visibility: Option<&Visibility>| {
            visibility.is_some_and(|visibility| *visibility != Visibility::Hidden)
        };
        let ring = children
            .iter()
            .find(|child| world.get::<GroundRingMarker>(**child).is_some())
            .expect("ring child");
        let bar = children
            .iter()
            .find(|child| world.get::<OverheadBarRootMarker>(**child).is_some())
            .expect("overhead bar child");
        let ring_material = world
            .get::<MeshMaterial3d<SelectionRingMaterial>>(*ring)
            .expect("ring material")
            .0
            .clone();
        let ring_uniform = world
            .resource::<Assets<SelectionRingMaterial>>()
            .get(&ring_material)
            .expect("ring material asset")
            .uniform;
        let parts = [
            bubble,
            uniform.selected == 1,
            uniform.feature_flags & FLAG_SELECTED != 0,
            shown(world.get::<Visibility>(*ring)),
            ring_uniform.is_selected == 1,
            shown(world.get::<Visibility>(*bar)),
        ];
        assert!(
            parts.iter().all(|part| *part) || parts.iter().all(|part| !part),
            "instance, material, ring and bar must agree: {parts:?}"
        );
        bubble
    }
}

pub fn sim_position(position: Vec2) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(position.x),
        SimScalar::from_num(position.y),
    )
}

// A presentable, unarmed unit type with a burrowed mode, for tests of what a concealed unit shows.
//
// The shipped burrowing unit (the Lurker analogue) has no media yet, and the client refuses to
// present a unit without media. Until it has, `burrower` takes a presentable mobile ground
// archetype that nothing on the field uses, removes its weapons in the session's catalog and
// gives it a copy of the shipped burrowed mode without the mode's weapon. Only the test world's
// catalog changes, never a file; once the shipped unit is presentable and unarmed by default, it
// is used unchanged, as `battle_mode_tests.rs` does for the same unit. Every choice is made by
// catalog properties, so no catalog identity is named.

/// Whether the client can load the media of the unit `slug`: its flipbook manifest ships.
pub fn presentable(assets: &Path, slug: &str) -> bool {
    assets
        .join("textures")
        .join(format!("{slug}.flipbook.ron"))
        .is_file()
}

/// The burrowed mode of `arch` that a player switches into without research (the Lurker
/// analogue's; the Swarm burrows of plan `2026-12-08-zerg-burrow` wait for the Burrow research),
/// if it has one: a mode marked `burrowed` that one of its switch abilities enters and no
/// upgrade of `world`'s catalog unlocks.
pub fn free_burrow<'a>(
    world: &SimWorld,
    arch: &'a sim_core::UnitArchetype,
) -> Option<&'a sim_types::UnitModeSpec> {
    arch.abilities.iter().find_map(|ability| {
        let sim_types::AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
            return None;
        };
        let mode = arch.get_mode(mode_name).filter(|mode| mode.burrowed)?;
        (!world
            .upgrade_catalog
            .unlocks_ability(&arch.slug, &ability.name))
        .then_some(mode)
    })
}

/// A presentable, unarmed unit type with a burrowed mode in `world`'s catalog, and that mode's
/// name. `assets` is the shipped asset root. The mode is one a player enters without research
/// ([`free_burrow`]).
pub fn burrower(world: &mut SimWorld, assets: &Path) -> (UnitTypeId, String) {
    let (shipped, mode) = world
        .catalog
        .archetypes()
        .find_map(|arch| {
            let mode = free_burrow(world, arch)?;
            Some((arch.clone(), mode.clone()))
        })
        .expect("the shipped catalog has a burrowing unit");
    let unarmed =
        shipped.weapon.is_none() && shipped.ground_weapon.is_none() && shipped.air_weapon.is_none();
    if unarmed && presentable(assets, &shipped.slug) {
        return (shipped.unit_type_id, mode.mode_name);
    }
    let in_use = |id: UnitTypeId| world.entities.values().any(|unit| unit.unit_type_id == id);
    let stand_in = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.default_locomotion.mover_type == MoverType::Ground
                && arch.modes.is_empty()
                && !in_use(arch.unit_type_id)
                && presentable(assets, &arch.slug)
        })
        .expect("the catalog ships a presentable ground unit nothing on the field uses")
        .unit_type_id;
    let archetype = world
        .catalog
        .get_mut(stand_in)
        .expect("invariant: the type was just found in this catalog");
    archetype.weapon = None;
    archetype.ground_weapon = None;
    archetype.air_weapon = None;
    let mut burrowed = mode.clone();
    burrowed.ground_weapon_override = None;
    archetype.modes.push(burrowed);
    (stand_in, mode.mode_name)
}

/// A temporary assets root, the shipped one but for `catalog/structures.ron`, in which the
/// structure `slug` carries the rally ability of the shipped structure with a worker rally slot
/// (plan `2026-11-25-rallies` D-1), copied as authored text, and auto-rallies that slot. Every
/// other directory links to the shipped one. The directory must outlive the harness booted from
/// it. Unix only: the mirror is made of symbolic links.
///
/// The shipped structures with two rally slots have no approved media, so a client test gives the
/// slots to a presentable structure instead; the rule read is the data, not an identity.
#[cfg(unix)]
pub fn root_with_two_rally_slots(slug: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(assets()).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "catalog" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped directory");
        }
    }
    let catalog = directory.path().join("catalog");
    std::fs::create_dir(&catalog).expect("temporary catalog directory");
    for entry in std::fs::read_dir(assets().join("catalog")).expect("shipped catalog") {
        let entry = entry.expect("shipped catalog file");
        if entry.file_name() != "structures.ron" {
            std::os::unix::fs::symlink(entry.path(), catalog.join(entry.file_name()))
                .expect("link to a shipped catalog file");
        }
    }
    let text = std::fs::read_to_string(assets().join("catalog/structures.ron"))
        .expect("shipped structures");
    // The first rally ability authored over several lines is a multi-slot one.
    let start = text
        .find("rally: Some((max_waypoints: 32, slots: [\n")
        .expect("a structure with several rally slots");
    let end = start + text[start..].find("])),").expect("a closed rally ability") + "])),".len();
    let block = &text[start..end];
    let worker_slot = block
        .lines()
        .skip(1)
        .position(|line| line.contains("used_by: Workers"))
        .expect("a worker slot");
    let row = text
        .find(&format!("slug: \"{slug}\""))
        .expect("the structure's row");
    let one_slot = "rally: Some((max_waypoints: 32, slots: [(label: \"Set Rally Point\")])),";
    let at = row
        + text[row..]
            .find(one_slot)
            .expect("the structure's one-slot rally");
    let mut edited = text.clone();
    edited.replace_range(at..at + one_slot.len(), block);
    let auto = "auto_rally: Some((radius: 6.5, kinds: [Mineral]))";
    if let Some(offset) = edited[row..at].find(auto) {
        let from = row + offset + auto.len() - 2;
        edited.insert_str(from, &format!(", slot: {worker_slot}"));
    }
    std::fs::write(catalog.join("structures.ron"), edited).expect("temporary structures");
    directory
}

/// Makes `to` a symbolic link to the file or directory `from`. Windows allows it to an
/// administrator and in developer mode only.
///
/// # Errors
/// The system's, when `from` is missing or the link cannot be made.
pub fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    // A link on Windows may hold neither `/` nor `..`, which the shipped root's path has.
    let from = std::fs::canonicalize(from)?;
    #[cfg(unix)]
    return std::os::unix::fs::symlink(from, to);
    #[cfg(windows)]
    return if from.is_dir() {
        std::os::windows::fs::symlink_dir(from, to)
    } else {
        std::os::windows::fs::symlink_file(from, to)
    };
}

/// A temporary assets root, the shipped one but for the catalog files `files` names, each
/// written with its given text (plan `2026-12-16-per-faction-creep` V-5): every other directory
/// and catalog file links to the shipped one, so nothing under `assets/` is touched. The
/// directory must outlive whatever is booted from it. The mirror is made of symbolic links ([`link`]).
pub fn root_with_catalog_files(files: &[(&str, String)]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(assets()).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "catalog" {
            link(&entry.path(), &directory.path().join(entry.file_name()))
                .expect("link to a shipped directory");
        }
    }
    let catalog = directory.path().join("catalog");
    std::fs::create_dir(&catalog).expect("temporary catalog directory");
    for entry in std::fs::read_dir(assets().join("catalog")).expect("shipped catalog") {
        let entry = entry.expect("shipped catalog file");
        let replaced = files.iter().any(|(name, _)| entry.file_name() == *name);
        if !replaced {
            link(&entry.path(), &catalog.join(entry.file_name()))
                .expect("link to a shipped catalog file");
        }
    }
    for (name, text) in files {
        std::fs::write(catalog.join(name), text).expect("temporary catalog file");
    }
    directory
}

/// A power source with structures in its field, spawned by [`PoweredBase::spawn`].
pub struct PoweredBase {
    owner: PlayerId,
    /// The power source.
    pub source: EntityId,
    source_type: UnitTypeId,
    cell: (u32, u32),
    /// The structures that draw on the source, in the order asked for.
    pub structures: Vec<EntityId>,
}

impl PoweredBase {
    /// Spawns a completed power source of `owner` some cells from `near`, and in its field one
    /// completed structure per slug of `slugs`, each of which needs power.
    pub fn spawn(harness: &mut Harness, owner: PlayerId, near: EntityId, slugs: &[&str]) -> Self {
        let origin = harness.simulated_position(near);
        let world = harness.world_mut();
        let types: Vec<UnitTypeId> = slugs
            .iter()
            .map(|slug| {
                world
                    .catalog
                    .id_by_slug(slug)
                    .unwrap_or_else(|| panic!("the catalog ships no {slug}"))
            })
            .collect();
        let network = world
            .catalog
            .get(types[0])
            .expect("invariant: the identity came from this catalog")
            .capabilities
            .power_user
            .as_ref()
            .expect("the structure draws power")
            .network;
        let source_type = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.capabilities
                    .power_sources
                    .iter()
                    .any(|source| source.network == network && !source.only_while_morphing)
            })
            .expect("the catalog has a power source")
            .unit_type_id;
        let (cx, cy) = world
            .map
            .world_to_cell(sim_position(origin))
            .expect("on the map");
        let ring = (8_i64..24).flat_map(|r| {
            [
                (r, 0),
                (0, r),
                (-r, 0),
                (0, -r),
                (r, r),
                (-r, -r),
                (r, -r),
                (-r, r),
            ]
        });
        for (dx, dy) in ring {
            let x = u32::try_from(i64::from(cx) + dx);
            let y = u32::try_from(i64::from(cy) + dy);
            let (Ok(x), Ok(y)) = (x, y) else {
                continue;
            };
            let Ok(source) = world.spawn_structure(source_type, owner, x, y) else {
                continue;
            };
            let mut structures = Vec::new();
            for &unit_type in &types {
                // Within these offsets the source's 6.5 radius covers the structure's centre.
                let found = (-4_i64..=3)
                    .flat_map(|oy| (-4_i64..=3).map(move |ox| (ox, oy)))
                    .find_map(|(ox, oy)| {
                        let x = u32::try_from(i64::from(x) + ox).ok()?;
                        let y = u32::try_from(i64::from(y) + oy).ok()?;
                        world.spawn_structure(unit_type, owner, x, y).ok()
                    });
                structures.extend(found);
            }
            if structures.len() == types.len() {
                return Self {
                    owner,
                    source,
                    source_type,
                    cell: (x, y),
                    structures,
                };
            }
            for id in structures.into_iter().chain([source]) {
                let spawned = world.entities.get_mut(&id);
                spawned.expect("invariant: spawned above").hp = SimScalar::ZERO;
            }
        }
        panic!("no room for a powered base near {origin}");
    }

    /// Destroys the source. The structures lose power on the second tick from here.
    pub fn cut(&self, harness: &mut Harness) {
        let source = harness.world_mut().entities.get_mut(&self.source);
        source.expect("the source stands").hp = SimScalar::ZERO;
    }

    /// Spawns the source anew where it stood.
    pub fn restore(&mut self, harness: &mut Harness) {
        self.source = harness
            .world_mut()
            .spawn_structure(self.source_type, self.owner, self.cell.0, self.cell.1)
            .expect("the dead source's cells are free");
    }
}
