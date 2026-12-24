//! Style generations: the versioned house sentence that ends every unit and structure prompt
//! (plan `docs/plans/2026-12-03-swarm-media.md`, Amendment 1, A1.3; matte plan Amendment 6).
//!
//! # Responsibility
//! - [`StyleGenerations`] is the `style:` section of `assets/catalog/media_style.ron`: a set of
//!   registered generations (`g1`, `g2`, ...), each a [`StyleVersion`] with its sentence, the
//!   date it was introduced and the negative terms it adds, and the id of the `current` one
//!   that new requests use.
//! - [`StyleGenerations::check_sent`] says whether the texts of one request (its prompt and
//!   negative prompt) carry a generation's sentence and terms; the strict audit, the ledger's
//!   immutability test and `import-handin` use it.
//!   A generation may also register further sentences for the clips of named states
//!   ([`StyleVersion::state_texts`]): a run's body moves, so its prompt cannot say that the
//!   subject stays in place. Such a sentence counts for its own states only.
//! - `pin_text_by_generation` gives a generation whose sentence describes a clip the text a
//!   start picture's prompt ends with instead ([`StyleGenerations::pin_text`]).
//! - [`check_ledger_generations`] checks a whole ledger: every line that names a generation
//!   names a registered one whose texts it carries, and no unit-clip start after the first
//!   versioned one lacks a generation.
//!
//! # How it fits
//! `prompts::MediaStyle` holds a [`StyleGenerations`]; `build_action_prompt` and
//! `mode_media::build_mode_prompt` end a prompt with the current generation's sentence (or a
//! given one, for a hand-in made on an older generation), and every Veo negative prompt is the
//! global text of `media/veo_request.ron`, then the generation's terms, then the drawing
//! kind's and the identity's. The ledger's start lines and the provenance origins record the
//! generation id (`style_version`), so a clip is always judged against the text it was asked
//! with, never against today's.
//!
//! # Invariants
//! - A loaded set always has its `current` generation: [`StyleGenerations`] is only built by
//!   [`StyleGenerations::new`] (also behind deserialization), which refuses an unknown
//!   `current`, a blank id, sentence or term list, and a `since` that is not `YYYY-MM-DD`.
//! - Generation ids are opaque data keys: no id is named in Rust (charter §3.3).
//! - A text a ledger line used is never edited; a change of wording is a new generation. The
//!   ledger test over `docs/evidence/veo/ledger.jsonl` fails otherwise.

use crate::ledger::{LedgerEvent, NumberedRecord};
use serde::Deserialize;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::fmt;

/// One registered style generation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StyleVersion {
    /// The date the generation was introduced, `YYYY-MM-DD` (UTC). It orders generations from
    /// newest to oldest for a hand-in that names none.
    pub since: String,
    /// The sentence that ends every prompt composed on this generation.
    pub text: String,
    /// Plain nouns this generation adds, after `", "`, to the global negative prompt of
    /// `media/veo_request.ron`, before the drawing kind's and the identity's terms. `None` adds
    /// nothing.
    #[serde(default)]
    pub negative_terms: Option<String>,
    /// Sentences that clips of these states may carry instead of `text`: an outside
    /// generator's own wording, registered here word for word with the reason beside it. A
    /// prompt this program composes always ends with `text`.
    #[serde(default)]
    pub state_texts: BTreeMap<AnimState, Vec<String>>,
}

/// A generation and its id, as returned by the lookups of [`StyleGenerations`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleRef<'a> {
    /// The generation id (an opaque data key such as `g2`).
    pub id: &'a str,
    /// The generation.
    pub version: &'a StyleVersion,
}

impl<'a> StyleRef<'a> {
    /// The generation's sentence.
    #[must_use]
    pub fn text(&self) -> &'a str {
        &self.version.text
    }

    /// The generation's negative terms, if any.
    #[must_use]
    pub fn negative_terms(&self) -> Option<&'a str> {
        self.version.negative_terms.as_deref()
    }
}

/// The `style:` section as written in `media_style.ron`, before it is checked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGenerations {
    current: String,
    versions: BTreeMap<String, StyleVersion>,
    #[serde(default)]
    pin_text_by_generation: BTreeMap<String, String>,
}

/// The registered style generations and the current one. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawGenerations")]
pub struct StyleGenerations {
    /// Id of the generation new requests use.
    current_id: String,
    /// That generation (also in `versions`), kept apart so that it can never be missing.
    current: StyleVersion,
    /// Every registered generation by id.
    versions: BTreeMap<String, StyleVersion>,
    /// Per generation, the text that ends a start picture's prompt in place of `pin_text` and
    /// the generation's sentence (`pin_text_by_generation`; plan
    /// `2026-12-09-grey-backdrop-ml-matting` D-6): a generation whose sentence describes a clip
    /// (a locked camera, a loop) names the still's own. A generation not listed keeps `pin_text`
    /// and its sentence.
    pin_texts: BTreeMap<String, String>,
}

/// Why a set of style generations is refused ([`StyleGenerations::new`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StyleGenerationsError {
    /// A generation id is blank.
    #[error("style.versions has a blank generation id")]
    BlankId,
    /// A generation's sentence or negative terms are blank.
    #[error("style.versions {id}: {field} is blank")]
    Blank {
        /// The generation.
        id: String,
        /// `text`, `negative_terms` or `state_texts`.
        field: &'static str,
    },
    /// A generation's `since` is not a `YYYY-MM-DD` date.
    #[error("style.versions {id}: since '{since}' is not a YYYY-MM-DD date")]
    BadDate {
        /// The generation.
        id: String,
        /// The text given.
        since: String,
    },
    /// `pin_text_by_generation` names a generation that is not registered, or gives it a blank
    /// text.
    #[error("style.pin_text_by_generation {id}: {reason}")]
    BadPinText {
        /// The generation named.
        id: String,
        /// What is wrong.
        reason: &'static str,
    },
    /// `current` names no registered generation.
    #[error("style.current '{current}' is not a registered generation (registered: {registered})")]
    UnknownCurrent {
        /// The id given.
        current: String,
        /// The registered ids, comma-separated.
        registered: String,
    },
}

impl TryFrom<RawGenerations> for StyleGenerations {
    type Error = StyleGenerationsError;

    fn try_from(raw: RawGenerations) -> Result<Self, Self::Error> {
        Self::new(&raw.current, raw.versions)?.with_pin_texts(raw.pin_text_by_generation)
    }
}

/// Whether `date` is written `YYYY-MM-DD` with a month from 01 to 12 and a day from 01 to 31.
fn is_iso_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let number = |range: std::ops::Range<usize>| {
        bytes[range]
            .iter()
            .fold(0_u32, |value, digit| value * 10 + u32::from(digit - b'0'))
    };
    (1..=12).contains(&number(5..7)) && (1..=31).contains(&number(8..10))
}

impl StyleGenerations {
    /// The generations `versions` with `current` as the one new requests use.
    ///
    /// # Errors
    /// The [`StyleGenerationsError`] of an empty set or a `current` that is not registered, a
    /// blank id, sentence or term list, or a `since` that is not `YYYY-MM-DD`.
    pub fn new(
        current: &str,
        versions: BTreeMap<String, StyleVersion>,
    ) -> Result<Self, StyleGenerationsError> {
        for (id, version) in &versions {
            let blank = |field| StyleGenerationsError::Blank {
                id: id.clone(),
                field,
            };
            if id.trim().is_empty() {
                return Err(StyleGenerationsError::BlankId);
            }
            if version.text.trim().is_empty() {
                return Err(blank("text"));
            }
            if version
                .negative_terms
                .as_deref()
                .is_some_and(|terms| terms.trim().is_empty())
            {
                return Err(blank("negative_terms"));
            }
            if version
                .state_texts
                .values()
                .flatten()
                .any(|text| text.trim().is_empty())
            {
                return Err(blank("state_texts"));
            }
            if !is_iso_date(&version.since) {
                return Err(StyleGenerationsError::BadDate {
                    id: id.clone(),
                    since: version.since.clone(),
                });
            }
        }
        let Some(chosen) = versions.get(current) else {
            return Err(StyleGenerationsError::UnknownCurrent {
                current: current.to_string(),
                registered: versions.keys().cloned().collect::<Vec<_>>().join(", "),
            });
        };
        Ok(Self {
            current_id: current.to_string(),
            current: chosen.clone(),
            versions,
            pin_texts: BTreeMap::new(),
        })
    }

    /// These generations with `pin_texts` as their start pictures' texts
    /// (`pin_text_by_generation`).
    ///
    /// # Errors
    /// [`StyleGenerationsError::BadPinText`] for a generation that is not registered or a blank
    /// text.
    pub fn with_pin_texts(
        mut self,
        pin_texts: BTreeMap<String, String>,
    ) -> Result<Self, StyleGenerationsError> {
        for (id, text) in &pin_texts {
            let bad = |reason| StyleGenerationsError::BadPinText {
                id: id.clone(),
                reason,
            };
            if !self.versions.contains_key(id) {
                return Err(bad("not a registered generation"));
            }
            if text.trim().is_empty() {
                return Err(bad("the text is blank"));
            }
        }
        self.pin_texts = pin_texts;
        Ok(self)
    }

    /// The text that ends a start picture's prompt on generation `id` in place of `pin_text`
    /// and the generation's sentence, if `pin_text_by_generation` names one.
    #[must_use]
    pub fn pin_text(&self, id: &str) -> Option<&str> {
        self.pin_texts.get(id).map(String::as_str)
    }

    /// Every `(generation, text)` of `pin_text_by_generation`, ordered by id.
    pub fn pin_texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pin_texts
            .iter()
            .map(|(id, text)| (id.as_str(), text.as_str()))
    }

    /// The generation new requests use.
    #[must_use]
    pub fn current(&self) -> StyleRef<'_> {
        StyleRef {
            id: &self.current_id,
            version: &self.current,
        }
    }

    /// The registered generation `id`, if any.
    #[must_use]
    pub fn get<'a>(&'a self, id: &'a str) -> Option<StyleRef<'a>> {
        self.versions
            .get_key_value(id)
            .map(|(id, version)| StyleRef { id, version })
    }

    /// Every registered generation, newest first: by `since`, then by id, both descending.
    #[must_use]
    pub fn newest_first(&self) -> Vec<StyleRef<'_>> {
        let mut all: Vec<StyleRef<'_>> = self
            .versions
            .iter()
            .map(|(id, version)| StyleRef { id, version })
            .collect();
        all.sort_by(|a, b| (b.version.since.as_str(), b.id).cmp(&(a.version.since.as_str(), a.id)));
        all
    }

    /// Every registered generation in id order.
    pub fn iter(&self) -> impl Iterator<Item = StyleRef<'_>> {
        self.versions
            .iter()
            .map(|(id, version)| StyleRef { id, version })
    }

    /// Whether the texts of one request for a clip of `state` (`None` for a clip of no one
    /// state, a morph) carry generation `id`: its sentence, or one it registers for `state`
    /// ([`StyleVersion::state_texts`]), is in the prompt
    /// and its negative terms, if any, are in the negative prompt or, for a model that takes
    /// no negative prompt and folds it into the text (Gemini Omni), in the prompt.
    ///
    /// The sentence is looked for anywhere in the prompt, not only at its end, because an Omni
    /// request appends the picture roles and the folded negative prompt after it. Any edit of
    /// a used sentence still fails, since the edited sentence is not in the old prompt.
    ///
    /// # Errors
    /// The [`SentMismatch`] found first.
    pub fn check_sent(
        &self,
        id: &str,
        state: Option<AnimState>,
        prompt: &str,
        negative_prompt: Option<&str>,
    ) -> Result<(), SentMismatch> {
        let generation = self
            .get(id)
            .ok_or_else(|| SentMismatch::Unregistered { id: id.to_string() })?;
        let own = state.and_then(|state| generation.version.state_texts.get(&state));
        let carried = std::iter::once(generation.text())
            .chain(own.into_iter().flatten().map(String::as_str))
            .any(|text| prompt.contains(text));
        if !carried {
            return Err(SentMismatch::TextMissing { id: id.to_string() });
        }
        if let Some(terms) = generation.negative_terms() {
            let in_negative = negative_prompt.is_some_and(|negative| negative.contains(terms));
            if !in_negative && !prompt.contains(terms) {
                return Err(SentMismatch::TermsMissing { id: id.to_string() });
            }
        }
        Ok(())
    }
}

impl StyleGenerations {
    /// Whether the prompt of a start picture (an image request, which sends no negative
    /// prompt) carries generation `id`: its `pin_text_by_generation` text when it has one, else
    /// its sentence.
    ///
    /// # Errors
    /// [`SentMismatch::Unregistered`] or [`SentMismatch::TextMissing`].
    pub fn check_sent_still(&self, id: &str, prompt: &str) -> Result<(), SentMismatch> {
        let generation = self
            .get(id)
            .ok_or_else(|| SentMismatch::Unregistered { id: id.to_string() })?;
        let text = self.pin_text(id).unwrap_or_else(|| generation.text());
        if prompt.contains(text) {
            Ok(())
        } else {
            Err(SentMismatch::TextMissing { id: id.to_string() })
        }
    }
}

/// Why the texts of a request do not carry a generation ([`StyleGenerations::check_sent`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentMismatch {
    /// The generation is not registered.
    Unregistered {
        /// The id named.
        id: String,
    },
    /// The prompt does not contain the generation's sentence.
    TextMissing {
        /// The generation id.
        id: String,
    },
    /// Neither the negative prompt nor the prompt contains the generation's negative terms.
    TermsMissing {
        /// The generation id.
        id: String,
    },
}

impl fmt::Display for SentMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unregistered { id } => {
                write!(f, "style generation '{id}' is not registered in media_style.ron")
            }
            Self::TextMissing { id } => write!(
                f,
                "the prompt does not contain style generation '{id}''s sentence (was a used text edited?)"
            ),
            Self::TermsMissing { id } => write!(
                f,
                "the negative prompt does not contain style generation '{id}''s negative terms (were used terms edited?)"
            ),
        }
    }
}

/// One ledger line that breaks the generation rules ([`check_ledger_generations`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerGenerationProblem {
    /// One-based ledger line.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for LedgerGenerationProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ledger line {}: {}", self.line, self.message)
    }
}

/// The generation a ledger line names, with the texts it sent: `(id, prompt, negative prompt)`.
/// `None` for a line that names none or carries no prompt.
fn named_generation(event: &LedgerEvent) -> Option<(&str, &str, Option<&str>)> {
    match event {
        LedgerEvent::RequestStarted {
            style_version: Some(id),
            prompt,
            parameters,
            ..
        }
        | LedgerEvent::ModeClipRequestStarted {
            style_version: Some(id),
            prompt,
            parameters,
            ..
        } => Some((id, prompt, parameters.negative_prompt.as_deref())),
        LedgerEvent::ImageRequestStarted {
            style_version: Some(id),
            prompt,
            ..
        }
        | LedgerEvent::ExternalStillDownloaded {
            style_version: Some(id),
            prompt,
            ..
        } => Some((id, prompt, None)),
        LedgerEvent::ExternalDownloaded {
            style_version: Some(id),
            prompt,
            negative_prompt,
            ..
        }
        | LedgerEvent::ExternalPinDownloaded {
            style_version: Some(id),
            prompt,
            negative_prompt,
            ..
        } => Some((id, prompt, negative_prompt.as_deref())),
        _ => None,
    }
}

/// The animation state the clip of `event` shows, `None` for a morph or a line of no clip.
fn clip_state(event: &LedgerEvent) -> Option<AnimState> {
    match event {
        LedgerEvent::RequestStarted { state, .. } => Some(*state),
        LedgerEvent::ModeClipRequestStarted { slot, .. }
        | LedgerEvent::ExternalDownloaded { slot, .. } => slot.base_state(),
        _ => None,
    }
}

/// Every problem of `ledger` under `generations` (A1.3, the immutability rule):
/// - a line that names a generation must name a registered one whose sentence is in its prompt
///   and whose negative terms are in its negative prompt (an image request sends no negative
///   prompt, so only its sentence is checked, or the generation's `pin_text_by_generation`
///   text when it has one, [`StyleGenerations::check_sent_still`]);
/// - no `request_started` line after the first one that names a generation may lack one,
///   since every unit-clip request from then on is composed on a generation.
#[must_use]
pub fn check_ledger_generations(
    ledger: &[NumberedRecord],
    generations: &StyleGenerations,
) -> Vec<LedgerGenerationProblem> {
    let mut problems = Vec::new();
    let mut versioned_seen = false;
    for numbered in ledger {
        let event = &numbered.record.event;
        if let Some((id, prompt, negative)) = named_generation(event) {
            let image = matches!(
                event,
                LedgerEvent::ImageRequestStarted { .. }
                    | LedgerEvent::ExternalStillDownloaded { .. }
            );
            let result = if image {
                generations.check_sent_still(id, prompt)
            } else {
                generations.check_sent(id, clip_state(event), prompt, negative)
            };
            if let Err(error) = result {
                problems.push(LedgerGenerationProblem {
                    line: numbered.line,
                    message: error.to_string(),
                });
            }
        }
        if let LedgerEvent::RequestStarted { style_version, .. } = event {
            match style_version {
                Some(_) => versioned_seen = true,
                None if versioned_seen => problems.push(LedgerGenerationProblem {
                    line: numbered.line,
                    message: "a request_started line after the first versioned one names no style generation".to_string(),
                }),
                None => {}
            }
        }
    }
    problems
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn version(since: &str, text: &str, terms: Option<&str>) -> StyleVersion {
        StyleVersion {
            since: since.to_string(),
            text: text.to_string(),
            negative_terms: terms.map(str::to_string),
            state_texts: BTreeMap::new(),
        }
    }

    fn two() -> StyleGenerations {
        let versions = BTreeMap::from([
            (
                "a".to_string(),
                version("2026-11-30", "Old sentence.", None),
            ),
            (
                "b".to_string(),
                version("2026-12-03", "New sentence.", Some("floor, shadow")),
            ),
        ]);
        StyleGenerations::new("b", versions).expect("valid")
    }

    #[test]
    fn the_current_generation_is_always_registered() {
        let generations = two();
        assert_eq!(generations.current().id, "b");
        assert_eq!(generations.current().text(), "New sentence.");
        let versions = BTreeMap::from([("a".to_string(), version("2026-11-30", "x", None))]);
        let error = StyleGenerations::new("z", versions).expect_err("unknown current");
        assert!(
            error
                .to_string()
                .contains("'z' is not a registered generation"),
            "{error}"
        );
        assert!(StyleGenerations::new("a", BTreeMap::new()).is_err());
    }

    #[test]
    fn blank_texts_and_bad_dates_are_refused() {
        let blank = BTreeMap::from([("a".to_string(), version("2026-11-30", " ", None))]);
        assert!(StyleGenerations::new("a", blank).is_err());
        let terms = BTreeMap::from([("a".to_string(), version("2026-11-30", "x", Some(" ")))]);
        assert!(StyleGenerations::new("a", terms).is_err());
        for date in [
            "2026-13-01",
            "2026-1-01",
            "yesterday",
            "2026-12-00",
            "20261203xx",
        ] {
            let dated = BTreeMap::from([("a".to_string(), version(date, "x", None))]);
            assert!(StyleGenerations::new("a", dated).is_err(), "{date}");
        }
    }

    #[test]
    fn generations_are_listed_newest_first_by_date_then_id() {
        let versions = BTreeMap::from([
            ("g1".to_string(), version("2026-11-30", "one", None)),
            ("g10".to_string(), version("2026-12-10", "ten", None)),
            ("g2".to_string(), version("2026-12-03", "two", None)),
            ("g2b".to_string(), version("2026-12-03", "two b", None)),
        ]);
        let generations = StyleGenerations::new("g1", versions).expect("valid");
        let order: Vec<&str> = generations.newest_first().iter().map(|g| g.id).collect();
        assert_eq!(order, ["g10", "g2b", "g2", "g1"]);
    }

    #[test]
    fn sent_texts_must_carry_the_sentence_and_the_terms() {
        let generations = two();
        assert_eq!(
            generations.check_sent(
                "b",
                None,
                "A beetle. New sentence.",
                Some("text, floor, shadow")
            ),
            Ok(())
        );
        assert_eq!(
            generations.check_sent("b", None, "A beetle. New  sentence.", Some("floor, shadow")),
            Err(SentMismatch::TextMissing { id: "b".into() })
        );
        assert_eq!(
            generations.check_sent("b", None, "A beetle. New sentence.", Some("floor")),
            Err(SentMismatch::TermsMissing { id: "b".into() })
        );
        // Omni folds the negative prompt into the text.
        assert_eq!(
            generations.check_sent(
                "b",
                None,
                "A beetle. New sentence.\n\nKeep all of these out of the video: floor, shadow.",
                None
            ),
            Ok(())
        );
        assert_eq!(
            generations.check_sent("a", None, "Old sentence.", None),
            Ok(())
        );
        assert_eq!(
            generations.check_sent("c", None, "Old sentence.", None),
            Err(SentMismatch::Unregistered { id: "c".into() })
        );
    }

    #[test]
    fn a_state_sentence_counts_for_clips_of_its_own_state_only() {
        let text = r#"(current: "b", versions: {"b": (since: "2026-12-03", text: "It stays.", state_texts: {Walk: ["It bounces."]})})"#;
        let generations: StyleGenerations = ron::from_str(text).expect("parses");
        let sent = |state, prompt| generations.check_sent("b", state, prompt, None);
        assert_eq!(sent(Some(AnimState::Walk), "A run. It bounces."), Ok(()));
        assert_eq!(sent(Some(AnimState::Walk), "A run. It stays."), Ok(()));
        for (state, prompt) in [
            (Some(AnimState::Idle), "A run. It bounces."),
            (None, "A run. It bounces."),
            (Some(AnimState::Walk), "A run. It hops."),
        ] {
            assert_eq!(
                sent(state, prompt),
                Err(SentMismatch::TextMissing { id: "b".into() }),
                "{state:?} {prompt}"
            );
        }
        let blank = r#"(current: "b", versions: {"b": (since: "2026-12-03", text: "x", state_texts: {Walk: [" "]})})"#;
        assert!(ron::from_str::<StyleGenerations>(blank).is_err());
    }

    #[test]
    fn the_style_section_deserializes_and_is_checked_on_load() {
        let text = r#"(current: "b", versions: {"b": (since: "2026-12-03", text: "x", negative_terms: Some("y"))})"#;
        let generations: StyleGenerations = ron::from_str(text).expect("parses");
        assert_eq!(generations.current().negative_terms(), Some("y"));
        let unknown = r#"(current: "c", versions: {"b": (since: "2026-12-03", text: "x")})"#;
        let error = ron::from_str::<StyleGenerations>(unknown).expect_err("unknown current");
        assert!(error.to_string().contains("not a registered generation"));
        let pinned = r#"(current: "b", versions: {"b": (since: "2026-12-03", text: "x")}, pin_text_by_generation: {"b": "A still."})"#;
        let generations: StyleGenerations = ron::from_str(pinned).expect("parses");
        assert_eq!(generations.pin_text("b"), Some("A still."));
        let stray = r#"(current: "b", versions: {"b": (since: "2026-12-03", text: "x")}, pin_text_by_generation: {"c": "A still."})"#;
        let error = ron::from_str::<StyleGenerations>(stray).expect_err("unregistered");
        assert!(
            error.to_string().contains("pin_text_by_generation c"),
            "{error}"
        );
    }

    #[test]
    fn a_still_carries_its_generations_pin_text_or_else_its_sentence() {
        let generations = two()
            .with_pin_texts(BTreeMap::from([(
                "b".to_string(),
                "A still picture.".to_string(),
            )]))
            .expect("registered");
        assert_eq!(generations.pin_text("a"), None);
        assert_eq!(
            generations.check_sent_still("b", "A beetle. A still picture."),
            Ok(())
        );
        // The clip's sentence does not stand in for the still's text, and no negative terms
        // are asked of a still.
        assert_eq!(
            generations.check_sent_still("b", "A beetle. New sentence."),
            Err(SentMismatch::TextMissing { id: "b".into() })
        );
        assert_eq!(
            generations.check_sent_still("a", "A beetle. Old sentence."),
            Ok(())
        );
        assert_eq!(
            generations.check_sent_still("z", "A beetle."),
            Err(SentMismatch::Unregistered { id: "z".into() })
        );
        assert!(two()
            .with_pin_texts(BTreeMap::from([("b".to_string(), " ".to_string())]))
            .is_err());
    }

    #[test]
    fn an_image_line_is_checked_against_its_generations_pin_text() {
        use crate::ledger::{ApiMode, ImageRequestKind, LedgerRecord};
        let generations = two()
            .with_pin_texts(BTreeMap::from([(
                "b".to_string(),
                "A still picture.".to_string(),
            )]))
            .expect("registered");
        let line = |prompt: &str| NumberedRecord {
            line: 1,
            record: LedgerRecord {
                time_utc: "2026-12-14T00:00:00Z".to_string(),
                unix_seconds: 0,
                run_id: "run".to_string(),
                event: LedgerEvent::ImageRequestStarted {
                    request_id: "run/1".to_string(),
                    set: "unit_pin".to_string(),
                    element: "beetle".to_string(),
                    mode: ApiMode::GeminiApi,
                    kind: ImageRequestKind::UnitPin,
                    model: "model".to_string(),
                    prompt: prompt.to_string(),
                    prompt_sha256: "0".repeat(64),
                    source_sha256: None,
                    seed: None,
                    style_version: Some("b".to_string()),
                    generation_config: None,
                },
            },
        };
        assert_eq!(
            check_ledger_generations(&[line("A beetle. A still picture.")], &generations),
            Vec::new()
        );
        assert_eq!(
            check_ledger_generations(&[line("A beetle. New sentence.")], &generations).len(),
            1
        );
    }
}
