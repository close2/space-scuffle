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
//! - Binds the map-look plan's macro colour map (116) and detail normal map (117), sampled with
//!   the albedo and normal samplers (plan `2026-12-16-map-look` D-3, D-4), and packs the theme's
//!   material variants and their rules into [`TerrainParams`] (D-2).
//! - Binds the map's terrain decals (D-7): the per-cell decal slots (`Rgba16Uint`, 118), the
//!   per-decal table (`Rgba32Float`, 119) and the decal albedo and normal arrays with their
//!   clamped sampler (120–122), read only under [`OVERLAY_FLAG_DECALS`] (see `decals`).
//! - Declares the fragment shader extension pointing to `shaders/terrain.wgsl`.
use super::look::{field_threshold, MAX_VARIANT_SLOTS};
use asset_baker::{TerrainTheme, LAYER_INDEX_CLIFF};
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
/// Overlay bitflag: the map has terrain decals, composed into the ground before lighting from
/// the per-cell decal slots (binding 118) and the decal table (119) (plan `2026-12-16-map-look`
/// D-7).
///
/// Set when a map's decoration sidecar holds at least one decal; a terrain without one never
/// reads the decal bindings.
pub const OVERLAY_FLAG_DECALS: u32 = 1 << 8;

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
    /// Memory layout strictly satisfies std140 16-byte alignment rules (384 bytes total; the
    /// WGSL struct pads identically).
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
        /// Panel lattice module count of each texture-array layer (grass, metal plate, dirt,
        /// cliff), 0 for a layer without one: such a ground layer is sampled by random module
        /// selection instead of hex-tiling (plan `2026-12-16-map-look` D-1).
        pub lattice_cells: UVec4,
        /// Height-blend depth between ground layers, in the albedo alpha's height units
        /// (`[0, 1]`, D-5).
        pub height_blend_depth: f32,
        /// Overlay strength of the macro colour map, 0 without one (D-3).
        pub macro_strength: f32,
        /// Period of the macro colour map, in world units (D-3).
        pub macro_period: f32,
        /// Period of the detail normal map, in world units (D-4).
        pub detail_period: f32,
        /// This map's offset into the macro map, in world units (D-3).
        pub macro_offset: Vec2,
        /// Number of variant slots in use (D-2).
        pub variant_count: u32,
        /// Strength of the detail normal per kind (grass, metal plate, dirt, cliff), D-4.
        pub detail_strength: Vec4,
        /// Per variant slot: x its kind (0..=3), y its rule code (1 `Field`, 2 `RimBand`,
        /// 3 `PanelField`, 4 `Ledge`), z its texture-array layer, w 0 (D-2).
        pub variant_layers: [UVec4; 8],
        /// Per variant slot: x the rule's length (world units), y its coverage, z the field
        /// threshold that leaves `coverage` of the area above it, w 0 (D-2).
        pub variant_rules: [Vec4; 8],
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
            lattice_cells: lattice_cells(theme),
            height_blend_depth: theme.height_blend_depth,
            macro_strength: theme.macro_map.as_ref().map_or(0.0, |m| m.strength),
            macro_period: theme.macro_map.as_ref().map_or(1.0, |m| m.period_units),
            detail_period: theme.detail.as_ref().map_or(1.0, |d| d.period_units),
            macro_offset: Vec2::ZERO,
            variant_count: 0,
            detail_strength: {
                let [g, m, d, c] = theme.ordered_layers().map(|layer| layer.detail_strength);
                Vec4::new(g, m, d, c)
            },
            variant_layers: [UVec4::ZERO; MAX_VARIANT_SLOTS],
            variant_rules: [Vec4::ZERO; MAX_VARIANT_SLOTS],
        }
        .with_variants(theme)
    }

    /// Packs the theme's variants (D-2) into the rule slots, in texture-array order: slot `j`
    /// is array layer `4 + j`. The catalog's validation caps their number at
    /// [`MAX_VARIANT_SLOTS`]; any beyond it would be left out.
    #[must_use]
    fn with_variants(mut self, theme: &TerrainTheme) -> Self {
        let variants = theme
            .ordered_layers()
            .into_iter()
            .enumerate()
            .flat_map(|(kind, layer)| layer.variants.iter().map(move |v| (kind, v)));
        let mut count = 0u32;
        for (slot, (kind, variant)) in variants.take(MAX_VARIANT_SLOTS).enumerate() {
            let (length, coverage) = variant.rule.length_and_coverage();
            let slot_u32 = u32::try_from(slot).unwrap_or(u32::MAX);
            let kind_u32 = u32::try_from(kind).unwrap_or(u32::MAX);
            let layer = u32::try_from(LAYER_INDEX_CLIFF + 1 + slot).unwrap_or(u32::MAX);
            self.variant_layers[slot] = UVec4::new(kind_u32, variant.rule.code(), layer, 0);
            self.variant_rules[slot] =
                Vec4::new(length, coverage, field_threshold(slot_u32, coverage), 0.0);
            count = slot_u32 + 1;
        }
        self.variant_count = count;
        self
    }
}

/// This map's offset into the macro colour map (D-3), in world units within `[0, period)`: a
/// presentation hash (FNV-1a) of the map's splat bytes, so maps of different layout show
/// different parts of the macro map. Pure: the same map always gets the same offset.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "the 16-bit hash halves are exact in f32"
)]
pub fn macro_offset(splat_bytes: &[u8], period: f32) -> Vec2 {
    let hash = splat_bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let x = (hash & 0xffff) as f32 / 65_536.0;
    let y = ((hash >> 16) & 0xffff) as f32 / 65_536.0;
    Vec2::new(x, y) * period
}

/// The lattice module count of each of the theme's four layers in texture-array order, 0 where a
/// layer declares no lattice.
#[must_use]
pub fn lattice_cells(theme: &TerrainTheme) -> UVec4 {
    let [grass, metal, dirt, cliff] = theme
        .ordered_layers()
        .map(|layer| layer.lattice.map_or(0, |lattice| lattice.cells));
    UVec4::new(grass, metal, dirt, cliff)
}

/// Material extension providing terrain uniform and texture array bindings.
///
/// It may bind at most four samplers: Metal takes 16 a shader stage, and Bevy's view and
/// [`StandardMaterial`](bevy::pbr::StandardMaterial) bind 12. Textures sampled alike therefore
/// share the sampler of the first of them.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    /// Uniform parameters buffer.
    #[uniform(100)]
    pub params: TerrainParams,
    /// 4-layer 2D array of albedo textures. Its sampler, the ground sampler, also reads `normal`,
    /// `orm`, `macro_map` and `detail`, whose images ask for the same one.
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub albedo: Handle<Image>,
    /// 4-layer 2D array of normal maps.
    #[texture(103, dimension = "2d_array")]
    pub normal: Handle<Image>,
    /// 4-layer 2D array of ORM maps.
    #[texture(105, dimension = "2d_array")]
    pub orm: Handle<Image>,
    /// Continuous 2D splat weight texture. Its sampler, the field sampler, also reads `fog_field`
    /// and `creep_coverage`: all three are bilinear, clamped and without mips.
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
    pub fog_field: Handle<Image>,
    /// Creep's looks, one per coverage layer, always [`CREEP_LOOKS_BUFFER`]; read only under
    /// [`OVERLAY_FLAG_CREEP`].
    #[storage(113, read_only, visibility(fragment))]
    pub creep_looks: Handle<ShaderStorageBuffer>,
    /// The creep coverage: an array of one `R8Unorm` layer per look, one byte per map cell,
    /// sampled bilinearly, read only under [`OVERLAY_FLAG_CREEP`].
    #[texture(114, dimension = "2d_array")]
    pub creep_coverage: Handle<Image>,
    /// The macro colour map (D-3), linear `Rgba8Unorm` with mips; sampled with the ground
    /// sampler.
    #[texture(116)]
    pub macro_map: Handle<Image>,
    /// The detail normal map (D-4), linear `Rgba8Unorm` with mips; sampled with the ground
    /// sampler.
    #[texture(117)]
    pub detail: Handle<Image>,
    /// Per map cell, the decals that reach it: four `u16` slots (decal index + 1, 0 = none);
    /// read with `textureLoad` under [`OVERLAY_FLAG_DECALS`] (D-7).
    #[texture(118, sample_type = "u_int")]
    pub decal_cells: Handle<Image>,
    /// Per decal, two `Rgba32Float` texels: its centre and scaled axis, then its layer,
    /// opacity and roughness (D-7).
    #[texture(119, sample_type = "float", filterable = false)]
    pub decal_table: Handle<Image>,
    /// The decal albedo layers (sRGB, straight alpha, mips), clamped at their edges.
    #[texture(120, dimension = "2d_array")]
    #[sampler(121)]
    pub decal_albedo: Handle<Image>,
    /// The decal normal layers (linear, mips), sampled with the decal sampler.
    #[texture(122, dimension = "2d_array")]
    pub decal_normal: Handle<Image>,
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
