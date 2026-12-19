//! The looks of creep on the battle terrain, `assets/catalog/creep_look.ron` format 2 (plan
//! `2026-12-02-creep` D-11, §4, WP8; plan `2026-12-16-per-faction-creep` D-1, D-2, D-5).
//!
//! # Responsibility
//! Reads and validates the file at run time from the runtime assets root, by the same pattern as
//! the fog of war's look (`fog_of_war/look.rs`): one typed error, [`CreepLookError`], naming the
//! file and, for a bad value, the look and the field. The file holds **named looks** of the one
//! procedural creep material (colours, the pattern's shape, the minimap tint) and one blend time
//! for all of them; it names no unit, structure or faction, and the simulation never reads it.
//!
//! A faction names its look in `factions.ron` (`creep_look`), and a derived faction inherits its
//! source's (`FactionCatalog::creep_look`). [`CreepLooks::resolve`] checks the factions against
//! the file at start-up and lays the battle's **look layers** out: the distinct looks the
//! factions resolve to, ordered by the first faction naming each, with a table from faction to
//! layer. Factions that share a look share a layer; a derived faction that names a look of its
//! own (the shipped Coven, Q0231) draws in a layer of its own.
//!
//! # Units
//! - Colours are authored as sRGB channels in `[0, 1]` and handed to the shader linear.
//! - `glow_strength` and `subsurface_strength` are linear emissive factors; `roughness`,
//!   `vein_gloss`, `edge_noise`, `edge_softness` and `minimap_mix` are shares in `[0, 1]`.
//! - `pattern_scale` is in world units (one unit is one map cell) per period of the vein pattern,
//!   `warp` in periods, `relief` a factor on the normal's tilt.
//! - `pulse_seconds` and `blend_seconds` are seconds of the presentation clock
//!   (`Time<Virtual>` for the blend, the renderer's `globals.time` for the pulse).
//!
//! # Invariants
//! - A loaded [`CreepLook`] passed every check of [`CreepLookLibrary::from_text`]: every value
//!   is finite and in range.
//! - Nothing is substituted: a bad value, a faction that spreads creep with no look, or a look
//!   name the file lacks fails loading and says what is wrong (charter §1.2).
//! - Every faction of the catalog that owns an archetype with a creep source or a creep
//!   generation switch maps to a layer of a resolved [`CreepLooks`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::Deserialize;
use sim_core::catalog::UnitCatalog;
use sim_types::FactionId;

use crate::terrain::CreepLookParams;

/// Path of the file beneath the runtime assets root.
pub const CREEP_LOOK_PATH: &str = "catalog/creep_look.ron";

/// The only `format_version` this loader reads: 2, named looks (format 1 held one look).
pub const CREEP_LOOK_FORMAT: u32 = 2;

/// The longest blend the loader accepts, in seconds: creep that took longer to appear or vanish
/// would trail the simulation's creep by more than a recession step (18.75 ticks, 0.75 s) twice
/// over.
pub const MAX_BLEND_SECONDS: f32 = 2.0;

/// The largest pattern period the loader accepts, in world units: a coarser pattern would show
/// no vein inside a small patch such as an Overlord analogue's.
pub const MAX_PATTERN_SCALE: f32 = 32.0;

/// The largest glow or subsurface factor the loader accepts: brighter creep would bloom over the
/// units standing on it.
pub const MAX_EMISSIVE: f32 = 4.0;

/// The most look layers a battle may have: the coverage is one layer of a texture array per look,
/// and 256 layers is the smallest `max_texture_array_layers` WebGPU guarantees.
pub const MAX_CREEP_LAYERS: usize = 256;

/// Why the creep looks could not be loaded or resolved.
#[derive(Debug, thiserror::Error)]
pub enum CreepLookError {
    /// The file could not be read.
    #[error("cannot read the creep looks {path}: {source}")]
    Io {
        /// The path that was tried.
        path: PathBuf,
        /// The I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid RON for the schema.
    #[error("invalid creep looks {path}: {source}")]
    Parse {
        /// The path that was read.
        path: PathBuf,
        /// The parse failure, with its position.
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    /// The file declares a format this loader does not read.
    #[error("creep looks {path} has format_version {found}, this client reads {expected}")]
    Format {
        /// The path that was read.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this loader reads, [`CREEP_LOOK_FORMAT`].
        expected: u32,
    },
    /// The file holds no look.
    #[error("creep looks {path} holds no look; at least one is required")]
    NoLooks {
        /// The path that was read.
        path: PathBuf,
    },
    /// A look's name is blank.
    #[error("creep looks {path} names a look with a blank name")]
    BlankName {
        /// The path that was read.
        path: PathBuf,
    },
    /// A field parsed but holds a value the creep material cannot use.
    #[error("invalid creep looks {path}: look `{look}`, field `{field}` {reason}")]
    Value {
        /// The path that was read.
        path: PathBuf,
        /// The look at fault, or `blend_seconds`' file-wide value as `*`.
        look: String,
        /// The field at fault, as written in the file.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A faction owns an archetype that spreads creep but neither it nor the faction it derives
    /// from names a creep look in `factions.ron`.
    #[error("faction `{faction}` spreads creep but resolves no creep look (factions.ron)")]
    UnresolvedFaction {
        /// The faction's slug.
        faction: String,
    },
    /// A faction resolves to a look `creep_look.ron` does not hold.
    #[error("faction `{faction}` names the creep look `{look}`, which creep_look.ron lacks")]
    UnknownLook {
        /// The faction's slug, or its number when it is not in the catalog.
        faction: String,
        /// The name it resolves to.
        look: String,
    },
    /// The factions resolve to more distinct looks than a battle can draw.
    #[error("the factions resolve to {count} creep looks, more than {MAX_CREEP_LAYERS}")]
    TooManyLayers {
        /// How many distinct looks they resolve to.
        count: usize,
    },
}

/// One authored colour: sRGB channels in `[0, 1]`.
type SrgbTriple = (f32, f32, f32);

/// The format version alone, read first so another format is refused as such.
#[derive(Debug, Deserialize)]
struct FormatProbe {
    format_version: u32,
}

/// The file as authored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LooksFile {
    format_version: u32,
    looks: BTreeMap<String, LookEntry>,
    blend_seconds: f32,
}

/// One look as authored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LookEntry {
    base_color: SrgbTriple,
    vein_color: SrgbTriple,
    rim_color: SrgbTriple,
    glow_color: SrgbTriple,
    glow_strength: f32,
    subsurface_color: SrgbTriple,
    subsurface_strength: f32,
    roughness: f32,
    vein_gloss: f32,
    pattern_scale: f32,
    warp: f32,
    relief: f32,
    edge_noise: f32,
    edge_softness: f32,
    pulse_seconds: f32,
    minimap_color: SrgbTriple,
    minimap_mix: f32,
}

/// One validated look of creep.
#[derive(Debug, Clone, PartialEq)]
pub struct CreepLook {
    /// The film between the veins, linear RGB.
    pub base_linear: [f32; 3],
    /// The raised veins, linear RGB.
    pub vein_linear: [f32; 3],
    /// The rim where creep meets bare ground, linear RGB.
    pub rim_linear: [f32; 3],
    /// The veins' emissive pulse, linear RGB.
    pub glow_linear: [f32; 3],
    /// Emissive of a vein at the pulse's peak.
    pub glow_strength: f32,
    /// Light scattered through the film, linear RGB.
    pub subsurface_linear: [f32; 3],
    /// Emissive factor of the scattered light.
    pub subsurface_strength: f32,
    /// Perceptual roughness of the film, in `[0, 1]`.
    pub roughness: f32,
    /// How much less rough a vein is than the film, in `[0, 1]`.
    pub vein_gloss: f32,
    /// World units per period of the vein pattern.
    pub pattern_scale: f32,
    /// How far the pattern is domain-warped, in periods.
    pub warp: f32,
    /// Strength of the normal the veins and lumps tilt.
    pub relief: f32,
    /// How far noise moves the rim, as a share of a cell's coverage step, in `[0, 0.5)`.
    pub edge_noise: f32,
    /// Coverage over which the rim blends into bare ground, in `(0, 0.5]`.
    pub edge_softness: f32,
    /// Seconds per period of the glow's pulse.
    pub pulse_seconds: f32,
    /// The colour the minimap tints a creep cell's ground toward, linear RGB (plan
    /// `2026-12-02-creep` §5; moved here from `minimap.ron` by plan
    /// `2026-12-16-per-faction-creep` D-1).
    pub minimap_linear: [f32; 3],
    /// How far a cell fully covered by this look's creep is mixed toward
    /// [`Self::minimap_linear`] on the minimap, in `[0, 1]`.
    pub minimap_mix: f32,
}

/// Every look of the file, by name, and the blend time all of them share.
#[derive(Debug, Clone, PartialEq)]
pub struct CreepLookLibrary {
    /// The looks by name.
    pub looks: BTreeMap<String, CreepLook>,
    /// Seconds of the presentation clock a cell takes to fade from bare to full creep or back,
    /// or from one look to another (5.0.14 `CreepBlendTime`); zero cuts at once.
    pub blend_seconds: f32,
}

impl CreepLookLibrary {
    /// Loads and validates [`CREEP_LOOK_PATH`] beneath `assets_root`.
    ///
    /// # Errors
    /// [`CreepLookError::Io`] when the file cannot be read, and every error of
    /// [`Self::from_text`].
    pub fn load(assets_root: &Path) -> Result<Self, CreepLookError> {
        let path = assets_root.join(CREEP_LOOK_PATH);
        let text = std::fs::read_to_string(&path).map_err(|source| CreepLookError::Io {
            path: path.clone(),
            source,
        })?;
        Self::from_text(&path, &text)
    }

    /// Parses and validates `text`, read from `path` (named in errors).
    ///
    /// # Errors
    /// [`CreepLookError::Parse`] when it does not parse, [`CreepLookError::Format`] for another
    /// `format_version`, [`CreepLookError::NoLooks`] or [`CreepLookError::BlankName`] for an
    /// empty or unnamed look, and [`CreepLookError::Value`] naming the first look and field out
    /// of range.
    pub fn from_text(path: &Path, text: &str) -> Result<Self, CreepLookError> {
        let parse_error = |source| CreepLookError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        };
        let probe: FormatProbe = ron::from_str(text).map_err(parse_error)?;
        if probe.format_version != CREEP_LOOK_FORMAT {
            return Err(CreepLookError::Format {
                path: path.to_path_buf(),
                found: probe.format_version,
                expected: CREEP_LOOK_FORMAT,
            });
        }
        let file: LooksFile = ron::from_str(text).map_err(parse_error)?;
        if file.format_version != CREEP_LOOK_FORMAT {
            return Err(CreepLookError::Format {
                path: path.to_path_buf(),
                found: file.format_version,
                expected: CREEP_LOOK_FORMAT,
            });
        }
        if file.looks.is_empty() {
            return Err(CreepLookError::NoLooks {
                path: path.to_path_buf(),
            });
        }
        let value_error = |look: &str| {
            let look = look.to_owned();
            move |(field, reason)| CreepLookError::Value {
                path: path.to_path_buf(),
                look,
                field,
                reason,
            }
        };
        let blend_seconds = within(
            "blend_seconds",
            file.blend_seconds,
            (0.0, MAX_BLEND_SECONDS),
            "must be finite and in [0, 2] seconds",
        )
        .map_err(value_error("*"))?;
        let mut looks = BTreeMap::new();
        for (name, entry) in &file.looks {
            if name.trim().is_empty() {
                return Err(CreepLookError::BlankName {
                    path: path.to_path_buf(),
                });
            }
            let look = CreepLook::from_entry(entry).map_err(value_error(name))?;
            looks.insert(name.clone(), look);
        }
        Ok(Self {
            looks,
            blend_seconds,
        })
    }
}

/// `value` when finite and in `[low, high]`, else `field` and `reason`.
fn within(
    field: &'static str,
    value: f32,
    (low, high): (f32, f32),
    reason: &'static str,
) -> Result<f32, (&'static str, &'static str)> {
    if value.is_finite() && value >= low && value <= high {
        Ok(value)
    } else {
        Err((field, reason))
    }
}

/// `value` when finite and in `(0, high]`, else `field` and `reason`.
fn positive(
    field: &'static str,
    value: f32,
    high: f32,
    reason: &'static str,
) -> Result<f32, (&'static str, &'static str)> {
    if value.is_finite() && value > 0.0 && value <= high {
        Ok(value)
    } else {
        Err((field, reason))
    }
}

/// `rgb` in linear light when its channels are finite and in `[0, 1]`, else `field`.
fn colour(field: &'static str, rgb: SrgbTriple) -> Result<[f32; 3], (&'static str, &'static str)> {
    let (r, g, b) = rgb;
    if [r, g, b].into_iter().all(unit_interval) {
        let linear = Color::srgb(r, g, b).to_linear();
        Ok([linear.red, linear.green, linear.blue])
    } else {
        Err((field, "must hold finite sRGB channels in [0, 1]"))
    }
}

impl CreepLook {
    /// Validates every value of one authored look.
    fn from_entry(entry: &LookEntry) -> Result<Self, (&'static str, &'static str)> {
        let unit = "must be finite and in [0, 1]";
        let emissive = "must be finite and in [0, 4]";
        Ok(Self {
            base_linear: colour("base_color", entry.base_color)?,
            vein_linear: colour("vein_color", entry.vein_color)?,
            rim_linear: colour("rim_color", entry.rim_color)?,
            glow_linear: colour("glow_color", entry.glow_color)?,
            glow_strength: within(
                "glow_strength",
                entry.glow_strength,
                (0.0, MAX_EMISSIVE),
                emissive,
            )?,
            subsurface_linear: colour("subsurface_color", entry.subsurface_color)?,
            subsurface_strength: within(
                "subsurface_strength",
                entry.subsurface_strength,
                (0.0, MAX_EMISSIVE),
                emissive,
            )?,
            roughness: within("roughness", entry.roughness, (0.0, 1.0), unit)?,
            vein_gloss: within("vein_gloss", entry.vein_gloss, (0.0, 1.0), unit)?,
            pattern_scale: positive(
                "pattern_scale",
                entry.pattern_scale,
                MAX_PATTERN_SCALE,
                "must be finite and in (0, 32] world units",
            )?,
            warp: within("warp", entry.warp, (0.0, 4.0), emissive)?,
            relief: within("relief", entry.relief, (0.0, 4.0), emissive)?,
            edge_noise: within(
                "edge_noise",
                entry.edge_noise,
                (0.0, 0.45),
                "must be finite and in [0, 0.45], so a cell inside creep stays covered",
            )?,
            edge_softness: positive(
                "edge_softness",
                entry.edge_softness,
                0.5,
                "must be finite and in (0, 0.5]",
            )?,
            pulse_seconds: positive(
                "pulse_seconds",
                entry.pulse_seconds,
                f32::MAX,
                "must be positive and finite",
            )?,
            minimap_linear: colour("minimap_color", entry.minimap_color)?,
            minimap_mix: within("minimap_mix", entry.minimap_mix, (0.0, 1.0), unit)?,
        })
    }

    /// The terrain shader's record of this look (`creep.wgsl`'s `CreepLook`).
    #[must_use]
    pub fn params(&self) -> CreepLookParams {
        let rgb = |[r, g, b]: [f32; 3], w: f32| Vec4::new(r, g, b, w);
        CreepLookParams {
            base: rgb(self.base_linear, self.roughness),
            vein: rgb(self.vein_linear, self.vein_gloss),
            rim: rgb(self.rim_linear, self.edge_softness),
            glow: rgb(self.glow_linear, self.glow_strength),
            subsurface: rgb(self.subsurface_linear, self.subsurface_strength),
            shape: Vec4::new(self.pattern_scale, self.warp, self.relief, self.edge_noise),
            timing: Vec4::new(self.pulse_seconds, 0.0, 0.0, 0.0),
        }
    }

    /// The minimap's tint of this look: linear RGB, and in the fourth channel how far a fully
    /// covered cell is mixed toward it.
    #[must_use]
    pub fn minimap_tint(&self) -> [f32; 4] {
        let [r, g, b] = self.minimap_linear;
        [r, g, b, self.minimap_mix]
    }
}

/// One look layer of a battle: a look and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct CreepLookLayer {
    /// The look's name in `creep_look.ron`.
    pub name: String,
    /// The look.
    pub look: CreepLook,
}

/// The battle's look layers and the faction→layer table (plan `2026-12-16-per-faction-creep`
/// D-2, D-5), resolved at start-up from the looks and the catalog's factions.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct CreepLooks {
    /// The layers, ordered by the first faction (by ID) resolving to each look.
    layers: Vec<CreepLookLayer>,
    /// Each faction that resolves to a look, with its layer, sorted by faction.
    faction_layers: Vec<(FactionId, usize)>,
    /// Seconds a cell takes to fade in, out, or from one look to another.
    blend_seconds: f32,
    /// The file's looks no faction resolves to, by name: art staged before a faction names it.
    unused: Vec<String>,
}

impl CreepLooks {
    /// Loads the looks beneath `assets_root` and resolves them against `catalog`.
    ///
    /// # Errors
    /// Every error of [`CreepLookLibrary::load`] and of [`Self::resolve`].
    pub fn load(assets_root: &Path, catalog: &UnitCatalog) -> Result<Self, CreepLookError> {
        Self::resolve(&CreepLookLibrary::load(assets_root)?, catalog)
    }

    /// Lays out the battle's look layers from `library` and `catalog`'s factions: each faction
    /// that resolves to a look (its own, or the one it inherits through `derived_from`) maps to
    /// that look's layer, made when the first faction (by ID) names it.
    ///
    /// # Errors
    /// [`CreepLookError::UnresolvedFaction`] when a faction owning an archetype with a creep
    /// source or a creep generation switch resolves to no look,
    /// [`CreepLookError::UnknownLook`] when a faction resolves to a name the library lacks, and
    /// [`CreepLookError::TooManyLayers`] past [`MAX_CREEP_LAYERS`] looks.
    pub fn resolve(
        library: &CreepLookLibrary,
        catalog: &UnitCatalog,
    ) -> Result<Self, CreepLookError> {
        let factions = catalog.factions();
        let spreading: BTreeSet<FactionId> = catalog
            .archetypes()
            .filter(|archetype| {
                archetype.capabilities.creep_source.is_some()
                    || archetype.capabilities.creep_generation.is_some()
            })
            .map(|archetype| archetype.faction)
            .collect();
        let mut looks = Self {
            layers: Vec::new(),
            faction_layers: Vec::new(),
            blend_seconds: library.blend_seconds,
            unused: Vec::new(),
        };
        for def in factions.factions() {
            match factions.creep_look(def.faction_id) {
                Some(name) => {
                    let layer = looks.layer_named(library, name, &def.slug)?;
                    looks.faction_layers.push((def.faction_id, layer));
                }
                None if spreading.contains(&def.faction_id) => {
                    return Err(CreepLookError::UnresolvedFaction {
                        faction: def.slug.clone(),
                    });
                }
                None => {}
            }
        }
        looks
            .faction_layers
            .sort_unstable_by_key(|(faction, _)| *faction);
        looks.unused = library
            .looks
            .keys()
            .filter(|name| !looks.layers.iter().any(|layer| &layer.name == *name))
            .cloned()
            .collect();
        Ok(looks)
    }

    /// The layer of the look `name`, made from `library` when no layer has it yet.
    fn layer_named(
        &mut self,
        library: &CreepLookLibrary,
        name: &str,
        faction: &str,
    ) -> Result<usize, CreepLookError> {
        if let Some(index) = self.layers.iter().position(|layer| layer.name == name) {
            return Ok(index);
        }
        let look = library
            .looks
            .get(name)
            .ok_or_else(|| CreepLookError::UnknownLook {
                faction: faction.to_owned(),
                look: name.to_owned(),
            })?;
        if self.layers.len() >= MAX_CREEP_LAYERS {
            return Err(CreepLookError::TooManyLayers {
                count: self.layers.len() + 1,
            });
        }
        self.layers.push(CreepLookLayer {
            name: name.to_owned(),
            look: look.clone(),
        });
        Ok(self.layers.len() - 1)
    }

    /// Maps `faction` to the existing layer of the look `name`: for a faction given creep after
    /// start-up, as a test or tool editing the catalog in memory does, exactly as a
    /// `factions.ron` row naming the look would have mapped it.
    ///
    /// # Errors
    /// [`CreepLookError::UnknownLook`] when no layer has the look.
    pub fn map_faction(&mut self, faction: FactionId, name: &str) -> Result<(), CreepLookError> {
        let layer = self
            .layers
            .iter()
            .position(|layer| layer.name == name)
            .ok_or_else(|| CreepLookError::UnknownLook {
                faction: faction.0.to_string(),
                look: name.to_owned(),
            })?;
        match self
            .faction_layers
            .binary_search_by_key(&faction, |(f, _)| *f)
        {
            Ok(index) => {
                if let Some(entry) = self.faction_layers.get_mut(index) {
                    entry.1 = layer;
                }
            }
            Err(index) => self.faction_layers.insert(index, (faction, layer)),
        }
        Ok(())
    }

    /// The look layers, in layer order.
    #[must_use]
    pub fn layers(&self) -> &[CreepLookLayer] {
        &self.layers
    }

    /// The number of look layers, at most [`MAX_CREEP_LAYERS`].
    #[must_use]
    pub fn layer_count(&self) -> u32 {
        u32::try_from(self.layers.len()).unwrap_or(u32::MAX)
    }

    /// The minimap's tint of every layer's look, in layer order ([`CreepLook::minimap_tint`]).
    pub fn minimap_tints(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.layers.iter().map(|layer| layer.look.minimap_tint())
    }

    /// The layer `faction`'s creep is drawn in, if the faction resolves to a look.
    #[must_use]
    pub fn layer_of(&self, faction: FactionId) -> Option<usize> {
        self.faction_layers
            .binary_search_by_key(&faction, |(f, _)| *f)
            .ok()
            .and_then(|index| self.faction_layers.get(index))
            .map(|(_, layer)| *layer)
    }

    /// Seconds of the presentation clock a cell takes to fade from bare to full creep, back, or
    /// from one look to another (5.0.14 `CreepBlendTime`); zero cuts at once.
    #[must_use]
    pub const fn blend_seconds(&self) -> f32 {
        self.blend_seconds
    }

    /// The file's looks no faction resolves to, by name.
    #[must_use]
    pub fn unused(&self) -> &[String] {
        &self.unused
    }

    /// The terrain shader's records of every layer's look, in layer order.
    #[must_use]
    pub fn params(&self) -> Vec<CreepLookParams> {
        self.layers
            .iter()
            .map(|layer| layer.look.params())
            .collect()
    }
}

/// Whether `value` is finite and in `[0, 1]`.
fn unit_interval(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;
    use sim_core::catalog::RuntimeCatalogs;

    /// One valid look the tests start from (not the shipped values, which the first test reads).
    const LOOK: &str = "(
            base_color: (0.20, 0.07, 0.17),
            vein_color: (0.44, 0.15, 0.34),
            rim_color: (0.11, 0.04, 0.09),
            glow_color: (0.62, 0.20, 0.52),
            glow_strength: 0.35,
            subsurface_color: (0.30, 0.06, 0.20),
            subsurface_strength: 0.06,
            roughness: 0.42,
            vein_gloss: 0.15,
            pattern_scale: 2.6,
            warp: 0.9,
            relief: 0.7,
            edge_noise: 0.28,
            edge_softness: 0.06,
            pulse_seconds: 3.5,
            minimap_color: (0.36, 0.12, 0.32),
            minimap_mix: 0.7,
        )";

    /// A valid file of two looks, `moss` and `ash` (the same values).
    fn good() -> String {
        format!(
            "(format_version: 2, looks: {{ \"moss\": {LOOK}, \"ash\": {LOOK} }}, blend_seconds: 1.0)"
        )
    }

    fn parse(text: &str) -> Result<CreepLookLibrary, CreepLookError> {
        CreepLookLibrary::from_text(Path::new("creep_look.ron"), text)
    }

    /// The look and field named by a `Value` error, or a panic naming what came instead.
    fn field_of(text: &str) -> (String, &'static str) {
        match parse(text) {
            Err(CreepLookError::Value { look, field, .. }) => (look, field),
            other => panic!("expected a value error, got {other:?}"),
        }
    }

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn shipped_catalog() -> UnitCatalog {
        RuntimeCatalogs::load_from_directory(assets().join("catalog"))
            .expect("the shipped catalog loads")
            .units
    }

    #[test]
    fn the_shipped_file_loads_with_the_game_blend_time_and_a_layer_per_named_look() {
        let library = CreepLookLibrary::load(&assets()).expect("the shipped looks load");
        assert!(
            (library.blend_seconds - 1.0).abs() < 1e-6,
            "5.0.14 CreepBlendTime 1"
        );
        let catalog = shipped_catalog();
        let looks = CreepLooks::resolve(&library, &catalog).expect("the shipped factions resolve");
        let factions = catalog.factions();
        let mapped: Vec<FactionId> = factions
            .factions()
            .map(|def| def.faction_id)
            .filter(|&id| factions.creep_look(id).is_some())
            .collect();
        assert!(mapped.len() >= 2, "a faction and the one derived from it");
        let names: BTreeSet<&str> = mapped
            .iter()
            .filter_map(|&id| factions.creep_look(id))
            .collect();
        assert_eq!(
            looks.layers().len(),
            names.len(),
            "one layer per look named"
        );
        for faction in mapped {
            let layer = looks
                .layer_of(faction)
                .expect("a creep faction has a layer");
            assert_eq!(
                Some(looks.layers()[layer].name.as_str()),
                factions.creep_look(faction),
                "each faction draws in the layer of the look it resolves to"
            );
        }
        assert_eq!(looks.unused().len(), 0);
    }

    /// Relative luminance of a linear RGB colour (Rec. 709 weights).
    fn luminance([r, g, b]: [f32; 3]) -> f32 {
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Q0231 (a) with (c): a derived creep faction that names its own look (the shipped Coven)
    /// draws in a layer of its own, and that look is the owner's dark dead earth: a dark,
    /// nearly colourless base, matte, and no glow or scattered light beyond a faint trace.
    #[test]
    fn a_derived_faction_naming_its_own_look_draws_dark_matte_dead_earth() {
        let library = CreepLookLibrary::load(&assets()).expect("the shipped looks load");
        let catalog = shipped_catalog();
        let looks = CreepLooks::resolve(&library, &catalog).expect("the shipped factions resolve");
        let factions = catalog.factions();
        let own: Vec<_> = factions
            .factions()
            .filter(|def| def.derived_from.is_some() && def.creep_look.is_some())
            .collect();
        assert!(
            !own.is_empty(),
            "premise: a derived faction names its own look"
        );
        for def in own {
            let source = def
                .derived_from
                .expect("invariant: filtered on derived_from");
            let (mine, theirs) = (looks.layer_of(def.faction_id), looks.layer_of(source));
            assert!(
                mine.is_some() && mine != theirs,
                "{}: a layer of its own",
                def.slug
            );
            let look = &looks.layers()[mine.expect("invariant: checked is_some above")].look;
            let base = look.base_linear;
            // sRGB 0.15 grey is linear 0.0194: the base is darker than that.
            assert!(
                luminance(base) < 0.0194,
                "{}: a dark base {base:?}",
                def.slug
            );
            let spread = base.iter().copied().fold(f32::MIN, f32::max)
                - base.iter().copied().fold(f32::MAX, f32::min);
            assert!(
                spread < 0.01,
                "{}: an earthen, nearly grey base {base:?}",
                def.slug
            );
            assert!(look.roughness >= 0.85, "{}: matte", def.slug);
            assert!(
                luminance(look.vein_linear) < 0.04,
                "{}: dark cracks",
                def.slug
            );
            assert!(
                look.glow_strength <= 0.02,
                "{}: at most a faint grave light",
                def.slug
            );
            assert!(
                look.subsurface_strength <= 0.02,
                "{}: no scattered glow",
                def.slug
            );
        }
    }

    #[test]
    fn a_good_file_loads_and_hands_its_colours_over_linear() {
        let library = parse(&good()).expect("loads");
        assert_eq!(library.looks.len(), 2);
        let look = library.looks.get("moss").expect("moss");
        let params = look.params();
        assert!(params.base.x < 0.20 && params.base.x > 0.0, "linear red");
        assert!((params.base.w - 0.42).abs() < 1e-6, "roughness rides in w");
        assert!(
            (params.rim.w - 0.06).abs() < 1e-6,
            "edge softness rides in w"
        );
        assert!((params.glow.w - 0.35).abs() < 1e-6);
        assert!((params.shape.x - 2.6).abs() < 1e-6);
        assert!((params.shape.w - 0.28).abs() < 1e-6);
        assert!((params.timing.x - 3.5).abs() < 1e-6);
        let tint = look.minimap_tint();
        assert!(tint[0] < 0.36 && tint[0] > 0.0, "linear red");
        assert!((tint[3] - 0.7).abs() < 1e-6, "the mix rides in w");
        let cut =
            parse(&good().replace("blend_seconds: 1.0", "blend_seconds: 0.0")).expect("loads");
        assert_eq!(cut.blend_seconds, 0.0, "no blend cuts at once");
    }

    #[test]
    fn a_missing_file_is_an_io_error_naming_the_path() {
        let error =
            CreepLookLibrary::load(Path::new("/nonexistent-assets-root")).expect_err("no file");
        assert!(matches!(error, CreepLookError::Io { .. }), "{error:?}");
        assert!(error.to_string().contains("creep_look.ron"), "{error}");
    }

    #[test]
    fn text_that_does_not_parse_is_a_parse_error() {
        assert!(matches!(
            parse("(format_version: 2"),
            Err(CreepLookError::Parse { .. })
        ));
        let unknown = good().replacen("warp: 0.9,", "warp: 0.9, sparkle: 1.0,", 1);
        assert!(matches!(parse(&unknown), Err(CreepLookError::Parse { .. })));
        let missing = good().replacen("relief: 0.7,", "", 1);
        assert!(matches!(parse(&missing), Err(CreepLookError::Parse { .. })));
        let stray = good().replace("blend_seconds: 1.0", "blend_seconds: 1.0, tint: 2.0");
        assert!(matches!(parse(&stray), Err(CreepLookError::Parse { .. })));
    }

    #[test]
    fn format_one_and_other_versions_are_refused() {
        for (version, text) in [
            (1, good().replace("format_version: 2", "format_version: 1")),
            (3, good().replace("format_version: 2", "format_version: 3")),
        ] {
            assert!(
                matches!(
                    parse(&text),
                    Err(CreepLookError::Format { found, expected: 2, .. }) if found == version
                ),
                "version {version}"
            );
        }
        // Format 1's single-look layout is refused as a format, not misread.
        let one = "(format_version: 1, base_color: (0.2, 0.1, 0.1), blend_seconds: 1.0)";
        assert!(matches!(
            parse(one),
            Err(CreepLookError::Format { found: 1, .. })
        ));
    }

    #[test]
    fn an_empty_file_or_a_blank_name_is_refused() {
        let empty = "(format_version: 2, looks: {}, blend_seconds: 1.0)";
        assert!(matches!(parse(empty), Err(CreepLookError::NoLooks { .. })));
        let blank = good().replace("\"ash\"", "\" \"");
        assert!(matches!(
            parse(&blank),
            Err(CreepLookError::BlankName { .. })
        ));
    }

    #[test]
    fn each_bad_value_names_its_look_and_field() {
        let cases = [
            ("base_color: (0.20", "base_color: (1.20", "base_color"),
            ("vein_color: (0.44", "vein_color: (NaN", "vein_color"),
            ("rim_color: (0.11", "rim_color: (-0.11", "rim_color"),
            ("glow_color: (0.62", "glow_color: (inf", "glow_color"),
            (
                "glow_strength: 0.35",
                "glow_strength: -0.1",
                "glow_strength",
            ),
            ("glow_strength: 0.35", "glow_strength: 5.0", "glow_strength"),
            (
                "subsurface_color: (0.30",
                "subsurface_color: (3.0",
                "subsurface_color",
            ),
            (
                "subsurface_strength: 0.06",
                "subsurface_strength: NaN",
                "subsurface_strength",
            ),
            ("roughness: 0.42", "roughness: 1.42", "roughness"),
            ("vein_gloss: 0.15", "vein_gloss: -0.15", "vein_gloss"),
            ("pattern_scale: 2.6", "pattern_scale: 0.0", "pattern_scale"),
            ("pattern_scale: 2.6", "pattern_scale: 40.0", "pattern_scale"),
            ("warp: 0.9", "warp: -0.9", "warp"),
            ("relief: 0.7", "relief: inf", "relief"),
            ("edge_noise: 0.28", "edge_noise: 0.5", "edge_noise"),
            ("edge_softness: 0.06", "edge_softness: 0.0", "edge_softness"),
            ("edge_softness: 0.06", "edge_softness: 0.6", "edge_softness"),
            ("pulse_seconds: 3.5", "pulse_seconds: 0.0", "pulse_seconds"),
            ("pulse_seconds: 3.5", "pulse_seconds: inf", "pulse_seconds"),
            (
                "minimap_color: (0.36",
                "minimap_color: (1.36",
                "minimap_color",
            ),
            ("minimap_mix: 0.7", "minimap_mix: NaN", "minimap_mix"),
            ("minimap_mix: 0.7", "minimap_mix: 1.2", "minimap_mix"),
        ];
        // The first look in the file (`moss`) keeps good values; `ash`, sorted first, is edited.
        let text = good();
        let ash = text.find("\"ash\"").expect("ash");
        for (from, to, field) in cases {
            let (head, tail) = text.split_at(ash);
            let edited = format!("{head}{}", tail.replacen(from, to, 1));
            assert_ne!(edited, text, "the case {from} -> {to} edits the file");
            assert_eq!(
                field_of(&edited),
                ("ash".to_owned(), field),
                "{from} -> {to}"
            );
        }
        for (to, field) in [("-1.0", "blend_seconds"), ("2.5", "blend_seconds")] {
            let edited = text.replace("blend_seconds: 1.0", &format!("blend_seconds: {to}"));
            assert_eq!(field_of(&edited), ("*".to_owned(), field));
        }
    }

    #[test]
    fn a_creep_faction_without_a_look_or_with_a_missing_one_is_refused() {
        let catalog = shipped_catalog();
        // The shipped factions name a look this file lacks.
        let error = CreepLooks::resolve(&parse(&good()).expect("loads"), &catalog)
            .expect_err("the shipped look name is not in the file");
        assert!(
            matches!(error, CreepLookError::UnknownLook { .. }),
            "{error:?}"
        );
        // A faction that names no look is given a creep source in memory.
        let shipped = CreepLookLibrary::load(&assets()).expect("the shipped looks load");
        let mut edited = catalog.clone();
        let faction = edited
            .factions()
            .factions()
            .map(|def| def.faction_id)
            .find(|&id| edited.factions().creep_look(id).is_none())
            .expect("a shipped faction names no look");
        let row = edited
            .archetypes()
            .find(|archetype| archetype.faction == faction)
            .map(|archetype| archetype.unit_type_id)
            .expect("the faction has a row");
        edited
            .get_mut(row)
            .expect("its row")
            .capabilities
            .creep_source = Some("any".to_owned());
        let error = CreepLooks::resolve(&shipped, &edited).expect_err("no look resolves");
        assert!(
            matches!(&error, CreepLookError::UnresolvedFaction { faction: slug }
                if Some(slug) == edited.factions().faction(faction).map(|f| &f.slug)),
            "{error:?}"
        );
        // Mapped by hand to the shipped look, it shares the layer.
        let mut looks = CreepLooks::resolve(&shipped, &catalog).expect("resolves");
        let name = looks.layers()[0].name.clone();
        assert_eq!(looks.layer_of(faction), None);
        looks.map_faction(faction, &name).expect("the look exists");
        assert_eq!(looks.layer_of(faction), Some(0));
        assert!(matches!(
            looks.map_faction(faction, "no_such_look"),
            Err(CreepLookError::UnknownLook { .. })
        ));
    }
}
