//! Neutral map-object stills generated with real transparency through the image API (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, Amendment 1: WP-G0 and WP-G).
//!
//! # Responsibility
//! [`run_still_job`] sends one image-model request per candidate of one still id, with the
//! prompt of the request list ([`crate::still_handin::StillRequests`], the same list a Flow run
//! reads), asking for a transparent PNG ([`ImageClient::with_transparent_png`]). Each request
//! has its ledger lines: `image_request_started` of kind [`ImageRequestKind::NeutralStill`]
//! (set [`NEUTRAL_STILL_SET`], element the visual catalog entry, the style generation and the
//! `generationConfig` sent), then `image_downloaded`, `image_quota_refused` or
//! `image_request_failed`. Each download is saved as `<out>/<id>_c<k>.png` (the media
//! repository's naming, `k` the next free number) and measured by P-S1 to P-S5.
//!
//! # How it fits
//! `asset_baker generate-still` checks the prompt and the budget before any credential is read
//! (as every paid command does), then runs the job. A candidate's line is what `bake-sprite`
//! cites ([`crate::still_handin::find_still_line`]).
//!
//! # Invariants
//! - The `image_request_started` line is written before the request is sent.
//! - A download is saved and recorded whatever its checks say: the ledger shows everything that
//!   was paid for; a refused candidate is reported, never keyed or repaired (charter §1.2).
//! - Nothing is written under the asset bundle.

use crate::effects::image_client::{image_failure_event, ImageClient};
use crate::effects::EffectError;
use crate::ledger::NEUTRAL_STILL_SET;
use crate::ledger::{sha256_hex, ImageRequestKind, Ledger, LedgerError, LedgerEvent};
use crate::still::{check_still, rgba8, StillError, StillLimits, StillMeasures};
use crate::still_handin::{is_still_id, StillRequest};
use std::path::{Path, PathBuf};

/// Failures of a still job.
#[derive(Debug, thiserror::Error)]
pub enum NeutralStillError {
    /// The image request failed (transport, quota, no image returned).
    #[error(transparent)]
    Image(Box<EffectError>),
    /// A ledger line could not be written.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    /// The returned picture could not be decoded.
    #[error("still '{path}' does not decode: {source}")]
    Decode {
        /// Where it was to be written.
        path: PathBuf,
        /// The decoder's error.
        #[source]
        source: image::ImageError,
    },
    /// The model returned a JPEG, which cannot carry alpha.
    #[error("the model returned {mime_type}, not a PNG")]
    NotPng {
        /// The MIME type returned.
        mime_type: String,
    },
    /// A file could not be written.
    #[error("still I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// An id outside `[a-z0-9_]`.
    #[error("'{0}' is not a still id")]
    BadId(String),
}

impl From<EffectError> for NeutralStillError {
    fn from(error: EffectError) -> Self {
        Self::Image(Box::new(error))
    }
}

/// One still id's candidate requests.
#[derive(Debug, Clone, Copy)]
pub struct StillJob<'a> {
    /// The still id (`[a-z0-9_]`), e.g. `mineral_field`.
    pub id: &'a str,
    /// Its request: the prompt and the visual catalog entry.
    pub request: &'a StillRequest,
    /// The style generation whose still text ends the prompt.
    pub generation: &'a str,
    /// Candidates to request, one paid request each.
    pub candidates: u32,
    /// Directory the candidates are written to (outside the asset bundle).
    pub out_dir: &'a Path,
}

/// A candidate [`run_still_job`] saved.
#[derive(Debug)]
pub struct SavedStill {
    /// The request that produced it.
    pub request_id: String,
    /// Where it was written.
    pub path: PathBuf,
    /// Its SHA-256.
    pub sha256: String,
    /// Its size in pixels.
    pub size: (u32, u32),
    /// Its P-S1 to P-S5 verdict.
    pub checks: Result<StillMeasures, StillError>,
}

/// The first `<out>/<id>_c<k>.png` that does not exist, `k` from 1.
#[must_use]
pub fn next_candidate_path(out_dir: &Path, id: &str) -> PathBuf {
    let mut k = 1_u32;
    loop {
        let path = out_dir.join(format!("{id}_c{k}.png"));
        if !path.exists() || k == u32::MAX {
            return path;
        }
        k += 1;
    }
}

/// Runs `job`'s requests, each with its ledger lines (module docs). Stops at the first failed
/// request, which is recorded before it is returned.
///
/// # Errors
/// [`NeutralStillError::Ledger`] if a line cannot be written (before the request is sent for a
/// start line), [`NeutralStillError::Image`] for the request's own failure, and the errors of
/// saving a returned picture.
pub fn run_still_job(
    client: &ImageClient,
    ledger: &mut Ledger,
    job: &StillJob<'_>,
    limits: &StillLimits,
) -> Result<Vec<SavedStill>, NeutralStillError> {
    if !is_still_id(job.id) {
        return Err(NeutralStillError::BadId(job.id.to_string()));
    }
    let mut saved = Vec::new();
    for _ in 0..job.candidates {
        saved.push(one_still(client, ledger, job, limits)?);
    }
    Ok(saved)
}

/// One request of [`run_still_job`] and its ledger lines.
fn one_still(
    client: &ImageClient,
    ledger: &mut Ledger,
    job: &StillJob<'_>,
    limits: &StillLimits,
) -> Result<SavedStill, NeutralStillError> {
    let entry = job.request.catalog_entry.as_str();
    let prompt = job.request.prompt.as_str();
    let request_id = ledger.next_request_id();
    ledger.append(LedgerEvent::ImageRequestStarted {
        request_id: request_id.clone(),
        set: NEUTRAL_STILL_SET.to_string(),
        element: entry.to_string(),
        model: client.model().to_string(),
        mode: client.mode(),
        kind: ImageRequestKind::NeutralStill,
        prompt_sha256: sha256_hex(prompt.as_bytes()),
        prompt: prompt.to_string(),
        source_sha256: None,
        seed: None,
        style_version: Some(job.generation.to_string()),
        generation_config: Some(client.generation_config(None)),
    })?;
    let image = match client.generate(prompt) {
        Ok(image) => image,
        Err(error) => {
            ledger.append(image_failure_event(
                client,
                (NEUTRAL_STILL_SET, entry),
                &request_id,
                &error,
            ))?;
            return Err(error.into());
        }
    };
    let path = next_candidate_path(job.out_dir, job.id);
    let mime_type = image.format.mime_type().to_string();
    let decoded =
        image::load_from_memory(&image.bytes).map_err(|source| NeutralStillError::Decode {
            path: path.clone(),
            source,
        });
    let sha256 = sha256_hex(&image.bytes);
    // The picture is recorded before anything can refuse it: it was paid for.
    let written = write_new(&path, &image.bytes);
    let size = decoded
        .as_ref()
        .map_or((0, 0), |picture| (picture.width(), picture.height()));
    ledger.append(LedgerEvent::ImageDownloaded {
        request_id: request_id.clone(),
        set: NEUTRAL_STILL_SET.to_string(),
        element: entry.to_string(),
        model: client.model().to_string(),
        bytes: image.bytes.len() as u64,
        sha256: sha256.clone(),
        width: size.0,
        height: size.1,
        mime_type: mime_type.clone(),
        path: path.display().to_string(),
    })?;
    written?;
    let picture = decoded?;
    if mime_type != "image/png" {
        return Err(NeutralStillError::NotPng { mime_type });
    }
    let checks = rgba8(picture).and_then(|rgba| check_still(&rgba, limits));
    Ok(SavedStill {
        request_id,
        path,
        sha256,
        size,
        checks,
    })
}

/// Writes `bytes` to a new file at `path` (never over an existing one).
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), NeutralStillError> {
    let io = |source| NeutralStillError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io)?;
    std::io::Write::write_all(&mut file, bytes).map_err(io)?;
    file.sync_all().map_err(io)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn candidates_take_the_next_free_number() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            next_candidate_path(dir.path(), "gas_geyser"),
            dir.path().join("gas_geyser_c1.png")
        );
        std::fs::write(dir.path().join("gas_geyser_c1.png"), b"x").expect("write");
        assert_eq!(
            next_candidate_path(dir.path(), "gas_geyser"),
            dir.path().join("gas_geyser_c2.png")
        );
    }

    #[test]
    fn a_candidate_is_never_written_over_another() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a_c1.png");
        write_new(&path, b"one").expect("first write");
        assert!(matches!(
            write_new(&path, b"two"),
            Err(NeutralStillError::Io { .. })
        ));
    }
}
