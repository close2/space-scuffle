//! Validated, unit-agnostic glass optics and their render-extraction synchronization.
//!
//! The snapshot owns gameplay signals; this module owns authored presentation parameters.
//! One loaded resource updates existing uniform lanes after snapshot synchronization without
//! creating materials, changing media handles, or allocating in the per-frame update. Its
//! [`GlassShadowOptics`] block shapes the glass shadow every bubble casts
//! ([`crate::glass_shadow`]).

use crate::{BubbleDomeMaterial, BubbleUniformGpu, ResolvedAssetsRoot};
use bevy::prelude::*;
use bevy::render::view::{RenderLayers, VisibilitySystems};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Failure to load a complete, finite optical style from the actual asset root.
#[derive(Debug, thiserror::Error)]
pub enum OpticsError {
    /// Authored style could not be read.
    #[error("cannot read bubble optics {path}: {source}")]
    Read {
        /// Exact attempted runtime path.
        path: PathBuf,
        /// Operating-system failure.
        source: std::io::Error,
    },
    /// RON document does not match the authored schema.
    #[error("invalid bubble optics syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// A named setting violates its documented numeric contract.
    #[error("bubble optics setting outside its finite range: {0}")]
    Invalid(&'static str),
}

/// Generic optical settings, independent of creature identities and simulation balance.
#[derive(Debug, Clone, Resource, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BubbleOptics {
    /// Exposure of already-linearized video, in stops (-2..2).
    pub media_exposure_stops: f32,
    /// Dielectric reflectance at normal incidence (0..0.2).
    pub reflectance: f32,
    /// Power shaping the grazing-angle Fresnel transition (2..12).
    pub fresnel_power: f32,
    /// Linear reflected-light intensity (0..2).
    pub reflection_strength: f32,
    /// Glossy lobe roughness (0.05..1).
    pub glare_roughness: f32,
    /// Linear peak glossy highlight intensity (0..4).
    pub glare_strength: f32,
    /// Peak localized damage response (0..2).
    pub hit_strength: f32,
    /// Hull response angular half-width in radians (0.1..1.5).
    pub hit_spread_radians: f32,
    /// Linear selection rim intensity (0..2).
    pub selection_strength: f32,
    /// Healthy shell/media composite alpha (0.1..1).
    pub shell_alpha: f32,
    /// Linear facing indicator intensity (0..2).
    pub facing_strength: f32,
    /// Linear attack aperture intensity (0..2).
    pub attack_strength: f32,
    /// The glass shadow's profile and quad ([`crate::glass_shadow`]).
    pub glass_shadow: GlassShadowOptics,
}

/// The profile of the shadow a bubble's glass sphere casts on the ground (plan
/// `2026-12-09-grey-backdrop-ml-matting` Amendment 4). Lengths are shares of the shadowing
/// sphere's radius `R`, measured as the closest distance `q` of a ground point's light ray to the
/// sphere's centre; the starting values are those of the soap-film glass of `9bbf6775`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlassShadowOptics {
    /// Share of the ground's light the disc takes away at its centre, fading to none at
    /// `q = 0.9` (0..0.9).
    pub glass_darkening: f32,
    /// Linear light the caustic ring adds to the ground at its peak (0..1).
    pub caustic_gain: f32,
    /// The caustic ring's radius, a share of `R` (0.1..0.9).
    pub ring_radius: f32,
    /// The caustic ring's Gaussian width, a share of `R` (0.02..0.5).
    pub ring_width: f32,
    /// The quad's half-extent across the light, in shadow radii; at least 1 so the whole shadow
    /// lies on it (1..2).
    pub decal_scale: f32,
    /// Lowest upward component of the light the shadow is cast with, bounding how far a low sun
    /// stretches it (0.05..1).
    pub min_light_up: f32,
}

impl Default for GlassShadowOptics {
    fn default() -> Self {
        Self {
            glass_darkening: 0.35,
            caustic_gain: 0.22,
            ring_radius: 0.6,
            ring_width: 0.15,
            decal_scale: 1.2,
            min_light_up: 0.15,
        }
    }
}

impl GlassShadowOptics {
    /// Validates finite numeric ranges before the values reach the decal's uniform.
    ///
    /// # Errors
    /// Returns the first invalid field's stable schema name, prefixed `glass_shadow.`.
    pub fn validate(&self) -> Result<(), OpticsError> {
        for (name, value, min, max) in [
            (
                "glass_shadow.glass_darkening",
                self.glass_darkening,
                0.0,
                0.9,
            ),
            ("glass_shadow.caustic_gain", self.caustic_gain, 0.0, 1.0),
            ("glass_shadow.ring_radius", self.ring_radius, 0.1, 0.9),
            ("glass_shadow.ring_width", self.ring_width, 0.02, 0.5),
            ("glass_shadow.decal_scale", self.decal_scale, 1.0, 2.0),
            ("glass_shadow.min_light_up", self.min_light_up, 0.05, 1.0),
        ] {
            if !value.is_finite() || value < min || value > max {
                return Err(OpticsError::Invalid(name));
            }
        }
        Ok(())
    }

    /// The profile row of the decal's uniform: darkening, caustic gain, ring radius and width.
    #[must_use]
    pub fn profile(&self) -> Vec4 {
        Vec4::new(
            self.glass_darkening,
            self.caustic_gain,
            self.ring_radius,
            self.ring_width,
        )
    }
}

impl Default for BubbleOptics {
    fn default() -> Self {
        Self {
            media_exposure_stops: 0.0,
            reflectance: 0.04,
            fresnel_power: 5.0,
            reflection_strength: 0.85,
            glare_roughness: 0.22,
            glare_strength: 1.5,
            hit_strength: 0.8,
            hit_spread_radians: 0.55,
            selection_strength: 0.7,
            shell_alpha: 0.94,
            facing_strength: 0.55,
            attack_strength: 0.7,
            glass_shadow: GlassShadowOptics::default(),
        }
    }
}

impl BubbleOptics {
    /// Loads and validates an actual RON file; no fallback is substituted on failure.
    ///
    /// # Errors
    /// Returns a typed read, syntax, or numeric validation failure.
    pub fn load(path: &Path) -> Result<Self, OpticsError> {
        let source = std::fs::read_to_string(path).map_err(|source| OpticsError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let style: Self = ron::from_str(&source)?;
        style.validate()?;
        Ok(style)
    }

    /// Validates finite numeric ranges before settings reach a GPU uniform.
    ///
    /// # Errors
    /// Returns the first invalid field's stable schema name.
    pub fn validate(&self) -> Result<(), OpticsError> {
        for (name, value, min, max) in [
            ("media_exposure_stops", self.media_exposure_stops, -2.0, 2.0),
            ("reflectance", self.reflectance, 0.0, 0.2),
            ("fresnel_power", self.fresnel_power, 2.0, 12.0),
            ("reflection_strength", self.reflection_strength, 0.0, 2.0),
            ("glare_roughness", self.glare_roughness, 0.05, 1.0),
            ("glare_strength", self.glare_strength, 0.0, 4.0),
            ("hit_strength", self.hit_strength, 0.0, 2.0),
            ("hit_spread_radians", self.hit_spread_radians, 0.1, 1.5),
            ("selection_strength", self.selection_strength, 0.0, 2.0),
            ("shell_alpha", self.shell_alpha, 0.1, 1.0),
            ("facing_strength", self.facing_strength, 0.0, 2.0),
            ("attack_strength", self.attack_strength, 0.0, 2.0),
        ] {
            if !value.is_finite() || value < min || value > max {
                return Err(OpticsError::Invalid(name));
            }
        }
        self.glass_shadow.validate()
    }

    /// Packs the three authored parameter lanes; directions are supplied by the scene.
    #[must_use]
    pub fn uniform_lanes(&self) -> [Vec4; 3] {
        [
            Vec4::new(
                self.media_exposure_stops,
                self.reflectance,
                self.fresnel_power,
                self.reflection_strength,
            ),
            Vec4::new(
                self.glare_roughness,
                self.glare_strength,
                self.hit_strength,
                self.hit_spread_radians,
            ),
            Vec4::new(
                self.selection_strength,
                self.shell_alpha,
                self.facing_strength,
                self.attack_strength,
            ),
        ]
    }

    /// Applies authored settings and a world-space direction toward the primary light.
    pub fn apply(&self, uniform: &mut BubbleUniformGpu, light: Vec4) {
        let [media, glare, signals] = self.uniform_lanes();
        uniform.optics_media = media;
        uniform.optics_glare = glare;
        uniform.optics_signals = signals;
        uniform.optics_light = light;
    }
}

/// Installs strict runtime style loading and optical uniform updates after scene sync.
pub struct BubbleOpticsPlugin;

impl Plugin for BubbleOpticsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_style).add_systems(
            PostUpdate,
            sync_optics
                .after(TransformSystem::TransformPropagate)
                .after(VisibilitySystems::CheckVisibility),
        );
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn load_style(
    mut commands: Commands<'_, '_>,
    root: Res<'_, ResolvedAssetsRoot>,
    mut exit: EventWriter<'_, AppExit>,
) {
    match BubbleOptics::load(&root.as_path().join("catalog/bubble_optics.ron")) {
        Ok(style) => commands.insert_resource(style),
        Err(error) => {
            error!("{error}");
            exit.send(AppExit::error());
        }
    }
}

/// The directional lights the optics read: the light itself, where it points, whether it is
/// drawn this frame, and its render layers.
pub type OpticsLights<'w, 's> = Query<
    'w,
    's,
    (
        &'static DirectionalLight,
        &'static GlobalTransform,
        &'static ViewVisibility,
        Option<&'static RenderLayers>,
    ),
>;

/// The primary light of a mesh on `layers` (the default layer when `None`): the strongest
/// visible directional light sharing a layer with it, as the direction towards the light in
/// world space with its illuminance over 20 000 lux (clamped to 0..1) in `w`; straight up with
/// no illuminance when there is none. Explicit visibility and layer contracts mirror the
/// renderer's light extraction.
#[must_use]
pub fn primary_light(lights: &OpticsLights<'_, '_>, layers: Option<&RenderLayers>) -> Vec4 {
    let default_layers = RenderLayers::default();
    let layers = layers.unwrap_or(&default_layers);
    let strongest = lights
        .iter()
        .filter(|(_, _, visible, light_layers)| {
            visible.get() && layers.intersects(light_layers.unwrap_or(&default_layers))
        })
        .max_by(|a, b| a.0.illuminance.total_cmp(&b.0.illuminance));
    strongest.map_or(Vec4::new(0.0, 1.0, 0.0, 0.0), |(light, transform, _, _)| {
        let direction = *transform.back();
        direction.extend((light.illuminance / 20_000.0).clamp(0.0, 1.0))
    })
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn sync_optics(
    style: Option<Res<'_, BubbleOptics>>,
    lights: OpticsLights<'_, '_>,
    // The image of a bubble behind the terrain shares the bubble's material.
    handles: Query<
        '_,
        '_,
        (&MeshMaterial3d<BubbleDomeMaterial>, Option<&RenderLayers>),
        Without<crate::behind_terrain::BehindTerrainImage>,
    >,
    mut materials: ResMut<'_, Assets<BubbleDomeMaterial>>,
) {
    let Some(style) = style else {
        return;
    };
    let lanes = style.uniform_lanes();
    for (handle, layers) in &handles {
        let light = primary_light(&lights, layers);
        let Some(material) = materials.get(&handle.0) else {
            continue;
        };
        let uniform = &material.uniform;
        let changed = uniform.optics_media != lanes[0]
            || uniform.optics_glare != lanes[1]
            || uniform.optics_signals != lanes[2]
            || uniform.optics_light != light;
        // Assets::iter_mut marks every visited material modified. Check through an immutable
        // handle lookup first so unchanged and shared materials do not trigger extraction.
        if changed {
            if let Some(material) = materials.get_mut(&handle.0) {
                style.apply(&mut material.uniform, light);
            }
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic; each message states what it checks"
)]
mod tests {
    use super::*;

    /// U-GS3 (plan `2026-12-09-grey-backdrop-ml-matting` Amendment 4): the shipped file parses
    /// with its glass shadow block, which starts at the soap-film glass's values.
    #[test]
    fn the_shipped_optics_parse_with_their_glass_shadow() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog/bubble_optics.ron");
        let optics = BubbleOptics::load(&path).expect("the shipped optics load");
        assert_eq!(optics.glass_shadow, GlassShadowOptics::default());
    }

    /// U-GS3: each glass shadow field outside its range, or not finite, is refused by name.
    #[test]
    fn each_glass_shadow_field_out_of_range_is_refused_by_name() {
        type Field = fn(&mut GlassShadowOptics) -> &mut f32;
        let fields: [(&str, Field, f32, f32); 6] = [
            (
                "glass_shadow.glass_darkening",
                |o| &mut o.glass_darkening,
                -0.01,
                0.91,
            ),
            (
                "glass_shadow.caustic_gain",
                |o| &mut o.caustic_gain,
                -0.01,
                1.01,
            ),
            (
                "glass_shadow.ring_radius",
                |o| &mut o.ring_radius,
                0.09,
                0.91,
            ),
            ("glass_shadow.ring_width", |o| &mut o.ring_width, 0.01, 0.51),
            (
                "glass_shadow.decal_scale",
                |o| &mut o.decal_scale,
                0.99,
                2.01,
            ),
            (
                "glass_shadow.min_light_up",
                |o| &mut o.min_light_up,
                0.04,
                1.01,
            ),
        ];
        for (name, field, below, above) in fields {
            for value in [below, above, f32::NAN, f32::INFINITY] {
                let mut optics = BubbleOptics::default();
                *field(&mut optics.glass_shadow) = value;
                match optics.validate() {
                    Err(OpticsError::Invalid(refused)) => assert_eq!(refused, name, "{value}"),
                    other => panic!("{name} = {value} gave {other:?}"),
                }
            }
        }
        assert!(BubbleOptics::default().validate().is_ok());
    }

    /// A file without the glass shadow block is refused: no value is assumed.
    #[test]
    fn optics_without_a_glass_shadow_block_are_refused() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog/bubble_optics.ron");
        let source = std::fs::read_to_string(path).expect("the shipped optics are readable");
        let start = source
            .find("glass_shadow")
            .expect("the shipped file has the block");
        let cut = format!("{})", &source[..start]);
        assert!(ron::from_str::<BubbleOptics>(&cut).is_err());
    }
}
