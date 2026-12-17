//! Hand-in v2: clips made by another generator than Veo's API (Google Flow with Omni), read
//! from a checkout of the media repository and recorded in the ledger (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, WP-H1 of Amendment 7; guide
//! `docs/media/README.md`).
//!
//! # Responsibility
//! [`import_media_clip`] checks one clip of a media checkout and writes its one
//! `external_downloaded` line ([`ClipGenerator::Other`], with [`MediaHandin`] saying where the
//! clip and its inputs are). The checkout's layout, per style generation `<g>`:
//!
//! ```text
//! raw/videos_<g>/<stem>.mp4        the clip
//! raw/videos_<g>/log.md            the generation log: one line per clip,
//!                                  `<stem>.mp4 | <model> (<generator>) | <picture> <roles> | <time> | <note>`
//! raw/keyframes_<g>/<frame>.png    the keyframes the start pictures were made from
//! prompts/clips_<g>.json           the request list: `{ "<stem>": { "prompt": "..." }, ... }`
//! ```
//!
//! The checks, before anything is written:
//! - the stem is `<catalog slug>_<state word>`, where the word is the state's stem or a
//!   shortening only that state's stem begins with (the media repository writes `construct`
//!   for Constructing), and the identity publishes the state;
//! - or the stem names a **damaged clip** (plan `2026-12-16-damaged-media-state.md` §5.4;
//!   [`clip_identity`]): `<slug>_damaged` is the damaged variant of Idle, and
//!   `<slug>_damaged_<state word>` that of another state when `<slug>_damaged` is not itself a
//!   catalog slug. The word `damaged` is never shortened, the state must be one with a damaged
//!   variant ([`DAMAGED_STATES`]), and the identity must publish it. The line records the slot
//!   (`damaged`, `damaged_walk`, ...) in place of a state;
//! - the clip has the request's format ([`check_clip_format`]) and its bytes were never
//!   recorded for the identity and slot;
//! - the log has an entry for the clip (the last one counts: the log is append-only, and a
//!   regenerated clip appends one), naming its model and generator, and its start picture
//!   (`<dir>/<frame>.png start` or `start+end`, or `text` for none);
//! - the picture's keyframe is a PNG in `raw/keyframes_<g>/` of the same identity, for the
//!   clip's own word or Idle (a Walk may start on its own mid-stride keyframe; an Attack
//!   starts on Idle; a damaged clip on its own `<slug>_damaged` keyframe);
//! - the request list holds the clip's prompt, and it carries generation `<g>`'s sentence and
//!   terms ([`crate::style_generations::StyleGenerations::check_sent`]); Flow takes no negative
//!   prompt, so none is recorded.
//!
//! # How it fits
//! `asset_baker import-handin --media <checkout> --clip <stem> --agent <who>` runs it. The clip
//! stays in the checkout: nothing is copied into `assets/` and `install-clip` is not used. A
//! bake (`bake-unit-videos --videos-dir <checkout>/raw/videos_<g> --ledger ...`) finds the line
//! by the clip's bytes and cites it as a `ClipOrigin::ExternalClip`; `audit-media --strict`
//! checks the origin against the line.
//!
//! # Invariants
//! - The request a v2 clip is checked against is the media repository's request list, not the
//!   catalog's composed prompt: the clip's prompt is recorded as sent, with its generation.
//! - The keyframe hash recorded is that of the keyframe file the start picture was made from;
//!   the log entry, recorded verbatim, says how the picture sent was made from it.
//! - A refusal writes nothing; an accepted clip writes exactly one line, at no cost.
//! - Every path is built from ids made of `[A-Za-z0-9_-]`, so nothing outside the checkout is
//!   read.

use crate::handin::{
    check_clip_format, check_id, read_present, HandinError, HandinImport, HandinKind,
};
use crate::ledger::{
    sha256_hex, ClipGenerator, Ledger, LedgerEvent, LedgerHistory, LedgerRecord, MediaHandin,
};
use crate::manifest::{SliceKey, DAMAGED_STATES};
use crate::prompts::MediaStyle;
use crate::veo_client::VeoRequestSettings;
use crate::veo_plan::{published_states, state_slug};
use serde::Deserialize;
use sim_core::UnitCatalog;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::Path;

/// What a hand-in v2 line records as the generation time: the generation log keeps none.
pub const GENERATED_UNRECORDED: &str = "unrecorded";

/// The roles a log entry gives a start picture that was also sent as the end picture.
const START_AND_END: &str = "start+end";

/// The roles a log entry gives a start picture sent only as the start picture.
const START_ONLY: &str = "start";

/// The log entry's picture column of a text-to-video clip.
const TEXT_TO_VIDEO: &str = "text";

/// What [`import_media_clip`] checks a clip against: the run-time catalog and media data, and
/// ffprobe.
#[derive(Debug, Clone, Copy)]
pub struct MediaHandinContext<'a> {
    /// The unit catalog loaded at run time.
    pub catalog: &'a UnitCatalog,
    /// `catalog/media_style.ron`, checked against the catalog.
    pub style: &'a MediaStyle,
    /// `media/veo_request.ron`: the requested clip duration.
    pub request: &'a VeoRequestSettings,
    /// The ffprobe executable.
    pub ffprobe: &'a Path,
}

/// One clip of a media checkout to hand in.
#[derive(Debug, Clone, Copy)]
pub struct MediaClipRequest<'a> {
    /// The root of the media repository's checkout.
    pub checkout: &'a Path,
    /// The clip's file stem (`<slug>_<state word>`).
    pub clip: &'a str,
    /// The style generation the clip was made on; `None` takes the current one.
    pub style_version: Option<&'a str>,
    /// Who ran the generator (recorded as `generator_agent`).
    pub agent: &'a str,
}

/// The paths of one generation's media in a checkout, relative to its root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLayout {
    /// `raw/videos_<g>`.
    pub videos: String,
    /// `raw/keyframes_<g>`.
    pub keyframes: String,
    /// `prompts/clips_<g>.json`.
    pub prompts: String,
    /// `raw/videos_<g>/log.md`.
    pub log: String,
}

impl MediaLayout {
    /// The layout of style generation `generation` (an id of `[A-Za-z0-9_-]`).
    #[must_use]
    pub fn of(generation: &str) -> Self {
        let videos = format!("raw/videos_{generation}");
        Self {
            log: format!("{videos}/log.md"),
            keyframes: format!("raw/keyframes_{generation}"),
            prompts: format!("prompts/clips_{generation}.json"),
            videos,
        }
    }
}

/// The state a media file's state word names: the state whose stem it is, else the only state
/// whose stem begins with it. `None` when no state, or more than one, matches.
#[must_use]
pub fn state_for_word(word: &str) -> Option<AnimState> {
    if word.is_empty() {
        return None;
    }
    if let Some(state) = AnimState::ALL
        .into_iter()
        .find(|state| state_slug(*state) == word)
    {
        return Some(state);
    }
    let mut matching = AnimState::ALL
        .into_iter()
        .filter(|state| state_slug(*state).starts_with(word));
    match (matching.next(), matching.next()) {
        (Some(state), None) => Some(state),
        _ => None,
    }
}

/// The word of a damaged clip's stem: `<slug>_damaged` (Idle) or `<slug>_damaged_<state>`.
const DAMAGED_WORD: &str = "damaged";

/// Splits a clip stem into its catalog slug and the word after it, and finds the slice it
/// shows; the identity must publish the slice's state. Returns `(slug, word, slot)`.
///
/// The stem is split at the last `_` (plan `2026-12-16-damaged-media-state.md` §5.4):
/// - the word `damaged` is the damaged variant of Idle of the slug before it;
/// - else, when the part before the word ends in `_damaged` and that part is not a catalog
///   slug, the word names the state of the damaged variant of the slug before `_damaged`, and
///   the returned word is `damaged_<word>`;
/// - else the word names a state ([`state_for_word`]).
///
/// # Errors
/// [`HandinError::MediaClipName`] for a stem that names no slice or a state without a damaged
/// variant, or a catalog error for an unknown slug or an unpublished state.
pub fn clip_identity<'a>(
    catalog: &UnitCatalog,
    clip: &'a str,
) -> Result<(&'a str, &'a str, SliceKey), HandinError> {
    let name_error = |reason: String| HandinError::MediaClipName {
        clip: clip.to_string(),
        reason,
    };
    let (head, word) = clip
        .rsplit_once('_')
        .ok_or_else(|| name_error("it is not <slug>_<state>".to_string()))?;
    let damaged_slug = head
        .strip_suffix(DAMAGED_WORD)
        .and_then(|slug| slug.strip_suffix('_'))
        .filter(|_| catalog.get_by_slug(head).is_none());
    let (slug, word, slot) = if word == DAMAGED_WORD {
        (head, word, SliceKey::Damaged(AnimState::Idle))
    } else if let Some(slug) = damaged_slug {
        let state = state_for_word(word)
            .ok_or_else(|| name_error(format!("'{word}' names no animation state")))?;
        let damaged_word = &clip[slug.len() + 1..];
        (slug, damaged_word, SliceKey::Damaged(state))
    } else {
        let state = state_for_word(word).ok_or_else(|| {
            name_error(format!(
                "'{word}' names no animation state (only states and their damaged variants are baked)"
            ))
        })?;
        (head, word, SliceKey::Action(state))
    };
    let state = slot
        .base_state()
        .ok_or_else(|| name_error(format!("{slot} is not a slice of a default atlas")))?;
    if matches!(slot, SliceKey::Damaged(_)) && !DAMAGED_STATES.contains(&state) {
        return Err(name_error(format!("{state:?} has no damaged variant")));
    }
    published_states(catalog, slug, Some(&[state]))?;
    Ok((slug, word, slot))
}

/// One clip's entry of the generation log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// The entry, verbatim.
    pub line: String,
    /// The model (the second column up to ` (`).
    pub model: String,
    /// The generator and its settings (the second column's parenthesis).
    pub generator: String,
    /// The start picture's file stem, `None` for text to video.
    pub picture: Option<String>,
    /// The picture as the log writes it (`grey/<frame>.png`).
    pub picture_text: Option<String>,
    /// Whether the picture was also sent as the end picture.
    pub also_end: bool,
}

/// Finds and parses the entry of `clip_file` (`<stem>.mp4`) in the generation log `text`: the
/// last one, because the log is append-only and a regenerated clip, which replaces the file,
/// appends a new entry.
///
/// # Errors
/// The reason, when there is no entry or the last one is malformed.
fn parse_log_entry(text: &str, clip_file: &str) -> Result<LogEntry, String> {
    let line = text
        .lines()
        .rev()
        .find(|line| {
            line.split(" | ")
                .next()
                .is_some_and(|first| first.trim() == clip_file)
        })
        .ok_or_else(|| "the log has no entry for it".to_string())?;
    let columns: Vec<&str> = line.split(" | ").map(str::trim).collect();
    let [_, generation, picture, ..] = columns.as_slice() else {
        return Err(format!("the entry '{line}' has fewer than three columns"));
    };
    let (model, generator) = generation
        .strip_suffix(')')
        .and_then(|rest| rest.split_once(" ("))
        .filter(|(model, generator)| !model.trim().is_empty() && !generator.trim().is_empty())
        .ok_or_else(|| format!("'{generation}' is not '<model> (<generator>)'"))?;
    let (picture, picture_text, also_end) = parse_picture(picture)?;
    Ok(LogEntry {
        line: line.to_string(),
        model: model.trim().to_string(),
        generator: generator.trim().to_string(),
        picture,
        picture_text,
        also_end,
    })
}

/// Parses a log entry's picture column: `text`, or `<path>.png start` / `<path>.png start+end`.
/// Returns the picture's file stem, the path as written, and whether it was also the end.
fn parse_picture(column: &str) -> Result<(Option<String>, Option<String>, bool), String> {
    if column == TEXT_TO_VIDEO {
        return Ok((None, None, false));
    }
    let malformed = || {
        format!("the picture column '{column}' is not '{TEXT_TO_VIDEO}' or '<picture>.png {START_ONLY}|{START_AND_END}'")
    };
    let (path, roles) = column.rsplit_once(' ').ok_or_else(malformed)?;
    let also_end = match roles {
        START_AND_END => true,
        START_ONLY => false,
        _ => return Err(malformed()),
    };
    let stem = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".png"))
        .filter(|stem| check_id(stem).is_ok())
        .ok_or_else(malformed)?;
    Ok((Some(stem.to_string()), Some(path.to_string()), also_end))
}

/// The request list's entry of one clip; other fields of the list are not read.
#[derive(Debug, Deserialize)]
struct PromptEntry {
    prompt: String,
}

/// The keyframe a log entry's picture was made from: checked to be the same identity's, for
/// the clip's own state word or Idle, and to be a PNG. Returns its relative path, hash and size.
fn check_keyframe(
    checkout: &Path,
    layout: &MediaLayout,
    (clip, slug, word): (&str, &str, &str),
    picture: &str,
) -> Result<(String, String, (u32, u32)), HandinError> {
    let own = picture
        .strip_prefix(slug)
        .and_then(|rest| rest.strip_prefix('_'))
        .is_some_and(|frame_word| frame_word == word || frame_word == state_slug(AnimState::Idle));
    if !own {
        return Err(HandinError::MediaPictureForeign {
            clip: clip.to_string(),
            picture: picture.to_string(),
        });
    }
    let relative = format!("{}/{picture}.png", layout.keyframes);
    let path = checkout.join(&relative);
    let bytes = read_present(&path)?;
    let mismatch = |reason: String| HandinError::FormatMismatch {
        path: path.clone(),
        reason,
    };
    if image::guess_format(&bytes).ok() != Some(image::ImageFormat::Png) {
        return Err(mismatch("it is not a PNG by its contents".to_string()));
    }
    let size =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(|error| mismatch(format!("it does not decode as a PNG: {error}")))?;
    Ok((relative, sha256_hex(&bytes), size))
}

/// The clip's prompt from the request list, checked to carry generation `generation`. Returns
/// the prompt and the list's hash.
fn read_prompt(
    context: &MediaHandinContext<'_>,
    prompts_path: &Path,
    clip: &str,
    generation: &str,
) -> Result<(String, String), HandinError> {
    let bytes = read_present(prompts_path)?;
    let list: BTreeMap<String, PromptEntry> =
        serde_json::from_slice(&bytes).map_err(|source| HandinError::Malformed {
            path: prompts_path.to_path_buf(),
            source,
        })?;
    let prompt = list
        .get(clip)
        .map(|entry| entry.prompt.clone())
        .ok_or_else(|| HandinError::MediaPromptMissing {
            prompts: prompts_path.to_path_buf(),
            clip: clip.to_string(),
        })?;
    context
        .style
        .style
        .check_sent(generation, &prompt, None)
        .map_err(|mismatch| HandinError::MediaPromptStyle {
            clip: clip.to_string(),
            style_version: generation.to_string(),
            message: mismatch.to_string(),
        })?;
    Ok((prompt, sha256_hex(&bytes)))
}

/// The generation a request names, or the current one; it must be registered and usable as a
/// path component.
fn chosen_generation<'a>(
    style: &'a MediaStyle,
    request: &MediaClipRequest<'a>,
) -> Result<&'a str, HandinError> {
    let generation = match request.style_version {
        Some(named) => {
            style
                .style
                .get(named)
                .ok_or_else(|| HandinError::UnknownStyleVersion {
                    attempt: request.clip.to_string(),
                    style_version: named.to_string(),
                })?
                .id
        }
        None => style.style.current().id,
    };
    check_id(generation)?;
    Ok(generation)
}

/// Refuses clip bytes `sha256` the ledger already records for `slug`'s `slot`.
fn refuse_recorded(
    records: &[LedgerRecord],
    (slug, slot): (&str, SliceKey),
    clip_path: &Path,
    sha256: &str,
) -> Result<(), HandinError> {
    let recorded = LedgerHistory::from_records(records)
        .slice_clip(slug, slot)
        .is_some_and(|clip| clip.downloaded_sha256.contains(sha256));
    if recorded {
        return Err(HandinError::AlreadyRecorded {
            path: clip_path.to_path_buf(),
            sha256: sha256.to_string(),
        });
    }
    Ok(())
}

/// What a hand-in of the clip `clip` showing `slot` records: a state's clip or a damaged
/// variant's.
///
/// # Errors
/// [`HandinError::MediaClipName`] for a morph, which [`clip_identity`] never returns.
fn handin_kind(clip: &str, slot: SliceKey) -> Result<HandinKind, HandinError> {
    match slot {
        SliceKey::Action(state) => Ok(HandinKind::Clip(state)),
        SliceKey::Damaged(state) => Ok(HandinKind::Damaged(state)),
        SliceKey::Morph(_) => Err(HandinError::MediaClipName {
            clip: clip.to_string(),
            reason: format!("{slot} is not a slice of a default atlas"),
        }),
    }
}

/// Checks the clip `request` names in its media checkout and records it in `ledger` as one
/// `external_downloaded` line of [`ClipGenerator::Other`]. `records` is the ledger as read
/// before the import. See the module docs for the checks.
///
/// # Errors
/// Any [`HandinError`]; on error nothing is written.
pub fn import_media_clip(
    context: &MediaHandinContext<'_>,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    request: &MediaClipRequest<'_>,
) -> Result<HandinImport, HandinError> {
    if request.agent.trim().is_empty() {
        return Err(HandinError::MediaAgentBlank);
    }
    check_id(request.clip)?;
    let generation = chosen_generation(context.style, request)?;
    let (slug, word, slot) = clip_identity(context.catalog, request.clip)?;
    let kind = handin_kind(request.clip, slot)?;
    let layout = MediaLayout::of(generation);
    let clip_file = format!("{}.mp4", request.clip);
    let clip_relative = format!("{}/{clip_file}", layout.videos);
    let clip_path = request.checkout.join(&clip_relative);
    let clip_bytes = read_present(&clip_path)?;
    let sha256 = sha256_hex(&clip_bytes);
    let probe = check_clip_format(
        context.ffprobe,
        &clip_path,
        context.request.duration_seconds,
    )?;
    let log_path = request.checkout.join(&layout.log);
    let log_bytes = read_present(&log_path)?;
    let entry =
        parse_log_entry(&String::from_utf8_lossy(&log_bytes), &clip_file).map_err(|reason| {
            HandinError::MediaLogEntry {
                log: log_path.clone(),
                clip: clip_file.clone(),
                reason,
            }
        })?;
    let keyframe = entry
        .picture
        .as_deref()
        .map(|picture| {
            check_keyframe(
                request.checkout,
                &layout,
                (request.clip, slug, word),
                picture,
            )
        })
        .transpose()?;
    let (prompt, prompts_sha256) = read_prompt(
        context,
        &request.checkout.join(&layout.prompts),
        request.clip,
        generation,
    )?;
    refuse_recorded(records, (slug, slot), &clip_path, &sha256)?;
    let keyframe_sha256 = keyframe.as_ref().map(|(_, hash, _)| hash.clone());
    let record = ledger.append(LedgerEvent::ExternalDownloaded {
        slug: slug.to_string(),
        slot,
        model: entry.model.clone(),
        prompt_sha256: sha256_hex(prompt.as_bytes()),
        prompt,
        negative_prompt: None,
        prompt_variant: None,
        seed: None,
        operation: None,
        attempt_id: request.clip.to_string(),
        generator_environment: entry.generator.clone(),
        generator_agent: request.agent.trim().to_string(),
        generated_utc: GENERATED_UNRECORDED.to_string(),
        request_id: None,
        last_frame_sha256: keyframe_sha256.clone().filter(|_| entry.also_end),
        keyframe_sha256,
        style_version: Some(generation.to_string()),
        handin: layout.log.clone(),
        handin_sha256: sha256_hex(&log_bytes),
        cost_usd_cents: 0,
        bytes: u64::try_from(clip_bytes.len()).unwrap_or(u64::MAX),
        sha256: sha256.clone(),
        duration_seconds: probe.duration_seconds,
        frames: probe.packets,
        width: probe.width,
        height: probe.height,
        path: clip_relative.clone(),
        generator: ClipGenerator::Other,
        media: Some(MediaHandin {
            clip: clip_relative,
            keyframe_size: keyframe.as_ref().map(|(_, _, size)| *size),
            keyframe: keyframe.map(|(path, _, _)| path),
            prompts: layout.prompts,
            prompts_sha256,
            log_entry: entry.line,
        }),
    })?;
    Ok(HandinImport {
        slug: slug.to_string(),
        kind,
        attempt_id: request.clip.to_string(),
        path: clip_path,
        sha256,
        prompt_variant: None,
        record,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn state_words_are_stems_or_unique_shortenings() {
        assert_eq!(state_for_word("idle"), Some(AnimState::Idle));
        assert_eq!(state_for_word("construct"), Some(AnimState::Constructing));
        assert_eq!(
            state_for_word("constructing"),
            Some(AnimState::Constructing)
        );
        assert_eq!(state_for_word("walk"), Some(AnimState::Walk));
        assert_eq!(state_for_word("damaged"), None);
        assert_eq!(state_for_word("c"), None, "constructing and cast");
        assert_eq!(state_for_word(""), None);
    }

    #[test]
    fn the_layout_follows_the_generation() {
        let layout = MediaLayout::of("g9");
        assert_eq!(layout.videos, "raw/videos_g9");
        assert_eq!(layout.log, "raw/videos_g9/log.md");
        assert_eq!(layout.keyframes, "raw/keyframes_g9");
        assert_eq!(layout.prompts, "prompts/clips_g9.json");
    }

    #[test]
    fn a_log_entry_gives_model_generator_and_picture() {
        let log = "a_idle.mp4 | Omni 1.2 Flash (Flow, Frames, 720p) | grey/a_idle.png start+end | 61s | calm\n\
                   a_attack.mp4 | Omni 1.2 Flash (Flow, Frames, 720p) | grey/a_idle.png start | 70s | x\n\
                   a_walk.mp4 | Model (Gen) | text | 1s | y\n";
        let entry = parse_log_entry(log, "a_idle.mp4").expect("entry");
        assert_eq!(entry.model, "Omni 1.2 Flash");
        assert_eq!(entry.generator, "Flow, Frames, 720p");
        assert_eq!(entry.picture.as_deref(), Some("a_idle"));
        assert_eq!(entry.picture_text.as_deref(), Some("grey/a_idle.png"));
        assert!(entry.also_end);
        let attack = parse_log_entry(log, "a_attack.mp4").expect("attack");
        assert!(!attack.also_end);
        let walk = parse_log_entry(log, "a_walk.mp4").expect("walk");
        assert_eq!(walk.picture, None);
    }

    #[test]
    fn the_last_entry_of_a_regenerated_clip_counts() {
        let twice = "a.mp4 | M (G) | text | 1s | first\nb.mp4 | M (G) | text | 1s | b\na.mp4 | M2 (G2) | text | 2s | second";
        let entry = parse_log_entry(twice, "a.mp4").expect("entry");
        assert_eq!(entry.model, "M2");
        assert!(entry.line.ends_with("second"));
    }

    #[test]
    fn a_missing_or_malformed_entry_is_refused() {
        assert!(parse_log_entry("b.mp4 | M (G) | text | 1s | n", "a.mp4").is_err());
        for bad in [
            "a.mp4 | M | text | 1s | n",
            "a.mp4 | M (G) | grey/x.png middle | 1s | n",
            "a.mp4 | M (G) | grey/x.jpg start | 1s | n",
            "a.mp4 | M (G) | grey/../x y.png start | 1s | n",
            "a.mp4 | M (G)",
        ] {
            assert!(parse_log_entry(bad, "a.mp4").is_err(), "{bad}");
        }
    }
}
