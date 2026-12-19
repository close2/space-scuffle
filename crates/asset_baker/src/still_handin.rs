//! Recording generated stills with real transparency in the ledger (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, D-4 and Amendment 1).
//!
//! # Responsibility
//! - [`StillRequests`]: a request list of neutral stills, `{ "<id>": { "prompt": "...",
//!   "catalog_entry": "<map_entity_visuals.ron entry>" } }` (the media repository's
//!   `prompts/neutral_g3.json`, copied as `raw/neutral_g3/prompts.json` next to the downloads).
//! - [`import_still`] (`import-handin --still`): checks one still a Flow run left in a checkout
//!   of the media repository and writes its one free `external_still_downloaded` line:
//!   - the still is inside the checkout, named `<id>_c<k>.png`, and its `<id>` is in the
//!     folder's `prompts.json`, whose prompt ends with the style generation's still text
//!     (`media_style.ron`, `pin_text_by_generation`);
//!   - it is 8-bit RGBA with a 16:9 frame, of the same size as every still recorded before it
//!     (the size is read from the first accepted line, never a constant), and passes P-S1 to
//!     P-S5 ([`crate::still::check_still`]);
//!   - the folder's `log.md` has exactly one well-formed line for it
//!     (`<file> | <model> | text | <seconds>s` with an optional `| <UTC>`);
//!   - its bytes were never recorded.
//! - [`find_still_line`]: the ledger line that recorded a still's bytes, whether imported
//!   (`external_still_downloaded`) or generated through the API (`image_downloaded` of a
//!   [`ImageRequestKind::NeutralStill`] request), with its entry, generator and prompt.
//!
//! # How it fits
//! `bake-sprite` takes the line [`find_still_line`] finds as the sprite's source
//! ([`crate::sprite_bake`]); `generate-still` ([`crate::neutral_still`]) writes the API lines.
//!
//! # Invariants
//! - A refusal writes nothing; an accepted still writes exactly one line, at no cost.
//! - Ids are `[a-z0-9_]`, so a request list cannot name a file outside its folder.

use crate::ledger::{
    read_ledger_numbered, sha256_hex, ImageRequestKind, Ledger, LedgerError, LedgerEvent,
    LedgerRecord, NumberedRecord, NEUTRAL_STILL_SET,
};
use crate::provenance::MediaSource;
use crate::still::{check_still, read_still, StillError, StillLimits, StillMeasures};
use crate::style_generations::StyleGenerations;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The request list's file name in a still folder.
pub const STILL_PROMPTS_FILE: &str = "prompts.json";

/// The generation log's file name in a still folder.
pub const STILL_LOG_FILE: &str = "log.md";

/// One request of a [`StillRequests`] list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillRequest {
    /// The full prompt sent.
    pub prompt: String,
    /// The `map_entity_visuals.ron` entry the still is for.
    pub catalog_entry: String,
}

/// A request list of neutral stills, by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillRequests {
    /// The requests, by id.
    pub requests: BTreeMap<String, StillRequest>,
    /// SHA-256 of the file as read.
    pub sha256: String,
}

/// Failures to check, record or find a still.
#[derive(Debug, thiserror::Error)]
pub enum StillLineError {
    /// A file could not be read.
    #[error("still hand-in I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// The request list is not of the documented shape.
    #[error("'{path}' is not a still request list: {source}")]
    Malformed {
        /// The file.
        path: PathBuf,
        /// The parser's error.
        #[source]
        source: serde_json::Error,
    },
    /// An id or file name outside the documented alphabet or shape.
    #[error("'{name}' is not a still id or a `<id>_c<k>.png` file name")]
    BadName {
        /// The name.
        name: String,
    },
    /// The still is not inside the media checkout.
    #[error("the still '{path}' is not inside the media checkout '{root}'")]
    Outside {
        /// The still.
        path: PathBuf,
        /// The checkout's root.
        root: PathBuf,
    },
    /// The request list has no request for the still's id.
    #[error("'{list}' has no request '{id}'")]
    NoRequest {
        /// The request list.
        list: PathBuf,
        /// The id.
        id: String,
    },
    /// The prompt does not end with the style generation's still text.
    #[error("the prompt of '{id}' does not end with generation '{generation}''s still text")]
    StyleTextMissing {
        /// The id.
        id: String,
        /// The generation.
        generation: String,
    },
    /// The log has no line, or several, for the still, or a malformed one.
    #[error("'{log}' must have exactly one well-formed line for '{file}' ({found} found)")]
    LogEntry {
        /// The log.
        log: PathBuf,
        /// The still's file name.
        file: String,
        /// Lines found for it.
        found: usize,
    },
    /// The still's frame is not 16:9, or differs from earlier stills.
    #[error("the still is {width}x{height}; expected {expected}")]
    WrongSize {
        /// Width found.
        width: u32,
        /// Height found.
        height: u32,
        /// What was expected.
        expected: String,
    },
    /// The still failed a check.
    #[error(transparent)]
    Still(#[from] StillError),
    /// The bytes were recorded before.
    #[error("the still's bytes ({sha256}) are already recorded on ledger line {line}")]
    AlreadyRecorded {
        /// Their SHA-256.
        sha256: String,
        /// The line.
        line: usize,
    },
    /// No ledger line records the bytes as a neutral still.
    #[error("no ledger line records a neutral still with SHA-256 {sha256}")]
    NotRecorded {
        /// The SHA-256.
        sha256: String,
    },
    /// The ledger could not be read or written.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

/// Whether `id` is a still id: non-empty `[a-z0-9_]`.
#[must_use]
pub fn is_still_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The id and candidate number of a file named `<id>_c<k>.png`.
#[must_use]
pub fn parse_candidate_name(file: &str) -> Option<(&str, u32)> {
    let stem = file.strip_suffix(".png")?;
    let (id, k) = stem.rsplit_once("_c")?;
    let number = k
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && k == n.to_string())?;
    is_still_id(id).then_some((id, number))
}

impl StillRequests {
    /// Reads the request list at `path`.
    ///
    /// # Errors
    /// [`StillLineError::Io`], [`StillLineError::Malformed`], and [`StillLineError::BadName`]
    /// for an id outside `[a-z0-9_]`.
    pub fn load(path: &Path) -> Result<Self, StillLineError> {
        let bytes = std::fs::read(path).map_err(|source| StillLineError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let requests: BTreeMap<String, StillRequest> =
            serde_json::from_slice(&bytes).map_err(|source| StillLineError::Malformed {
                path: path.to_path_buf(),
                source,
            })?;
        if let Some(bad) = requests.keys().find(|id| !is_still_id(id)) {
            return Err(StillLineError::BadName { name: bad.clone() });
        }
        Ok(Self {
            requests,
            sha256: sha256_hex(&bytes),
        })
    }
}

/// Checks that `prompt` ends with `generation`'s still text.
///
/// # Errors
/// [`StillLineError::StyleTextMissing`].
pub fn check_still_prompt(
    generations: &StyleGenerations,
    generation: &str,
    id: &str,
    prompt: &str,
) -> Result<(), StillLineError> {
    let missing = || StillLineError::StyleTextMissing {
        id: id.to_string(),
        generation: generation.to_string(),
    };
    let text = generations.pin_text(generation).ok_or_else(missing)?;
    if prompt.ends_with(text) {
        Ok(())
    } else {
        Err(missing())
    }
}

/// A ledger line that records a neutral still.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillLine {
    /// One-based line number.
    pub line: usize,
    /// The visual catalog entry.
    pub catalog_entry: String,
    /// The generator, e.g. the Flow log's model text or the API model with its settings.
    pub generator: String,
    /// The prompt sent.
    pub prompt: String,
    /// The still's width and height.
    pub size: (u32, u32),
}

/// The generator text of an API still: the model, the API and the `imageConfig` and
/// `thinkingConfig` sent.
fn api_generator(model: &str, mode_label: &str, config: Option<&serde_json::Value>) -> String {
    let image = config.and_then(|c| c.get("imageConfig"));
    let field = |name: &str| {
        image
            .and_then(|i| i.get(name))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-")
            .to_string()
    };
    let thinking = config
        .and_then(|c| c.pointer("/thinkingConfig/thinkingLevel"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-");
    format!(
        "{model} ({mode_label}, {}, {}, background {}, thinking {thinking})",
        field("imageSize"),
        field("aspectRatio"),
        field("background"),
    )
}

/// The ledger line that recorded a still with SHA-256 `sha256` (module docs).
///
/// # Errors
/// [`StillLineError::NotRecorded`] when no line does.
pub fn find_still_line(
    ledger: &[NumberedRecord],
    sha256: &str,
) -> Result<StillLine, StillLineError> {
    for numbered in ledger {
        match &numbered.record.event {
            LedgerEvent::ExternalStillDownloaded {
                catalog_entry,
                model,
                prompt,
                sha256: hash,
                width,
                height,
                ..
            } if hash == sha256 => {
                return Ok(StillLine {
                    line: numbered.line,
                    catalog_entry: catalog_entry.clone(),
                    generator: model.clone(),
                    prompt: prompt.clone(),
                    size: (*width, *height),
                });
            }
            LedgerEvent::ImageDownloaded {
                request_id,
                set,
                sha256: hash,
                width,
                height,
                ..
            } if hash == sha256 && set == NEUTRAL_STILL_SET => {
                if let Some(line) = api_line(ledger, request_id, numbered.line, (*width, *height)) {
                    return Ok(line);
                }
            }
            _ => {}
        }
    }
    Err(StillLineError::NotRecorded {
        sha256: sha256.to_string(),
    })
}

/// The still line of an API download on line `line`, from its request's start line.
fn api_line(
    ledger: &[NumberedRecord],
    request: &str,
    line: usize,
    size: (u32, u32),
) -> Option<StillLine> {
    ledger
        .iter()
        .find_map(|numbered| match &numbered.record.event {
            LedgerEvent::ImageRequestStarted {
                request_id,
                element,
                model,
                mode,
                kind: ImageRequestKind::NeutralStill,
                prompt,
                generation_config,
                ..
            } if request_id == request => Some(StillLine {
                line,
                catalog_entry: element.clone(),
                generator: api_generator(model, mode.label(), generation_config.as_ref()),
                prompt: prompt.clone(),
                size,
            }),
            _ => None,
        })
}

/// The size of every neutral still the ledger recorded first, if any.
fn first_still_size(ledger: &[NumberedRecord]) -> Option<(u32, u32)> {
    ledger
        .iter()
        .find_map(|numbered| match &numbered.record.event {
            LedgerEvent::ExternalStillDownloaded { width, height, .. } => Some((*width, *height)),
            LedgerEvent::ImageDownloaded {
                set, width, height, ..
            } if set == NEUTRAL_STILL_SET => Some((*width, *height)),
            _ => None,
        })
}

/// Checks the frame: 16:9, and the size of the first still recorded, if any.
///
/// # Errors
/// [`StillLineError::WrongSize`].
pub fn check_still_frame(
    ledger: &[NumberedRecord],
    size: (u32, u32),
) -> Result<(), StillLineError> {
    let (width, height) = size;
    if u64::from(width) * 9 != u64::from(height) * 16 {
        return Err(StillLineError::WrongSize {
            width,
            height,
            expected: "a 16:9 frame".to_string(),
        });
    }
    match first_still_size(ledger) {
        Some(first) if first != size => Err(StillLineError::WrongSize {
            width,
            height,
            expected: format!("{}x{}, the first recorded still's size", first.0, first.1),
        }),
        _ => Ok(()),
    }
}

/// The one log line for `file` in `log_text`, if exactly one is well formed and no other names
/// it.
fn log_entry<'a>(log_text: &'a str, file: &str) -> Result<(&'a str, &'a str), usize> {
    let lines: Vec<&str> = log_text
        .lines()
        .filter(|line| line.split(" | ").next() == Some(file))
        .collect();
    let [line] = lines.as_slice() else {
        return Err(lines.len());
    };
    let columns: Vec<&str> = line.split(" | ").collect();
    let seconds_ok = |text: &str| {
        text.strip_suffix('s')
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    let well_formed = matches!(columns.len(), 4 | 5)
        && !columns[1].trim().is_empty()
        && columns[2] == "text"
        && seconds_ok(columns[3]);
    if well_formed {
        Ok((line, columns[1]))
    } else {
        Err(1)
    }
}

/// One still of a media checkout to import.
#[derive(Debug, Clone, Copy)]
pub struct StillImport<'a> {
    /// The checkout and its commit.
    pub media: &'a MediaSource,
    /// The still, `<folder>/<id>_c<k>.png` inside the checkout.
    pub still: &'a Path,
    /// The style generation whose still text ends the prompt.
    pub generation: &'a str,
    /// Who ran the generator.
    pub agent: &'a str,
}

/// The still's path relative to the checkout, its folder and its file name.
fn locate(media: &MediaSource, still: &Path) -> Result<(String, PathBuf, String), StillLineError> {
    let outside = || StillLineError::Outside {
        path: still.to_path_buf(),
        root: media.root().to_path_buf(),
    };
    let resolved = still.canonicalize().map_err(|source| StillLineError::Io {
        path: still.to_path_buf(),
        source,
    })?;
    let inner = resolved.strip_prefix(media.root()).map_err(|_| outside())?;
    let parts = inner
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str().ok_or_else(outside),
            _ => Err(outside()),
        })
        .collect::<Result<Vec<&str>, _>>()?;
    let file = parts.last().ok_or_else(outside)?.to_string();
    let folder = resolved.parent().ok_or_else(outside)?.to_path_buf();
    Ok((parts.join("/"), folder, file))
}

/// Checks `request` (module docs) and appends its `external_still_downloaded` line.
///
/// # Errors
/// Every [`StillLineError`] refusal; nothing is written then.
pub fn import_still(
    ledger_path: &Path,
    generations: &StyleGenerations,
    limits: &StillLimits,
    request: &StillImport<'_>,
) -> Result<(LedgerRecord, StillMeasures), StillLineError> {
    let (media_path, folder, file) = locate(request.media, request.still)?;
    let (id, _) = parse_candidate_name(&file)
        .ok_or_else(|| StillLineError::BadName { name: file.clone() })?;
    let prompts_path = folder.join(STILL_PROMPTS_FILE);
    let requests = StillRequests::load(&prompts_path)?;
    let still_request = requests
        .requests
        .get(id)
        .ok_or_else(|| StillLineError::NoRequest {
            list: prompts_path.clone(),
            id: id.to_string(),
        })?;
    check_still_prompt(generations, request.generation, id, &still_request.prompt)?;
    let (bytes, still) = read_still(request.still)?;
    let sha256 = sha256_hex(&bytes);
    let ledger = read_ledger_numbered(ledger_path)?;
    if let Ok(line) = find_still_line(&ledger, &sha256) {
        return Err(StillLineError::AlreadyRecorded {
            sha256,
            line: line.line,
        });
    }
    check_still_frame(&ledger, still.dimensions())?;
    let measures = check_still(&still, limits)?;
    let log_path = folder.join(STILL_LOG_FILE);
    let log_text = std::fs::read_to_string(&log_path).map_err(|source| StillLineError::Io {
        path: log_path.clone(),
        source,
    })?;
    let (entry, model) = log_entry(&log_text, &file).map_err(|found| StillLineError::LogEntry {
        log: log_path.clone(),
        file: file.clone(),
        found,
    })?;
    let prompts_relative = media_path.rsplit_once('/').map_or_else(
        || STILL_PROMPTS_FILE.to_string(),
        |(dir, _)| format!("{dir}/{STILL_PROMPTS_FILE}"),
    );
    let event = LedgerEvent::ExternalStillDownloaded {
        catalog_entry: still_request.catalog_entry.clone(),
        model: model.trim().to_string(),
        prompt: still_request.prompt.clone(),
        prompt_sha256: sha256_hex(still_request.prompt.as_bytes()),
        style_version: Some(request.generation.to_string()),
        sha256,
        width: still.width(),
        height: still.height(),
        media_commit: request.media.commit().to_string(),
        media_path,
        prompts: prompts_relative,
        prompts_sha256: requests.sha256,
        log_entry: entry.to_string(),
        generator_agent: request.agent.to_string(),
        cost_usd_cents: 0,
    };
    let mut ledger = Ledger::open(ledger_path, crate::ledger::new_run_id())?;
    Ok((ledger.append(event)?, measures))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn candidate_names_carry_an_id_and_a_number() {
        assert_eq!(
            parse_candidate_name("mineral_field_c2.png"),
            Some(("mineral_field", 2))
        );
        assert_eq!(parse_candidate_name("mineral_field_c0.png"), None);
        assert_eq!(parse_candidate_name("mineral_field_c02.png"), None);
        assert_eq!(parse_candidate_name("Mineral_c1.png"), None);
        assert_eq!(parse_candidate_name("mineral_field.png"), None);
    }

    #[test]
    fn exactly_one_well_formed_log_line_is_accepted() {
        let log = "a_c1.png | Nano Banana 3 (Flow, 2K, x1, thinking medium) | text | 40s | 2026-12-16T10:00:00Z\n\
                   b_c1.png | Nano Banana 3 | text | 41s\n\
                   b_c1.png | Nano Banana 3 | text | 41s\n\
                   c_c1.png | Nano Banana 3 | start | 41s\n";
        let (_, model) = log_entry(log, "a_c1.png").expect("one line");
        assert_eq!(model, "Nano Banana 3 (Flow, 2K, x1, thinking medium)");
        assert_eq!(log_entry(log, "b_c1.png"), Err(2));
        assert_eq!(log_entry(log, "c_c1.png"), Err(1));
        assert_eq!(log_entry(log, "d_c1.png"), Err(0));
    }

    #[test]
    fn the_api_generator_names_the_settings_sent() {
        let config = serde_json::json!({
            "imageConfig": {"imageSize": "2K", "aspectRatio": "16:9", "background": "TRANSPARENT"},
            "thinkingConfig": {"thinkingLevel": "MEDIUM"},
        });
        assert_eq!(
            api_generator("gemini-nano-banana-3", "Vertex AI Express", Some(&config)),
            "gemini-nano-banana-3 (Vertex AI Express, 2K, 16:9, background TRANSPARENT, thinking MEDIUM)"
        );
    }

    #[test]
    fn a_frame_must_be_sixteen_by_nine() {
        assert!(check_still_frame(&[], (2720, 1530)).is_ok());
        assert!(matches!(
            check_still_frame(&[], (2048, 2048)),
            Err(StillLineError::WrongSize { .. })
        ));
    }
}
