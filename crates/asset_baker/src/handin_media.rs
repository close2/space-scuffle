//! Hand-in v2: clips made by another generator than Veo's API (Google Flow with Omni), read
//! from a checkout of the media repository and recorded in the ledger (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, WP-H1 of Amendment 7; guide
//! `docs/media/README.md`).
//!
//! # Responsibility
//! [`import_media_clip`] checks one clip of a media checkout and writes its one ledger line: a
//! unit clip's `external_downloaded` line ([`ClipGenerator::Other`]), or a mode clip's
//! `external_mode_clip_downloaded` line (plan `docs/plans/2026-12-17-mode-handin-v2.md`), each
//! with a [`MediaHandin`] saying where the clip and its inputs are. The checkout's layout, per
//! style generation `<g>`:
//!
//! ```text
//! raw/videos_<g>/<stem>.mp4        the clip
//! raw/videos_<g>/log.md            the generation log: one line per clip,
//!                                  `<stem>.mp4 | <model> (<generator>) | <pictures> | <time> | <note>`
//! raw/keyframes_<g>/<frame>.png    the keyframes the pictures were made from
//! raw/keyframes_<g>/log.md         the keyframe log: `<frame>.png | <tool> | <ingredients> | ...`
//! prompts/clips_<g>.json           the request list: `{ "<stem>": { "prompt": "..." }, ... }`
//! ```
//!
//! The pictures column is `text`, `<p>.png start`, `<p>.png start+end`, or, for a mode's
//! morph, which starts and ends on different pictures, `<a>.png start, <b>.png end`
//! ([`LogPictures`]).
//!
//! The checks, before anything is written:
//! - a stem without `-` is `<catalog slug>_<state word>`, where the word is the state's stem or
//!   a shortening only that state's stem begins with (the media repository writes `construct`
//!   for Constructing), and the identity publishes the state;
//! - or a stem without `-` names a **damaged clip** (plan `2026-12-16-damaged-media-state.md`
//!   §5.4; [`clip_identity`]): `<slug>_damaged` is the damaged variant of Idle, and
//!   `<slug>_damaged_<state word>` that of another state when `<slug>_damaged` is not itself a
//!   catalog slug. The word `damaged` is never shortened, the state must be one with a damaged
//!   variant ([`DAMAGED_STATES`]), and the identity must publish it. The line records the slot
//!   (`damaged`, `damaged_walk`, ...) in place of a state;
//! - a stem with `-` is a mode clip `<catalog slug>-<catalog mode>_<slice>` ([`HandinSlot`]):
//!   the slice is one the mode's atlas holds (`mode_media::required_stance_slices`, by the
//!   slice's own stem), the mode has a `modes` entry in `media_style.ron`, and no damaged slice
//!   is taken (a mode atlas has none);
//! - the clip has the request's format ([`check_clip_format`]) and its bytes were never
//!   recorded for the identity and slot;
//! - the log has an entry for the clip (the last one counts: the log is append-only, and a
//!   regenerated clip appends one), naming its model and generator, and its start picture
//!   (`<dir>/<frame>.png start` or `start+end`, or `text` for none);
//! - a unit clip's picture is one picture, and its keyframe is a PNG in `raw/keyframes_<g>/`
//!   of the same identity, for the clip's own state word or Idle (a Walk may start on its own
//!   mid-stride keyframe; an Attack starts on Idle, or on its own `<slug>_attack` keyframe when
//!   the unit keeps its weapon raised between shots; a damaged clip on its own `<slug>_damaged`
//!   keyframe);
//! - a mode clip's pictures follow its slice's rule ([`allowed_mode_pictures`]: a morph goes
//!   between the Idle keyframe and the mode keyframe, a state starts on the mode keyframe and
//!   ends on it when its loop is pinned), every keyframe they name is a PNG in
//!   `raw/keyframes_<g>/`, and a reframed mode's morph starts or ends on the reframed Idle
//!   keyframe that the keyframe log says `reframe-mode-picture` wrote, or, with no log line,
//!   that has that tool's geometry (Q0254; [`check_reframe_origin`]);
//! - the request list holds the clip's prompt, and it carries generation `<g>`'s sentence, or one
//!   the generation registers for the clip's state (`state_texts` in `media_style.ron`, each with
//!   the generation log's reason for it), and its terms ([`crate::style_generations::StyleGenerations::check_sent`]); Flow takes no negative
//!   prompt, so none is recorded.
//!
//! # How it fits
//! `asset_baker import-handin --media <checkout> --clip <stem> --agent <who>` runs it. The clip
//! stays in the checkout: nothing is copied into `assets/` and `install-clip` is not used. A
//! bake (`bake-unit-videos --videos-dir <checkout>/raw/videos_<g> --ledger ...`) finds the line
//! by the clip's bytes and cites it as a `ClipOrigin::ExternalClip`; `audit-media --strict`
//! checks the origin against the line. A mode clip's line is found the same way by its slot and
//! bytes (`provenance::external_origin_of_mode_clip`), and `mode-reject` applies to it like to
//! a paid mode clip, because it is keyed by unit, mode and slice like the `mode_clip_*` family.
//!
//! # Invariants
//! - The request a v2 clip is checked against is the media repository's request list, not the
//!   catalog's composed prompt: the clip's prompt is recorded as sent, with its generation.
//! - The keyframe hashes recorded are those of the keyframe files the start and end pictures
//!   were made from; the log entry, recorded verbatim, says how the pictures sent were made
//!   from them.
//! - Nothing here names a unit, mode or slice: they come from the catalog and the media style.
//! - A refusal writes nothing; an accepted clip writes exactly one line, at no cost.
//! - Every path is built from ids made of `[A-Za-z0-9_-]`, so nothing outside the checkout is
//!   read.

use crate::ffmpeg_importer::VideoProbe;
use crate::framing::{compare_transparent_reframe, REFRAME_ALPHA_TOLERANCE};
use crate::handin::{
    check_clip_format, check_id, read_present, HandinError, HandinImport, HandinKind,
};
use crate::ledger::{
    sha256_hex, ClipGenerator, Ledger, LedgerEvent, LedgerHistory, LedgerRecord, MediaHandin,
};
use crate::manifest::{SliceKey, DAMAGED_STATES};
use crate::mode_media::{
    required_stance_slices, ModeAtlasId, ModeMediaSpec, ModeStyle, MODE_ATLAS_SEPARATOR,
};
use crate::prompts::MediaStyle;
use crate::veo_client::{exact_catalog_archetype, VeoRequestSettings};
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

/// The role a log entry gives the second picture of the two-picture form.
const END_ONLY: &str = "end";

/// What separates the two pictures of the two-picture form (`<a>.png start, <b>.png end`).
const PICTURE_SEPARATOR: &str = ", ";

/// The log entry's picture column of a text-to-video clip.
const TEXT_TO_VIDEO: &str = "text";

/// The tool whose keyframe log line a reframed Idle keyframe has (D-7 of plan
/// `2026-12-17-mode-handin-v2.md`): the second column of that line starts with it. Without such
/// a line the picture must have the tool's geometry (Q0254, [`check_reframe_origin`]).
const REFRAME_TOOL: &str = "asset_baker reframe-mode-picture";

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
    /// The clip's file stem (`<slug>_<state word>`, or `<slug>-<mode>_<slice>` for a mode clip).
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
    /// `raw/keyframes_<g>/log.md`: the keyframe log, one line per keyframe,
    /// `<frame>.png | <tool> | <ingredients> | <time> | <note>`.
    pub keyframe_log: String,
}

impl MediaLayout {
    /// The layout of style generation `generation` (an id of `[A-Za-z0-9_-]`).
    #[must_use]
    pub fn of(generation: &str) -> Self {
        let videos = format!("raw/videos_{generation}");
        let keyframes = format!("raw/keyframes_{generation}");
        Self {
            log: format!("{videos}/log.md"),
            keyframe_log: format!("{keyframes}/log.md"),
            keyframes,
            prompts: format!("prompts/clips_{generation}.json"),
            videos,
        }
    }
}

/// What a clip stem names: a state of a unit's default atlas, or a slice of one of its mode
/// atlases (plan `2026-12-17-mode-handin-v2.md`, D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandinSlot<'a> {
    /// `<slug>_<state word>` or a damaged clip's stem: a slice of the unit's default atlas.
    Unit {
        /// Catalog slug.
        slug: &'a str,
        /// The word after the slug as written (`construct` for Constructing, `damaged_walk` for
        /// a damaged Walk).
        word: &'a str,
        /// The slice it names: [`SliceKey::Action`] or [`SliceKey::Damaged`], never a morph.
        slot: SliceKey,
    },
    /// `<slug>-<mode>_<slice>`: a slice of the mode atlas `<slug>-<mode>`.
    Mode {
        /// Catalog slug.
        slug: &'a str,
        /// The catalog mode.
        stance: &'a str,
        /// The slice: a state the mode shows, or a morph.
        slot: SliceKey,
    },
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

/// What a clip stem names (D-1 of plan `2026-12-17-mode-handin-v2.md`):
/// - a stem with [`MODE_ATLAS_SEPARATOR`] is a mode clip `<slug>-<mode>_<slice>`, split at the
///   first `-` and then at the last `_` ([`mode_identity`]);
/// - any other stem is split at the last `_` (plan `2026-12-16-damaged-media-state.md` §5.4):
///   the word `damaged` is the damaged variant of Idle of the slug before it; else, when the
///   part before the word ends in `_damaged` and that part is not a catalog slug, the word names
///   the state of the damaged variant of the slug before `_damaged`, and the returned word is
///   `damaged_<word>`; else the word names a state ([`state_for_word`]). The identity must
///   publish the slice's state, and a damaged slice must be one of [`DAMAGED_STATES`].
///
/// # Errors
/// [`HandinError::MediaClipName`] (a stem that names no slice, or a state without a damaged
/// variant) or [`HandinError::MediaModeClip`], or a catalog error for an unknown slug or an
/// unpublished state.
pub fn clip_identity<'a>(
    catalog: &UnitCatalog,
    modes: &ModeStyle,
    clip: &'a str,
) -> Result<HandinSlot<'a>, HandinError> {
    if clip.contains(MODE_ATLAS_SEPARATOR) {
        return mode_identity(catalog, modes, clip);
    }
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
    Ok(HandinSlot::Unit { slug, word, slot })
}

/// The slot of a mode clip stem `<slug>-<mode>_<slice>`. The slice word is a slice's own stem
/// ([`SliceKey::parse`]; no shortening, since no mode slice is Constructing); it must be a slice
/// of [`required_stance_slices`] of a catalog mode or a load of the slug, which `modes` (the
/// `modes` section of `media_style.ron`) names. A damaged slice is refused: a mode atlas has none.
fn mode_identity<'a>(
    catalog: &UnitCatalog,
    modes: &ModeStyle,
    clip: &'a str,
) -> Result<HandinSlot<'a>, HandinError> {
    let name_error = |reason: String| HandinError::MediaClipName {
        clip: clip.to_string(),
        reason,
    };
    let mode_error = |reason: String| HandinError::MediaModeClip {
        clip: clip.to_string(),
        reason,
    };
    let (slug, rest) = clip
        .split_once(MODE_ATLAS_SEPARATOR)
        .ok_or_else(|| name_error("it is not <slug>-<mode>_<slice>".to_string()))?;
    let damaged = SliceKey::ALL.into_iter().find(|slot| {
        matches!(slot, SliceKey::Damaged(_))
            && rest
                .strip_suffix(slot.stem())
                .is_some_and(|head| head.ends_with('_'))
    });
    if let Some(slot) = damaged {
        return Err(mode_error(format!(
            "a mode atlas has no damaged slices, so '{}' cannot be one of its clips",
            slot.stem()
        )));
    }
    let (stance, word) = rest
        .rsplit_once('_')
        .ok_or_else(|| name_error("it is not <slug>-<mode>_<slice>".to_string()))?;
    let slot = SliceKey::parse(word).map_err(|unknown| name_error(unknown.to_string()))?;
    let archetype = exact_catalog_archetype(slug, catalog)?;
    let required = required_stance_slices(archetype, stance, Path::new("catalog/units.ron"))
        .map_err(|error| mode_error(error.to_string()))?;
    if !required.contains(&slot) {
        return Err(mode_error(format!(
            "mode '{stance}' of '{slug}' never shows the {} slice",
            slot.label()
        )));
    }
    if modes.spec(ModeAtlasId { slug, stance }).is_none() {
        return Err(mode_error(format!(
            "media_style.ron has no modes entry for '{slug}' mode '{stance}', which the bake needs"
        )));
    }
    Ok(HandinSlot::Mode { slug, stance, slot })
}

/// The pictures a log entry says a clip was sent, by keyframe file stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogPictures {
    /// `text`: text to video, no picture.
    Text,
    /// `<p>.png start`: a start picture only.
    Start(String),
    /// `<p>.png start+end`: one picture sent as both the start and the end picture.
    StartAndEnd(String),
    /// `<a>.png start, <b>.png end`: a start and a different end picture (a mode's morph).
    StartThenEnd {
        /// The start picture.
        start: String,
        /// The end picture.
        end: String,
    },
}

impl LogPictures {
    /// The start picture's stem, `None` for text to video.
    #[must_use]
    pub fn start(&self) -> Option<&str> {
        match self {
            Self::Text => None,
            Self::Start(start) | Self::StartAndEnd(start) | Self::StartThenEnd { start, .. } => {
                Some(start)
            }
        }
    }

    /// The end picture's stem, when the clip was sent one.
    #[must_use]
    pub fn end(&self) -> Option<&str> {
        match self {
            Self::Text | Self::Start(_) => None,
            Self::StartAndEnd(picture) => Some(picture),
            Self::StartThenEnd { end, .. } => Some(end),
        }
    }
}

impl std::fmt::Display for LogPictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text => f.write_str(TEXT_TO_VIDEO),
            Self::Start(start) => write!(f, "{start}.png {START_ONLY}"),
            Self::StartAndEnd(start) => write!(f, "{start}.png {START_AND_END}"),
            Self::StartThenEnd { start, end } => {
                write!(
                    f,
                    "{start}.png {START_ONLY}{PICTURE_SEPARATOR}{end}.png {END_ONLY}"
                )
            }
        }
    }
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
    /// The pictures the clip was sent (the third column).
    pub pictures: LogPictures,
}

/// Finds and parses the entry of `clip_file` (`<stem>.mp4`) in the generation log `text`: the
/// last one, because the log is append-only and a regenerated clip, which replaces the file,
/// appends a new entry.
///
/// # Errors
/// The reason, when there is no entry or the last one is malformed.
fn parse_log_entry(text: &str, clip_file: &str) -> Result<LogEntry, String> {
    let line =
        last_line_of(text, clip_file).ok_or_else(|| "the log has no entry for it".to_string())?;
    let columns: Vec<&str> = line.split(" | ").map(str::trim).collect();
    let [_, generation, picture, ..] = columns.as_slice() else {
        return Err(format!("the entry '{line}' has fewer than three columns"));
    };
    let (model, generator) = generation
        .strip_suffix(')')
        .and_then(|rest| rest.split_once(" ("))
        .filter(|(model, generator)| !model.trim().is_empty() && !generator.trim().is_empty())
        .ok_or_else(|| format!("'{generation}' is not '<model> (<generator>)'"))?;
    Ok(LogEntry {
        line: line.to_string(),
        model: model.trim().to_string(),
        generator: generator.trim().to_string(),
        pictures: parse_picture(picture)?,
    })
}

/// The last line of a log `text` whose first column is `file`.
fn last_line_of<'t>(text: &'t str, file: &str) -> Option<&'t str> {
    text.lines().rev().find(|line| {
        line.split(" | ")
            .next()
            .is_some_and(|first| first.trim() == file)
    })
}

/// Parses a log entry's picture column: `text`, `<path>.png start`, `<path>.png start+end`, or
/// `<path a>.png start, <path b>.png end` (D-4 of plan `2026-12-17-mode-handin-v2.md`).
fn parse_picture(column: &str) -> Result<LogPictures, String> {
    if column == TEXT_TO_VIDEO {
        return Ok(LogPictures::Text);
    }
    let malformed = || {
        format!(
            "the picture column '{column}' is not '{TEXT_TO_VIDEO}', '<picture>.png {START_ONLY}|{START_AND_END}' or '<a>.png {START_ONLY}{PICTURE_SEPARATOR}<b>.png {END_ONLY}'"
        )
    };
    let one = |part: &str| -> Option<(String, String)> {
        let (path, roles) = part.rsplit_once(' ')?;
        if path.contains(' ') || path.contains(',') {
            return None;
        }
        let stem = Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".png"))
            .filter(|stem| check_id(stem).is_ok())?;
        Some((stem.to_string(), roles.to_string()))
    };
    if let Some((first, second)) = column.split_once(PICTURE_SEPARATOR) {
        let (start, start_roles) = one(first).ok_or_else(malformed)?;
        let (end, end_roles) = one(second).ok_or_else(malformed)?;
        if start_roles != START_ONLY || end_roles != END_ONLY {
            return Err(malformed());
        }
        return Ok(LogPictures::StartThenEnd { start, end });
    }
    match one(column).ok_or_else(malformed)? {
        (stem, roles) if roles == START_ONLY => Ok(LogPictures::Start(stem)),
        (stem, roles) if roles == START_AND_END => Ok(LogPictures::StartAndEnd(stem)),
        _ => Err(malformed()),
    }
}

/// The request list's entry of one clip; other fields of the list are not read.
#[derive(Debug, Deserialize)]
struct PromptEntry {
    prompt: String,
}

/// A keyframe file read from the checkout: its path relative to the checkout, hash and size.
#[derive(Clone)]
struct Keyframe {
    relative: String,
    sha256: String,
    size: (u32, u32),
}

/// Reads keyframe `picture` (a file stem) from the checkout's keyframes directory and checks
/// that it is a PNG.
fn read_keyframe(
    checkout: &Path,
    layout: &MediaLayout,
    picture: &str,
) -> Result<Keyframe, HandinError> {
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
    Ok(Keyframe {
        relative,
        sha256: sha256_hex(&bytes),
        size,
    })
}

/// The keyframe a unit clip's log entry's picture was made from: checked to be the same
/// identity's, for the clip's own state word or Idle, and to be a PNG.
fn check_keyframe(
    checkout: &Path,
    layout: &MediaLayout,
    (clip, slug, word): (&str, &str, &str),
    picture: &str,
) -> Result<Keyframe, HandinError> {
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
    read_keyframe(checkout, layout, picture)
}

/// The prompt of `clip`, which shows `state`, from the request list, checked to carry generation
/// `generation`. Returns
/// the prompt and the list's hash.
fn read_prompt(
    context: &MediaHandinContext<'_>,
    prompts_path: &Path,
    (clip, state): (&str, Option<AnimState>),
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
        .check_sent(generation, state, &prompt, None)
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

/// Refuses clip bytes `sha256` the ledger already records for the slot.
fn refuse_recorded(
    records: &[LedgerRecord],
    slot: HandinSlot<'_>,
    clip_path: &Path,
    sha256: &str,
) -> Result<(), HandinError> {
    let history = LedgerHistory::from_records(records);
    let clip = match slot {
        HandinSlot::Unit { slug, slot, .. } => history.slice_clip(slug, slot),
        HandinSlot::Mode { slug, stance, slot } => history.mode_clip(slug, stance, slot),
    };
    if clip.is_some_and(|clip| clip.downloaded_sha256.contains(sha256)) {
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

/// What every hand-in v2 reads of a clip before its pictures are checked: the clip, its format,
/// its generation-log entry and its prompt.
struct ReadClip {
    /// The clip's path relative to the checkout.
    relative: String,
    /// The clip's path.
    path: std::path::PathBuf,
    /// Its size in bytes.
    bytes: u64,
    /// Its SHA-256.
    sha256: String,
    /// What ffprobe measured.
    probe: VideoProbe,
    /// Its generation-log entry.
    entry: LogEntry,
    /// The generation log's path relative to the checkout and its SHA-256.
    log: (String, String),
    /// The prompt sent.
    prompt: String,
    /// The request list's path relative to the checkout and its SHA-256.
    prompts: (String, String),
}

/// Reads and checks the clip `request` names, which shows `state`, with its log entry and its
/// prompt on `generation` (module docs).
fn read_clip(
    context: &MediaHandinContext<'_>,
    request: &MediaClipRequest<'_>,
    layout: &MediaLayout,
    (generation, state): (&str, Option<AnimState>),
) -> Result<ReadClip, HandinError> {
    let clip_file = format!("{}.mp4", request.clip);
    let relative = format!("{}/{clip_file}", layout.videos);
    let path = request.checkout.join(&relative);
    let clip_bytes = read_present(&path)?;
    let sha256 = sha256_hex(&clip_bytes);
    let probe = check_clip_format(context.ffprobe, &path, context.request.duration_seconds)?;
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
    let (prompt, prompts_sha256) = read_prompt(
        context,
        &request.checkout.join(&layout.prompts),
        (request.clip, state),
        generation,
    )?;
    Ok(ReadClip {
        relative,
        path,
        bytes: u64::try_from(clip_bytes.len()).unwrap_or(u64::MAX),
        sha256,
        probe,
        entry,
        log: (layout.log.clone(), sha256_hex(&log_bytes)),
        prompt,
        prompts: (layout.prompts.clone(), prompts_sha256),
    })
}

/// Checks the clip `request` names in its media checkout and records it in `ledger`: a unit
/// clip as one `external_downloaded` line of [`ClipGenerator::Other`], a mode clip as one
/// `external_mode_clip_downloaded` line. `records` is the ledger as read before the import. See
/// the module docs for the checks.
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
    let slot = clip_identity(context.catalog, &context.style.modes, request.clip)?;
    let (HandinSlot::Unit { slot: shown, .. } | HandinSlot::Mode { slot: shown, .. }) = slot;
    let layout = MediaLayout::of(generation);
    let clip = read_clip(context, request, &layout, (generation, shown.base_state()))?;
    let (event, kind) = match slot {
        HandinSlot::Unit { slug, word, slot } => (
            unit_event(request, &layout, (slug, word, slot), &clip, generation)?,
            handin_kind(request.clip, slot)?,
        ),
        HandinSlot::Mode {
            slug,
            stance,
            slot: slice,
        } => {
            let id = ModeAtlasId { slug, stance };
            let spec = context
                .style
                .modes
                .spec(id)
                .ok_or_else(|| HandinError::MediaModeClip {
                    clip: request.clip.to_string(),
                    reason: "media_style.ron has no modes entry for its mode".to_string(),
                })?;
            let pictures = check_mode_pictures(request, &layout, (id, spec, slice), &clip.entry)?;
            (
                mode_event(request, (id, slice), &clip, pictures, generation),
                HandinKind::ModeClip(slice),
            )
        }
    };
    refuse_recorded(records, slot, &clip.path, &clip.sha256)?;
    let record = ledger.append(event)?;
    let slug = match slot {
        HandinSlot::Unit { slug, .. } | HandinSlot::Mode { slug, .. } => slug,
    };
    Ok(HandinImport {
        slug: slug.to_string(),
        kind,
        attempt_id: request.clip.to_string(),
        path: clip.path,
        sha256: clip.sha256,
        prompt_variant: None,
        record,
    })
}

/// The `external_downloaded` line of a unit clip, after its keyframe is checked. A unit state
/// starts and ends on one picture, so the two-picture form is refused.
fn unit_event(
    request: &MediaClipRequest<'_>,
    layout: &MediaLayout,
    (slug, word, slot): (&str, &str, SliceKey),
    clip: &ReadClip,
    generation: &str,
) -> Result<LedgerEvent, HandinError> {
    if let LogPictures::StartThenEnd { .. } = clip.entry.pictures {
        return Err(HandinError::MediaLogEntry {
            log: request.checkout.join(&layout.log),
            clip: format!("{}.mp4", request.clip),
            reason: "a unit clip starts and ends on one picture; the two-picture form is for a mode's morphs".to_string(),
        });
    }
    let keyframe = clip
        .entry
        .pictures
        .start()
        .map(|picture| {
            check_keyframe(
                request.checkout,
                layout,
                (request.clip, slug, word),
                picture,
            )
        })
        .transpose()?;
    let keyframe_sha256 = keyframe.as_ref().map(|keyframe| keyframe.sha256.clone());
    let also_end = matches!(clip.entry.pictures, LogPictures::StartAndEnd(_));
    Ok(LedgerEvent::ExternalDownloaded {
        slug: slug.to_string(),
        slot,
        model: clip.entry.model.clone(),
        prompt_sha256: sha256_hex(clip.prompt.as_bytes()),
        prompt: clip.prompt.clone(),
        negative_prompt: None,
        prompt_variant: None,
        seed: None,
        operation: None,
        attempt_id: request.clip.to_string(),
        generator_environment: clip.entry.generator.clone(),
        generator_agent: request.agent.trim().to_string(),
        generated_utc: GENERATED_UNRECORDED.to_string(),
        request_id: None,
        last_frame_sha256: keyframe_sha256.clone().filter(|_| also_end),
        keyframe_sha256,
        style_version: Some(generation.to_string()),
        handin: clip.log.0.clone(),
        handin_sha256: clip.log.1.clone(),
        cost_usd_cents: 0,
        bytes: clip.bytes,
        sha256: clip.sha256.clone(),
        duration_seconds: clip.probe.duration_seconds,
        frames: clip.probe.packets,
        width: clip.probe.width,
        height: clip.probe.height,
        path: clip.relative.clone(),
        generator: ClipGenerator::Other,
        media: Some(MediaHandin {
            clip: clip.relative.clone(),
            keyframe_size: keyframe.as_ref().map(|keyframe| keyframe.size),
            keyframe: keyframe.map(|keyframe| keyframe.relative),
            prompts: clip.prompts.0.clone(),
            prompts_sha256: clip.prompts.1.clone(),
            log_entry: clip.entry.line.clone(),
            end_keyframe: None,
        }),
    })
}

/// The pictures a log entry may give the slice `slot` of mode `id` (D-5 of plan
/// `2026-12-17-mode-handin-v2.md`), by keyframe stem. `I` is the unit's Idle keyframe, or the
/// mode's reframed Idle keyframe when the mode has a reframe; `M` the mode keyframe; `W` the
/// mode's optional mid-stride keyframe:
///
/// | Slice | Pictures |
/// |---|---|
/// | enter | `I` start, `M` end |
/// | leave | `M` start, `I` end |
/// | a state | `M` (a Walk: `M` or `W`), `start+end` when the state is pinned, else `start` |
#[must_use]
pub fn allowed_mode_pictures(
    id: ModeAtlasId<'_>,
    spec: &ModeMediaSpec,
    slot: SliceKey,
) -> Vec<LogPictures> {
    let idle = if spec.reframe.is_some() {
        id.reframed_idle_stem()
    } else {
        format!("{}_{}", id.slug, state_slug(AnimState::Idle))
    };
    let mode = id.atlas_name();
    match slot {
        SliceKey::Morph(crate::manifest::Morph::Enter) => vec![LogPictures::StartThenEnd {
            start: idle,
            end: mode,
        }],
        SliceKey::Morph(crate::manifest::Morph::Leave) => vec![LogPictures::StartThenEnd {
            start: mode,
            end: idle,
        }],
        SliceKey::Action(state) => {
            let mut starts = vec![mode.clone()];
            if state == AnimState::Walk {
                starts.push(format!("{mode}_{}", slot.stem()));
            }
            let pinned = spec.pins_end(slot);
            starts
                .into_iter()
                .map(|start| {
                    if pinned {
                        LogPictures::StartAndEnd(start)
                    } else {
                        LogPictures::Start(start)
                    }
                })
                .collect()
        }
        SliceKey::Damaged(_) => Vec::new(),
    }
}

/// A mode clip's start and end keyframes, read and checked.
struct ModePictureFiles {
    start: Keyframe,
    end: Option<Keyframe>,
}

/// Checks a mode clip's pictures against [`allowed_mode_pictures`], reads every keyframe they
/// name (each must be a PNG in the keyframes directory), and for a reframed mode's morph checks
/// where the reframed Idle keyframe comes from ([`check_reframe_origin`]; D-7, Q0254).
fn check_mode_pictures(
    request: &MediaClipRequest<'_>,
    layout: &MediaLayout,
    (id, spec, slot): (ModeAtlasId<'_>, &ModeMediaSpec, SliceKey),
    entry: &LogEntry,
) -> Result<ModePictureFiles, HandinError> {
    let refusal = |file: String, reason: String| HandinError::MediaPicture {
        clip: request.clip.to_string(),
        slot: slot.stem().to_string(),
        file,
        reason,
    };
    let allowed = allowed_mode_pictures(id, spec, slot);
    if !allowed.contains(&entry.pictures) {
        let forms: Vec<String> = allowed.iter().map(ToString::to_string).collect();
        return Err(refusal(
            entry.pictures.to_string(),
            format!(
                "the {} slice must be sent '{}'",
                slot.label(),
                forms.join("' or '")
            ),
        ));
    }
    let read = |stem: &str| -> Result<Keyframe, HandinError> {
        let relative = format!("{}/{stem}.png", layout.keyframes);
        if !request.checkout.join(&relative).is_file() {
            return Err(refusal(
                relative,
                "the keyframe is not in the checkout; make it before the clips that use it"
                    .to_string(),
            ));
        }
        read_keyframe(request.checkout, layout, stem)
    };
    let (start, end) = match &entry.pictures {
        LogPictures::Start(start) => (read(start)?, None),
        LogPictures::StartAndEnd(start) => {
            let start = read(start)?;
            (start.clone(), Some(start))
        }
        LogPictures::StartThenEnd { start, end } => (read(start)?, Some(read(end)?)),
        LogPictures::Text => {
            return Err(refusal(
                TEXT_TO_VIDEO.to_string(),
                "a mode clip starts on a picture".to_string(),
            ))
        }
    };
    if let (Some(reframe), SliceKey::Morph(_)) = (spec.reframe, slot) {
        check_reframe_origin(request.checkout, layout, id, reframe.scale_permille).map_err(
            |reason| {
                refusal(
                    format!("{}/{}.png", layout.keyframes, id.reframed_idle_stem()),
                    reason,
                )
            },
        )?;
    }
    Ok(ModePictureFiles { start, end })
}

/// The largest [`crate::framing::ReframeComparison::mean_difference_milli`] a reframed Idle
/// keyframe without a `reframe-mode-picture` log line may have (Q0254): a quarter of an 8-bit
/// step. The media pipeline's alpha-weighted Lanczos twin of the tool's picture measured 25
/// (2026-12-19, media commit `239df1a4`), a different picture of the same unit (its mode
/// keyframe) 6 730.
const REFRAME_TWIN_MAX_MEAN_MILLI: u64 = 250;

/// The largest [`crate::framing::ReframeComparison::alpha_mismatch_ppm`] such a keyframe may
/// have (Q0254): one pixel in a thousand. The twin measured 0, the mode keyframe 37 746.
const REFRAME_TWIN_MAX_ALPHA_PPM: u64 = 1_000;

/// Checks where the reframed Idle keyframe of `id` comes from (D-7 of plan
/// `2026-12-17-mode-handin-v2.md`, and Q0254's default). Accepted when
/// - the keyframe log's last line for it says `reframe-mode-picture` wrote it from the unit's
///   Idle keyframe, or
/// - the log has no line for it and the picture has the tool's geometry: compared with the
///   transparent reframe the tool computes of the unit's Idle keyframe at `scale_permille`
///   ([`compare_transparent_reframe`]), it has no α > 0 in the margin and differs by at most
///   [`REFRAME_TWIN_MAX_MEAN_MILLI`] and [`REFRAME_TWIN_MAX_ALPHA_PPM`]. This is the media
///   pipeline's own RGBA copy of the tool's picture, made where the tool refuses a source whose
///   border is partly transparent. The picture's hash is recorded by the clip's line and by the
///   atlas's `ReframeRecord`, so the bytes accepted are the bytes cited.
///
/// Returns why not.
fn check_reframe_origin(
    checkout: &Path,
    layout: &MediaLayout,
    id: ModeAtlasId<'_>,
    scale_permille: u32,
) -> Result<(), String> {
    let log_path = checkout.join(&layout.keyframe_log);
    let text = std::fs::read_to_string(&log_path).map_err(|error| {
        format!(
            "the keyframe log '{}' cannot be read: {error}",
            layout.keyframe_log
        )
    })?;
    let file = format!("{}.png", id.reframed_idle_stem());
    let idle = format!("{}_{}.png", id.slug, state_slug(AnimState::Idle));
    let Some(line) = last_line_of(&text, &file) else {
        return check_reframe_geometry(checkout, layout, (&file, &idle), scale_permille);
    };
    let columns: Vec<&str> = line.split(" | ").map(str::trim).collect();
    match columns.as_slice() {
        [_, tool, source, ..] if tool.starts_with(REFRAME_TOOL) && *source == idle => Ok(()),
        _ => Err(format!(
            "its keyframe log line '{line}' does not say it was written by `{REFRAME_TOOL}` from {idle}"
        )),
    }
}

/// The geometry check of [`check_reframe_origin`] for a reframed Idle keyframe `file` with no
/// keyframe log line, against the Idle keyframe `idle`, both in the keyframe directory.
fn check_reframe_geometry(
    checkout: &Path,
    layout: &MediaLayout,
    (file, idle): (&str, &str),
    scale_permille: u32,
) -> Result<(), String> {
    let open = |name: &str| {
        let path = checkout.join(&layout.keyframes).join(name);
        image::open(&path)
            .map(|picture| picture.to_rgba8())
            .map_err(|error| format!("'{}' does not decode: {error}", path.display()))
    };
    let unlogged = || {
        format!(
            "the keyframe log has no line for it, and it is not the picture `{REFRAME_TOOL}` computes of {idle} at {scale_permille} per mille"
        )
    };
    let comparison = compare_transparent_reframe(&open(idle)?, &open(file)?, scale_permille)
        .map_err(|error| format!("{}: {error}", unlogged()))?;
    let within = comparison.outside_alpha == 0
        && comparison.mean_difference_milli <= REFRAME_TWIN_MAX_MEAN_MILLI
        && comparison.alpha_mismatch_ppm <= REFRAME_TWIN_MAX_ALPHA_PPM;
    if within {
        Ok(())
    } else {
        Err(format!(
            "{} ({} pixels with alpha in the margin, mean difference {} thousandths of a step, {} ppm of pixels with alpha off by more than {REFRAME_ALPHA_TOLERANCE}); write it with `{REFRAME_TOOL}` and log it",
            unlogged(),
            comparison.outside_alpha,
            comparison.mean_difference_milli,
            comparison.alpha_mismatch_ppm
        ))
    }
}

/// The `external_mode_clip_downloaded` line of a mode clip whose pictures were checked.
fn mode_event(
    request: &MediaClipRequest<'_>,
    (id, slot): (ModeAtlasId<'_>, SliceKey),
    clip: &ReadClip,
    pictures: ModePictureFiles,
    generation: &str,
) -> LedgerEvent {
    let ModePictureFiles { start, end } = pictures;
    let end_keyframe = end
        .as_ref()
        .filter(|end| end.relative != start.relative)
        .map(|end| end.relative.clone());
    LedgerEvent::ExternalModeClipDownloaded {
        slug: id.slug.to_string(),
        stance: id.stance.to_string(),
        slot,
        model: clip.entry.model.clone(),
        generator_environment: clip.entry.generator.clone(),
        generator_agent: request.agent.trim().to_string(),
        generated_utc: GENERATED_UNRECORDED.to_string(),
        prompt_sha256: sha256_hex(clip.prompt.as_bytes()),
        prompt: clip.prompt.clone(),
        style_version: generation.to_string(),
        keyframe_sha256: start.sha256.clone(),
        last_frame_sha256: end.map(|end| end.sha256),
        cost_usd_cents: 0,
        bytes: clip.bytes,
        sha256: clip.sha256.clone(),
        duration_seconds: clip.probe.duration_seconds,
        frames: clip.probe.packets,
        width: clip.probe.width,
        height: clip.probe.height,
        path: clip.relative.clone(),
        media: MediaHandin {
            clip: clip.relative.clone(),
            keyframe: Some(start.relative),
            keyframe_size: Some(start.size),
            prompts: clip.prompts.0.clone(),
            prompts_sha256: clip.prompts.1.clone(),
            log_entry: clip.entry.line.clone(),
            end_keyframe,
        },
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_types::enums::ResourceKind;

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
        assert_eq!(
            entry.pictures,
            LogPictures::StartAndEnd("a_idle".to_string())
        );
        assert_eq!(entry.pictures.start(), Some("a_idle"));
        assert_eq!(entry.pictures.end(), Some("a_idle"));
        let attack = parse_log_entry(log, "a_attack.mp4").expect("attack");
        assert_eq!(attack.pictures, LogPictures::Start("a_idle".to_string()));
        assert_eq!(attack.pictures.end(), None);
        let walk = parse_log_entry(log, "a_walk.mp4").expect("walk");
        assert_eq!(walk.pictures, LogPictures::Text);
        assert_eq!(walk.pictures.start(), None);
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

    // --- T-MH2: the two-picture form (plan 2026-12-17-mode-handin-v2, D-4) ------------------

    #[test]
    fn the_two_picture_form_names_a_start_and_a_different_end() {
        let pictures = parse_picture("grey/u_idle.png start, grey/u-m.png end").expect("parses");
        assert_eq!(
            pictures,
            LogPictures::StartThenEnd {
                start: "u_idle".to_string(),
                end: "u-m".to_string(),
            }
        );
        assert_eq!(pictures.start(), Some("u_idle"));
        assert_eq!(pictures.end(), Some("u-m"));
        assert_eq!(pictures.to_string(), "u_idle.png start, u-m.png end");
        assert_eq!(parse_picture(&pictures.to_string()), Ok(pictures));
        for form in [
            LogPictures::Text,
            LogPictures::Start("u_idle".to_string()),
            LogPictures::StartAndEnd("u-m".to_string()),
        ] {
            assert_eq!(parse_picture(&form.to_string()), Ok(form));
        }
    }

    #[test]
    fn a_malformed_two_picture_column_is_refused() {
        for bad in [
            "grey/a.png start grey/b.png end",
            "grey/a.png start, grey/b.png end, grey/c.png end",
            "grey/a.png start, grey/b.png end, grey/c.png start",
            "grey/a.png end",
            "grey/a.png end, grey/b.png start",
            "grey/a.png start+end, grey/b.png end",
            "grey/a.png start, grey/b.png start+end",
            "grey/a.png start,grey/b.png end",
            "grey/a.png start, grey/b.jpg end",
            "grey/a.png start, ",
        ] {
            assert!(parse_picture(bad).is_err(), "{bad}");
        }
    }

    // --- T-MH1: mode clip stems (plan 2026-12-17-mode-handin-v2, D-1) ------------------------

    /// The shipped catalog and media style, read at run time as the baker reads them.
    fn shipped() -> (UnitCatalog, MediaStyle) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let catalog = crate::load_catalogs(&root).expect("shipped catalogs").units;
        let style = MediaStyle::load_for_catalog(&root, &catalog).expect("shipped media style");
        (catalog, style)
    }

    #[test]
    fn a_mode_stem_names_every_slice_of_its_mode_and_unit_stems_are_unchanged() {
        let (catalog, style) = shipped();
        let mut checked = 0;
        for (id, _) in style.modes.modes() {
            let archetype = exact_catalog_archetype(id.slug, &catalog).expect("styled slug");
            let required =
                required_stance_slices(archetype, id.stance, Path::new("t")).expect("mode or load");
            for slot in required {
                let stem = format!("{}_{}", id.atlas_name(), slot.stem());
                assert_eq!(
                    clip_identity(&catalog, &style.modes, &stem).expect("a mode stem"),
                    HandinSlot::Mode {
                        slug: id.slug,
                        stance: id.stance,
                        slot
                    },
                    "{stem}"
                );
                checked += 1;
            }
            let idle = format!("{}_{}", id.slug, state_slug(AnimState::Idle));
            assert_eq!(
                clip_identity(&catalog, &style.modes, &idle).expect("a unit stem"),
                HandinSlot::Unit {
                    slug: id.slug,
                    word: "idle",
                    slot: SliceKey::Action(AnimState::Idle)
                }
            );
        }
        assert!(checked > 0, "the shipped style names at least one mode");
    }

    #[test]
    fn a_damaged_unknown_unshown_unstyled_or_shortened_mode_slice_is_refused() {
        let (catalog, style) = shipped();
        let (id, _) = style.modes.modes().next().expect("a styled mode");
        let atlas = id.atlas_name();
        let refused = |stem: &str| {
            clip_identity(&catalog, &style.modes, stem).map(|slot| format!("{slot:?}"))
        };
        for damaged in DAMAGED_WORDS {
            let stem = format!("{atlas}_{damaged}");
            assert!(
                matches!(refused(&stem), Err(HandinError::MediaModeClip { .. })),
                "{stem}: {:?}",
                refused(&stem)
            );
        }
        let unknown = format!("{}-no_such_mode_idle", id.slug);
        assert!(
            matches!(refused(&unknown), Err(HandinError::MediaModeClip { .. })),
            "{:?}",
            refused(&unknown)
        );
        // A loaded atlas has a Walk and no morph, and only a harvester has one.
        let (load, _) = style
            .modes
            .modes()
            .find(|(id, _)| id.stance == crate::mode_media::load_word(ResourceKind::Gas))
            .expect("a styled load");
        assert!(clip_identity(
            &catalog,
            &style.modes,
            &format!("{}_walk", load.atlas_name())
        )
        .is_ok());
        for stem in [
            format!("{}_enter", load.atlas_name()),
            format!("{}-{}_walk", id.slug, load.stance),
        ] {
            assert!(
                matches!(refused(&stem), Err(HandinError::MediaModeClip { .. })),
                "{stem}: {:?}",
                refused(&stem)
            );
        }
        // Die is shown by no mode atlas.
        let unshown = format!("{atlas}_{}", state_slug(AnimState::Die));
        assert!(
            matches!(refused(&unshown), Err(HandinError::MediaModeClip { .. })),
            "{:?}",
            refused(&unshown)
        );
        for shortened in ["construct", "ent", "idl", "sieged"] {
            let stem = format!("{atlas}_{shortened}");
            assert!(
                matches!(refused(&stem), Err(HandinError::MediaClipName { .. })),
                "{stem}: {:?}",
                refused(&stem)
            );
        }
        let unstyled = catalog
            .archetypes()
            .flat_map(|archetype| {
                archetype
                    .modes
                    .iter()
                    .map(move |mode| (archetype.slug.as_str(), mode.mode_name.as_str()))
            })
            .find(|(slug, stance)| style.modes.spec(ModeAtlasId { slug, stance }).is_none())
            .expect("a catalog mode the style does not name");
        let stem = format!(
            "{}_{}",
            ModeAtlasId {
                slug: unstyled.0,
                stance: unstyled.1
            }
            .atlas_name(),
            SliceKey::Morph(crate::manifest::Morph::Enter).stem()
        );
        assert!(
            matches!(refused(&stem), Err(HandinError::MediaModeClip { .. })),
            "{stem}: {:?}",
            refused(&stem)
        );
        assert!(matches!(
            refused(&format!("no_such_unit-{}_idle", id.stance)),
            Err(HandinError::Baker(_))
        ));
    }

    /// Every damaged slice's stem (`damaged`, `damaged_walk`, ...).
    const DAMAGED_WORDS: [&str; 4] = ["damaged", "damaged_walk", "damaged_attack", "damaged_cast"];

    #[test]
    fn mode_picture_rules_follow_the_slice_the_reframe_and_the_pin() {
        let (_, style) = shipped();
        for (id, spec) in style.modes.modes() {
            let idle = if spec.reframe.is_some() {
                id.reframed_idle_stem()
            } else {
                format!("{}_idle", id.slug)
            };
            let mode = id.atlas_name();
            assert_eq!(
                allowed_mode_pictures(id, spec, SliceKey::Morph(crate::manifest::Morph::Enter)),
                vec![LogPictures::StartThenEnd {
                    start: idle.clone(),
                    end: mode.clone()
                }]
            );
            assert_eq!(
                allowed_mode_pictures(id, spec, SliceKey::Morph(crate::manifest::Morph::Leave)),
                vec![LogPictures::StartThenEnd {
                    start: mode.clone(),
                    end: idle
                }]
            );
            for state in [AnimState::Idle, AnimState::Attack, AnimState::Cast] {
                let slot = SliceKey::Action(state);
                let expected = if spec.pins_end(slot) {
                    LogPictures::StartAndEnd(mode.clone())
                } else {
                    LogPictures::Start(mode.clone())
                };
                assert_eq!(allowed_mode_pictures(id, spec, slot), vec![expected]);
            }
            let walk = allowed_mode_pictures(id, spec, SliceKey::Action(AnimState::Walk));
            assert_eq!(walk.len(), 2);
            assert_eq!(walk[1].start(), Some(format!("{mode}_walk").as_str()));
            assert!(
                allowed_mode_pictures(id, spec, SliceKey::Damaged(AnimState::Idle)).is_empty(),
                "a mode atlas has no damaged slice"
            );
        }
    }
}
