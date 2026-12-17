//! Temporary KTX2 GPU files for the client's tests (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, WP2): no shipped atlas has a GPU file until
//! the converted set is committed (work package 1b), so tests encode their own.
//!
//! # Responsibility
//! [`encode`] builds a texture array exactly as the baker's `encode-gpu` lays one out, with the
//! baker's own pieces: each frame's mip chain ([`mips::mip_chain`], premultiplied linear box
//! filter, down to 4 texels), each level BC7-encoded ([`encode_bc7`]) or kept as RGBA8, the
//! levels level by level with the layers in order, and the key/value data the client admits by
//! (`ss.format`, `ss.source_png_sha256`, `ss.content_rect` of the whole frame, `ss.encoder`,
//! `ss.mip_filter`, and `ss.fallback` on an RGBA8 file). [`write`] writes it Zstandard
//! supercompressed with the baker's KTX2 writer. Tests change a key, a layer or the format
//! afterwards to make the refusals they check.
//!
//! # How it fits
//! `runtime_media_tests.rs` admits such files in temporary bundles, `media_alpha_gpu_tests.rs`
//! samples one on the GPU and compares it with its CPU decode, and `client::media`'s unit tests
//! include this file for the device rule. Nothing is written under `assets/`.

use asset_baker::gpu_texture::{
    encode_bc7,
    ktx2_file::{self, Supercompression, TextureArray, TextureFormat},
    mips, ENCODER, GPU_FORMAT_VERSION, KEY_CONTENT_RECT, KEY_ENCODER, KEY_FALLBACK, KEY_FORMAT,
    KEY_MIP_FILTER, KEY_SOURCE_PNG, MIP_FILTER,
};
use image::RgbaImage;
use std::collections::BTreeMap;
use std::path::Path;

/// Result of the fixture helpers.
pub type FixtureResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Encodes `frames` (equal sizes, one layer each) as a `format` texture array naming the
/// master `master_sha256`, as the baker would.
///
/// # Errors
/// An empty frame list, or a level the BC7 encoder refuses.
pub fn encode(
    frames: &[RgbaImage],
    format: TextureFormat,
    master_sha256: &str,
) -> FixtureResult<TextureArray> {
    let first = frames
        .first()
        .ok_or("a GPU file needs at least one frame")?;
    let (width, height) = first.dimensions();
    let chains: Vec<Vec<RgbaImage>> = frames.iter().map(mips::mip_chain).collect();
    let mut levels = Vec::new();
    for level in 0..chains[0].len() {
        let mut data = Vec::new();
        for chain in &chains {
            match format {
                TextureFormat::Bc7Srgb => data.extend(encode_bc7(&chain[level])?),
                TextureFormat::Rgba8Srgb => data.extend_from_slice(chain[level].as_raw()),
            }
        }
        levels.push(data);
    }
    let mut key_values = BTreeMap::from([
        (KEY_FORMAT.to_string(), GPU_FORMAT_VERSION.to_string()),
        (KEY_SOURCE_PNG.to_string(), master_sha256.to_string()),
        (KEY_ENCODER.to_string(), ENCODER.to_string()),
        (KEY_MIP_FILTER.to_string(), MIP_FILTER.to_string()),
        (
            KEY_CONTENT_RECT.to_string(),
            format!("0 0 {width} {height}"),
        ),
    ]);
    if format == TextureFormat::Rgba8Srgb {
        key_values.insert(KEY_FALLBACK.to_string(), "owner".to_string());
    }
    Ok(TextureArray {
        format,
        width,
        height,
        layers: u32::try_from(frames.len())?,
        levels,
        key_values,
    })
}

/// Writes `texture` to `path` as the baker does (Zstandard supercompression).
///
/// # Errors
/// The writer's refusal of a malformed array, or the file write.
pub fn write(path: &Path, texture: &TextureArray) -> FixtureResult<()> {
    std::fs::write(
        path,
        ktx2_file::write(texture, Supercompression::Zstandard)?,
    )?;
    Ok(())
}

/// `count` distinct `size`-texel frames with straight alpha: a colour gradient per layer inside
/// a disc with a soft rim, transparent outside, so every mip level, the edge and the layer
/// matter when sampled. Colours stay at least 32 / 255 so that sRGB comparisons are not
/// dominated by the steep start of the curve.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "frame sides and colours of a small test fixture, all far inside each type's range"
)]
pub fn frames(size: u32, count: u32) -> Vec<RgbaImage> {
    (0..count)
        .map(|layer| {
            RgbaImage::from_fn(size, size, |x, y| {
                let centre = size as f32 / 2.0;
                let distance =
                    ((x as f32 + 0.5 - centre).powi(2) + (y as f32 + 0.5 - centre).powi(2)).sqrt();
                let rim = (centre * 0.85 - distance).clamp(0.0, 4.0) / 4.0;
                let span = 160.0 / size as f32;
                image::Rgba([
                    (40.0 + span * x as f32) as u8,
                    (32 + (layer * 70) % 200) as u8,
                    (220.0 - span * y as f32) as u8,
                    (rim * 255.0).round() as u8,
                ])
            })
        })
        .collect()
}
