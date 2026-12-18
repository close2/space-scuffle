//! The map editor draws the open map's decorations with the battle's renderers (plan
//! `docs/plans/2026-12-16-map-look.md` WP6): sprites through [`crate::doodads`] and decals
//! through the terrain material's decal textures ([`crate::terrain::decals`]).
//!
//! # Responsibility
//! [`sync_editor_decor_system`] validates [`EditorDocument::decor`] against the map and the
//! doodad catalog and redraws it: it respawns the map's one
//! [`DoodadField`](crate::doodads::DoodadField) under the document's terrain root and replaces
//! the terrain material's two decal layout textures. The theme's sprite array is loaded once and
//! kept; the terrain's decal arrays are loaded with the terrain
//! ([`crate::editor::document_load`]).
//!
//! # How it fits
//! It runs after the document load system. A redraw happens only when the drawn key changes:
//! the terrain root (a new document), the decor revision (a Decor edit, undo or redo) or the
//! map's validated revision (a map edit, after the validation debounce: sprites stand on the
//! new ground and the decor is checked against the new cells).
//!
//! # Invariants
//! - **Steady state does nothing:** an unchanged key returns after one comparison, without
//!   allocating, spawning or touching an asset (charter §3.3).
//! - **Never partly drawn:** a decoration that fails validation is not redrawn; the last valid
//!   drawing stays and [`EditorDecorView::problem`] names the reason, which the inspector shows.

use std::path::Path;

use asset_baker::doodads::decor::{validate, DecalLayout, DECAL_SLOTS_PER_CELL};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::sprite_bake::AlphaBounds;
use asset_baker::doodads::{DoodadCatalog, DoodadTheme};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::assets::ResolvedAssetsRoot;
use crate::doodads::{load_sprite_array, spawn_doodad_field, DoodadMaterial, DoodadSpawn};
use crate::editor::document::EditorDocument;
use crate::editor::document_load::EditorTerrainRoot;
use crate::terrain::decals::{decal_cells_image, decal_table_image};
use crate::terrain::{TerrainFieldImages, TerrainMaterial, TerrainMaterialHandle, TerrainState};

/// The doodad catalog (`catalog/doodads.ron`), loaded at editor startup.
#[derive(Resource, Debug, Clone, Deref)]
pub struct DoodadCatalogResource(pub DoodadCatalog);

/// What the editor last drew of the decorations, and why it could not draw more.
#[derive(Resource, Debug, Default)]
pub struct EditorDecorView {
    /// `(terrain root, decor revision, validated map revision)` of the last redraw.
    drawn: Option<(Entity, u64, u64)>,
    /// The theme slug, array and per-layer covered rectangles of the loaded sprite array.
    sprite_array: Option<(String, Handle<Image>, Vec<AlphaBounds>)>,
    /// The doodad field spawned by the last redraw and the root that owns it.
    field: Option<(Entity, Entity)>,
    /// Why the current decoration is not drawn, if it is not (shown by the inspector).
    pub problem: Option<String>,
    /// Redraws so far.
    redraws: u64,
}

impl EditorDecorView {
    /// The number of redraws so far (a redraw rebuilds the sprite mesh and the decal layout).
    #[must_use]
    pub const fn redraws(&self) -> u64 {
        self.redraws
    }
}

/// The asset stores a redraw writes.
#[derive(SystemParam)]
pub struct DecorAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    doodad_materials: ResMut<'w, Assets<DoodadMaterial>>,
    terrain_materials: ResMut<'w, Assets<TerrainMaterial>>,
    images: ResMut<'w, Assets<Image>>,
}

/// The terrain a redraw draws on.
#[derive(SystemParam)]
pub struct DecorTerrain<'w, 's> {
    roots: Query<'w, 's, Entity, With<EditorTerrainRoot>>,
    state: Res<'w, TerrainState>,
    fields: Option<Res<'w, TerrainFieldImages>>,
    material: Option<Res<'w, TerrainMaterialHandle>>,
}

/// Redraws the document's decorations when the drawn key changes (module docs).
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn sync_editor_decor_system(
    mut commands: Commands<'_, '_>,
    doc: Res<'_, EditorDocument>,
    catalog: Option<Res<'_, DoodadCatalogResource>>,
    assets_root: Res<'_, ResolvedAssetsRoot>,
    terrain: DecorTerrain<'_, '_>,
    mut assets: DecorAssets<'_>,
    mut view: ResMut<'_, EditorDecorView>,
) {
    let Ok(root) = terrain.roots.get_single() else {
        return;
    };
    let key = (root, doc.decor_revision, doc.validated_revision);
    if view.drawn == Some(key) {
        return;
    }
    let view = view.as_mut();
    view.drawn = Some(key);
    view.redraws += 1;
    let slug = doc.doc.metadata.theme.as_str();
    let Some(theme) = catalog.as_ref().and_then(|c| c.theme(slug).ok()) else {
        view.problem = (!doc.decor.placements.is_empty())
            .then(|| format!("The doodad catalog has no theme '{slug}'"));
        return;
    };
    let site = DecorSite::from_document(&doc.doc);
    let layout = match validate(&doc.decor, slug, theme, &site) {
        Ok(layout) => layout,
        Err(error) => {
            view.problem = Some(format!("Decorations not redrawn: {error}"));
            return;
        }
    };
    view.problem = None;
    if let Err(message) = redraw_sprites(
        &mut commands,
        &mut assets,
        &terrain,
        view,
        (root, slug, theme),
        (&layout.sprites.sprites, assets_root.as_path()),
    ) {
        view.problem = Some(message);
    }
    redraw_decals(&mut assets, &terrain, &layout.decals);
}

/// Respawns the doodad field of `sprites` under `root`, loading the theme's sprite array on
/// first use.
fn redraw_sprites(
    commands: &mut Commands<'_, '_>,
    assets: &mut DecorAssets<'_>,
    terrain: &DecorTerrain<'_, '_>,
    view: &mut EditorDecorView,
    (root, slug, theme): (Entity, &str, &DoodadTheme),
    (sprites, assets_dir): (&[asset_baker::doodads::decor::SpriteInstance], &Path),
) -> Result<(), String> {
    if let Some((field, owner)) = view.field.take() {
        // A field of an earlier root went with it.
        if owner == root {
            commands.entity(field).despawn_recursive();
        }
    }
    if sprites.is_empty() {
        return Ok(());
    }
    let Some(fields) = terrain.fields.as_ref() else {
        return Err("The terrain has no fog field for the decorations".into());
    };
    if view.sprite_array.as_ref().is_none_or(|(s, ..)| s != slug) {
        let (array, bounds) = load_sprite_array(theme, assets_dir)
            .map_err(|error| format!("Cannot load the doodad sprites: {error}"))?;
        view.sprite_array = Some((slug.to_string(), assets.images.add(array), bounds));
    }
    let Some((_, array, bounds)) = view.sprite_array.as_ref() else {
        return Err("invariant: the sprite array was loaded above".into());
    };
    let field = spawn_doodad_field(
        commands,
        (
            &mut assets.meshes,
            &mut assets.doodad_materials,
            &mut assets.images,
        ),
        (array.clone(), bounds),
        sprites,
        DoodadSpawn {
            map: &terrain.state.map,
            assets_dir,
            fog_field: fields.fog_field.clone(),
            fog_of_war: None,
            owner: Some(root),
        },
    );
    view.field = Some((field, root));
    Ok(())
}

/// Points the terrain material at new decal layout textures for `layout`.
fn redraw_decals(
    assets: &mut DecorAssets<'_>,
    terrain: &DecorTerrain<'_, '_>,
    layout: &DecalLayout,
) {
    let Some(handle) = terrain.material.as_ref() else {
        return;
    };
    let cells = assets.images.add(decal_cells_image(layout));
    let table = assets.images.add(decal_table_image(layout));
    if let Some(material) = assets.terrain_materials.get_mut(&handle.0) {
        material.extension.decal_cells = cells;
        material.extension.decal_table = table;
    }
}

/// A decal layout of a `width × height` map with no decal: the layout the editor's terrain
/// starts with, so the theme's decal arrays are bound before the first decal is placed.
#[must_use]
pub fn empty_decal_layout(width: u32, height: u32) -> DecalLayout {
    DecalLayout {
        width,
        height,
        decals: Vec::new(),
        cells: vec![[0; DECAL_SLOTS_PER_CELL]; (width as usize) * (height as usize)],
    }
}
