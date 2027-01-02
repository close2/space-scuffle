//! GPU theme texture array builders, CPU mip chain generator, scene lighting,
//! and void backdrop setup.
//!
//! # Architectural Responsibilities
//! - **Texture Arrays with CPU Mips:** Loads baked layer PNGs (Grass, `MetalPlate`, Dirt, Cliff,
//!   then every material variant in catalog order, plan `2026-12-16-map-look` D-2) and compiles
//!   them into 2D texture arrays with full CPU-generated mip chains.
//! - **Macro and Detail Maps:** Loads the theme's macro colour map (D-3) and detail normal map
//!   (D-4) as linear 2D textures with mips. A theme without one gets a neutral 1×1 binding (mid
//!   grey, a flat normal) that the shader reads at strength 0, so the technique is off; it is
//!   never a stand-in for missing media, since a theme that names a map fails loudly when its
//!   file is absent.
//! - **Color-Space Correct Mip Filtering:** Albedo maps average in linear RGB and re-encode to sRGB;
//!   normal maps decode to vectors, average, renormalize, and re-encode; ORM maps average linearly.
//! - **Layer-Major Memory Layout:** Packs textures in layer-major order `[Layer 0 Mips, Layer 1 Mips, ...]`
//!   matching Bevy 0.15's default `TextureDataOrder::LayerMajor`.
//! - **Strict Error Handling:** Fails loudly with [`TerrainThemeError::MissingSource`] if any
//!   baked asset is absent. Zero dummy fallbacks or procedural stand-ins.
//! - **Sampler Quality:** Terrain texture arrays filter at [`TERRAIN_MAX_ANISOTROPY`]. Only the
//!   explicit, logged test override [`TERRAIN_ANISOTROPY_OVERRIDE_ENV`] changes that.

use std::path::{Path, PathBuf};

use asset_baker::terrain_theme::{TerrainTheme, TerrainThemeError};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::{CascadeShadowConfigBuilder, DirectionalLight};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    TextureViewDescriptor, TextureViewDimension,
};
use image::RgbaImage;

use crate::parallel::{load_workers, map_in_parallel};
use crate::user_folders::shown;

/// Anisotropic filtering clamp of the terrain texture arrays.
pub const TERRAIN_MAX_ANISOTROPY: u16 = 16;

/// Environment variable that replaces [`TERRAIN_MAX_ANISOTROPY`] for a test run.
///
/// Players never set this. It exists for lavapipe in Mesa releases before 25.1, whose anisotropic
/// sampler visits every texel of a footprint taken from coordinate differences, ignoring explicit
/// gradients and `maxAnisotropy`. `hex_sample` in `terrain.wgsl` is correct, but its coordinates
/// jump across hex edges, so one sample there reads about 10^9 texels and a frame does not finish.
/// See `docs/plans/2026-11-02-server-gate.md`.
///
/// The GPU test harness (`crates/client/tests/support/gpu_run.rs`) sets it only for a child on
/// `lavapipe` before Mesa 25.1, never for one on `radv`, which renders the production sampler
/// (Q0009, `docs/plans/2026-11-03-gpu-test-harness.md` decision D7). The owner chose to delete this
/// override, and the harness code that sets it, once the development server's Mesa is 25.1 or later; it
/// runs 25.0.7 today.
pub const TERRAIN_ANISOTROPY_OVERRIDE_ENV: &str = "SPACE_SCUFFLE_TERRAIN_MAX_ANISOTROPY";

/// GPU texture resources created from a terrain theme.
pub struct ThemeGpuTextures {
    /// 2D array texture of albedo maps in sRGB format, one layer per
    /// [`TerrainTheme::array_layers`] entry.
    pub albedo: Image,
    /// 2D array texture of tangent-space normal maps in linear format, layered as `albedo`.
    pub normal: Image,
    /// 2D array texture of packed ORM maps in linear format, layered as `albedo`.
    pub orm: Image,
    /// The macro colour map (D-3), linear `Rgba8Unorm` with mips, or the neutral 1×1 binding.
    pub macro_map: Image,
    /// The detail normal map (D-4), linear `Rgba8Unorm` with mips, or the neutral 1×1 binding.
    pub detail: Image,
}

/// The neutral macro texel: mid grey, an overlay of `× 1`.
const NEUTRAL_MACRO: [u8; 4] = [128, 128, 128, 255];
/// The neutral detail texel: the flat tangent-space normal `(0, 0, 1)`.
const NEUTRAL_DETAIL: [u8; 4] = [128, 128, 255, 255];

pub use asset_baker::{linear_to_srgb, srgb_to_linear};
use asset_baker::{linear_to_srgb_byte, srgb_bytes_to_linear};

/// Returns the anisotropy clamp for `override_value`, the override variable's text if it is set.
///
/// # Errors
/// Returns [`TerrainThemeError::InvalidAnisotropyOverride`] unless the text is an integer from 1
/// to 16, so a mistyped override cannot silently change what a test renders.
pub fn terrain_anisotropy_clamp(override_value: Option<&str>) -> Result<u16, TerrainThemeError> {
    let Some(text) = override_value else {
        return Ok(TERRAIN_MAX_ANISOTROPY);
    };
    text.parse()
        .ok()
        .filter(|clamp| (1..=TERRAIN_MAX_ANISOTROPY).contains(clamp))
        .ok_or_else(|| TerrainThemeError::InvalidAnisotropyOverride(text.to_owned()))
}

/// Downsamples an RGBA8 albedo image by 2x using linear color averaging.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the mean of four bytes is a byte"
)]
pub fn downsample_albedo_linear(src: &RgbaImage) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let dw = (sw / 2).max(1);
    let dh = (sh / 2).max(1);
    let mut dst = RgbaImage::new(dw, dh);
    let linear = srgb_bytes_to_linear();

    for dy in 0..dh {
        for dx in 0..dw {
            let sx0 = (dx * 2).min(sw - 1);
            let sx1 = (dx * 2 + 1).min(sw - 1);
            let sy0 = (dy * 2).min(sh - 1);
            let sy1 = (dy * 2 + 1).min(sh - 1);

            let p00 = src.get_pixel(sx0, sy0);
            let p10 = src.get_pixel(sx1, sy0);
            let p01 = src.get_pixel(sx0, sy1);
            let p11 = src.get_pixel(sx1, sy1);

            let r_lin = (linear[usize::from(p00[0])]
                + linear[usize::from(p10[0])]
                + linear[usize::from(p01[0])]
                + linear[usize::from(p11[0])])
                * 0.25;

            let g_lin = (linear[usize::from(p00[1])]
                + linear[usize::from(p10[1])]
                + linear[usize::from(p01[1])]
                + linear[usize::from(p11[1])])
                * 0.25;

            let b_lin = (linear[usize::from(p00[2])]
                + linear[usize::from(p10[2])]
                + linear[usize::from(p01[2])]
                + linear[usize::from(p11[2])])
                * 0.25;

            let a =
                (u32::from(p00[3]) + u32::from(p10[3]) + u32::from(p01[3]) + u32::from(p11[3]) + 2)
                    / 4;

            let r_srgb = linear_to_srgb_byte(r_lin);
            let g_srgb = linear_to_srgb_byte(g_lin);
            let b_srgb = linear_to_srgb_byte(b_lin);

            dst.put_pixel(dx, dy, image::Rgba([r_srgb, g_srgb, b_srgb, a as u8]));
        }
    }

    dst
}

/// Downsamples an RGBA8 normal map by 2x with vector decoding, averaging, and renormalization.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn downsample_normal_renormalized(src: &RgbaImage) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let dw = (sw / 2).max(1);
    let dh = (sh / 2).max(1);
    let mut dst = RgbaImage::new(dw, dh);

    let decode = |p: &image::Rgba<u8>| -> Vec3 {
        Vec3::new(
            (f32::from(p[0]) / 255.0) * 2.0 - 1.0,
            (f32::from(p[1]) / 255.0) * 2.0 - 1.0,
            (f32::from(p[2]) / 255.0) * 2.0 - 1.0,
        )
    };

    for dy in 0..dh {
        for dx in 0..dw {
            let sx0 = (dx * 2).min(sw - 1);
            let sx1 = (dx * 2 + 1).min(sw - 1);
            let sy0 = (dy * 2).min(sh - 1);
            let sy1 = (dy * 2 + 1).min(sh - 1);

            let v00 = decode(src.get_pixel(sx0, sy0));
            let v10 = decode(src.get_pixel(sx1, sy0));
            let v01 = decode(src.get_pixel(sx0, sy1));
            let v11 = decode(src.get_pixel(sx1, sy1));

            let avg = (v00 + v10 + v01 + v11) * 0.25;
            let norm = if avg.length_squared() > 1e-6 {
                avg.normalize()
            } else {
                Vec3::Z
            };

            let r = ((norm.x * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            let g = ((norm.y * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            let b = ((norm.z * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;

            dst.put_pixel(dx, dy, image::Rgba([r, g, b, 255]));
        }
    }

    dst
}

/// Downsamples an RGBA8 ORM map by 2x using linear channel averaging.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn downsample_orm_linear(src: &RgbaImage) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let dw = (sw / 2).max(1);
    let dh = (sh / 2).max(1);
    let mut dst = RgbaImage::new(dw, dh);

    for dy in 0..dh {
        for dx in 0..dw {
            let sx0 = (dx * 2).min(sw - 1);
            let sx1 = (dx * 2 + 1).min(sw - 1);
            let sy0 = (dy * 2).min(sh - 1);
            let sy1 = (dy * 2 + 1).min(sh - 1);

            let p00 = src.get_pixel(sx0, sy0);
            let p10 = src.get_pixel(sx1, sy0);
            let p01 = src.get_pixel(sx0, sy1);
            let p11 = src.get_pixel(sx1, sy1);

            let r =
                (u32::from(p00[0]) + u32::from(p10[0]) + u32::from(p01[0]) + u32::from(p11[0]) + 2)
                    / 4;
            let g =
                (u32::from(p00[1]) + u32::from(p10[1]) + u32::from(p01[1]) + u32::from(p11[1]) + 2)
                    / 4;
            let b =
                (u32::from(p00[2]) + u32::from(p10[2]) + u32::from(p01[2]) + u32::from(p11[2]) + 2)
                    / 4;
            let a =
                (u32::from(p00[3]) + u32::from(p10[3]) + u32::from(p01[3]) + u32::from(p11[3]) + 2)
                    / 4;

            dst.put_pixel(dx, dy, image::Rgba([r as u8, g as u8, b as u8, a as u8]));
        }
    }

    dst
}

/// Builds the full mip chain for a layer texture.
#[must_use]
pub fn generate_mip_chain(
    base: RgbaImage,
    mip_levels: u32,
    downsample_fn: fn(&RgbaImage) -> RgbaImage,
) -> Vec<RgbaImage> {
    let mut mips = Vec::with_capacity(mip_levels as usize);
    if mip_levels == 0 {
        return mips;
    }
    let mut current = base;
    for _ in 1..mip_levels {
        let next = downsample_fn(&current);
        mips.push(current);
        current = next;
    }
    mips.push(current);
    mips
}

/// Loads a theme's baked PNG textures and creates its three 2D array [`Image`] assets and its
/// macro and detail textures.
///
/// The layers of [`TerrainTheme::array_layers`] are decoded and given full CPU mip chains side by
/// side (`load_layers`); each map kind then becomes one array (`texture_array`), in layer-major
/// order.
///
/// # Errors
/// Returns [`TerrainThemeError::MissingSource`] if any required texture file is missing,
/// [`TerrainThemeError::Image`] on decoding failure, or
/// [`TerrainThemeError::InvalidAnisotropyOverride`] if [`TERRAIN_ANISOTROPY_OVERRIDE_ENV`] is malformed.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "texture sizes stay far below the range of f32 and u32"
)]
pub fn load_theme_texture_arrays(
    theme: &TerrainTheme,
    assets_root: &Path,
) -> Result<ThemeGpuTextures, TerrainThemeError> {
    let anisotropy_override = std::env::var_os(TERRAIN_ANISOTROPY_OVERRIDE_ENV)
        .map(|value| value.to_string_lossy().into_owned());
    let anisotropy_clamp = terrain_anisotropy_clamp(anisotropy_override.as_deref())?;
    if anisotropy_clamp != TERRAIN_MAX_ANISOTROPY {
        warn!(
            "{TERRAIN_ANISOTROPY_OVERRIDE_ENV} lowers terrain anisotropy from \
             {TERRAIN_MAX_ANISOTROPY} to {anisotropy_clamp}; this is a test-only setting"
        );
    }

    let array = ArrayShape {
        size: theme.texture_size,
        mip_levels: (theme.texture_size as f32).log2() as u32 + 1,
        anisotropy_clamp,
    };
    let [albedo, normal, orm] = load_layers(theme, assets_root, array.mip_levels)?;
    Ok(ThemeGpuTextures {
        albedo: texture_array(&albedo, TextureFormat::Rgba8UnormSrgb, &array),
        normal: texture_array(&normal, TextureFormat::Rgba8Unorm, &array),
        orm: texture_array(&orm, TextureFormat::Rgba8Unorm, &array),
        macro_map: match &theme.macro_map {
            Some(macro_map) => single_texture(
                decode_required(&assets_root.join(theme.baked_macro_path(macro_map)))?,
                downsample_orm_linear,
                anisotropy_clamp,
            ),
            None => single_texture(
                RgbaImage::from_pixel(1, 1, image::Rgba(NEUTRAL_MACRO)),
                downsample_orm_linear,
                anisotropy_clamp,
            ),
        },
        detail: match &theme.detail {
            Some(detail) => single_texture(
                decode_required(&assets_root.join(theme.baked_detail_path(detail)))?,
                downsample_normal_renormalized,
                anisotropy_clamp,
            ),
            None => single_texture(
                RgbaImage::from_pixel(1, 1, image::Rgba(NEUTRAL_DETAIL)),
                downsample_normal_renormalized,
                anisotropy_clamp,
            ),
        },
    })
}

/// Decodes the required file at `path`, refusing a missing one with
/// [`TerrainThemeError::MissingSource`].
pub(crate) fn decode_required(path: &Path) -> Result<RgbaImage, TerrainThemeError> {
    if !path.exists() {
        return Err(TerrainThemeError::MissingSource(path.to_path_buf()));
    }
    decode_rgba(path)
}

/// One linear `Rgba8Unorm` 2D [`Image`] from a square `base` with a full CPU mip chain made with
/// `downsample`, sampled like the arrays.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "texture sizes stay far below the range of f32 and u32"
)]
fn single_texture(base: RgbaImage, downsample: Downsample, anisotropy_clamp: u16) -> Image {
    let size = base.width();
    let shape = ArrayShape {
        size,
        mip_levels: (size as f32).log2() as u32 + 1,
        anisotropy_clamp,
    };
    let chain = packed_mip_chain(base, shape.mip_levels, downsample);
    let mut image = texture_array(&[chain], TextureFormat::Rgba8Unorm, &shape);
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2),
        ..default()
    });
    image
}

/// The mip chains of every layer's baked albedo, normal and ORM maps, one list per map kind in
/// layer order.
///
/// # Errors
/// Those of the first layer that fails, in layer order: [`TerrainThemeError::MissingSource`] for
/// its first missing file in albedo, normal, orm order, so a missing file is reported ahead of a
/// corrupt sibling; otherwise [`TerrainThemeError::Image`] for its first file that fails to
/// decode.
// PERFORMANCE RATIONALE:
// Why: Decoding a theme's layers and building their chains one after another took 1.2 to 1.8 s of
// each match start.
// What: Each file is one job of a bounded pool of threads, and the results are joined in order.
// Trade-off: Files after a corrupt one are decoded in vain before it is reported.
fn load_layers(
    theme: &TerrainTheme,
    assets_root: &Path,
    mip_levels: u32,
) -> Result<[Vec<Vec<u8>>; 3], TerrainThemeError> {
    let mut jobs = Vec::new();
    let mut missing = None;
    for (layer, _kind) in theme.array_layers() {
        let paths = theme.baked_paths_named(layer.name());
        let files = [paths.albedo, paths.normal, paths.orm].map(|path| assets_root.join(path));
        missing = files.iter().find(|path| !path.exists()).cloned();
        if missing.is_some() {
            break;
        }
        let kinds: [Downsample; 3] = [
            downsample_albedo_linear,
            downsample_normal_renormalized,
            downsample_orm_linear,
        ];
        jobs.extend(files.into_iter().zip(kinds));
    }
    let chains = map_in_parallel(jobs, load_workers(), |(path, downsample)| {
        decode_rgba(&path).map(|base| packed_mip_chain(base, mip_levels, downsample))
    });
    let mut maps = [Vec::new(), Vec::new(), Vec::new()];
    for (index, chain) in chains.into_iter().enumerate() {
        maps[index % 3].push(chain?);
    }
    missing.map_or(Ok(maps), |path| Err(TerrainThemeError::MissingSource(path)))
}

/// Halves an image, as one map kind's texels are averaged.
pub(crate) type Downsample = fn(&RgbaImage) -> RgbaImage;

/// The bytes of `base`'s mip chain made with `downsample`, finest level first.
pub(crate) fn packed_mip_chain(
    base: RgbaImage,
    mip_levels: u32,
    downsample: Downsample,
) -> Vec<u8> {
    let texels = base.as_raw().len();
    // The levels below the first hold a third of its bytes.
    let mut data = Vec::with_capacity(texels + texels / 2);
    for mip in generate_mip_chain(base, mip_levels, downsample) {
        data.extend_from_slice(&mip);
    }
    data
}

/// Decodes the image at `path` to RGBA8.
fn decode_rgba(path: &Path) -> Result<RgbaImage, TerrainThemeError> {
    Ok(image::open(path)
        .map_err(|e| TerrainThemeError::Image(format!("{}: {e}", shown(path))))?
        .to_rgba8())
}

/// Shape and sampling shared by the three terrain texture arrays.
pub(crate) struct ArrayShape {
    /// Edge length of mip 0 in texels.
    pub(crate) size: u32,
    /// Mip levels per layer, down to 1x1.
    pub(crate) mip_levels: u32,
    /// Anisotropic filtering clamp of the sampler.
    pub(crate) anisotropy_clamp: u16,
}

/// Builds one 2D array [`Image`] from its layers' mip chains ([`packed_mip_chain`]), packed
/// layer-major (`[layer 0 mips, layer 1 mips, ...]`), with a repeating trilinear sampler.
pub(crate) fn texture_array(
    chains: &[Vec<u8>],
    format: TextureFormat,
    shape: &ArrayShape,
) -> Image {
    let ArrayShape {
        size,
        mip_levels,
        anisotropy_clamp,
    } = *shape;
    let layer_count = chains.len();
    let data = chains.concat();

    Image {
        data,
        texture_descriptor: TextureDescriptor {
            label: None,
            size: Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: u32::try_from(layer_count).unwrap_or(u32::MAX),
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        }),
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp,
            ..default()
        }),
        asset_usage: RenderAssetUsages::default(),
    }
}

/// Spawns theme directional and ambient lights into the scene.
pub fn setup_theme_lighting(commands: &mut Commands<'_, '_>, theme: &TerrainTheme) {
    setup_theme_lighting_owned(commands, theme, None);
}

/// Spawns theme lighting with an optional scene owner for runtime cleanup.
///
/// Owned lights do not change global ambient or clear-color resources: the runtime
/// commits those only when its complete scene succeeds. Standalone callers without
/// an owner retain the theme's immediate global environment installation.
pub fn setup_theme_lighting_owned(
    commands: &mut Commands<'_, '_>,
    theme: &TerrainTheme,
    owner: Option<Entity>,
) {
    let lighting = &theme.lighting;

    // Directional light rotation from elevation and azimuth angles
    let rotation = Quat::from_rotation_y(lighting.sun_azimuth_deg.to_radians())
        * Quat::from_rotation_x(-lighting.sun_elevation_deg.to_radians());

    let mut light = commands.spawn((
        DirectionalLight {
            illuminance: lighting.sun_illuminance_lux,
            shadows_enabled: true,
            ..default()
        },
        Transform::from_rotation(rotation),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            first_cascade_far_bound: 15.0,
            maximum_distance: 140.0,
            ..default()
        }
        .build(),
    ));

    if let Some(parent) = owner {
        light.set_parent(parent);
    }

    if owner.is_none() {
        let (ambient, clear) = theme_environment(theme);
        commands.insert_resource(ambient);
        commands.insert_resource(clear);
    }
}

/// Builds the global ambient and clear-color values for an authored theme.
///
/// Colors enter as sRGB; ambient brightness retains Bevy's authored lighting units.
/// Owned runtime scenes commit these values through their environment lifecycle.
#[must_use]
pub fn theme_environment(theme: &TerrainTheme) -> (AmbientLight, ClearColor) {
    let lighting = &theme.lighting;
    (
        AmbientLight {
            color: Color::srgb(
                lighting.ambient_color_srgb.0,
                lighting.ambient_color_srgb.1,
                lighting.ambient_color_srgb.2,
            ),
            brightness: lighting.ambient_brightness,
        },
        ClearColor(Color::srgb(
            lighting.void_color_srgb.0,
            lighting.void_color_srgb.1,
            lighting.void_color_srgb.2,
        )),
    )
}

/// Loads the theme's void nebula, the picture of the backdrop below the map.
///
/// # Errors
/// [`TerrainThemeError::MissingSource`] if the file is absent, [`TerrainThemeError::Image`] if it
/// does not decode.
pub fn load_backdrop_image(
    theme: &TerrainTheme,
    assets_root: &Path,
) -> Result<Image, TerrainThemeError> {
    let path = assets_root.join(PathBuf::from(&theme.baked_dir).join("void_nebula.png"));
    let picture = decode_required(&path)?;
    let (width, height) = picture.dimensions();
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.into_raw(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    Ok(image)
}

/// Spawns the void backdrop plane, drawn with `picture` ([`load_backdrop_image`]), far below a map
/// of `map_size` world units.
pub fn spawn_backdrop(
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    picture: Handle<Image>,
    map_size: Vec2,
) -> Entity {
    let material = materials.add(StandardMaterial {
        base_color_texture: Some(picture),
        unlit: true,
        ..default()
    });
    let plane_size = (map_size.x.max(map_size.y) * 4.0).max(256.0);
    let plane = meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(plane_size)));
    commands
        .spawn((
            Mesh3d(plane),
            MeshMaterial3d(material),
            Transform::from_xyz(map_size.x * 0.5, -40.0, map_size.y * 0.5),
        ))
        .id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_runs_at_the_full_clamp() {
        assert!(matches!(
            terrain_anisotropy_clamp(None),
            Ok(TERRAIN_MAX_ANISOTROPY)
        ));
    }

    #[test]
    fn override_accepts_every_clamp_in_range() {
        assert!(matches!(terrain_anisotropy_clamp(Some("1")), Ok(1)));
        assert!(matches!(terrain_anisotropy_clamp(Some("16")), Ok(16)));
    }

    #[test]
    fn malformed_override_is_refused_and_names_the_value() {
        for text in ["", "0", "17", "-1", "1.5", "off"] {
            let result = terrain_anisotropy_clamp(Some(text));
            assert!(
                matches!(
                    &result,
                    Err(TerrainThemeError::InvalidAnisotropyOverride(value)) if value == text
                ),
                "{text:?} must be refused by value, got {result:?}"
            );
        }
    }
}
