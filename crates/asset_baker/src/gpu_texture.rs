//! GPU texture files of flipbook atlases: KTX2, BC7 sRGB, a full mip chain, derived from the
//! PNG master (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2, D-3, D-7, §6.1).
//!
//! # Responsibility
//! - [`encode_atlas`] reads `<atlas>.png` and `<atlas>.flipbook.ron`, cuts the strip into its
//!   frames, derives each frame's mip chain ([`mips::mip_chain`]), encodes every level with
//!   BC7 ([`ENCODER`]) and writes `<atlas>.ktx2` with the key/value data of §6.1.
//! - [`check_atlas`] reads a shipped `<atlas>.ktx2` and refuses one whose digest, layer count,
//!   size, level count, format or key/value data do not match its master and manifest; with
//!   bars it decodes every layer's level 0 and measures it against the master's frame
//!   ([`bars`], D-7).
//! - [`encode_atlas_bytes_match`] re-encodes and compares bytes: the encoder ([`ENCODER`]) is
//!   deterministic across machines, so `encode-gpu --check --exact` holds anywhere.
//!
//! # How it fits
//! The `encode-gpu` command runs these over one atlas or every atlas of a directory;
//! `bake-unit-videos`, `rebake` and the mode bake write the KTX2 after the PNG;
//! `placeholders install` copies its donor's. The client reads the files (WP2) and admits one
//! only when `ss.source_png_blake3` is the PNG's digest.
//!
//! # Invariants
//! - The PNG master, manifest and provenance stay the audited truth; the KTX2 is derived and
//!   checked by decoding, never edited.
//! - Until plan WP5 trims, `ss.content_rect` holds the whole frame; the rectangle D-3 computes
//!   is reported ([`EncodeOutcome::trim`]) but not applied.

pub mod bars;
pub mod ktx2_file;
pub mod mips;

use crate::manifest::FlipbookAtlasMeta;
use bars::{decode_level, ErrorSums, VisualBars, VisualReport};
use image::RgbaImage;
use ktx2_file::{Bc7Array, Ktx2Error, Supercompression};
use mips::ContentRect;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// File extension of the GPU texture beside `<atlas>.png`.
pub const GPU_TEXTURE_EXTENSION: &str = "ktx2";
/// Version of this file layout and key set (`ss.format`).
pub const GPU_FORMAT_VERSION: u32 = 1;
/// Key of the layout version.
pub const KEY_FORMAT: &str = "ss.format";
/// Key of the BLAKE3 digest (hex) of the PNG master the file was derived from.
pub const KEY_SOURCE_PNG: &str = "ss.source_png_blake3";
/// Key of the encoder: crate, version and profile.
pub const KEY_ENCODER: &str = "ss.encoder";
/// Key of the mip filter.
pub const KEY_MIP_FILTER: &str = "ss.mip_filter";
/// Key of the content rectangle, `x y width height` in frame pixels.
pub const KEY_CONTENT_RECT: &str = "ss.content_rect";
/// The KTX2 writer key the specification recommends.
pub const KEY_WRITER: &str = "KTXwriter";
/// The encoder this module runs: `texture-compressor`'s BC7 at its `Quality` preset with
/// straight alpha (the colour of every texel is scored, as filtering reads it). The crate is
/// pure Rust and gives the same bytes on every SIMD level and machine, so a file is
/// reproducible from its PNG like the PNG from its clips.
pub const ENCODER: &str = "texture-compressor 0.2.4 bc7 quality straight";
/// The mip filter of [`mips::mip_chain`].
pub const MIP_FILTER: &str = "box-premultiplied-linear";
/// The supercompression of shipped files: Zstandard, since WP1 measured it saving far more
/// than the plan's 10 % threshold over the shipped atlases (D-2; evidence
/// `docs/evidence/2026-12-16-flipbook-media-memory.md`, WP1).
pub const SUPERCOMPRESSION: Supercompression = Supercompression::Zstandard;

/// Errors of encoding or checking an atlas's GPU texture.
#[derive(Debug, thiserror::Error)]
pub enum GpuTextureError {
    /// A file could not be read or written.
    #[error("I/O error on '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The PNG master could not be decoded.
    #[error("cannot decode '{path}': {source}")]
    Image {
        /// The PNG.
        path: PathBuf,
        /// The underlying error.
        source: image::ImageError,
    },
    /// The encoder refused a level.
    #[error("atlas '{atlas}': BC7 encoding failed: {source}")]
    Encode {
        /// The atlas name.
        atlas: String,
        /// The encoder's error.
        source: texture_compressor::Error,
    },
    /// The manifest could not be loaded, or the strip does not match it.
    #[error("atlas '{atlas}': {reason}")]
    Atlas {
        /// The atlas name.
        atlas: String,
        /// What is wrong.
        reason: String,
    },
    /// The KTX2 file is malformed or not of this project's format.
    #[error("'{path}': {source}")]
    Container {
        /// The KTX2 file.
        path: PathBuf,
        /// The container error.
        source: Ktx2Error,
    },
    /// The KTX2 file does not match its master or manifest (stale or foreign).
    #[error("'{path}' does not match its atlas: {reason}")]
    Mismatch {
        /// The KTX2 file.
        path: PathBuf,
        /// The first difference found.
        reason: String,
    },
    /// The decoded file misses a visual bar of D-7.
    #[error("'{path}' misses the visual bars: {}", misses.join("; "))]
    Bars {
        /// The KTX2 file.
        path: PathBuf,
        /// The bars missed.
        misses: Vec<String>,
        /// The measurement.
        report: VisualReport,
    },
}

/// How [`encode_atlas`] encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeOptions {
    /// Worker threads (frames are encoded in parallel).
    pub threads: NonZeroUsize,
    /// The supercompression of the levels.
    pub supercompression: Supercompression,
    /// The trim margin exponent of the reported content rectangle (`media_style.ron`
    /// `frame_budget.trim_margin_mip`).
    pub trim_margin_mip: u32,
}

/// What [`encode_atlas`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeOutcome {
    /// The KTX2 file.
    pub path: PathBuf,
    /// Bytes of the file.
    pub file_bytes: u64,
    /// Bytes of every level uncompressed (what the GPU holds).
    pub level_bytes: u64,
    /// Array layers (frames).
    pub layers: u32,
    /// Side of a frame in pixels.
    pub frame_size: u32,
    /// The content rectangle D-3 computes (not yet applied, see the module docs).
    pub trim: ContentRect,
}

/// What [`check_atlas`] found for a file that passed.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOutcome {
    /// The KTX2 file.
    pub path: PathBuf,
    /// The measurement against the master, when bars were asked for.
    pub report: Option<VisualReport>,
}

/// The path of the GPU texture of `atlas` in `dir`: `<dir>/<atlas>.ktx2`.
#[must_use]
pub fn gpu_texture_path(dir: &Path, atlas: &str) -> PathBuf {
    dir.join(format!("{atlas}.{GPU_TEXTURE_EXTENSION}"))
}

/// The names of every atlas in `dir` (every `<name>.flipbook.ron`), sorted.
///
/// # Errors
/// [`GpuTextureError::Io`] when the directory cannot be listed.
pub fn atlas_names(dir: &Path) -> Result<Vec<String>, GpuTextureError> {
    let io = |source| GpuTextureError::Io {
        path: dir.to_path_buf(),
        source,
    };
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        if let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".flipbook.ron")) {
            names.push(stem.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// A master read from disk: manifest, frames and the PNG's digest.
struct Master {
    meta: FlipbookAtlasMeta,
    frames: Vec<RgbaImage>,
    digest: String,
}

/// Reads `<atlas>.png` and `<atlas>.flipbook.ron` from `dir` and cuts the strip into frames.
fn load_master(dir: &Path, atlas: &str) -> Result<Master, GpuTextureError> {
    let invalid = |reason: String| GpuTextureError::Atlas {
        atlas: atlas.to_string(),
        reason,
    };
    let meta = FlipbookAtlasMeta::load_from_ron(&dir.join(format!("{atlas}.flipbook.ron")))
        .map_err(|error| invalid(error.to_string()))?;
    let png = dir.join(format!("{atlas}.png"));
    let bytes = std::fs::read(&png).map_err(|source| GpuTextureError::Io {
        path: png.clone(),
        source,
    })?;
    let digest = blake3::hash(&bytes).to_hex().to_string();
    let strip = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .map_err(|source| GpuTextureError::Image {
            path: png.clone(),
            source,
        })?
        .into_rgba8();
    let size = meta.frame_width;
    if meta.frame_height != size || size % ktx2_file::BC7_BLOCK_SIDE != 0 {
        return Err(invalid(format!(
            "frames of {size}x{} are not square multiples of 4",
            meta.frame_height
        )));
    }
    if strip.width() != size || strip.height() != size * meta.total_frames {
        return Err(invalid(format!(
            "the strip is {}x{}, the manifest says {} frames of {size}",
            strip.width(),
            strip.height(),
            meta.total_frames
        )));
    }
    let frames = (0..meta.total_frames)
        .map(|i| image::imageops::crop_imm(&strip, 0, i * size, size, size).to_image())
        .collect();
    Ok(Master {
        meta,
        frames,
        digest,
    })
}

/// BC7 blocks of one image (row-major blocks; a partial block repeats the edge texels).
///
/// # Errors
/// The encoder's refusal (an image it cannot read).
pub fn encode_bc7(image: &RgbaImage) -> Result<Vec<u8>, texture_compressor::Error> {
    use texture_compressor::{AlphaPolicy, Effort, Format, ImageView, Settings};
    let settings = Settings::new(Format::Bc7, Effort::Quality)
        .with_alpha(AlphaPolicy::IgnoreTransparentColour);
    let stride = image.width() as usize * 4;
    ImageView::rgba8(image.as_raw(), image.width(), image.height(), stride)
        .and_then(|view| texture_compressor::encode(view, &settings))
}

/// BC7 blocks of every level of one frame, level 0 first.
fn encode_frame(frame: &RgbaImage) -> Result<Vec<Vec<u8>>, texture_compressor::Error> {
    mips::mip_chain(frame).iter().map(encode_bc7).collect()
}

/// Encodes `frames` into one BC7 array, `threads` frames at a time.
// PERFORMANCE RATIONALE:
// Why: the slow BC7 profile takes seconds per 512-px frame; a whole atlas set is ~4,800 frames.
// What: frames are encoded on scoped worker threads, each taking every `threads`-th frame,
// and the levels are assembled layer by layer afterwards.
// Trade-off: the per-frame level buffers are held until assembly (about 0.4 MiB a frame).
fn encode_frames(
    frames: &[RgbaImage],
    threads: NonZeroUsize,
) -> Result<Vec<Vec<Vec<u8>>>, texture_compressor::Error> {
    let workers = threads.get().min(frames.len().max(1));
    let mut per_frame: Vec<Option<Vec<Vec<u8>>>> = vec![None; frames.len()];
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    (worker..frames.len())
                        .step_by(workers)
                        .map(|i| (i, encode_frame(&frames[i])))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for handle in handles {
            // A worker only panics if the encoder does; propagate it unchanged.
            let encoded = handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            for (i, levels) in encoded {
                per_frame[i] = Some(levels?);
            }
        }
        Ok::<(), texture_compressor::Error>(())
    })?;
    Ok(per_frame.into_iter().flatten().collect())
}

/// The key/value data of an atlas's file (§6.1).
fn key_values(digest: &str, rect: ContentRect) -> BTreeMap<String, String> {
    [
        (
            KEY_WRITER,
            format!("space-scuffle asset_baker {}", env!("CARGO_PKG_VERSION")),
        ),
        (KEY_FORMAT, GPU_FORMAT_VERSION.to_string()),
        (KEY_SOURCE_PNG, digest.to_string()),
        (KEY_ENCODER, ENCODER.to_string()),
        (KEY_MIP_FILTER, MIP_FILTER.to_string()),
        (KEY_CONTENT_RECT, rect.to_string()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value))
    .collect()
}

/// The BC7 array of the atlas `atlas` in `dir` and the trim rectangle D-3 computes.
fn encode_master(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<(Bc7Array, ContentRect), GpuTextureError> {
    let master = load_master(dir, atlas)?;
    let size = master.meta.frame_width;
    let trim = mips::content_rect(&master.frames, size, options.trim_margin_mip);
    let encoded = encode_frames(&master.frames, options.threads).map_err(|source| {
        GpuTextureError::Encode {
            atlas: atlas.to_string(),
            source,
        }
    })?;
    let level_count = mips::chain_length(size, size);
    let levels = (0..level_count)
        .map(|level| {
            encoded
                .iter()
                .flat_map(|frame| frame[level].iter().copied())
                .collect()
        })
        .collect();
    let texture = Bc7Array {
        width: size,
        height: size,
        layers: master.meta.total_frames,
        levels,
        key_values: key_values(&master.digest, ContentRect::full(size)),
    };
    Ok((texture, trim))
}

/// Encodes the atlas `atlas` in `dir` into `<dir>/<atlas>.ktx2` (see the module docs). The
/// file is written beside and renamed into place, so a failed run leaves the old file.
///
/// # Errors
/// [`GpuTextureError::Atlas`] for a missing or invalid manifest or a strip that does not match
/// it; [`GpuTextureError::Image`] for an undecodable PNG; [`GpuTextureError::Container`] or
/// [`GpuTextureError::Io`] when the file cannot be written.
pub fn encode_atlas(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<EncodeOutcome, GpuTextureError> {
    let (texture, trim) = encode_master(dir, atlas, options)?;
    let path = gpu_texture_path(dir, atlas);
    let bytes = ktx2_file::write(&texture, options.supercompression).map_err(|source| {
        GpuTextureError::Container {
            path: path.clone(),
            source,
        }
    })?;
    let partial = dir.join(format!(".{atlas}.{GPU_TEXTURE_EXTENSION}.partial"));
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| GpuTextureError::Io { path, source }
    };
    std::fs::write(&partial, &bytes).map_err(io(&partial))?;
    std::fs::rename(&partial, &path).map_err(io(&path))?;
    Ok(EncodeOutcome {
        path,
        file_bytes: bytes.len() as u64,
        level_bytes: texture.levels.iter().map(|level| level.len() as u64).sum(),
        layers: texture.layers,
        frame_size: texture.width,
        trim,
    })
}

/// Whether re-encoding `atlas` now gives exactly the bytes of its file: the byte check of
/// `encode-gpu --check --exact`.
///
/// # Errors
/// As [`encode_atlas`], and [`GpuTextureError::Io`] when the file cannot be read.
pub fn encode_atlas_bytes_match(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<bool, GpuTextureError> {
    let path = gpu_texture_path(dir, atlas);
    let (texture, _) = encode_master(dir, atlas, options)?;
    let fresh = ktx2_file::write(&texture, options.supercompression).map_err(|source| {
        GpuTextureError::Container {
            path: path.clone(),
            source,
        }
    })?;
    let shipped = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(fresh == shipped)
}

/// The first difference between a file's header and key/value data and its master, if any.
fn header_mismatch(header: &ktx2_file::Ktx2Header, master: &Master) -> Option<String> {
    let size = master.meta.frame_width;
    let expected = [
        (KEY_FORMAT, GPU_FORMAT_VERSION.to_string()),
        (KEY_SOURCE_PNG, master.digest.clone()),
        (KEY_ENCODER, ENCODER.to_string()),
        (KEY_MIP_FILTER, MIP_FILTER.to_string()),
        (KEY_CONTENT_RECT, ContentRect::full(size).to_string()),
    ];
    if let Some((key, value)) = expected
        .iter()
        .find(|(key, value)| header.key_values.get(*key) != Some(value))
    {
        return Some(format!(
            "{key} is {:?}, expected {value:?}",
            header.key_values.get(*key)
        ));
    }
    let chain = u32::try_from(mips::chain_length(size, size)).unwrap_or(u32::MAX);
    let geometry = (
        header.width,
        header.height,
        header.layers,
        header.level_count,
    );
    let wanted = (size, size, master.meta.total_frames, chain);
    (geometry != wanted)
        .then(|| format!("width, height, layers and levels are {geometry:?}, expected {wanted:?}"))
}

/// Checks `<dir>/<atlas>.ktx2` against its master and manifest, and with `bars` measures every
/// layer's level 0 against the master's frames (D-7).
///
/// # Errors
/// [`GpuTextureError::Io`] for a missing file; [`GpuTextureError::Container`] for a malformed
/// one; [`GpuTextureError::Mismatch`] for a stale digest (a PNG changed after encoding), a
/// layer count, size, level count or key that differs; [`GpuTextureError::Bars`] for a
/// missed bar; the errors of reading the master as [`encode_atlas`].
pub fn check_atlas(
    dir: &Path,
    atlas: &str,
    bars: Option<&VisualBars>,
) -> Result<CheckOutcome, GpuTextureError> {
    let path = gpu_texture_path(dir, atlas);
    let bytes = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    let container = |source| GpuTextureError::Container {
        path: path.clone(),
        source,
    };
    let header = ktx2_file::read_header(&bytes).map_err(container)?;
    let master = load_master(dir, atlas)?;
    if let Some(reason) = header_mismatch(&header, &master) {
        return Err(GpuTextureError::Mismatch { path, reason });
    }
    let Some(bars) = bars else {
        return Ok(CheckOutcome { path, report: None });
    };
    let texture = ktx2_file::read(&bytes).map_err(container)?;
    let size = master.meta.frame_width;
    let mut sums = ErrorSums::default();
    let layer_bytes = texture.levels[0].len() / texture.layers as usize;
    for (frame, blocks) in master
        .frames
        .iter()
        .zip(texture.levels[0].chunks_exact(layer_bytes))
    {
        let decoded = decode_level(blocks, size, size).map_err(container)?;
        sums.add_frame(frame, &decoded);
    }
    let report = sums.report();
    let misses = bars.misses(&report);
    if !misses.is_empty() {
        return Err(GpuTextureError::Bars {
            path,
            misses,
            report,
        });
    }
    Ok(CheckOutcome {
        path,
        report: Some(report),
    })
}

/// One frame of `atlas` from its PNG master and decoded from its KTX2 (level 0), for the
/// comparison sheet: `frame`, or the middle frame of the atlas. Returns the two frames and the
/// frame's index.
///
/// # Errors
/// As [`check_atlas`] without bars, and [`GpuTextureError::Mismatch`] for a frame the atlas
/// does not hold.
pub fn frame_pair(
    dir: &Path,
    atlas: &str,
    frame: Option<u32>,
) -> Result<(RgbaImage, RgbaImage, u32), GpuTextureError> {
    check_atlas(dir, atlas, None)?;
    let path = gpu_texture_path(dir, atlas);
    let bytes = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    let texture = ktx2_file::read(&bytes).map_err(|source| GpuTextureError::Container {
        path: path.clone(),
        source,
    })?;
    let mut master = load_master(dir, atlas)?;
    let index = frame.unwrap_or(texture.layers / 2);
    if index >= texture.layers {
        return Err(GpuTextureError::Mismatch {
            path,
            reason: format!("no frame {index} in {} layers", texture.layers),
        });
    }
    let layer_bytes = texture.levels[0].len() / texture.layers as usize;
    let at = index as usize * layer_bytes;
    let decoded = decode_level(
        &texture.levels[0][at..at + layer_bytes],
        texture.width,
        texture.height,
    )
    .map_err(|source| GpuTextureError::Container { path, source })?;
    Ok((master.frames.swap_remove(index as usize), decoded, index))
}
