//! The authored data of the 3D look, `assets/catalog/unit_models.ron`: which unit wears which model,
//! how large it is and how its clips are timed, and how all of them are drawn.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::math::{Vec2, Vec4};
use serde::Deserialize;

use super::material::{ModelLookGpu, RingLookGpu};
use super::pose::StrikeWindow;
use super::UnitModelsError;

/// Path of the data, relative to the assets root.
pub const UNIT_MODELS_PATH: &str = "catalog/unit_models.ron";
/// The only format version this client reads.
pub const FORMAT_VERSION: u32 = 1;

/// One unit's model.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelRow {
    /// The model's files under the assets root, without `.unitmodel` and `.png`.
    pub media: String,
    /// Radii of the unit's bubble that a metre of the model takes.
    pub scale: f32,
    /// Metres of the model one loop of its walk covers.
    pub travel: f32,
    /// The part of the attack clip a weapon repeats.
    pub attack: StrikeWindow,
    /// Exposure of this model over the look's, in stops.
    pub exposure_stops: f32,
}

/// How a model is lit, and how it moves.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelStyle {
    /// Exposure of every model, in stops.
    pub exposure_stops: f32,
    /// Saturation of the painted colours; 1 leaves them.
    pub saturation: f32,
    /// Share of its colour a surface gives off by itself, so that its shadow side stays readable.
    pub self_light: f32,
    /// Strength of the owner's colour along the outline.
    pub rim: f32,
    /// How narrow that is: the exponent of its falloff.
    pub rim_power: f32,
    /// Most loops of its walk a unit takes in a second of game time; faster ones slide.
    pub most_steps: f32,
    /// Length of the change from one clip to another, in seconds of game time.
    pub fade_seconds: f32,
    /// Share of a hidden unit's model that is drawn.
    pub hidden: f32,
    /// The ring at the feet.
    pub ring: RingStyle,
}

/// The ring at a model's feet, in radii of the unit's bubble.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RingStyle {
    /// Radius of its line.
    pub radius: f32,
    /// Width of its line.
    pub width: f32,
    /// Least width of its line, in pixels.
    pub min_pixels: f32,
    /// Opacity of the owner's colour inside it.
    pub fill: f32,
    /// Darkness of the ground at the feet.
    pub contact: f32,
    /// Length of the nose ahead of a unit on its way.
    pub nose: f32,
}

impl ModelStyle {
    /// The look of a model of `row` with `joints` joints, as the shader reads it.
    #[must_use]
    pub fn gpu(&self, row: &ModelRow, joints: f32) -> ModelLookGpu {
        ModelLookGpu {
            grade: Vec4::new(
                (self.exposure_stops + row.exposure_stops).exp2(),
                self.saturation,
                self.self_light,
                joints,
            ),
            rim: Vec2::new(self.rim, self.rim_power).extend(0.0).extend(0.0),
        }
    }
}

impl RingStyle {
    /// The ring as the shader reads it.
    #[must_use]
    pub fn gpu(&self) -> RingLookGpu {
        RingLookGpu {
            line: Vec4::new(self.radius, self.width, self.min_pixels, self.nose),
            body: Vec4::new(self.fill, self.contact, 0.0, 0.0),
        }
    }
}

impl UnitModelsData {
    /// Loads and checks the data of the assets root `root`.
    ///
    /// # Errors
    /// [`UnitModelsError::Read`] when the file cannot be read, else as [`Self::parse`].
    pub fn load(root: &Path) -> Result<Self, UnitModelsError> {
        let path = root.join(UNIT_MODELS_PATH);
        let text = std::fs::read_to_string(&path)
            .map_err(|source| UnitModelsError::Read { path, source })?;
        Self::parse(&text)
    }

    /// Parses and checks a document.
    ///
    /// # Errors
    /// The first [`UnitModelsError`] that applies.
    pub fn parse(text: &str) -> Result<Self, UnitModelsError> {
        let data: Self = ron::from_str(text)?;
        if data.format_version != FORMAT_VERSION {
            return Err(UnitModelsError::Version(data.format_version));
        }
        let ModelStyle { ring, .. } = &data.style;
        for (name, value, min, max) in [
            ("exposure_stops", data.style.exposure_stops, -3.0, 3.0),
            ("saturation", data.style.saturation, 0.0, 3.0),
            ("self_light", data.style.self_light, 0.0, 2.0),
            ("rim", data.style.rim, 0.0, 8.0),
            ("rim_power", data.style.rim_power, 0.5, 16.0),
            ("most_steps", data.style.most_steps, 0.1, 20.0),
            ("fade_seconds", data.style.fade_seconds, 0.01, 1.0),
            ("hidden", data.style.hidden, 0.1, 1.0),
            ("ring.radius", ring.radius, 0.3, 1.5),
            ("ring.width", ring.width, 0.0, 0.5),
            ("ring.min_pixels", ring.min_pixels, 0.5, 6.0),
            ("ring.fill", ring.fill, 0.0, 1.0),
            ("ring.contact", ring.contact, 0.0, 1.0),
            ("ring.nose", ring.nose, 0.0, 0.5),
        ] {
            check("style", name, value, min, max)?;
        }
        for (unit, row) in &data.models {
            let StrikeWindow { from, strike, to } = row.attack;
            for (name, value, min, max) in [
                ("scale", row.scale, 0.05, 10.0),
                ("travel", row.travel, 0.05, 20.0),
                ("attack.from", from, 0.0, 60.0),
                ("attack.strike", strike, from, 60.0),
                ("attack.to", to, strike + 0.02, 60.0),
                ("exposure_stops", row.exposure_stops, -3.0, 3.0),
            ] {
                check(unit, name, value, min, max)?;
            }
        }
        Ok(data)
    }
}

/// Refuses a `value` of `owner` that is not finite or outside `min..=max`, by `name`.
fn check(owner: &str, name: &str, value: f32, min: f32, max: f32) -> Result<(), UnitModelsError> {
    if value.is_finite() && (min..=max).contains(&value) {
        return Ok(());
    }
    Err(UnitModelsError::Range {
        name: format!("{owner}.{name}"),
        value,
        min,
        max,
    })
}

/// The whole document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitModelsData {
    /// The document's format version, [`FORMAT_VERSION`].
    pub format_version: u32,
    /// How every model is drawn and moves.
    pub style: ModelStyle,
    /// The models by the unit's slug.
    pub models: BTreeMap<String, ModelRow>,
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::super::file::ModelFile;
    use super::*;

    #[test]
    fn every_shipped_model_loads_and_its_strike_lies_in_its_clip() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let data = UnitModelsData::load(&root).expect("the shipped data");
        assert!(!data.models.is_empty());
        for (unit, row) in &data.models {
            let bytes = std::fs::read(root.join(format!("{}.unitmodel", row.media)));
            let model = ModelFile::parse(&bytes.expect(unit)).expect(unit);
            assert!(row.attack.to <= model.clips.attack.seconds + 1e-3, "{unit}");
        }
    }
}
