//! A terrain made ready away from the ECS: its textures, field images and chunk meshes.
//!
//! # Responsibility
//! [`PreparedTerrain::prepare`] does all the work of showing a map that needs no ECS access: it
//! decodes the theme's and the decals' textures, builds their mip chains, writes the field images
//! and meshes every chunk. It runs on any thread, so a match loads while the window keeps drawing
//! ([`crate::runtime_battle::loading`]). [`PreparedTerrain::spawn`] then puts the terrain into the
//! world in one step. [`spawn_terrain_owned`](super::spawn_terrain_owned) does one after the other.
//!
//! # How it fits
//! ```text
//! any thread   prepare --images--> ImageStore --(handle, image)--> ImageStream
//! main thread  ImageStream::add_to(Assets<Image>), then PreparedTerrain::spawn
//! ```
//! [`KeptTextures`] holds the textures that belong to a theme and not to a map. A match started
//! after another on the same theme uses them again: nothing is read, decoded or uploaded twice.
//!
//! # Invariants
//! - Every handle in a prepared terrain is a kept one or was given out by the [`ImageStore`] it was
//!   prepared with, so once the stream is drained each names a real image.
//! - One set of textures is kept per kind: a match on another theme releases the earlier theme's.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};

use asset_baker::doodads::sprite_bake::AlphaBounds;
use asset_baker::doodads::DoodadTheme;
use asset_baker::{TerrainTheme, TerrainThemeError};
use bevy::asset::AssetHandleProvider;
use bevy::pbr::ExtendedMaterial;
use bevy::prelude::*;
use bevy::render::mesh::MeshAabb;
use bevy::render::primitives::Aabb;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::PrimitiveTopology;
use sim_map::grid::GameMap;

use super::decals::{decal_layout_images, load_decal_arrays, TerrainDecals};
use super::fields::{
    create_creep_coverage_image, create_fog_field_image, create_overlay_image, create_splat_image,
};
use super::material::{
    self, create_default_terrain_base_material, FogOfWarParams, TerrainExtension, TerrainLayers,
    TerrainMaterial, TerrainParams, CREEP_LOOKS_BUFFER, OVERLAY_FLAG_DECALS,
};
use super::mesher::{
    apply_scratch_to_mesh, build_chunk_mesh, CliffShape, MesherScratch, CHUNK_DUAL_CELLS,
};
use super::theme_gpu::{self, load_backdrop_image, load_theme_texture_arrays};
use super::{
    ChunkEntry, TerrainChunks, TerrainFieldImages, TerrainMaterialHandle, TerrainParamsState,
    TerrainState,
};

/// An image made away from [`Assets<Image>`], with the handle it is to be stored under.
type MadeImage = (Handle<Image>, Image);

/// Takes finished images on any thread and gives out their handles at once.
#[derive(Clone)]
pub struct ImageStore {
    handles: AssetHandleProvider,
    made: Sender<MadeImage>,
}

/// How [`ImageStream::add_to`] left the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamState {
    /// The limit was reached; more images may wait.
    Limited,
    /// Every image made so far is stored.
    Drained,
    /// Every image is stored and no store is left to make another.
    Closed,
}

/// The receiving end of an [`ImageStore`], on the main thread.
pub struct ImageStream(Mutex<Receiver<MadeImage>>);

impl ImageStore {
    /// A store of images for `images`, and the stream they arrive on.
    #[must_use]
    pub fn new(images: &Assets<Image>) -> (Self, ImageStream) {
        let (made, received) = std::sync::mpsc::channel();
        let store = Self {
            handles: images.get_handle_provider(),
            made,
        };
        (store, ImageStream(Mutex::new(received)))
    }

    /// Hands `image` over and returns the handle it will be stored under.
    #[must_use]
    pub fn add(&self, image: Image) -> Handle<Image> {
        let handle = self.handles.reserve_handle().typed::<Image>();
        // Without a receiver the load was abandoned, and nobody will use the handle either.
        let _ = self.made.send((handle.clone(), image));
        handle
    }
}

impl ImageStream {
    /// Stores the images that have arrived until `max_bytes` of pixels are reached, at least one
    /// if there is any.
    pub fn add_to(&self, images: &mut Assets<Image>, max_bytes: usize) -> StreamState {
        let received = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut stored = 0;
        while stored < max_bytes {
            match received.try_recv() {
                Ok((handle, image)) => {
                    stored = stored.saturating_add(image.data.len());
                    images.insert(handle.id(), image);
                }
                Err(TryRecvError::Empty) => return StreamState::Drained,
                Err(TryRecvError::Disconnected) => return StreamState::Closed,
            }
        }
        StreamState::Limited
    }
}

/// The textures of a terrain theme that no map changes.
#[derive(Debug, Clone)]
struct ThemeTextures {
    albedo: Handle<Image>,
    normal: Handle<Image>,
    orm: Handle<Image>,
    macro_map: Handle<Image>,
    detail: Handle<Image>,
    backdrop: Handle<Image>,
}

/// A doodad theme's sprite array and the covered rectangle of each of its layers.
pub type SpriteTextures = (Handle<Image>, Arc<[AlphaBounds]>);

/// The textures of the themes shown last, for the next match on the same ones.
// PERFORMANCE RATIONALE:
// Why: Every match start decoded and uploaded the same theme again, 1.7 to 2.4 s of a rematch.
// What: The handles stay here, keyed by the theme they were made from, across matches.
// Trade-off: The last theme's textures (about 0.25 GiB for the shipped one) stay in memory on the
// setup screen between matches, and an edit of its files shows only after a restart.
#[derive(Resource, Debug, Clone, Default)]
pub struct KeptTextures {
    theme: Option<(TerrainTheme, ThemeTextures)>,
    /// Decal albedo and normal arrays.
    decals: Option<(DoodadTheme, [Handle<Image>; 2])>,
    sprites: Option<(DoodadTheme, SpriteTextures)>,
}

impl KeptTextures {
    /// Whether the ground textures of the theme `slug` are kept.
    #[must_use]
    pub fn holds(&self, slug: &str) -> bool {
        self.theme
            .as_ref()
            .is_some_and(|(theme, _)| theme.slug == slug)
    }

    /// The kept albedo array of the theme `slug`. Its pixels may still be on their way.
    #[must_use]
    pub fn albedo(&self, slug: &str) -> Option<&Handle<Image>> {
        let (theme, textures) = self.theme.as_ref()?;
        (theme.slug == slug).then_some(&textures.albedo)
    }

    /// Loads every texture of `theme` and of its `doodads` that is not kept yet.
    ///
    /// # Errors
    /// [`TerrainThemeError`] if a required texture cannot be loaded.
    pub(crate) fn fill(
        &mut self,
        theme: &TerrainTheme,
        doodads: &DoodadTheme,
        assets_dir: &Path,
        images: &ImageStore,
    ) -> Result<(), TerrainThemeError> {
        self.theme(theme, assets_dir, images)?;
        self.decals(Some(doodads), assets_dir, images)?;
        self.sprites(doodads, assets_dir, images)?;
        Ok(())
    }

    fn theme(
        &mut self,
        theme: &TerrainTheme,
        assets_dir: &Path,
        images: &ImageStore,
    ) -> Result<ThemeTextures, TerrainThemeError> {
        if let Some((_, textures)) = self.theme.as_ref().filter(|(kept, _)| kept == theme) {
            return Ok(textures.clone());
        }
        let arrays = load_theme_texture_arrays(theme, assets_dir)?;
        let backdrop = load_backdrop_image(theme, assets_dir)?;
        let textures = ThemeTextures {
            albedo: images.add(arrays.albedo),
            normal: images.add(arrays.normal),
            orm: images.add(arrays.orm),
            macro_map: images.add(arrays.macro_map),
            detail: images.add(arrays.detail),
            backdrop: images.add(backdrop),
        };
        self.theme = Some((theme.clone(), textures.clone()));
        Ok(textures)
    }

    /// The decal arrays of `theme`; the neutral ones without a theme, which are never kept.
    fn decals(
        &mut self,
        theme: Option<&DoodadTheme>,
        assets_dir: &Path,
        images: &ImageStore,
    ) -> Result<[Handle<Image>; 2], TerrainThemeError> {
        let kept = self.decals.as_ref().filter(|(kept, _)| Some(kept) == theme);
        if let Some((_, arrays)) = kept {
            return Ok(arrays.clone());
        }
        let (albedo, normal) = load_decal_arrays(theme, assets_dir)?;
        let arrays = [images.add(albedo), images.add(normal)];
        if let Some(theme) = theme {
            self.decals = Some((theme.clone(), arrays.clone()));
        }
        Ok(arrays)
    }

    /// The sprite array of the doodad `theme`, whose layers are read beneath `assets_dir`.
    ///
    /// # Errors
    /// As [`load_sprite_array`](crate::doodads::load_sprite_array).
    pub fn sprites(
        &mut self,
        theme: &DoodadTheme,
        assets_dir: &Path,
        images: &ImageStore,
    ) -> Result<SpriteTextures, TerrainThemeError> {
        if let Some((_, textures)) = self.sprites.as_ref().filter(|(kept, _)| kept == theme) {
            return Ok(textures.clone());
        }
        let (array, bounds) = crate::doodads::load_sprite_array(theme, assets_dir)?;
        let textures = (images.add(array), Arc::from(bounds));
        self.sprites = Some((theme.clone(), textures.clone()));
        Ok(textures)
    }
}

/// Which terrain to prepare, and how it is drawn.
pub struct TerrainPlan<'a> {
    /// The theme the ground is drawn with.
    pub theme: &'a TerrainTheme,
    /// The map's cells.
    pub map: GameMap,
    /// The cliff shape the chunks are meshed in.
    pub cliff_shape: CliffShape,
    /// Replaces the theme's default overlay flags.
    pub overlay_flags: Option<u32>,
    /// The battle's presentation layers.
    pub layers: TerrainLayers,
    /// The map's validated decals.
    pub decals: Option<&'a TerrainDecals>,
}

/// One meshed chunk: its grid column and row, geometry and bounds.
struct PreparedChunk {
    column: u32,
    row: u32,
    mesh: Mesh,
    bounds: Option<Aabb>,
}

/// A terrain that is ready to be spawned (module docs).
pub struct PreparedTerrain {
    theme: TerrainTheme,
    map: GameMap,
    cliff_shape: CliffShape,
    params: TerrainParams,
    fog_of_war: FogOfWarParams,
    fields: TerrainFieldImages,
    textures: ThemeTextures,
    decal_arrays: [Handle<Image>; 2],
    /// Per-cell slots, then the per-decal table.
    decal_layout: [Handle<Image>; 2],
    chunks: Vec<PreparedChunk>,
    columns: u32,
    rows: u32,
}

impl PreparedTerrain {
    /// Prepares the terrain `plan` describes from the baked files under `assets_dir`, using the
    /// textures in `kept` that fit and leaving the new ones there. The images it makes go to
    /// `images`.
    ///
    /// # Errors
    /// [`TerrainThemeError`] if a required texture cannot be loaded.
    pub fn prepare(
        plan: TerrainPlan<'_>,
        assets_dir: &Path,
        kept: &mut KeptTextures,
        images: &ImageStore,
    ) -> Result<Self, TerrainThemeError> {
        let TerrainPlan {
            theme,
            map,
            cliff_shape,
            overlay_flags,
            layers,
            decals,
        } = plan;
        let textures = kept.theme(theme, assets_dir, images)?;
        let decal_arrays = kept.decals(decals.map(|decals| &decals.theme), assets_dir, images)?;
        let (cells, table) = decal_layout_images(decals);
        let splat = create_splat_image(&map);
        let mut params = spawn_params(theme, &splat, overlay_flags, layers);
        if decals.is_some() {
            params.overlay_flags |= OVERLAY_FLAG_DECALS;
        }
        let (width, height) = (map.width(), map.height());
        let fields = TerrainFieldImages {
            splat: images.add(splat),
            overlay: images.add(create_overlay_image(&map)),
            fog_field: images.add(create_fog_field_image(width, height)),
            creep_coverage: images.add(create_creep_coverage_image(
                width,
                height,
                layers.creep_coverage_layers(),
            )),
        };
        // The dual grid has `width + 1` columns and `height + 1` rows (dual cell `i` straddles
        // cells `i - 1` and `i`), so the chunk grid is sized from those counts: on a side that is
        // a multiple of `CHUNK_DUAL_CELLS` the last chunk holds only the final dual column or
        // row, and `build_chunk_mesh` clips its cell range to nothing.
        let columns = (width + 1).div_ceil(CHUNK_DUAL_CELLS);
        let rows = (height + 1).div_ceil(CHUNK_DUAL_CELLS);
        let chunks = mesh_chunks(&map, cliff_shape, columns, rows);
        Ok(Self {
            theme: theme.clone(),
            map,
            cliff_shape,
            params,
            fog_of_war: layers.fog_of_war.unwrap_or(FogOfWarParams::CLEAR),
            fields,
            textures,
            decal_arrays,
            decal_layout: [images.add(cells), images.add(table)],
            chunks,
            columns,
            rows,
        })
    }

    /// Spawns the material, the chunks, the light and the backdrop, as children of `owner` if
    /// there is one, and inserts the terrain's resources. Returns the handle of its fog field,
    /// which the map's doodads ([`crate::doodads`]) share.
    #[expect(
        clippy::cast_precision_loss,
        reason = "map cell coordinates stay far below the range of f32"
    )]
    pub fn spawn(
        self,
        commands: &mut Commands<'_, '_>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<TerrainMaterial>,
        std_materials: &mut Assets<StandardMaterial>,
        owner: Option<Entity>,
    ) -> Handle<Image> {
        let size = Vec2::new(self.map.width() as f32, self.map.height() as f32);
        let material = materials.add(self.material());
        let mut chunks = Vec::with_capacity(self.chunks.len());
        for chunk in self.chunks {
            let mesh = meshes.add(chunk.mesh);
            let mut entity = commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                Visibility::default(),
            ));
            if let Some(bounds) = chunk.bounds {
                entity.insert(bounds);
            }
            if let Some(parent) = owner {
                entity.set_parent(parent);
            }
            chunks.push(ChunkEntry {
                entity: entity.id(),
                mesh,
                dirty: false,
                chunk_x: chunk.column,
                chunk_y: chunk.row,
            });
        }
        let picture = self.textures.backdrop;
        let backdrop = theme_gpu::spawn_backdrop(commands, meshes, std_materials, picture, size);
        if let Some(parent) = owner {
            commands.entity(backdrop).set_parent(parent);
        }
        theme_gpu::setup_theme_lighting_owned(commands, &self.theme, owner);

        commands.insert_resource(TerrainState::with_cliff_shape(self.map, self.cliff_shape));
        commands.insert_resource(TerrainChunks {
            chunks,
            cols: self.columns,
            rows: self.rows,
        });
        commands.insert_resource(TerrainMaterialHandle(material));
        let fog_field = self.fields.fog_field.clone();
        commands.insert_resource(self.fields);
        commands.insert_resource(TerrainParamsState(self.params));
        fog_field
    }

    /// The terrain material binding this terrain's textures and parameters.
    fn material(&self) -> TerrainMaterial {
        let [decal_albedo, decal_normal] = self.decal_arrays.clone();
        let [decal_cells, decal_table] = self.decal_layout.clone();
        ExtendedMaterial {
            base: create_default_terrain_base_material(),
            extension: TerrainExtension {
                params: self.params,
                albedo: self.textures.albedo.clone(),
                normal: self.textures.normal.clone(),
                orm: self.textures.orm.clone(),
                splat: self.fields.splat.clone(),
                overlay: self.fields.overlay.clone(),
                fog_of_war: self.fog_of_war,
                fog_field: self.fields.fog_field.clone(),
                creep_looks: CREEP_LOOKS_BUFFER,
                creep_coverage: self.fields.creep_coverage.clone(),
                macro_map: self.textures.macro_map.clone(),
                detail: self.textures.detail.clone(),
                decal_cells,
                decal_table,
                decal_albedo,
                decal_normal,
            },
        }
    }
}

/// Meshes every chunk of the `columns` by `rows` chunk grid of `map`, in row-major order.
fn mesh_chunks(
    map: &GameMap,
    cliff_shape: CliffShape,
    columns: u32,
    rows: u32,
) -> Vec<PreparedChunk> {
    let mut scratch = MesherScratch::default();
    let grid = (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row)));
    grid.map(|(column, row)| {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        build_chunk_mesh(map, cliff_shape, column, row, &mut scratch);
        apply_scratch_to_mesh(&scratch, &mut mesh);
        let bounds = mesh.compute_aabb();
        PreparedChunk {
            column,
            row,
            mesh,
            bounds,
        }
    })
    .collect()
}

/// The terrain uniform of a spawned map: the theme's parameters, this map's macro-map offset
/// (a presentation hash of its splat, plan `2026-12-16-map-look` D-3), the overlay flags (the
/// given ones, or the theme's default) and the flags of the presentation `layers`.
fn spawn_params(
    theme: &TerrainTheme,
    splat_image: &Image,
    overlay_flags: Option<u32>,
    layers: TerrainLayers,
) -> TerrainParams {
    let size = splat_image.texture_descriptor.size;
    let mut params = TerrainParams::from_theme(theme, size.width, size.height);
    params.macro_offset = material::macro_offset(
        &splat_image.data,
        theme.macro_map.as_ref().map_or(1.0, |m| m.period_units),
    );
    if let Some(flags) = overlay_flags {
        params.overlay_flags = flags;
    }
    params.overlay_flags |= layers.overlay_flags();
    params
}
