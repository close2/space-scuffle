//! The fog field's way to the GPU: extracted on change, written in place into the texture the
//! terrain samples (plan `2026-12-02-fog-of-war-presentation` D-8).
//!
//! # Responsibility
//! - **Extraction.** [`extract_fog_field`] mirrors the main world's
//!   [`FogField`] into [`ExtractedFogField`], copying the bytes into a retained vector only when
//!   the field's generation moved, and names the field's image from
//!   [`TerrainFieldImages`].
//! - **Upload.** [`upload_fog_field`] writes those bytes into the image's [`GpuImage`] texture
//!   with `queue.write_texture`, once per new generation, and again only if the image or its
//!   texture changed (a new battle's terrain).
//!
//! # How it fits
//! The field's image is a render-world asset (`terrain::create_fog_field_image`): Bevy uploads
//! it once and moves it out of the main world, so nothing ever re-adds or modifies it and Bevy
//! never uploads it again. The terrain material binds the same [`GpuImage`], so a write here is
//! what the next frame's terrain samples; no bind group changes.
//!
//! # Invariants
//! - No GPU resource is created here. [`FogUploadEvidence`] counts the writes and the distinct
//!   textures written, so tests can prove the steady state writes in place into the one texture
//!   Bevy created (F-4).
//! - A field whose size differs from its image is not written: the bytes wait for the image of
//!   their map.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, ImageDataLayout, TextureId};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSet};

use crate::battle_pipeline::fog_field::FogField;
use crate::terrain::TerrainFieldImages;

/// What the upload wrote, shared between the main and render worlds.
#[derive(Resource, Clone, Debug, Default)]
pub struct FogUploadEvidence(Arc<UploadCounters>);

/// The counters behind [`FogUploadEvidence`].
#[derive(Debug, Default)]
struct UploadCounters {
    uploads: AtomicU64,
    textures: AtomicU64,
}

impl FogUploadEvidence {
    /// Writes of the field into its texture so far.
    #[must_use]
    pub fn uploads(&self) -> u64 {
        self.0.uploads.load(Ordering::Relaxed)
    }

    /// Distinct GPU textures the field was written into so far: one per battle's terrain.
    #[must_use]
    pub fn textures(&self) -> u64 {
        self.0.textures.load(Ordering::Relaxed)
    }
}

/// Installs the evidence in the main world, and extraction and upload in the render world when
/// one exists (a renderer-less test app has none).
pub(super) fn build_upload(app: &mut App) {
    let evidence = FogUploadEvidence::default();
    app.insert_resource(evidence.clone());
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .insert_resource(evidence)
        .init_resource::<ExtractedFogField>()
        .init_resource::<FogFieldGpu>()
        .add_systems(ExtractSchedule, extract_fog_field)
        .add_systems(Render, upload_fog_field.in_set(RenderSet::PrepareResources));
}

/// The main world's field as the render world last saw it.
#[derive(Resource, Debug, Default)]
pub struct ExtractedFogField {
    /// The terrain's fog field image, if a terrain exists.
    image: Option<AssetId<Image>>,
    /// Map width and height in cells.
    size: UVec2,
    /// The field's bytes, row-major.
    levels: Vec<u8>,
    /// The field's generation the bytes are from; `0` before the first.
    generation: u64,
}

/// Mirrors the field, copying its bytes only when its generation moved.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn extract_fog_field(
    field: Extract<'_, '_, Option<Res<'_, FogField>>>,
    images: Extract<'_, '_, Option<Res<'_, TerrainFieldImages>>>,
    mut extracted: ResMut<'_, ExtractedFogField>,
) {
    let extracted = extracted.as_mut();
    extracted.image = images.as_deref().map(|images| images.fog_field.id());
    let Some(field) = field.as_deref() else {
        return;
    };
    if extracted.generation != field.generation() {
        // Clearing keeps the capacity, so once it holds a map's cells this allocates nothing.
        extracted.levels.clear();
        extracted.levels.extend_from_slice(field.levels());
        extracted.size = field.size();
        extracted.generation = field.generation();
    }
}

/// What the render world last wrote: the image, its texture and the field's generation.
#[derive(Resource, Debug, Default)]
pub struct FogFieldGpu {
    written: Option<(AssetId<Image>, TextureId, u64)>,
}

// PERFORMANCE RATIONALE:
// Why: The field changes up to 25 times a second, and re-adding or modifying an `Image` asset
// makes Bevy clone its bytes into the render world and create a new texture and bind group.
// What: The image is a render-world asset uploaded once; its texels are rewritten in place from
// the retained extracted bytes with one `queue.write_texture` per new generation.
// Trade-off: A render-world system tied to the `GpuImage` layout (an `R8Unorm` texture of the
// map's size, one byte per texel, rows unpadded) instead of the asset API.
/// Writes the extracted field into its image's texture when the generation, the image or the
/// texture moved.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn upload_fog_field(
    queue: Res<'_, RenderQueue>,
    images: Res<'_, RenderAssets<GpuImage>>,
    extracted: Res<'_, ExtractedFogField>,
    mut gpu: ResMut<'_, FogFieldGpu>,
    evidence: Res<'_, FogUploadEvidence>,
) {
    let Some(id) = extracted.image else {
        return;
    };
    let Some(image) = images.get(id) else {
        return;
    };
    let size = extracted.size;
    let cells = size.x as usize * size.y as usize;
    if extracted.generation == 0
        || cells == 0
        || extracted.levels.len() != cells
        || image.size != size
    {
        return;
    }
    let texture = image.texture.id();
    let current = (id, texture, extracted.generation);
    if gpu.written == Some(current) {
        return;
    }
    if gpu.written.map(|(_, written, _)| written) != Some(texture) {
        evidence.0.textures.fetch_add(1, Ordering::Relaxed);
    }
    queue.write_texture(
        image.texture.as_image_copy(),
        &extracted.levels,
        ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(size.x),
            rows_per_image: Some(size.y),
        },
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    evidence.0.uploads.fetch_add(1, Ordering::Relaxed);
    gpu.written = Some(current);
}
