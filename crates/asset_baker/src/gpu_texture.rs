//! GPU texture files of flipbook atlases: KTX2, BC7 sRGB or (per owner-named identity) RGBA8
//! sRGB, a full mip chain, derived from the PNG master (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2, D-3, §6.1; Amendment 1 §A1.2 and
//! §A1.4; Amendment 2 §A2.1, §A2.3 and §A2.4).
//!
//! # Responsibility
//! - [`encode_identity`] encodes every atlas of an identity (`<slug>` and its companions
//!   `<slug>.<kind>`; [`identity_of`]): for each it reads `<atlas>.flipbook.ron` and the PNG
//!   master where an [`AtlasStore`] says (`<atlas>.png` beside it, or in a media checkout,
//!   Amendment 2 §A2.6), cuts the strip into frames, trims every frame to the identity's
//!   content rectangle (D-3: [`mips::content_rect`] over the frames of all its atlases, so a
//!   companion composed into its array has the same size), derives each trimmed frame's mip
//!   chain ([`mips::mip_chain`]), encodes every level with BC7 ([`ENCODER`]), decodes it again and
//!   measures it against the chain ([`perceptual`], D-7′; [`bars`], D-7), as information. The
//!   files are BC7, unless the owner names the identity in `media_style.ron`'s
//!   `gpu_format.rgba8` ([`GpuFormatPolicy`]): then all of them are RGBA8 with the same chain
//!   and `ss.fallback = "owner"`. An identity whose atlases together hold more layers than
//!   one composed array may is refused ([`AtlasFrameBudget::composed_layers`]).
//! - [`check_atlas`] reads a shipped `<atlas>.ktx2` and refuses one whose digest, layer count,
//!   size, level count, format or key/value data do not match its master, manifest and the
//!   owner's list, or an identity of mixed formats; when asked to measure, it requires an RGBA8
//!   file to be exactly the master's chain and reports a BC7 file's D-7 and D-7′ numbers.
//! - [`encode_atlas_bytes_match`] re-encodes and compares bytes: the encoder ([`ENCODER`]) is
//!   deterministic across machines, so `encode-gpu --check --exact` holds anywhere.
//!
//! # How it fits
//! The `encode-gpu` command runs these over one atlas or every atlas of a directory;
//! `bake-unit-videos`, `rebake` and the mode bake write the KTX2 after the PNG;
//! `placeholders install` copies its donor's. The client reads the files (WP2) and admits one
//! only when `ss.source_png_sha256` is the provenance's `atlas_sha256` (§A2.4).
//!
//! # Invariants
//! - The PNG master, manifest and provenance stay the audited truth; the KTX2 is derived and
//!   checked by decoding, never edited.
//! - `ss.source_png_sha256` is the SHA-256 of the master's bytes, the digest the provenance
//!   records as `atlas_sha256`, so one digest links master, provenance and GPU file.
//! - Nothing fails on D-7 or D-7′ (§A2.3): the owner's look at the sheet is the acceptance.
//! - Every level holds only the content rectangle that `ss.content_rect` records, in frame
//!   pixels (plan WP5); level 0 is its size. The master has no visible texel outside it, which
//!   [`check_atlas`] verifies, so trimming changes no visible pixel.

pub mod bars;
pub mod ktx2_file;
pub mod mips;
pub mod perceptual;
pub mod sampler;

use crate::frame_budget::{AtlasFrameBudget, FrameBudgetError};
use crate::manifest::FlipbookAtlasMeta;
use crate::masters::{AtlasStore, MasterError};
use bars::{decode_level, ErrorSums, FrameTerms, VisualReport};
use image::RgbaImage;
use ktx2_file::{Ktx2Error, Supercompression, TextureArray, TextureFormat};
use mips::ContentRect;
use perceptual::{AtlasSums, PerceptualReport, D7_PRIME_BARS};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// File extension of the GPU texture beside `<atlas>.png`.
pub const GPU_TEXTURE_EXTENSION: &str = "ktx2";
/// Version of this file layout and key set (`ss.format`).
pub const GPU_FORMAT_VERSION: u32 = 1;
/// Key of the layout version.
pub const KEY_FORMAT: &str = "ss.format";
/// Key of the SHA-256 digest (lowercase hex) of the PNG master the file was derived from: the
/// provenance's `atlas_sha256` (Amendment 2 §A2.4).
pub const KEY_SOURCE_PNG: &str = "ss.source_png_sha256";
/// Key of the encoder: crate, version and profile.
pub const KEY_ENCODER: &str = "ss.encoder";
/// Key of the mip filter.
pub const KEY_MIP_FILTER: &str = "ss.mip_filter";
/// Key of the content rectangle, `x y width height` in frame pixels.
pub const KEY_CONTENT_RECT: &str = "ss.content_rect";
/// Key of the fallback reason, present exactly on RGBA8 files: [`FALLBACK_OWNER`] (Amendment 2
/// §A2.3; the client's rule of §A1.4 is unchanged).
pub const KEY_FALLBACK: &str = "ss.fallback";
/// The only `ss.fallback` value: the owner named the identity in `gpu_format.rgba8`.
pub const FALLBACK_OWNER: &str = "owner";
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
    /// The atlas's PNG master could not be found or differs from its record (plan Amendment 2
    /// §A2.6: a master cited in the media repository is read from `--media-checkout`).
    #[error(transparent)]
    Master(#[from] MasterError),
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
    /// The identity's atlases together hold more layers than one composed array may (§A2.1).
    #[error("identity '{identity}': {source}")]
    Budget {
        /// The identity.
        identity: String,
        /// The budget's refusal.
        source: FrameBudgetError,
    },
}

/// The `gpu_format` section of `media_style.ron` (Amendment 2 §A2.3): the atlases the owner
/// names for RGBA8. Data, not code: empty by default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuFormatPolicy {
    /// Atlas names whose identity is written as RGBA8 with `ss.fallback = "owner"`.
    pub rgba8: Vec<String>,
}

impl GpuFormatPolicy {
    /// Whether the identity of `atlas` is RGBA8: the owner names the identity's own atlas or any
    /// of its companions (an identity is one format, §A1.4).
    #[must_use]
    pub fn is_rgba8(&self, atlas: &str) -> bool {
        let identity = identity_of(atlas);
        self.rgba8.iter().any(|name| identity_of(name) == identity)
    }
}

/// How [`encode_atlas`] encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeOptions {
    /// Worker threads (frames are encoded in parallel).
    pub threads: NonZeroUsize,
    /// The supercompression of the levels.
    pub supercompression: Supercompression,
    /// The trim margin exponent of the content rectangle (`media_style.ron`
    /// `frame_budget.trim_margin_mip`, D-3).
    pub trim_margin_mip: u32,
    /// Most layers an identity's atlases may hold together (`frame_budget.max_per_atlas`,
    /// §A2.1).
    pub max_composed_layers: u32,
    /// Whether to measure D-7 and D-7′ (information for the report and sheet); a byte check
    /// does not need them.
    pub measure: bool,
}

impl EncodeOptions {
    /// The options of `budget` (trim margin and layer cap) with `threads` workers, the default
    /// supercompression, and measurement on.
    #[must_use]
    pub fn of_budget(budget: &AtlasFrameBudget, threads: NonZeroUsize) -> Self {
        Self {
            threads,
            supercompression: SUPERCOMPRESSION,
            trim_margin_mip: budget.trim_margin_mip,
            max_composed_layers: budget.max_per_atlas,
            measure: true,
        }
    }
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
    /// The content rectangle the file holds (D-3), in frame pixels.
    pub trim: ContentRect,
    /// The format written.
    pub format: TextureFormat,
    /// The `ss.fallback` value, for an RGBA8 file.
    pub fallback: Option<String>,
    /// D-7's measures of the BC7 encoding (information; default when not measured).
    pub d7: VisualReport,
    /// D-7′'s measures of the BC7 encoding (information; empty when not measured).
    pub perceptual: PerceptualReport,
}

/// What [`check_atlas`] found for a file that passed.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOutcome {
    /// The KTX2 file.
    pub path: PathBuf,
    /// The measurement against the master, when it was asked for.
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

/// A master read from disk: manifest, frames and the PNG's SHA-256 (lowercase hex).
struct Master {
    meta: FlipbookAtlasMeta,
    frames: Vec<RgbaImage>,
    digest: String,
}

/// Reads `atlas`'s manifest from the textures directory and its PNG master where `store` says
/// ([`AtlasStore::master_png`]), and cuts the strip into frames.
fn load_master(store: AtlasStore<'_>, atlas: &str) -> Result<Master, GpuTextureError> {
    let invalid = |reason: String| GpuTextureError::Atlas {
        atlas: atlas.to_string(),
        reason,
    };
    let meta = FlipbookAtlasMeta::load_from_ron(&store.manifest(atlas))
        .map_err(|error| invalid(error.to_string()))?;
    let png = store.master_png(atlas)?;
    let bytes = std::fs::read(&png).map_err(|source| GpuTextureError::Io {
        path: png.clone(),
        source,
    })?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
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
    /// The identity's content rectangle the levels hold.
    trim: ContentRect,
    d7: VisualReport,
    perceptual: PerceptualReport,
}

/// One frame encoded: its levels' BC7 blocks and its D-7 terms.
type EncodedFrame = Result<(Vec<Vec<u8>>, FrameTerms), GpuTextureError>;

/// Encodes one frame's chain in BC7 and, when `measure`, decodes it and adds the frame to
/// `sums` (D-7′) and returns its D-7 terms (else default terms).
fn encode_and_measure_frame(
    atlas: &str,
    frame: &RgbaImage,
    (index, measure): (usize, bool),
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
    if !measure {
        return Ok((blocks, FrameTerms::default()));
    }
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

/// Encodes `master` (of the atlas `atlas`), trimmed to `trim`, in BC7 and measures it (D-7
/// and D-7′) against its trimmed chain.
fn encode_and_measure(
    master: Master,
    atlas: &str,
    trim: ContentRect,
    options: EncodeOptions,
) -> Result<AtlasEncoding, GpuTextureError> {
    let (states, frames) = par_fold(
        master.frames.len(),
        options.threads,
        AtlasSums::default,
        |sums, i| {
            let frame = trim.crop(&master.frames[i]);
            encode_and_measure_frame(atlas, &frame, (i, options.measure), sums)
        },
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
    let bc7_levels = (0..mips::chain_length(trim.width, trim.height))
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

/// The RGBA8 levels of `frames` trimmed to `trim`: each trimmed frame's mip chain, layer after
/// layer.
fn rgba8_levels(frames: &[RgbaImage], trim: ContentRect, threads: NonZeroUsize) -> Vec<Vec<u8>> {
    let (_, chains) = par_fold(
        frames.len(),
        threads,
        || (),
        |(), i| mips::mip_chain(&trim.crop(&frames[i])),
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

/// Refuses an identity whose members' layers together exceed `max` (§A2.1).
fn check_composed_layers(
    dir: &Path,
    atlas: &str,
    members: &[String],
    max: u32,
) -> Result<(), GpuTextureError> {
    let invalid = |member: &str, reason: String| GpuTextureError::Atlas {
        atlas: member.to_string(),
        reason,
    };
    let layers = members
        .iter()
        .map(|member| {
            FlipbookAtlasMeta::load_from_ron(&dir.join(format!("{member}.flipbook.ron")))
                .map(|meta| meta.total_frames)
                .map_err(|error| invalid(member, error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cap = AtlasFrameBudget {
        max_per_atlas: max,
        ..AtlasFrameBudget::LAYER_LIMIT_ONLY
    };
    cap.composed_layers(&layers)
        .map(|_| ())
        .map_err(|source| GpuTextureError::Budget {
            identity: identity_of(atlas).to_string(),
            source,
        })
}

/// The content rectangle of an identity (D-3): the union over the frames of every member
/// (`members`, with their `masters` in the same order), so a companion composed into the
/// identity's array has its size.
///
/// # Errors
/// [`GpuTextureError::Atlas`] when the members' frames differ in size.
fn identity_content_rect(
    atlas: &str,
    members: &[String],
    masters: &[Master],
    margin_mip: u32,
) -> Result<ContentRect, GpuTextureError> {
    let size = masters.first().map_or(0, |master| master.meta.frame_width);
    if let Some((member, other)) = members
        .iter()
        .zip(masters)
        .find(|(_, master)| master.meta.frame_width != size)
    {
        return Err(GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: format!(
                "its identity's atlas '{member}' has {}-pixel frames, not {size}",
                other.meta.frame_width
            ),
        });
    }
    Ok(mips::content_rect(
        masters.iter().flat_map(|master| &master.frames),
        size,
        margin_mip,
    ))
}

/// Encodes every atlas of `atlas`'s identity in `dir`: BC7, or all of them RGBA8 with
/// `ss.fallback = "owner"` when `policy` names the identity (§A2.3).
fn encode_identity_files(
    store: AtlasStore<'_>,
    atlas: &str,
    options: EncodeOptions,
    policy: &GpuFormatPolicy,
) -> Result<Vec<IdentityFile>, GpuTextureError> {
    let dir = store.textures;
    let members = identity_members(dir, atlas)?;
    check_composed_layers(dir, atlas, &members, options.max_composed_layers)?;
    let masters = members
        .iter()
        .map(|member| load_master(store, member))
        .collect::<Result<Vec<_>, _>>()?;
    let trim = identity_content_rect(atlas, &members, &masters, options.trim_margin_mip)?;
    let encodings = members
        .iter()
        .zip(masters)
        .map(|(member, master)| encode_and_measure(master, member, trim, options))
        .collect::<Result<Vec<_>, _>>()?;
    let owner_rgba8 = policy.is_rgba8(atlas);
    encodings
        .into_iter()
        .map(|e| {
            let fallback = owner_rgba8.then(|| FALLBACK_OWNER.to_string());
            let size = e.master.meta.frame_width;
            let (format, levels) = if fallback.is_some() {
                let levels = rgba8_levels(&e.master.frames, e.trim, options.threads);
                (TextureFormat::Rgba8Srgb, levels)
            } else {
                (TextureFormat::Bc7Srgb, e.bc7_levels)
            };
            let texture = TextureArray {
                format,
                width: e.trim.width,
                height: e.trim.height,
                layers: e.master.meta.total_frames,
                levels,
                key_values: key_values(&e.master.digest, e.trim, fallback.as_deref()),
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
/// encoder refusal; [`GpuTextureError::Budget`] for an identity over the layer cap;
/// [`GpuTextureError::Container`] or [`GpuTextureError::Io`] when a file cannot be written.
pub fn encode_identity<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    options: EncodeOptions,
    policy: &GpuFormatPolicy,
) -> Result<Vec<EncodeOutcome>, GpuTextureError> {
    let store = store.into();
    let dir = store.textures;
    let files = encode_identity_files(store, atlas, options, policy)?;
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
pub fn encode_atlas<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    options: EncodeOptions,
    policy: &GpuFormatPolicy,
) -> Result<EncodeOutcome, GpuTextureError> {
    let store = store.into();
    encode_identity(store, atlas, options, policy)?
        .into_iter()
        .find(|outcome| outcome.atlas == atlas)
        .ok_or_else(|| GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: "not among its identity's atlases".into(),
        })
}

/// Whether re-encoding `atlas`'s identity now gives exactly the bytes of `atlas`'s file: the
/// byte check of `encode-gpu --check --exact`, which re-derives the format from `policy` too.
///
/// # Errors
/// As [`encode_identity`], and [`GpuTextureError::Io`] when the file cannot be read.
pub fn encode_atlas_bytes_match<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    options: EncodeOptions,
    policy: &GpuFormatPolicy,
) -> Result<bool, GpuTextureError> {
    let store = store.into();
    let dir = store.textures;
    let path = gpu_texture_path(dir, atlas);
    let shipped = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    let options = EncodeOptions {
        measure: false,
        ..options
    };
    Ok(encode_identity_files(store, atlas, options, policy)?
        .iter()
        .any(|file| file.outcome.atlas == atlas && file.bytes == shipped))
}

/// The content rectangle a file records, if it is one this project writes for `master`:
/// whole 4-texel blocks inside the frame, with no visible texel of the master outside it (so
/// trimming dropped nothing). The reason as a sentence otherwise.
fn file_content_rect(
    header: &ktx2_file::Ktx2Header,
    master: &Master,
) -> Result<ContentRect, String> {
    let value = header
        .key_values
        .get(KEY_CONTENT_RECT)
        .ok_or_else(|| format!("{KEY_CONTENT_RECT} is missing"))?;
    let size = master.meta.frame_width;
    let rect = ContentRect::parse(value)
        .filter(|rect| rect.fits(size, size))
        .filter(|rect| {
            [rect.x, rect.y, rect.width, rect.height]
                .iter()
                .all(|v| v % ktx2_file::BC7_BLOCK_SIDE == 0)
        })
        .ok_or_else(|| {
            format!("{KEY_CONTENT_RECT} {value:?} is not whole blocks inside a {size}-pixel frame")
        })?;
    for (index, frame) in master.frames.iter().enumerate() {
        if let Some((x, y)) = rect.visible_outside(frame) {
            return Err(format!(
                "{KEY_CONTENT_RECT} {value:?} drops the visible texel ({x}, {y}) of frame {index}"
            ));
        }
    }
    Ok(rect)
}

/// The first difference between a file's header and key/value data and its master, if any;
/// also the format rule of §A2.3 (RGBA8 with `ss.fallback = "owner"` exactly when `rgba8`, the
/// owner naming the identity; else BC7 without it) and the content rectangle's
/// ([`file_content_rect`]: level 0 is its size).
fn header_mismatch(header: &ktx2_file::Ktx2Header, master: &Master, rgba8: bool) -> Option<String> {
    let expected = [
        (KEY_FORMAT, GPU_FORMAT_VERSION.to_string()),
        (KEY_SOURCE_PNG, master.digest.clone()),
        (KEY_ENCODER, ENCODER.to_string()),
        (KEY_MIP_FILTER, MIP_FILTER.to_string()),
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
    let fallback = header.key_values.get(KEY_FALLBACK).map(String::as_str);
    match (header.format, fallback) {
        (TextureFormat::Rgba8Srgb, None) => {
            return Some(format!("an RGBA8 file without {KEY_FALLBACK}"));
        }
        (TextureFormat::Rgba8Srgb, Some(value)) if value != FALLBACK_OWNER => {
            return Some(format!(
                "{KEY_FALLBACK} is {value:?}, expected {FALLBACK_OWNER:?}"
            ));
        }
        (TextureFormat::Bc7Srgb, Some(_)) => {
            return Some(format!("a BC7 file with {KEY_FALLBACK}"));
        }
        _ => {}
    }
    match (header.format, rgba8) {
        (TextureFormat::Bc7Srgb, true) => {
            return Some("BC7, but the owner names its identity in gpu_format.rgba8".into());
        }
        (TextureFormat::Rgba8Srgb, false) => {
            return Some(
                "RGBA8, but the owner does not name its identity in gpu_format.rgba8".into(),
            );
        }
        _ => {}
    }
    let rect = match file_content_rect(header, master) {
        Ok(rect) => rect,
        Err(reason) => return Some(reason),
    };
    let chain = u32::try_from(mips::chain_length(rect.width, rect.height)).unwrap_or(u32::MAX);
    let geometry = (
        header.width,
        header.height,
        header.layers,
        header.level_count,
    );
    let wanted = (rect.width, rect.height, master.meta.total_frames, chain);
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

/// Measures a BC7 `texture` holding `trim` against `master`'s trimmed chain (D-7 and D-7′).
fn measure_bc7(
    texture: &TextureArray,
    master: &Master,
    trim: ContentRect,
) -> Result<(VisualReport, PerceptualReport), Ktx2Error> {
    let levels = texture.levels.len();
    let (states, frames) = par_fold(
        master.frames.len(),
        check_threads(),
        AtlasSums::default,
        |sums, i| -> Result<FrameTerms, Ktx2Error> {
            let chain = mips::mip_chain(&trim.crop(&master.frames[i]));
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

/// Checks `<dir>/<atlas>.ktx2` against its master, manifest and `policy` (digest, layers, size,
/// levels, keys, the format rule, a uniform identity), and with `measure` decodes it: an RGBA8
/// file must be exactly the master's chain, and a BC7 file's D-7 and D-7′ numbers are reported
/// (every level, every frame) as information, never as a failure (§A2.3).
///
/// # Errors
/// [`GpuTextureError::Io`] for a missing file; [`GpuTextureError::Container`] for a malformed
/// one; [`GpuTextureError::Mismatch`] for a stale digest (a PNG changed after encoding), a
/// layer count, size, level count or key that differs, an RGBA8 file the owner did not name or
/// without `ss.fallback = "owner"` (or a BC7 file with it, or of a named identity), an identity
/// of mixed formats, or RGBA8 levels that are not the master's; the errors of reading the
/// master as [`encode_atlas`].
pub fn check_atlas<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    policy: &GpuFormatPolicy,
    measure: bool,
) -> Result<CheckOutcome, GpuTextureError> {
    let store = store.into();
    let dir = store.textures;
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
    let master = load_master(store, atlas)?;
    if let Some(reason) = header_mismatch(&header, &master, policy.is_rgba8(atlas)) {
        return Err(GpuTextureError::Mismatch { path, reason });
    }
    if let Some(reason) = identity_mismatch(dir, atlas, header.format)? {
        return Err(GpuTextureError::Mismatch { path, reason });
    }
    let fallback = header.key_values.get(KEY_FALLBACK).cloned();
    if !measure {
        return Ok(CheckOutcome { path, report: None });
    }
    let texture = ktx2_file::read(&bytes).map_err(container)?;
    let trim = file_content_rect(&header, &master).map_err(|reason| GpuTextureError::Mismatch {
        path: path.clone(),
        reason,
    })?;
    if texture.format == TextureFormat::Rgba8Srgb {
        if rgba8_levels(&master.frames, trim, check_threads()) != texture.levels {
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
    let (d7, perceptual) = measure_bc7(&texture, &master, trim).map_err(container)?;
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

/// One frame of `atlas` from its PNG master and decoded from its KTX2 (level 0, placed back
/// into the whole frame from its content rectangle), for the comparison sheet: `frame`, or the
/// middle frame of the atlas. Returns the two frames and the frame's index.
///
/// # Errors
/// As [`check_atlas`] without bars, and [`GpuTextureError::Mismatch`] for a frame the atlas
/// does not hold.
pub fn frame_pair<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    frame: Option<u32>,
    policy: &GpuFormatPolicy,
) -> Result<(RgbaImage, RgbaImage, u32), GpuTextureError> {
    let store = store.into();
    let dir = store.textures;
    check_atlas(store, atlas, policy, false)?;
    let path = gpu_texture_path(dir, atlas);
    let bytes = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    let texture = ktx2_file::read(&bytes).map_err(|source| GpuTextureError::Container {
        path: path.clone(),
        source,
    })?;
    let mut master = load_master(store, atlas)?;
    let index = frame.unwrap_or(texture.layers / 2);
    if index >= texture.layers {
        return Err(GpuTextureError::Mismatch {
            path,
            reason: format!("no frame {index} in {} layers", texture.layers),
        });
    }
    let trim = shipped_content_rect(&texture, &path)?;
    let decoded = decode_layer(&texture, 0, index as usize)
        .map_err(|source| GpuTextureError::Container { path, source })?;
    let decoded = trim.untrim(&decoded, master.meta.frame_width, 0);
    Ok((master.frames.swap_remove(index as usize), decoded, index))
}

/// The content rectangle of a file `check_atlas` has passed.
///
/// # Errors
/// [`GpuTextureError::Mismatch`] when its value does not parse (a file changed since).
fn shipped_content_rect(
    texture: &TextureArray,
    path: &Path,
) -> Result<ContentRect, GpuTextureError> {
    texture
        .key_values
        .get(KEY_CONTENT_RECT)
        .and_then(|value| ContentRect::parse(value))
        .ok_or_else(|| GpuTextureError::Mismatch {
            path: path.to_path_buf(),
            reason: format!("{KEY_CONTENT_RECT} is missing or malformed"),
        })
}

/// One frame's reference chain and BC7 chain, level 0 first.
pub type ChainPair = (Vec<RgbaImage>, Vec<RgbaImage>);

/// The reference chain (from the PNG master) and the BC7 chain (encoded and decoded now, in
/// memory, whatever format the shipped file has) of the given frames of `atlas` in `dir`, with
/// the atlas's manifest: what the play-scale sheet draws (§A1.5).
///
/// # Errors
/// As [`encode_atlas`]; [`GpuTextureError::Atlas`] for a frame the atlas does not hold.
pub fn reference_and_bc7_chains<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    frames: &[u32],
    threads: NonZeroUsize,
) -> Result<(FlipbookAtlasMeta, Vec<ChainPair>), GpuTextureError> {
    let store = store.into();
    let master = load_master(store, atlas)?;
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

/// The reference chain (from the PNG master) and the shipped chain (every level of the given
/// layers decoded from `<dir>/<atlas>.ktx2`, checked against `policy` first, and placed back
/// into the whole frame of its level from the content rectangle) of the given frames
/// of `atlas`, with the atlas's manifest: what the owner's sheet draws (Amendment 2 §A2.3), so
/// the sheet shows exactly the encode that would be committed.
///
/// # Errors
/// As [`check_atlas`] without measuring; [`GpuTextureError::Atlas`] for a frame the atlas does
/// not hold; [`GpuTextureError::Container`] for a level that cannot be decoded.
pub fn reference_and_shipped_chains<'a>(
    store: impl Into<AtlasStore<'a>>,
    atlas: &str,
    frames: &[u32],
    policy: &GpuFormatPolicy,
) -> Result<(FlipbookAtlasMeta, Vec<ChainPair>), GpuTextureError> {
    let store = store.into();
    let dir = store.textures;
    check_atlas(store, atlas, policy, false)?;
    let path = gpu_texture_path(dir, atlas);
    let container = |source| GpuTextureError::Container {
        path: path.clone(),
        source,
    };
    let bytes = std::fs::read(&path).map_err(|source| GpuTextureError::Io {
        path: path.clone(),
        source,
    })?;
    let texture = ktx2_file::read(&bytes).map_err(container)?;
    let trim = shipped_content_rect(&texture, &path)?;
    let master = load_master(store, atlas)?;
    if let Some(bad) = frames.iter().find(|f| **f >= master.meta.total_frames) {
        return Err(GpuTextureError::Atlas {
            atlas: atlas.to_string(),
            reason: format!("no frame {bad}"),
        });
    }
    let size = master.meta.frame_width;
    let chains = frames
        .iter()
        .map(|frame| {
            let shipped = (0..texture.levels.len())
                .map(|level| {
                    decode_layer(&texture, level, *frame as usize)
                        .map(|decoded| trim.untrim(&decoded, size, level))
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(container)?;
            Ok((mips::mip_chain(&master.frames[*frame as usize]), shipped))
        })
        .collect::<Result<Vec<_>, GpuTextureError>>()?;
    Ok((master.meta, chains))
}
