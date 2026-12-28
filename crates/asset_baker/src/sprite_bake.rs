//! Baking a generated still with real transparency into a square billboard sprite (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, D-6), with its provenance record.
//!
//! # Responsibility
//! - [`bake_sprite`]: the pixel algorithm (version [`SPRITE_ALGORITHM_VERSION`]):
//!   1. **trim** to the bounding box of the pixels that are not clear
//!      (`α > clear_alpha_max`, `media_style.ron`; Nano Banana 3 leaves faint traces below it);
//!   2. **square and anchor** the box in a canvas of side `max(w, h) + 2·margin`, centred
//!      horizontally, its lowest non-clear row `margin` above the canvas bottom
//!      ([`SpriteAnchor::BottomCentre`]);
//!   3. **resample** the canvas to `size_px²` by an area filter in premultiplied linear light
//!      ([`resample_area_premultiplied`]), with the exact-rational taps of the canonical
//!      decode's area scaler (`canonical_decode::area_scale`), then un-premultiply;
//!   4. **edge padding**: every clear pixel takes the colour of the nearest visible one
//!      (`matte::refine::pad_frame`), so bilinear sampling never pulls black into the edge.
//! - [`SpriteProvenance`]: the strict record `<sprite stem>.provenance.ron` written next to the
//!   sprite: the source still (media repository commit and path, hash, size, generator, prompt
//!   hash, ledger line), the bake parameters and the still's measures.
//! - [`bake_sprite_files`]: the whole `asset_baker bake-sprite` run: find the still's ledger
//!   line by its bytes, check the still (P-S1 to P-S5), bake, write the PNG and the record.
//!
//! # How it fits
//! Stills come from the media repository (Flow, `import-handin --still`) or from the image API
//! (`generate-still`); either way the ledger has a line with the still's SHA-256 and its
//! prompt ([`crate::still_handin::find_still_line`]). `verify-media` re-bakes each record with
//! [`rebake_sprite`] and compares bytes.
//!
//! # Invariants
//! - The baker never makes alpha: a still that fails a check is refused; the only alpha
//!   arithmetic is the area average of the source's own coverage.
//! - Integer arithmetic throughout the resample, plus the sRGB tables of the canonical decode,
//!   so a bake gives the same bytes on every host; the PNG encoder's settings are fixed.
//! - Nothing is written unless every check passed; the PNG and the record are written
//!   atomically.

use crate::canonical_decode::area_scale::axis_taps;
use crate::canonical_decode::colour::{linear_to_srgb, srgb_to_linear};
use crate::ledger::{read_ledger_numbered, sha256_hex, LedgerError};
use crate::matte::refine::pad_frame;
use crate::still::{check_still, read_still, PixelBox, SpriteBakeSpec, StillError, StillLimits};
use crate::still::{subject_box, StillMeasures};
use crate::still_handin::{find_still_line, StillLine, StillLineError};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageEncoder, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The version of the pixel algorithm of [`bake_sprite`]; a change of output bumps it.
pub const SPRITE_ALGORITHM_VERSION: u32 = 1;

/// The `format_version` of a [`SpriteProvenance`] record.
pub const SPRITE_PROVENANCE_FORMAT_VERSION: u32 = 1;

/// The resample named in every record.
pub const SPRITE_RESAMPLE: &str = "area, premultiplied, linear light";

/// Extension of a sprite's record, after its stem.
pub const SPRITE_PROVENANCE_SUFFIX: &str = ".provenance.ron";

/// One linear-light unit of the resample's fixed point.
const LINEAR_ONE: u64 = 65_535;

/// Where the trimmed subject sits in the square canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpriteAnchor {
    /// Centred horizontally, its lowest row `margin` above the canvas bottom: the client puts
    /// the quad's bottom edge on the ground, so the object's foot touches the terrain.
    BottomCentre,
}

/// The media repository file a sprite was baked from.
///
/// A picture made through the image API is baked before the media repository's owner has filed
/// it: its record then says so with `commit: None`, and names the path it is to be filed under.
/// The ledger line and the still's SHA-256 identify it either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteMedia {
    /// The media repository commit that holds the still, 40 lowercase hex digits; `None` while
    /// the still is not filed there.
    pub commit: Option<String>,
    /// The still's path relative to the repository root, `/`-separated.
    pub path: String,
}

/// The source still of a sprite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteSource {
    /// Where the still is in the media repository.
    pub media: SpriteMedia,
    /// SHA-256 of the still's file, lowercase hex.
    pub sha256: String,
    /// The still's width in pixels.
    pub width: u32,
    /// The still's height in pixels.
    pub height: u32,
    /// The generator, as the ledger line names it.
    pub generator: String,
    /// SHA-256 of the prompt the still was generated from.
    pub prompt_sha256: String,
    /// One-based line of the ledger that records the still's bytes.
    pub ledger_line: usize,
}

/// The bake parameters of a sprite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteBakeRecord {
    /// [`SPRITE_ALGORITHM_VERSION`] at bake time.
    pub algorithm_version: u32,
    /// Canvas margin, per mille of the trimmed subject's longer side.
    pub margin_permille: u32,
    /// The sprite's side in pixels.
    pub size_px: u32,
    /// Where the subject sits.
    pub anchor: SpriteAnchor,
    /// The highest alpha the trim treats as clear.
    pub clear_alpha_max: u8,
    /// [`SPRITE_RESAMPLE`].
    pub resample: String,
    /// The trimmed subject's box in the still: left, top, width, height.
    pub trimmed_box: PixelBox,
}

/// `<sprite stem>.provenance.ron`: what a billboard sprite was baked from and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteProvenance {
    /// [`SPRITE_PROVENANCE_FORMAT_VERSION`].
    pub format_version: u32,
    /// The sprite's file name (in the same directory).
    pub sprite: String,
    /// SHA-256 of the sprite's file.
    pub sprite_sha256: String,
    /// The `map_entity_visuals.ron` entry the sprite is drawn for.
    pub catalog_entry: String,
    /// The still it was baked from.
    pub source: SpriteSource,
    /// The bake's parameters.
    pub bake: SpriteBakeRecord,
    /// The still's P-S1 to P-S5 measures.
    pub checks: StillMeasures,
}

/// Failures of a sprite bake.
#[derive(Debug, thiserror::Error)]
pub enum SpriteError {
    /// The still was refused or could not be read.
    #[error(transparent)]
    Still(#[from] StillError),
    /// The still has no visible pixel.
    #[error("the still has no pixel that is not clear")]
    NothingVisible,
    /// The canvas would be too large to resample in integers.
    #[error("the canvas side {side} px is beyond the resample's range")]
    CanvasTooLarge {
        /// The canvas side.
        side: u32,
    },
    /// A file could not be read or written.
    #[error("sprite I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// The PNG could not be encoded.
    #[error("sprite PNG encoding failed: {0}")]
    Encode(#[source] image::ImageError),
    /// The record could not be written or parsed.
    #[error("sprite record '{path}': {reason}")]
    Record {
        /// The record.
        path: PathBuf,
        /// What is wrong.
        reason: String,
    },
    /// The still is not inside the media checkout.
    #[error("the still '{path}' is not inside the media checkout '{root}'")]
    MediaPathOutside {
        /// The still.
        path: PathBuf,
        /// The checkout's root.
        root: PathBuf,
    },
    /// The ledger could not be read.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    /// The ledger has no fitting line for the still.
    #[error(transparent)]
    Line(#[from] StillLineError),
    /// The ledger line is for another catalog entry.
    #[error("the still's ledger line {line} is for '{recorded}', not '{requested}'")]
    WrongEntry {
        /// The ledger line.
        line: usize,
        /// The entry it names.
        recorded: String,
        /// The entry asked for.
        requested: String,
    },
    /// A sprite name that could leave its directory.
    #[error("sprite name '{0}' is not made of [a-z0-9_]")]
    BadName(String),
}

/// A baked sprite and the box it was trimmed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakedSprite {
    /// The sprite, `size_px²`, straight alpha, sRGB.
    pub image: RgbaImage,
    /// The trimmed subject's box in the still.
    pub trimmed_box: PixelBox,
}

/// The canvas of step 2: its side and the subject's top-left corner in it.
fn canvas_layout(trimmed: (u32, u32), margin_permille: u32) -> (u32, (u32, u32)) {
    let (w, h) = trimmed;
    let longer = u64::from(w.max(h));
    let margin =
        u32::try_from((longer * u64::from(margin_permille)).div_ceil(1000)).unwrap_or(u32::MAX);
    let side = w.max(h).saturating_add(margin.saturating_mul(2));
    let left = (side - w) / 2;
    let top = side - margin - h;
    (side, (left, top))
}

/// The sRGB byte to linear light in units of `1 / LINEAR_ONE`, by the canonical decode's table.
fn linear_table() -> [u64; 256] {
    let mut table = [0_u64; 256];
    for (value, slot) in (0_u8..=255).zip(table.iter_mut()) {
        // PERFORMANCE RATIONALE:
        // Why: the resample works in integers so its bytes are identical on every host.
        // What: the canonical f32 table rounded once to 16-bit fixed point.
        // Trade-off: 1/65535 quantisation of linear light, far below one sRGB step.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let fixed = (f64::from(srgb_to_linear(value)) * LINEAR_ONE as f64 + 0.5) as u64;
        *slot = fixed.min(LINEAR_ONE);
    }
    table
}

/// `source` (straight alpha) scaled to `output` (width, height) by the area filter in
/// premultiplied linear light, then returned to straight sRGB bytes. A pixel whose alpha rounds
/// to 0 is `(0, 0, 0, 0)`.
///
/// Each source pixel contributes `(a·L(r), a·L(g), a·L(b), a)` with the exact integer weights of
/// [`axis_taps`] (they sum to the source width, and height, along each axis); an output's alpha
/// is its weighted sum over `width·height`, rounded, and its colour the weighted colour sum over
/// the weighted alpha sum.
///
/// # Errors
/// [`SpriteError::CanvasTooLarge`] for an empty size or a source whose sums could overflow 64
/// bits.
pub fn resample_area_premultiplied(
    source: &RgbaImage,
    output: (u32, u32),
) -> Result<RgbaImage, SpriteError> {
    let (source_width, source_height) = source.dimensions();
    // 65535·255 per pixel times the width·height weight must stay below 2^64.
    let too_large = source_width > 1 << 15 || source_height > 1 << 15;
    if too_large || source_width == 0 || source_height == 0 || output.0 == 0 || output.1 == 0 {
        return Err(SpriteError::CanvasTooLarge {
            side: source_width.max(source_height),
        });
    }
    let table = linear_table();
    let columns = axis_taps(source_width, output.0);
    let rows = axis_taps(source_height, output.1);
    let (width, out_width) = (source_width as usize, output.0 as usize);
    // PERFORMANCE RATIONALE:
    // Why: a separable filter visits each source pixel once per axis instead of once per
    // overlapping output pixel in two dimensions.
    // What: one horizontal pass into unnormalised u64 sums per source row, then a vertical pass.
    // Trade-off: a `height × output width × 4` buffer of u64 (about 46 MB for a 2K still), bake
    // only.
    let mut horizontal = vec![0_u64; 4 * out_width * width];
    for (row, sums) in source
        .as_raw()
        .chunks_exact(4 * width)
        .zip(horizontal.chunks_exact_mut(4 * out_width))
    {
        for (tap, sum) in columns.iter().zip(sums.as_chunks_mut::<4>().0) {
            for (offset, weight) in tap.weights.iter().enumerate() {
                let at = 4 * (tap.first + offset);
                let alpha = u64::from(row[at + 3]);
                let weight = u64::from(*weight);
                for channel in 0..3 {
                    sum[channel] += weight * table[usize::from(row[at + channel])] * alpha;
                }
                sum[3] += weight * alpha;
            }
        }
    }
    let area = u64::from(source_width) * u64::from(source_height);
    let mut out = RgbaImage::new(output.0, output.1);
    for (y, tap) in rows.iter().enumerate() {
        for x in 0..out_width {
            let mut acc = [0_u64; 4];
            for (offset, weight) in tap.weights.iter().enumerate() {
                let at = 4 * ((tap.first + offset) * out_width + x);
                for (channel, value) in acc.iter_mut().enumerate() {
                    *value += u64::from(*weight) * horizontal[at + channel];
                }
            }
            let alpha = u8::try_from((acc[3] + area / 2) / area).unwrap_or(u8::MAX);
            let pixel = if alpha == 0 {
                [0; 4]
            } else {
                let colour = |sum: u64| {
                    let linear = (sum + acc[3] / 2) / acc[3];
                    #[allow(clippy::cast_precision_loss)]
                    let unit = linear.min(LINEAR_ONE) as f32 / LINEAR_ONE as f32;
                    linear_to_srgb(unit)
                };
                [colour(acc[0]), colour(acc[1]), colour(acc[2]), alpha]
            };
            #[allow(clippy::cast_possible_truncation)]
            out.put_pixel(x as u32, y as u32, Rgba(pixel));
        }
    }
    Ok(out)
}

/// Bakes `still` (straight alpha) into a square sprite by the algorithm of the module docs,
/// trimming the pixels whose alpha is at most `clear_alpha_max`.
///
/// # Errors
/// [`SpriteError::NothingVisible`] for a still without a pixel above `clear_alpha_max`, and
/// [`SpriteError::CanvasTooLarge`].
pub fn bake_sprite(
    still: &RgbaImage,
    spec: &SpriteBakeSpec,
    clear_alpha_max: u8,
) -> Result<BakedSprite, SpriteError> {
    let trimmed_box = subject_box(still, clear_alpha_max).ok_or(SpriteError::NothingVisible)?;
    let (x0, y0, w, h) = trimmed_box;
    let (side, (left, top)) = canvas_layout((w, h), spec.margin_permille);
    let mut canvas = RgbaImage::new(side, side);
    for y in 0..h {
        for x in 0..w {
            canvas.put_pixel(left + x, top + y, *still.get_pixel(x0 + x, y0 + y));
        }
    }
    let mut image = resample_area_premultiplied(&canvas, (spec.size_px, spec.size_px))?;
    pad_frame(&mut image, spec.size_px);
    Ok(BakedSprite { image, trimmed_box })
}

/// `image` as PNG bytes with fixed encoder settings (RGBA8).
///
/// # Errors
/// [`SpriteError::Encode`].
pub fn encode_sprite_png(image: &RgbaImage) -> Result<Vec<u8>, SpriteError> {
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(SpriteError::Encode)?;
    Ok(bytes)
}

/// The record's RON text, with `\n` line ends on every host.
///
/// # Errors
/// [`SpriteError::Record`] when it cannot be serialised.
pub fn render_provenance(record: &SpriteProvenance, path: &Path) -> Result<String, SpriteError> {
    let config = ron::ser::PrettyConfig::new().new_line("\n".to_string());
    ron::ser::to_string_pretty(record, config)
        .map(|text| text + "\n")
        .map_err(|error| SpriteError::Record {
            path: path.to_path_buf(),
            reason: error.to_string(),
        })
}

/// Reads a sprite's record strictly.
///
/// # Errors
/// [`SpriteError::Io`], or [`SpriteError::Record`] for a record that does not parse or has
/// another format version.
pub fn load_provenance(path: &Path) -> Result<SpriteProvenance, SpriteError> {
    let text = std::fs::read_to_string(path).map_err(|source| SpriteError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let record: SpriteProvenance = ron::from_str(&text).map_err(|error| SpriteError::Record {
        path: path.to_path_buf(),
        reason: error.to_string(),
    })?;
    if record.format_version != SPRITE_PROVENANCE_FORMAT_VERSION {
        return Err(SpriteError::Record {
            path: path.to_path_buf(),
            reason: format!("format_version {} is not read", record.format_version),
        });
    }
    Ok(record)
}

/// Writes `bytes` to `path` through a temporary file in the same directory.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), SpriteError> {
    let io = |source| SpriteError::Io {
        path: path.to_path_buf(),
        source,
    };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(io)?;
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    std::fs::write(temp.path(), bytes).map_err(io)?;
    temp.persist(path).map_err(|error| io(error.error))?;
    Ok(())
}

/// `path` relative to `root`, `/`-separated, if it is inside it.
fn relative_inside(root: &Path, path: &Path) -> Result<String, SpriteError> {
    let outside = || SpriteError::MediaPathOutside {
        path: path.to_path_buf(),
        root: root.to_path_buf(),
    };
    let resolved = path.canonicalize().map_err(|source| SpriteError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let inner = resolved.strip_prefix(root).map_err(|_| outside())?;
    let parts = inner
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str().ok_or_else(outside),
            _ => Err(outside()),
        })
        .collect::<Result<Vec<&str>, _>>()?;
    if parts.is_empty() {
        return Err(outside());
    }
    Ok(parts.join("/"))
}

/// One `bake-sprite` run.
#[derive(Debug, Clone, Copy)]
pub struct SpriteBakeRequest<'a> {
    /// The folder laid out as the media repository that holds the still.
    pub media_root: &'a Path,
    /// The media repository commit `media_root` is a checkout of; `None` for downloads that are
    /// not filed there yet.
    pub media_commit: Option<&'a str>,
    /// The still, inside `media_root`.
    pub still: &'a Path,
    /// The `map_entity_visuals.ron` entry it is for.
    pub catalog_entry: &'a str,
    /// The sprite's file stem (`[a-z0-9_]`), e.g. `mineral_field`.
    pub name: &'a str,
    /// The ledger that recorded the still.
    pub ledger: &'a Path,
    /// The directory the sprite and its record are written to.
    pub out_dir: &'a Path,
    /// The check limits.
    pub limits: &'a StillLimits,
    /// The bake parameters.
    pub spec: &'a SpriteBakeSpec,
}

/// The sprite's PNG path and record path in `out_dir`.
///
/// # Errors
/// [`SpriteError::BadName`] for a name not made of `[a-z0-9_]`.
pub fn sprite_paths(out_dir: &Path, name: &str) -> Result<(PathBuf, PathBuf), SpriteError> {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !plain {
        return Err(SpriteError::BadName(name.to_string()));
    }
    Ok((
        out_dir.join(format!("{name}.png")),
        out_dir.join(format!("{name}{SPRITE_PROVENANCE_SUFFIX}")),
    ))
}

/// Runs `request` (module docs) and returns the record it wrote.
///
/// # Errors
/// Every [`SpriteError`]: a still outside the checkout, without a ledger line for its bytes or
/// for another entry, a still check, and I/O.
pub fn bake_sprite_files(request: &SpriteBakeRequest<'_>) -> Result<SpriteProvenance, SpriteError> {
    let (png_path, record_path) = sprite_paths(request.out_dir, request.name)?;
    let media_path = relative_inside(request.media_root, request.still)?;
    let (bytes, still) = read_still(request.still)?;
    let sha256 = sha256_hex(&bytes);
    let ledger = read_ledger_numbered(request.ledger)?;
    let line: StillLine = find_still_line(&ledger, &sha256)?;
    if line.catalog_entry != request.catalog_entry {
        return Err(SpriteError::WrongEntry {
            line: line.line,
            recorded: line.catalog_entry,
            requested: request.catalog_entry.to_string(),
        });
    }
    let checks = check_still(&still, request.limits)?;
    let baked = bake_sprite(&still, request.spec, request.limits.clear_alpha_max)?;
    let png = encode_sprite_png(&baked.image)?;
    let record = SpriteProvenance {
        format_version: SPRITE_PROVENANCE_FORMAT_VERSION,
        sprite: format!("{}.png", request.name),
        sprite_sha256: sha256_hex(&png),
        catalog_entry: request.catalog_entry.to_string(),
        source: SpriteSource {
            media: SpriteMedia {
                commit: request.media_commit.map(str::to_string),
                path: media_path,
            },
            sha256,
            width: still.width(),
            height: still.height(),
            generator: line.generator,
            prompt_sha256: sha256_hex(line.prompt.as_bytes()),
            ledger_line: line.line,
        },
        bake: SpriteBakeRecord {
            algorithm_version: SPRITE_ALGORITHM_VERSION,
            margin_permille: request.spec.margin_permille,
            size_px: request.spec.size_px,
            anchor: SpriteAnchor::BottomCentre,
            clear_alpha_max: request.limits.clear_alpha_max,
            resample: SPRITE_RESAMPLE.to_string(),
            trimmed_box: baked.trimmed_box,
        },
        checks,
    };
    let text = render_provenance(&record, &record_path)?;
    write_atomic(&png_path, &png)?;
    write_atomic(&record_path, text.as_bytes())?;
    Ok(record)
}

/// Re-bakes `record`'s still from a checkout of its media commit (`checkout` is the root of
/// that commit's tree) and returns the sprite's PNG bytes; `verify-media` compares them with
/// the record's `sprite_sha256`.
///
/// # Errors
/// [`SpriteError::Record`] for a record whose media path could leave the checkout or whose
/// still's hash differs, and the errors of the bake.
pub fn rebake_sprite(record: &SpriteProvenance, checkout: &Path) -> Result<Vec<u8>, SpriteError> {
    let still_path =
        crate::provenance::resolve(checkout, &record.source.media.path).ok_or_else(|| {
            SpriteError::Record {
                path: PathBuf::from(&record.sprite),
                reason: format!(
                    "media path '{}' is not a plain path",
                    record.source.media.path
                ),
            }
        })?;
    let (bytes, still) = read_still(&still_path)?;
    if sha256_hex(&bytes) != record.source.sha256 {
        return Err(SpriteError::Record {
            path: still_path,
            reason: "the still's SHA-256 differs from the record's".to_string(),
        });
    }
    let spec = SpriteBakeSpec {
        margin_permille: record.bake.margin_permille,
        size_px: record.bake.size_px,
    };
    encode_sprite_png(&bake_sprite(&still, &spec, record.bake.clear_alpha_max)?.image)
}

/// The sprite records in `dir` (`*.provenance.ron` that parse as [`SpriteProvenance`]),
/// sorted by file name; a missing directory has none.
///
/// # Errors
/// [`SpriteError::Io`] for a directory that cannot be listed, and the errors of
/// [`load_provenance`] for a record that does not parse.
pub fn sprite_records(dir: &Path) -> Result<Vec<(PathBuf, SpriteProvenance)>, SpriteError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(SpriteError::Io {
                path: dir.to_path_buf(),
                source,
            })
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(SPRITE_PROVENANCE_SUFFIX))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| load_provenance(&path).map(|record| (path, record)))
        .collect()
}

/// Checks a sprite record against a checkout of its media commit (`<checkouts>/<commit>/`): the
/// committed sprite hashes as recorded, and the re-bake of the still gives the same bytes
/// (`verify-media`, plan T-6). A record without a commit has no checkout to re-bake from, so only
/// the committed sprite is checked; the caller says so. Returns every failure; empty means
/// verified.
#[must_use]
pub fn verify_sprite(
    record_path: &Path,
    record: &SpriteProvenance,
    checkouts: &Path,
) -> Vec<String> {
    let mut failures = Vec::new();
    let dir = record_path.parent().unwrap_or_else(|| Path::new("."));
    match std::fs::read(dir.join(&record.sprite)) {
        Ok(bytes) if sha256_hex(&bytes) == record.sprite_sha256 => {}
        Ok(_) => failures.push(format!(
            "{}: the committed sprite's SHA-256 differs",
            record.sprite
        )),
        Err(error) => failures.push(format!("{}: {error}", record.sprite)),
    }
    let Some(commit) = &record.source.media.commit else {
        return failures;
    };
    let checkout = checkouts.join(commit);
    match rebake_sprite(record, &checkout) {
        Ok(png) if sha256_hex(&png) == record.sprite_sha256 => {}
        Ok(_) => failures.push(format!(
            "{}: the re-bake differs from the record",
            record.sprite
        )),
        Err(error) => failures.push(format!("{}: re-bake failed: {error}", record.sprite)),
    }
    failures
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn spec() -> SpriteBakeSpec {
        SpriteBakeSpec {
            margin_permille: 20,
            size_px: 64,
        }
    }

    /// A 300×200 still with an opaque 100×50 block at (120, 60) and a soft column under it.
    fn still() -> RgbaImage {
        RgbaImage::from_fn(300, 200, |x, y| {
            if (120..220).contains(&x) && (60..110).contains(&y) {
                Rgba([200, 120, 40, 255])
            } else if (160..170).contains(&x) && (110..120).contains(&y) {
                Rgba([200, 120, 40, 128])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }

    #[test]
    fn the_trim_box_is_the_visible_bounds() {
        let baked = bake_sprite(&still(), &spec(), 0).expect("bakes");
        assert_eq!(baked.trimmed_box, (120, 60, 100, 60));
        assert_eq!(baked.image.dimensions(), (64, 64));
    }

    #[test]
    fn the_subject_sits_on_the_bottom_margin_centred() {
        // Longer side 100, margin 2 px, canvas 104: the subject spans rows 42..102.
        let (side, (left, top)) = canvas_layout((100, 60), 20);
        assert_eq!((side, left, top), (104, 2, 42));
        assert_eq!(side - (top + 60), 2);
        // A tall subject is centred horizontally.
        assert_eq!(canvas_layout((10, 100), 20), (104, (47, 2)));
    }

    #[test]
    fn the_lowest_visible_row_of_the_sprite_is_at_the_margin() {
        let baked = bake_sprite(&still(), &spec(), 0).expect("bakes");
        let lowest = (0..64)
            .rev()
            .find(|&y| (0..64).any(|x| baked.image.get_pixel(x, y)[3] > 0))
            .expect("visible rows");
        // 2 of 104 canvas rows are margin: about 1.2 of 64 sprite rows.
        assert!((61..=62).contains(&lowest), "lowest visible row {lowest}");
    }

    #[test]
    fn the_resample_keeps_premultiplied_energy() {
        let canvas = RgbaImage::from_fn(90, 90, |x, y| {
            Rgba([
                u8::try_from((x * 2) % 256).unwrap_or(0),
                90,
                200,
                u8::try_from((y * 3) % 256).unwrap_or(0),
            ])
        });
        let out = resample_area_premultiplied(&canvas, (30, 30)).expect("resamples");
        let alpha_in: u64 = canvas.pixels().map(|p| u64::from(p[3])).sum();
        let alpha_out: u64 = out.pixels().map(|p| u64::from(p[3])).sum();
        // Each output pixel averages 9 source pixels: totals match within rounding.
        let expected = alpha_in / 9;
        assert!(
            alpha_out.abs_diff(expected) <= 900 / 2,
            "{alpha_out} vs {expected}"
        );
    }

    #[test]
    fn an_opaque_uniform_block_keeps_its_colour() {
        let canvas = RgbaImage::from_pixel(40, 40, Rgba([200, 120, 40, 255]));
        let out = resample_area_premultiplied(&canvas, (13, 13)).expect("resamples");
        assert!(out.pixels().all(|p| p.0 == [200, 120, 40, 255]));
        let wide = resample_area_premultiplied(&canvas, (7, 3)).expect("resamples");
        assert_eq!(wide.dimensions(), (7, 3));
        assert!(wide.pixels().all(|p| p.0 == [200, 120, 40, 255]));
    }

    #[test]
    fn edge_padding_leaves_no_black_under_clear_pixels_next_to_the_subject() {
        let baked = bake_sprite(&still(), &spec(), 0).expect("bakes");
        let image = &baked.image;
        for (x, y, pixel) in image.enumerate_pixels() {
            if pixel[3] != 0 {
                continue;
            }
            let next_to_subject =
                [(-1_i64, 0_i64), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|(dx, dy)| {
                        let nx = u32::try_from(i64::from(x) + dx).ok().filter(|v| *v < 64);
                        let ny = u32::try_from(i64::from(y) + dy).ok().filter(|v| *v < 64);
                        matches!((nx, ny), (Some(nx), Some(ny)) if image.get_pixel(nx, ny)[3] > 0)
                    });
            if next_to_subject {
                assert_ne!(&pixel.0[..3], &[0, 0, 0], "black under ({x}, {y})");
            }
        }
    }

    #[test]
    fn the_same_still_bakes_to_the_same_bytes() {
        let a = encode_sprite_png(&bake_sprite(&still(), &spec(), 0).expect("bakes").image);
        let b = encode_sprite_png(&bake_sprite(&still(), &spec(), 0).expect("bakes").image);
        assert_eq!(a.expect("encodes"), b.expect("encodes"));
    }

    #[test]
    fn a_still_without_visible_pixels_is_refused() {
        let empty = RgbaImage::new(10, 10);
        assert!(matches!(
            bake_sprite(&empty, &spec(), 0),
            Err(SpriteError::NothingVisible)
        ));
    }

    #[test]
    fn sprite_names_cannot_leave_their_directory() {
        assert!(sprite_paths(Path::new("x"), "../evil").is_err());
        assert!(sprite_paths(Path::new("x"), "mineral_field").is_ok());
    }
}
