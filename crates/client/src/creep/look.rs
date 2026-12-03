//! The look of creep on the battle terrain, `assets/catalog/creep_look.ron` (plan
//! `2026-12-02-creep` D-11, §4, WP8).
//!
//! # Responsibility
//! Reads and validates the file at run time from the runtime assets root, by the same pattern as
//! the fog of war's look (`fog_of_war/look.rs`): one typed error, [`CreepLookError`], naming the
//! file and, for a bad value, the field. The file holds presentation only (colours, the pattern's
//! shape, the blend time); it names no unit, structure or faction, and the simulation never reads
//! it.
//!
//! # Units
//! - Colours are authored as sRGB channels in `[0, 1]` and handed to the shader linear.
//! - `glow_strength` and `subsurface_strength` are linear emissive factors; `roughness`,
//!   `vein_gloss`, `edge_noise` and `edge_softness` are shares in `[0, 1]`.
//! - `pattern_scale` is in world units (one unit is one map cell) per period of the vein pattern,
//!   `warp` in periods, `relief` a factor on the normal's tilt.
//! - `pulse_seconds` and `blend_seconds` are seconds of the presentation clock
//!   (`Time<Virtual>` for the blend, the renderer's `globals.time` for the pulse).
//!
//! # Invariants
//! - A loaded [`CreepLook`] passed every check of [`CreepLook::from_text`]: every value is finite
//!   and in range.
//! - Nothing is substituted for a bad value: loading fails and says which field is wrong.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::Deserialize;

use crate::terrain::CreepLookParams;

/// Path of the file beneath the runtime assets root.
pub const CREEP_LOOK_PATH: &str = "catalog/creep_look.ron";

/// The only `format_version` this loader reads.
pub const CREEP_LOOK_FORMAT: u32 = 1;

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

/// Why the creep look could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum CreepLookError {
    /// The file could not be read.
    #[error("cannot read the creep look {path}: {source}")]
    Io {
        /// The path that was tried.
        path: PathBuf,
        /// The I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid RON for the schema.
    #[error("invalid creep look {path}: {source}")]
    Parse {
        /// The path that was read.
        path: PathBuf,
        /// The parse failure, with its position.
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    /// The file declares a format this loader does not read.
    #[error("creep look {path} has format_version {found}, this client reads {expected}")]
    Format {
        /// The path that was read.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this loader reads, [`CREEP_LOOK_FORMAT`].
        expected: u32,
    },
    /// A field parsed but holds a value the creep material cannot use.
    #[error("invalid creep look {path}: field `{field}` {reason}")]
    Value {
        /// The path that was read.
        path: PathBuf,
        /// The field at fault, as written in the file.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
}

/// One authored colour: sRGB channels in `[0, 1]`.
type SrgbTriple = (f32, f32, f32);

/// The file as authored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LookFile {
    format_version: u32,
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
    blend_seconds: f32,
}

/// The validated look of creep on the terrain.
#[derive(Resource, Debug, Clone, PartialEq)]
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
    /// Seconds of the presentation clock a cell takes to fade from bare to full creep or back
    /// (5.0.14 `CreepBlendTime`); zero cuts at once.
    pub blend_seconds: f32,
}

impl CreepLook {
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
    /// `format_version`, and [`CreepLookError::Value`] naming the first field out of range.
    pub fn from_text(path: &Path, text: &str) -> Result<Self, CreepLookError> {
        let file: LookFile = ron::from_str(text).map_err(|source| CreepLookError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        if file.format_version != CREEP_LOOK_FORMAT {
            return Err(CreepLookError::Format {
                path: path.to_path_buf(),
                found: file.format_version,
                expected: CREEP_LOOK_FORMAT,
            });
        }
        Self::from_file(&file).map_err(|(field, reason)| CreepLookError::Value {
            path: path.to_path_buf(),
            field,
            reason,
        })
    }

    /// Validates every value of `file`.
    fn from_file(file: &LookFile) -> Result<Self, (&'static str, &'static str)> {
        let colour = |field: &'static str, rgb: SrgbTriple| {
            let (r, g, b) = rgb;
            if [r, g, b].into_iter().all(unit_interval) {
                let linear = Color::srgb(r, g, b).to_linear();
                Ok([linear.red, linear.green, linear.blue])
            } else {
                Err((field, "must hold finite sRGB channels in [0, 1]"))
            }
        };
        let within = |field: &'static str, value: f32, low: f32, high: f32, reason| {
            if value.is_finite() && value >= low && value <= high {
                Ok(value)
            } else {
                Err((field, reason))
            }
        };
        let positive = |field: &'static str, value: f32, high: f32, reason| {
            if value.is_finite() && value > 0.0 && value <= high {
                Ok(value)
            } else {
                Err((field, reason))
            }
        };
        Ok(Self {
            base_linear: colour("base_color", file.base_color)?,
            vein_linear: colour("vein_color", file.vein_color)?,
            rim_linear: colour("rim_color", file.rim_color)?,
            glow_linear: colour("glow_color", file.glow_color)?,
            glow_strength: within(
                "glow_strength",
                file.glow_strength,
                0.0,
                MAX_EMISSIVE,
                "must be finite and in [0, 4]",
            )?,
            subsurface_linear: colour("subsurface_color", file.subsurface_color)?,
            subsurface_strength: within(
                "subsurface_strength",
                file.subsurface_strength,
                0.0,
                MAX_EMISSIVE,
                "must be finite and in [0, 4]",
            )?,
            roughness: within(
                "roughness",
                file.roughness,
                0.0,
                1.0,
                "must be finite and in [0, 1]",
            )?,
            vein_gloss: within(
                "vein_gloss",
                file.vein_gloss,
                0.0,
                1.0,
                "must be finite and in [0, 1]",
            )?,
            pattern_scale: positive(
                "pattern_scale",
                file.pattern_scale,
                MAX_PATTERN_SCALE,
                "must be finite and in (0, 32] world units",
            )?,
            warp: within("warp", file.warp, 0.0, 4.0, "must be finite and in [0, 4]")?,
            relief: within(
                "relief",
                file.relief,
                0.0,
                4.0,
                "must be finite and in [0, 4]",
            )?,
            edge_noise: within(
                "edge_noise",
                file.edge_noise,
                0.0,
                0.45,
                "must be finite and in [0, 0.45], so a cell inside creep stays covered",
            )?,
            edge_softness: positive(
                "edge_softness",
                file.edge_softness,
                0.5,
                "must be finite and in (0, 0.5]",
            )?,
            pulse_seconds: positive(
                "pulse_seconds",
                file.pulse_seconds,
                f32::MAX,
                "must be positive and finite",
            )?,
            blend_seconds: within(
                "blend_seconds",
                file.blend_seconds,
                0.0,
                MAX_BLEND_SECONDS,
                "must be finite and in [0, 2] seconds",
            )?,
        })
    }

    /// The terrain shader's uniform of this look (`creep.wgsl`'s `CreepLook`).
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

    /// A valid file the tests start from (not the shipped values, which the first test reads).
    const GOOD: &str = "(
        format_version: 1,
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
        blend_seconds: 1.0,
    )";

    fn parse(text: &str) -> Result<CreepLook, CreepLookError> {
        CreepLook::from_text(Path::new("creep_look.ron"), text)
    }

    /// The field named by a `Value` error, or a panic naming what came instead.
    fn field_of(text: &str) -> &'static str {
        match parse(text) {
            Err(CreepLookError::Value { field, .. }) => field,
            other => panic!("expected a value error, got {other:?}"),
        }
    }

    #[test]
    fn the_shipped_file_loads_with_the_game_blend_time() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let look = CreepLook::load(&root).expect("the shipped look loads");
        assert!(
            (look.blend_seconds - 1.0).abs() < 1e-6,
            "5.0.14 CreepBlendTime 1"
        );
    }

    #[test]
    fn a_good_file_loads_and_hands_its_colours_over_linear() {
        let look = parse(GOOD).expect("loads");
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
        let cut = parse(&GOOD.replace("blend_seconds: 1.0", "blend_seconds: 0.0")).expect("loads");
        assert_eq!(cut.blend_seconds, 0.0, "no blend cuts at once");
    }

    #[test]
    fn a_missing_file_is_an_io_error_naming_the_path() {
        let error = CreepLook::load(Path::new("/nonexistent-assets-root")).expect_err("no file");
        assert!(matches!(error, CreepLookError::Io { .. }), "{error:?}");
        assert!(error.to_string().contains("creep_look.ron"), "{error}");
    }

    #[test]
    fn text_that_does_not_parse_is_a_parse_error() {
        assert!(matches!(
            parse("(format_version: 1"),
            Err(CreepLookError::Parse { .. })
        ));
        let unknown = GOOD.replace("warp: 0.9,", "warp: 0.9, sparkle: 1.0,");
        assert!(matches!(parse(&unknown), Err(CreepLookError::Parse { .. })));
        let missing = GOOD.replace("relief: 0.7,", "");
        assert!(matches!(parse(&missing), Err(CreepLookError::Parse { .. })));
    }

    #[test]
    fn another_format_version_is_refused() {
        let text = GOOD.replace("format_version: 1", "format_version: 2");
        assert!(matches!(
            parse(&text),
            Err(CreepLookError::Format {
                found: 2,
                expected: 1,
                ..
            })
        ));
    }

    #[test]
    fn each_bad_value_names_its_field() {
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
            ("blend_seconds: 1.0", "blend_seconds: -1.0", "blend_seconds"),
            ("blend_seconds: 1.0", "blend_seconds: 2.5", "blend_seconds"),
        ];
        for (from, to, field) in cases {
            let text = GOOD.replacen(from, to, 1);
            assert_ne!(text, GOOD, "the case {from} -> {to} edits the file");
            assert_eq!(field_of(&text), field, "{from} -> {to}");
        }
    }
}
