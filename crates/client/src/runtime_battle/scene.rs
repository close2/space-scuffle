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

use super::BattleDefinition;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::fog_field::FogField;
use crate::camera::{RtsCamera, MATCH_OPENING_DISTANCE, MAX_CAMERA_DISTANCE};
use crate::creep::look::CreepLooks;
use crate::fog_of_war::look::FogOfWarLook;
use crate::scene_controller::RenderEntityMap;
use crate::terrain::{spawn_terrain_owned, TerrainLayers, TerrainMaterial};
use crate::{LabState, LabTab, ResolvedAssetsRoot, SelectionState};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim_map::ResourceKind;
use sim_types::{PlayerId, SimVec2};
use std::collections::BTreeMap;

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
    /// Ground-anchored center in Bevy world coordinates, in world units.
    pub position: Vec3,
    /// Whether this object is shown and can be picked: present in the simulation or, under fog,
    /// present when the viewer last saw it.
    pub visible: bool,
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

/// Prepares the next session generation for `world` from `definition`, without installing it.
///
/// # Errors
/// [`PipelineError`](crate::battle_pipeline::driver::PipelineError) if the generation counter is
/// exhausted, the definition's metadata is invalid, or the world cannot be prepared.
fn prepare_session(
    definition: &BattleDefinition,
    current: &crate::battle_pipeline::session::BattleSession,
    world: &mut sim_core::world::SimWorld,
) -> Result<
    crate::battle_pipeline::session::BattleSession,
    crate::battle_pipeline::driver::PipelineError,
> {
    let generation = current.next_generation()?;
    let metadata =
        crate::battle_pipeline::session::CommittedBattleMetadata::from_definition(definition)?;
    crate::battle_pipeline::session::BattleSession::prepare(generation, world, metadata)
        .map(|session| session.with_opponents(definition.start_opponents()))
}

/// Spawns one billboard per resource node, then one per watchtower, under `root`, and returns
/// the presentation records in the same order.
///
/// Positions are ground-anchored centres in Bevy world space, read from `map`.
fn spawn_map_objects(
    commands: &mut Commands<'_, '_>,
    root: Entity,
    map: &sim_map::GameMap,
    visuals: &super::MapVisualCatalog,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> MapPresentation {
    let mineral = load_map_sprite(asset_server, meshes, materials, &visuals.mineral);
    let gas = load_map_sprite(asset_server, meshes, materials, &visuals.gas);
    let tower_sprite = load_map_sprite(asset_server, meshes, materials, &visuals.watchtower);
    let mut presentation = MapPresentation {
        sprite_images: vec![
            mineral.image.clone(),
            gas.image.clone(),
            tower_sprite.image.clone(),
        ],
        ..default()
    };
    for node in map.resources() {
        let shared = match node.kind {
            ResourceKind::Mineral => &mineral,
            ResourceKind::Gas => &gas,
        };
        // Each node's colour follows its own cell's fog level (D-4): its own material, while
        // geometry and texture stay shared.
        let visual = &MapSpriteAssets {
            material: materials.add(shared.base_material.clone()),
            ..shared.clone()
        };
        let ground = map.terrain_altitude_scalar(node.pos).to_f32();
        let position = Vec3::new(
            node.pos.x.to_f32(),
            ground + visual.size * 0.5,
            node.pos.y.to_f32(),
        );
        spawn_map_object(commands, root, presentation.objects.len(), visual, position);
        presentation.objects.push(MapObjectSnapshot {
            position,
            visible: node.remaining > 0,
            owner: None,
            ownership_tint: false,
            size: visual.size,
        });
    }
    for tower in map.watchtowers() {
        // A tower's ownership tint is independent; geometry and texture stay shared.
        let visual = MapSpriteAssets {
            material: materials.add(tower_sprite.base_material.clone()),
            ..tower_sprite.clone()
        };
        let ground = map.terrain_altitude_scalar(tower.pos).to_f32();
        let position = Vec3::new(
            tower.pos.x.to_f32(),
            ground + visual.size * 0.5,
            tower.pos.y.to_f32(),
        );
        spawn_map_object(
            commands,
            root,
            presentation.objects.len(),
            &visual,
            position,
        );
        presentation.objects.push(MapObjectSnapshot {
            position,
            visible: true,
            owner: tower.controlling_player,
            ownership_tint: true,
            size: visual.size,
        });
    }
    presentation
}

/// Despawns the previous battle's scene roots, unit bubbles and effects, and forgets their
/// render mapping and selection.
fn retire_previous_battle(
    commands: &mut Commands<'_, '_>,
    scenes: &Query<'_, '_, Entity, With<BattleSceneRoot>>,
    effects: &Query<'_, '_, Entity, BattleEffectFilter>,
    render_entities: &mut RenderEntityMap,
    selection: &mut SelectionState,
) {
    for root in scenes {
        commands.entity(root).despawn_recursive();
    }
    // The render pool holds every live and parked bubble of the battle (plan
    // `2026-11-29-render-entity-pool` D-9).
    render_entities.retire_all(commands);
    for effect in effects {
        commands.entity(effect).despawn_recursive();
    }
    selection.deselect();
}

/// What [`retire_previous_battle`] tears down, for a system that ends a battle without starting
/// another one.
#[derive(SystemParam)]
pub(crate) struct RetiringBattle<'w, 's> {
    scenes: Query<'w, 's, Entity, With<BattleSceneRoot>>,
    effects: Query<'w, 's, Entity, BattleEffectFilter>,
    render_entities: ResMut<'w, RenderEntityMap>,
    selection: ResMut<'w, SelectionState>,
}

impl RetiringBattle<'_, '_> {
    /// Removes the battle's scene, bubbles, effects and map-object records.
    pub(crate) fn retire(&mut self, commands: &mut Commands<'_, '_>) {
        retire_previous_battle(
            commands,
            &self.scenes,
            &self.effects,
            &mut self.render_entities,
            &mut self.selection,
        );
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
    session: Res<'_, crate::battle_pipeline::session::BattleSession>,
    runtime: Option<ResMut<'_, crate::effects::runtime::EffectRuntime>>,
    mut seen: Local<'_, Option<crate::battle_pipeline::commands::SessionGeneration>>,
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

/// Points every RTS camera at the first player's start approach, if there is one, and forgets the
/// bookmarks of the match before.
fn focus_battle_cameras(
    cameras: &mut Query<'_, '_, &mut RtsCamera>,
    approaches: &BTreeMap<PlayerId, SimVec2>,
    map: &sim_map::GameMap,
) {
    if let Some(focus) = approaches.values().next() {
        for mut camera in cameras {
            camera.target = Vec2::new(focus.x.to_f32(), focus.y.to_f32());
            camera.look_at_y = map.terrain_altitude_scalar(*focus).to_f32() + 1.2;
            camera.distance = MATCH_OPENING_DISTANCE;
            camera.bookmarks.clear();
            camera.framed = Some((camera.target, camera.distance));
        }
    }
}

/// Installs `prepared` with `world` as the active session and resets the Lab's battle state.
fn commit_battle(
    lab: &mut LabState,
    session: &mut crate::battle_pipeline::session::BattleSession,
    prepared: crate::battle_pipeline::session::BattleSession,
    world: sim_core::world::SimWorld,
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
    Textures(#[from] asset_baker::TerrainThemeError),
}

/// Spawns a battle's doodads with the doodad material assets, which exist only when the app
/// registers [`crate::doodads::DoodadPlugin`].
///
/// # Errors
/// [`DoodadSpawnError::NoRenderer`] without the plugin, [`DoodadSpawnError::Textures`] when the
/// sprite layers cannot be loaded.
fn spawn_battle_doodads(
    commands: &mut Commands<'_, '_>,
    (meshes, materials, images): (
        &mut Assets<Mesh>,
        Option<&mut Assets<crate::doodads::DoodadMaterial>>,
        &mut Assets<Image>,
    ),
    doodads: &crate::doodads::MapDoodads,
    spawn: crate::doodads::DoodadSpawn<'_>,
) -> Result<(), DoodadSpawnError> {
    let materials = materials.ok_or(DoodadSpawnError::NoRenderer)?;
    crate::doodads::spawn_doodads(commands, meshes, materials, images, doodads, spawn)?;
    Ok(())
}

/// Installs or resets the selected battle transactionally using the same loaded definition.
///
/// Each stage that can fail (world, start approaches, session, terrain) runs before the old
/// scene is touched, so a failure leaves the running battle in place. Only then are the map
/// objects spawned ([`spawn_map_objects`]), the old scene retired ([`retire_previous_battle`]),
/// the cameras focused ([`focus_battle_cameras`]) and the new session installed
/// ([`commit_battle`]).
///
/// The terrain shades the fog of war when the fog's look is loaded, which
/// [`FogOfWarPlugin`](crate::fog_of_war::FogOfWarPlugin) does only for a battle presented to a
/// player; the sandbox's terrain is drawn as it is. It draws creep when the creep look is
/// loaded, which [`CreepPlugin`](crate::creep::CreepPlugin) does for every battle profile (plan
/// `2026-12-02-creep` D-11).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn manage_battle_scene(
    mut commands: Commands<'_, '_>,
    definition: Option<Res<'_, BattleDefinition>>,
    assets_root: Option<Res<'_, ResolvedAssetsRoot>>,
    asset_server: Res<'_, AssetServer>,
    mut lab: ResMut<'_, LabState>,
    mut render_entities: ResMut<'_, RenderEntityMap>,
    mut selection: ResMut<'_, SelectionState>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    (mut terrain_materials, mut doodad_materials): (
        ResMut<'_, Assets<TerrainMaterial>>,
        Option<ResMut<'_, Assets<crate::doodads::DoodadMaterial>>>,
    ),
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut images: ResMut<'_, Assets<Image>>,
    scenes: Query<'_, '_, Entity, With<BattleSceneRoot>>,
    mut cameras: Query<'_, '_, &mut RtsCamera>,
    effects: Query<'_, '_, Entity, BattleEffectFilter>,
    mut session: ResMut<'_, crate::battle_pipeline::session::BattleSession>,
    (fog_look, creep_looks): (Option<Res<'_, FogOfWarLook>>, Option<Res<'_, CreepLooks>>),
) {
    if lab.current_tab != LabTab::LiveBattle
        || ((session.world().is_some() || lab.battle_failure.is_some())
            && !lab.battle_reset_requested)
    {
        return;
    }
    let (Some(definition), Some(assets_root)) = (definition, assets_root) else {
        return;
    };
    lab.battle_reset_requested = false;
    let mut world = match definition.instantiate() {
        Ok(world) => world,
        Err(error) => {
            record_battle_failure(&mut lab, "Battle initialization", &error);
            return;
        }
    };
    let approaches = match definition.start_approaches(&world) {
        Ok(positions) => positions,
        Err(error) => {
            record_battle_failure(&mut lab, "Battle approach validation", &error);
            return;
        }
    };
    let prepared_session = match prepare_session(&definition, &session, &mut world) {
        Ok(prepared) => prepared,
        Err(error) => {
            record_battle_failure(&mut lab, "Battle pipeline preparation", &error);
            return;
        }
    };
    let new_root = commands
        .spawn((BattleSceneRoot, Transform::IDENTITY, Visibility::Visible))
        .id();
    let fog_field = match spawn_terrain_owned(
        &mut commands,
        &mut meshes,
        &mut terrain_materials,
        &mut materials,
        &mut images,
        &definition.theme,
        world.map.clone(),
        crate::terrain::CliffShape::for_units(&definition.catalogs.units),
        assets_root.as_path(),
        Some(new_root),
        Some(0),
        TerrainLayers {
            fog_of_war: fog_look.as_deref().map(FogOfWarLook::params),
            creep: creep_looks.as_deref().map(CreepLooks::layer_count),
        },
        definition.decals.as_ref(),
    ) {
        Ok(fog_field) => fog_field,
        Err(error) => {
            commands.entity(new_root).despawn_recursive();
            record_battle_failure(&mut lab, "Battle terrain initialization", &error);
            return;
        }
    };
    if let Some(doodads) = &definition.doodads {
        let spawn = crate::doodads::DoodadSpawn {
            map: &world.map,
            assets_dir: assets_root.as_path(),
            fog_field,
            fog_of_war: fog_look.as_deref().map(FogOfWarLook::params),
            owner: Some(new_root),
        };
        let assets = (&mut *meshes, doodad_materials.as_deref_mut(), &mut *images);
        if let Err(error) = spawn_battle_doodads(&mut commands, assets, doodads, spawn) {
            commands.entity(new_root).despawn_recursive();
            record_battle_failure(&mut lab, "Battle doodad initialization", &error);
            return;
        }
    }

    let presentation = spawn_map_objects(
        &mut commands,
        new_root,
        &world.map,
        &definition.visuals,
        &asset_server,
        &mut meshes,
        &mut materials,
    );
    retire_previous_battle(
        &mut commands,
        &scenes,
        &effects,
        &mut render_entities,
        &mut selection,
    );
    focus_battle_cameras(&mut cameras, &approaches, &world.map);
    commit_battle(&mut lab, &mut session, prepared_session, world, approaches);
    commands
        .entity(new_root)
        .insert(super::environment::CommittedBattleEnvironment::from_theme(
            &definition.theme,
        ));
    commands.insert_resource(presentation);
    commands.insert_resource(definition.palette.clone());
}

#[derive(Clone)]
struct MapSpriteAssets {
    base_material: StandardMaterial,
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    image: Handle<Image>,
    size: f32,
}

fn load_map_sprite(
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    visual: &super::MapVisualEntry,
) -> MapSpriteAssets {
    let image = asset_server.load(visual.sprite.clone());
    let mesh = meshes.add(Rectangle::new(visual.size, visual.size));
    let base_material = StandardMaterial {
        base_color_texture: Some(image.clone()),
        unlit: true,
        alpha_mode: AlphaMode::Add,
        cull_mode: None,
        ..default()
    };
    let material = materials.add(base_material.clone());
    MapSpriteAssets {
        base_material,
        mesh,
        material,
        image,
        size: visual.size,
    }
}

fn spawn_map_object(
    commands: &mut Commands<'_, '_>,
    root: Entity,
    index: usize,
    visual: &MapSpriteAssets,
    position: Vec3,
) {
    commands
        .spawn((
            MapObject { index },
            Mesh3d(visual.mesh.clone()),
            MeshMaterial3d(visual.material.clone()),
            Transform::from_translation(position),
            Visibility::Visible,
        ))
        .set_parent(root);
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
    session: Res<'_, crate::battle_pipeline::session::BattleSession>,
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
        presentation.tick = Some(published.tick);
    }
    let Ok(camera) = cameras.get_single() else {
        return;
    };
    for (object, material_handle, mut transform, mut visibility) in &mut objects {
        let Some(record) = presentation.objects.get(object.index) else {
            continue;
        };
        visibility.set_if_neq(if record.visible {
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
        let facing = camera.translation() - record.position;
        transform.set_if_neq(Transform {
            translation: record.position,
            rotation: Quat::from_rotation_y(facing.x.atan2(facing.z)),
            ..*transform
        });
    }
}

/// `tint` darkened by the fog level `level` of the billboard's cell, a byte with 255 for a cell
/// in sight (the field's unsigned-normalized level), applied to the linear colour, so the
/// additive billboard adds that share of its light. No level (no field, off the map) and full
/// sight leave the tint as it is.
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
