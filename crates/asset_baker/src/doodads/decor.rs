//! A map's decoration sidecar, `assets/maps/<stem>.decor.ron` (plan
//! `docs/plans/2026-12-16-map-look.md` D-9), its validation, and the per-cell decal layout the
//! terrain shader reads (D-7).
//!
//! # Responsibility
//! - **Format.** [`DecorFile`] holds a map's placements in integers (1/64 unit, whole degrees,
//!   percent), so the file round-trips byte-identically on every host. A missing sidecar is not
//!   an error ([`load_sidecar`] returns `None`); a sidecar that fails validation is refused
//!   whole, never partly used.
//! - **Validation and layout.** [`resolve_decals`] checks every decal placement against the
//!   theme's catalog and the map and turns the file into a [`DecalLayout`]: one
//!   [`DecalInstance`] per decal and, per map cell, the indices of the decals that can touch it.
//!   The rules: the look exists and is a decal; its anchor lies inside the map on a cell whose
//!   terrain kind the look allows; at most one decal anchor per cell; its scaled side is at most
//!   [`DECAL_MAX_SIDE_UNITS`]; at most [`MAX_DECALS_PER_MAP`] decals; and at most
//!   [`DECAL_SLOTS_PER_CELL`] decals reach any one cell.
//! - **Sprites.** [`resolve_sprites`] checks every sprite placement ([`check_sprite`], shared
//!   with the scatter) and turns it into a [`SpriteInstance`]: a `Tall` look only where ground
//!   units cannot walk or cannot see through, `Small` and `GroundCover` looks outside the
//!   clearances of resources, start locations, watchtowers and ramps ([`DecorSite`]), and at
//!   most [`MAX_SPRITES_PER_MAP`] of them. [`validate`] runs both resolvers: the one check the
//!   loader, the editor, the scatter and the tests share.
//!
//! # How it fits
//! Only `asset_baker` and `client` read the sidecar; the simulation never sees it, so no map
//! byte, replay or checksum depends on decorations (D-9, §10). The client writes the layout
//! into two textures (the per-cell slots and the per-decal table) that `terrain.wgsl` reads.
//!
//! # Invariants
//! - The cell list of a decal is conservative: every cell its rotated square overlaps is listed
//!   (the square's axis-aligned bounds), so the shader, which looks only at the fragment's own
//!   cell, never misses a decal.
//! - A cell's slots list decal indices in ascending order (file order); the shader blends them
//!   in that order, so overlaps compose the same on every run.

use super::site::{DecorSite, KeepOutKind};
use super::{DoodadTheme, LookKind, SpriteClass, DECAL_MAX_SIDE_UNITS, SPRITE_MAX_RADIUS_UNITS};
use serde::{Deserialize, Serialize};
use sim_map::TerrainKind;
use std::path::{Path, PathBuf};

/// The `format_version` of a [`DecorFile`].
pub const DECOR_FORMAT_VERSION: u32 = 1;

/// Positions in a sidecar are in 1/64 world unit.
pub const POSITION_STEPS_PER_UNIT: i32 = 64;

/// The most decals one map may hold (D-9, the instance and frame budget of §5).
pub const MAX_DECALS_PER_MAP: usize = 1024;

/// The most sprites one map may hold (D-9, the instance and frame budget of §5).
pub const MAX_SPRITES_PER_MAP: usize = 3000;

/// The most decals that may reach one map cell: the per-cell texture's four 16-bit channels.
pub const DECAL_SLOTS_PER_CELL: usize = 4;

/// The suffix of a map file, replaced by [`DECOR_SUFFIX`] to name its sidecar.
const MAP_SUFFIX: &str = ".scmap.ron";

/// The suffix of a decoration sidecar.
const DECOR_SUFFIX: &str = ".decor.ron";

/// Why a sidecar could not be used.
#[derive(Debug, thiserror::Error)]
pub enum DecorError {
    /// The file could not be read.
    #[error("cannot read {path:?}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid RON of a [`DecorFile`].
    #[error("{path:?} is not a decoration sidecar: {message}")]
    Ron {
        /// The file.
        path: PathBuf,
        /// The parser's message.
        message: String,
    },
    /// The file's format version is not [`DECOR_FORMAT_VERSION`].
    #[error("format_version {found} is not {DECOR_FORMAT_VERSION}")]
    FormatVersion {
        /// The version found.
        found: u32,
    },
    /// The sidecar names another theme than the map is drawn with.
    #[error("the sidecar's theme '{found}' is not the map's theme '{expected}'")]
    Theme {
        /// The sidecar's theme.
        found: String,
        /// The theme the map is drawn with.
        expected: String,
    },
    /// A placement names a look the theme's catalog does not have.
    #[error("placement {index}: no look '{look}' in the theme's doodad catalog")]
    UnknownLook {
        /// The placement's index in the file.
        index: usize,
        /// The look named.
        look: String,
    },
    /// A placement's anchor lies outside the map.
    #[error(
        "placement {index} ('{look}'): the anchor ({x_64ths}, {z_64ths})/64 is outside the map"
    )]
    OutsideMap {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// The anchor's x in 1/64 unit.
        x_64ths: i32,
        /// The anchor's z in 1/64 unit.
        z_64ths: i32,
    },
    /// A placement's anchor cell has a terrain kind the look may not lie on.
    #[error("placement {index} ('{look}'): cell ({x}, {y}) is {kind:?}, not one of '{surfaces}'")]
    Surface {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// The anchor cell's column.
        x: u32,
        /// The anchor cell's row.
        y: u32,
        /// Its terrain kind.
        kind: TerrainKind,
        /// The look's allowed surfaces.
        surfaces: String,
    },
    /// A second decal is anchored in a cell that already has one (D-7).
    #[error("placement {index}: cell ({x}, {y}) already anchors decal placement {first}")]
    SecondAnchor {
        /// The placement's index in the file.
        index: usize,
        /// The earlier placement anchored there.
        first: usize,
        /// The cell's column.
        x: u32,
        /// The cell's row.
        y: u32,
    },
    /// A placement's scale is 0 or makes the decal wider than [`DECAL_MAX_SIDE_UNITS`].
    #[error("placement {index} ('{look}'): scale {scale_pct} % gives a side of {side} units, not in (0, {DECAL_MAX_SIDE_UNITS}]")]
    Scale {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// The scale in percent.
        scale_pct: u16,
        /// The resulting side in world units.
        side: f32,
    },
    /// The file holds more than [`MAX_DECALS_PER_MAP`] decals.
    #[error("{count} decals exceed the limit of {MAX_DECALS_PER_MAP} per map")]
    TooManyDecals {
        /// The number of decal placements.
        count: usize,
    },
    /// More than [`DECAL_SLOTS_PER_CELL`] decals reach one cell.
    #[error(
        "placement {index}: cell ({x}, {y}) is already reached by {DECAL_SLOTS_PER_CELL} decals"
    )]
    CellFull {
        /// The placement that would be one too many.
        index: usize,
        /// The cell's column.
        x: u32,
        /// The cell's row.
        y: u32,
    },
    /// A sprite placement's scale is 0 or makes its radius larger than
    /// [`SPRITE_MAX_RADIUS_UNITS`].
    #[error("placement {index} ('{look}'): scale {scale_pct} % gives a radius of {radius} units, not in (0, {SPRITE_MAX_RADIUS_UNITS}]")]
    SpriteScale {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// The scale in percent.
        scale_pct: u16,
        /// The resulting radius in world units.
        radius: f32,
    },
    /// A `Tall` sprite stands on a cell that ground units walk on and see through (D-9, Q0233).
    #[error("placement {index} ('{look}'): a Tall look may not stand on the open, walkable cell ({x}, {y})")]
    TallOnOpenGround {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// The anchor cell's column.
        x: u32,
        /// The anchor cell's row.
        y: u32,
    },
    /// A `Small` or `GroundCover` sprite stands inside the clearance of a resource, a start
    /// location, a watchtower or a ramp (D-9).
    #[error("placement {index} ('{look}'): the anchor lies within the clearance of a {what:?}")]
    KeepOut {
        /// The placement's index in the file.
        index: usize,
        /// The look.
        look: String,
        /// What it is too close to.
        what: KeepOutKind,
    },
    /// A scatter names a rule set the theme's catalog does not have.
    #[error("the theme has no scatter rule set '{name}'")]
    UnknownRules {
        /// The rule set named.
        name: String,
    },
    /// The file holds more than [`MAX_SPRITES_PER_MAP`] sprites.
    #[error("{count} sprites exceed the limit of {MAX_SPRITES_PER_MAP} per map")]
    TooManySprites {
        /// The number of sprite placements.
        count: usize,
    },
}

impl DecorError {
    /// The index of the placement the error names, if it names one (the editor removes it).
    #[must_use]
    pub const fn placement_index(&self) -> Option<usize> {
        match self {
            Self::UnknownLook { index, .. }
            | Self::OutsideMap { index, .. }
            | Self::Surface { index, .. }
            | Self::SecondAnchor { index, .. }
            | Self::Scale { index, .. }
            | Self::CellFull { index, .. }
            | Self::SpriteScale { index, .. }
            | Self::TallOnOpenGround { index, .. }
            | Self::KeepOut { index, .. } => Some(*index),
            Self::Io { .. }
            | Self::Ron { .. }
            | Self::FormatVersion { .. }
            | Self::Theme { .. }
            | Self::TooManyDecals { .. }
            | Self::UnknownRules { .. }
            | Self::TooManySprites { .. } => None,
        }
    }
}

/// `assets/maps/<stem>.decor.ron`: a map's decorations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecorFile {
    /// [`DECOR_FORMAT_VERSION`].
    pub format_version: u32,
    /// The terrain theme slug the decorations belong to.
    pub theme: String,
    /// How the unlocked entries were made, if a scatter made them (WP5).
    pub scatter: Option<ScatterRecord>,
    /// The placements, in file order (also the blend order of overlapping decals).
    pub placements: Vec<Placement>,
}

/// The seed and rule set of the scatter that made a file's unlocked entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterRecord {
    /// The scatter's seed.
    pub seed: u64,
    /// The name of its rule set.
    pub rules: String,
}

/// One decoration on the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// The look's slug in the theme's doodad catalog.
    pub look: String,
    /// The anchor's world x in 1/64 unit (cell column `x_64ths / 64`).
    pub x_64ths: i32,
    /// The anchor's world z in 1/64 unit (cell row `z_64ths / 64`).
    pub z_64ths: i32,
    /// Rotation about the world up axis in whole degrees, counter-clockwise seen from above
    /// (from world `+x` toward world `+z`).
    pub yaw_deg: i16,
    /// Scale of the look's `footprint_units`, in percent.
    pub scale_pct: u16,
    /// Placed or kept by hand: a re-scatter keeps it (WP5).
    pub locked: bool,
}

/// One validated decal, in presentation units (world units, radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalInstance {
    /// The look's layer in the theme's decal arrays.
    pub layer: u32,
    /// The square's centre, world `(x, z)`.
    pub centre: [f32; 2],
    /// Rotation in radians, from world `+x` toward world `+z`.
    pub yaw_rad: f32,
    /// The square's side in world units.
    pub side: f32,
    /// The look's opacity.
    pub opacity: f32,
    /// The look's roughness.
    pub roughness: f32,
}

impl DecalInstance {
    /// The decal's square coordinates `(u, v)` of world point `(x, z)`: `(0.5, 0.5)` at the
    /// centre, the square spanning `[0, 1]²`, `u` along the rotated `+x` axis and `v` along the
    /// rotated `+z` axis. The CPU mirror of the shader's transform.
    #[must_use]
    pub fn square_uv(&self, x: f32, z: f32) -> [f32; 2] {
        let (sin, cos) = self.yaw_rad.sin_cos();
        let dx = x - self.centre[0];
        let dz = z - self.centre[1];
        [
            (dx * cos + dz * sin) / self.side + 0.5,
            (-dx * sin + dz * cos) / self.side + 0.5,
        ]
    }

    /// Half the side of the square's axis-aligned bounds, in world units.
    #[must_use]
    pub fn half_extent(&self) -> f32 {
        let (sin, cos) = self.yaw_rad.sin_cos();
        0.5 * self.side * (sin.abs() + cos.abs())
    }
}

/// A map's decals as the terrain shader reads them.
#[derive(Debug, Clone, PartialEq)]
pub struct DecalLayout {
    /// Map width in cells.
    pub width: u32,
    /// Map height in cells.
    pub height: u32,
    /// The decals in file order; slot value `i + 1` names `decals[i]`.
    pub decals: Vec<DecalInstance>,
    /// Per cell, row-major, the slots: decal index + 1 in ascending order, 0 for an empty slot.
    pub cells: Vec<[u16; DECAL_SLOTS_PER_CELL]>,
}

impl DecalLayout {
    /// True when the map has no decal.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.decals.is_empty()
    }
}

/// One validated sprite, in presentation units (world units, radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteInstance {
    /// The look's layer in the theme's sprite array.
    pub layer: u32,
    /// The look's class.
    pub class: SpriteClass,
    /// The anchor (the foot of the drawn object), world `(x, z)`.
    pub anchor: [f32; 2],
    /// The drawn object's height in world units (the look's height times the scale).
    pub height: f32,
    /// The visual radius in world units (the look's footprint times the scale).
    pub radius: f32,
    /// The look's sway, a share of the height.
    pub sway: f32,
    /// Brightness factor of the albedo, `1 ± tint_jitter`, a hash of the anchor.
    pub tint: f32,
    /// Drawn mirrored left to right (a yaw in `[180°, 360°)`): a billboard has no other use
    /// for its yaw.
    pub mirror: bool,
    /// Sway phase in radians (the yaw).
    pub phase: f32,
}

/// A map's validated sprites, in file order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpriteLayout {
    /// The sprites.
    pub sprites: Vec<SpriteInstance>,
}

/// A map's whole validated decoration: its decals and its sprites.
#[derive(Debug, Clone, PartialEq)]
pub struct DecorLayout {
    /// The decals, laid out per cell.
    pub decals: DecalLayout,
    /// The sprites.
    pub sprites: SpriteLayout,
}

/// The sidecar path of the map file `map_path` (`<stem>.scmap.ron` → `<stem>.decor.ron`), or
/// `None` for a path that is not a map file.
#[must_use]
pub fn sidecar_path(map_path: &Path) -> Option<PathBuf> {
    let name = map_path.file_name()?.to_str()?;
    let stem = name.strip_suffix(MAP_SUFFIX)?;
    Some(map_path.with_file_name(format!("{stem}{DECOR_SUFFIX}")))
}

/// Reads the sidecar of the map file `map_path`: `Ok(None)` when it has none.
///
/// # Errors
/// [`DecorError::Io`] if it exists but cannot be read, [`DecorError::Ron`] if it does not
/// parse, [`DecorError::FormatVersion`] for another version.
pub fn load_sidecar(map_path: &Path) -> Result<Option<DecorFile>, DecorError> {
    let Some(path) = sidecar_path(map_path) else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }
    DecorFile::load(&path).map(Some)
}

impl DecorFile {
    /// Reads and parses the sidecar at `path`.
    ///
    /// # Errors
    /// As [`load_sidecar`].
    pub fn load(path: &Path) -> Result<Self, DecorError> {
        let text = std::fs::read_to_string(path).map_err(|source| DecorError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let file: Self = ron::from_str(&text).map_err(|err| DecorError::Ron {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        if file.format_version != DECOR_FORMAT_VERSION {
            return Err(DecorError::FormatVersion {
                found: file.format_version,
            });
        }
        Ok(file)
    }

    /// The file as RON text with `\n` line ends on every host.
    ///
    /// # Errors
    /// [`DecorError::Ron`] if serialisation fails.
    pub fn to_ron(&self) -> Result<String, DecorError> {
        let config = ron::ser::PrettyConfig::new().new_line("\n".to_string());
        ron::ser::to_string_pretty(self, config)
            .map(|text| format!("{text}\n"))
            .map_err(|err| DecorError::Ron {
                path: PathBuf::new(),
                message: err.to_string(),
            })
    }
}

/// Validates the decal placements of `file` for `map`, drawn with the doodad theme `theme`
/// whose slug is `theme_slug`, and lays them out per cell (D-7, D-9).
///
/// # Errors
/// The first [`DecorError`] of the rules in the module documentation, in file order.
pub fn resolve_decals(
    file: &DecorFile,
    theme_slug: &str,
    theme: &DoodadTheme,
    map: &DecorSite,
) -> Result<DecalLayout, DecorError> {
    check_theme(file, theme_slug)?;
    let layers = theme.decal_layers();
    let (width, height) = (map.width(), map.height());
    let cell_count = (width as usize) * (height as usize);
    let mut layout = DecalLayout {
        width,
        height,
        decals: Vec::new(),
        cells: vec![[0; DECAL_SLOTS_PER_CELL]; cell_count],
    };
    let mut anchors: Vec<Option<usize>> = vec![None; cell_count];
    for (index, placement) in file.placements.iter().enumerate() {
        if theme.look(&placement.look).is_none() {
            return Err(DecorError::UnknownLook {
                index,
                look: placement.look.clone(),
            });
        }
        // A sprite placement is [`resolve_sprites`]'s.
        let Some(layer) = layers
            .iter()
            .find(|layer| layer.look.slug == placement.look)
        else {
            continue;
        };
        let (x, y) = anchor_cell(index, placement, map)?;
        check_surface(index, placement, layer.look, map, (x, y))?;
        let cell_index = (y as usize) * (width as usize) + x as usize;
        if let Some(first) = anchors[cell_index] {
            return Err(DecorError::SecondAnchor { index, first, x, y });
        }
        anchors[cell_index] = Some(index);
        let decal = instance(index, placement, layer)?;
        if layout.decals.len() == MAX_DECALS_PER_MAP {
            return Err(DecorError::TooManyDecals {
                count: decal_count(file, theme),
            });
        }
        let slot = u16::try_from(layout.decals.len() + 1).unwrap_or(u16::MAX);
        add_to_cells(&mut layout, index, &decal, slot)?;
        layout.decals.push(decal);
    }
    Ok(layout)
}

/// The number of the file's placements whose look is a decal of `theme`.
fn decal_count(file: &DecorFile, theme: &DoodadTheme) -> usize {
    file.placements
        .iter()
        .filter(|p| {
            theme
                .look(&p.look)
                .is_some_and(|look| matches!(look.kind, LookKind::Decal { .. }))
        })
        .count()
}

/// Validates every placement of `file` for the map `site`, drawn with the doodad theme `theme`
/// whose slug is `theme_slug`: the decals as [`resolve_decals`] and the sprites as
/// [`resolve_sprites`] (D-9). The one validation the loader, the editor, the scatter and the
/// tests share.
///
/// # Errors
/// The first [`DecorError`] of either, the decals' first.
pub fn validate(
    file: &DecorFile,
    theme_slug: &str,
    theme: &DoodadTheme,
    site: &DecorSite,
) -> Result<DecorLayout, DecorError> {
    Ok(DecorLayout {
        decals: resolve_decals(file, theme_slug, theme, site)?,
        sprites: resolve_sprites(file, theme_slug, theme, site)?,
    })
}

/// Validates the sprite placements of `file` for the map `site` and turns them into
/// presentation instances (D-9, D-10). The rules, in order per placement: the look exists; the
/// anchor lies inside the map on a cell whose terrain kind the look allows; its scaled radius is
/// in `(0, SPRITE_MAX_RADIUS_UNITS]`; a `Tall` look stands only on a cell that is not ground
/// pathable or blocks sight; a `Small` or `GroundCover` look keeps the clearances of
/// [`DecorSite::keep_out_at`]; and the map holds at most [`MAX_SPRITES_PER_MAP`] sprites.
///
/// # Errors
/// The first [`DecorError`] of those rules, in file order.
pub fn resolve_sprites(
    file: &DecorFile,
    theme_slug: &str,
    theme: &DoodadTheme,
    site: &DecorSite,
) -> Result<SpriteLayout, DecorError> {
    check_theme(file, theme_slug)?;
    let layers = theme.sprite_layers();
    let mut layout = SpriteLayout::default();
    for (index, placement) in file.placements.iter().enumerate() {
        if theme.look(&placement.look).is_none() {
            return Err(DecorError::UnknownLook {
                index,
                look: placement.look.clone(),
            });
        }
        // A decal placement is [`resolve_decals`]'s.
        let Some(layer) = layers
            .iter()
            .find(|layer| layer.look.slug == placement.look)
        else {
            continue;
        };
        let sprite = check_sprite(index, placement, layer, site)?;
        if layout.sprites.len() == MAX_SPRITES_PER_MAP {
            return Err(DecorError::TooManySprites {
                count: file
                    .placements
                    .iter()
                    .filter(|p| layers.iter().any(|l| l.look.slug == p.look))
                    .count(),
            });
        }
        layout.sprites.push(sprite);
    }
    Ok(layout)
}

/// Checks one sprite placement against every per-placement rule of [`resolve_sprites`] and
/// returns its instance.
///
/// # Errors
/// The first rule it breaks.
pub fn check_sprite(
    index: usize,
    placement: &Placement,
    layer: &super::SpriteLayer<'_>,
    site: &DecorSite,
) -> Result<SpriteInstance, DecorError> {
    let (x, y) = anchor_cell(index, placement, site)?;
    check_surface(index, placement, layer.look, site, (x, y))?;
    let sprite = sprite_instance(placement, layer);
    if !(sprite.radius > 0.0 && sprite.radius <= SPRITE_MAX_RADIUS_UNITS) {
        return Err(DecorError::SpriteScale {
            index,
            look: placement.look.clone(),
            scale_pct: placement.scale_pct,
            radius: sprite.radius,
        });
    }
    if layer.class == SpriteClass::Tall {
        let open = site
            .cell(x, y)
            .is_some_and(|cell| cell.ground_pathable && !cell.los_blocker);
        if open {
            return Err(DecorError::TallOnOpenGround {
                index,
                look: placement.look.clone(),
                x,
                y,
            });
        }
    } else if let Some(keep_out) = site.keep_out_at(placement.x_64ths, placement.z_64ths) {
        return Err(DecorError::KeepOut {
            index,
            look: placement.look.clone(),
            what: keep_out.kind,
        });
    }
    Ok(sprite)
}

/// The presentation instance of a sprite placement (its scale is checked by the caller).
#[expect(
    clippy::cast_precision_loss,
    reason = "sidecar integers (1/64 unit, degrees, percent) and a 1001-step hash are far inside f32's exact range"
)]
fn sprite_instance(placement: &Placement, layer: &super::SpriteLayer<'_>) -> SpriteInstance {
    let scale = f32::from(placement.scale_pct) / 100.0;
    let steps = POSITION_STEPS_PER_UNIT as f32;
    let yaw = i32::from(placement.yaw_deg).rem_euclid(360);
    // A fixed integer hash of the anchor (FNV-1a over its eight bytes): the same jitter on
    // every host and every load.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in placement
        .x_64ths
        .to_le_bytes()
        .into_iter()
        .chain(placement.z_64ths.to_le_bytes())
    {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    let unit = (hash % 2001) as f32 / 1000.0 - 1.0;
    SpriteInstance {
        layer: layer.layer,
        class: layer.class,
        anchor: [
            placement.x_64ths as f32 / steps,
            placement.z_64ths as f32 / steps,
        ],
        height: layer.height_units * scale,
        radius: layer.look.footprint_units * scale,
        sway: layer.sway,
        tint: 1.0 + layer.look.tint_jitter * unit,
        mirror: yaw >= 180,
        phase: (yaw as f32).to_radians(),
    }
}

/// Refuses a sidecar of another theme than the map's.
fn check_theme(file: &DecorFile, theme_slug: &str) -> Result<(), DecorError> {
    if file.theme == theme_slug {
        return Ok(());
    }
    Err(DecorError::Theme {
        found: file.theme.clone(),
        expected: theme_slug.to_string(),
    })
}

/// The cell holding a placement's anchor.
fn anchor_cell(
    index: usize,
    placement: &Placement,
    map: &DecorSite,
) -> Result<(u32, u32), DecorError> {
    map.cell_of(placement.x_64ths, placement.z_64ths)
        .ok_or_else(|| DecorError::OutsideMap {
            index,
            look: placement.look.clone(),
            x_64ths: placement.x_64ths,
            z_64ths: placement.z_64ths,
        })
}

/// Refuses an anchor cell whose terrain kind the look may not lie on.
fn check_surface(
    index: usize,
    placement: &Placement,
    look: &super::DoodadLook,
    map: &DecorSite,
    (x, y): (u32, u32),
) -> Result<(), DecorError> {
    let kind = map.cell(x, y).map_or(TerrainKind::Abyss, |cell| cell.kind);
    if look.surfaces.contains(surface_letter(kind)) {
        return Ok(());
    }
    Err(DecorError::Surface {
        index,
        look: placement.look.clone(),
        x,
        y,
        kind,
        surfaces: look.surfaces.clone(),
    })
}

/// The map format's letter of a terrain kind.
#[must_use]
pub const fn surface_letter(kind: TerrainKind) -> char {
    match kind {
        TerrainKind::Grass => 'G',
        TerrainKind::MetalPlate => 'M',
        TerrainKind::Dirt => 'D',
        TerrainKind::Abyss => 'A',
    }
}

/// The presentation instance of a placement, refusing a scale out of range.
#[expect(
    clippy::cast_precision_loss,
    reason = "sidecar integers (1/64 unit, degrees, percent) are far inside f32's exact range"
)]
fn instance(
    index: usize,
    placement: &Placement,
    layer: &super::DecalLayer<'_>,
) -> Result<DecalInstance, DecorError> {
    let side = layer.look.footprint_units * f32::from(placement.scale_pct) / 100.0;
    if !(side > 0.0 && side <= DECAL_MAX_SIDE_UNITS) {
        return Err(DecorError::Scale {
            index,
            look: placement.look.clone(),
            scale_pct: placement.scale_pct,
            side,
        });
    }
    let steps = POSITION_STEPS_PER_UNIT as f32;
    Ok(DecalInstance {
        layer: layer.layer,
        centre: [
            placement.x_64ths as f32 / steps,
            placement.z_64ths as f32 / steps,
        ],
        yaw_rad: f32::from(placement.yaw_deg).to_radians(),
        side,
        opacity: layer.opacity,
        roughness: layer.roughness,
    })
}

/// Adds slot value `slot` to every cell the decal's bounds overlap, refusing a full cell.
#[expect(
    clippy::cast_possible_truncation,
    reason = "cell coordinates of a map stay far inside the range of i64"
)]
fn add_to_cells(
    layout: &mut DecalLayout,
    index: usize,
    decal: &DecalInstance,
    slot: u16,
) -> Result<(), DecorError> {
    let r = decal.half_extent();
    // The cells `lo..=hi` along one axis, clamped into `0..size` (an empty range when the
    // bounds lie wholly outside).
    let span = |centre: f32, size: u32| {
        let lo = u32::try_from(((centre - r).floor() as i64).max(0)).unwrap_or(u32::MAX);
        let hi = u32::try_from((centre + r).ceil() as i64 - 1).map_or(0, |hi| hi.min(size - 1));
        (lo, hi)
    };
    let (x0, x1) = span(decal.centre[0], layout.width);
    let (y0, y1) = span(decal.centre[1], layout.height);
    for y in y0..=y1 {
        for x in x0..=x1 {
            // Both coordinates are clamped into the map above.
            let cell = (y as usize) * (layout.width as usize) + x as usize;
            let slots = &mut layout.cells[cell];
            let free = slots
                .iter_mut()
                .find(|s| **s == 0)
                .ok_or(DecorError::CellFull { index, x, y })?;
            *free = slot;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "test fixtures are small and a failed invariant should fail the test"
)]
mod tests {
    use super::super::site::SiteCell;
    use super::super::{DoodadLook, DoodadTheme, LookKind};
    use super::*;
    use crate::terrain_theme::SourceOrigin;

    fn look(slug: &str, side: f32, surfaces: &str) -> DoodadLook {
        DoodadLook {
            slug: slug.to_string(),
            kind: LookKind::Decal {
                opacity: 0.75,
                roughness: 0.5,
                normal_strength: 1.0,
            },
            surfaces: surfaces.to_string(),
            footprint_units: side,
            prompt: "p".to_string(),
            origin: SourceOrigin {
                ledger_request: "r/1".to_string(),
                media_path: "raw/x/1.png".to_string(),
                media_commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
            },
            tint_jitter: 0.0,
        }
    }

    fn theme() -> DoodadTheme {
        DoodadTheme {
            atlas_dir: "textures/doodads/t".to_string(),
            looks: vec![look("small", 0.5, "GD"), look("big", 2.0, "GD")],
            scatter_rules: std::collections::BTreeMap::new(),
        }
    }

    fn grass() -> SiteCell {
        SiteCell {
            kind: TerrainKind::Grass,
            ground_pathable: true,
            los_blocker: false,
            ramp: false,
        }
    }

    /// An open grass site of `size`² cells.
    fn grass_site(size: u32) -> DecorSite {
        DecorSite::from_cells(size, size, vec![grass(); (size * size) as usize])
            .expect("invariant: size² cells")
    }

    /// An 8×8 grass map whose column 7 is abyss.
    fn map() -> DecorSite {
        let mut cells = vec![grass(); 64];
        for y in 0..8 {
            cells[y * 8 + 7].kind = TerrainKind::Abyss;
        }
        DecorSite::from_cells(8, 8, cells).expect("invariant: 64 cells")
    }

    fn place(look: &str, x: f32, z: f32, yaw: i16, scale: u16) -> Placement {
        Placement {
            look: look.to_string(),
            x_64ths: (x * 64.0).round() as i32,
            z_64ths: (z * 64.0).round() as i32,
            yaw_deg: yaw,
            scale_pct: scale,
            locked: false,
        }
    }

    fn file(placements: Vec<Placement>) -> DecorFile {
        DecorFile {
            format_version: DECOR_FORMAT_VERSION,
            theme: "t".to_string(),
            scatter: None,
            placements,
        }
    }

    fn resolve(placements: Vec<Placement>) -> Result<DecalLayout, DecorError> {
        resolve_decals(&file(placements), "t", &theme(), &map())
    }

    fn cell(layout: &DecalLayout, x: usize, y: usize) -> [u16; 4] {
        layout.cells[y * layout.width as usize + x]
    }

    #[test]
    fn a_small_decal_reaches_only_its_cell() {
        let layout = resolve(vec![place("small", 2.5, 3.5, 0, 100)]).expect("invariant: valid");
        assert_eq!(layout.decals.len(), 1);
        assert_eq!(cell(&layout, 2, 3), [1, 0, 0, 0]);
        let touched = layout.cells.iter().filter(|c| c[0] != 0).count();
        assert_eq!(touched, 1);
    }

    #[test]
    fn a_rotated_decal_lists_every_cell_of_its_bounds_in_file_order() {
        // A 2-unit square at 45° reaches sqrt(2) from its centre: cells 1..=4 on both axes
        // around (3.0, 3.0), minus none: a 4x4 block.
        let layout = resolve(vec![
            place("small", 2.5, 2.5, 0, 100),
            place("big", 3.0, 3.0, 45, 100),
        ])
        .expect("invariant: valid");
        let reached: Vec<(usize, usize)> = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|&(x, y)| cell(&layout, x, y).contains(&2))
            .collect();
        let expected: Vec<(usize, usize)> =
            (1..5).flat_map(|y| (1..5).map(move |x| (x, y))).collect();
        assert_eq!(reached, expected);
        assert_eq!(cell(&layout, 2, 2), [1, 2, 0, 0]);
    }

    #[test]
    fn the_bounds_cover_every_point_of_the_square() {
        let layout = resolve(vec![place("big", 3.3, 4.1, 30, 90)]).expect("invariant: valid");
        let decal = layout.decals[0];
        for i in 0..200 {
            for j in 0..200 {
                let (x, z) = (i as f32 * 0.04, j as f32 * 0.04);
                let [u, v] = decal.square_uv(x, z);
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                    let c = cell(&layout, x.floor() as usize, z.floor() as usize);
                    assert!(
                        c.contains(&1),
                        "({x}, {z}) is in the square but its cell lacks it"
                    );
                }
            }
        }
    }

    #[test]
    fn square_uv_is_centred_and_rotates_counter_clockwise() {
        let layout = resolve(vec![place("big", 4.0, 4.0, 90, 100)]).expect("invariant: valid");
        let decal = layout.decals[0];
        let [u, v] = decal.square_uv(4.0, 4.0);
        assert!((u - 0.5).abs() < 1e-6 && (v - 0.5).abs() < 1e-6);
        // At 90°, the square's u axis points along world +z.
        let [u, v] = decal.square_uv(4.0, 4.5);
        assert!((u - 0.75).abs() < 1e-5 && (v - 0.5).abs() < 1e-5, "{u} {v}");
    }

    #[test]
    fn every_rule_refuses_its_case() {
        let theme_err = resolve_decals(
            &DecorFile {
                theme: "x".into(),
                ..file(vec![])
            },
            "t",
            &theme(),
            &map(),
        );
        assert!(matches!(theme_err, Err(DecorError::Theme { .. })));
        assert!(matches!(
            resolve(vec![place("nope", 1.5, 1.5, 0, 100)]),
            Err(DecorError::UnknownLook { index: 0, .. })
        ));
        assert!(matches!(
            resolve(vec![place("small", -0.5, 1.5, 0, 100)]),
            Err(DecorError::OutsideMap { .. })
        ));
        assert!(matches!(
            resolve(vec![place("small", 1.5, 8.0, 0, 100)]),
            Err(DecorError::OutsideMap { .. })
        ));
        assert!(matches!(
            resolve(vec![place("small", 7.5, 1.5, 0, 100)]),
            Err(DecorError::Surface { x: 7, y: 1, .. })
        ));
        assert!(matches!(
            resolve(vec![
                place("small", 1.2, 1.2, 0, 100),
                place("small", 1.8, 1.8, 0, 100)
            ]),
            Err(DecorError::SecondAnchor {
                index: 1,
                first: 0,
                x: 1,
                y: 1
            })
        ));
        assert!(matches!(
            resolve(vec![place("big", 3.5, 3.5, 0, 101)]),
            Err(DecorError::Scale { .. })
        ));
        assert!(matches!(
            resolve(vec![place("big", 3.5, 3.5, 0, 0)]),
            Err(DecorError::Scale { .. })
        ));
        let crowd = vec![
            place("big", 2.9, 2.9, 0, 100),
            place("big", 3.1, 2.9, 0, 100),
            place("big", 2.9, 3.1, 0, 100),
            place("big", 4.1, 4.1, 0, 100),
            place("small", 3.5, 3.5, 0, 100),
        ];
        assert!(matches!(
            resolve(crowd),
            Err(DecorError::CellFull {
                index: 4,
                x: 3,
                y: 3
            })
        ));
    }

    #[test]
    fn more_decals_than_the_limit_are_refused() {
        let map = grass_site(64);
        let placements: Vec<Placement> = (0..=MAX_DECALS_PER_MAP)
            .map(|i| {
                place(
                    "small",
                    (i % 64) as f32 + 0.5,
                    (i / 64) as f32 + 0.5,
                    0,
                    100,
                )
            })
            .collect();
        let result = resolve_decals(&file(placements), "t", &theme(), &map);
        assert!(
            matches!(result, Err(DecorError::TooManyDecals { count }) if count == MAX_DECALS_PER_MAP + 1)
        );
    }

    #[test]
    fn the_sidecar_round_trips_and_is_named_after_the_map() {
        let f = file(vec![place("small", 1.5, 2.25, -30, 80)]);
        let text = f.to_ron().expect("invariant: serialisable");
        let dir = tempfile::tempdir().expect("invariant: temp dir");
        let map_path = dir.path().join("arena.scmap.ron");
        let side = sidecar_path(&map_path).expect("invariant: a map file name");
        assert_eq!(
            side.file_name().and_then(|n| n.to_str()),
            Some("arena.decor.ron")
        );
        assert!(load_sidecar(&map_path)
            .expect("invariant: no file is fine")
            .is_none());
        std::fs::write(&side, &text).expect("invariant: temp dir is writable");
        let back = load_sidecar(&map_path)
            .expect("invariant: valid")
            .expect("invariant: present");
        assert_eq!(back, f);
        assert_eq!(back.to_ron().expect("invariant: serialisable"), text);
        assert!(sidecar_path(Path::new("x.ron")).is_none());
        std::fs::write(
            &side,
            text.replace("format_version: 1", "format_version: 2"),
        )
        .expect("invariant: temp dir is writable");
        assert!(matches!(
            load_sidecar(&map_path),
            Err(DecorError::FormatVersion { found: 2 })
        ));
    }

    fn sprite(slug: &str, class: SpriteClass, height: f32, radius: f32) -> DoodadLook {
        DoodadLook {
            kind: LookKind::Sprite {
                class,
                height_units: height,
                sway: 0.05,
            },
            tint_jitter: 0.1,
            ..look(slug, radius, "GD")
        }
    }

    fn sprite_theme() -> DoodadTheme {
        DoodadTheme {
            looks: vec![
                look("small", 0.5, "GD"),
                sprite("tree", SpriteClass::Tall, 2.5, 1.0),
                sprite("rock", SpriteClass::Small, 0.4, 0.5),
                sprite("pebble", SpriteClass::GroundCover, 0.1, 0.3),
            ],
            ..theme()
        }
    }

    /// The 8×8 map of [`map`] with cell (2, 2) unwalkable, (4, 2) sight-blocking, (2, 6) a ramp
    /// and a watchtower at (6, 6).
    fn sprite_site() -> DecorSite {
        let mut cells = vec![grass(); 64];
        for y in 0..8 {
            cells[y * 8 + 7].kind = TerrainKind::Abyss;
        }
        cells[2 * 8 + 2].ground_pathable = false;
        cells[2 * 8 + 4].los_blocker = true;
        cells[6 * 8 + 2].ramp = true;
        let mut site = DecorSite::from_cells(8, 8, cells).expect("invariant: 64 cells");
        site.add_keep_out(super::super::site::KeepOut::around_cells(
            KeepOutKind::Watchtower,
            (6, 6),
            (1, 1),
        ));
        site
    }

    fn sprites(placements: Vec<Placement>) -> Result<SpriteLayout, DecorError> {
        resolve_sprites(&file(placements), "t", &sprite_theme(), &sprite_site())
    }

    #[test]
    fn sprites_resolve_with_their_class_size_and_a_stable_tint() {
        let layout = sprites(vec![
            place("tree", 2.5, 2.5, 200, 120),
            place("small", 4.5, 4.5, 0, 100),
            place("rock", 3.5, 4.5, 10, 100),
        ])
        .expect("invariant: valid");
        assert_eq!(layout.sprites.len(), 2, "the decal is not a sprite");
        let tree = layout.sprites[0];
        assert_eq!((tree.layer, tree.class), (0, SpriteClass::Tall));
        assert!((tree.height - 3.0).abs() < 1e-6 && (tree.radius - 1.2).abs() < 1e-6);
        assert!(tree.mirror && !layout.sprites[1].mirror);
        assert!((0.9..=1.1).contains(&tree.tint));
        assert_eq!(layout.sprites[1].layer, 1);
        let again = sprites(vec![place("tree", 2.5, 2.5, 20, 100)]).expect("invariant: valid");
        assert!(
            (again.sprites[0].tint - tree.tint).abs() < 1e-6,
            "tint is a hash of the anchor"
        );
        // The decal resolver skips the sprites.
        let decals = resolve_decals(
            &file(vec![
                place("tree", 2.5, 2.5, 0, 100),
                place("small", 4.5, 4.5, 0, 100),
            ]),
            "t",
            &sprite_theme(),
            &sprite_site(),
        )
        .expect("invariant: valid");
        assert_eq!(decals.decals.len(), 1);
    }

    #[test]
    fn every_sprite_rule_refuses_its_case() {
        assert!(matches!(
            sprites(vec![place("tree", 3.5, 3.5, 0, 100)]),
            Err(DecorError::TallOnOpenGround { x: 3, y: 3, .. })
        ));
        sprites(vec![place("tree", 4.5, 2.5, 0, 100)]).expect("a sight-blocking cell takes a tree");
        assert!(matches!(
            sprites(vec![place("rock", 2.5, 5.2, 0, 100)]),
            Err(DecorError::KeepOut {
                what: KeepOutKind::Ramp,
                ..
            })
        ));
        assert!(matches!(
            sprites(vec![place("pebble", 5.5, 5.5, 0, 100)]),
            Err(DecorError::KeepOut {
                what: KeepOutKind::Watchtower,
                ..
            })
        ));
        assert!(matches!(
            sprites(vec![place("rock", 7.5, 1.5, 0, 100)]),
            Err(DecorError::Surface { .. })
        ));
        assert!(matches!(
            sprites(vec![place("rock", 1.5, 1.5, 0, 0)]),
            Err(DecorError::SpriteScale { .. })
        ));
        assert!(matches!(
            sprites(vec![place("tree", 2.5, 2.5, 0, 400)]),
            Err(DecorError::SpriteScale { .. })
        ));
        assert!(matches!(
            sprites(vec![place("nope", 1.5, 1.5, 0, 100)]),
            Err(DecorError::UnknownLook { .. })
        ));
        assert!(matches!(
            sprites(vec![place("rock", 1.5, -0.1, 0, 100)]),
            Err(DecorError::OutsideMap { .. })
        ));
    }

    #[test]
    fn more_sprites_than_the_limit_are_refused() {
        let site = grass_site(64);
        let placements: Vec<Placement> = (0..=MAX_SPRITES_PER_MAP)
            .map(|i| {
                place(
                    "pebble",
                    (i % 60) as f32 + 0.5,
                    (i / 60) as f32 + 0.5,
                    0,
                    100,
                )
            })
            .collect();
        let result = resolve_sprites(&file(placements), "t", &sprite_theme(), &site);
        assert!(
            matches!(result, Err(DecorError::TooManySprites { count }) if count == MAX_SPRITES_PER_MAP + 1)
        );
    }
}
