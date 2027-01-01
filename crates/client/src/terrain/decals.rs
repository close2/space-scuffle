//! Terrain decals on the GPU (plan `docs/plans/2026-12-16-map-look.md` D-7): the map's
//! validated decal layout turned into the textures `terrain.wgsl` reads, and the baked decal
//! layers loaded into two texture arrays.
//!
//! # Responsibility
//! - [`load_map_decals`] reads a map's decoration sidecar (`<stem>.decor.ron`) and the theme's
//!   doodad catalog and validates the decals ([`asset_baker::doodads::decor::resolve_decals`]).
//!   A map without a sidecar, or whose sidecar holds no decal, has no decals: today's look. A
//!   sidecar that fails validation is a typed error and is never partly used.
//! - [`decal_cells_image`] writes the per-cell slots, one `Rgba16Uint` texel per map cell: the
//!   indices (+1) of the up to four decals that reach the cell, in blend order.
//! - [`decal_table_image`] writes two `Rgba32Float` texels per decal: its centre and its `u`
//!   axis divided by its side (so `dot(p - centre, axis) + 0.5` is the square coordinate), then
//!   its layer, opacity and roughness ([`pack_decal_table`]).
//! - [`load_decal_textures`] builds the albedo and normal arrays with CPU mips (albedo averaged
//!   in premultiplied linear light, so clear texels never darken an edge) and a clamped
//!   sampler; a terrain without decals binds 1×1 neutral textures that the shader never reads,
//!   because [`OVERLAY_FLAG_DECALS`](super::OVERLAY_FLAG_DECALS) is clear.
//!
//! # How it fits
//! `spawn_terrain_owned` binds the four textures at 118–122 of the terrain material and sets
//! the decal flag. The textures are written once at map load; the steady state does nothing.
//!
//! # Invariants
//! - The table and slot images agree with the layout by construction: slot `i + 1` names table
//!   column `i`.
//! - A layer index in the table is the look's place among the theme's decal looks, the order
//!   in which [`load_decal_textures`] stacks the arrays.

use super::theme_gpu::{
    decode_required, downsample_normal_renormalized, packed_mip_chain, terrain_anisotropy_clamp,
    texture_array, ArrayShape, Downsample, TERRAIN_ANISOTROPY_OVERRIDE_ENV,
};
use crate::parallel::{load_workers, map_in_parallel};
use crate::user_folders::shown;
use asset_baker::doodads::decal_bake::DECAL_TEXTURE_SIZE;
use asset_baker::doodads::decor::{
    load_sidecar, resolve_decals, DecalLayout, DecorError, DECAL_SLOTS_PER_CELL,
};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::{DoodadCatalog, DoodadError, DoodadTheme};
use asset_baker::{linear_to_srgb_byte, srgb_bytes_to_linear, TerrainThemeError};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use image::RgbaImage;
use std::path::Path;

/// A map's validated decals and the doodad theme whose layers they name.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainDecals {
    /// The doodad theme (its decal looks give the array layers).
    pub theme: DoodadTheme,
    /// The validated layout.
    pub layout: DecalLayout,
}

/// Why a map's decals could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum DecalLoadError {
    /// The doodad catalog could not be loaded, or lacks the map's theme.
    #[error(transparent)]
    Catalog(#[from] DoodadError),
    /// The sidecar could not be read or failed validation.
    #[error(transparent)]
    Decor(#[from] DecorError),
}

/// The four decal textures of a terrain.
pub struct DecalGpuTextures {
    /// Per-cell slots, `Rgba16Uint`.
    pub cells: Image,
    /// Per-decal table, `Rgba32Float`, two rows.
    pub table: Image,
    /// Albedo layers, `Rgba8UnormSrgb` array with mips.
    pub albedo: Image,
    /// Normal layers, `Rgba8Unorm` array with mips.
    pub normal: Image,
}

/// Loads the decals of the map file `map_path` (relative to `assets_dir`), drawn with theme
/// `theme_slug`: `Ok(None)` when the map has no sidecar or its sidecar holds no decal.
///
/// # Errors
/// [`DecalLoadError`] for a sidecar that cannot be read or fails validation, or a doodad
/// catalog that cannot be loaded or lacks the theme.
pub fn load_map_decals(
    assets_dir: &Path,
    map_path: &Path,
    theme_slug: &str,
    map: &DecorSite,
) -> Result<Option<TerrainDecals>, DecalLoadError> {
    let Some(file) = load_sidecar(&assets_dir.join(map_path))? else {
        info!(
            "map {} has no decoration sidecar; it is drawn without decals",
            map_path.display()
        );
        return Ok(None);
    };
    let catalog = DoodadCatalog::load_from_assets(assets_dir)?;
    let theme = catalog.theme(theme_slug)?.clone();
    let layout = resolve_decals(&file, theme_slug, &theme, map)?;
    if layout.is_empty() {
        return Ok(None);
    }
    Ok(Some(TerrainDecals { theme, layout }))
}

/// The per-decal table's texels, row 0 then row 1 (each `decals.len()` wide, at least 1):
/// `(centre x, centre z, cos / side, sin / side)` and `(layer, opacity, roughness, 0)`.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "a layer index is a small integer, exact in f32"
)]
pub fn pack_decal_table(layout: &DecalLayout) -> Vec<[f32; 4]> {
    let width = layout.decals.len().max(1);
    let mut texels = vec![[0.0; 4]; width * 2];
    for (i, decal) in layout.decals.iter().enumerate() {
        let (sin, cos) = decal.yaw_rad.sin_cos();
        texels[i] = [
            decal.centre[0],
            decal.centre[1],
            cos / decal.side,
            sin / decal.side,
        ];
        texels[width + i] = [decal.layer as f32, decal.opacity, decal.roughness, 0.0];
    }
    texels
}

/// The per-decal table image of `layout` (see [`pack_decal_table`]).
#[must_use]
pub fn decal_table_image(layout: &DecalLayout) -> Image {
    let texels = pack_decal_table(layout);
    let width = u32::try_from(texels.len() / 2).unwrap_or(u32::MAX);
    let data: Vec<u8> = texels
        .iter()
        .flat_map(|t| t.iter().flat_map(|v| v.to_le_bytes()))
        .collect();
    raw_image(width, 2, TextureFormat::Rgba32Float, data)
}

/// The per-cell slot image of `layout`: one `Rgba16Uint` texel per cell, row-major.
#[must_use]
pub fn decal_cells_image(layout: &DecalLayout) -> Image {
    let data: Vec<u8> = layout
        .cells
        .iter()
        .flat_map(|slots| slots.iter().flat_map(|s| s.to_le_bytes()))
        .collect();
    raw_image(
        layout.width.max(1),
        layout.height.max(1),
        TextureFormat::Rgba16Uint,
        data,
    )
}

/// A 1×1 slot image (no decal) and a 1-wide zero table, for a terrain without decals.
fn empty_layout() -> DecalLayout {
    DecalLayout {
        width: 1,
        height: 1,
        decals: Vec::new(),
        cells: vec![[0; DECAL_SLOTS_PER_CELL]],
    }
}

/// An uncompressed, unfiltered 2D image of `format` from `data`.
fn raw_image(width: u32, height: u32, format: TextureFormat, data: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// The decal arrays of a terrain: `(albedo, normal)`, one layer per decal look of `theme` from the
/// baked files under `assets_dir`, or 1×1 neutral ones for a terrain without decals.
///
/// # Errors
/// [`TerrainThemeError::MissingSource`] for a missing baked layer, [`TerrainThemeError::Image`]
/// for one that does not decode or is not [`DECAL_TEXTURE_SIZE`]², and
/// [`TerrainThemeError::InvalidAnisotropyOverride`] as for the terrain arrays.
pub fn load_decal_arrays(
    theme: Option<&DoodadTheme>,
    assets_dir: &Path,
) -> Result<(Image, Image), TerrainThemeError> {
    let Some(theme) = theme else {
        let clear = [0, 0, 0, 0].to_vec();
        let flat = [128, 128, 255, 255].to_vec();
        return Ok((
            decal_array(&[clear], true, 1, 1),
            decal_array(&[flat], false, 1, 1),
        ));
    };
    let anisotropy_override = std::env::var_os(TERRAIN_ANISOTROPY_OVERRIDE_ENV)
        .map(|value| value.to_string_lossy().into_owned());
    let anisotropy = terrain_anisotropy_clamp(anisotropy_override.as_deref())?;
    let kinds: [Downsample; 2] = [downsample_decal_albedo, downsample_normal_renormalized];
    let mut jobs = Vec::new();
    for layer in theme.decal_layers() {
        let paths = theme.decal_paths(&layer.look.slug);
        jobs.extend([paths.albedo, paths.normal].into_iter().zip(kinds));
    }
    let levels = DECAL_TEXTURE_SIZE.ilog2() + 1;
    let chains = map_in_parallel(jobs, load_workers(), |(path, downsample)| {
        decode_layer(&assets_dir.join(path)).map(|base| packed_mip_chain(base, levels, downsample))
    });
    let mut maps = [Vec::new(), Vec::new()];
    for (index, chain) in chains.into_iter().enumerate() {
        maps[index % 2].push(chain?);
    }
    let [albedo, normal] = maps;
    Ok((
        decal_array(&albedo, true, DECAL_TEXTURE_SIZE, anisotropy),
        decal_array(&normal, false, DECAL_TEXTURE_SIZE, anisotropy),
    ))
}

/// The per-map decal layout textures `(cells, table)` of `decals`, or the empty set for a terrain
/// without decals.
#[must_use]
pub fn decal_layout_images(decals: Option<&TerrainDecals>) -> (Image, Image) {
    decals.map_or_else(
        || {
            let empty = empty_layout();
            (decal_cells_image(&empty), decal_table_image(&empty))
        },
        |decals| {
            (
                decal_cells_image(&decals.layout),
                decal_table_image(&decals.layout),
            )
        },
    )
}

/// The four decal textures of a terrain: built from `decals` and the baked layers under
/// `assets_dir`, or the neutral set for a terrain without decals.
///
/// # Errors
/// As [`load_decal_arrays`].
pub fn load_decal_textures(
    decals: Option<&TerrainDecals>,
    assets_dir: &Path,
) -> Result<DecalGpuTextures, TerrainThemeError> {
    let (cells, table) = decal_layout_images(decals);
    let (albedo, normal) = load_decal_arrays(decals.map(|decals| &decals.theme), assets_dir)?;
    Ok(DecalGpuTextures {
        cells,
        table,
        albedo,
        normal,
    })
}

/// Decodes one baked layer, refusing a size other than [`DECAL_TEXTURE_SIZE`]².
fn decode_layer(path: &Path) -> Result<RgbaImage, TerrainThemeError> {
    let image = decode_required(path)?;
    if image.dimensions() != (DECAL_TEXTURE_SIZE, DECAL_TEXTURE_SIZE) {
        return Err(TerrainThemeError::Image(format!(
            "{}: {}x{} is not the decal size {DECAL_TEXTURE_SIZE}x{DECAL_TEXTURE_SIZE}",
            shown(path),
            image.width(),
            image.height()
        )));
    }
    Ok(image)
}

/// One decal array of the layers' mip `chains`, sRGB or linear, clamped at its edges.
fn decal_array(chains: &[Vec<u8>], srgb: bool, size: u32, anisotropy_clamp: u16) -> Image {
    let shape = ArrayShape {
        size,
        mip_levels: size.ilog2() + 1,
        anisotropy_clamp,
    };
    let format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut image = texture_array(chains, format, &shape);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp,
        ..default()
    });
    image
}

/// Halves a decal albedo (sRGB, straight alpha) by averaging each 2×2 block in premultiplied
/// linear light, so the colour of clear texels never bleeds into a decal's edge.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are clamped into 0..=255 before the cast"
)]
pub fn downsample_decal_albedo(src: &RgbaImage) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let (dw, dh) = ((sw / 2).max(1), (sh / 2).max(1));
    let to_byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut dst = RgbaImage::new(dw, dh);
    let linear = srgb_bytes_to_linear();
    for (dx, dy, out) in dst.enumerate_pixels_mut() {
        let mut sum = [0.0f32; 4];
        for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let p = src.get_pixel((dx * 2 + ox).min(sw - 1), (dy * 2 + oy).min(sh - 1));
            let a = f32::from(p[3]) / 255.0;
            for c in 0..3 {
                sum[c] += linear[usize::from(p[c])] * a;
            }
            sum[3] += a;
        }
        let a = sum[3] * 0.25;
        let rgb = |c: usize| {
            if sum[3] > 0.0 {
                linear_to_srgb_byte(sum[c] / sum[3])
            } else {
                0
            }
        };
        *out = image::Rgba([rgb(0), rgb(1), rgb(2), to_byte(a)]);
    }
    dst
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test fixtures are small and a failed invariant should fail the test"
)]
mod tests {
    use super::*;
    use asset_baker::doodads::decor::DecalInstance;

    fn layout() -> DecalLayout {
        let decal = |layer, x, z, yaw: f32, side| DecalInstance {
            layer,
            centre: [x, z],
            yaw_rad: yaw,
            side,
            opacity: 0.5,
            roughness: 0.25,
        };
        DecalLayout {
            width: 2,
            height: 1,
            decals: vec![
                decal(3, 0.5, 0.5, 0.0, 2.0),
                decal(1, 1.5, 0.5, std::f32::consts::FRAC_PI_2, 1.0),
            ],
            cells: vec![[1, 0, 0, 0], [1, 2, 0, 0]],
        }
    }

    #[test]
    fn the_table_packs_the_shader_transform_and_the_look() {
        let layout = layout();
        let t = pack_decal_table(&layout);
        assert_eq!(t.len(), 4);
        assert_eq!(t[0], [0.5, 0.5, 0.5, 0.0]);
        assert!((t[1][2]).abs() < 1e-6 && (t[1][3] - 1.0).abs() < 1e-6);
        assert_eq!(t[2], [3.0, 0.5, 0.25, 0.0]);
        assert_eq!(t[3], [1.0, 0.5, 0.25, 0.0]);
        // The shader's transform `dot(p - c, axis) + 0.5` is the CPU's square coordinate.
        for (i, decal) in layout.decals.iter().enumerate() {
            let [cx, cz, ux, uz] = t[i];
            let (px, pz) = (cx + 0.3, cz - 0.2);
            let (dx, dz) = (px - cx, pz - cz);
            let gpu = [dx * ux + dz * uz + 0.5, -dx * uz + dz * ux + 0.5];
            let cpu = decal.square_uv(px, pz);
            assert!((gpu[0] - cpu[0]).abs() < 1e-6 && (gpu[1] - cpu[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn the_slot_image_is_one_little_endian_texel_per_cell() {
        let image = decal_cells_image(&layout());
        assert_eq!(image.texture_descriptor.format, TextureFormat::Rgba16Uint);
        assert_eq!(image.texture_descriptor.size.width, 2);
        assert_eq!(
            image.data,
            vec![1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0]
        );
        let table = decal_table_image(&layout());
        assert_eq!(table.texture_descriptor.size.width, 2);
        assert_eq!(table.data.len(), 2 * 2 * 16);
    }

    #[test]
    fn a_terrain_without_decals_binds_one_texel_each() {
        let gpu = load_decal_textures(None, Path::new("/nonexistent"))
            .expect("invariant: the neutral set reads no file");
        assert_eq!(gpu.cells.data, vec![0; 8]);
        assert_eq!(gpu.albedo.texture_descriptor.size.depth_or_array_layers, 1);
        assert_eq!(gpu.normal.data, vec![128, 128, 255, 255]);
    }

    #[test]
    fn albedo_mips_ignore_the_colour_of_clear_texels() {
        let mut src = RgbaImage::new(2, 2);
        src.put_pixel(0, 0, image::Rgba([200, 100, 50, 255]));
        for (x, y) in [(1, 0), (0, 1), (1, 1)] {
            src.put_pixel(x, y, image::Rgba([0, 255, 0, 0]));
        }
        let half = downsample_decal_albedo(&src);
        assert_eq!(half.get_pixel(0, 0), &image::Rgba([200, 100, 50, 64]));
        let clear = downsample_decal_albedo(&RgbaImage::new(2, 2));
        assert_eq!(clear.get_pixel(0, 0), &image::Rgba([0, 0, 0, 0]));
    }
}
