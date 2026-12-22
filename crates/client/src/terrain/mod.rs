//! Shared terrain rendering subsystem for Space Scuffle.
//!
//! # Architectural Charter
//! This module owns the high-performance, deterministic dual-grid terrain renderer,
//! texture array asset binding, GPU overlays, and picking routines used by both the
//! map editor and match playtest.
//!
//! # Invariants
//! - Visual cliff walls align strictly with simulation cell boundaries via dual-grid marching squares.
//! - The spawned chunks partition the whole `(width + 1) x (height + 1)` dual grid: every dual cell,
//!   including the last column and row on the map's +x and +y edges, is meshed by exactly one chunk.
//! - Renders with zero per-frame heap allocations during steady-state terrain updates.
//! - Rebuilt chunk entities immediately update their [`Aabb`] to prevent frustum culling errors.
//! - Unwalkable abyss drops fade into the void backdrop according to theme settings.

pub mod decals;
pub mod fields;
pub mod look;
pub mod material;
pub mod mesher;
pub mod picking;
pub mod prepared;
pub mod theme_gpu;

pub use decals::{load_map_decals, DecalLoadError, TerrainDecals};
pub use fields::{
    create_creep_coverage_image, create_fog_field_image, create_overlay_image, create_splat_image,
    update_overlay_image, update_splat_image,
};
pub use material::{
    create_default_terrain_base_material, lattice_cells, CreepLookParams, FogOfWarParams,
    TerrainExtension, TerrainLayers, TerrainMaterial, TerrainParams, CREEP_LOOKS_BUFFER,
    HEX_CONTRAST, OVERLAY_FLAG_BRUSH, OVERLAY_FLAG_BUILDABILITY, OVERLAY_FLAG_CREEP,
    OVERLAY_FLAG_DECALS, OVERLAY_FLAG_FOG_OF_WAR, OVERLAY_FLAG_GRID, OVERLAY_FLAG_LOS,
    OVERLAY_FLAG_PATHABILITY, OVERLAY_FLAG_VALIDATION,
};
pub use mesher::{
    apply_scratch_to_mesh, build_chunk_mesh, cliff_level_height, compute_floor_ao,
    generate_wall_profile, pcg2d, surface_class, CliffShape, MeshStats, MesherScratch,
    SurfaceClass, ABYSS_WALL_BOTTOM_Y, AO_RADIUS_CELLS, AO_STRENGTH, ATTRIBUTE_UV_1,
    CHUNK_DUAL_CELLS, FOOT_RISE, FOOT_WIDTH, MAX_CHUNK_REBUILDS_PER_FRAME, RAIL_HEIGHT, RAIL_WIDTH,
    RIM_DROP, RIM_WIDTH, WALL_FOOT_AO, WALL_JITTER_AMPLITUDE, WALL_ROW_SPACING,
};
pub use picking::{pick_terrain, TerrainHit};
pub use prepared::{
    ImageStore, ImageStream, KeptTextures, PreparedTerrain, StreamState, TerrainPlan,
};
pub use theme_gpu::{load_theme_texture_arrays, setup_theme_lighting, ThemeGpuTextures};

use asset_baker::{TerrainTheme, TerrainThemeError};
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::render::mesh::MeshAabb;
use sim_map::grid::{GameMap, MapCell};
use sim_map::validation::CellRect;
use std::path::Path;

/// ECS Resource managing authoritative map data and change notification revisions.
#[derive(Resource)]
pub struct TerrainState {
    /// Authoritative simulation game map.
    pub map: GameMap,
    /// Monotonically increasing revision counter incremented on every modification.
    pub revision: u64,
    /// Bounding rectangle of recently edited cells awaiting chunk rebuilds.
    pub dirty_cells: Option<CellRect>,
    /// The cliff shape the chunks are drawn in, from the match's or editor's unit catalog
    /// ([`CliffShape::for_units`]); chunk rebuilds read it.
    pub cliff_shape: CliffShape,
}

impl TerrainState {
    /// Creates a new terrain state wrapping the given map, drawn in the widest cliff shape
    /// ([`CliffShape::WIDEST`]); [`Self::with_cliff_shape`] sets the catalog's.
    #[must_use]
    pub fn new(map: GameMap) -> Self {
        Self::with_cliff_shape(map, CliffShape::WIDEST)
    }

    /// Creates a new terrain state wrapping the given map, drawn in `cliff_shape`.
    #[must_use]
    pub fn with_cliff_shape(map: GameMap, cliff_shape: CliffShape) -> Self {
        Self {
            map,
            revision: 0,
            dirty_cells: None,
            cliff_shape,
        }
    }

    /// Applies a mutation closure to all cells within `rect` and marks them dirty.
    pub fn apply_cells(&mut self, rect: CellRect, mut f: impl FnMut(u32, u32, &mut MapCell)) {
        let w = self.map.width();
        let h = self.map.height();
        let min_x = rect.min.0.min(w - 1);
        let max_x = rect.max_inclusive.0.min(w - 1);
        let min_y = rect.min.1.min(h - 1);
        let max_y = rect.max_inclusive.1.min(h - 1);

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                if let Ok(cell) = self.map.cell_mut(x, y) {
                    f(x, y, cell);
                }
            }
        }

        self.mark_dirty(rect);
    }

    /// Marks a cell rectangle dirty, unioning it with existing unbuilt edits.
    pub fn mark_dirty(&mut self, rect: CellRect) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty_cells = Some(match self.dirty_cells {
            Some(prev) => CellRect {
                min: (prev.min.0.min(rect.min.0), prev.min.1.min(rect.min.1)),
                max_inclusive: (
                    prev.max_inclusive.0.max(rect.max_inclusive.0),
                    prev.max_inclusive.1.max(rect.max_inclusive.1),
                ),
            },
            None => rect,
        });
    }
}

/// Metadata and handle entry for a single spatial chunk.
#[derive(Debug, Clone)]
pub struct ChunkEntry {
    /// Entity owning this chunk's mesh and transform components.
    pub entity: Entity,
    /// Handle to the chunk's [`Mesh`] asset.
    pub mesh: Handle<Mesh>,
    /// Whether this chunk requires geometry rebuilding.
    pub dirty: bool,
    /// Chunk grid column index.
    pub chunk_x: u32,
    /// Chunk grid row index.
    pub chunk_y: u32,
}

/// ECS Resource managing all partitioned terrain chunks.
#[derive(Resource, Default)]
pub struct TerrainChunks {
    /// Spatial grid chunks in row-major order.
    pub chunks: Vec<ChunkEntry>,
    /// Number of chunk columns: `(width + 1).div_ceil(CHUNK_DUAL_CELLS)`, enough to cover all
    /// `width + 1` dual-grid columns.
    pub cols: u32,
    /// Number of chunk rows: `(height + 1).div_ceil(CHUNK_DUAL_CELLS)`, enough to cover all
    /// `height + 1` dual-grid rows.
    pub rows: u32,
}

/// ECS Resource holding the handle to the active [`TerrainMaterial`].
#[derive(Resource, Clone, Deref)]
pub struct TerrainMaterialHandle(pub Handle<TerrainMaterial>);

/// ECS Resource holding handles to dynamic splat and tactical overlay textures.
#[derive(Resource, Clone)]
pub struct TerrainFieldImages {
    /// Handle to the RGBA8 splat weight texture.
    pub splat: Handle<Image>,
    /// Handle to the unfilterable RGBA8 tactical overlay texture.
    pub overlay: Handle<Image>,
    /// Handle to the `R8Unorm` fog field, a render-world asset written in place there
    /// ([`create_fog_field_image`]).
    pub fog_field: Handle<Image>,
    /// Handle to the `R8Unorm` creep coverage, a render-world asset written in place there
    /// ([`create_creep_coverage_image`]).
    pub creep_coverage: Handle<Image>,
}

/// ECS Resource storing the CPU copy of terrain shader parameters.
#[derive(Resource, Clone, Deref, DerefMut)]
pub struct TerrainParamsState(pub TerrainParams);

/// Terrain rendering plugin.
pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<TerrainMaterial>::default())
            .init_resource::<MesherScratch>()
            .init_resource::<TerrainChunks>()
            .add_systems(
                Update,
                update_terrain_system.run_if(resource_exists::<TerrainState>),
            );
        // Every terrain material binds the creep looks; until a battle's looks are loaded the
        // buffer holds one look no terrain reads. A headless app has no storage buffer assets
        // and draws nothing.
        if let Some(mut buffers) = app
            .world_mut()
            .get_resource_mut::<Assets<bevy::render::storage::ShaderStorageBuffer>>()
        {
            buffers.insert(
                CREEP_LOOKS_BUFFER.id(),
                bevy::render::storage::ShaderStorageBuffer::from(vec![CreepLookParams::NONE]),
            );
        }
    }
}

/// System updating dirty terrain chunks, synchronizing uniform parameters,
/// and uploading partial dirty rects to splat and overlay textures.
// PERFORMANCE RATIONALE:
// Why: Rebuilding all chunks on large maps stalls the main thread.
// What: We limit chunk rebuilds to at most `MAX_CHUNK_REBUILDS_PER_FRAME` (8) per frame,
// reusing `MesherScratch` to eliminate dynamic heap allocations.
// Splat and overlay textures are updated at most once per frame across the accumulated dirty rect.
// Trade-off: A large edit takes several frames to appear in full, and the accumulated dirty rect
// may re-upload texels that did not change.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn update_terrain_system(
    mut commands: Commands<'_, '_>,
    mut terrain_state: ResMut<'_, TerrainState>,
    mut terrain_chunks: ResMut<'_, TerrainChunks>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut scratch: ResMut<'_, MesherScratch>,
    mut materials: ResMut<'_, Assets<TerrainMaterial>>,
    mut images: ResMut<'_, Assets<Image>>,
    mat_handle: Option<Res<'_, TerrainMaterialHandle>>,
    params_state: Option<Res<'_, TerrainParamsState>>,
    field_images: Option<Res<'_, TerrainFieldImages>>,
) {
    // 1. Check for newly marked dirty cell regions
    if terrain_state.dirty_cells.is_some() {
        if let Some(rect) = terrain_state.bypass_change_detection().dirty_cells.take() {
            let w = terrain_state.map.width();
            let h = terrain_state.map.height();

            // Write dirty rect into splat and overlay textures at most once per frame
            if let Some(ref fields) = field_images {
                if let Some(splat_img) = images.get_mut(&fields.splat) {
                    update_splat_image(&terrain_state.map, splat_img, Some(rect));
                }
                if let Some(overlay_img) = images.get_mut(&fields.overlay) {
                    update_overlay_image(&terrain_state.map, None, None, overlay_img, Some(rect));
                }
            }

            // Editing cell (x, y) dirties dual cells x-2..=x+3, y-2..=y+3
            let min_dual_x = rect.min.0.saturating_sub(2);
            let max_dual_x = (rect.max_inclusive.0 + 3).min(w);
            let min_dual_y = rect.min.1.saturating_sub(2);
            let max_dual_y = (rect.max_inclusive.1 + 3).min(h);

            let min_chunk_x = min_dual_x / CHUNK_DUAL_CELLS;
            let max_chunk_x = max_dual_x / CHUNK_DUAL_CELLS;
            let min_chunk_y = min_dual_y / CHUNK_DUAL_CELLS;
            let max_chunk_y = max_dual_y / CHUNK_DUAL_CELLS;

            for chunk in &mut terrain_chunks.chunks {
                if chunk.chunk_x >= min_chunk_x
                    && chunk.chunk_x <= max_chunk_x
                    && chunk.chunk_y >= min_chunk_y
                    && chunk.chunk_y <= max_chunk_y
                {
                    chunk.dirty = true;
                }
            }
        }
    }

    // 2. Rebuild up to MAX_CHUNK_REBUILDS_PER_FRAME dirty chunks
    let mut rebuild_count = 0;
    for chunk in &mut terrain_chunks.chunks {
        if chunk.dirty {
            if let Some(mesh) = meshes.get_mut(&chunk.mesh) {
                build_chunk_mesh(
                    &terrain_state.map,
                    terrain_state.cliff_shape,
                    chunk.chunk_x,
                    chunk.chunk_y,
                    &mut scratch,
                );
                apply_scratch_to_mesh(&scratch, mesh);

                // Bevy 0.15 does not automatically recompute AABBs after mesh buffer mutation
                if let Some(aabb) = mesh.compute_aabb() {
                    commands.entity(chunk.entity).insert(aabb);
                }

                chunk.dirty = false;
                rebuild_count += 1;
                if rebuild_count >= MAX_CHUNK_REBUILDS_PER_FRAME {
                    break;
                }
            }
        }
    }

    // 3. Sync uniform params to GPU material if changed
    if let Some(ref params) = params_state {
        if params.is_changed() {
            if let Some(handle) = mat_handle {
                if let Some(mat) = materials.get_mut(&handle.0) {
                    mat.extension.params = ***params;
                }
            }
        }
    }
}

/// Spawns the complete terrain hierarchy: material, texture arrays, splat/overlay fields,
/// chunks, directional/ambient lighting, and void backdrop plane. The cliffs are drawn in
/// `cliff_shape` ([`CliffShape::for_units`] of the unit catalog the terrain is shown with).
///
/// # Errors
/// Returns [`TerrainThemeError`] if required baked texture files cannot be loaded from `assets_dir`.
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn spawn_terrain(
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<TerrainMaterial>,
    std_materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    theme: &TerrainTheme,
    map: GameMap,
    cliff_shape: CliffShape,
    assets_dir: &Path,
) -> Result<(), TerrainThemeError> {
    spawn_terrain_owned(
        commands,
        meshes,
        materials,
        std_materials,
        images,
        theme,
        map,
        cliff_shape,
        assets_dir,
        None,
        None,
        TerrainLayers::default(),
        None,
    )
    .map(|_| ())
}

/// Spawns terrain with optional explicit ownership for runtime reset and tab visibility.
///
/// All chunks, the directional light and the backdrop become children of `owner`. The cliffs are
/// drawn in `cliff_shape`, which [`TerrainState`] keeps for chunk rebuilds.
/// Existing editor callers use [`spawn_terrain`] without a runtime owner. `overlay_flags`
/// replaces the theme's default flags. `layers` are the battle's presentation layers: the fog
/// of war's look for a battle presented to a player sets [`OVERLAY_FLAG_FOG_OF_WAR`] and shades
/// the ground from the fog field, and creep's look for a battle sets [`OVERLAY_FLAG_CREEP`] and
/// composes creep from the creep coverage; a layer without a look (the editor, the sandbox's
/// fog) never reads its texture. `decals`, the map's validated terrain decals (plan
/// `2026-12-16-map-look` D-7), sets [`OVERLAY_FLAG_DECALS`] and binds their textures; without
/// them the decal bindings hold neutral texels the shader never reads. Returns the handle of
/// the terrain's fog field, which the map's doodads ([`crate::doodads`]) share.
///
/// # Errors
/// Returns [`TerrainThemeError`] if a required real texture cannot be loaded.
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn spawn_terrain_owned(
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<TerrainMaterial>,
    std_materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    theme: &TerrainTheme,
    map: GameMap,
    cliff_shape: CliffShape,
    assets_dir: &Path,
    owner: Option<Entity>,
    overlay_flags: Option<u32>,
    layers: TerrainLayers,
    decals: Option<&TerrainDecals>,
) -> Result<Handle<Image>, TerrainThemeError> {
    let (store, made) = ImageStore::new(images);
    let plan = TerrainPlan {
        theme,
        map,
        cliff_shape,
        overlay_flags,
        layers,
        decals,
    };
    let terrain = PreparedTerrain::prepare(plan, assets_dir, &mut KeptTextures::default(), &store)?;
    made.add_to(images, usize::MAX);
    Ok(terrain.spawn(commands, meshes, materials, std_materials, owner))
}
