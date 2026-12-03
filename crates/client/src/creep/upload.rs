//! The creep coverage's way to the GPU: the changed rows extracted, written in place into the
//! texture the terrain and the minimap sample (plan `2026-12-02-creep` §4: "uploaded by dirty
//! rectangle").
//!
//! # Responsibility
//! - **Extraction.** [`extract_creep_coverage`] mirrors the main world's [`CreepCoverage`] into
//!   [`ExtractedCreepCoverage`] when the coverage's generation moved: only the rows the latest
//!   generation changed ([`CreepCoverage::dirty_rows`]) when it moved by one, every row
//!   otherwise. The rows not yet written accumulate until the upload writes them.
//! - **Upload.** [`upload_creep_coverage`] writes the accumulated rows into the image's
//!   [`GpuImage`] texture with one `queue.write_texture` of that band of rows, and every row
//!   when the image or its texture changed (a new battle's terrain).
//!
//! # How it fits
//! The coverage's image is a render-world asset (`terrain::create_creep_coverage_image`): Bevy
//! uploads it once and moves it out of the main world, so nothing ever re-adds or modifies it and
//! Bevy never uploads it again. The terrain material and the minimap bind the same [`GpuImage`],
//! so a write here is what the next frame samples; no bind group changes.
//!
//! # Invariants
//! - No GPU resource is created here. [`CreepUploadEvidence`] counts the writes, the rows written
//!   and the distinct textures written, so tests can prove the steady state writes only changed
//!   rows in place into the one texture Bevy created.
//! - A coverage whose size differs from its image is not written: the bytes wait for the image of
//!   their map.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    Extent3d, ImageCopyTexture, ImageDataLayout, Origin3d, TextureAspect, TextureId,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSet};

use crate::battle_pipeline::creep_coverage::{CreepCoverage, RowRange};
use crate::terrain::TerrainFieldImages;

/// What the upload wrote, shared between the main and render worlds.
#[derive(Resource, Clone, Debug, Default)]
pub struct CreepUploadEvidence(Arc<UploadCounters>);

/// The counters behind [`CreepUploadEvidence`].
#[derive(Debug, Default)]
struct UploadCounters {
    uploads: AtomicU64,
    rows: AtomicU64,
    textures: AtomicU64,
}

impl CreepUploadEvidence {
    /// Writes of coverage rows into the texture so far.
    #[must_use]
    pub fn uploads(&self) -> u64 {
        self.0.uploads.load(Ordering::Relaxed)
    }

    /// Map rows written so far, over every upload.
    #[must_use]
    pub fn rows(&self) -> u64 {
        self.0.rows.load(Ordering::Relaxed)
    }

    /// Distinct GPU textures the coverage was written into so far: one per battle's terrain.
    #[must_use]
    pub fn textures(&self) -> u64 {
        self.0.textures.load(Ordering::Relaxed)
    }
}

/// Installs the evidence in the main world, and extraction and upload in the render world when
/// one exists (a renderer-less test app has none).
pub(super) fn build_upload(app: &mut App) {
    let evidence = CreepUploadEvidence::default();
    app.insert_resource(evidence.clone());
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .insert_resource(evidence)
        .init_resource::<ExtractedCreepCoverage>()
        .init_resource::<CreepCoverageGpu>()
        .add_systems(ExtractSchedule, extract_creep_coverage)
        .add_systems(
            Render,
            upload_creep_coverage.in_set(RenderSet::PrepareResources),
        );
}

/// The main world's coverage as the render world last saw it.
#[derive(Resource, Debug, Default)]
pub struct ExtractedCreepCoverage {
    /// The terrain's creep coverage image, if a terrain exists.
    image: Option<AssetId<Image>>,
    /// Map width and height in cells.
    size: UVec2,
    /// The coverage's shown bytes, row-major.
    levels: Vec<u8>,
    /// The coverage's generation the bytes are from; `0` before the first.
    generation: u64,
    /// Rows extracted and not yet written to the texture.
    pending: Option<RowRange>,
}

/// Mirrors the coverage, copying only the rows its latest generation changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn extract_creep_coverage(
    coverage: Extract<'_, '_, Option<Res<'_, CreepCoverage>>>,
    images: Extract<'_, '_, Option<Res<'_, TerrainFieldImages>>>,
    mut extracted: ResMut<'_, ExtractedCreepCoverage>,
) {
    let extracted = extracted.as_mut();
    extracted.image = images.as_deref().map(|images| images.creep_coverage.id());
    let Some(coverage) = coverage.as_deref() else {
        return;
    };
    if extracted.generation == coverage.generation() {
        return;
    }
    let size = coverage.size();
    let width = size.x as usize;
    let levels = coverage.levels();
    let next = extracted.generation + 1 == coverage.generation()
        && extracted.size == size
        && extracted.levels.len() == levels.len();
    match (next, coverage.dirty_rows()) {
        (true, Some((first, last))) => {
            let start = first as usize * width;
            let end = ((last as usize + 1) * width).min(levels.len());
            if let (Some(to), Some(from)) =
                (extracted.levels.get_mut(start..end), levels.get(start..end))
            {
                to.copy_from_slice(from);
            }
            extracted.pending = Some(match extracted.pending {
                Some((a, b)) => (a.min(first), b.max(last)),
                None => (first, last),
            });
        }
        (true, None) => {}
        (false, _) => {
            // Clearing keeps the capacity, so once it holds a map's cells this allocates nothing.
            extracted.levels.clear();
            extracted.levels.extend_from_slice(levels);
            extracted.size = size;
            extracted.pending = (size.y > 0).then(|| (0, size.y - 1));
        }
    }
    extracted.generation = coverage.generation();
}

/// What the render world last wrote into: the image and its texture.
#[derive(Resource, Debug, Default)]
pub struct CreepCoverageGpu {
    written: Option<(AssetId<Image>, TextureId)>,
}

// PERFORMANCE RATIONALE:
// Why: Creep changes every few ticks while a base's creep grows or recedes, and each change
// blends over a second of frames; re-adding or modifying an `Image` asset makes Bevy clone its
// bytes into the render world and create a new texture and bind group.
// What: The image is a render-world asset uploaded once; only the band of rows that changed is
// rewritten in place from the retained extracted bytes with one `queue.write_texture`.
// Trade-off: A render-world system tied to the `GpuImage` layout (an `R8Unorm` texture of the
// map's size, one byte per texel, rows unpadded) instead of the asset API, and a band of whole
// rows rather than a tight rectangle.
/// Writes the extracted rows not yet written into the image's texture, and every row when the
/// image or its texture changed.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn upload_creep_coverage(
    queue: Res<'_, RenderQueue>,
    images: Res<'_, RenderAssets<GpuImage>>,
    mut extracted: ResMut<'_, ExtractedCreepCoverage>,
    mut gpu: ResMut<'_, CreepCoverageGpu>,
    evidence: Res<'_, CreepUploadEvidence>,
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
    let rows = if gpu.written == Some((id, texture)) {
        extracted.pending
    } else {
        if gpu.written.map(|(_, written)| written) != Some(texture) {
            evidence.0.textures.fetch_add(1, Ordering::Relaxed);
        }
        Some((0, size.y - 1))
    };
    gpu.written = Some((id, texture));
    let Some((first, last)) = rows else {
        return;
    };
    let start = first as usize * size.x as usize;
    let end = (last as usize + 1) * size.x as usize;
    let Some(bytes) = extracted.levels.get(start..end) else {
        return;
    };
    let height = last - first + 1;
    queue.write_texture(
        ImageCopyTexture {
            texture: &image.texture,
            mip_level: 0,
            origin: Origin3d {
                x: 0,
                y: first,
                z: 0,
            },
            aspect: TextureAspect::All,
        },
        bytes,
        ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(size.x),
            rows_per_image: Some(height),
        },
        Extent3d {
            width: size.x,
            height,
            depth_or_array_layers: 1,
        },
    );
    evidence.0.uploads.fetch_add(1, Ordering::Relaxed);
    evidence
        .0
        .rows
        .fetch_add(u64::from(height), Ordering::Relaxed);
    extracted.pending = None;
}
