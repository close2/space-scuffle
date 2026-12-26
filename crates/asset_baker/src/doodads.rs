//! The doodad catalog: the looks a terrain theme may decorate a map with (plan
//! `docs/plans/2026-12-16-map-look.md` D-8), and its two companions, the map's decoration
//! sidecar ([`decor`], D-9) and the decal atlas bake ([`decal_bake`], D-7).
//!
//! # Responsibility
//! - **Format.** [`DoodadCatalog`] is `assets/catalog/doodads.ron`: per theme slug a
//!   [`DoodadTheme`] (the baked atlas directory and its looks). Each [`DoodadLook`] is data:
//!   its slug, its [`LookKind`] (a terrain decal or a billboarded sprite of a [`SpriteClass`]),
//!   the terrain kinds it may lie on, its size, its prompt and where its generated source came
//!   from ([`SourceOrigin`]). A theme may also name scatter rule sets ([`ScatterRules`]).
//! - **Validation.** [`DoodadCatalog::validate`] refuses a catalog the renderer could not draw
//!   faithfully: duplicate or malformed slugs, surfaces outside `G`, `M` and `D`, a decal wider
//!   than [`DECAL_MAX_SIDE_UNITS`] or glossy, other material numbers out of range, a
//!   sprite taller than its class allows, a missing prompt, a malformed origin or a scatter rule
//!   set out of range.
//! - **Layout of the baked files.** [`DoodadTheme::decal_layers`] numbers the decal looks in
//!   catalog order; that number is the look's layer in the client's decal texture arrays, and
//!   [`DoodadTheme::decal_paths`] names its two baked files. [`DoodadTheme::sprite_layers`] and
//!   [`DoodadTheme::sprite_path`] do the same for the sprite array.
//!
//! # How it fits
//! No Rust code names a look: slugs are data, so adding, removing or retuning a look needs no
//! recompilation (charter §3.3). `asset_baker bake-decals` bakes the decal looks' sources from
//! a media-repository checkout (Q0245's default: the sources live only in the media
//! repository); the client loads the baked layers and resolves a map's sidecar through
//! [`decor::resolve_decals`]. The simulation never reads this module or its files (D-9).
//!
//! # Invariants
//! - Every path in the catalog is relative and stays inside the asset bundle or the media
//!   repository it names.
//! - A theme's decal layer numbers are dense, start at 0 and follow catalog order; so are its
//!   sprite layer numbers, counted separately.

pub mod decal_bake;
pub mod decor;
pub mod scatter;
pub mod site;
pub mod sprite_bake;

use crate::terrain_theme::SourceOrigin;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The doodad catalog's path relative to the asset root.
pub const DOODAD_CATALOG_FILE: &str = "catalog/doodads.ron";

/// The largest side of a decal's square, in world units (one cell is one unit), after its
/// placement's scale (D-7: a decal covers at most 2×2 cells).
pub const DECAL_MAX_SIDE_UNITS: f32 = 2.0;

/// The least perceptual roughness of a decal. A glossier one mirrors the sun into the camera from
/// some places: at 0.25 a dark oil stain was a white splat there, the brightest thing on the
/// ground, and dark again a few steps on (playtest 10, T4). A mark must stay quieter than units.
pub const DECAL_MIN_ROUGHNESS: f32 = 0.5;

/// The terrain-kind letters a look may name in `surfaces`, as in the map format's terrain rows
/// (`G` grass, `M` metal plate, `D` dirt). The abyss (`A`) is never a surface.
pub const SURFACE_LETTERS: &str = "GMD";

/// The largest visual radius of a sprite look, in world units, after its placement's scale.
pub const SPRITE_MAX_RADIUS_UNITS: f32 = 3.0;

/// The tallest sprite look, in world units, at a scale of 100 %.
pub const SPRITE_MAX_HEIGHT_UNITS: f32 = 6.0;

/// The largest foliage sway, as a share of the sprite's height (D-10).
pub const SPRITE_MAX_SWAY: f32 = 0.2;

/// The largest per-placement brightness jitter of a look, as a share of its albedo.
pub const MAX_TINT_JITTER: f32 = 0.3;

/// Why the doodad catalog could not be used.
#[derive(Debug, thiserror::Error)]
pub enum DoodadError {
    /// A file could not be read or written.
    #[error("cannot access {path:?}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A RON file did not parse or could not be written.
    #[error("{path:?} is not valid RON: {message}")]
    Ron {
        /// The file.
        path: PathBuf,
        /// The parser's message.
        message: String,
    },
    /// The catalog parsed but breaks a rule of D-7 or D-8.
    #[error("doodad catalog: theme '{theme}': {reason}")]
    Invalid {
        /// The theme the problem is in.
        theme: String,
        /// What is wrong.
        reason: String,
    },
    /// The catalog has no theme of this slug.
    #[error("doodad catalog: no theme '{0}'")]
    UnknownTheme(String),
    /// An image could not be decoded or encoded.
    #[error("image {path:?}: {message}")]
    Image {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// A decal source cannot be baked: its size or its media commit is not what the bake needs.
    #[error("decal '{look}': {reason}")]
    Source {
        /// The look.
        look: String,
        /// What is wrong.
        reason: String,
    },
}

/// `assets/catalog/doodads.ron`: the decoration looks of every terrain theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoodadCatalog {
    /// Per terrain theme slug (as in `terrain_themes.ron`), its looks.
    pub themes: BTreeMap<String, DoodadTheme>,
}

/// The decoration looks of one terrain theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoodadTheme {
    /// Directory of the theme's baked atlases, relative to the asset root (e.g.
    /// `"textures/doodads/orbital_foundry"`).
    pub atlas_dir: String,
    /// The looks, in catalog order.
    pub looks: Vec<DoodadLook>,
    /// Named scatter rule sets ([`ScatterRules`]); a sidecar's `scatter.rules` names one.
    #[serde(default)]
    pub scatter_rules: BTreeMap<String, ScatterRules>,
}

/// One decoration look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoodadLook {
    /// The look's name: lowercase ASCII letters, digits and `_`, unique in its theme.
    pub slug: String,
    /// What the look is and how it is drawn.
    pub kind: LookKind,
    /// The terrain-kind letters ([`SURFACE_LETTERS`]) whose cells the look may be anchored on.
    pub surfaces: String,
    /// The look's size at a placement scale of 100 %, in world units: for a decal, the side of
    /// its square.
    pub footprint_units: f32,
    /// The subject prompt the source image was generated from (data, D-11).
    pub prompt: String,
    /// Where the generated source came from: the ledger request and its path and commit in the
    /// media repository, from which the bake reads it (Q0245 default (a)).
    pub origin: SourceOrigin,
    /// For a sprite, the largest brightness change a placement may get, as a share of the
    /// albedo, `[0, MAX_TINT_JITTER]`; a placement's own share is a hash of its position.
    /// Decals ignore it.
    #[serde(default)]
    pub tint_jitter: f32,
}

/// What a look is and how it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum LookKind {
    /// A terrain decal, drawn inside the terrain shader before lighting (D-7).
    Decal {
        /// How strongly the decal's albedo replaces the ground's where its alpha is 1, `[0, 1]`.
        opacity: f32,
        /// The perceptual roughness the ground moves toward under the decal,
        /// `[DECAL_MIN_ROUGHNESS, 1]` ([`DECAL_MIN_ROUGHNESS`]).
        roughness: f32,
        /// Strength of the normal derived from the decal's luminance at bake time, `[0, 8]`
        /// (the scale of [`crate::derive_normal`]).
        normal_strength: f32,
    },
    /// A billboarded, alpha-tested sprite standing on the ground (D-10).
    Sprite {
        /// Its presentation class, which bounds its height and decides where it may stand
        /// (D-8, D-9).
        class: SpriteClass,
        /// The height of the drawn object (its matte's covered rows) at a scale of 100 %, in
        /// world units.
        height_units: f32,
        /// How far the top bends in the wind, as a share of the height, `[0, SPRITE_MAX_SWAY]`.
        sway: f32,
    },
}

/// The presentation class of a sprite look: a closed set of sizes, not identities (D-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SpriteClass {
    /// Flat litter at most [`SpriteClass::max_height_units`] tall: pebbles, low flowers.
    GroundCover,
    /// Tufts, small rocks and shrubs.
    Small,
    /// Trees, pillars and ruins: they may hide a unit, so they stand only where units cannot
    /// walk or cannot see through (D-9, Q0233).
    Tall,
}

impl SpriteClass {
    /// Every class, in scatter order (the tallest first, so the rarer large looks claim their
    /// space before the small ones fill in).
    pub const ALL: [Self; 3] = [Self::Tall, Self::Small, Self::GroundCover];

    /// The tallest a look of the class may be at 100 % scale, in world units (D-8).
    #[must_use]
    pub const fn max_height_units(self) -> f32 {
        match self {
            Self::GroundCover => 0.15,
            Self::Small => 0.45,
            Self::Tall => SPRITE_MAX_HEIGHT_UNITS,
        }
    }
}

/// One sprite look of a theme with its layer in the sprite texture array.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteLayer<'a> {
    /// Layer index in the sprite array: the look's place among the theme's sprites.
    pub layer: u32,
    /// The look.
    pub look: &'a DoodadLook,
    /// Its class.
    pub class: SpriteClass,
    /// See [`LookKind::Sprite::height_units`].
    pub height_units: f32,
    /// See [`LookKind::Sprite::sway`].
    pub sway: f32,
}

/// A named scatter rule set of a theme: how densely [`scatter`] fills the map per class, and
/// the range of scales it draws (D-9). Densities are placements per 100 cells on which at
/// least one look of the class may stand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterRules {
    /// `Tall` sprites per 100 eligible cells.
    pub tall_per_100_cells: f32,
    /// `Small` sprites per 100 eligible cells.
    pub small_per_100_cells: f32,
    /// `GroundCover` sprites per 100 eligible cells.
    pub ground_cover_per_100_cells: f32,
    /// Decals per 100 eligible cells.
    pub decals_per_100_cells: f32,
    /// The smallest and largest scale drawn, in percent, both inclusive.
    pub scale_pct: (u16, u16),
}

impl ScatterRules {
    /// The density of sprite class `class`, per 100 eligible cells.
    #[must_use]
    pub const fn sprite_density(&self, class: SpriteClass) -> f32 {
        match class {
            SpriteClass::Tall => self.tall_per_100_cells,
            SpriteClass::Small => self.small_per_100_cells,
            SpriteClass::GroundCover => self.ground_cover_per_100_cells,
        }
    }

    /// The first rule the set breaks.
    fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("tall_per_100_cells", self.tall_per_100_cells),
            ("small_per_100_cells", self.small_per_100_cells),
            (
                "ground_cover_per_100_cells",
                self.ground_cover_per_100_cells,
            ),
            ("decals_per_100_cells", self.decals_per_100_cells),
        ] {
            if !(0.0..=100.0).contains(&value) {
                return Err(format!("{name} {value} is not in [0, 100]"));
            }
        }
        let (lo, hi) = self.scale_pct;
        if lo == 0 || lo > hi || hi > 400 {
            return Err(format!(
                "scale_pct ({lo}, {hi}) is not an ordered range inside [1, 400]"
            ));
        }
        Ok(())
    }
}

/// One decal look of a theme with its layer in the decal texture arrays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalLayer<'a> {
    /// Layer index in the decal arrays: the look's place among the theme's decals.
    pub layer: u32,
    /// The look.
    pub look: &'a DoodadLook,
    /// Its decal parameters.
    pub opacity: f32,
    /// See [`LookKind::Decal::roughness`].
    pub roughness: f32,
    /// See [`LookKind::Decal::normal_strength`].
    pub normal_strength: f32,
}

/// The two baked files of a decal look, relative to the asset root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecalPaths {
    /// sRGB albedo with straight alpha.
    pub albedo: PathBuf,
    /// Tangent-space normal (`+Y` up, as the terrain's), alpha 255.
    pub normal: PathBuf,
}

impl DoodadCatalog {
    /// Parses and validates the catalog file at `path`.
    ///
    /// # Errors
    /// [`DoodadError::Io`], [`DoodadError::Ron`] or the first problem of
    /// [`DoodadCatalog::validate`].
    pub fn load(path: &Path) -> Result<Self, DoodadError> {
        let text = std::fs::read_to_string(path).map_err(|source| DoodadError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let catalog: Self = ron::from_str(&text).map_err(|err| DoodadError::Ron {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Loads `<assets_dir>/catalog/doodads.ron`.
    ///
    /// # Errors
    /// As [`DoodadCatalog::load`].
    pub fn load_from_assets(assets_dir: &Path) -> Result<Self, DoodadError> {
        Self::load(&assets_dir.join(DOODAD_CATALOG_FILE))
    }

    /// The theme of slug `theme`.
    ///
    /// # Errors
    /// [`DoodadError::UnknownTheme`].
    pub fn theme(&self, theme: &str) -> Result<&DoodadTheme, DoodadError> {
        self.themes
            .get(theme)
            .ok_or_else(|| DoodadError::UnknownTheme(theme.to_string()))
    }

    /// Checks every theme against the rules of D-7 and D-8.
    ///
    /// # Errors
    /// [`DoodadError::Invalid`] naming the first problem found.
    pub fn validate(&self) -> Result<(), DoodadError> {
        for (slug, theme) in &self.themes {
            theme.validate().map_err(|reason| DoodadError::Invalid {
                theme: slug.clone(),
                reason,
            })?;
        }
        Ok(())
    }
}

impl DoodadTheme {
    /// The theme's decal looks in catalog order, each with its layer.
    #[must_use]
    pub fn decal_layers(&self) -> Vec<DecalLayer<'_>> {
        let mut layers = Vec::new();
        for look in &self.looks {
            let LookKind::Decal {
                opacity,
                roughness,
                normal_strength,
            } = look.kind
            else {
                continue;
            };
            layers.push(DecalLayer {
                layer: u32::try_from(layers.len()).unwrap_or(u32::MAX),
                look,
                opacity,
                roughness,
                normal_strength,
            });
        }
        layers
    }

    /// The theme's sprite looks in catalog order, each with its layer.
    #[must_use]
    pub fn sprite_layers(&self) -> Vec<SpriteLayer<'_>> {
        let mut layers = Vec::new();
        for look in &self.looks {
            let LookKind::Sprite {
                class,
                height_units,
                sway,
            } = look.kind
            else {
                continue;
            };
            layers.push(SpriteLayer {
                layer: u32::try_from(layers.len()).unwrap_or(u32::MAX),
                look,
                class,
                height_units,
                sway,
            });
        }
        layers
    }

    /// The baked file of sprite look `slug`: `<atlas_dir>/sprites/<slug>.png`.
    #[must_use]
    pub fn sprite_path(&self, slug: &str) -> PathBuf {
        Path::new(&self.atlas_dir)
            .join("sprites")
            .join(format!("{slug}.png"))
    }

    /// The sprite provenance record's path, `<atlas_dir>/sprites.provenance.ron`.
    #[must_use]
    pub fn sprite_provenance_path(&self) -> PathBuf {
        Path::new(&self.atlas_dir).join("sprites.provenance.ron")
    }

    /// The scatter rule set `name`, if the theme has one.
    #[must_use]
    pub fn rules(&self, name: &str) -> Option<&ScatterRules> {
        self.scatter_rules.get(name)
    }

    /// The look of slug `slug`, if the theme has one.
    #[must_use]
    pub fn look(&self, slug: &str) -> Option<&DoodadLook> {
        self.looks.iter().find(|look| look.slug == slug)
    }

    /// The baked files of decal look `slug`: `<atlas_dir>/decals/<slug>_albedo.png` and
    /// `_normal.png`.
    #[must_use]
    pub fn decal_paths(&self, slug: &str) -> DecalPaths {
        let dir = Path::new(&self.atlas_dir).join("decals");
        DecalPaths {
            albedo: dir.join(format!("{slug}_albedo.png")),
            normal: dir.join(format!("{slug}_normal.png")),
        }
    }

    /// The decal provenance record's path, `<atlas_dir>/decals.provenance.ron`.
    #[must_use]
    pub fn decal_provenance_path(&self) -> PathBuf {
        Path::new(&self.atlas_dir).join("decals.provenance.ron")
    }

    /// The first rule of D-7 and D-8 the theme breaks.
    fn validate(&self) -> Result<(), String> {
        if !is_plain_relative(&self.atlas_dir) {
            return Err(format!(
                "atlas_dir '{}' is not a plain relative path",
                self.atlas_dir
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for look in &self.looks {
            if !seen.insert(look.slug.as_str()) {
                return Err(format!("look '{}' is listed twice", look.slug));
            }
            look.validate()
                .map_err(|reason| format!("look '{}': {reason}", look.slug))?;
        }
        for (name, rules) in &self.scatter_rules {
            rules
                .validate()
                .map_err(|reason| format!("scatter rules '{name}': {reason}"))?;
        }
        Ok(())
    }
}

impl DoodadLook {
    /// The first rule the look breaks.
    fn validate(&self) -> Result<(), String> {
        let slug_ok = !self.slug.is_empty()
            && self
                .slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !slug_ok {
            return Err("the slug is not lowercase ASCII letters, digits and '_'".to_string());
        }
        check_surfaces(&self.surfaces)?;
        if self.prompt.trim().is_empty() {
            return Err("the prompt is empty".to_string());
        }
        self.origin.check()?;
        if !(0.0..=MAX_TINT_JITTER).contains(&self.tint_jitter) {
            return Err(format!(
                "tint_jitter {} is not in [0, {MAX_TINT_JITTER}]",
                self.tint_jitter
            ));
        }
        match self.kind {
            LookKind::Decal {
                opacity,
                roughness,
                normal_strength,
            } => self.validate_decal(opacity, roughness, normal_strength),
            LookKind::Sprite {
                class,
                height_units,
                sway,
            } => self.validate_sprite(class, height_units, sway),
        }
    }

    /// The first rule of a sprite look it breaks.
    fn validate_sprite(&self, class: SpriteClass, height: f32, sway: f32) -> Result<(), String> {
        if !(self.footprint_units > 0.0 && self.footprint_units <= SPRITE_MAX_RADIUS_UNITS) {
            return Err(format!(
                "footprint_units {} is not in (0, {SPRITE_MAX_RADIUS_UNITS}]",
                self.footprint_units
            ));
        }
        let max = class.max_height_units();
        if !(height > 0.0 && height <= max) {
            return Err(format!(
                "height_units {height} is not in (0, {max}] for class {class:?}"
            ));
        }
        if !(0.0..=SPRITE_MAX_SWAY).contains(&sway) {
            return Err(format!("sway {sway} is not in [0, {SPRITE_MAX_SWAY}]"));
        }
        Ok(())
    }

    /// The first rule of a decal look it breaks.
    fn validate_decal(
        &self,
        opacity: f32,
        roughness: f32,
        normal_strength: f32,
    ) -> Result<(), String> {
        if !(self.footprint_units > 0.0 && self.footprint_units <= DECAL_MAX_SIDE_UNITS) {
            return Err(format!(
                "footprint_units {} is not in (0, {DECAL_MAX_SIDE_UNITS}]",
                self.footprint_units
            ));
        }
        for (name, value, min, max) in [
            ("opacity", opacity, 0.0, 1.0),
            ("roughness", roughness, DECAL_MIN_ROUGHNESS, 1.0),
            ("normal_strength", normal_strength, 0.0, 8.0),
        ] {
            if !(min..=max).contains(&value) {
                return Err(format!("{name} {value} is not in [{min}, {max}]"));
            }
        }
        Ok(())
    }
}

/// Checks a `surfaces` string: a non-empty set of [`SURFACE_LETTERS`], each at most once.
fn check_surfaces(surfaces: &str) -> Result<(), String> {
    if surfaces.is_empty() {
        return Err("surfaces is empty".to_string());
    }
    let mut seen = String::new();
    for letter in surfaces.chars() {
        if !SURFACE_LETTERS.contains(letter) {
            return Err(format!(
                "surface '{letter}' is not one of {SURFACE_LETTERS}"
            ));
        }
        if seen.contains(letter) {
            return Err(format!("surface '{letter}' is listed twice"));
        }
        seen.push(letter);
    }
    Ok(())
}

/// True for a non-empty relative path of normal components only.
fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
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

    fn origin() -> SourceOrigin {
        SourceOrigin {
            ledger_request: "r/1".to_string(),
            media_path: "raw/x/1.png".to_string(),
            media_commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
        }
    }

    fn look(slug: &str) -> DoodadLook {
        DoodadLook {
            slug: slug.to_string(),
            kind: LookKind::Decal {
                opacity: 0.8,
                roughness: 0.9,
                normal_strength: 2.0,
            },
            surfaces: "DM".to_string(),
            footprint_units: 1.5,
            prompt: "a test subject".to_string(),
            origin: origin(),
            tint_jitter: 0.0,
        }
    }

    fn theme(looks: Vec<DoodadLook>) -> DoodadTheme {
        DoodadTheme {
            atlas_dir: "textures/doodads/t".to_string(),
            looks,
            scatter_rules: BTreeMap::new(),
        }
    }

    #[test]
    fn decal_layers_follow_catalog_order() {
        let t = theme(vec![look("b"), look("a"), look("c")]);
        let layers = t.decal_layers();
        let names: Vec<(u32, &str)> = layers
            .iter()
            .map(|l| (l.layer, l.look.slug.as_str()))
            .collect();
        assert_eq!(names, vec![(0, "b"), (1, "a"), (2, "c")]);
        assert_eq!(
            t.decal_paths("a").albedo,
            Path::new("textures/doodads/t/decals/a_albedo.png")
        );
    }

    #[test]
    fn a_valid_theme_passes() {
        assert_eq!(theme(vec![look("a"), look("b_2")]).validate(), Ok(()));
    }

    #[test]
    fn every_rule_has_an_error_path() {
        let cases: Vec<(DoodadTheme, &str)> = vec![
            (theme(vec![look("a"), look("a")]), "twice"),
            (theme(vec![look("Bad")]), "slug"),
            (
                theme(vec![DoodadLook {
                    surfaces: "DA".into(),
                    ..look("a")
                }]),
                "surface 'A'",
            ),
            (
                theme(vec![DoodadLook {
                    surfaces: "DD".into(),
                    ..look("a")
                }]),
                "listed twice",
            ),
            (
                theme(vec![DoodadLook {
                    surfaces: String::new(),
                    ..look("a")
                }]),
                "empty",
            ),
            (
                theme(vec![DoodadLook {
                    footprint_units: 2.5,
                    ..look("a")
                }]),
                "footprint",
            ),
            (
                theme(vec![DoodadLook {
                    footprint_units: 0.0,
                    ..look("a")
                }]),
                "footprint",
            ),
            (
                theme(vec![DoodadLook {
                    prompt: " ".into(),
                    ..look("a")
                }]),
                "prompt",
            ),
            (
                theme(vec![DoodadLook {
                    kind: LookKind::Decal {
                        opacity: 1.5,
                        roughness: 0.5,
                        normal_strength: 1.0,
                    },
                    ..look("a")
                }]),
                "opacity",
            ),
            (
                theme(vec![DoodadLook {
                    kind: LookKind::Decal {
                        opacity: 0.5,
                        roughness: 0.25,
                        normal_strength: 1.0,
                    },
                    ..look("a")
                }]),
                "roughness",
            ),
            (
                theme(vec![DoodadLook {
                    origin: SourceOrigin {
                        media_commit: "be75e57e".into(),
                        ..origin()
                    },
                    ..look("a")
                }]),
                "commit",
            ),
            (
                DoodadTheme {
                    atlas_dir: "../x".into(),
                    looks: vec![],
                    scatter_rules: BTreeMap::new(),
                },
                "atlas_dir",
            ),
        ];
        for (t, needle) in cases {
            let err = t
                .validate()
                .expect_err("invariant: each case breaks one rule");
            assert!(err.contains(needle), "'{err}' should mention '{needle}'");
        }
    }

    #[test]
    fn catalog_validation_names_the_theme() {
        let catalog = DoodadCatalog {
            themes: BTreeMap::from([("t".to_string(), theme(vec![look("a"), look("a")]))]),
        };
        match catalog.validate() {
            Err(DoodadError::Invalid { theme, .. }) => assert_eq!(theme, "t"),
            other => panic!("expected Invalid, got {other:?}"),
        }
        assert!(matches!(
            catalog.theme("nope"),
            Err(DoodadError::UnknownTheme(_))
        ));
    }
}
