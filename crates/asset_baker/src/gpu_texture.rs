//! GPU texture files of flipbook atlases: KTX2, BC7 sRGB or (per identity) RGBA8 sRGB, a full
//! mip chain, derived from the PNG master (plan `docs/plans/2026-12-16-flipbook-media-memory.md`,
//! D-2, D-3, §6.1, and Amendment 1: D-7′ and the fallback, §A1.2 and §A1.4).
//!
//! # Responsibility
//! - [`encode_identity`] encodes every atlas of an identity (`<slug>` and its companions
//!   `<slug>.<kind>`; [`identity_of`]): for each it reads `<atlas>.png` and
//!   `<atlas>.flipbook.ron`, cuts the strip into frames, derives each frame's mip chain
//!   ([`mips::mip_chain`]), encodes every level with BC7 ([`ENCODER`]), decodes it again and
//!   measures it against the chain ([`perceptual`], D-7′; [`bars`], D-7 for continuity). When
//!   every atlas of the identity meets D-7′ the files are BC7; otherwise all of them are written
//!   as RGBA8 with the same chain and `ss.fallback` naming the first missed bar.
//! - [`check_atlas`] reads a shipped `<atlas>.ktx2` and refuses one whose digest, layer count,
//!   size, level count, format or key/value data do not match its master and manifest, an
//!   RGBA8 file without `ss.fallback`, or an identity of mixed formats; with bars it measures a
//!   BC7 file against D-7′ and requires an RGBA8 file to be exactly the master's chain.
//! - [`encode_atlas_bytes_match`] re-encodes and compares bytes: the encoder ([`ENCODER`]) is
//!   deterministic across machines, so `encode-gpu --check --exact` holds anywhere and
//!   re-derives the fallback decision.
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
pub mod perceptual;
pub mod sampler;

use crate::manifest::FlipbookAtlasMeta;
use bars::{decode_level, ErrorSums, FrameTerms, VisualReport};
use image::RgbaImage;
use ktx2_file::{Ktx2Error, Supercompression, TextureArray, TextureFormat};
use mips::ContentRect;
use perceptual::{AtlasSums, PerceptualBars, PerceptualReport, D7_PRIME_BARS};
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
/// Key of the fallback reason, present exactly on RGBA8 files: the first D-7′ bar the identity
/// missed, e.g. `P2 l=3 B=255`, prefixed by `<atlas>: ` when another atlas of the identity
/// missed it (Amendment 1 §A1.4).
pub const KEY_FALLBACK: &str = "ss.fallback";
/// The KTX2 writer key the specification recommends.
pub const KEY_WRITER: &str = "KTXwriter";
/// The encoder this module runs: `texture-compressor`'s BC7 at its `Quality` preset with
/// straight alpha and [`AlphaPolicy::IgnoreTransparentColour`](texture_compressor::AlphaPolicy):
/// the colour of a texel with alpha 0 is not scored and decodes black, so a sampler must
/// premultiply before it filters (the mip chain already does, [`MIP_FILTER`]). The crate is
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
    /// The decoded BC7 file misses a visual bar of D-7′.
    #[error("'{path}' misses the visual bars: {}", misses.join("; "))]
    Bars {
        /// The KTX2 file.
        path: PathBuf,
        /// The bars missed.
        misses: Vec<String>,
        /// The measurement.
        report: Box<PerceptualReport>,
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

/// What [`encode_identity`] wrote for one atlas.
#[derive(Debug, Clone, PartialEq)]
pub struct EncodeOutcome {
    /// The atlas.
    pub atlas: String,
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
    /// The format written.
    pub format: TextureFormat,
    /// The `ss.fallback` value, for an RGBA8 file.
    pub fallback: Option<String>,
    /// D-7's measures of the BC7 encoding (reported for continuity).
    pub d7: VisualReport,
    /// D-7′'s measures of the BC7 encoding.
    pub perceptual: PerceptualReport,
}

/// What [`check_atlas`] found for a file that passed.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOutcome {
    /// The KTX2 file.
    pub path: PathBuf,
    /// The measurement against the master, when bars were asked for.
    pub report: Option<CheckReport>,
}

/// The measurement of a checked file.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckReport {
    /// The file's format.
    pub format: TextureFormat,
    /// Its `ss.fallback` value (RGBA8 files).
    pub fallback: Option<String>,
    /// D-7's measures (BC7 files; an RGBA8 file is the master's chain exactly).
    pub d7: Option<VisualReport>,
    /// D-7′'s measures (BC7 files).
    pub perceptual: Option<PerceptualReport>,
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

/// `atlas`'s identity: its name up to the first `.` (`rhino_beetle.damaged` belongs to
/// `rhino_beetle`). A mode atlas `<slug>-<mode>` is its own identity and material (§A1.4).
#[must_use]
pub fn identity_of(atlas: &str) -> &str {
    atlas.split('.').next().unwrap_or(atlas)
}

/// The atlases of `atlas`'s identity in `dir`, sorted (the identity's own atlas, then its
/// companions); `atlas` itself is always included, so a missing manifest is reported for it.
///
/// # Errors
/// [`GpuTextureError::Io`] when the directory cannot be listed.
pub fn identity_members(dir: &Path, atlas: &str) -> Result<Vec<String>, GpuTextureError> {
    let identity = identity_of(atlas);
    let mut members: Vec<String> = atlas_names(dir)?
        .into_iter()
        .filter(|name| identity_of(name) == identity)
        .collect();
    if !members.iter().any(|name| name == atlas) {
        members.push(atlas.to_string());
        members.sort();
    }
    Ok(members)
}

/// Runs `step` for every index below `count` on `threads` scoped workers, worker `w` taking
/// indices `w`, `w + threads`, …, each with its own state from `init`. Returns the workers'
/// states (in worker order) and the steps' results in index order.
// PERFORMANCE RATIONALE:
// Why: BC7 encoding and the D-7′ measures take about a second per 512-px frame; a full set is
// about 4,800 frames.
// What: frames are spread over scoped worker threads; each worker folds its frames' measures
// into one state (P1 histograms are 147 KiB per level and backdrop, too large to keep per
// frame) and returns per-frame results, which are put back into frame order.
// Trade-off: the per-frame results are held until assembly; the states must merge
// independently of order (see `perceptual::AtlasSums`).
fn par_fold<S: Send, T: Send>(
    count: usize,
    threads: NonZeroUsize,
    init: impl Fn() -> S + Sync,
    step: impl Fn(&mut S, usize) -> T + Sync,
) -> (Vec<S>, Vec<T>) {
    let workers = threads.get().min(count.max(1));
    let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
    let mut states = Vec::with_capacity(workers);
    std::thread::scope(|scope| {
        let (init, step) = (&init, &step);
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    let mut state = init();
                    let done: Vec<(usize, T)> = (worker..count)
                        .step_by(workers)
                        .map(|i| (i, step(&mut state, i)))
                        .collect();
                    (state, done)
                })
            })
            .collect();
        for handle in handles {
            // A worker only panics if the encoder or a measure does; propagate it unchanged.
            let (state, done) = handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            states.push(state);
            for (i, result) in done {
                results[i] = Some(result);
            }
        }
    });
    (states, results.into_iter().flatten().collect())
}

/// The worker threads of a check: the machine's available parallelism.
fn check_threads() -> NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN)
}

/// An atlas encoded in BC7 and measured against its master.
struct AtlasEncoding {
    atlas: String,
    master: Master,
    /// BC7 data of every level, layer after layer.
    bc7_levels: Vec<Vec<u8>>,
    trim: ContentRect,
    d7: VisualReport,
    perceptual: PerceptualReport,
}

/// One frame encoded: its levels' BC7 blocks and its D-7 terms.
type EncodedFrame = Result<(Vec<Vec<u8>>, FrameTerms), GpuTextureError>;

/// Encodes one frame's chain in BC7, decodes it, and adds the frame to `sums` (D-7′).
fn encode_and_measure_frame(
    atlas: &str,
    frame: &RgbaImage,
    index: usize,
    sums: &mut AtlasSums,
) -> EncodedFrame {
    let chain = mips::mip_chain(frame);
    let blocks = chain
        .iter()
        .map(encode_bc7)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| GpuTextureError::Encode {
            atlas: atlas.to_string(),
            source,
        })?;
    let decoded = chain
        .iter()
        .zip(&blocks)
        .map(|(level, data)| decode_level(data, level.width(), level.height()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: format!("decoding its own BC7: {error}"),
        })?;
    sums.add_frame(index, &chain, &decoded);
    Ok((blocks, FrameTerms::of(&chain[0], &decoded[0])))
}

/// Encodes the atlas `atlas` in `dir` in BC7 and measures it (D-7 and D-7′).
fn encode_and_measure(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<AtlasEncoding, GpuTextureError> {
    let master = load_master(dir, atlas)?;
    let size = master.meta.frame_width;
    let trim = mips::content_rect(&master.frames, size, options.trim_margin_mip);
    let (states, frames) = par_fold(
        master.frames.len(),
        options.threads,
        AtlasSums::default,
        |sums, i| encode_and_measure_frame(atlas, &master.frames[i], i, sums),
    );
    let mut sums = AtlasSums::default();
    for state in &states {
        sums.merge(state);
    }
    let mut d7 = ErrorSums::default();
    let mut per_frame = Vec::with_capacity(frames.len());
    for frame in frames {
        let (blocks, terms) = frame?;
        d7.add_terms(terms);
        per_frame.push(blocks);
    }
    let bc7_levels = (0..mips::chain_length(size, size))
        .map(|level| {
            per_frame
                .iter()
                .flat_map(|f| f[level].iter().copied())
                .collect()
        })
        .collect();
    Ok(AtlasEncoding {
        atlas: atlas.to_string(),
        master,
        bc7_levels,
        trim,
        d7: d7.report(),
        perceptual: sums.report(&D7_PRIME_BARS),
    })
}

/// The key/value data of an atlas's file (§6.1; `ss.fallback` for an RGBA8 file, §A1.4).
fn key_values(digest: &str, rect: ContentRect, fallback: Option<&str>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = [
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
    .collect();
    if let Some(reason) = fallback {
        out.insert(KEY_FALLBACK.to_string(), reason.to_string());
    }
    out
}

/// The RGBA8 levels of `frames`: each frame's mip chain, layer after layer.
fn rgba8_levels(frames: &[RgbaImage], threads: NonZeroUsize) -> Vec<Vec<u8>> {
    let (_, chains) = par_fold(
        frames.len(),
        threads,
        || (),
        |(), i| mips::mip_chain(&frames[i]),
    );
    let levels = chains.first().map_or(0, Vec::len);
    (0..levels)
        .map(|level| {
            chains
                .iter()
                .flat_map(|chain| chain[level].as_raw().iter().copied())
                .collect()
        })
        .collect()
}

/// One file of an identity, encoded and laid out, not yet written.
struct IdentityFile {
    bytes: Vec<u8>,
    outcome: EncodeOutcome,
}

/// Encodes every atlas of `atlas`'s identity in `dir` (§A1.4): BC7 when every one meets D-7′,
/// else all of them RGBA8 with `ss.fallback` naming the first missed bar (prefixed by the atlas
/// that missed it when that is another member).
fn encode_identity_files(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<Vec<IdentityFile>, GpuTextureError> {
    let encodings = identity_members(dir, atlas)?
        .iter()
        .map(|member| encode_and_measure(dir, member, options))
        .collect::<Result<Vec<_>, _>>()?;
    let failed = encodings.iter().find_map(|e| {
        D7_PRIME_BARS
            .misses(&e.perceptual)
            .first()
            .map(|miss| (e.atlas.clone(), miss.label.clone()))
    });
    encodings
        .into_iter()
        .map(|e| {
            let fallback = failed.as_ref().map(|(member, label)| {
                if *member == e.atlas {
                    label.clone()
                } else {
                    format!("{member}: {label}")
                }
            });
            let size = e.master.meta.frame_width;
            let (format, levels) = if fallback.is_some() {
                let levels = rgba8_levels(&e.master.frames, options.threads);
                (TextureFormat::Rgba8Srgb, levels)
            } else {
                (TextureFormat::Bc7Srgb, e.bc7_levels)
            };
            let texture = TextureArray {
                format,
                width: size,
                height: size,
                layers: e.master.meta.total_frames,
                levels,
                key_values: key_values(
                    &e.master.digest,
                    ContentRect::full(size),
                    fallback.as_deref(),
                ),
            };
            let path = gpu_texture_path(dir, &e.atlas);
            let bytes = ktx2_file::write(&texture, options.supercompression).map_err(|source| {
                GpuTextureError::Container {
                    path: path.clone(),
                    source,
                }
            })?;
            let outcome = EncodeOutcome {
                atlas: e.atlas,
                path,
                file_bytes: bytes.len() as u64,
                level_bytes: texture.levels.iter().map(|level| level.len() as u64).sum(),
                layers: texture.layers,
                frame_size: size,
                trim: e.trim,
                format,
                fallback,
                d7: e.d7,
                perceptual: e.perceptual,
            };
            Ok(IdentityFile { bytes, outcome })
        })
        .collect()
}

/// Encodes every atlas of `atlas`'s identity in `dir` into `<dir>/<member>.ktx2` (see
/// [`encode_identity_files`] and the module docs). Each file is written beside and renamed into
/// place, so a failed run leaves the old files.
///
/// # Errors
/// [`GpuTextureError::Atlas`] for a missing or invalid manifest or a strip that does not match
/// it; [`GpuTextureError::Image`] for an undecodable PNG; [`GpuTextureError::Encode`] for an
/// encoder refusal; [`GpuTextureError::Container`] or [`GpuTextureError::Io`] when a file cannot
/// be written.
pub fn encode_identity(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<Vec<EncodeOutcome>, GpuTextureError> {
    let files = encode_identity_files(dir, atlas, options)?;
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| GpuTextureError::Io { path, source }
    };
    let mut outcomes = Vec::with_capacity(files.len());
    for file in files {
        let partial = dir.join(format!(
            ".{}.{GPU_TEXTURE_EXTENSION}.partial",
            file.outcome.atlas
        ));
        std::fs::write(&partial, &file.bytes).map_err(io(&partial))?;
        std::fs::rename(&partial, &file.outcome.path).map_err(io(&file.outcome.path))?;
        outcomes.push(file.outcome);
    }
    Ok(outcomes)
}

/// Encodes `atlas`'s identity as [`encode_identity`] and returns `atlas`'s own outcome.
///
/// # Errors
/// As [`encode_identity`].
pub fn encode_atlas(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<EncodeOutcome, GpuTextureError> {
    encode_identity(dir, atlas, options)?
        .into_iter()
        .find(|outcome| outcome.atlas == atlas)
        .ok_or_else(|| GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: "not among its identity's atlases".into(),
        })
}

/// Whether re-encoding `atlas`'s identity now gives exactly the bytes of `atlas`'s file: the
/// byte check of `encode-gpu --check --exact`, which re-derives the fallback decision too.
///
/// # Errors
/// As [`encode_identity`], and [`GpuTextureError::Io`] when the file cannot be read.
pub fn encode_atlas_bytes_match(
    dir: &Path,
    atlas: &str,
    options: EncodeOptions,
) -> Result<bool, GpuTextureError> {
    let path = gpu_texture_path(dir, atlas);
    let shipped = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(encode_identity_files(dir, atlas, options)?
        .iter()
        .any(|file| file.outcome.atlas == atlas && file.bytes == shipped))
}

/// The first difference between a file's header and key/value data and its master, if any;
/// also the format rule of §A1.4 (`ss.fallback` exactly on RGBA8 files).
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
    let fallback = header
        .key_values
        .get(KEY_FALLBACK)
        .is_some_and(|v| !v.is_empty());
    match (header.format, fallback) {
        (TextureFormat::Rgba8Srgb, false) => {
            return Some(format!("an RGBA8 file without {KEY_FALLBACK}"));
        }
        (TextureFormat::Bc7Srgb, true) => {
            return Some(format!("a BC7 file with {KEY_FALLBACK}"));
        }
        _ => {}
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

/// The first member of `atlas`'s identity whose file is missing or of another format than
/// `format`, as a sentence (§A1.4: an identity falls back as a whole).
fn identity_mismatch(
    dir: &Path,
    atlas: &str,
    format: TextureFormat,
) -> Result<Option<String>, GpuTextureError> {
    for member in identity_members(dir, atlas)? {
        if member == atlas {
            continue;
        }
        let path = gpu_texture_path(dir, &member);
        let Ok(bytes) = std::fs::read(&path) else {
            return Ok(Some(format!(
                "its identity's atlas '{member}' has no GPU texture"
            )));
        };
        let other = ktx2_file::read_header(&bytes)
            .map_err(|source| GpuTextureError::Container { path, source })?
            .format;
        if other != format {
            return Ok(Some(format!(
                "its identity mixes formats: {format} here, {other} in '{member}'"
            )));
        }
    }
    Ok(None)
}

/// The data of one layer of one level of `texture`.
fn layer_data(texture: &TextureArray, level: usize, layer: usize) -> &[u8] {
    let data = &texture.levels[level];
    let per_layer = data.len() / texture.layers.max(1) as usize;
    &data[layer * per_layer..(layer + 1) * per_layer]
}

/// One layer of one level of `texture` as straight sRGB RGBA8 texels (BC7 decoded).
///
/// # Errors
/// [`Ktx2Error::Format`] when the level's data does not fit its size.
pub fn decode_layer(
    texture: &TextureArray,
    level: usize,
    layer: usize,
) -> Result<RgbaImage, Ktx2Error> {
    let (width, height) = ktx2_file::level_size(texture.width, texture.height, level);
    let data = layer_data(texture, level, layer);
    match texture.format {
        TextureFormat::Bc7Srgb => decode_level(data, width, height),
        TextureFormat::Rgba8Srgb => {
            RgbaImage::from_raw(width, height, data.to_vec()).ok_or_else(|| {
                Ktx2Error::Format(format!("{} bytes for a {width}x{height} level", data.len()))
            })
        }
    }
}

/// Measures a BC7 `texture` against `master` (D-7 and D-7′).
fn measure_bc7(
    texture: &TextureArray,
    master: &Master,
) -> Result<(VisualReport, PerceptualReport), Ktx2Error> {
    let levels = texture.levels.len();
    let (states, frames) = par_fold(
        master.frames.len(),
        check_threads(),
        AtlasSums::default,
        |sums, i| -> Result<FrameTerms, Ktx2Error> {
            let chain = mips::mip_chain(&master.frames[i]);
            let decoded = (0..levels)
                .map(|level| decode_layer(texture, level, i))
                .collect::<Result<Vec<_>, _>>()?;
            sums.add_frame(i, &chain, &decoded);
            Ok(FrameTerms::of(&chain[0], &decoded[0]))
        },
    );
    let mut sums = AtlasSums::default();
    for state in &states {
        sums.merge(state);
    }
    let mut d7 = ErrorSums::default();
    for terms in frames {
        d7.add_terms(terms?);
    }
    Ok((d7.report(), sums.report(&D7_PRIME_BARS)))
}

/// Checks `<dir>/<atlas>.ktx2` against its master and manifest (digest, layers, size, levels,
/// keys, the format rule, a uniform identity), and with `bars` measures it: a BC7 file against
/// D-7′ (every level, every frame), an RGBA8 file for being exactly the master's mip chain.
///
/// # Errors
/// [`GpuTextureError::Io`] for a missing file; [`GpuTextureError::Container`] for a malformed
/// one; [`GpuTextureError::Mismatch`] for a stale digest (a PNG changed after encoding), a
/// layer count, size, level count or key that differs, an RGBA8 file without `ss.fallback` (or a
/// BC7 file with it), an identity of mixed formats, or RGBA8 levels that are not the master's;
/// [`GpuTextureError::Bars`] for a missed bar; the errors of reading the master as
/// [`encode_atlas`].
pub fn check_atlas(
    dir: &Path,
    atlas: &str,
    bars: Option<&PerceptualBars>,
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
    if let Some(reason) = identity_mismatch(dir, atlas, header.format)? {
        return Err(GpuTextureError::Mismatch { path, reason });
    }
    let fallback = header.key_values.get(KEY_FALLBACK).cloned();
    let Some(bars) = bars else {
        return Ok(CheckOutcome { path, report: None });
    };
    let texture = ktx2_file::read(&bytes).map_err(container)?;
    if texture.format == TextureFormat::Rgba8Srgb {
        if rgba8_levels(&master.frames, check_threads()) != texture.levels {
            return Err(GpuTextureError::Mismatch {
                path,
                reason: "the RGBA8 levels are not the master's mip chain".into(),
            });
        }
        let report = CheckReport {
            format: texture.format,
            fallback,
            d7: None,
            perceptual: None,
        };
        return Ok(CheckOutcome {
            path,
            report: Some(report),
        });
    }
    let (d7, perceptual) = measure_bc7(&texture, &master).map_err(container)?;
    let misses: Vec<String> = bars
        .misses(&perceptual)
        .into_iter()
        .map(|m| format!("{} = {:.3} > {:.3}", m.label, m.value, m.limit))
        .collect();
    if !misses.is_empty() {
        return Err(GpuTextureError::Bars {
            path,
            misses,
            report: Box::new(perceptual),
        });
    }
    let report = CheckReport {
        format: texture.format,
        fallback,
        d7: Some(d7),
        perceptual: Some(perceptual),
    };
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
    let decoded = decode_layer(&texture, 0, index as usize)
        .map_err(|source| GpuTextureError::Container { path, source })?;
    Ok((master.frames.swap_remove(index as usize), decoded, index))
}

/// One frame's reference chain and BC7 chain, level 0 first.
pub type ChainPair = (Vec<RgbaImage>, Vec<RgbaImage>);

/// The reference chain (from the PNG master) and the BC7 chain (encoded and decoded now, in
/// memory, whatever format the shipped file has) of the given frames of `atlas` in `dir`, with
/// the atlas's manifest: what the play-scale sheet draws (§A1.5).
///
/// # Errors
/// As [`encode_atlas`]; [`GpuTextureError::Atlas`] for a frame the atlas does not hold.
pub fn reference_and_bc7_chains(
    dir: &Path,
    atlas: &str,
    frames: &[u32],
    threads: NonZeroUsize,
) -> Result<(FlipbookAtlasMeta, Vec<ChainPair>), GpuTextureError> {
    let master = load_master(dir, atlas)?;
    if let Some(bad) = frames.iter().find(|f| **f >= master.meta.total_frames) {
        return Err(GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: format!("no frame {bad}"),
        });
    }
    let (_, chains) = par_fold(
        frames.len(),
        threads,
        || (),
        |(), i| {
            let chain = mips::mip_chain(&master.frames[frames[i] as usize]);
            let decoded = chain
                .iter()
                .map(|level| {
                    let blocks = encode_bc7(level).map_err(|source| GpuTextureError::Encode {
                        atlas: atlas.to_string(),
                        source,
                    })?;
                    decode_level(&blocks, level.width(), level.height()).map_err(|error| {
                        GpuTextureError::Atlas {
                            atlas: atlas.to_string(),
                            reason: format!("decoding its own BC7: {error}"),
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, GpuTextureError>((chain, decoded))
        },
    );
    let chains = chains.into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok((master.meta, chains))
}
