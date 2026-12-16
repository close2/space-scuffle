//! Custom Bevy `ExtendedMaterial` and GPU uniform binding for the shared terrain renderer.
//!
//! # Architectural Responsibilities
//! - Binds terrain uniform properties ([`TerrainParams`]) into `@group(2) @binding(100)`.
//! - Binds 4-layer 2D texture arrays for albedo (101/102), normal (103/104), and ORM (105/106).
//! - Binds bilinear splat texture (107/108) and unfilterable overlay texture (109).
//! - Binds the fog of war's look ([`FogOfWarParams`], 110) and its per-cell field, a filtered
//!   `R8Unorm` texture (111/112), applied after lighting under [`OVERLAY_FLAG_FOG_OF_WAR`] (plan
//!   `2026-12-02-fog-of-war-presentation` D-4).
//! - Binds creep's looks, a read-only storage buffer of [`CreepLookParams`] with one entry per
//!   look layer (113, always [`CREEP_LOOKS_BUFFER`]), and the creep coverage, a filtered
//!   `R8Unorm` texture array with one layer per look (114/115), composed into the ground before
//!   lighting under [`OVERLAY_FLAG_CREEP`] (plan `2026-12-02-creep` §4, D-11; plan
//!   `2026-12-16-per-faction-creep` D-5). The creep plan's §4 first named bindings 110/111 for the
//!   coverage; the fog of war took 110–112 first, so creep follows at 113–115 (creep plan AB-26).
//! - Declares the fragment shader extension pointing to `shaders/terrain.wgsl`.
use asset_baker::TerrainTheme;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderRef};
use bevy::render::storage::ShaderStorageBuffer;

/// Default sharpening exponent applied to hex-tiling blending weights.
pub const HEX_CONTRAST: f32 = 6.0;

/// Overlay bitflag: Anti-aliased cell grid lines on floor surfaces.
pub const OVERLAY_FLAG_GRID: u32 = 1 << 0;
/// Overlay bitflag: Unpathable ground cells highlighted with red tint.
pub const OVERLAY_FLAG_PATHABILITY: u32 = 1 << 1;
/// Overlay bitflag: Unbuildable cells highlighted with amber tint.
pub const OVERLAY_FLAG_BUILDABILITY: u32 = 1 << 2;
/// Overlay bitflag: Line-of-Sight visibility fog and shadow modulation.
pub const OVERLAY_FLAG_LOS: u32 = 1 << 3;
/// Overlay bitflag: Active brush tool footprint and boundary highlight.
pub const OVERLAY_FLAG_BRUSH: u32 = 1 << 4;
/// Overlay bitflag: Map validation error location pulsing red fill.
pub const OVERLAY_FLAG_VALIDATION: u32 = 1 << 5;
/// Overlay bitflag: the battle's fog of war, the viewer's three visibility states shaded on the
/// ground from the fog field (binding 111) with the look of binding 110.
///
/// Set only for a battle presented to a player (`BattleProfile::Player`); kept apart from the
/// editor's hard-edged [`OVERLAY_FLAG_LOS`] preview, which reads the overlay texture.
pub const OVERLAY_FLAG_FOG_OF_WAR: u32 = 1 << 6;
/// Overlay bitflag: creep, a procedural ground material composed before lighting wherever a
/// layer of the creep coverage (binding 114) says so, with that layer's look of binding 113 (plan
/// `2026-12-02-creep` D-11; plan `2026-12-16-per-faction-creep` D-5).
///
/// Set for a battle's terrain (both profiles) when the creep look is loaded; the editor's
/// terrain never sets it, so it never reads the coverage.
pub const OVERLAY_FLAG_CREEP: u32 = 1 << 7;

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// Uniform buffer struct bound at `@group(2) @binding(100)`.
    ///
    /// Memory layout strictly satisfies std140 16-byte alignment rules (64 bytes total).
    #[derive(Clone, Copy, Debug, ShaderType, Reflect)]
    pub struct TerrainParams {
        /// Map width and height in cell units.
        pub map_size: Vec2,
        /// Brush center in cell coordinates (x, y).
        pub brush_center: Vec2,
        /// Brush radius in cell units.
        pub brush_radius: f32,
        /// Brush shape: 0 = circle, 1 = square.
        pub brush_shape: u32,
        /// Bitwise combination of `OVERLAY_FLAG_*`.
        pub overlay_flags: u32,
        /// Texture tiling frequency for floor surface layers (repeats per world unit).
        pub ground_tiles_per_unit: f32,
        /// Texture tiling frequency for cliff triplanar projection.
        pub cliff_tiles_per_unit: f32,
        /// Contrast sharpening exponent for hex-tiling weight blending.
        pub hex_contrast: f32,
        /// Layers authored as seamless structured surfaces, sampled without random rotations.
        pub regular_tiling_mask: u32,
        /// Padding ensuring 16-byte alignment before the 16-byte vector.
        pub pad: u32,
        /// Linear emissive color multiplied by intensity for ramp guard rails.
        pub guardrail_emissive: Vec4,
    }

    /// Uniform buffer struct bound at `@group(2) @binding(110)`: the fog of war's look,
    /// `fog_of_war.wgsl`'s `FogOfWarLook` (64 bytes, std140).
    #[derive(Clone, Copy, Debug, PartialEq, ShaderType, Reflect)]
    pub struct FogOfWarParams {
        /// Fogged ground: brightness level in `[0, 1]` (the field's byte over 255), saturation
        /// and haze mix factors; `w` unused.
        pub fogged: Vec4,
        /// Unexplored ground, laid out as `fogged`.
        pub unexplored: Vec4,
        /// The haze's linear RGB colour; `w` unused.
        pub haze_color: Vec4,
        /// The haze's noise period (world units), its drift (world units per second) and the
        /// border width (cells); `w` unused.
        pub shape: Vec4,
    }

    /// One entry of the storage buffer bound at `@group(2) @binding(113)`: one look of creep,
    /// `creep.wgsl`'s `CreepLook` (112 bytes). Colours are linear RGB.
    #[derive(Clone, Copy, Debug, PartialEq, ShaderType, Reflect)]
    pub struct CreepLookParams {
        /// The film between the veins; `w` its perceptual roughness.
        pub base: Vec4,
        /// The raised veins; `w` how much less rough a vein is than the film.
        pub vein: Vec4,
        /// The rim where creep meets bare ground; `w` the coverage over which the rim blends.
        pub rim: Vec4,
        /// The veins' emissive pulse; `w` its strength at the pulse's peak.
        pub glow: Vec4,
        /// Light scattered through the film, added as emissive; `w` its strength.
        pub subsurface: Vec4,
        /// The pattern's period (world units), its domain warp (periods), the relief's normal
        /// strength and the rim's noise (share of a cell's coverage step).
        pub shape: Vec4,
        /// The glow pulse's period in seconds; `yzw` unused.
        pub timing: Vec4,
    }
}
pub use gpu_layout::{CreepLookParams, FogOfWarParams, TerrainParams};

impl TerrainParams {
    /// Constructs [`TerrainParams`] directly from the declarative [`TerrainTheme`] and map grid dimensions.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "map cell coordinates stay far below the range of f32 and i32"
    )]
    pub fn from_theme(theme: &TerrainTheme, map_w: u32, map_h: u32) -> Self {
        let (gr_r, gr_g, gr_b) = theme.lighting.guardrail_emissive_srgb;
        let intensity = theme.lighting.guardrail_emissive_intensity;
        Self {
            map_size: Vec2::new(map_w as f32, map_h as f32),
            brush_center: Vec2::ZERO,
            brush_radius: 2.0,
            brush_shape: 0,
            overlay_flags: OVERLAY_FLAG_GRID,
            ground_tiles_per_unit: theme.ground_tiles_per_unit,
            cliff_tiles_per_unit: theme.cliff_tiles_per_unit,
            hex_contrast: HEX_CONTRAST,
            regular_tiling_mask: theme.ordered_layers().iter().enumerate().fold(
                0,
                |mask, (index, layer)| {
                    if matches!(layer.tiling, asset_baker::TilingMode::SourceSeamless { .. }) {
                        mask | (1 << index)
                    } else {
                        mask
                    }
                },
            ),
            pad: 0,
            guardrail_emissive: Vec4::new(
                gr_r * intensity,
                gr_g * intensity,
                gr_b * intensity,
                1.0,
            ),
        }
    }
}

/// Material extension providing terrain uniform and texture array bindings.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    /// Uniform parameters buffer.
    #[uniform(100)]
    pub params: TerrainParams,
    /// 4-layer 2D array of albedo textures.
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub albedo: Handle<Image>,
    /// 4-layer 2D array of normal maps.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    pub normal: Handle<Image>,
    /// 4-layer 2D array of ORM maps.
    #[texture(105, dimension = "2d_array")]
    #[sampler(106)]
    pub orm: Handle<Image>,
    /// Continuous 2D splat weight texture.
    #[texture(107)]
    #[sampler(108)]
    pub splat: Handle<Image>,
    /// Discrete 2D tactical overlay texture read via `textureLoad`.
    #[texture(109, sample_type = "float", filterable = false)]
    pub overlay: Handle<Image>,
    /// The fog of war's look, read only under [`OVERLAY_FLAG_FOG_OF_WAR`].
    #[uniform(110)]
    pub fog_of_war: FogOfWarParams,
    /// The fog field: one `R8Unorm` level per map cell, sampled bilinearly, read only under
    /// [`OVERLAY_FLAG_FOG_OF_WAR`].
    #[texture(111)]
    #[sampler(112)]
    pub fog_field: Handle<Image>,
    /// Creep's looks, one per coverage layer, always [`CREEP_LOOKS_BUFFER`]; read only under
    /// [`OVERLAY_FLAG_CREEP`].
    #[storage(113, read_only, visibility(fragment))]
    pub creep_looks: Handle<ShaderStorageBuffer>,
    /// The creep coverage: an array of one `R8Unorm` layer per look, one byte per map cell,
    /// sampled bilinearly, read only under [`OVERLAY_FLAG_CREEP`].
    #[texture(114, dimension = "2d_array")]
    #[sampler(115)]
    pub creep_coverage: Handle<Image>,
}

/// Fixed id of the creep looks every terrain material binds at binding 113 (plan
/// `2026-12-16-per-faction-creep` D-5).
///
/// The handle is weak: the asset is inserted under this id at plugin build holding one
/// [`CreepLookParams::NONE`] (no terrain reads it then, as only a battle with loaded looks sets
/// [`OVERLAY_FLAG_CREEP`]), and is rewritten once with the loaded looks, in layer order, by
/// [`load_creep_looks`](crate::creep::load_creep_looks) at start-up. Nothing removes it, because
/// no strong handle exists whose drop could.
pub const CREEP_LOOKS_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x0c4e_e9b0_2026_1216_9e4f_ac71_0c4e_e9b1);

impl CreepLookParams {
    /// The look [`CREEP_LOOKS_BUFFER`] holds before the looks are loaded, which a terrain that
    /// draws no creep (the editor) binds. The shader reads it only under
    /// [`OVERLAY_FLAG_CREEP`], which such a terrain never sets.
    pub const NONE: Self = Self {
        base: Vec4::ZERO,
        vein: Vec4::ZERO,
        rim: Vec4::new(0.0, 0.0, 0.0, 0.5),
        glow: Vec4::ZERO,
        subsurface: Vec4::ZERO,
        shape: Vec4::new(1.0, 0.0, 0.0, 0.0),
        timing: Vec4::new(1.0, 0.0, 0.0, 0.0),
    };
}

/// The battle's presentation layers a terrain draws above its theme: each is drawn only when
/// its look is given, and none is in the editor.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TerrainLayers {
    /// The fog of war's look, for a battle presented to a player: when given,
    /// [`OVERLAY_FLAG_FOG_OF_WAR`] is set and the ground is shaded from the fog field.
    pub fog_of_war: Option<FogOfWarParams>,
    /// Creep's look layers, for a battle, as their count: when given, [`OVERLAY_FLAG_CREEP`] is
    /// set, the creep coverage has that many layers (at least one), and creep is composed from
    /// them with the looks of [`CREEP_LOOKS_BUFFER`].
    pub creep: Option<u32>,
}

impl TerrainLayers {
    /// The number of layers the creep coverage needs: the battle's look layers, and one bare
    /// layer when there are none (the editor, or a catalog without creep).
    #[must_use]
    pub fn creep_coverage_layers(&self) -> u32 {
        self.creep.unwrap_or(1).max(1)
    }
}

impl TerrainLayers {
    /// The overlay flags of the layers that have a look: [`OVERLAY_FLAG_FOG_OF_WAR`] and
    /// [`OVERLAY_FLAG_CREEP`].
    #[must_use]
    pub const fn overlay_flags(&self) -> u32 {
        let fog = if self.fog_of_war.is_some() {
            OVERLAY_FLAG_FOG_OF_WAR
        } else {
            0
        };
        let creep = if self.creep.is_some() {
            OVERLAY_FLAG_CREEP
        } else {
            0
        };
        fog | creep
    }
}

impl FogOfWarParams {
    /// The look of a terrain no fog is applied to (the editor, the sandbox, the headless check):
    /// every state drawn as visible ground. The shader reads it only under
    /// [`OVERLAY_FLAG_FOG_OF_WAR`], which such a terrain never sets.
    pub const CLEAR: Self = Self {
        fogged: Vec4::new(1.0, 1.0, 0.0, 0.0),
        unexplored: Vec4::new(1.0, 1.0, 0.0, 0.0),
        haze_color: Vec4::ZERO,
        shape: Vec4::new(1.0, 0.0, 1.0, 0.0),
    };
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/terrain.wgsl".into()
    }
}

/// Complete terrain material extending Bevy's [`StandardMaterial`].
pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// Constructs a default base [`StandardMaterial`] configured for the terrain extension.
#[must_use]
pub fn create_default_terrain_base_material() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        reflectance: 0.5,
        ..default()
    }
}
