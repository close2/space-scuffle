//! Import and installation of start pictures (pins) that an outside generator handed in under
//! `docs/media/veo-handin/<slug>/pin/` (request document `veo-video-requests-batch-2.md` §4 and
//! §7; guide `docs/media/README.md`).
//!
//! # Responsibility
//! - [`import_pin`] checks one pin attempt and records it as an `external_pin_downloaded` ledger
//!   line. The pin must be `<slug>_idle.png`, a PNG of exactly 1280×720 whose SHA-256 is the
//!   recorded one. Its origin is checked by method:
//!   - **Image model.** Either the picture is the model's file untouched (its hash is the
//!     original's), or the original is committed beside it as `<slug>_idle.original.<ext>`,
//!     its hash and size are the recorded ones, and the pin is that original's uniform scale and
//!     centre crop to 1280×720 ([`matches_cover_crop`]). The prompt must be the request list's
//!     image prompt for the identity ([`PinRequests`], `--requests`).
//!   - **Veo seed.** The seed clip `<stem>.mp4` is committed, its hash is the recorded original,
//!     it has the clip format of the request, and the pin is its frame 0. The prompt must be the
//!     catalog's Idle prompt, as `generate-veo` would send it.
//! - [`install_pin`] copies a recorded pin to `assets/ai_keyframes/<slug>_idle.png`, the name
//!   the baker looks for.
//!
//! # How it fits
//! `handin::import_handin` dispatches a folder whose `state` is `pin` here; the CLI's
//! `install-pin` calls [`install_pin`]. Once a pin is installed, the free dry run shows it as the
//! start and end of every clip of the identity, and `import-handin` checks each clip's
//! `start_image_sha256` against it.
//!
//! # Invariants
//! - No drawn, painted-over or composited picture passes: a pin that differs from its source by
//!   more than resampling ([`MAX_CELL_DIFFERENCE`] on a [`COMPARE_GRID`] of cells) is refused.
//! - Nothing is recorded or installed for a file that is not present or whose bytes differ from
//!   the record.

use crate::handin::{
    check_clip_format, check_hash, check_id, check_texts, choose_attempt, read_present,
    recorded_seed, Handin, HandinContext, HandinError, HandinImport, HandinKind, HandinSource,
    PinAttempt, Verdict, HANDIN_FRAME_SIZE,
};
use crate::ledger::{sha256_hex, Ledger, LedgerEvent, LedgerRecord, PinMethod};
use crate::prompts::{check_pin, ImageFormat};
use crate::veo_plan::published_states;
use image::{imageops::FilterType, DynamicImage, RgbImage};
use serde::Deserialize;
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Cells, across and down, on which a pin is compared with its source picture. A cell of a
/// 1280×720 pin is 20×20 pixels: small enough that an edited region of that size shows, large
/// enough that resampling filters agree within [`MAX_CELL_DIFFERENCE`].
pub const COMPARE_GRID: (u32, u32) = (64, 36);

/// Largest difference of any colour channel of any cell, in levels of 255, between a pin and
/// its source that still counts as the same picture. Different scaling filters (FFmpeg's
/// bicubic, the image crate's triangle) and decoders differ by a few levels; an edit, a paste or
/// a recolouring differs by tens.
pub const MAX_CELL_DIFFERENCE: u8 = 8;

/// The requested image prompts of pins, by slug, from a request list
/// (`docs/media/veo-video-requests-batch-2.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinRequests {
    /// `slug` -> (`image_prompt`, its SHA-256).
    prompts: BTreeMap<String, (String, String)>,
}

/// One entry of a request list; only pin entries carry an image prompt.
#[derive(Debug, Deserialize)]
struct RequestEntry {
    kind: String,
    slug: String,
    #[serde(default)]
    image_prompt: Option<String>,
    #[serde(default)]
    image_prompt_sha256: Option<String>,
}

/// A request list: its `requests` array.
#[derive(Debug, Deserialize)]
struct RequestList {
    requests: Vec<RequestEntry>,
}

impl PinRequests {
    /// Reads the pin entries (`kind: "pin"`) of the request list at `path`.
    ///
    /// # Errors
    /// [`HandinError::Malformed`] for invalid JSON, [`HandinError::RequestListInvalid`] for a
    /// pin entry without its prompt, whose hash is not its prompt's, or named twice.
    pub fn load(path: &Path) -> Result<Self, HandinError> {
        let bytes = read_present(path)?;
        let list: RequestList =
            serde_json::from_slice(&bytes).map_err(|source| HandinError::Malformed {
                path: path.to_path_buf(),
                source,
            })?;
        let invalid = |reason: String| HandinError::RequestListInvalid {
            path: path.to_path_buf(),
            reason,
        };
        let mut prompts = BTreeMap::new();
        for entry in list
            .requests
            .into_iter()
            .filter(|entry| entry.kind == "pin")
        {
            let (Some(prompt), Some(sha)) = (entry.image_prompt, entry.image_prompt_sha256) else {
                return Err(invalid(format!(
                    "the pin of {} has no image prompt",
                    entry.slug
                )));
            };
            if sha256_hex(prompt.as_bytes()) != sha {
                return Err(invalid(format!(
                    "the pin of {}: image_prompt_sha256 is not its prompt's",
                    entry.slug
                )));
            }
            if prompts.insert(entry.slug.clone(), (prompt, sha)).is_some() {
                return Err(invalid(format!(
                    "the pin of {} is listed twice",
                    entry.slug
                )));
            }
        }
        Ok(Self { prompts })
    }

    /// The requested image prompt of `slug`'s pin, if the list has one.
    #[must_use]
    pub fn prompt(&self, slug: &str) -> Option<&str> {
        self.prompts.get(slug).map(|(prompt, _)| prompt.as_str())
    }
}

/// Decodes the picture at `path`.
fn decode(path: &Path) -> Result<DynamicImage, HandinError> {
    image::open(path).map_err(|error| HandinError::FormatMismatch {
        path: path.to_path_buf(),
        reason: format!("it does not decode as a picture: {error}"),
    })
}

/// Checks that `path` is a PNG of exactly [`HANDIN_FRAME_SIZE`] that passes the pin rules, and
/// returns it decoded.
///
/// # Errors
/// [`HandinError::FormatMismatch`] listing what differs.
pub fn check_pin_format(path: &Path) -> Result<DynamicImage, HandinError> {
    let mismatch = |reason: String| HandinError::FormatMismatch {
        path: path.to_path_buf(),
        reason,
    };
    let bytes = read_present(path)?;
    if ImageFormat::sniff(&bytes) != Some(ImageFormat::Png) {
        return Err(mismatch("it is not a PNG by its contents".to_string()));
    }
    let picture = decode(path)?;
    let (width, height) = HANDIN_FRAME_SIZE;
    if (picture.width(), picture.height()) != HANDIN_FRAME_SIZE {
        return Err(mismatch(format!(
            "{}x{}, not {width}x{height}",
            picture.width(),
            picture.height()
        )));
    }
    if let Some(issue) = check_pin(path) {
        return Err(mismatch(issue.to_string()));
    }
    Ok(picture)
}

/// `picture` shrunk to [`COMPARE_GRID`] cells.
fn cells(picture: &DynamicImage) -> RgbImage {
    let (columns, rows) = COMPARE_GRID;
    picture
        .resize_exact(columns, rows, FilterType::Triangle)
        .to_rgb8()
}

/// The largest difference of any channel of any cell between `a` and `b` ([`COMPARE_GRID`]).
#[must_use]
pub fn largest_cell_difference(a: &DynamicImage, b: &DynamicImage) -> u8 {
    let (a, b) = (cells(a), cells(b));
    a.pixels()
        .zip(b.pixels())
        .flat_map(|(x, y)| x.0.into_iter().zip(y.0).map(|(p, q)| p.abs_diff(q)))
        .max()
        .unwrap_or(0)
}

/// The centred region of `original` with the aspect ratio of [`HANDIN_FRAME_SIZE`]: what a
/// uniform scale to cover 1280×720 followed by a centred crop keeps.
#[must_use]
pub fn centre_region(original: &DynamicImage) -> DynamicImage {
    let (frame_width, frame_height) = HANDIN_FRAME_SIZE;
    let (width, height) = (u64::from(original.width()), u64::from(original.height()));
    // Keep the full width when the picture is narrower than 16:9, else the full height.
    let (keep_width, keep_height) =
        if width * u64::from(frame_height) <= height * u64::from(frame_width) {
            (
                width,
                width * u64::from(frame_height) / u64::from(frame_width),
            )
        } else {
            (
                height * u64::from(frame_width) / u64::from(frame_height),
                height,
            )
        };
    let to_u32 = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    original.crop_imm(
        to_u32((width - keep_width) / 2),
        to_u32((height - keep_height) / 2),
        to_u32(keep_width.max(1)),
        to_u32(keep_height.max(1)),
    )
}

/// Whether `pin` is `original` scaled to cover 1280×720 and centre-cropped, within
/// [`MAX_CELL_DIFFERENCE`]; returns the measured difference as the error otherwise.
///
/// # Errors
/// The largest cell difference, when it is above [`MAX_CELL_DIFFERENCE`].
pub fn matches_cover_crop(original: &DynamicImage, pin: &DynamicImage) -> Result<(), u8> {
    let difference = largest_cell_difference(&centre_region(original), pin);
    if difference <= MAX_CELL_DIFFERENCE {
        Ok(())
    } else {
        Err(difference)
    }
}

/// What a pin's origin check found: the service's file and its size.
struct PinOriginal {
    sha256: String,
    path: Option<PathBuf>,
    size: (u32, u32),
}

/// `<width>x<height>`.
fn size_text((width, height): (u32, u32)) -> String {
    format!("{width}x{height}")
}

/// Checks that a recorded `original_size` (if any) is `size`.
fn check_size(path: &Path, recorded: Option<&str>, size: (u32, u32)) -> Result<(), HandinError> {
    match recorded {
        Some(recorded) if recorded != size_text(size) => Err(HandinError::FormatMismatch {
            path: path.to_path_buf(),
            reason: format!(
                "the hand-in records original_size {recorded}, the file is {}",
                size_text(size)
            ),
        }),
        _ => Ok(()),
    }
}

/// The one `<slug>_idle.original.<ext>` file of `dir`.
fn original_file(dir: &Path, slug: &str) -> Result<PathBuf, HandinError> {
    let prefix = format!("{slug}_idle.original.");
    let entries = std::fs::read_dir(dir).map_err(|source| HandinError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| HandinError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            found.push(entry.path());
        }
    }
    match found.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(HandinError::FileMissing {
            path: dir.join(format!("{prefix}<ext>")),
        }),
        _ => Err(HandinError::FormatMismatch {
            path: dir.to_path_buf(),
            reason: format!("{} files are named {prefix}*", found.len()),
        }),
    }
}

/// The origin check of an image-model pin (module docs).
fn check_image_original(
    source: &HandinSource,
    slug: &str,
    attempt: &PinAttempt,
    pin: (&Path, &str, &DynamicImage),
) -> Result<PinOriginal, HandinError> {
    let (pin_path, pin_sha256, pin_picture) = pin;
    if attempt.transform.is_none() {
        if attempt.original_file_sha256.as_deref() != Some(pin_sha256) {
            return Err(HandinError::HashMismatch {
                path: pin_path.to_path_buf(),
                recorded: attempt.original_file_sha256.clone(),
                actual: pin_sha256.to_string(),
            });
        }
        check_size(
            pin_path,
            attempt.original_size.as_deref(),
            HANDIN_FRAME_SIZE,
        )?;
        return Ok(PinOriginal {
            sha256: pin_sha256.to_string(),
            path: None,
            size: HANDIN_FRAME_SIZE,
        });
    }
    let path = original_file(&source.dir, slug)?;
    let (sha256, _) = check_hash(&path, attempt.original_file_sha256.as_deref())?;
    let original = decode(&path)?;
    let size = (original.width(), original.height());
    check_size(&path, attempt.original_size.as_deref(), size)?;
    matches_cover_crop(&original, pin_picture).map_err(|difference| HandinError::PinNotDerived {
        path: pin_path.to_path_buf(),
        reason: format!(
            "it differs from the scale and centre crop of '{}' by up to {difference} levels in a cell (at most {MAX_CELL_DIFFERENCE})",
            path.display()
        ),
    })?;
    Ok(PinOriginal {
        sha256,
        path: Some(path),
        size,
    })
}

/// The origin check of a Veo-seed pin (module docs).
fn check_seed_original(
    context: &HandinContext<'_>,
    source: &HandinSource,
    attempt: &PinAttempt,
    pin: (&Path, &DynamicImage),
) -> Result<PinOriginal, HandinError> {
    let (pin_path, pin_picture) = pin;
    let stem = attempt.operation_stem.clone().unwrap_or_else(|| {
        attempt.operation.as_deref().map_or_else(
            || attempt.attempt_id.clone(),
            crate::veo_run::operation_stem,
        )
    });
    check_id(&stem)?;
    let path = source.dir.join(format!("{stem}.mp4"));
    let (sha256, _) = check_hash(&path, attempt.original_file_sha256.as_deref())?;
    let probe = check_clip_format(context.ffprobe, &path, context.request.duration_seconds)?;
    let size = (probe.width, probe.height);
    check_size(&path, attempt.original_size.as_deref(), size)?;
    let scratch = tempfile::tempdir().map_err(|source| HandinError::Io {
        path: std::env::temp_dir(),
        source,
    })?;
    let frame_path = scratch.path().join("frame0.png");
    crate::clip_review::extract_keyframe(
        context.ffmpeg,
        &path,
        std::time::Duration::ZERO,
        &frame_path,
    )?;
    let frame = decode(&frame_path)?;
    let difference = largest_cell_difference(&frame, pin_picture);
    if difference > MAX_CELL_DIFFERENCE {
        return Err(HandinError::PinNotDerived {
            path: pin_path.to_path_buf(),
            reason: format!(
                "it differs from frame 0 of '{}' by up to {difference} levels in a cell (at most {MAX_CELL_DIFFERENCE})",
                path.display()
            ),
        });
    }
    Ok(PinOriginal {
        sha256,
        path: Some(path),
        size,
    })
}

/// `handin::import_handin` for a pin folder (module docs).
///
/// # Errors
/// Any [`HandinError`]; on error nothing is written.
pub fn import_pin(
    context: &HandinContext<'_>,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    source: &HandinSource,
    attempt: Option<&str>,
) -> Result<HandinImport, HandinError> {
    let handin: Handin<PinAttempt> = source.parse()?;
    let slug = handin.slug.as_str();
    published_states(context.catalog, slug, Some(&[AnimState::Idle]))?;
    let ids: Vec<(&str, Verdict)> = handin
        .attempts
        .iter()
        .map(|a| (a.attempt_id.as_str(), a.verdict))
        .collect();
    let chosen = &handin.attempts[choose_attempt(&source.path, &ids, attempt)?];
    check_id(&chosen.attempt_id)?;
    if !chosen.file_committed {
        return Err(HandinError::AttemptNotImportable {
            attempt: chosen.attempt_id.clone(),
            reason: "the hand-in says its pin is not committed".to_string(),
        });
    }
    let path = source.dir.join(format!("{slug}_idle.png"));
    let (sha256, bytes) = check_hash(&path, chosen.pin_sha256.as_deref())?;
    let picture = check_pin_format(&path)?;
    let (idle, style_version) = context.match_generation(
        (slug, AnimState::Idle),
        &chosen.attempt_id,
        (&chosen.prompt, chosen.negative_prompt.as_deref()),
        chosen.style_version.as_deref(),
    )?;
    let (original, expected_prompt, negative_optional, style_version) = match chosen.method {
        PinMethod::ImageModel => {
            let prompt = context
                .pin_requests
                .and_then(|requests| requests.prompt(slug))
                .ok_or_else(|| HandinError::PinPromptUnverifiable {
                    slug: slug.to_string(),
                })?;
            let original = check_image_original(source, slug, chosen, (&path, &sha256, &picture))?;
            // The request list's prompt is not composed from a generation, so none is
            // recorded; a negative prompt, if one was sent, is compared with the Idle clip's
            // on the current generation.
            (original, prompt.to_string(), true, None)
        }
        PinMethod::VeoSeed => (
            check_seed_original(context, source, chosen, (&path, &picture))?,
            idle.prompt.clone(),
            false,
            style_version,
        ),
    };
    let prompt_variant = check_texts(
        &chosen.attempt_id,
        (
            &chosen.prompt,
            &chosen.prompt_sha256,
            chosen.negative_prompt.as_deref(),
        ),
        (&expected_prompt, idle.negative_prompt.as_deref()),
        chosen.prompt_variant.as_deref(),
        negative_optional,
    )?;
    if records.iter().any(|record| {
        matches!(&record.event, LedgerEvent::ExternalPinDownloaded { slug: s, sha256: h, .. }
            if s == slug && *h == sha256)
    }) {
        return Err(HandinError::AlreadyRecorded { path, sha256 });
    }
    let record = ledger.append(pin_event(
        source,
        &handin,
        chosen,
        &original,
        PinFile {
            path: &path,
            sha256: &sha256,
            bytes,
            prompt_variant: prompt_variant.clone(),
            style_version,
        },
    ))?;
    Ok(HandinImport {
        slug: slug.to_string(),
        kind: HandinKind::Pin,
        attempt_id: chosen.attempt_id.clone(),
        path,
        sha256,
        prompt_variant,
        record,
    })
}

/// The checked pin file of [`pin_event`].
struct PinFile<'a> {
    path: &'a Path,
    sha256: &'a str,
    bytes: u64,
    prompt_variant: Option<String>,
    style_version: Option<String>,
}

/// The `external_pin_downloaded` event of a checked pin attempt.
fn pin_event(
    source: &HandinSource,
    handin: &Handin<PinAttempt>,
    attempt: &PinAttempt,
    original: &PinOriginal,
    pin: PinFile<'_>,
) -> LedgerEvent {
    let (width, height) = HANDIN_FRAME_SIZE;
    LedgerEvent::ExternalPinDownloaded {
        slug: handin.slug.clone(),
        method: attempt.method,
        model: attempt.model.clone(),
        prompt: attempt.prompt.clone(),
        prompt_sha256: attempt.prompt_sha256.clone(),
        negative_prompt: attempt.negative_prompt.clone(),
        prompt_variant: pin.prompt_variant,
        seed: recorded_seed(&attempt.parameters),
        operation: attempt.operation.clone(),
        attempt_id: attempt.attempt_id.clone(),
        generator_environment: handin.generator.environment.clone(),
        generator_agent: handin.generator.agent.clone(),
        generated_utc: attempt.date_utc.clone(),
        request_id: handin.request_id.clone(),
        style_version: pin.style_version,
        handin: source.path.display().to_string(),
        handin_sha256: source.sha256.clone(),
        cost_usd_cents: 0,
        original_sha256: original.sha256.clone(),
        original_path: original
            .path
            .as_ref()
            .map(|path| path.display().to_string()),
        original_width: original.size.0,
        original_height: original.size.1,
        transform: attempt.transform.clone(),
        bytes: pin.bytes,
        sha256: pin.sha256.to_string(),
        width,
        height,
        path: pin.path.display().to_string(),
    }
}

/// Installs the recorded pin `pin` of `slug` as `<keyframes_dir>/<slug>_idle.png` by an atomic
/// rename, and returns that path.
///
/// # Errors
/// [`HandinError::PinNotRecorded`] unless an `external_pin_downloaded` line of `records` names
/// these bytes for `slug`; [`HandinError::FormatMismatch`] for a picture that is not a 1280×720
/// PNG; [`HandinError::PinShadowed`] when `<slug>_idle.jpg` exists; and a
/// `BakerError::ClipAlreadyInstalled` (as [`HandinError::Baker`]) for an installed pin unless
/// `replace`.
pub fn install_pin(
    catalog: &UnitCatalog,
    records: &[LedgerRecord],
    keyframes_dir: &Path,
    (slug, pin): (&str, &Path),
    replace: bool,
) -> Result<PathBuf, HandinError> {
    published_states(catalog, slug, Some(&[AnimState::Idle]))?;
    let sha256 = sha256_hex(&read_present(pin)?);
    let recorded = records.iter().any(|record| {
        matches!(&record.event, LedgerEvent::ExternalPinDownloaded { slug: s, sha256: h, .. }
            if s == slug && *h == sha256)
    });
    if !recorded {
        return Err(HandinError::PinNotRecorded {
            path: pin.to_path_buf(),
            slug: slug.to_string(),
        });
    }
    check_pin_format(pin)?;
    let jpeg = keyframes_dir.join(format!("{slug}_idle.jpg"));
    if jpeg.exists() {
        return Err(HandinError::PinShadowed { path: jpeg });
    }
    let target = keyframes_dir.join(format!("{slug}_idle.png"));
    crate::clip_review::atomic_copy(pin, &target, replace)?;
    Ok(target)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn gradient(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            let level = |v: u32, span: u32| u8::try_from(v * 255 / span).unwrap_or(u8::MAX);
            image::Rgb([level(x, width), level(y, height), 90])
        }))
    }

    #[test]
    fn the_centre_region_keeps_sixteen_by_nine() {
        let wide = centre_region(&gradient(2000, 720));
        assert_eq!((wide.width(), wide.height()), (1280, 720));
        let tall = centre_region(&gradient(1344, 768 * 2));
        assert_eq!((tall.width(), tall.height()), (1344, 756));
    }

    #[test]
    fn a_scaled_crop_matches_and_a_pasted_square_does_not() {
        let original = gradient(1344, 768);
        let pin = centre_region(&original).resize_exact(1280, 720, FilterType::CatmullRom);
        assert_eq!(matches_cover_crop(&original, &pin), Ok(()));
        let mut edited = pin.to_rgb8();
        for x in 600..640 {
            for y in 300..340 {
                edited.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
        }
        assert!(matches_cover_crop(&original, &DynamicImage::ImageRgb8(edited)).is_err());
    }
}
