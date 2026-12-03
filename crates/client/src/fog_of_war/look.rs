//! The look of the fog of war in the world view, `assets/catalog/fog_of_war.ron` (plan
//! `2026-12-02-fog-of-war-presentation` D-2, D-3).
//!
//! # Responsibility
//! Reads and validates the file at run time from the runtime assets root, by the same pattern as
//! the minimap's style (`minimap/style.rs`): one typed error, [`FogLookError`], naming the file
//! and, for a bad value, the field. The file holds presentation only (levels, a colour, the
//! haze's shape); it names no unit, structure or faction, and the simulation never reads it.
//!
//! # Units
//! - `brightness` multiplies the ground's linear colour as the screen shows it (lit and
//!   tone-mapped), in `[0, 1]`, and is kept as the
//!   byte per cell [`FogField`](crate::battle_pipeline::fog_field::FogField) stores
//!   ([`FogOfWarLook::levels`]); the shader reads the byte back as `byte / 255`.
//! - `saturation` and `haze` are mix factors in `[0, 1]`.
//! - `haze_color` is authored as sRGB channels in `[0, 1]` and handed to the shader linear.
//! - `haze_scale` is in world units (one unit is one cell), `haze_speed` in world units per
//!   second, `edge_width` in cells.
//! - `fade_seconds` is in seconds of the presentation clock (`Time<Virtual>`), the time a cell
//!   takes to fade across the whole range (D-7).
//!
//! # Invariants
//! - A loaded [`FogOfWarLook`] passed every check of [`FogOfWarLook::from_text`]: every value is
//!   finite and in range, and after rounding to bytes `unexplored < fogged < visible`, the
//!   visible level being 255 (D-2: visible ground is drawn as it is).
//! - Nothing is substituted for a bad value: loading fails and says which field is wrong.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::Deserialize;

use crate::battle_pipeline::fog_field::FogLevels;
use crate::terrain::FogOfWarParams;

/// Path of the file beneath the runtime assets root.
pub const FOG_OF_WAR_PATH: &str = "catalog/fog_of_war.ron";

/// The only `format_version` this loader reads.
pub const FOG_OF_WAR_FORMAT: u32 = 1;

/// The longest fade the loader accepts, in seconds: a fade longer than this would show a
/// change of sight well after the units that caused it moved on (D-7).
pub const MAX_FADE_SECONDS: f32 = 2.0;

/// The widest border `edge_width` may ask for, in cells: the shader's four reads, each blending
/// over one cell, are spread over at most this width, past which a sight radius of a few cells
/// would be blurred away.
pub const MAX_EDGE_WIDTH: f32 = 3.0;

/// The level of a visible cell: the ground as lit.
pub const VISIBLE_LEVEL: u8 = u8::MAX;

/// Why the fog of war's look could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum FogLookError {
    /// The file could not be read.
    #[error("cannot read the fog of war's look {path}: {source}")]
    Io {
        /// The path that was tried.
        path: PathBuf,
        /// The I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid RON for the schema.
    #[error("invalid fog of war look {path}: {source}")]
    Parse {
        /// The path that was read.
        path: PathBuf,
        /// The parse failure, with its position.
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    /// The file declares a format this loader does not read.
    #[error("fog of war look {path} has format_version {found}, this client reads {expected}")]
    Format {
        /// The path that was read.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this loader reads, [`FOG_OF_WAR_FORMAT`].
        expected: u32,
    },
    /// A field parsed but holds a value the fog cannot use.
    #[error("invalid fog of war look {path}: field `{field}` {reason}")]
    Value {
        /// The path that was read.
        path: PathBuf,
        /// The field at fault, as written in the file.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// The states' brightness levels, rounded to bytes, are not ordered
    /// `unexplored < fogged < visible`.
    #[error(
        "invalid fog of war look {path}: brightness must order unexplored ({unexplored}) < \
         fogged ({fogged}) < visible ({VISIBLE_LEVEL}) after rounding to bytes"
    )]
    Ordering {
        /// The path that was read.
        path: PathBuf,
        /// The unexplored level, as a byte.
        unexplored: u8,
        /// The fogged level, as a byte.
        fogged: u8,
    },
}

/// One authored colour: sRGB channels in `[0, 1]`.
type SrgbTriple = (f32, f32, f32);

/// The file as authored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LookFile {
    format_version: u32,
    fogged: StateFile,
    unexplored: StateFile,
    haze_color: SrgbTriple,
    haze_scale: f32,
    haze_speed: f32,
    edge_width: f32,
    fade_seconds: f32,
}

/// One state's look as authored.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateFile {
    brightness: f32,
    saturation: f32,
    haze: f32,
}

/// How ground in one visibility state is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateLook {
    /// The brightness factor as the byte stored per cell; the shader multiplies by `level / 255`.
    pub level: u8,
    /// Mix from grey (`0`) to the ground's own colour (`1`).
    pub saturation: f32,
    /// How far, at most, the drifting haze mixes the ground toward [`FogOfWarLook::haze_linear`].
    pub haze: f32,
}

/// The validated look of the fog of war in the world view.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct FogOfWarLook {
    /// Ground the viewer saw and does not see now.
    pub fogged: StateLook,
    /// Ground the viewer never saw.
    pub unexplored: StateLook,
    /// The haze's colour as authored, sRGB.
    pub haze_srgb: [f32; 3],
    /// The haze's colour, linear RGB, the form the shader mixes in.
    pub haze_linear: [f32; 3],
    /// World units per period of the haze's noise.
    pub haze_scale: f32,
    /// World units per second the haze drifts.
    pub haze_speed: f32,
    /// Cells over which the border between two states blends, in `(0, MAX_EDGE_WIDTH]` (D-3).
    /// Up to one cell the field is read once, its bilinear blend remapped by a smoothstep; above
    /// it the shader averages four such reads spread over the width, so the stair the cell grid
    /// of the viewer's sight draws is smoothed too (plan WP4).
    pub edge_width: f32,
    /// Seconds of the presentation clock a cell takes to fade across the whole range, from the
    /// unexplored black to full sight (D-7); a smaller change of state takes its share of it.
    /// Zero cuts at once.
    pub fade_seconds: f32,
}

impl FogOfWarLook {
    /// Loads and validates [`FOG_OF_WAR_PATH`] beneath `assets_root`.
    ///
    /// # Errors
    /// [`FogLookError::Io`] when the file cannot be read, and every error of
    /// [`Self::from_text`].
    pub fn load(assets_root: &Path) -> Result<Self, FogLookError> {
        let path = assets_root.join(FOG_OF_WAR_PATH);
        let text = std::fs::read_to_string(&path).map_err(|source| FogLookError::Io {
            path: path.clone(),
            source,
        })?;
        Self::from_text(&path, &text)
    }

    /// Parses and validates `text`, read from `path` (named in errors).
    ///
    /// # Errors
    /// [`FogLookError::Parse`] when it does not parse, [`FogLookError::Format`] for another
    /// `format_version`, [`FogLookError::Value`] naming the first field out of range, and
    /// [`FogLookError::Ordering`] when the brightness levels are not ordered.
    pub fn from_text(path: &Path, text: &str) -> Result<Self, FogLookError> {
        let file: LookFile = ron::from_str(text).map_err(|source| FogLookError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        if file.format_version != FOG_OF_WAR_FORMAT {
            return Err(FogLookError::Format {
                path: path.to_path_buf(),
                found: file.format_version,
                expected: FOG_OF_WAR_FORMAT,
            });
        }
        let look = Self::from_file(&file).map_err(|(field, reason)| FogLookError::Value {
            path: path.to_path_buf(),
            field,
            reason,
        })?;
        if !(look.unexplored.level < look.fogged.level && look.fogged.level < VISIBLE_LEVEL) {
            return Err(FogLookError::Ordering {
                path: path.to_path_buf(),
                unexplored: look.unexplored.level,
                fogged: look.fogged.level,
            });
        }
        Ok(look)
    }

    /// Validates every value of `file` but the ordering.
    fn from_file(file: &LookFile) -> Result<Self, (&'static str, &'static str)> {
        let fogged = state_look("fogged", file.fogged)?;
        let unexplored = state_look("unexplored", file.unexplored)?;
        let (r, g, b) = file.haze_color;
        if ![r, g, b].into_iter().all(unit_interval) {
            return Err(("haze_color", "must hold finite sRGB channels in [0, 1]"));
        }
        if !file.haze_scale.is_finite() || file.haze_scale <= 0.0 {
            return Err(("haze_scale", "must be positive and finite"));
        }
        if !file.haze_speed.is_finite() || file.haze_speed < 0.0 {
            return Err(("haze_speed", "must be finite and not negative"));
        }
        if !file.edge_width.is_finite()
            || file.edge_width <= 0.0
            || file.edge_width > MAX_EDGE_WIDTH
        {
            return Err(("edge_width", "must be finite and in (0, 3] cells"));
        }
        if !file.fade_seconds.is_finite() || !(0.0..=MAX_FADE_SECONDS).contains(&file.fade_seconds)
        {
            return Err(("fade_seconds", "must be finite and in [0, 2] seconds"));
        }
        let linear = Color::srgb(r, g, b).to_linear();
        Ok(Self {
            fogged,
            unexplored,
            haze_srgb: [r, g, b],
            haze_linear: [linear.red, linear.green, linear.blue],
            haze_scale: file.haze_scale,
            haze_speed: file.haze_speed,
            edge_width: file.edge_width,
            fade_seconds: file.fade_seconds,
        })
    }

    /// The byte each visibility state is stored at.
    #[must_use]
    pub const fn levels(&self) -> FogLevels {
        FogLevels {
            visible: VISIBLE_LEVEL,
            fogged: self.fogged.level,
            unexplored: self.unexplored.level,
        }
    }

    /// The terrain shader's uniform of this look (`fog_of_war.wgsl`'s `FogOfWarLook`).
    #[must_use]
    pub fn params(&self) -> FogOfWarParams {
        let state = |look: StateLook| {
            Vec4::new(
                f32::from(look.level) / f32::from(VISIBLE_LEVEL),
                look.saturation,
                look.haze,
                0.0,
            )
        };
        let [r, g, b] = self.haze_linear;
        FogOfWarParams {
            fogged: state(self.fogged),
            unexplored: state(self.unexplored),
            haze_color: Vec4::new(r, g, b, 1.0),
            shape: Vec4::new(self.haze_scale, self.haze_speed, self.edge_width, 0.0),
        }
    }
}

/// Validates one state's look; `field` names it in errors.
fn state_look(
    field: &'static str,
    file: StateFile,
) -> Result<StateLook, (&'static str, &'static str)> {
    if ![file.brightness, file.saturation, file.haze]
        .into_iter()
        .all(unit_interval)
    {
        return Err((
            field,
            "brightness, saturation and haze must be finite and in [0, 1]",
        ));
    }
    Ok(StateLook {
        level: unit_byte(file.brightness),
        saturation: file.saturation,
        haze: file.haze,
    })
}

/// Whether `value` is finite and in `[0, 1]`.
fn unit_interval(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// `value` in `[0, 1]` as the nearest byte.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is checked to be in [0, 1], so the product is in [0, 255]"
)]
fn unit_byte(value: f32) -> u8 {
    (value * f32::from(VISIBLE_LEVEL)).round() as u8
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
        fogged: (brightness: 0.45, saturation: 0.35, haze: 0.06),
        unexplored: (brightness: 0.05, saturation: 0.25, haze: 0.05),
        haze_color: (0.30, 0.38, 0.48),
        haze_scale: 7.0,
        haze_speed: 0.12,
        edge_width: 0.75,
        fade_seconds: 0.25,
    )";

    fn parse(text: &str) -> Result<FogOfWarLook, FogLookError> {
        FogOfWarLook::from_text(Path::new("fog_of_war.ron"), text)
    }

    /// The field named by a `Value` error, or a panic naming what came instead.
    fn field_of(text: &str) -> &'static str {
        match parse(text) {
            Err(FogLookError::Value { field, .. }) => field,
            other => panic!("expected a value error, got {other:?}"),
        }
    }

    #[test]
    fn the_shipped_file_loads_with_ordered_levels() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let look = FogOfWarLook::load(&root).expect("the shipped look loads");
        let levels = look.levels();
        assert!(levels.unexplored < levels.fogged && levels.fogged < levels.visible);
        assert_eq!(levels.visible, 255);
    }

    #[test]
    fn a_good_file_loads_and_rounds_brightness_to_bytes() {
        let look = parse(GOOD).expect("loads");
        assert_eq!(look.fogged.level, 115, "0.45 x 255 = 114.75");
        assert_eq!(look.unexplored.level, 13, "0.05 x 255 = 12.75");
        let params = look.params();
        assert!((params.fogged.x - 115.0 / 255.0).abs() < 1e-6);
        assert!((params.unexplored.y - 0.25).abs() < 1e-6);
        assert!((params.shape.z - 0.75).abs() < 1e-6);
        assert!((look.fade_seconds - 0.25).abs() < 1e-6);
        let cut = parse(&GOOD.replace("fade_seconds: 0.25", "fade_seconds: 0.0")).expect("loads");
        assert_eq!(cut.fade_seconds, 0.0, "no fade cuts at once");
        assert!(params.haze_color.x < 0.30, "the haze is handed over linear");
    }

    #[test]
    fn a_missing_file_is_an_io_error_naming_the_path() {
        let error =
            FogOfWarLook::load(Path::new("/nonexistent-assets-root")).expect_err("no file there");
        assert!(matches!(error, FogLookError::Io { .. }), "{error:?}");
        assert!(error.to_string().contains("fog_of_war.ron"), "{error}");
    }

    #[test]
    fn text_that_does_not_parse_is_a_parse_error() {
        assert!(matches!(
            parse("(format_version: 1"),
            Err(FogLookError::Parse { .. })
        ));
        let unknown = GOOD.replace("edge_width: 0.75,", "edge_width: 0.75, glow: 1.0,");
        assert!(matches!(parse(&unknown), Err(FogLookError::Parse { .. })));
        let missing = GOOD.replace("haze_speed: 0.12,", "");
        assert!(matches!(parse(&missing), Err(FogLookError::Parse { .. })));
    }

    #[test]
    fn another_format_version_is_refused() {
        let text = GOOD.replace("format_version: 1", "format_version: 2");
        assert!(matches!(
            parse(&text),
            Err(FogLookError::Format {
                found: 2,
                expected: 1,
                ..
            })
        ));
    }

    #[test]
    fn each_bad_value_names_its_field() {
        let cases = [
            ("brightness: 0.45", "brightness: 1.5", "fogged"),
            ("saturation: 0.35", "saturation: -0.1", "fogged"),
            ("haze: 0.06", "haze: NaN", "fogged"),
            ("brightness: 0.05", "brightness: -0.05", "unexplored"),
            ("haze: 0.05", "haze: 2.0", "unexplored"),
            (
                "haze_color: (0.30, 0.38, 0.48)",
                "haze_color: (0.30, 1.38, 0.48)",
                "haze_color",
            ),
            ("haze_scale: 7.0", "haze_scale: 0.0", "haze_scale"),
            ("haze_scale: 7.0", "haze_scale: inf", "haze_scale"),
            ("haze_speed: 0.12", "haze_speed: -0.12", "haze_speed"),
            ("edge_width: 0.75", "edge_width: 0.0", "edge_width"),
            ("edge_width: 0.75", "edge_width: 3.25", "edge_width"),
            ("fade_seconds: 0.25", "fade_seconds: -0.1", "fade_seconds"),
            ("fade_seconds: 0.25", "fade_seconds: NaN", "fade_seconds"),
            ("fade_seconds: 0.25", "fade_seconds: 2.5", "fade_seconds"),
        ];
        for (from, to, field) in cases {
            let text = GOOD.replacen(from, to, 1);
            assert_ne!(text, GOOD, "the case {from} -> {to} edits the file");
            assert_eq!(field_of(&text), field, "{from} -> {to}");
        }
    }

    /// A border wider than one cell (the four-read blend of plan WP4) is accepted up to
    /// [`MAX_EDGE_WIDTH`] and reaches the shader as authored.
    #[test]
    fn a_border_wider_than_a_cell_is_accepted_up_to_the_limit() {
        for width in ["1.5", "2.0", "3.0"] {
            let text = GOOD.replacen("edge_width: 0.75", &format!("edge_width: {width}"), 1);
            let look = parse(&text).expect("a border up to three cells wide loads");
            assert!((look.edge_width - width.parse::<f32>().expect("a number")).abs() < 1e-6);
            assert!((look.params().shape.z - look.edge_width).abs() < 1e-6);
        }
    }

    #[test]
    fn the_levels_must_be_ordered_after_rounding() {
        let swapped = GOOD
            .replace("brightness: 0.45", "brightness: 0.04")
            .replace("brightness: 0.05", "brightness: 0.45");
        assert!(matches!(
            parse(&swapped),
            Err(FogLookError::Ordering {
                unexplored: 115,
                fogged: 10,
                ..
            })
        ));
        // Distinct as authored, the same byte once rounded.
        let equal = GOOD
            .replace("brightness: 0.45", "brightness: 0.451")
            .replace("brightness: 0.05", "brightness: 0.4505");
        assert!(matches!(parse(&equal), Err(FogLookError::Ordering { .. })));
        // Fogged ground drawn as bright as visible ground is no fog.
        let clear = GOOD.replace("brightness: 0.45", "brightness: 1.0");
        assert!(matches!(
            parse(&clear),
            Err(FogLookError::Ordering { fogged: 255, .. })
        ));
    }
}
