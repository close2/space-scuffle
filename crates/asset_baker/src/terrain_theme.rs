//! Terrain theme catalog definitions, validation, and file path resolutions.
//!
//! # Architectural Charter
//! In accordance with `AGENTS.md` and
//! Section 4.1 of `docs/plans/21b-plan-map-editor.md`, `terrain_theme` provides the declarative
//! schema for map visual themes. It specifies the 4 primary surface texture layers
//! (grass, metal plate, dirt, cliff), the space void/backdrop, UV tiling densities, and
//! PBR scene lighting parameters.
//!
//! # Invariants
//! - Texture sizes must be powers of two in the range `[256, 2048]`.
//! - Layer roughness ranges must be strictly ordered with `0.0 <= min <= max <= 1.0`.
//! - Metallic parameters must reside within `[0.0, 1.0]`.
//! - Normal strengths and tiling frequencies must be strictly positive.
//! - All 4 texture layer names within a theme must be unique to avoid file collision.
//! - A [`Lattice`] is declared only on a ground layer, with a module count in
//!   [`LATTICE_CELLS_RANGE`]; the bake then refuses an albedo that is not such a lattice
//!   (plan `2026-12-16-map-look` D-1, [`crate::terrain_lattice`]).
//! - The height-blend depth lies in `(0, 1]` (D-5).
//! - A theme holds at most [`MAX_THEME_VARIANTS`] material variants (D-2). A ground layer's
//!   variants take a ground rule ([`VariantRule::Field`], [`VariantRule::RimBand`],
//!   [`VariantRule::PanelField`]), the cliff's take [`VariantRule::Ledge`] (D-6); a
//!   `PanelField` variant belongs to a lattice layer and shares its lattice. Every variant, the
//!   macro map (D-3) and the detail map (D-4) name the generated image they come from
//!   ([`SourceOrigin`]); every layer and variant name is unique.
//! - Texture-array layer order is fixed: the four base layers at [`LAYER_INDEX_GRASS`] to
//!   [`LAYER_INDEX_CLIFF`], then every variant in catalog order (grass, metal plate, dirt,
//!   cliff), as [`TerrainTheme::array_layers`] returns them.

use crate::terrain_lattice::{LatticeAxis, LATTICE_CELLS_RANGE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// Minimum permitted texture dimension in pixels for baked terrain maps.
pub const MIN_THEME_TEXTURE_SIZE: u32 = 256;

/// Maximum permitted texture dimension in pixels for baked terrain maps.
pub const MAX_THEME_TEXTURE_SIZE: u32 = 2048;

/// Texture array layer index 0: grass / biological floor (e.g. `lumen_moss`).
pub const LAYER_INDEX_GRASS: usize = 0;

/// Texture array layer index 1: metal plate / constructed floor (e.g. `deck_plating`).
pub const LAYER_INDEX_METAL_PLATE: usize = 1;

/// Texture array layer index 2: dirt / regolith ground (e.g. `regolith`).
pub const LAYER_INDEX_DIRT: usize = 2;

/// Texture array layer index 3: vertical cliff wall (e.g. `basalt_wall`).
pub const LAYER_INDEX_CLIFF: usize = 3;

/// Most material variants a theme may declare: the shader's packed rule uniform holds this many
/// (plan `2026-12-16-map-look` D-2).
pub const MAX_THEME_VARIANTS: usize = 8;

/// Errors encountered during theme catalog loading, validation, and path resolution.
#[derive(Debug, thiserror::Error)]
pub enum TerrainThemeError {
    /// Filesystem access failure.
    #[error("I/O error accessing {path:?}: {source}")]
    Io {
        /// Path that encountered the I/O error.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// RON deserialization failure.
    #[error("Failed to parse terrain theme catalog RON: {0}")]
    Ron(String),

    /// Requested theme slug not found in the catalog.
    #[error("Unknown terrain theme slug: '{0}'")]
    UnknownTheme(String),

    /// The terrain sampler override holds something other than a clamp from 1 to 16.
    #[error("Terrain anisotropy override must be an integer from 1 to 16, not '{0}'")]
    InvalidAnisotropyOverride(String),

    /// Theme specification failed structural or mathematical validation.
    #[error("Terrain theme '{theme}' is invalid: {reason}")]
    Invalid {
        /// Slug of the invalid theme.
        theme: String,
        /// Explanation of why validation failed.
        reason: String,
    },

    /// Expected input source art image was not found on disk.
    #[error("Missing source art image: {0:?}")]
    MissingSource(PathBuf),

    /// A layer configured with `SourceSeamless` exceeded its maximum permitted seam score.
    #[error("Source image for layer '{layer}' is not seamless: measured seam score {score:.2} exceeds max allowed {max:.2}")]
    SourceNotSeamless {
        /// Name of the failing layer.
        layer: String,
        /// Measured wrap seam score of the source image.
        score: f32,
        /// Maximum permitted seam score threshold.
        max: f32,
    },

    /// A layer declared as a lattice whose baked albedo is not one (plan `2026-12-16-map-look`
    /// D-1): some grid line is not a full-length seam.
    #[error(
        "Layer '{layer}' declares a {cells}x{cells} lattice, but its {axis:?} line {index} is not a \
         full-length seam (energy peak {peak_ratio:.2}x the median at {offset_px:+} px, seam along \
         {coverage_pct:.0} % of its length)"
    )]
    NotALattice {
        /// Name of the failing layer.
        layer: String,
        /// The declared module count.
        cells: u32,
        /// Axis of the worst grid line.
        axis: LatticeAxis,
        /// Index of the worst grid line.
        index: u32,
        /// Its energy peak over the median column (or row) energy.
        peak_ratio: f32,
        /// Distance of its strongest column (or row) from the line, in pixels.
        offset_px: i32,
        /// Share of its length along which the seam is present, in percent.
        coverage_pct: f32,
    },

    /// Image processing, decoding, or encoding failure.
    #[error("Image processing error: {0}")]
    Image(String),
}

/// Catalog containing all authorable terrain themes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerrainThemeCatalog {
    /// List of terrain themes registered in the catalog.
    pub themes: Vec<TerrainTheme>,
}

impl TerrainThemeCatalog {
    /// Loads and parses the terrain theme catalog from a RON file on disk.
    ///
    /// # Errors
    /// Returns [`TerrainThemeError::Io`] if the file cannot be read, or
    /// [`TerrainThemeError::Ron`] if deserialization fails.
    pub fn load(path: &Path) -> Result<Self, TerrainThemeError> {
        let content = std::fs::read_to_string(path).map_err(|source| TerrainThemeError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_ron_str(&content)
    }

    /// Deserializes a terrain theme catalog from a RON formatted string.
    ///
    /// # Errors
    /// Returns [`TerrainThemeError::Ron`] if the string does not conform to the schema.
    pub fn from_ron_str(s: &str) -> Result<Self, TerrainThemeError> {
        ron::from_str::<Self>(s).map_err(|err| TerrainThemeError::Ron(err.to_string()))
    }

    /// Finds a theme by its unique slug identifier.
    #[must_use]
    pub fn get(&self, slug: &str) -> Option<&TerrainTheme> {
        self.themes.iter().find(|t| t.slug == slug)
    }
}

/// Complete visual specification of a terrain theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerrainTheme {
    /// Unique machine-readable identifier (e.g. `"orbital_foundry"`).
    pub slug: String,
    /// Human-readable display title (e.g. `"Orbital Foundry"`).
    pub display_name: String,
    /// Square resolution in pixels of all baked textures (e.g. 1024).
    pub texture_size: u32,
    /// Texture layers for grass, metal plate, dirt, and cliffs.
    pub layers: ThemeLayers,
    /// Space backdrop / abyss void skybox configuration.
    pub backdrop: ThemeBackdrop,
    /// Relative output directory under `assets/` where baked PNGs are written.
    pub baked_dir: String,
    /// UV tiling frequency for horizontal ground meshes (tiles per world unit).
    pub ground_tiles_per_unit: f32,
    /// UV tiling frequency for vertical cliff wall meshes (tiles per world unit).
    pub cliff_tiles_per_unit: f32,
    /// Depth of the height blend between ground layers, in the albedo alpha's height units
    /// (`[0, 1]`): a layer contributes where its height plus splat weight lies within this depth
    /// of the highest layer's (plan `2026-12-16-map-look` D-5; 0.2 in the plan).
    pub height_blend_depth: f32,
    /// The macro colour map (D-3): one tileable image of low-contrast mottling at a period
    /// larger than any map, overlaid on the albedo. Absent: no macro modulation.
    #[serde(default)]
    pub macro_map: Option<ThemeMacro>,
    /// The detail normal map (D-4): fine relief at a short period, combined with the ground
    /// normal. Absent: no detail relief.
    #[serde(default)]
    pub detail: Option<ThemeDetail>,
    /// Directional and ambient lighting settings associated with this theme.
    pub lighting: ThemeLighting,
}

impl TerrainTheme {
    /// Returns the four theme layers in canonical texture array index order:
    /// grass (0), metal plate (1), dirt (2), and cliff (3).
    #[must_use]
    pub fn ordered_layers(&self) -> [&ThemeLayer; 4] {
        [
            &self.layers.grass,
            &self.layers.metal_plate,
            &self.layers.dirt,
            &self.layers.cliff,
        ]
    }

    /// Every texture-array layer in array order: the four base layers of
    /// [`Self::ordered_layers`], then each variant in catalog order (grass, metal plate, dirt,
    /// cliff). The second element is the kind (base layer index, [`LAYER_INDEX_GRASS`] to
    /// [`LAYER_INDEX_CLIFF`]) the layer belongs to.
    #[must_use]
    pub fn array_layers(&self) -> Vec<(ArrayLayer<'_>, usize)> {
        let bases = self.ordered_layers();
        let mut layers: Vec<(ArrayLayer<'_>, usize)> = bases
            .iter()
            .enumerate()
            .map(|(kind, layer)| (ArrayLayer::Base(layer), kind))
            .collect();
        for (kind, layer) in bases.iter().enumerate() {
            layers.extend(
                layer
                    .variants
                    .iter()
                    .map(|v| (ArrayLayer::Variant(v), kind)),
            );
        }
        layers
    }

    /// The baked output paths of the macro map (D-3), relative to `assets/`:
    /// `<baked_dir>/<name>.png`, where the name is the macro source's file stem.
    #[must_use]
    pub fn baked_macro_path(&self, macro_map: &ThemeMacro) -> PathBuf {
        PathBuf::from(&self.baked_dir).join(format!("{}.png", stem(&macro_map.source)))
    }

    /// The baked output path of the detail normal map (D-4), relative to `assets/`:
    /// `<baked_dir>/<name>_normal.png`, where the name is the detail source's file stem.
    #[must_use]
    pub fn baked_detail_path(&self, detail: &ThemeDetail) -> PathBuf {
        PathBuf::from(&self.baked_dir).join(format!("{}_normal.png", stem(&detail.source)))
    }

    /// The provenance record of the theme's generated sources, relative to `assets/`:
    /// `<baked_dir>/<slug>.provenance.ron` (T-11).
    #[must_use]
    pub fn provenance_path(&self) -> PathBuf {
        PathBuf::from(&self.baked_dir).join(format!("{}.provenance.ron", self.slug))
    }

    /// Resolves the standard baked output filenames for a given layer.
    ///
    /// Produces relative paths rooted at [`self.baked_dir`]:
    /// - `<baked_dir>/<name>_albedo.png`
    /// - `<baked_dir>/<name>_normal.png`
    /// - `<baked_dir>/<name>_orm.png`
    /// - `<baked_dir>/<name>_tiled_preview.png`
    #[must_use]
    pub fn baked_paths(&self, layer: &ThemeLayer) -> BakedLayerPaths {
        self.baked_paths_named(&layer.name)
    }

    /// [`Self::baked_paths`] for the texture-array layer named `name` (a base layer or a
    /// variant).
    #[must_use]
    pub fn baked_paths_named(&self, name: &str) -> BakedLayerPaths {
        let dir = PathBuf::from(&self.baked_dir);
        BakedLayerPaths {
            albedo: dir.join(format!("{name}_albedo.png")),
            normal: dir.join(format!("{name}_normal.png")),
            orm: dir.join(format!("{name}_orm.png")),
            tiled_preview: dir.join(format!("{name}_tiled_preview.png")),
        }
    }

    /// Validates all semantic invariants of the theme.
    ///
    /// # Errors
    /// Returns [`TerrainThemeError::Invalid`] if:
    /// - `texture_size` is not a power of two or is outside `[256, 2048]`.
    /// - `ground_tiles_per_unit` or `cliff_tiles_per_unit` are not strictly positive.
    /// - Layer names are duplicated.
    /// - Any layer has out-of-range metallic `[0.0, 1.0]`, unordered roughness, or non-positive normal strength.
    /// - Required string fields (slug, display_name, baked_dir, source, prompt) are empty.
    pub fn validate(&self) -> Result<(), TerrainThemeError> {
        let invalid = |reason: String| TerrainThemeError::Invalid {
            theme: self.slug.clone(),
            reason,
        };

        if self.slug.trim().is_empty() {
            return Err(invalid("Theme slug must not be empty".to_string()));
        }
        if self.display_name.trim().is_empty() {
            return Err(invalid("Theme display_name must not be empty".to_string()));
        }
        if self.baked_dir.trim().is_empty() {
            return Err(invalid("Theme baked_dir must not be empty".to_string()));
        }

        // Texture size must be power of two in [256, 2048]
        if !self.texture_size.is_power_of_two()
            || self.texture_size < MIN_THEME_TEXTURE_SIZE
            || self.texture_size > MAX_THEME_TEXTURE_SIZE
        {
            return Err(invalid(format!(
                "texture_size must be a power of two between {MIN_THEME_TEXTURE_SIZE} and {MAX_THEME_TEXTURE_SIZE}, found {}",
                self.texture_size
            )));
        }

        // Tiling frequencies must be strictly positive and finite
        if !self.ground_tiles_per_unit.is_finite() || self.ground_tiles_per_unit <= 0.0 {
            return Err(invalid(format!(
                "ground_tiles_per_unit must be strictly positive and finite, found {}",
                self.ground_tiles_per_unit
            )));
        }
        if !self.cliff_tiles_per_unit.is_finite() || self.cliff_tiles_per_unit <= 0.0 {
            return Err(invalid(format!(
                "cliff_tiles_per_unit must be strictly positive and finite, found {}",
                self.cliff_tiles_per_unit
            )));
        }
        if !(self.height_blend_depth > 0.0 && self.height_blend_depth <= 1.0) {
            return Err(invalid(format!(
                "height_blend_depth must lie in (0, 1], found {}",
                self.height_blend_depth
            )));
        }
        if let Some(lattice) = self.layers.cliff.lattice {
            return Err(invalid(format!(
                "the cliff layer '{name}' declares a {cells}x{cells} lattice, but cliffs are \
                 mapped biplanarly and take no lattice",
                name = self.layers.cliff.name,
                cells = lattice.cells
            )));
        }

        // Layer names must be unique
        let mut seen_names = BTreeSet::new();
        for layer in self.ordered_layers() {
            if layer.name.trim().is_empty() {
                return Err(invalid("Layer name must not be empty".to_string()));
            }
            if !seen_names.insert(&layer.name) {
                return Err(invalid(format!(
                    "Duplicate layer name '{}' found in theme",
                    layer.name
                )));
            }
            validate_layer(&self.slug, layer)?;
        }
        self.validate_variants(&mut seen_names)?;
        self.validate_macro_and_detail()?;

        // Backdrop source & prompt
        if self.backdrop.source.trim().is_empty() {
            return Err(invalid("Backdrop source must not be empty".to_string()));
        }
        if self.backdrop.prompt.trim().is_empty() {
            return Err(invalid("Backdrop prompt must not be empty".to_string()));
        }

        Ok(())
    }

    /// Validates the variants of every layer (D-2, D-6): their count, unique names, material
    /// ranges, a rule that fits their layer, and a named origin.
    fn validate_variants<'a>(
        &'a self,
        seen_names: &mut BTreeSet<&'a String>,
    ) -> Result<(), TerrainThemeError> {
        let invalid = |reason: String| TerrainThemeError::Invalid {
            theme: self.slug.clone(),
            reason,
        };
        let count: usize = self.ordered_layers().iter().map(|l| l.variants.len()).sum();
        if count > MAX_THEME_VARIANTS {
            return Err(invalid(format!(
                "the theme declares {count} variants, more than the {MAX_THEME_VARIANTS} the \
                 shader's rule uniform holds"
            )));
        }
        for (kind, layer) in self.ordered_layers().into_iter().enumerate() {
            for variant in &layer.variants {
                if variant.name.trim().is_empty() {
                    return Err(invalid("Variant name must not be empty".to_string()));
                }
                if !seen_names.insert(&variant.name) {
                    return Err(invalid(format!(
                        "Duplicate layer name '{}' found in theme",
                        variant.name
                    )));
                }
                validate_layer(&self.slug, &variant.as_layer(layer))?;
                variant
                    .rule
                    .validate(kind == LAYER_INDEX_CLIFF, layer.lattice.is_some())
                    .map_err(|reason| invalid(format!("Variant '{}': {reason}", variant.name)))?;
                require_origin(&variant.name, variant.origin.as_ref()).map_err(&invalid)?;
            }
        }
        Ok(())
    }

    /// Validates the macro map (D-3) and the detail map (D-4), and each layer's detail strength.
    fn validate_macro_and_detail(&self) -> Result<(), TerrainThemeError> {
        let invalid = |reason: String| TerrainThemeError::Invalid {
            theme: self.slug.clone(),
            reason,
        };
        if let Some(macro_map) = &self.macro_map {
            if macro_map.source.trim().is_empty() || macro_map.prompt.trim().is_empty() {
                return Err(invalid(
                    "The macro map needs a source and a prompt".to_string(),
                ));
            }
            if !(macro_map.period_units.is_finite() && macro_map.period_units > 0.0) {
                return Err(invalid(format!(
                    "macro_map period_units must be positive, found {}",
                    macro_map.period_units
                )));
            }
            if !(macro_map.strength >= 0.0 && macro_map.strength <= 1.0) {
                return Err(invalid(format!(
                    "macro_map strength must lie in [0, 1], found {}",
                    macro_map.strength
                )));
            }
            require_origin("macro_map", macro_map.origin.as_ref()).map_err(&invalid)?;
        }
        if let Some(detail) = &self.detail {
            if detail.source.trim().is_empty() || detail.prompt.trim().is_empty() {
                return Err(invalid(
                    "The detail map needs a source and a prompt".to_string(),
                ));
            }
            if !(detail.period_units.is_finite() && detail.period_units > 0.0) {
                return Err(invalid(format!(
                    "detail period_units must be positive, found {}",
                    detail.period_units
                )));
            }
            if !(detail.normal_strength.is_finite() && detail.normal_strength > 0.0) {
                return Err(invalid(format!(
                    "detail normal_strength must be positive, found {}",
                    detail.normal_strength
                )));
            }
            require_origin("detail", detail.origin.as_ref()).map_err(&invalid)?;
        }
        for layer in self.ordered_layers() {
            if !(layer.detail_strength >= 0.0 && layer.detail_strength <= 1.0) {
                return Err(invalid(format!(
                    "Layer '{}' detail_strength must lie in [0, 1], found {}",
                    layer.name, layer.detail_strength
                )));
            }
        }
        if self.layers.cliff.detail_strength > 0.0 {
            return Err(invalid(
                "the cliff layer takes no detail map (D-4 is ground relief)".to_string(),
            ));
        }
        Ok(())
    }
}

/// The file stem of a catalog source path (`a/b/name.jpg` → `name`).
fn stem(source: &str) -> String {
    Path::new(source)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// Requires a generated source's [`SourceOrigin`], checking its form.
fn require_origin(what: &str, origin: Option<&SourceOrigin>) -> Result<(), String> {
    let Some(origin) = origin else {
        return Err(format!(
            "'{what}' names no origin: every map-look source records its ledger request and \
             media-repository commit (T-11)"
        ));
    };
    origin
        .check()
        .map_err(|reason| format!("'{what}' origin: {reason}"))
}

/// Helper function to validate semantic invariants for an individual texture layer.
fn validate_layer(theme: &str, layer: &ThemeLayer) -> Result<(), TerrainThemeError> {
    let invalid = |reason: String| TerrainThemeError::Invalid {
        theme: theme.to_string(),
        reason,
    };

    if layer.source.trim().is_empty() {
        return Err(invalid(format!(
            "Layer '{}' has an empty source path",
            layer.name
        )));
    }
    if layer.prompt.trim().is_empty() {
        return Err(invalid(format!(
            "Layer '{}' has an empty prompt string",
            layer.name
        )));
    }

    // Metallic must be in [0.0, 1.0]
    if !layer.metallic.is_finite() || layer.metallic < 0.0 || layer.metallic > 1.0 {
        return Err(invalid(format!(
            "Layer '{}' metallic must be in [0.0, 1.0], found {}",
            layer.name, layer.metallic
        )));
    }

    // Roughness range: 0.0 <= min <= max <= 1.0
    let (r_min, r_max) = layer.roughness_range;
    if !r_min.is_finite() || !r_max.is_finite() || r_min < 0.0 || r_max > 1.0 || r_min > r_max {
        return Err(invalid(format!(
            "Layer '{}' roughness_range must be ordered within [0.0, 1.0], found ({r_min}, {r_max})",
            layer.name
        )));
    }

    // Normal strength must be positive and finite
    if !layer.normal_strength.is_finite() || layer.normal_strength <= 0.0 {
        return Err(invalid(format!(
            "Layer '{}' normal_strength must be strictly positive and finite, found {}",
            layer.name, layer.normal_strength
        )));
    }

    if let Some(lattice) = layer.lattice {
        if !LATTICE_CELLS_RANGE.contains(&lattice.cells) {
            return Err(invalid(format!(
                "Layer '{}' lattice cells must lie in {}..={}, found {}",
                layer.name,
                LATTICE_CELLS_RANGE.start(),
                LATTICE_CELLS_RANGE.end(),
                lattice.cells
            )));
        }
    }

    // Tiling mode validation
    match layer.tiling {
        TilingMode::MinCutBlend => {}
        TilingMode::SourceSeamless { max_seam_score } => {
            if !max_seam_score.is_finite() || max_seam_score <= 0.0 || max_seam_score > 3.0 {
                return Err(invalid(format!(
                    "Layer '{}' max_seam_score must be in (0.0, 3.0], found {max_seam_score}",
                    layer.name
                )));
            }
        }
    }

    Ok(())
}

/// Tiling strategy used to guarantee boundary continuity for a terrain texture layer.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum TilingMode {
    /// Burt-Adelson Laplacian pyramid blending guided by Efros-Freeman minimum-error boundary cuts.
    #[default]
    MinCutBlend,
    /// Direct pass-through of source art that is already seamless.
    ///
    /// Skips boundary blending and verifies that the measured seam score does not exceed `max_seam_score`.
    SourceSeamless {
        /// Maximum permissible wrap seam discontinuity score in `(0.0, 3.0]`.
        max_seam_score: f32,
    },
}

impl fmt::Display for TilingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MinCutBlend => f.pad("MinCutBlend"),
            Self::SourceSeamless { max_seam_score } => {
                f.pad(&format!("SourceSeamless(max={max_seam_score:.2})"))
            }
        }
    }
}

/// The set of four terrain texture layers required by the dual-grid marching squares renderer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeLayers {
    /// Layer for grass / biological ground (mirrors `sim_types::enums::TerrainKind::Grass`).
    pub grass: ThemeLayer,
    /// Layer for metal plate / constructed deck (mirrors `sim_types::enums::TerrainKind::MetalPlate`).
    pub metal_plate: ThemeLayer,
    /// Layer for dirt / regolith ground (mirrors `sim_types::enums::TerrainKind::Dirt`).
    pub dirt: ThemeLayer,
    /// Layer for vertical cliff walls.
    pub cliff: ThemeLayer,
}

/// Material properties and source art provenance for a single terrain surface layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeLayer {
    /// Human- and machine-readable unique layer name (e.g. `"lumen_moss"`).
    pub name: String,
    /// Relative path under `assets/` to the raw source art PNG image.
    pub source: String,
    /// Tiling strategy (defaults to [`TilingMode::MinCutBlend`]).
    #[serde(default)]
    pub tiling: TilingMode,
    /// The uniform panel lattice of a manufactured ground layer, if it has one (plan
    /// `2026-12-16-map-look` D-1). Absent for natural layers, which the shader hex-tiles.
    #[serde(default)]
    pub lattice: Option<Lattice>,
    /// Uniform metallic reflectance coefficient in `[0.0, 1.0]`.
    pub metallic: f32,
    /// Target roughness interval `(min, max)` within `[0.0, 1.0]`.
    pub roughness_range: (f32, f32),
    /// Sobel gradient multiplier for derived normal map steepness.
    pub normal_strength: f32,
    /// Text prompt used for generative source art synthesis.
    pub prompt: String,
    /// Strength in `[0, 1]` of the detail normal map (D-4) on this ground layer and its
    /// variants; 0 (the default) for none, as for a smooth plating and for the cliff.
    #[serde(default)]
    pub detail_strength: f32,
    /// The generated image the source is, for a source made by the map-look pipeline; absent
    /// for the sources that predate it.
    #[serde(default)]
    pub origin: Option<SourceOrigin>,
    /// Material variants of this layer's terrain kind (D-2), extra texture-array layers each
    /// shown where its [`VariantRule`] says.
    #[serde(default)]
    pub variants: Vec<ThemeVariant>,
}

/// A material variant of a terrain kind (plan `2026-12-16-map-look` D-2): an extra
/// texture-array layer with its own source and material ranges, blended over its kind where its
/// rule's weight is high. It shares the kind's lattice, tiling scale and detail strength.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeVariant {
    /// Unique layer name (e.g. `"regolith_cracked"`); names the baked files.
    pub name: String,
    /// Relative path under `assets/` to the source image.
    pub source: String,
    /// Tiling strategy of the bake (defaults to [`TilingMode::MinCutBlend`]).
    #[serde(default)]
    pub tiling: TilingMode,
    /// Uniform metallic reflectance in `[0.0, 1.0]`.
    pub metallic: f32,
    /// Target roughness interval `(min, max)` within `[0.0, 1.0]`.
    pub roughness_range: (f32, f32),
    /// Sobel gradient multiplier for the derived normal map.
    pub normal_strength: f32,
    /// The prompt the source was generated from.
    pub prompt: String,
    /// Where the variant shows.
    pub rule: VariantRule,
    /// The generated image the source is (required, T-11).
    pub origin: Option<SourceOrigin>,
}

impl ThemeVariant {
    /// The variant as a bakeable [`ThemeLayer`] of `base`'s kind: its own source and material
    /// ranges, the base's lattice (a `PanelField` variant shares it, D-1), and no variants.
    #[must_use]
    pub fn as_layer(&self, base: &ThemeLayer) -> ThemeLayer {
        ThemeLayer {
            name: self.name.clone(),
            source: self.source.clone(),
            tiling: self.tiling,
            lattice: base.lattice,
            metallic: self.metallic,
            roughness_range: self.roughness_range,
            normal_strength: self.normal_strength,
            prompt: self.prompt.clone(),
            detail_strength: base.detail_strength,
            origin: self.origin.clone(),
            variants: Vec::new(),
        }
    }
}

/// Where a variant shows (plan `2026-12-16-map-look` D-2, D-6). The shader evaluates the rule
/// from the packed rule uniform; `coverage` is the share of the area (of the band, for
/// `RimBand`; of up-facing ledges, for `Ledge`) the variant takes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum VariantRule {
    /// A world-space fBm (three octaves of the shader's value noise, base period
    /// `scale_units` world units) thresholded at the `coverage` quantile, with a soft edge.
    Field {
        /// Base period of the noise, in world units.
        scale_units: f32,
        /// Share of the area that takes the variant, in `(0, 1)`.
        coverage: f32,
    },
    /// The variant within `width_units` of a wall foot, read from the vertex ambient occlusion,
    /// broken by a field of `coverage`.
    RimBand {
        /// Width of the band from the wall, in world units, at most the mesher's AO radius.
        width_units: f32,
        /// Share of the band that takes the variant, in `(0, 1]`.
        coverage: f32,
    },
    /// As `Field`, evaluated once per lattice module (at its centre), so the variant switches
    /// only on the layer's lattice seams. Only on a lattice layer.
    PanelField {
        /// Base period of the noise, in world units.
        scale_units: f32,
        /// Share of the modules that take the variant, in `(0, 1)`.
        coverage: f32,
    },
    /// A cliff variant on up-facing ledges and bevels: `smoothstep(0.25, 0.6, n.y)` times a
    /// field of `coverage` (D-6). Only on the cliff layer.
    Ledge {
        /// Base period of the noise, in world units.
        scale_units: f32,
        /// Share of the ledges that take the variant, in `(0, 1]`.
        coverage: f32,
    },
}

impl VariantRule {
    /// The rule's code in the shader's packed rule uniform: 1 `Field`, 2 `RimBand`,
    /// 3 `PanelField`, 4 `Ledge`.
    #[must_use]
    pub const fn code(&self) -> u32 {
        match self {
            Self::Field { .. } => 1,
            Self::RimBand { .. } => 2,
            Self::PanelField { .. } => 3,
            Self::Ledge { .. } => 4,
        }
    }

    /// The rule's length (`scale_units` or `width_units`, world units) and coverage.
    #[must_use]
    pub const fn length_and_coverage(&self) -> (f32, f32) {
        match *self {
            Self::Field {
                scale_units,
                coverage,
            }
            | Self::PanelField {
                scale_units,
                coverage,
            }
            | Self::Ledge {
                scale_units,
                coverage,
            } => (scale_units, coverage),
            Self::RimBand {
                width_units,
                coverage,
            } => (width_units, coverage),
        }
    }

    /// Checks the rule's numbers and that it fits its layer: `Ledge` only on the cliff, the
    /// ground rules only on a ground layer, `PanelField` only on a lattice layer.
    ///
    /// # Errors
    /// The reason, for [`TerrainThemeError::Invalid`].
    pub(crate) fn validate(&self, on_cliff: bool, on_lattice: bool) -> Result<(), String> {
        let (length, coverage) = self.length_and_coverage();
        if !(length.is_finite() && length > 0.0) {
            return Err(format!(
                "the rule's length must be positive, found {length}"
            ));
        }
        let full_allowed = matches!(self, Self::RimBand { .. } | Self::Ledge { .. });
        if !(coverage > 0.0 && (coverage < 1.0 || (full_allowed && coverage <= 1.0))) {
            return Err(format!(
                "the rule's coverage is out of range, found {coverage}"
            ));
        }
        match self {
            Self::Ledge { .. } if !on_cliff => {
                Err("a Ledge rule belongs to a cliff variant".to_string())
            }
            Self::Field { .. } | Self::RimBand { .. } | Self::PanelField { .. } if on_cliff => {
                Err("a cliff variant takes a Ledge rule".to_string())
            }
            Self::PanelField { .. } if !on_lattice => {
                Err("a PanelField rule needs a lattice layer".to_string())
            }
            Self::RimBand { width_units, .. } if *width_units > RIM_BAND_MAX_WIDTH_UNITS => {
                Err(format!(
                    "a RimBand is read from the vertex AO, whose reach is \
                     {RIM_BAND_MAX_WIDTH_UNITS} units; found {width_units}"
                ))
            }
            _ => Ok(()),
        }
    }
}

/// The widest `RimBand` the vertex ambient occlusion can express: the client mesher's
/// `AO_RADIUS_CELLS` (a cell is one world unit). The client's tests check the two agree.
pub const RIM_BAND_MAX_WIDTH_UNITS: f32 = 1.5;

/// Where a generated source came from (T-11): the ledger request that downloaded it and its
/// place in the media repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceOrigin {
    /// The ledger's `request_id` of the `image_downloaded` line (e.g.
    /// `"20261217T190127Z-2471291/1"`).
    pub ledger_request: String,
    /// The file's path in the media repository (e.g. `"raw/map_look_v1/regolith_cracked/1.jpg"`).
    pub media_path: String,
    /// The media repository commit holding the file: 40 lowercase hex digits.
    pub media_commit: String,
}

impl SourceOrigin {
    /// Checks the origin's form: a request id, a relative media path inside the repository,
    /// and a full commit hash.
    ///
    /// # Errors
    /// The reason.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.ledger_request.trim().is_empty() {
            return Err("ledger_request is empty".to_string());
        }
        let path = Path::new(&self.media_path);
        if self.media_path.is_empty()
            || path.is_absolute()
            || path
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(format!(
                "media_path '{}' is not a plain relative path",
                self.media_path
            ));
        }
        if self.media_commit.len() != 40
            || !self
                .media_commit
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(format!(
                "media_commit '{}' is not a full lowercase commit hash",
                self.media_commit
            ));
        }
        Ok(())
    }
}

/// The macro colour map of a theme (plan `2026-12-16-map-look` D-3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeMacro {
    /// Relative path under `assets/` to the source image.
    pub source: String,
    /// The prompt the source was generated from.
    pub prompt: String,
    /// The map's period in world units (96 in the plan: larger than any shipped map).
    pub period_units: f32,
    /// Overlay strength in `[0, 1]`: `albedo · (1 + strength · (macro · 2 − 1))`.
    pub strength: f32,
    /// The generated image the source is (required, T-11).
    pub origin: Option<SourceOrigin>,
}

/// The detail normal map of a theme (plan `2026-12-16-map-look` D-4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeDetail {
    /// Relative path under `assets/` to the greyscale grit source image.
    pub source: String,
    /// The prompt the source was generated from.
    pub prompt: String,
    /// The map's period in world units (1 in the plan).
    pub period_units: f32,
    /// Sobel gradient multiplier for the derived normal map.
    pub normal_strength: f32,
    /// The generated image the source is (required, T-11).
    pub origin: Option<SourceOrigin>,
}

/// One texture-array layer: a base layer or a variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArrayLayer<'a> {
    /// One of the four base layers.
    Base(&'a ThemeLayer),
    /// A variant of a base layer.
    Variant(&'a ThemeVariant),
}

impl ArrayLayer<'_> {
    /// The layer's name (names its baked files).
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Base(layer) => &layer.name,
            Self::Variant(variant) => &variant.name,
        }
    }
}

/// A uniform `cells`×`cells` grid of panel seams in a layer's texture: every grid line is a seam
/// running the texture's whole width or height, so the shader may show any texture module in
/// any world module (plan `2026-12-16-map-look` D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lattice {
    /// Modules per texture period along each axis, in [`LATTICE_CELLS_RANGE`].
    pub cells: u32,
}

/// Backdrop void texture specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeBackdrop {
    /// Relative path under `assets/` to the source art void backdrop PNG.
    pub source: String,
    /// Text prompt used for generative backdrop synthesis.
    pub prompt: String,
}

/// Lighting configuration bundled with the terrain theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeLighting {
    /// Direct directional sun illuminance in lux.
    pub sun_illuminance_lux: f32,
    /// Sun elevation angle above the horizon in degrees.
    pub sun_elevation_deg: f32,
    /// Sun horizontal azimuth angle in degrees.
    pub sun_azimuth_deg: f32,
    /// Ambient light color in linear/sRGB space.
    pub ambient_color_srgb: (f32, f32, f32),
    /// Ambient light brightness intensity.
    pub ambient_brightness: f32,
    /// Fog / void clear color in sRGB space.
    pub void_color_srgb: (f32, f32, f32),
    /// Emissive color of ramp guard rails in sRGB space.
    pub guardrail_emissive_srgb: (f32, f32, f32),
    /// Emissive intensity multiplier for ramp guard rails.
    pub guardrail_emissive_intensity: f32,
}

/// Relative output filesystem paths for all baked texture artifacts of a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakedLayerPaths {
    /// Albedo texture path (sRGB PNG).
    pub albedo: PathBuf,
    /// Tangent-space normal map path (+Y up, OpenGL format).
    pub normal: PathBuf,
    /// Packed Occlusion-Roughness-Metallic texture path.
    pub orm: PathBuf,
    /// 2x2 repetition preview image path for seam inspection.
    pub tiled_preview: PathBuf,
}
