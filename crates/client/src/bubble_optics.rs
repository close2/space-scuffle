//! Validated, unit-agnostic glass optics and their render-extraction synchronization.
//!
//! The snapshot owns gameplay signals; this module owns authored presentation parameters.
//! One loaded resource updates existing uniform lanes after snapshot synchronization without
//! creating materials, changing media handles, or allocating in the per-frame update. The global
//! [`FilmOptics`] settings live in one shared [`GLASS_STYLE_BUFFER`] storage buffer written once at
//! load and on hot reload.

use crate::{BubbleDomeMaterial, BubbleUniformGpu, ResolvedAssetsRoot};
use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssetUsages, RenderAssets};
use bevy::render::render_resource::BufferUsages;
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::{GpuShaderStorageBuffer, ShaderStorageBuffer};
use bevy::render::view::{RenderLayers, VisibilitySystems};
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Fixed id of the shared glass-style storage buffer that every bubble material binds at
/// `@group(2) @binding(5)`.
///
/// The handle is weak: [`BubbleDomeMaterialPlugin`](crate::bubble_shader::BubbleDomeMaterialPlugin)
/// inserts the buffer under this id at plugin build and never removes it.
pub const GLASS_STYLE_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x61a5_571e_b0ff_e205_2026_1128_0000_0005);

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

/// Authored parameters of the physical soap-film glass (plan
/// `docs/plans/2026-11-28-natural-soap-film-glass.md` D-9).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilmOptics {
    /// Nominal soap-film thickness in nanometres (50..=2000).
    pub thickness_nm: f32,
    /// Swirl thickness variation share (0..=1).
    pub variation: f32,
    /// Gravity-drain thickness factor at the top pole (0.05..=5).
    pub drain_top: f32,
    /// Gravity-drain thickness factor at the bottom pole (0.05..=5).
    pub drain_bottom: f32,
    /// Schlick Fresnel reflectance F0 at normal incidence (0..=0.2).
    pub reflectance: f32,
    /// Thin-film interference reflectance gain (0..=16).
    pub gain: f32,
    /// Overall reflected environment intensity multiplier (0..=4).
    pub reflection_strength: f32,
    /// Back-wall inner reflection factor relative to front wall (0..=2).
    pub back_reflection: f32,
    /// Team hue tint and lower-glass glow cue strength (0..=3).
    pub team_cue: f32,
    /// Spherical inner lens warp share (0..=1).
    pub lens_warp: f32,
    /// Disc radii `(inner, outer)` over which media coverage fades (`0 <= inner < outer <= 1`).
    pub media_edge: (f32, f32),
    /// Scroll speeds of the two 3D swirl layers in cycles per second (`0..=5`).
    pub swirl_speeds: (f32, f32),
}

impl Default for FilmOptics {
    fn default() -> Self {
        Self {
            thickness_nm: 380.0,
            variation: 0.5,
            drain_top: 0.45,
            drain_bottom: 1.5,
            reflectance: 0.04,
            gain: 4.0,
            reflection_strength: 1.65,
            back_reflection: 0.85,
            team_cue: 1.0,
            lens_warp: 0.1,
            media_edge: (0.86, 0.97),
            swirl_speeds: (0.05, 0.11),
        }
    }
}

impl FilmOptics {
    /// Validates finite numeric ranges before settings reach [`GlassStyleGpu`].
    ///
    /// # Errors
    /// Returns the first invalid field's stable schema name.
    pub fn validate(&self) -> Result<(), OpticsError> {
        for (name, value, min, max) in [
            ("film.thickness_nm", self.thickness_nm, 50.0, 2000.0),
            ("film.variation", self.variation, 0.0, 1.0),
            ("film.drain_top", self.drain_top, 0.05, 5.0),
            ("film.drain_bottom", self.drain_bottom, 0.05, 5.0),
            ("film.reflectance", self.reflectance, 0.0, 0.2),
            ("film.gain", self.gain, 0.0, 16.0),
            (
                "film.reflection_strength",
                self.reflection_strength,
                0.0,
                4.0,
            ),
            ("film.back_reflection", self.back_reflection, 0.0, 2.0),
            ("film.team_cue", self.team_cue, 0.0, 3.0),
            ("film.lens_warp", self.lens_warp, 0.0, 1.0),
            ("film.media_edge.0", self.media_edge.0, 0.0, 1.0),
            ("film.media_edge.1", self.media_edge.1, 0.0, 1.0),
            ("film.swirl_speeds.0", self.swirl_speeds.0, 0.0, 5.0),
            ("film.swirl_speeds.1", self.swirl_speeds.1, 0.0, 5.0),
        ] {
            if !value.is_finite() || value < min || value > max {
                return Err(OpticsError::Invalid(name));
            }
        }
        if self.media_edge.0 >= self.media_edge.1 {
            return Err(OpticsError::Invalid("film.media_edge"));
        }
        Ok(())
    }
}

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// GPU storage buffer struct matching `struct GlassStyle` in `bubble_dome.wgsl` (std430, 64 bytes).
    // PERFORMANCE RATIONALE:
    // Why: Film settings are global across all bubbles; packing them into one shared 64-byte
    //      storage buffer written once at load/reload avoids growing every per-bubble 192-byte
    //      uniform or rewriting materials on reload.
    // What: Four `Vec4` rows (`repr(C)`, `Pod`, `ShaderType`), 64 bytes total, bound read-only
    //       at `@group(2) @binding(5)`.
    // Trade-off: Manual packing into four `Vec4` lanes so Rust `bytemuck` bytes and WGSL std430
    //            offsets match identically without runtime `encase` work.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable, ShaderType)]
    pub struct GlassStyleGpu {
        /// `thickness_nm`, `variation`, `drain_top`, `drain_bottom`.
        pub film_params: Vec4,
        /// `reflectance` (Schlick F0), `gain`, `reflection_strength`, `back_reflection`.
        pub reflect_params: Vec4,
        /// `team_cue`, `lens_warp`, `media_edge.0`, `media_edge.1`.
        pub cue_edge: Vec4,
        /// `swirl_speeds.0`, `swirl_speeds.1`, `pad0` (0.0), `pad1` (0.0).
        pub swirl_pad: Vec4,
    }
}
pub use gpu_layout::GlassStyleGpu;

impl Default for GlassStyleGpu {
    fn default() -> Self {
        Self::from(&FilmOptics::default())
    }
}

impl From<&FilmOptics> for GlassStyleGpu {
    fn from(film: &FilmOptics) -> Self {
        Self {
            film_params: Vec4::new(
                film.thickness_nm,
                film.variation,
                film.drain_top,
                film.drain_bottom,
            ),
            reflect_params: Vec4::new(
                film.reflectance,
                film.gain,
                film.reflection_strength,
                film.back_reflection,
            ),
            cue_edge: Vec4::new(
                film.team_cue,
                film.lens_warp,
                film.media_edge.0,
                film.media_edge.1,
            ),
            swirl_pad: Vec4::new(film.swirl_speeds.0, film.swirl_speeds.1, 0.0, 0.0),
        }
    }
}

/// Builds the shared [`GLASS_STYLE_BUFFER`] asset initialized to [`GlassStyleGpu::default`].
#[must_use]
pub fn glass_style_buffer_asset() -> ShaderStorageBuffer {
    let initial = GlassStyleGpu::default();
    let mut buffer =
        ShaderStorageBuffer::new(bytemuck::bytes_of(&initial), RenderAssetUsages::default());
    buffer.buffer_description.label = Some("glass_style");
    buffer.buffer_description.usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    buffer
}

/// Generic optical settings, independent of creature identities and simulation balance.
#[derive(Debug, Clone, Resource, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BubbleOptics {
    /// Exposure of already-linearized video, in stops (-2..2).
    pub media_exposure_stops: f32,
    /// Peak localized damage response (0..2).
    pub hit_strength: f32,
    /// Hull response angular half-width in radians (0.1..1.5).
    pub hit_spread_radians: f32,
    /// Linear selection rim intensity (0..2).
    pub selection_strength: f32,
    /// Linear facing indicator intensity (0..2).
    pub facing_strength: f32,
    /// Linear attack aperture intensity (0..2).
    pub attack_strength: f32,
    /// Global soap-film glass style parameters delivered via [`GLASS_STYLE_BUFFER`].
    pub film: FilmOptics,
}

impl Default for BubbleOptics {
    fn default() -> Self {
        Self {
            media_exposure_stops: 0.0,
            hit_strength: 0.8,
            hit_spread_radians: 0.55,
            selection_strength: 0.7,
            facing_strength: 0.55,
            attack_strength: 0.7,
            film: FilmOptics::default(),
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

    /// Validates finite numeric ranges before settings reach GPU buffers.
    ///
    /// # Errors
    /// Returns the first invalid field's stable schema name.
    pub fn validate(&self) -> Result<(), OpticsError> {
        for (name, value, min, max) in [
            ("media_exposure_stops", self.media_exposure_stops, -2.0, 2.0),
            ("hit_strength", self.hit_strength, 0.0, 2.0),
            ("hit_spread_radians", self.hit_spread_radians, 0.1, 1.5),
            ("selection_strength", self.selection_strength, 0.0, 2.0),
            ("facing_strength", self.facing_strength, 0.0, 2.0),
            ("attack_strength", self.attack_strength, 0.0, 2.0),
        ] {
            if !value.is_finite() || value < min || value > max {
                return Err(OpticsError::Invalid(name));
            }
        }
        self.film.validate()
    }

    /// Packs the three per-material optical parameter lanes; retired glass lanes are zeroed
    /// so `BubbleUniformGpu` keeps its 192-byte layout and offsets unchanged.
    #[must_use]
    pub fn uniform_lanes(&self) -> [Vec4; 3] {
        [
            Vec4::new(self.media_exposure_stops, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 0.0, self.hit_strength, self.hit_spread_radians),
            Vec4::new(
                self.selection_strength,
                0.0,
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

/// Installs strict runtime style loading, optical uniform updates, and one-shot storage upload.
pub struct BubbleOpticsPlugin;

impl Plugin for BubbleOpticsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_style).add_systems(
            PostUpdate,
            sync_optics
                .after(TransformSystem::TransformPropagate)
                .after(VisibilitySystems::CheckVisibility),
        );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(ExtractSchedule, upload_glass_style_system);
        }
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

/// Returns the next [`GlassStyleGpu`] to upload to [`GLASS_STYLE_BUFFER`] if `film` differs from
/// `uploaded`, leaving `uploaded` unchanged until the GPU buffer write succeeds.
#[must_use]
pub fn pending_glass_style_upload(
    uploaded: Option<GlassStyleGpu>,
    film: &FilmOptics,
) -> Option<GlassStyleGpu> {
    let next = GlassStyleGpu::from(film);
    (uploaded != Some(next)).then_some(next)
}

/// Writes [`GlassStyleGpu`] into [`GLASS_STYLE_BUFFER`] once at load and on hot reload.
// PERFORMANCE RATIONALE:
// Why: Modifying the `ShaderStorageBuffer` asset would recreate the GPU buffer and invalidate every
//      prepared material bind group.
// What: Extraction compares the packed 64-byte `GlassStyleGpu` against `Local` and calls
//       `Queue::write_buffer` in place only when it changes (zero per-frame writes in steady state).
// Trade-off: CPU asset bytes remain at the default style; GPU buffer holds the live authored style.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn upload_glass_style_system(
    style: Extract<'_, '_, Option<Res<'_, BubbleOptics>>>,
    buffers: Res<'_, RenderAssets<GpuShaderStorageBuffer>>,
    queue: Res<'_, RenderQueue>,
    mut uploaded: Local<'_, Option<GlassStyleGpu>>,
) {
    let Some(style) = style.as_ref() else {
        return;
    };
    let Some(next) = pending_glass_style_upload(*uploaded, &style.film) else {
        return;
    };
    let Some(gpu) = buffers.get(GLASS_STYLE_BUFFER.id()) else {
        return;
    };
    queue.write_buffer(&gpu.buffer, 0, bytemuck::bytes_of(&next));
    *uploaded = Some(next);
}

// Explicit visibility/layer contracts mirror the renderer light extraction inputs.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn sync_optics(
    style: Option<Res<'_, BubbleOptics>>,
    lights: Query<
        '_,
        '_,
        (
            &DirectionalLight,
            &GlobalTransform,
            &ViewVisibility,
            Option<&RenderLayers>,
        ),
    >,
    handles: Query<'_, '_, (&MeshMaterial3d<BubbleDomeMaterial>, Option<&RenderLayers>)>,
    mut materials: ResMut<'_, Assets<BubbleDomeMaterial>>,
) {
    let Some(style) = style else {
        return;
    };
    let lanes = style.uniform_lanes();
    let default_layers = RenderLayers::default();
    for (handle, layers) in &handles {
        let layers = layers.unwrap_or(&default_layers);
        let strongest = lights
            .iter()
            .filter(|(_, _, visible, light_layers)| {
                visible.get() && layers.intersects(light_layers.unwrap_or(&default_layers))
            })
            .max_by(|a, b| a.0.illuminance.total_cmp(&b.0.illuminance));
        let light = strongest.map_or(Vec4::new(0.0, 1.0, 0.0, 0.0), |(light, transform, _, _)| {
            let direction = *transform.back();
            direction.extend((light.illuminance / 20_000.0).clamp(0.0, 1.0))
        });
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
