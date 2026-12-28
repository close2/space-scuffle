//! Runtime battle scene ownership, map-object snapshots and game/lab visibility.
//!
//! A replacement scene is prepared before changing the active simulation. Terrain
//! and authored object images share the loaded map's coordinates; per-frame updates
//! mutate reusable snapshot records and billboards without rebuilding scene assets.
//!
//! Under the fog of war ([`FogField`], plan `2026-12-02-fog-of-war-presentation` D-4) each
//! billboard's colour is its tint multiplied by the fog level of its cell, so a node in fogged or
//! unexplored ground is darkened with the ground. Every billboard owns one material, created at
//! spawn, and its colour is written only when the tint or the level changed.

use crate::lab_stage::LabStageMarker;

use super::environment::CommittedBattleEnvironment;
use super::{BattleDefinition, BattleLoadError};
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::driver::PipelineError;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::fog_field::FogField;
use crate::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use crate::camera::{Framing, RtsCamera, MATCH_OPENING_DISTANCE, MAX_CAMERA_DISTANCE};
use crate::creep::look::CreepLooks;
use crate::doodads::cover::{shown_footprints, CoverRect};
use crate::doodads::{DoodadMaterial, DoodadSpawn};
use crate::fog_of_war::look::FogOfWarLook;
use crate::map_billboard::{mip_map_picture, picture_material, BillboardStand, MapVisualEntry};
use crate::opening_view::OpeningSights;
use crate::scene_controller::RenderEntityMap;
use crate::terrain::prepared::SpriteTextures;
use crate::terrain::{
    CliffShape, FogOfWarParams, ImageStore, KeptTextures, PreparedTerrain, TerrainLayers,
    TerrainMaterial, TerrainPlan,
};
use crate::{LabState, LabTab, ResolvedAssetsRoot, SelectionState};
use asset_baker::TerrainThemeError;
use bevy::asset::{AssetLoadError, LoadState};
use bevy::ecs::system::SystemParam;
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use sim_core::movement::MovementInvariant;
use sim_core::SimWorld;
use sim_map::ResourceKind;
use sim_types::{PlayerId, SimVec2};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

type BattleEffectFilter = Or<(
    With<crate::vfx::ProjectileVisual>,
    With<crate::vfx::BeamVisualComponent>,
    With<crate::vfx::MeleeSlashComponent>,
    With<crate::vfx::ShatterShard>,
)>;
type MapObjectQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static MapObject,
        &'static MeshMaterial3d<StandardMaterial>,
        &'static mut Transform,
        &'static mut Visibility,
    ),
    (Without<BattleSceneRoot>, Without<LabStageMarker>),
>;

/// Root owning precisely one loaded game terrain, light rig and authored map objects.
#[derive(Component)]
pub struct BattleSceneRoot;

/// Runtime billboard referencing one reusable map presentation record.
#[derive(Component)]
pub struct MapObject {
    index: usize,
    stand: BillboardStand,
}

impl MapObject {
    /// Position of this billboard's record in [`MapPresentation::objects`].
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }
}

/// Immutable-to-consumers presentation record for a resource or observation tower.
#[derive(Debug, Clone)]
pub struct MapObjectSnapshot {
    /// The point a click is measured from, above the object's centre on the ground, in Bevy world
    /// space.
    pub position: Vec3,
    /// Whether this object is shown and can be picked: present in the simulation or, under fog,
    /// present when the viewer last saw it.
    pub visible: bool,
    /// Whether a structure the viewer is shown stands on it, as a gas building does on its
    /// geyser: the structure's picture then takes the place of its own. It can still be picked.
    pub covered: bool,
    /// Watchtower owner, or None for neutral towers and natural resources.
    pub owner: Option<PlayerId>,
    /// True for ownership-bearing towers; natural resource artwork stays untinted.
    pub ownership_tint: bool,
    /// Width and height of its billboard, world units (ground effects leave its disc
    /// unpainted).
    pub size: f32,
}

/// Reused map-entity render snapshot, refreshed only when the simulation tick changes.
#[derive(Resource, Default)]
pub struct MapPresentation {
    /// Resource records followed by watchtower records, in authoritative map order.
    pub objects: Vec<MapObjectSnapshot>,
    /// The footprints of the structures the viewer is shown, as of [`Self::tick`]; retained.
    pub structures: Vec<CoverRect>,
    /// Last simulation tick copied into the reusable presentation buffer.
    pub tick: Option<u32>,
    /// Real authored sprite images that must finish loading before render verification.
    pub sprite_images: Vec<Handle<Image>>,
}

/// Camera presets retained independently while switching among game and showcase tabs.
#[derive(Default)]
pub struct SceneCameraState {
    last_tab: Option<LabTab>,
    battle: Option<RtsCamera>,
    lab: Option<RtsCamera>,
    swarm: Option<RtsCamera>,
}

/// Restores each tab's camera without allowing a battle map to displace hero framing, and keeps
/// a match from being viewed from farther than it opened ([`RtsCamera::max_distance`]).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn sync_scene_camera(
    lab: Res<'_, LabState>,
    mut saved: Local<'_, SceneCameraState>,
    mut cameras: Query<'_, '_, &mut RtsCamera>,
) {
    if saved.last_tab == Some(lab.current_tab) {
        return;
    }
    let Ok(mut camera) = cameras.get_single_mut() else {
        return;
    };
    match saved.last_tab {
        Some(LabTab::LiveBattle) => saved.battle = Some(camera.clone()),
        Some(LabTab::VisualLab) => saved.lab = Some(camera.clone()),
        Some(LabTab::SwarmStressTest) => saved.swarm = Some(camera.clone()),
        None => {}
    }
    let next = match lab.current_tab {
        LabTab::LiveBattle => saved.battle.clone(),
        LabTab::VisualLab => Some(saved.lab.clone().unwrap_or_else(RtsCamera::hero_framing)),
        LabTab::SwarmStressTest => Some(saved.swarm.clone().unwrap_or_default()),
    };
    if let Some(next) = next {
        *camera = next;
    }
    camera.max_distance = if lab.current_tab == LabTab::LiveBattle {
        MATCH_OPENING_DISTANCE
    } else {
        MAX_CAMERA_DISTANCE
    };
    camera.distance = camera.distance.min(camera.max_distance);
    saved.last_tab = Some(lab.current_tab);
}

/// Logs that battle setup `stage` failed with `error`, and records the failure on the Lab.
///
/// A recorded failure stops [`manage_battle_scene`] from retrying until the next reset request.
fn record_battle_failure(lab: &mut LabState, stage: &str, error: &dyn std::fmt::Display) {
    error!("{stage} failed: {error}");
    lab.battle_failure = Some(error.to_string());
}

/// Spawns one billboard per resource node, then one per watchtower, under `root`, and returns
/// the presentation records in the same order.
///
/// Each stands on the terrain of `map` at its position there.
fn spawn_map_objects(
    commands: &mut Commands<'_, '_>,
    root: Entity,
    map: &sim_map::GameMap,
    visuals: &super::MapVisualCatalog,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> MapPresentation {
    let mineral = load_map_pictures(asset_server, meshes, &visuals.mineral);
    let gas = load_map_pictures(asset_server, meshes, &visuals.gas);
    let tower_pictures = load_map_pictures(asset_server, meshes, &visuals.watchtower);
    let mut presentation = MapPresentation {
        sprite_images: [&mineral, &gas, &tower_pictures]
            .into_iter()
            .flat_map(|pictures| pictures.images.iter().cloned())
            .collect(),
        ..default()
    };
    for node in map.resources() {
        let pictures = match node.kind {
            ResourceKind::Mineral => &mineral,
            ResourceKind::Gas => &gas,
        };
        let ground = ground_at(map, node.pos);
        spawn_map_object(
            commands,
            root,
            presentation.objects.len(),
            pictures,
            node.cell,
            ground,
            materials,
        );
        presentation.objects.push(MapObjectSnapshot {
            position: ground + Vec3::Y * pictures.visual.pick_height,
            visible: node.remaining > 0,
            covered: false,
            owner: None,
            ownership_tint: false,
            size: pictures.visual.size,
        });
    }
    for tower in map.watchtowers() {
        let ground = ground_at(map, tower.pos);
        spawn_map_object(
            commands,
            root,
            presentation.objects.len(),
            &tower_pictures,
            (
                tower.pos.x.saturating_to_u32(),
                tower.pos.y.saturating_to_u32(),
            ),
            ground,
            materials,
        );
        presentation.objects.push(MapObjectSnapshot {
            position: ground + Vec3::Y * tower_pictures.visual.pick_height,
            visible: true,
            covered: false,
            owner: tower.controlling_player,
            ownership_tint: true,
            size: tower_pictures.visual.size,
        });
    }
    presentation
}

/// What of the previous battle a system must be able to tear down.
#[derive(SystemParam)]
pub(crate) struct RetiringBattle<'w, 's> {
    scenes: Query<'w, 's, Entity, With<BattleSceneRoot>>,
    effects: Query<'w, 's, Entity, BattleEffectFilter>,
    render_entities: ResMut<'w, RenderEntityMap>,
    selection: ResMut<'w, SelectionState>,
}

impl RetiringBattle<'_, '_> {
    /// Removes the battle's scene, bubbles, effects and map-object records, and forgets their
    /// render mapping and selection.
    pub(crate) fn retire(&mut self, commands: &mut Commands<'_, '_>) {
        for root in &self.scenes {
            commands.entity(root).despawn_recursive();
        }
        // The render pool holds every live and parked bubble of the battle (plan
        // `2026-11-29-render-entity-pool` D-9).
        self.render_entities.retire_all(commands);
        for effect in &self.effects {
            commands.entity(effect).despawn_recursive();
        }
        self.selection.deselect();
        commands.remove_resource::<MapPresentation>();
    }
}

/// Removes every effect of the previous battle when a new session is committed: the scorch
/// marks and particles of one match lie at positions of its map, and would otherwise finish
/// their lives on the next match's ground.
///
/// Compares one identity on a frame without a commit. The first commit clears nothing.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn clear_effects_of_replaced_battle(
    session: Res<'_, BattleSession>,
    runtime: Option<ResMut<'_, crate::effects::runtime::EffectRuntime>>,
    mut seen: Local<'_, Option<SessionGeneration>>,
) {
    let generation = session.commands.generation();
    if *seen == generation {
        return;
    }
    if let Some(mut runtime) = runtime.filter(|_| seen.is_some()) {
        runtime.clear();
    }
    *seen = generation;
}

/// Points every RTS camera at the local player's start approach, if there is one, and forgets the
/// bookmarks of the match before. A player's camera then turns to `sights`, once it knows the
/// window ([`crate::camera::camera_control_system`]).
fn focus_battle_cameras(
    cameras: &mut Query<'_, '_, &mut RtsCamera>,
    local_player: Option<PlayerId>,
    approaches: &BTreeMap<PlayerId, SimVec2>,
    map: &sim_map::GameMap,
    sights: Option<&OpeningSights>,
) {
    if let Some(focus) = local_player.and_then(|local| approaches.get(&local)) {
        for mut camera in cameras {
            camera.target = Vec2::new(focus.x.to_f32(), focus.y.to_f32());
            camera.look_at_y = map.terrain_altitude_scalar(*focus).to_f32() + 1.2;
            camera.distance = MATCH_OPENING_DISTANCE;
            camera.bookmarks.clear();
            camera.framed = Some(Framing {
                target: camera.target,
                distance: camera.distance,
                sights: sights.cloned(),
            });
        }
    }
}

/// Installs `prepared` with `world` as the active session and resets the Lab's battle state.
fn commit_battle(
    lab: &mut LabState,
    session: &mut BattleSession,
    prepared: BattleSession,
    world: SimWorld,
    approaches: BTreeMap<PlayerId, SimVec2>,
) {
    lab.battle_start_positions = approaches;
    lab.last_checksum_hex.clear();
    // A replacement is a new match, so it starts unpaused at normal speed, as the first one does
    // from `LabState::default`. The first commit leaves both alone: whoever booted the client
    // paused, such as a capture or a test harness, still finds it paused.
    if session.commands.generation().is_some() {
        let fresh = LabState::default();
        lab.battle_paused = fresh.battle_paused;
        lab.simulation_speed = fresh.simulation_speed;
    }
    *session = prepared.with_world(world);
    lab.battle_failure = None;
}

/// Why a battle's doodads could not be drawn.
#[derive(Debug, thiserror::Error)]
pub enum DoodadSpawnError {
    /// The map has doodads but the app has no [`crate::doodads::DoodadPlugin`].
    #[error("the map has doodad sprites but the app registers no doodad renderer (DoodadPlugin)")]
    NoRenderer,
    /// The sprite layers could not be loaded.
    #[error(transparent)]
    Textures(#[from] TerrainThemeError),
}

/// Why a battle could not be prepared, by the stage that failed.
#[derive(Debug, thiserror::Error)]
pub enum BattlePrepareError {
    /// The world could not be built, or its starting orders were refused.
    #[error("{0}")]
    World(#[source] BattleLoadError),
    /// A base has no legal approach.
    #[error("{0}")]
    Approaches(#[source] BattleLoadError),
    /// The routes over the map could not be laid out.
    #[error("{0}")]
    Routes(#[source] MovementInvariant),
    /// The session could not be prepared.
    #[error("{0}")]
    Session(#[source] PipelineError),
    /// The terrain's textures could not be loaded.
    #[error("{0}")]
    Terrain(#[source] TerrainThemeError),
    /// The doodads could not be loaded.
    #[error("{0}")]
    Doodads(#[source] DoodadSpawnError),
}

impl BattlePrepareError {
    /// The stage that failed, as the log names it.
    const fn stage(&self) -> &'static str {
        match self {
            Self::World(_) => "Battle initialization",
            Self::Approaches(_) => "Battle approach validation",
            Self::Routes(_) => "Battle route preparation",
            Self::Session(_) => "Battle pipeline preparation",
            Self::Terrain(_) => "Battle terrain initialization",
            Self::Doodads(_) => "Battle doodad initialization",
        }
    }
}

/// The looks a battle is presented with in this client.
///
/// The terrain shades the fog of war when the fog's look is loaded, which
/// [`FogOfWarPlugin`](crate::fog_of_war::FogOfWarPlugin) does only for a battle presented to a
/// player; the sandbox's terrain is drawn as it is. It draws creep when the creep look is
/// loaded, which [`CreepPlugin`](crate::creep::CreepPlugin) does for every battle profile (plan
/// `2026-12-02-creep` D-11).
#[derive(SystemParam)]
pub struct BattleLooks<'w> {
    fog: Option<Res<'w, FogOfWarLook>>,
    creep: Option<Res<'w, CreepLooks>>,
}

/// The values of [`BattleLooks`], for a thread.
#[derive(Clone, Copy)]
pub(crate) struct BattleLookValues {
    layers: TerrainLayers,
    /// Whether the app can draw doodads.
    doodads: bool,
}

impl BattleLooks<'_> {
    /// The values for an app that draws doodads or does not.
    pub(crate) fn values(&self, doodads: bool) -> BattleLookValues {
        BattleLookValues {
            layers: TerrainLayers {
                fog_of_war: self.fog.as_deref().map(FogOfWarLook::params),
                creep: self.creep.as_deref().map(CreepLooks::layer_count),
            },
            doodads,
        }
    }
}

/// A step [`PreparedBattle::prepare`] has finished.
pub(crate) enum PreparedStep<'a> {
    /// The starting world exists.
    World(&'a SimWorld),
    /// The world's routes over the map are laid out.
    Routes,
    /// The terrain is ready.
    Terrain,
    /// The doodads are.
    Doodads,
}

impl std::fmt::Display for PreparedStep<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::World(_) => "world",
            Self::Routes => "routes",
            Self::Terrain => "terrain",
            Self::Doodads => "doodads",
        })
    }
}

/// A battle ready to be committed: everything that can fail or takes long is done, and nothing of
/// the running battle was touched.
pub(crate) struct PreparedBattle {
    world: SimWorld,
    approaches: BTreeMap<PlayerId, SimVec2>,
    session: BattleSession,
    terrain: PreparedTerrain,
    sprites: Option<SpriteTextures>,
    fog_of_war: Option<FogOfWarParams>,
    kept: KeptTextures,
}

impl PreparedBattle {
    /// How many steps [`Self::prepare`] reports.
    pub(crate) const STEPS: usize = 4;

    /// Prepares the battle `definition` describes as session `generation`, with the textures of
    /// `kept` that fit it, which is asked for once the world is built. Images go to `images`, and `step_done` is told each finished step.
    /// Runs on any thread.
    ///
    /// # Errors
    /// The first stage that fails.
    pub(crate) fn prepare(
        definition: &BattleDefinition,
        generation: SessionGeneration,
        assets_root: &Path,
        looks: BattleLookValues,
        kept: impl FnOnce() -> KeptTextures,
        images: &ImageStore,
        step_done: &dyn Fn(PreparedStep<'_>),
    ) -> Result<Self, BattlePrepareError> {
        let mut world = definition
            .instantiate()
            .map_err(BattlePrepareError::World)?;
        let approaches = definition
            .start_approaches(&world)
            .map_err(BattlePrepareError::Approaches)?;
        let session = CommittedBattleMetadata::from_definition(definition)
            .and_then(|metadata| BattleSession::prepare(generation, &mut world, metadata))
            .map_err(BattlePrepareError::Session)?
            .with_opponents(definition.start_opponents());
        step_done(PreparedStep::World(&world));
        // The first tick would lay them out otherwise, and stop the window for it.
        world
            .prepare_movement()
            .map_err(BattlePrepareError::Routes)?;
        step_done(PreparedStep::Routes);
        let mut kept = kept();
        let plan = TerrainPlan {
            theme: &definition.theme,
            map: world.map.clone(),
            cliff_shape: CliffShape::for_units(&definition.catalogs.units),
            overlay_flags: Some(0),
            layers: looks.layers,
            decals: definition.decals.as_ref(),
        };
        let terrain = PreparedTerrain::prepare(plan, assets_root, &mut kept, images)
            .map_err(BattlePrepareError::Terrain)?;
        step_done(PreparedStep::Terrain);
        let sprites = match &definition.doodads {
            Some(_) if !looks.doodads => Err(DoodadSpawnError::NoRenderer),
            Some(doodads) => kept
                .sprites(&doodads.theme, assets_root, images)
                .map(Some)
                .map_err(DoodadSpawnError::Textures),
            None => Ok(None),
        }
        .map_err(BattlePrepareError::Doodads)?;
        step_done(PreparedStep::Doodads);
        Ok(Self {
            world,
            approaches,
            session,
            terrain,
            sprites,
            fog_of_war: looks.layers.fog_of_war,
            kept,
        })
    }
}

/// Everything a new battle replaces in the running client.
#[derive(SystemParam)]
pub struct BattleStage<'w, 's> {
    pub(crate) commands: Commands<'w, 's>,
    asset_server: Res<'w, AssetServer>,
    lab: ResMut<'w, LabState>,
    old: RetiringBattle<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    terrain_materials: ResMut<'w, Assets<TerrainMaterial>>,
    doodad_materials: Option<ResMut<'w, Assets<DoodadMaterial>>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    images: ResMut<'w, Assets<Image>>,
    cameras: Query<'w, 's, &'static mut RtsCamera>,
    session: ResMut<'w, BattleSession>,
}

impl BattleStage<'_, '_> {
    /// Begins loading the pictures of the map objects `visuals` describes, or takes up what is
    /// loaded already.
    pub(crate) fn load_map_sprites(&self, visuals: &super::MapVisualCatalog) -> Vec<Handle<Image>> {
        [&visuals.mineral, &visuals.gas, &visuals.watchtower]
            .into_iter()
            .flat_map(|visual| &visual.sprites)
            .map(|sprite| self.asset_server.load(sprite.clone()))
            .collect()
    }

    /// Whether all of `sprites` are loaded.
    ///
    /// # Errors
    /// The first one that cannot be loaded.
    pub(crate) fn has_sprites(
        &self,
        sprites: &[Handle<Image>],
    ) -> Result<bool, Arc<AssetLoadError>> {
        let mut loaded = true;
        for sprite in sprites {
            match self.asset_server.load_state(sprite) {
                LoadState::Loaded => {}
                LoadState::Failed(error) => return Err(error),
                LoadState::NotLoaded | LoadState::Loading => loaded = false,
            }
        }
        Ok(loaded)
    }

    /// The image assets.
    pub(crate) fn images(&mut self) -> &mut Assets<Image> {
        &mut self.images
    }

    /// The session generation a battle committed now would get; `None` when they are exhausted.
    pub(crate) fn next_generation(&self) -> Option<SessionGeneration> {
        self.session.next_generation().ok()
    }

    /// Replaces the running battle by `prepared`, made from `definition`: spawns its terrain,
    /// doodads and map objects ([`spawn_map_objects`]), retires the old scene, points the cameras
    /// at the first start ([`focus_battle_cameras`]) and installs the session ([`commit_battle`]).
    /// Nothing here can fail.
    pub(crate) fn commit(&mut self, definition: &BattleDefinition, prepared: PreparedBattle) {
        let commands = &mut self.commands;
        let map = &prepared.world.map;
        let root = commands
            .spawn((
                BattleSceneRoot,
                Transform::IDENTITY,
                Visibility::Visible,
                CommittedBattleEnvironment::from_theme(&definition.theme),
            ))
            .id();
        let fog_field = prepared.terrain.spawn(
            commands,
            &mut self.meshes,
            &mut self.terrain_materials,
            &mut self.materials,
            Some(root),
        );
        if let (Some(doodads), Some((array, bounds)), Some(materials)) = (
            &definition.doodads,
            prepared.sprites,
            self.doodad_materials.as_deref_mut(),
        ) {
            crate::doodads::spawn_doodad_field(
                commands,
                (&mut self.meshes, materials, &mut self.images),
                (array, &bounds),
                &doodads.layout.sprites,
                DoodadSpawn {
                    map,
                    fog_field,
                    fog_of_war: prepared.fog_of_war,
                    owner: Some(root),
                },
            );
        }
        let presentation = spawn_map_objects(
            commands,
            root,
            map,
            &definition.visuals,
            &self.asset_server,
            &mut self.meshes,
            &mut self.materials,
        );
        self.old.retire(commands);
        let local = prepared.session.metadata.local_player;
        let sights =
            local.and_then(|local| OpeningSights::of_start(definition, &prepared.world, local));
        focus_battle_cameras(
            &mut self.cameras,
            local,
            &prepared.approaches,
            map,
            sights.as_ref(),
        );
        commit_battle(
            &mut self.lab,
            &mut self.session,
            prepared.session,
            prepared.world,
            prepared.approaches,
        );
        commands.insert_resource(presentation);
        commands.insert_resource(definition.palette.clone());
        commands.insert_resource(prepared.kept);
    }
}

/// Installs or resets the selected battle on the spot, using the same loaded definition: the
/// battle a client is booted on, and every reset asked for with
/// [`LabState::battle_reset_requested`]. A match started or repeated from the player's screens is
/// loaded in the background instead ([`super::loading`]).
///
/// The battle is prepared ([`PreparedBattle::prepare`]) before the old scene is touched, so a
/// failure leaves the running battle in place.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn manage_battle_scene(
    definition: Option<Res<'_, BattleDefinition>>,
    assets_root: Option<Res<'_, ResolvedAssetsRoot>>,
    looks: BattleLooks<'_>,
    kept: Option<Res<'_, KeptTextures>>,
    mut stage: BattleStage<'_, '_>,
) {
    if stage.lab.current_tab != LabTab::LiveBattle
        || ((stage.session.world().is_some() || stage.lab.battle_failure.is_some())
            && !stage.lab.battle_reset_requested)
    {
        return;
    }
    let (Some(definition), Some(assets_root)) = (definition, assets_root) else {
        return;
    };
    stage.lab.battle_reset_requested = false;
    let generation = match stage.session.next_generation() {
        Ok(generation) => generation,
        Err(error) => {
            let error = BattlePrepareError::Session(error);
            record_battle_failure(&mut stage.lab, error.stage(), &error);
            return;
        }
    };
    let (store, made) = ImageStore::new(&stage.images);
    let prepared = PreparedBattle::prepare(
        &definition,
        generation,
        assets_root.as_path(),
        looks.values(stage.doodad_materials.is_some()),
        || kept.as_deref().cloned().unwrap_or_default(),
        &store,
        &|_| {},
    );
    made.add_to(&mut stage.images, usize::MAX);
    match prepared {
        Ok(prepared) => stage.commit(&definition, prepared),
        Err(error) => record_battle_failure(&mut stage.lab, error.stage(), &error),
    }
}

/// The terrain point under `at`, in Bevy world space.
pub(crate) fn ground_at(map: &sim_map::GameMap, at: SimVec2) -> Vec3 {
    Vec3::new(
        at.x.to_f32(),
        map.terrain_altitude_scalar(at).to_f32(),
        at.y.to_f32(),
    )
}

/// What every object of one kind shares.
struct MapPictures<'a> {
    visual: &'a MapVisualEntry,
    mesh: Handle<Mesh>,
    /// One per [`MapVisualEntry::sprites`], in their order.
    images: Vec<Handle<Image>>,
}

fn load_map_pictures<'a>(
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    visual: &'a MapVisualEntry,
) -> MapPictures<'a> {
    MapPictures {
        visual,
        mesh: meshes.add(Rectangle::new(visual.size, visual.size)),
        images: visual
            .sprites
            .iter()
            .map(|sprite| asset_server.load(sprite.clone()))
            .collect(),
    }
}

/// Spawns the billboard of the object with record `index`, on `cell`, with its centre at
/// `ground`. The material is its own, because the colour follows its cell's fog level (plan
/// `2026-12-02-fog-of-war-presentation` D-4) and, for a tower, its owner; geometry and pictures
/// are shared.
fn spawn_map_object(
    commands: &mut Commands<'_, '_>,
    root: Entity,
    index: usize,
    pictures: &MapPictures<'_>,
    cell: (u32, u32),
    ground: Vec3,
    materials: &mut Assets<StandardMaterial>,
) {
    let image = pictures.images[pictures.visual.variant(cell)].clone();
    let stand = pictures.visual.stand(ground);
    commands
        .spawn((
            MapObject { index, stand },
            Mesh3d(pictures.mesh.clone()),
            MeshMaterial3d(materials.add(picture_material(image))),
            stand.transform(Quat::IDENTITY),
            Visibility::Visible,
            // It stands on its painted base (Q0230); a flat picture's shadow would turn with the
            // camera.
            NotShadowCaster,
        ))
        .set_parent(root);
}

/// Gives the pictures of the map's objects their smaller levels once they are loaded.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn mip_map_object_pictures(
    presentation: Option<Res<'_, MapPresentation>>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    for picture in presentation.iter().flat_map(|map| &map.sprite_images) {
        mip_map_picture(&mut images, picture);
    }
}

/// Applies the session's published map state and updates billboards.
///
/// Under `fog`, nodes show what the viewer last saw instead of the truth, so a node mined out of
/// sight stays on screen, and stays pickable, until someone goes and looks. Watchtowers need no
/// such memory, because nothing changes their owner during a battle. Under a fog `field`, each
/// billboard's colour is its tint times the fog level of its cell (plan
/// `2026-12-02-fog-of-war-presentation` D-4); without one (sandbox, editor) it is the tint.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn update_map_presentation(
    mut presentation: Option<ResMut<'_, MapPresentation>>,
    session: Res<'_, BattleSession>,
    fog: Option<Res<'_, BattleFog>>,
    field: Option<Res<'_, FogField>>,
    mut owners: crate::player_presentation::PresentationContext<'_>,
    mut exit: EventWriter<'_, AppExit>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut objects: MapObjectQuery<'_, '_>,
) {
    let (Some(published), Some(presentation)) = (session.published(), presentation.as_mut()) else {
        return;
    };
    // A fog written after this tick was copied is news even though the tick is not.
    let fog_changed = fog.as_ref().is_some_and(DetectChanges::is_changed);
    if presentation.tick != Some(published.tick) || fog_changed {
        let nodes = fog
            .as_ref()
            .map_or(published.resources_present.as_slice(), |fog| {
                fog.node_present()
            });
        for (record, present) in presentation.objects.iter_mut().zip(nodes) {
            record.visible = *present;
        }
        for (record, owner) in presentation
            .objects
            .iter_mut()
            .skip(published.resources_present.len())
            .zip(&published.watchtower_owners)
        {
            record.owner = *owner;
        }
        mark_covered(presentation, &session, fog.as_deref());
        presentation.tick = Some(published.tick);
    }
    let Ok(camera) = cameras.get_single() else {
        return;
    };
    let camera_rotation = camera.rotation();
    for (object, material_handle, mut transform, mut visibility) in &mut objects {
        let Some(record) = presentation.objects.get(object.index) else {
            continue;
        };
        visibility.set_if_neq(if record.visible && !record.covered {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let tint = if record.ownership_tint {
            match owners
                .palette
                .battle_style(record.owner.unwrap_or(PlayerId::NEUTRAL), &session.metadata)
            {
                Ok(style) => style.color(),
                Err(error) => {
                    owners.reject(error, &mut exit);
                    return;
                }
            }
        } else {
            Color::WHITE
        };
        let tint = fogged_tint(
            tint,
            field
                .as_deref()
                .and_then(|field| field.target_at(Vec2::new(record.position.x, record.position.z))),
        );
        // `get_mut` flags the asset modified, so an unchanged tint must stay on `get`.
        let tint_changed = materials
            .get(&material_handle.0)
            .is_some_and(|material| material.base_color != tint);
        if tint_changed {
            if let Some(material) = materials.get_mut(&material_handle.0) {
                material.base_color = tint;
            }
        }
        transform.set_if_neq(object.stand.transform(camera_rotation));
    }
}

/// Notes which objects of `presentation` a structure the viewer is shown stands on.
fn mark_covered(
    presentation: &mut MapPresentation,
    session: &BattleSession,
    fog: Option<&BattleFog>,
) {
    let MapPresentation {
        objects,
        structures,
        ..
    } = presentation;
    shown_footprints(
        &session.frames.presented().bubbles,
        fog,
        UVec2::MAX,
        structures,
    );
    for record in objects {
        let at = record.position.xz();
        record.covered = structures.iter().any(|rect| {
            let corner = UVec2::new(rect.x, rect.y).as_vec2();
            let end = corner + UVec2::new(rect.w, rect.h).as_vec2();
            at.cmpge(corner).all() && at.cmplt(end).all()
        });
    }
}

/// `tint` darkened by the fog level `level` of the billboard's cell, a byte with 255 for a cell
/// in sight (the field's unsigned-normalized level), applied to the linear colour, so the picture
/// darkens as the ground under it does and stays as opaque as it is. No level (no field, off the
/// map) and full sight leave the tint as it is.
fn fogged_tint(tint: Color, level: Option<u8>) -> Color {
    match level {
        Some(level) if level < u8::MAX => {
            let share = f32::from(level) / f32::from(u8::MAX);
            let linear = tint.to_linear();
            Color::linear_rgba(
                linear.red * share,
                linear.green * share,
                linear.blue * share,
                linear.alpha,
            )
        }
        _ => tint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-4: a billboard's colour is its tint times its cell's level in linear light; full sight
    /// and no level leave the tint itself.
    #[test]
    fn a_billboard_tint_is_darkened_by_its_cells_level() {
        let tint = Color::linear_rgba(0.8, 0.4, 0.2, 1.0);
        assert_eq!(fogged_tint(tint, None), tint);
        assert_eq!(fogged_tint(tint, Some(u8::MAX)), tint);
        let dimmed = fogged_tint(tint, Some(51)).to_linear();
        for (channel, full) in [(dimmed.red, 0.8), (dimmed.green, 0.4), (dimmed.blue, 0.2)] {
            assert!((channel - full * 0.2).abs() < 1e-6, "{dimmed:?}");
        }
        assert!((dimmed.alpha - 1.0).abs() < f32::EPSILON, "alpha kept");
        assert_eq!(fogged_tint(tint, Some(0)).to_linear().red, 0.0);
    }
}
