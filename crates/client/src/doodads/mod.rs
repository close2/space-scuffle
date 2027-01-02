//! Doodad sprites on the map (plan `docs/plans/2026-12-16-map-look.md` D-8 to D-10): the
//! sidecar's validated sprites drawn as one alpha-tested, camera-facing mesh per map.
//!
//! # Responsibility
//! - [`load_map_doodads`] reads a map's decoration sidecar and the theme's doodad catalog and
//!   validates its sprite placements ([`asset_baker::doodads::decor::resolve_sprites`]). A map
//!   without a sidecar, or whose sidecar holds no sprite, has no doodads; a sidecar that fails
//!   validation is a typed error and is never partly used.
//! - [`load_sprite_array`] stacks the baked sprite layers into one `texture_2d_array` with the
//!   coverage-preserving mips of [`asset_baker::doodads::sprite_bake::sprite_mip_chain`], and
//!   measures each layer's covered rectangle ([`alpha_bounds`]).
//! - [`build_doodad_mesh`] writes one quad per sprite: four corners at the sprite's anchor, each
//!   with its offset along the camera's axes, its texture coordinate and the sprite's layer,
//!   tint and sway; `doodad.wgsl` turns the quads toward the camera.
//! - [`spawn_doodads`] (and [`spawn_doodad_field`], for a caller that keeps the sprite array, the
//!   map editor) spawns the map's one [`DoodadField`] entity with the mesh and a
//!   [`DoodadMaterial`] that shares the terrain's fog field, and a map-sized cover texture
//!   ([`cover`]) that hides a sprite under a standing structure.
//!
//! # How it fits
//! The battle loads the sprites with the decals ([`crate::runtime_battle::BattleDefinition`])
//! and spawns them after the terrain, whose fog field handle they share. The mesh and the sprite
//! array are written once at map load; afterwards only the cover changes, and only the cells of
//! a structure footprint that appeared or vanished ([`cover::update_doodad_cover`]). The
//! simulation never sees any of it (D-9).
//!
//! # Invariants
//! - A quad's lowest covered texel row stands on its anchor, and the drawn object (not the
//!   image's clear margin) is `height` world units tall on the billboard.
//! - Array layer `i` is the theme's `i`-th sprite look ([`DoodadTheme::sprite_layers`]), the
//!   layer every [`SpriteInstance`] names.

pub mod cover;
pub mod material;

pub use material::{DoodadMaterial, DoodadParams, DOODAD_FLAG_FOG_OF_WAR, DOODAD_SHADER_PATH};

use crate::parallel::{load_workers, map_in_parallel};
use crate::terrain::{DecalLoadError, FogOfWarParams};
use crate::user_folders::shown;
use asset_baker::doodads::decor::{load_sidecar, resolve_sprites, SpriteInstance, SpriteLayout};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::sprite_bake::{
    alpha_bounds, sprite_mip_chain, AlphaBounds, SPRITE_TEXTURE_SIZE,
};
use asset_baker::doodads::{DoodadCatalog, DoodadTheme};
use asset_baker::TerrainThemeError;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, MeshVertexAttribute, PrimitiveTopology};
use bevy::render::primitives::Aabb;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, TextureViewDimension,
};
use sim_map::GameMap;
use std::path::Path;

/// A map's validated sprites and the doodad theme whose layers they name.
#[derive(Debug, Clone, PartialEq)]
pub struct MapDoodads {
    /// The doodad theme (its sprite looks give the array layers).
    pub theme: DoodadTheme,
    /// The validated sprites, in file order.
    pub layout: SpriteLayout,
}

/// Marks the one entity that draws a map's doodads.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoodadField;

/// The doodad renderer: registers [`DoodadMaterial`] without a prepass (D-10: the sprites
/// write depth in the main pass and cast no shadow-map shadow).
pub struct DoodadPlugin;

impl Plugin for DoodadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<DoodadMaterial> {
            prepass_enabled: false,
            shadows_enabled: false,
            ..default()
        });
        cover::build_cover(app);
    }
}

/// Loads the sprites of the map file `map_path` (relative to `assets_dir`), drawn with theme
/// `theme_slug`: `Ok(None)` when the map has no sidecar or its sidecar holds no sprite.
///
/// # Errors
/// [`DecalLoadError`] for a sidecar that cannot be read or fails validation, or a doodad
/// catalog that cannot be loaded or lacks the theme.
pub fn load_map_doodads(
    assets_dir: &Path,
    map_path: &Path,
    theme_slug: &str,
    site: &DecorSite,
) -> Result<Option<MapDoodads>, DecalLoadError> {
    let Some(file) = load_sidecar(&assets_dir.join(map_path))? else {
        return Ok(None);
    };
    let catalog = DoodadCatalog::load_from_assets(assets_dir)?;
    let theme = catalog.theme(theme_slug)?.clone();
    let layout = resolve_sprites(&file, theme_slug, &theme, site)?;
    if layout.sprites.is_empty() {
        return Ok(None);
    }
    Ok(Some(MapDoodads { theme, layout }))
}

/// The sprite array of `theme` and each layer's covered rectangle, in layer order.
///
/// # Errors
/// [`TerrainThemeError::MissingSource`] for a missing baked layer and
/// [`TerrainThemeError::Image`] for one that does not decode, is not
/// [`SPRITE_TEXTURE_SIZE`]², or has no covered texel.
pub fn load_sprite_array(
    theme: &DoodadTheme,
    assets_dir: &Path,
) -> Result<(Image, Vec<AlphaBounds>), TerrainThemeError> {
    let paths: Vec<_> = theme
        .sprite_layers()
        .iter()
        .map(|layer| assets_dir.join(theme.sprite_path(&layer.look.slug)))
        .collect();
    let layers = paths.len();
    let mut data = Vec::new();
    let mut bounds = Vec::with_capacity(layers);
    for layer in map_in_parallel(paths, load_workers(), |path| load_sprite_layer(&path)) {
        let (covered, chain) = layer?;
        bounds.push(covered);
        data.extend_from_slice(&chain);
    }
    Ok((sprite_array_image(data, layers), bounds))
}

/// The covered rectangle and the packed mip chain of the baked sprite at `path`.
///
/// # Errors
/// Those of [`load_sprite_array`].
fn load_sprite_layer(path: &Path) -> Result<(AlphaBounds, Vec<u8>), TerrainThemeError> {
    let base = crate::terrain::theme_gpu::decode_required(path)?;
    if base.dimensions() != (SPRITE_TEXTURE_SIZE, SPRITE_TEXTURE_SIZE) {
        return Err(TerrainThemeError::Image(format!(
            "{}: {}x{} is not the sprite size {SPRITE_TEXTURE_SIZE}x{SPRITE_TEXTURE_SIZE}",
            shown(path),
            base.width(),
            base.height()
        )));
    }
    let covered = alpha_bounds(&base)
        .ok_or_else(|| TerrainThemeError::Image(format!("{}: no covered texel", shown(path))))?;
    let mut chain = Vec::new();
    for level in sprite_mip_chain(&base) {
        chain.extend_from_slice(level.as_raw());
    }
    Ok((covered, chain))
}

/// The `Rgba8UnormSrgb` array image of `layers` stacked layers whose mip chains (down to 1×1)
/// are packed layer after layer in `data`, sampled trilinearly and clamped at its edges.
fn sprite_array_image(data: Vec<u8>, layers: usize) -> Image {
    let mut image = Image {
        data,
        texture_descriptor: TextureDescriptor {
            label: Some("doodad_sprites"),
            size: Extent3d {
                width: SPRITE_TEXTURE_SIZE,
                height: SPRITE_TEXTURE_SIZE,
                depth_or_array_layers: u32::try_from(layers.max(1)).unwrap_or(u32::MAX),
            },
            mip_level_count: SPRITE_TEXTURE_SIZE.ilog2() + 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        }),
        asset_usage: RenderAssetUsages::RENDER_WORLD,
        ..default()
    };
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Mesh attribute: a corner's offset from its anchor along the camera's right and up axes,
/// world units.
pub const ATTRIBUTE_DOODAD_CORNER: MeshVertexAttribute = MeshVertexAttribute::new(
    "Doodad_Corner",
    988_540_917,
    bevy::render::render_resource::VertexFormat::Float32x2,
);

/// Mesh attribute: the sprite's array layer, brightness factor, sway amplitude (world units)
/// and sway phase (radians).
pub const ATTRIBUTE_DOODAD_DATA: MeshVertexAttribute = MeshVertexAttribute::new(
    "Doodad_Data",
    988_540_918,
    bevy::render::render_resource::VertexFormat::Float32x4,
);

/// One quad's four corners: `(offset along right, offset along up, u, v)`, top left, top
/// right, bottom right, bottom left. The quad is `height / (v1 - v0)` wide and tall, so the
/// covered rows span `height`; its lowest covered row is at offset 0 and the covered columns
/// are centred on the anchor. A mirrored sprite samples `1 - u`.
#[must_use]
pub fn quad_corners(sprite: &SpriteInstance, bounds: &AlphaBounds) -> [[f32; 4]; 4] {
    let side = sprite.height / (bounds.v1 - bounds.v0).max(1e-3);
    let centre_u = f32::midpoint(bounds.u0, bounds.u1);
    let corner = |u: f32, v: f32| {
        let sample_u = if sprite.mirror { 1.0 - u } else { u };
        // Mirroring flips the object about the image centre, so its centre moves to 1 - c.
        let centre = if sprite.mirror {
            1.0 - centre_u
        } else {
            centre_u
        };
        [(u - centre) * side, (bounds.v1 - v) * side, sample_u, v]
    };
    [
        corner(0.0, 0.0),
        corner(1.0, 0.0),
        corner(1.0, 1.0),
        corner(0.0, 1.0),
    ]
}

/// The ground height under world point `(x, z)` of `map`: its cell's plateau, or the ramp's
/// slope on a ramp cell.
#[must_use]
pub fn ground_height(map: &GameMap, x: f32, z: f32) -> f32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "floored, clamped non-negative map coordinates are small integers"
    )]
    let (cx, cy) = (x.floor().max(0.0) as u32, z.floor().max(0.0) as u32);
    if let Some(profile) = map.ramp_profile(cx, cy) {
        let fx = sim_types::SimScalar::from_f32_lossy(x - x.floor());
        let fy = sim_types::SimScalar::from_f32_lossy(z - z.floor());
        return profile.height_at(fx, fy).to_f32();
    }
    map.cell(cx, cy)
        .map_or(0.0, |cell| cell.cliff_level.height_f32())
}

/// The doodad mesh of `sprites` on `map`, each sized by its layer's `bounds`, and its bounding
/// box. Built once at map load (render-world only: the main world keeps no copy).
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "array layers are small integers, exact in f32"
)]
pub fn build_doodad_mesh(
    sprites: &[SpriteInstance],
    bounds: &[AlphaBounds],
    map: &GameMap,
) -> (Mesh, Aabb) {
    let n = sprites.len();
    let mut anchors = Vec::with_capacity(n * 4);
    let mut uvs = Vec::with_capacity(n * 4);
    let mut corners = Vec::with_capacity(n * 4);
    let mut data = Vec::with_capacity(n * 4);
    let mut indices = Vec::with_capacity(n * 6);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for sprite in sprites {
        let Some(b) = bounds.get(sprite.layer as usize) else {
            continue;
        };
        let [x, z] = sprite.anchor;
        let anchor = Vec3::new(x, ground_height(map, x, z), z);
        let quad = quad_corners(sprite, b);
        // The quad's reach in any camera pose: its largest corner offset.
        let reach = quad
            .iter()
            .map(|c| c[0].hypot(c[1]))
            .fold(0.0_f32, f32::max);
        lo = lo.min(anchor - Vec3::splat(reach));
        hi = hi.max(anchor + Vec3::splat(reach));
        let base = u32::try_from(anchors.len()).unwrap_or(u32::MAX);
        for c in quad {
            anchors.push(anchor.to_array());
            corners.push([c[0], c[1]]);
            uvs.push([c[2], c[3]]);
            data.push([
                sprite.layer as f32,
                sprite.tint,
                sprite.sway * sprite.height,
                sprite.phase,
            ]);
        }
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, anchors);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_attribute(ATTRIBUTE_DOODAD_CORNER, corners);
    mesh.insert_attribute(ATTRIBUTE_DOODAD_DATA, data);
    mesh.insert_indices(Indices::U32(indices));
    let aabb = if lo.x <= hi.x {
        Aabb::from_min_max(lo, hi)
    } else {
        Aabb::from_min_max(Vec3::ZERO, Vec3::ZERO)
    };
    (mesh, aabb)
}

/// What [`spawn_doodads`] needs besides the sprites: the map and the terrain's
/// shared fog field and look.
pub struct DoodadSpawn<'a> {
    /// The map the sprites stand on (ground heights, cover size).
    pub map: &'a GameMap,
    /// The terrain's fog field ([`crate::terrain::TerrainFieldImages::fog_field`]).
    pub fog_field: Handle<Image>,
    /// The fog of war's look when the battle shades the fog, else `None`.
    pub fog_of_war: Option<FogOfWarParams>,
    /// The entity the doodad field becomes a child of.
    pub owner: Option<Entity>,
}

/// Spawns the [`DoodadField`] of `doodads`, whose sprite layers are read beneath `assets_dir`, and
/// returns its entity.
///
/// # Errors
/// As [`load_sprite_array`].
pub fn spawn_doodads(
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<DoodadMaterial>,
    images: &mut Assets<Image>,
    doodads: &MapDoodads,
    assets_dir: &Path,
    spawn: DoodadSpawn<'_>,
) -> Result<Entity, TerrainThemeError> {
    let (array, bounds) = load_sprite_array(&doodads.theme, assets_dir)?;
    let array = images.add(array);
    Ok(spawn_doodad_field(
        commands,
        (meshes, materials, images),
        (array, &bounds),
        &doodads.layout.sprites,
        spawn,
    ))
}

/// Spawns the [`DoodadField`] of `sprites` drawn from the sprite array `array` whose layers
/// cover `bounds` ([`load_sprite_array`]), and returns its entity. The map editor keeps one
/// array per theme and calls this on every redraw of its decorations.
pub fn spawn_doodad_field(
    commands: &mut Commands<'_, '_>,
    (meshes, materials, images): (
        &mut Assets<Mesh>,
        &mut Assets<DoodadMaterial>,
        &mut Assets<Image>,
    ),
    (array, bounds): (Handle<Image>, &[AlphaBounds]),
    sprites: &[SpriteInstance],
    spawn: DoodadSpawn<'_>,
) -> Entity {
    let (mesh, aabb) = build_doodad_mesh(sprites, bounds, spawn.map);
    let (width, height) = (spawn.map.width(), spawn.map.height());
    let cover = images.add(cover::create_cover_image(width, height));
    let material = materials.add(DoodadMaterial::new(
        (width, height),
        spawn.fog_of_war,
        array,
        spawn.fog_field,
        cover.clone(),
    ));
    let mut entity = commands.spawn((
        DoodadField,
        cover::DoodadCover {
            image: cover,
            size: UVec2::new(width, height),
        },
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        Visibility::default(),
        NotShadowCaster,
        aabb,
    ));
    if let Some(owner) = spawn.owner {
        entity.set_parent(owner);
    }
    entity.id()
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "test fixtures are exact and a failed invariant should fail the test"
)]
mod tests {
    use super::*;
    use asset_baker::doodads::SpriteClass;
    use sim_map::{CliffLevel, MapCell};

    fn sprite(mirror: bool) -> SpriteInstance {
        SpriteInstance {
            layer: 0,
            class: SpriteClass::Small,
            anchor: [2.5, 3.5],
            height: 0.5,
            radius: 0.4,
            sway: 0.1,
            tint: 1.0,
            mirror,
            phase: 0.0,
        }
    }

    const BOUNDS: AlphaBounds = AlphaBounds {
        u0: 0.25,
        v0: 0.5,
        u1: 0.5,
        v1: 0.75,
    };

    #[test]
    fn the_covered_rows_span_the_height_and_stand_on_the_anchor() {
        let quad = quad_corners(&sprite(false), &BOUNDS);
        // Side 0.5 / 0.25 = 2: the top row is 0.75 · 2 above the anchor, the bottom 0.25 · 2
        // below; the covered rows 0.5..0.75 map to 0.5..0 above it.
        assert_eq!(quad[0], [-0.75, 1.5, 0.0, 0.0]);
        assert_eq!(quad[2], [1.25, -0.5, 1.0, 1.0]);
        let covered_top = (BOUNDS.v1 - BOUNDS.v0) * 2.0;
        assert_eq!(covered_top, 0.5);
    }

    #[test]
    fn a_mirrored_sprite_samples_flipped_and_stays_centred() {
        let quad = quad_corners(&sprite(true), &BOUNDS);
        // The mirrored object's centre is at u = 1 - 0.375 = 0.625 of the quad.
        assert_eq!(quad[0], [-1.25, 1.5, 1.0, 0.0]);
        assert_eq!(quad[1], [0.75, 1.5, 0.0, 0.0]);
        // The object's centre column lands on the anchor either way.
        let centre = |q: [[f32; 4]; 4], u: f32| q[0][0] + (q[1][0] - q[0][0]) * u;
        assert_eq!(centre(quad, 0.625), 0.0);
        assert_eq!(centre(quad_corners(&sprite(false), &BOUNDS), 0.375), 0.0);
    }

    #[test]
    fn the_mesh_has_four_corners_per_sprite_at_the_ground() {
        let map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(1)))
            .expect("invariant: an 8x8 map is valid");
        let (mesh, aabb) = build_doodad_mesh(&[sprite(false), sprite(true)], &[BOUNDS], &map);
        assert_eq!(mesh.count_vertices(), 8);
        assert_eq!(mesh.indices().map(Indices::len), Some(12));
        let ground = CliffLevel(1).height_f32();
        assert_eq!(ground_height(&map, 2.5, 3.5), ground);
        assert!(aabb.min().y < ground && aabb.max().y > ground + 0.5);
        // A sprite naming a layer without bounds is skipped, never drawn wrong.
        let skipped = SpriteInstance {
            layer: 3,
            ..sprite(false)
        };
        let (mesh, _) = build_doodad_mesh(&[skipped], &[BOUNDS], &map);
        assert_eq!(mesh.count_vertices(), 0);
    }
}
