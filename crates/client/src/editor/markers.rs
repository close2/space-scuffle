//! Holographic marker rendering and document reconciliation for map entities.
//!
//! # Architectural Charter
//! In accordance with Implementation Plan 21 §7.4 and `AGENTS.md`,
//! this module renders map entities: resources and watchtowers as the billboards the battle
//! draws (`map_billboard`), and start locations as flat decal quads.
//!
//! # Invariants Maintained
//! 1. **Zero Per-Frame Allocations:** Billboard transforms are updated in place each frame
//!    without heap allocations.
//! 2. **Same pictures as the battle:** a resource or watchtower has the picture, the size and
//!    the place on its footprint it has in a match. Only the start emblem, a glow on black, is
//!    drawn with additive blending (`AlphaMode::Add`).
//! 3. **Entity Id Reconciliation:** Markers are mapped 1-to-1 with document entities via
//!    [`MapEntityId`] in a [`BTreeMap<MapEntityId, Entity>`], synchronized only when entities change.
//! 4. **Surface Alignment:** Billboards have their foot on the terrain surface; start location
//!    decal quads sit at `surface + 0.02` to prevent Z-fighting.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use std::path::Path;

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use serde::Deserialize;
use sim_map::footprint::ResourceFootprints;
use sim_map::grid::ResourceKind;
use sim_map::map_format::{MapDocument, MapEntityId};
use sim_types::{SimScalar, SimVec2};

use crate::camera::RtsCamera;
use crate::editor::document::EditorDocument;
use crate::map_billboard::{mip_map_picture, picture_material, BillboardStand, MapVisualEntry};
use crate::terrain::TerrainState;
use crate::CatalogResource;

/// Visual entry for a start location decal emblem.
#[derive(Debug, Clone, Deserialize)]
pub struct StartLocationVisualEntry {
    /// Relative asset path to the emblem texture.
    pub sprite: String,
    /// Prompt used to generate the asset.
    pub prompt: String,
}

/// Declarative catalog describing entity visuals from `assets/catalog/map_entity_visuals.ron`.
#[derive(Debug, Clone, Deserialize, Resource)]
pub struct MapEntityVisualCatalog {
    /// Mineral cluster visual specification.
    pub mineral: MapVisualEntry,
    /// Gas geyser visual specification.
    pub gas: MapVisualEntry,
    /// Watchtower visual specification.
    pub watchtower: MapVisualEntry,
    /// Start location landing pad visual specification.
    pub start_location: StartLocationVisualEntry,
    /// Canonical sRGB player colors for start location decal tinting.
    pub player_colors_srgb: Vec<(f32, f32, f32)>,
}

impl MapEntityVisualCatalog {
    /// Loads the catalog from a filesystem path.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or parsed.
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let content = std::fs::read_to_string(path)?;
        let catalog = ron::from_str(&content)?;
        Ok(catalog)
    }
}

/// ECS component tagging a spawned entity marker.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(NotShadowCaster)]
pub struct MapMarkerComponent {
    /// Authoritative document entity ID.
    pub id: MapEntityId,
    /// Where its picture stands, for a marker that is a camera billboard.
    pub stand: Option<BillboardStand>,
}

/// The shared quad, pictures and materials of one kind of billboard.
#[derive(Debug, Clone)]
pub struct MarkerPictures {
    /// The quad every marker of the kind is drawn on.
    pub mesh: Handle<Mesh>,
    /// One per [`MapVisualEntry::sprites`], in their order.
    pub images: Vec<Handle<Image>>,
    /// The material of each of [`Self::images`].
    pub materials: Vec<Handle<StandardMaterial>>,
}

impl MarkerPictures {
    fn load(
        visual: &MapVisualEntry,
        asset_server: &AssetServer,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Self {
        let images: Vec<Handle<Image>> = visual
            .sprites
            .iter()
            .map(|sprite| asset_server.load(sprite))
            .collect();
        Self {
            mesh: meshes.add(Rectangle::new(visual.size, visual.size)),
            materials: images
                .iter()
                .map(|image| materials.add(picture_material(image.clone())))
                .collect(),
            images,
        }
    }
}

/// ECS Resource storing handles to shared quad meshes and loaded marker materials.
#[derive(Resource)]
pub struct MarkerAssets {
    /// The mineral billboards.
    pub mineral: MarkerPictures,
    /// The gas billboards.
    pub gas: MarkerPictures,
    /// The watchtower billboards.
    pub watchtower: MarkerPictures,
    /// Texture handle for start location emblem.
    pub start_texture: Handle<Image>,
    /// Materials for start location decals, indexed by player slot.
    pub start_materials: Vec<Handle<StandardMaterial>>,
}

/// ECS Resource mapping authoritative [`MapEntityId`] to spawned Bevy [`Entity`].
#[derive(Resource, Debug, Default)]
pub struct MarkerEntities(pub BTreeMap<MapEntityId, Entity>);

/// Initializes marker assets from the loaded visual catalog.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn setup_marker_assets(
    mut commands: Commands<'_, '_>,
    asset_server: Res<'_, AssetServer>,
    catalog: Res<'_, MapEntityVisualCatalog>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
) {
    let mut load =
        |visual| MarkerPictures::load(visual, &asset_server, &mut meshes, &mut materials);
    let mineral = load(&catalog.mineral);
    let gas = load(&catalog.gas);
    let watchtower = load(&catalog.watchtower);

    let start_tex = asset_server.load(&catalog.start_location.sprite);
    let mut start_mats = Vec::with_capacity(catalog.player_colors_srgb.len());
    for &(r, g, b) in &catalog.player_colors_srgb {
        start_mats.push(materials.add(StandardMaterial {
            base_color: Color::srgb(r, g, b),
            base_color_texture: Some(start_tex.clone()),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            ..default()
        }));
    }

    commands.insert_resource(MarkerAssets {
        mineral,
        gas,
        watchtower,
        start_texture: start_tex,
        start_materials: start_mats,
    });
    commands.init_resource::<MarkerEntities>();
}

/// Turns all billboard markers to face the active camera, their feet on the ground.
// PERFORMANCE RATIONALE:
// Why: Billboard orientation must track camera movement every frame.
// What: Writes each Transform in place inside the ECS query, with zero allocations.
// Trade-off: O(M) quaternion products where M is the small count of map markers.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn update_marker_billboards_system(
    cam_query: Query<'_, '_, &GlobalTransform, With<RtsCamera>>,
    mut billboard_query: Query<'_, '_, (&mut Transform, &MapMarkerComponent)>,
) {
    let Ok(cam_gtf) = cam_query.get_single() else {
        return;
    };
    let rotation = cam_gtf.rotation();
    for (mut transform, marker) in &mut billboard_query {
        if let Some(stand) = marker.stand {
            transform.set_if_neq(stand.transform(rotation));
        }
    }
}

/// Gives the markers' pictures their smaller levels once they are loaded.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn mip_map_marker_pictures(
    assets: Option<Res<'_, MarkerAssets>>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    if let Some(assets) = &assets {
        for pictures in [&assets.mineral, &assets.gas, &assets.watchtower] {
            for picture in &pictures.images {
                mip_map_picture(&mut images, picture);
            }
        }
    }
}

/// The terrain point under (`x`, `z`), map units, in Bevy world space.
fn ground_at(terrain: &TerrainState, x: f32, z: f32) -> Vec3 {
    let at = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(z));
    Vec3::new(x, terrain.map.terrain_altitude_at(at), z)
}

/// The centre of the footprint of a `kind` node anchored at `cell`, map units: where a match
/// places the node. Without a footprint for the kind it is the cell's centre.
#[expect(
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32"
)]
fn node_centre(
    kind: ResourceKind,
    cell: (u32, u32),
    footprints: &ResourceFootprints,
) -> (f32, f32) {
    let (dx, dy, width, height) = footprints
        .get(kind)
        .map_or((0, 0, 1, 1), |print| print.cells);
    (
        cell.0 as f32 + f32::from(dx) + f32::from(width) * 0.5,
        cell.1 as f32 + f32::from(dy) + f32::from(height) * 0.5,
    )
}

/// What a marker is drawn with: its quad, material, place, and stand if it is a billboard.
type MarkerLook = (
    Handle<Mesh>,
    Handle<StandardMaterial>,
    Transform,
    Option<BillboardStand>,
);

/// The look of the billboard of `visual` for the object on `cell`, centred on `ground`.
fn billboard_look(
    visual: &MapVisualEntry,
    pictures: &MarkerPictures,
    cell: (u32, u32),
    ground: Vec3,
) -> MarkerLook {
    let stand = visual.stand(ground);
    (
        pictures.mesh.clone(),
        pictures.materials[visual.variant(cell)].clone(),
        stand.transform(Quat::IDENTITY),
        Some(stand),
    )
}

/// What [`reconcile_marker_entities`] draws the markers with.
#[derive(Clone, Copy)]
pub struct MarkerLooks<'a> {
    /// The visuals of every kind of marker.
    pub catalog: &'a MapEntityVisualCatalog,
    /// Their loaded quads and materials.
    pub assets: &'a MarkerAssets,
    /// The cells a node takes around its anchor, which its picture is centred on.
    pub footprints: &'a ResourceFootprints,
}

/// Synchronizes spawned marker entities with the authoritative document.
#[expect(
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn reconcile_marker_entities(
    commands: &mut Commands<'_, '_>,
    doc: &MapDocument,
    terrain: &TerrainState,
    looks: &MarkerLooks<'_>,
    marker_map: &mut MarkerEntities,
    meshes: &mut Assets<Mesh>,
) {
    let MarkerLooks {
        catalog,
        assets,
        footprints,
    } = *looks;
    let mut current_ids: BTreeMap<MapEntityId, MarkerLook> = BTreeMap::new();

    // 1. Gather all document entities
    for res in &doc.resources {
        let (visual, pictures) = match res.kind {
            ResourceKind::Mineral => (&catalog.mineral, &assets.mineral),
            ResourceKind::Gas => (&catalog.gas, &assets.gas),
        };
        let (x, z) = node_centre(res.kind, res.cell, footprints);
        let look = billboard_look(visual, pictures, res.cell, ground_at(terrain, x, z));
        current_ids.insert(res.id, look);
    }

    for tower in &doc.watchtowers {
        let (x, z) = (tower.cell.0 as f32 + 0.5, tower.cell.1 as f32 + 0.5);
        let ground = ground_at(terrain, x, z);
        let look = billboard_look(&catalog.watchtower, &assets.watchtower, tower.cell, ground);
        current_ids.insert(tower.id, look);
    }

    for start in &doc.start_locations {
        let (fw, fh) = (f32::from(start.footprint.0), f32::from(start.footprint.1));
        let center_x = start.cell.0 as f32 + fw * 0.5;
        let center_z = start.cell.1 as f32 + fh * 0.5;
        let translation = ground_at(terrain, center_x, center_z) + Vec3::Y * 0.02;

        let mesh = meshes.add(Rectangle::new(fw, fh));
        let color_idx = (start.player_slot as usize) % assets.start_materials.len();
        let mat = assets.start_materials[color_idx].clone();
        let place = Transform::from_translation(translation)
            .with_rotation(Quat::from_rotation_x(-FRAC_PI_2));

        current_ids.insert(start.id, (mesh, mat, place, None));
    }

    // 2. Despawn removed entities
    let removed_ids: Vec<MapEntityId> = marker_map
        .0
        .keys()
        .copied()
        .filter(|id| !current_ids.contains_key(id))
        .collect();

    for id in removed_ids {
        if let Some(entity) = marker_map.0.remove(&id) {
            commands.entity(entity).despawn_recursive();
        }
    }

    // 3. Spawn or update remaining entities
    for (id, (mesh, mat, place, stand)) in current_ids {
        let look = (
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            place,
            MapMarkerComponent { id, stand },
        );
        if let Some(&entity) = marker_map.0.get(&id) {
            commands.entity(entity).insert(look);
        } else {
            let entity = commands.spawn((look, Visibility::default())).id();
            marker_map.0.insert(id, entity);
        }
    }
}

/// System synchronizing marker entities whenever the document or terrain revision advances.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn sync_marker_entities_system(
    mut commands: Commands<'_, '_>,
    doc: Res<'_, EditorDocument>,
    terrain: Res<'_, TerrainState>,
    catalog: Option<Res<'_, MapEntityVisualCatalog>>,
    units: Option<Res<'_, CatalogResource>>,
    assets: Option<Res<'_, MarkerAssets>>,
    mut marker_map: ResMut<'_, MarkerEntities>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
) {
    let (Some(cat), Some(ast)) = (catalog, assets) else {
        return;
    };

    if doc.is_changed() || terrain.is_changed() {
        let none = ResourceFootprints::NONE;
        let footprints = units.as_ref().map_or(&none, |units| {
            units.0.placement_rules().resource_footprints()
        });
        reconcile_marker_entities(
            &mut commands,
            &doc.doc,
            &terrain,
            &MarkerLooks {
                catalog: &cat,
                assets: &ast,
                footprints,
            },
            &mut marker_map,
            &mut meshes,
        );
    }
}
