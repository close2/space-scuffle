//! Start pictures (pins) made in-house by the image model, and their installation (plan
//! `docs/plans/2026-12-03-swarm-media.md`, Amendment 1, K-D3 and A1.4 item 3).
//!
//! # Responsibility
//! - [`run_pin_job`] sends one image-model request per picture (`generate-pin`): the 16:9
//!   prompt of [`crate::prompts::build_pin_prompt`], one sample seed per picture, each request
//!   with its ledger lines (`image_request_started` of kind `unit_pin` with the slug, seed and
//!   style generation, then `image_downloaded`, `image_quota_refused` or
//!   `image_request_failed`). The pictures go to a scratch directory for review.
//! - [`install_pin_from_ledger`] (`install-pin --from-ledger <request>`) makes the pin from the
//!   picture a request downloaded: the picture untouched when it is a 1280×720 PNG, else its
//!   uniform scale to cover 1280×720 and centre crop, the only edit permitted (checked with
//!   [`crate::handin_pin::matches_cover_crop`], as a hand-in's). The original is kept as
//!   evidence (`docs/evidence/veo/pins/<slug>_idle.original.<ext>`), the pin is installed as
//!   `<keyframes>/<slug>_idle.png`, and a `pin_installed` ledger line records both hashes.
//!
//! # How it fits
//! The `generate-pin` command checks the prompt and the total budget (charging the whole
//! `--max-images` at the model's price) before it reads a credential, as every paid command
//! does. An installed pin is the start and end picture of every clip of the identity
//! (`generate-veo`, loops plan D-3), so the backdrop is fixed by a still.
//!
//! # Invariants
//! - The `image_request_started` line is written before the request is sent.
//! - Only a picture the ledger recorded, with the recorded bytes, becomes a pin; no picture is
//!   drawn, painted over or composited (charter §1.2).
//! - Nothing is written under the asset bundle by `generate-pin`.

use crate::effects::image_client::{image_failure_event, ImageClient, ReturnedImage};
use crate::effects::EffectError;
use crate::error::BakerError;
use crate::handin::{HandinError, HANDIN_FRAME_SIZE};
use crate::handin_pin::{centre_region, check_pin_format, matches_cover_crop, MAX_CELL_DIFFERENCE};
use crate::ledger::{
    sha256_hex, ImageRequestKind, Ledger, LedgerError, LedgerEvent, LedgerRecord, UNIT_PIN_SET,
};
use crate::prompts::{ComposedPrompt, ImageFormat};
use crate::veo_plan::published_states;
use image::imageops::FilterType;
use image::DynamicImage;
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::path::{Path, PathBuf};

/// Failures of making or installing an in-house pin.
#[derive(Debug, thiserror::Error)]
pub enum PinError {
    /// The image request failed (transport, quota, no image returned).
    #[error(transparent)]
    Image(Box<EffectError>),
    /// A ledger line could not be written or read.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    /// A pin check failed (format, shadowing JPEG, derivation).
    #[error(transparent)]
    Handin(Box<HandinError>),
    /// Catalog and installation failures.
    #[error(transparent)]
    Baker(Box<BakerError>),
    /// A file could not be read or written.
    #[error("pin I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// A picture could not be decoded or encoded.
    #[error("pin picture '{path}': {source}")]
    Picture {
        /// The file.
        path: PathBuf,
        /// The error.
        #[source]
        source: image::ImageError,
    },
    /// The ledger has no unit start picture under this request for this identity.
    #[error(
        "ledger request '{request_id}' is not a downloaded start picture of '{slug}': {reason}"
    )]
    NotAUnitPin {
        /// The request named.
        request_id: String,
        /// The identity named.
        slug: String,
        /// What is missing or different.
        reason: String,
    },
    /// The picture on disk is not the bytes the ledger recorded.
    #[error("'{path}' has SHA-256 {actual}, but the ledger recorded {recorded}")]
    HashMismatch {
        /// The picture.
        path: PathBuf,
        /// The recorded hash.
        recorded: String,
        /// The hash of the file.
        actual: String,
    },
    /// A different original is already kept as evidence for this identity.
    #[error("'{path}' already holds another original; pass --replace to keep this one instead")]
    OriginalExists {
        /// The evidence file.
        path: PathBuf,
    },
}

impl From<EffectError> for PinError {
    fn from(error: EffectError) -> Self {
        Self::Image(Box::new(error))
    }
}

impl From<HandinError> for PinError {
    fn from(error: HandinError) -> Self {
        Self::Handin(Box::new(error))
    }
}

impl From<BakerError> for PinError {
    fn from(error: BakerError) -> Self {
        Self::Baker(Box::new(error))
    }
}

/// One identity's start-picture requests.
#[derive(Debug, Clone, Copy)]
pub struct PinJob<'a> {
    /// Catalog slug.
    pub slug: &'a str,
    /// The composed and checked prompt ([`crate::prompts::build_pin_prompt`]).
    pub prompt: &'a ComposedPrompt,
    /// The style generation the prompt was composed on, recorded on each request line.
    pub style_version: &'a str,
    /// The seed of the first picture; picture `k` (from 0) sends `first_seed + k`.
    pub first_seed: u32,
    /// Pictures to request, one request each.
    pub images: u32,
    /// Directory the pictures are written to (outside the asset bundle, e.g. scratch).
    pub out_dir: &'a Path,
}

/// A picture [`run_pin_job`] saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPin {
    /// The request that produced it (`install-pin --from-ledger` takes it).
    pub request_id: String,
    /// The seed it was requested with.
    pub seed: u32,
    /// Where it was written.
    pub path: PathBuf,
    /// Its SHA-256.
    pub sha256: String,
    /// Its size in pixels.
    pub size: (u32, u32),
}

/// Runs `job`'s requests, one per picture, each with its ledger lines (module docs). Stops at
/// the first failure, which is recorded before it is returned.
///
/// # Errors
/// [`PinError::Ledger`] if a line cannot be written (before the request is sent for a start
/// line), [`PinError::Image`] for the request's own failure, [`PinError::Io`] and
/// [`PinError::Picture`] for a returned picture that cannot be written or decoded.
pub fn run_pin_job(
    client: &ImageClient,
    ledger: &mut Ledger,
    job: &PinJob<'_>,
) -> Result<Vec<SavedPin>, PinError> {
    let mut saved = Vec::new();
    for index in 0..job.images {
        let seed = job.first_seed.saturating_add(index);
        saved.push(one_pin(client, ledger, job, seed)?);
    }
    Ok(saved)
}

/// One request of [`run_pin_job`] and its ledger lines.
fn one_pin(
    client: &ImageClient,
    ledger: &mut Ledger,
    job: &PinJob<'_>,
    seed: u32,
) -> Result<SavedPin, PinError> {
    let request_id = ledger.next_request_id();
    ledger.append(LedgerEvent::ImageRequestStarted {
        request_id: request_id.clone(),
        set: UNIT_PIN_SET.to_string(),
        element: job.slug.to_string(),
        model: client.model().to_string(),
        mode: client.mode(),
        kind: ImageRequestKind::UnitPin,
        prompt_sha256: sha256_hex(job.prompt.text.as_bytes()),
        prompt: job.prompt.text.clone(),
        source_sha256: None,
        seed: Some(seed),
        style_version: Some(job.style_version.to_string()),
        generation_config: None,
    })?;
    let image = match client.generate_seeded(&job.prompt.text, Some(seed)) {
        Ok(image) => image,
        Err(error) => {
            ledger.append(image_failure_event(
                client,
                (UNIT_PIN_SET, job.slug),
                &request_id,
                &error,
            ))?;
            return Err(error.into());
        }
    };
    let path = save_picture(job, &request_id, &image)?;
    let size = image::image_dimensions(&path).map_err(|source| PinError::Picture {
        path: path.clone(),
        source,
    })?;
    let sha256 = sha256_hex(&image.bytes);
    ledger.append(LedgerEvent::ImageDownloaded {
        request_id: request_id.clone(),
        set: UNIT_PIN_SET.to_string(),
        element: job.slug.to_string(),
        model: client.model().to_string(),
        bytes: image.bytes.len() as u64,
        sha256: sha256.clone(),
        width: size.0,
        height: size.1,
        mime_type: image.format.mime_type().to_string(),
        path: path.display().to_string(),
    })?;
    Ok(SavedPin {
        request_id,
        seed,
        path,
        sha256,
        size,
    })
}

/// The file extension of `format`.
fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
    }
}

/// Writes a returned picture as `<out_dir>/<slug>/<request>.pin.<ext>` by an atomic rename,
/// after checking that it decodes.
fn save_picture(
    job: &PinJob<'_>,
    request_id: &str,
    image: &ReturnedImage,
) -> Result<PathBuf, PinError> {
    let request = request_id.replace(['/', '\\', ':'], "-");
    let path = job
        .out_dir
        .join(job.slug)
        .join(format!("{request}.pin.{}", extension(image.format)));
    image::load_from_memory(&image.bytes).map_err(|source| PinError::Picture {
        path: path.clone(),
        source,
    })?;
    write_atomic(&path, &image.bytes)?;
    Ok(path)
}

/// Writes `bytes` to `path` by a rename from a temporary file beside it.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), PinError> {
    let io = |source| PinError::Io {
        path: path.to_path_buf(),
        source,
    };
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(io)?;
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    std::fs::write(temp.path(), bytes).map_err(io)?;
    temp.persist(path).map_err(|error| io(error.error))?;
    Ok(())
}

/// What [`install_pin_from_ledger`] installs and where.
#[derive(Debug, Clone, Copy)]
pub struct PinInstall<'a> {
    /// The `image_request_started` request whose picture becomes the pin.
    pub request_id: &'a str,
    /// Catalog slug; the request must be this identity's.
    pub slug: &'a str,
    /// Directory of installed pins (`assets/ai_keyframes`).
    pub keyframes_dir: &'a Path,
    /// Directory the original is kept in as evidence (`docs/evidence/veo/pins`).
    pub originals_dir: &'a Path,
    /// Replace an installed pin and a different kept original.
    pub replace: bool,
}

/// What [`install_pin_from_ledger`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPin {
    /// The installed pin.
    pub path: PathBuf,
    /// Its SHA-256.
    pub sha256: String,
    /// The kept original.
    pub original_path: PathBuf,
    /// What was done to the original, `None` when the pin is its bytes untouched.
    pub transform: Option<String>,
}

/// The `image_request_started` and `image_downloaded` events of `request_id`: the style
/// generation and the downloaded picture's `(path, sha256)`.
fn recorded_picture(
    records: &[LedgerRecord],
    install: &PinInstall<'_>,
) -> Result<(Option<String>, PathBuf, String), PinError> {
    let refuse = |reason: &str| PinError::NotAUnitPin {
        request_id: install.request_id.to_string(),
        slug: install.slug.to_string(),
        reason: reason.to_string(),
    };
    let started = records.iter().find_map(|record| match &record.event {
        LedgerEvent::ImageRequestStarted {
            request_id,
            set,
            element,
            kind,
            style_version,
            ..
        } if request_id == install.request_id => Some((set, element, *kind, style_version)),
        _ => None,
    });
    let Some((set, element, kind, style_version)) = started else {
        return Err(refuse("the ledger has no image_request_started line of it"));
    };
    if kind != ImageRequestKind::UnitPin || set != UNIT_PIN_SET {
        return Err(refuse(
            "the request is not a unit start picture (generate-pin)",
        ));
    }
    if element != install.slug {
        return Err(refuse(&format!(
            "the request is the start picture of '{element}'"
        )));
    }
    let downloaded = records.iter().find_map(|record| match &record.event {
        LedgerEvent::ImageDownloaded {
            request_id,
            path,
            sha256,
            ..
        } if request_id == install.request_id => Some((PathBuf::from(path), sha256.clone())),
        _ => None,
    });
    let (path, sha256) =
        downloaded.ok_or_else(|| refuse("the ledger has no image_downloaded line of it"))?;
    Ok((style_version.clone(), path, sha256))
}

/// The pin made of `original` (the bytes `original_bytes`): the bytes untouched for a 1280×720
/// PNG, else the PNG of its uniform scale to cover 1280×720 and centre crop, with a
/// description of that transform.
fn make_pin(
    original: &DynamicImage,
    original_bytes: &[u8],
    path: &Path,
) -> Result<(Vec<u8>, Option<String>), PinError> {
    let size = (original.width(), original.height());
    if size == HANDIN_FRAME_SIZE && ImageFormat::sniff(original_bytes) == Some(ImageFormat::Png) {
        return Ok((original_bytes.to_vec(), None));
    }
    let (width, height) = HANDIN_FRAME_SIZE;
    let region = centre_region(original);
    let pin = region.resize_exact(width, height, FilterType::Lanczos3);
    matches_cover_crop(original, &pin).map_err(|difference| {
        HandinError::PinNotDerived {
            path: path.to_path_buf(),
            reason: format!(
                "the scaled crop differs from its original by {difference} levels in a cell (at most {MAX_CELL_DIFFERENCE})"
            ),
        }
    })?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(pin.to_rgb8())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|source| PinError::Picture {
            path: path.to_path_buf(),
            source,
        })?;
    let transform = format!(
        "uniform scale of the centred {}x{} region of the {}x{} original to {width}x{height} (Lanczos3), encoded as PNG",
        region.width(),
        region.height(),
        size.0,
        size.1
    );
    Ok((bytes.into_inner(), Some(transform)))
}

/// Keeps `original_bytes` as `<originals_dir>/<slug>_idle.original.<ext>`; a file already there
/// with the same bytes is kept, a different one only replaced with `replace`.
fn keep_original(install: &PinInstall<'_>, original_bytes: &[u8]) -> Result<PathBuf, PinError> {
    let format = ImageFormat::sniff(original_bytes).unwrap_or(ImageFormat::Png);
    let path = install.originals_dir.join(format!(
        "{}_idle.original.{}",
        install.slug,
        extension(format)
    ));
    match std::fs::read(&path) {
        Ok(existing) if existing == original_bytes => return Ok(path),
        Ok(_) if !install.replace => return Err(PinError::OriginalExists { path }),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(PinError::Io { path, source }),
    }
    write_atomic(&path, original_bytes)?;
    Ok(path)
}

/// Installs the picture that `generate-pin` request `install.request_id` downloaded as
/// `install.slug`'s pin and records the installation (module docs).
///
/// # Errors
/// [`PinError::NotAUnitPin`] for a request that is not this identity's downloaded start
/// picture, [`PinError::HashMismatch`] for a picture whose bytes changed, [`PinError::Handin`]
/// for a pin that breaks the pin rules or a shadowing `<slug>_idle.jpg`,
/// [`PinError::OriginalExists`], [`PinError::Baker`] for an identity that publishes no Idle
/// or an installed pin without `replace`, and I/O, picture and ledger failures.
pub fn install_pin_from_ledger(
    catalog: &UnitCatalog,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    install: &PinInstall<'_>,
) -> Result<InstalledPin, PinError> {
    published_states(catalog, install.slug, Some(&[AnimState::Idle]))?;
    let (style_version, source, recorded) = recorded_picture(records, install)?;
    let original_bytes = std::fs::read(&source).map_err(|error| PinError::Io {
        path: source.clone(),
        source: error,
    })?;
    let actual = sha256_hex(&original_bytes);
    if actual != recorded {
        return Err(PinError::HashMismatch {
            path: source,
            recorded,
            actual,
        });
    }
    let original = image::load_from_memory(&original_bytes).map_err(|error| PinError::Picture {
        path: source.clone(),
        source: error,
    })?;
    let (pin_bytes, transform) = make_pin(&original, &original_bytes, &source)?;
    let scratch = tempfile::tempdir().map_err(|error| PinError::Io {
        path: std::env::temp_dir(),
        source: error,
    })?;
    let staged = scratch.path().join(format!("{}_idle.png", install.slug));
    write_atomic(&staged, &pin_bytes)?;
    check_pin_format(&staged)?;
    let jpeg = install
        .keyframes_dir
        .join(format!("{}_idle.jpg", install.slug));
    if jpeg.exists() {
        return Err(HandinError::PinShadowed { path: jpeg }.into());
    }
    let original_path = keep_original(install, &original_bytes)?;
    let target = install
        .keyframes_dir
        .join(format!("{}_idle.png", install.slug));
    crate::clip_review::atomic_copy(&staged, &target, install.replace)?;
    let sha256 = sha256_hex(&pin_bytes);
    ledger.append(LedgerEvent::PinInstalled {
        request_id: install.request_id.to_string(),
        slug: install.slug.to_string(),
        style_version,
        original_sha256: recorded,
        original_path: original_path.display().to_string(),
        original_width: original.width(),
        original_height: original.height(),
        transform: transform.clone(),
        sha256: sha256.clone(),
        bytes: pin_bytes.len() as u64,
        path: target.display().to_string(),
    })?;
    Ok(InstalledPin {
        path: target,
        sha256,
        original_path,
        transform,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn gradient(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            let level = |v: u32, span: u32| u8::try_from(v * 255 / span).unwrap_or(u8::MAX);
            image::Rgb([level(x, width), level(y, height), 90])
        }))
    }

    fn png(picture: &DynamicImage) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encode");
        bytes.into_inner()
    }

    #[test]
    fn a_1280_by_720_png_is_the_pin_untouched() {
        let picture = gradient(1280, 720);
        let bytes = png(&picture);
        let (pin, transform) = make_pin(&picture, &bytes, Path::new("p.png")).expect("pin");
        assert_eq!(pin, bytes);
        assert_eq!(transform, None);
    }

    #[test]
    fn a_larger_picture_is_scaled_to_cover_and_centre_cropped() {
        let picture = gradient(1376, 768);
        let bytes = png(&picture);
        let (pin, transform) = make_pin(&picture, &bytes, Path::new("p.png")).expect("pin");
        let decoded = image::load_from_memory(&pin).expect("decodes");
        assert_eq!((decoded.width(), decoded.height()), HANDIN_FRAME_SIZE);
        assert_eq!(matches_cover_crop(&picture, &decoded), Ok(()));
        let transform = transform.expect("a transform is recorded");
        assert!(
            transform.contains("1365x768 region of the 1376x768 original"),
            "{transform}"
        );
    }
}
