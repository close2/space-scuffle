//! Behavioural tests of the Veo ledger through its public API (plan
//! `2026-11-04-phase-8-5-veo-media.md`, D-3 and D-4).
//!
//! # Responsibility
//! Proves that the ledger round-trips every event in order, that its history decides resume,
//! review and regeneration correctly, that the rolling budget excludes quota refusals and old
//! lines, and that a damaged ledger is refused with its line number. It also proves that the
//! committed ledger carries every style generation it names (plan `2026-12-03-swarm-media`
//! A1.3): a text a ledger line used cannot be edited without this test failing, and that a
//! hand-in line keeps its bytes: a v1 line writes no `generator` and no `media`, a v2 line
//! (plan `2026-12-09-grey-backdrop-ml-matting` WP-H1) round-trips both.
//!
//! The outside paid starts (`external_paid_start`, `record-external-spend`, module
//! `external_spend`) are proved here too: each start of a spend log becomes one line that the
//! budget counts at its model's price, a second run records nothing, and a log that disagrees
//! with the budget or the ledger writes nothing.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use asset_baker::budget::BudgetConfig;
use asset_baker::external_spend::{
    record_external_spend, ExternalSpendError, ExternalSpendReport, ExternalSpendRequest,
};
use asset_baker::ledger::{
    format_utc, new_run_id, read_ledger, ApiMode, ClipGenerator, ImageRequestKind, Ledger,
    LedgerError, LedgerEvent, LedgerHistory, MediaHandin, OperationOutcome,
};
use asset_baker::manifest::{Morph, SliceKey};
use asset_baker::VeoParameters;
use sim_types::enums::AnimState;

const SLUG: &str = "fixture_identity";

fn started(request_id: &str, state: AnimState) -> LedgerEvent {
    LedgerEvent::RequestStarted {
        request_id: request_id.to_string(),
        slug: SLUG.to_string(),
        state,
        model: "fixture-model".to_string(),
        mode: ApiMode::GeminiApi,
        prompt_sha256: "0".repeat(64),
        prompt: "a prompt".to_string(),
        keyframe_sha256: None,
        last_frame_sha256: None,
        style_version: None,
        parameters: VeoParameters::default(),
    }
}

fn named(request_id: &str, state: AnimState, operation: &str) -> LedgerEvent {
    LedgerEvent::OperationNamed {
        request_id: request_id.to_string(),
        slug: SLUG.to_string(),
        state,
        model: "fixture-model".to_string(),
        operation: operation.to_string(),
    }
}

fn done(state: AnimState, operation: &str, outcome: OperationOutcome) -> LedgerEvent {
    LedgerEvent::OperationDone {
        slug: SLUG.to_string(),
        state,
        operation: operation.to_string(),
        outcome,
    }
}

fn downloaded(state: AnimState, operation: &str, sha: &str, path: &str) -> LedgerEvent {
    LedgerEvent::Downloaded {
        slug: SLUG.to_string(),
        state,
        operation: operation.to_string(),
        bytes: 10,
        sha256: sha.to_string(),
        duration_seconds: 4.0,
        frames: 96,
        width: 1280,
        height: 720,
        path: path.to_string(),
    }
}

/// Writes `events` to a fresh ledger and returns the directory holding it.
fn ledger_with(events: Vec<LedgerEvent>) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("ledger.jsonl");
    let mut ledger = Ledger::open(&path, new_run_id()).expect("open");
    for event in events {
        ledger.append(event).expect("append");
    }
    (dir, path)
}

#[test]
fn every_event_round_trips_in_order() {
    let events = vec![
        started("r/1", AnimState::Idle),
        named("r/1", AnimState::Idle, "operations/a"),
        done(
            AnimState::Idle,
            "operations/a",
            OperationOutcome::VideoInline,
        ),
        downloaded(AnimState::Idle, "operations/a", "aa", "/clips/a.mp4"),
        LedgerEvent::QuotaRefused {
            request_id: "r/2".to_string(),
            slug: SLUG.to_string(),
            state: AnimState::Walk,
            http_status: 429,
            status: Some("RESOURCE_EXHAUSTED".to_string()),
            reason: None,
        },
        LedgerEvent::StartFailed {
            request_id: "r/3".to_string(),
            slug: SLUG.to_string(),
            state: AnimState::Cast,
            error: "HTTP 500".to_string(),
        },
        LedgerEvent::RejectedInReview {
            slug: SLUG.to_string(),
            state: AnimState::Idle,
            sha256: "aa".to_string(),
            reason: "morphs into another object".to_string(),
        },
    ];
    let (_dir, path) = ledger_with(events.clone());

    let records = read_ledger(&path).expect("read");

    let read: Vec<LedgerEvent> = records.iter().map(|r| r.event.clone()).collect();
    assert_eq!(read, events);
    assert!(records.iter().all(|r| r.time_utc.ends_with('Z')));
    let text = std::fs::read_to_string(&path).expect("text");
    assert_eq!(text.lines().count(), 7, "one line per event");
    assert!(text.contains(r#""state":"idle""#), "{text}");
}

#[test]
fn a_last_frame_hash_is_written_only_when_an_end_frame_was_sent() {
    let pinned = LedgerEvent::RequestStarted {
        request_id: "r/1".to_string(),
        slug: SLUG.to_string(),
        state: AnimState::Idle,
        model: "fixture-model".to_string(),
        mode: ApiMode::VertexExpress,
        prompt_sha256: "0".repeat(64),
        prompt: "a prompt".to_string(),
        keyframe_sha256: Some("a".repeat(64)),
        last_frame_sha256: Some("a".repeat(64)),
        style_version: None,
        parameters: VeoParameters::default(),
    };
    let (_dir, path) = ledger_with(vec![pinned.clone(), started("r/2", AnimState::Attack)]);

    let records = read_ledger(&path).expect("read");

    assert_eq!(records[0].event, pinned);
    let text = std::fs::read_to_string(&path).expect("text");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains(&format!(r#""last_frame_sha256":"{}""#, "a".repeat(64))));
    assert!(
        !lines[1].contains("last_frame_sha256"),
        "an absent end frame writes no field: {}",
        lines[1]
    );
}

#[test]
fn a_seed_and_a_per_clip_negative_text_round_trip_and_an_absent_seed_writes_no_field() {
    // Plan `2026-11-04-veo-structure-action-text.md`, D-2 and D-3: the ledger records the
    // parameters each request sent, so a seeded attempt can be told from an unseeded one.
    let seeded = VeoParameters {
        seed: Some(4_294_967_295),
        negative_prompt: Some("text, watermark, breathing motion".to_string()),
        ..VeoParameters::default()
    };
    let started_with = |parameters: VeoParameters| LedgerEvent::RequestStarted {
        request_id: "r1".to_string(),
        slug: SLUG.to_string(),
        state: AnimState::Idle,
        model: "fixture-model".to_string(),
        mode: ApiMode::VertexExpress,
        prompt_sha256: "0".repeat(64),
        prompt: "a prompt".to_string(),
        keyframe_sha256: None,
        last_frame_sha256: None,
        style_version: None,
        parameters,
    };
    let (_dir, path) = ledger_with(vec![
        started_with(seeded.clone()),
        started_with(VeoParameters::default()),
    ]);
    let text = std::fs::read_to_string(&path).expect("ledger");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains("\"seed\":4294967295"), "{}", lines[0]);
    assert!(!lines[1].contains("seed"), "{}", lines[1]);
    let records = read_ledger(&path).expect("parses");
    let parameters: Vec<&VeoParameters> = records
        .iter()
        .filter_map(|record| match &record.event {
            LedgerEvent::RequestStarted { parameters, .. } => Some(parameters),
            _ => None,
        })
        .collect();
    assert_eq!(parameters, [&seeded, &VeoParameters::default()]);
}

#[test]
fn every_committed_ledger_line_still_parses_and_round_trips_unchanged() {
    // The first 25 lines predate `lastFrame` (seamless-loops plan WP1); the pilot of WP4 and
    // later runs send the pin as both the start and the end picture (plan D-2).
    const LINES_BEFORE_LAST_FRAME: usize = 25;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/evidence/veo/ledger.jsonl");
    let text = std::fs::read_to_string(&path).expect("committed ledger");
    let records = read_ledger(&path).expect("every committed line parses");
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(records.len(), lines.len());
    assert_ne!(records.len(), 0, "the committed ledger has lines");
    for (index, (record, line)) in records.iter().zip(lines).enumerate() {
        if let LedgerEvent::RequestStarted {
            keyframe_sha256,
            last_frame_sha256,
            ..
        } = &record.event
        {
            if index < LINES_BEFORE_LAST_FRAME {
                assert_eq!(
                    *last_frame_sha256,
                    None,
                    "line {}: no request before the pin sent an end frame",
                    index + 1
                );
            } else if last_frame_sha256.is_some() {
                assert_eq!(
                    last_frame_sha256,
                    keyframe_sha256,
                    "line {}: an end frame is the start picture (the pin)",
                    index + 1
                );
            }
        }
        let original: serde_json::Value = serde_json::from_str(line).expect("JSON");
        let written = serde_json::to_value(record).expect("encode");
        assert_eq!(
            written, original,
            "a committed line must keep its exact record"
        );
    }
}

#[test]
fn history_decides_resume_review_and_regeneration() {
    let (_dir, path) = ledger_with(vec![
        // Idle: named, never finished: resumable.
        started("r/1", AnimState::Idle),
        named("r/1", AnimState::Idle, "operations/idle"),
        // Walk: downloaded: awaiting review.
        started("r/2", AnimState::Walk),
        named("r/2", AnimState::Walk, "operations/walk"),
        done(
            AnimState::Walk,
            "operations/walk",
            OperationOutcome::VideoInline,
        ),
        downloaded(AnimState::Walk, "operations/walk", "bb", "/clips/walk.mp4"),
        // Attack: failed with code 13.
        started("r/3", AnimState::Attack),
        named("r/3", AnimState::Attack, "operations/attack"),
        done(
            AnimState::Attack,
            "operations/attack",
            OperationOutcome::Failed {
                code: Some(13),
                message: "internal".to_string(),
            },
        ),
    ]);

    let history = LedgerHistory::load(&path).expect("history");

    let idle = history.clip(SLUG, AnimState::Idle).expect("idle");
    assert_eq!(
        idle.pending.as_ref().map(|p| p.operation.as_str()),
        Some("operations/idle")
    );
    let walk = history.clip(SLUG, AnimState::Walk).expect("walk");
    assert_eq!(walk.pending, None);
    assert_eq!(
        walk.downloaded.as_ref().map(|d| d.sha256.as_str()),
        Some("bb")
    );
    let attack = history.clip(SLUG, AnimState::Attack).expect("attack");
    assert_eq!(attack.unusable_results, 1);
    assert_eq!(attack.pending, None);
    assert!(history.knows_failure("failed:13"));
    assert!(!history.knows_failure("failed:none"));
    assert_eq!(history.clip(SLUG, AnimState::Cast), None);
}

#[test]
fn a_rejection_clears_the_download_and_counts_as_unusable() {
    let (_dir, path) = ledger_with(vec![
        started("r/1", AnimState::Idle),
        named("r/1", AnimState::Idle, "operations/a"),
        done(
            AnimState::Idle,
            "operations/a",
            OperationOutcome::VideoInline,
        ),
        downloaded(AnimState::Idle, "operations/a", "aa", "/clips/a.mp4"),
        LedgerEvent::RejectedInReview {
            slug: SLUG.to_string(),
            state: AnimState::Idle,
            sha256: "aa".to_string(),
            reason: "text in frame".to_string(),
        },
    ]);

    let history = LedgerHistory::load(&path).expect("history");

    let idle = history.clip(SLUG, AnimState::Idle).expect("idle");
    assert_eq!(idle.downloaded, None);
    assert_eq!(idle.unusable_results, 1);
    assert!(idle.rejected_sha256.contains("aa"));
}

fn rejection(sha: &str) -> LedgerEvent {
    LedgerEvent::RejectedInReview {
        slug: SLUG.to_string(),
        state: AnimState::Idle,
        sha256: sha.to_string(),
        reason: "R-4 KeyInUnit: key pockets between the legs".to_string(),
    }
}

fn withdrawal(sha: &str) -> LedgerEvent {
    LedgerEvent::RejectionWithdrawn {
        slug: SLUG.to_string(),
        state: AnimState::Idle,
        sha256: sha.to_string(),
        reason: "the corrected matte keys the same bytes".to_string(),
    }
}

/// Plan `2026-12-03-swarm-media` A2.2 item 1, mirroring the mode clips' test: a
/// `rejection_withdrawn` line restores exactly the withdrawn bytes, undoes one rejection's
/// count, awaits no review, costs nothing, is idempotent, and a later rejection of the same
/// bytes applies again.
#[test]
fn a_withdrawn_rejection_restores_the_clip_and_costs_nothing() {
    let mut events = vec![
        started("r/1", AnimState::Idle),
        downloaded(AnimState::Idle, "operations/a", "aa", "/clips/a.mp4"),
        rejection("aa"),
        started("r/2", AnimState::Idle),
        downloaded(AnimState::Idle, "operations/b", "bb", "/clips/b.mp4"),
        rejection("bb"),
    ];
    let (_before_dir, before_path) = ledger_with(events.clone());
    let before = LedgerHistory::load(&before_path).expect("history");
    events.push(withdrawal("aa"));
    let (_dir, path) = ledger_with(events.clone());
    let text = std::fs::read_to_string(&path).expect("text");
    let last = text.lines().last().expect("a line");
    assert!(last.contains(r#""event":"rejection_withdrawn""#), "{last}");
    assert!(last.contains(r#""state":"idle""#), "{last}");
    let read: Vec<LedgerEvent> = read_ledger(&path)
        .expect("read")
        .into_iter()
        .map(|r| r.event)
        .collect();
    assert_eq!(read, events, "the line round-trips");

    let after = LedgerHistory::load(&path).expect("history");
    let idle = after.clip(SLUG, AnimState::Idle).expect("idle");
    assert!(!idle.rejected_sha256.contains("aa"), "withdrawn");
    assert!(
        idle.rejected_sha256.contains("bb"),
        "the other rejection stands"
    );
    assert_eq!(idle.paid_attempts, 2);
    assert_eq!(idle.unusable_results, 1);
    assert_eq!(idle.downloaded, None, "a withdrawal awaits no review");
    assert_eq!(
        after.paid_start_models().count(),
        before.paid_start_models().count(),
        "a withdrawal is not a paid start"
    );

    events.push(withdrawal("aa"));
    let (_twice_dir, twice_path) = ledger_with(events.clone());
    let twice = LedgerHistory::load(&twice_path).expect("history");
    assert_eq!(twice.clip(SLUG, AnimState::Idle), Some(idle), "idempotent");
    events.push(rejection("aa"));
    let (_again_dir, again_path) = ledger_with(events);
    let again = LedgerHistory::load(&again_path).expect("history");
    assert!(
        again
            .clip(SLUG, AnimState::Idle)
            .expect("idle")
            .rejected_sha256
            .contains("aa"),
        "a later rejection applies again"
    );
}

#[test]
fn only_paid_starts_are_listed_with_their_model() {
    let (_dir, path) = ledger_with(vec![
        started("r/1", AnimState::Idle),
        started("r/2", AnimState::Walk),
        LedgerEvent::QuotaRefused {
            request_id: "r/2".to_string(),
            slug: SLUG.to_string(),
            state: AnimState::Walk,
            http_status: 429,
            status: None,
            reason: None,
        },
    ]);
    let history = LedgerHistory::load(&path).expect("history");

    assert_eq!(
        history.paid_start_models().collect::<Vec<_>>(),
        ["fixture-model"],
        "a quota refusal costs nothing"
    );
    assert_eq!(
        history
            .clip(SLUG, AnimState::Walk)
            .expect("walk")
            .paid_attempts,
        0
    );
}

#[test]
fn a_missing_ledger_is_empty_and_a_damaged_one_names_its_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("absent.jsonl");
    assert_eq!(read_ledger(&missing).expect("empty").len(), 0);

    let (_keep, path) = ledger_with(vec![started("r/1", AnimState::Idle)]);
    let mut text = std::fs::read_to_string(&path).expect("text");
    text.push_str("\n{\"event\":\"request_started\"}\n");
    std::fs::write(&path, text).expect("write");

    match read_ledger(&path) {
        Err(LedgerError::Malformed { line, .. }) => assert_eq!(line, 3),
        other => panic!("expected a malformed line, got {other:?}"),
    }
}

#[test]
fn run_ids_and_times_are_utc() {
    assert_eq!(format_utc(86_399), "1970-01-01T23:59:59Z");
    let id = new_run_id();
    assert!(id.contains('Z'), "{id}");
    assert!(id.ends_with(&format!("-{}", std::process::id())), "{id}");
}

/// The lines of one image-model request (plan `2026-11-09-effect-visualization.md` §6.6).
fn image_started(request_id: &str, model: &str, kind: ImageRequestKind) -> LedgerEvent {
    LedgerEvent::ImageRequestStarted {
        request_id: request_id.to_string(),
        set: "fx_test".to_string(),
        element: "smoke_puff".to_string(),
        model: model.to_string(),
        mode: ApiMode::VertexExpress,
        kind,
        prompt_sha256: "c".repeat(64),
        prompt: "an isolated smoke puff".to_string(),
        source_sha256: matches!(kind, ImageRequestKind::OnWhiteEdit).then(|| "d".repeat(64)),
        seed: None,
        style_version: None,
        generation_config: None,
    }
}

#[test]
fn image_lines_round_trip_and_count_as_paid_starts_unless_refused_for_quota() {
    let events = vec![
        started("r/1", AnimState::Idle),
        image_started("r/2", "image-model", ImageRequestKind::OnBlack),
        LedgerEvent::ImageDownloaded {
            request_id: "r/2".to_string(),
            set: "fx_test".to_string(),
            element: "smoke_puff".to_string(),
            model: "image-model".to_string(),
            bytes: 10,
            sha256: "e".repeat(64),
            width: 1024,
            height: 1024,
            mime_type: "image/png".to_string(),
            path: "/images/a.png".to_string(),
        },
        image_started("r/3", "image-model", ImageRequestKind::OnWhiteEdit),
        LedgerEvent::ImageRequestFailed {
            request_id: "r/3".to_string(),
            set: "fx_test".to_string(),
            element: "smoke_puff".to_string(),
            error: "HTTP 500".to_string(),
        },
        image_started("r/4", "image-model", ImageRequestKind::OnBlack),
        LedgerEvent::ImageQuotaRefused {
            request_id: "r/4".to_string(),
            set: "fx_test".to_string(),
            element: "smoke_puff".to_string(),
            http_status: 429,
            status: Some("RESOURCE_EXHAUSTED".to_string()),
            reason: None,
        },
    ];
    let (_dir, path) = ledger_with(events.clone());
    let read: Vec<LedgerEvent> = read_ledger(&path)
        .expect("read")
        .into_iter()
        .map(|r| r.event)
        .collect();
    assert_eq!(read, events);
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(
        text.contains(r#""event":"image_request_started""#),
        "{text}"
    );
    assert!(text.contains(r#""kind":"on_white_edit""#), "{text}");
    assert_eq!(
        text.matches("source_sha256").count(),
        1,
        "only an edit names its source"
    );

    let history = LedgerHistory::load(&path).expect("history");
    assert_eq!(
        history.paid_start_models().collect::<Vec<_>>(),
        ["fixture-model", "image-model", "image-model"],
        "a failed image request may have been billed; a quota refusal is free"
    );
    assert!(events[1].clip().is_none());
    assert_eq!(events[0].clip(), Some((SLUG, AnimState::Idle)));
}

// --- Style generations (plan 2026-12-03-swarm-media A1.3) ------------------------------------

/// The shipped media style.
fn shipped_style() -> asset_baker::MediaStyle {
    asset_baker::MediaStyle::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
    )
    .expect("the shipped style loads")
}

/// A unit-clip start line naming `style_version`, with `prompt` and `negative`.
fn started_on(
    request_id: &str,
    style_version: Option<&str>,
    prompt: &str,
    negative: Option<&str>,
) -> LedgerEvent {
    LedgerEvent::RequestStarted {
        request_id: request_id.to_string(),
        slug: SLUG.to_string(),
        state: AnimState::Idle,
        model: "fixture-model".to_string(),
        mode: ApiMode::VertexExpress,
        prompt_sha256: asset_baker::ledger::sha256_hex(prompt.as_bytes()),
        prompt: prompt.to_string(),
        keyframe_sha256: None,
        last_frame_sha256: None,
        style_version: style_version.map(str::to_string),
        parameters: VeoParameters {
            negative_prompt: negative.map(str::to_string),
            ..VeoParameters::default()
        },
    }
}

#[test]
fn the_committed_ledger_carries_every_style_generation_it_names() {
    // Editing a text a ledger line used fails here: a change of wording is a new generation.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/evidence/veo/ledger.jsonl");
    let ledger = asset_baker::ledger::read_ledger_numbered(&path).expect("the committed ledger");
    let style = shipped_style();
    let problems = asset_baker::style_generations::check_ledger_generations(&ledger, &style.style);
    assert!(problems.is_empty(), "{problems:#?}");
    // The unit-clip requests made on the key backdrop before generations were recorded end on
    // a registered generation's sentence, so that sentence was never edited either.
    let [r, g, b] = style.matte.key.srgb;
    let key = format!("#{r:02X}{g:02X}{b:02X}");
    let mut on_the_key = 0;
    for numbered in &ledger {
        if let LedgerEvent::RequestStarted {
            prompt,
            style_version: None,
            ..
        } = &numbered.record.event
        {
            if prompt.contains(&key) {
                on_the_key += 1;
                assert!(
                    style
                        .style
                        .iter()
                        .any(|generation| prompt.ends_with(generation.text())),
                    "ledger line {} ends on no registered generation",
                    numbered.line
                );
            }
        }
    }
    assert!(
        on_the_key > 0,
        "the ledger holds requests on the key backdrop"
    );
}

#[test]
fn a_ledger_line_that_breaks_its_style_generation_is_named() {
    let style = shipped_style();
    let current = style.style.current();
    let terms = current.negative_terms();
    let good = format!("A beetle. Its action. {}", current.text());
    let edited = format!("A beetle. Its action. {} Edited.", &current.text()[1..]);
    let (_dir, path) = ledger_with(vec![
        started("r/0", AnimState::Idle),
        started_on("r/1", Some(current.id), &good, terms),
        started_on("r/2", Some(current.id), &edited, terms),
        started_on("r/3", Some("no-such-generation"), &good, terms),
        started("r/4", AnimState::Idle),
    ]);
    let ledger = asset_baker::ledger::read_ledger_numbered(&path).expect("read");
    let problems = asset_baker::style_generations::check_ledger_generations(&ledger, &style.style);
    let lines: Vec<usize> = problems.iter().map(|problem| problem.line).collect();
    // The unversioned line before the first versioned one is fine; the edited text, the
    // unregistered generation and the unversioned start after them are not.
    assert_eq!(lines, [3, 4, 5], "{problems:#?}");
    assert!(
        problems[0].message.contains("sentence"),
        "{}",
        problems[0].message
    );
    assert!(
        problems[1].message.contains("not registered"),
        "{}",
        problems[1].message
    );
    assert!(problems[2].message.contains("names no style generation"));
}

#[test]
fn a_style_version_and_a_seed_are_written_only_when_present() {
    let (_dir, path) = ledger_with(vec![
        started_on("r/1", Some("g-test"), "p", None),
        started_on("r/2", None, "p", None),
        image_started("r/3", "image-model", ImageRequestKind::OnBlack),
    ]);
    let text = std::fs::read_to_string(&path).expect("text");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].contains(r#""style_version":"g-test""#),
        "{}",
        lines[0]
    );
    assert!(!lines[1].contains("style_version"), "{}", lines[1]);
    assert!(!lines[2].contains("style_version") && !lines[2].contains("\"seed\""));
    let records = read_ledger(&path).expect("read");
    assert_eq!(
        records[0].event,
        started_on("r/1", Some("g-test"), "p", None)
    );
}

/// An `external_downloaded` line of `generator`, with `media` when given.
fn external(generator: ClipGenerator, media: Option<MediaHandin>) -> LedgerEvent {
    LedgerEvent::ExternalDownloaded {
        slug: SLUG.to_string(),
        slot: SliceKey::Action(AnimState::Idle),
        model: "fixture-model".to_string(),
        prompt: "a prompt".to_string(),
        prompt_sha256: "0".repeat(64),
        negative_prompt: None,
        prompt_variant: None,
        seed: None,
        operation: None,
        attempt_id: "fixture_identity_idle".to_string(),
        generator_environment: "Fixture Studio".to_string(),
        generator_agent: "a test".to_string(),
        generated_utc: "unrecorded".to_string(),
        request_id: None,
        keyframe_sha256: Some("1".repeat(64)),
        last_frame_sha256: Some("1".repeat(64)),
        style_version: Some("g".to_string()),
        handin: "raw/videos_g/log.md".to_string(),
        handin_sha256: "2".repeat(64),
        cost_usd_cents: 0,
        bytes: 10,
        sha256: "3".repeat(64),
        duration_seconds: 4.0,
        frames: 96,
        width: 1280,
        height: 720,
        path: "raw/videos_g/fixture_identity_idle.mp4".to_string(),
        generator,
        media,
    }
}

#[test]
fn a_veo_handin_line_writes_no_generator_and_a_media_handin_line_round_trips_it() {
    let media = MediaHandin {
        clip: "raw/videos_g/fixture_identity_idle.mp4".to_string(),
        keyframe: Some("raw/keyframes_g/fixture_identity_idle.png".to_string()),
        keyframe_size: Some((2720, 1530)),
        prompts: "prompts/clips_g.json".to_string(),
        prompts_sha256: "4".repeat(64),
        log_entry:
            "fixture_identity_idle.mp4 | M (G) | grey/fixture_identity_idle.png start+end | 1s | n"
                .to_string(),
        end_keyframe: None,
    };
    let v1 = external(ClipGenerator::Veo, None);
    let v2 = external(ClipGenerator::Other, Some(media));
    let (_dir, path) = ledger_with(vec![v1.clone(), v2.clone()]);
    let text = std::fs::read_to_string(&path).expect("ledger text");
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines[0].contains("\"generator\""), "{}", lines[0]);
    assert!(!lines[0].contains("\"media\""), "{}", lines[0]);
    assert!(lines[1].contains("\"generator\":\"other\""), "{}", lines[1]);
    assert!(
        lines[1].contains("\"keyframe_size\":[2720,1530]"),
        "{}",
        lines[1]
    );
    let records = read_ledger(&path).expect("read");
    // The v1 line, written without `generator`, as every line before the field existed was,
    // reads back as a Veo hand-in.
    assert_eq!(records[0].event, v1);
    assert_eq!(records[1].event, v2);
}

const SPEND_HEADER: &str = "| time (UTC) | stem | model | interaction id | outcome | cents | running total (cents) |\n|---|---|---|---|---|---|---|\n";

/// A budget pricing `fixture-model` at 45 cents, the price the fixture spend logs charge.
fn spend_budget() -> BudgetConfig {
    BudgetConfig {
        total_budget_usd_cents: 23_000,
        price_per_generation_usd_cents: [("fixture-model".to_string(), 45)].into_iter().collect(),
    }
}

/// Writes `rows` as the spend log `raw/api_spend.md` of a fixture checkout.
fn spend_checkout(rows: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("raw")).expect("raw dir");
    std::fs::write(
        dir.path().join("raw/api_spend.md"),
        format!("# Spend\n\n{SPEND_HEADER}{rows}"),
    )
    .expect("spend log");
    dir
}

/// Records the fixture checkout's spend log into the ledger at `ledger_path`.
fn record_spend(
    checkout: &std::path::Path,
    ledger_path: &std::path::Path,
    budget: &BudgetConfig,
) -> Result<ExternalSpendReport, ExternalSpendError> {
    let records = read_ledger(ledger_path).expect("read ledger");
    let mut ledger = Ledger::open(ledger_path, new_run_id()).expect("open");
    let request = ExternalSpendRequest {
        checkout,
        spend_log: std::path::Path::new("raw/api_spend.md"),
        driver: "flow/omni_api.py",
        agent: "fixture agent",
    };
    record_external_spend(budget, &records, &mut ledger, &request)
}

const TWO_STARTS: &str = "| 2026-12-17T14:37:49Z | a_idle | fixture-model | ID1 | started | 45 | 45 |\n\
| 2026-12-17T14:38:38Z | a_idle | fixture-model | ID1 | completed, downloaded (96 frames) | 0 | 45 |\n\
| 2026-12-17T15:44:20Z | b-burrowed_leave | fixture-model | ID2 | started | 45 | 90 |\n\
| 2026-12-17T15:44:24Z | b-burrowed_leave | fixture-model | ID2 | failed: status failed \"\" | 0 | 90 |\n";

#[test]
fn outside_paid_starts_count_against_the_budget_once_and_touch_no_clip() {
    let checkout = spend_checkout(TWO_STARTS);
    let (_dir, ledger_path) = ledger_with(vec![started("r/1", AnimState::Idle)]);
    let budget = spend_budget();
    let before = budget
        .spent_cents(&LedgerHistory::load(&ledger_path).expect("history"))
        .expect("spent");

    let report = record_spend(checkout.path(), &ledger_path, &budget).expect("recorded");

    assert_eq!(
        (
            report.starts_in_log,
            report.recorded,
            report.already_recorded
        ),
        (2, 2, 0)
    );
    assert_eq!(report.recorded_cents, 90);
    let history = LedgerHistory::load(&ledger_path).expect("history");
    assert_eq!(budget.spent_cents(&history).expect("spent"), before + 90);
    assert_eq!(history.clip(SLUG, AnimState::Walk), None);
    let records = read_ledger(&ledger_path).expect("read");
    let LedgerEvent::ExternalPaidStart {
        service_request_id,
        stem,
        started_utc,
        cost_usd_cents,
        outcome,
        spend_log,
        spend_log_line,
        spend_log_sha256,
        ..
    } = &records[2].event
    else {
        panic!("expected an outside paid start, got {:?}", records[2].event);
    };
    assert_eq!(service_request_id, "ID2");
    assert_eq!(stem, "b-burrowed_leave");
    assert_eq!(started_utc, "2026-12-17T15:44:20Z");
    assert_eq!(*cost_usd_cents, 45);
    assert_eq!(outcome, "failed: status failed \"\"");
    assert_eq!(spend_log, "raw/api_spend.md");
    assert_eq!(
        *spend_log_line, 7,
        "the start's row, below the title and the header"
    );
    assert_eq!(spend_log_sha256, &report.spend_log_sha256);

    let again = record_spend(checkout.path(), &ledger_path, &budget).expect("second run");
    assert_eq!((again.recorded, again.already_recorded), (0, 2));
    assert_eq!(read_ledger(&ledger_path).expect("read").len(), 3);
}

#[test]
fn a_grown_spend_log_records_only_its_new_starts() {
    let (_dir, ledger_path) = ledger_with(Vec::new());
    let budget = spend_budget();
    let first = spend_checkout(TWO_STARTS);
    record_spend(first.path(), &ledger_path, &budget).expect("first log");
    let grown = spend_checkout(&format!(
        "{TWO_STARTS}| 2026-12-17T16:00:00Z | c_idle | fixture-model | ID3 | started | 45 | 135 |\n"
    ));

    let report = record_spend(grown.path(), &ledger_path, &budget).expect("grown log");

    assert_eq!((report.recorded, report.already_recorded), (1, 2));
    let history = LedgerHistory::load(&ledger_path).expect("history");
    assert_eq!(budget.spent_cents(&history).expect("spent"), 135);
}

#[test]
fn a_spend_log_that_disagrees_with_the_budget_or_the_ledger_writes_nothing() {
    let (_dir, ledger_path) = ledger_with(Vec::new());
    let checkout = spend_checkout(TWO_STARTS);
    let cheaper = BudgetConfig {
        total_budget_usd_cents: 23_000,
        price_per_generation_usd_cents: [("fixture-model".to_string(), 40)].into_iter().collect(),
    };
    let mismatch = record_spend(checkout.path(), &ledger_path, &cheaper).expect_err("price");
    assert!(
        matches!(
            mismatch,
            ExternalSpendError::PriceMismatch {
                line: 5,
                logged: 45,
                priced: 40,
                ..
            }
        ),
        "{mismatch}"
    );
    let unpriced = BudgetConfig {
        total_budget_usd_cents: 23_000,
        price_per_generation_usd_cents: [("other-model".to_string(), 45)].into_iter().collect(),
    };
    let unpriced = record_spend(checkout.path(), &ledger_path, &unpriced).expect_err("unpriced");
    assert!(
        matches!(unpriced, ExternalSpendError::Budget(_)),
        "{unpriced}"
    );
    assert_eq!(read_ledger(&ledger_path).expect("read").len(), 0);

    record_spend(checkout.path(), &ledger_path, &spend_budget()).expect("recorded");
    let renamed = spend_checkout(&TWO_STARTS.replace("b-burrowed_leave", "c-burrowed_leave"));
    let conflict =
        record_spend(renamed.path(), &ledger_path, &spend_budget()).expect_err("conflict");
    assert!(
        matches!(&conflict, ExternalSpendError::ConflictingRecord { service_request_id, .. } if service_request_id == "ID2"),
        "{conflict}"
    );
    assert_eq!(read_ledger(&ledger_path).expect("read").len(), 2);
}

#[test]
fn a_spend_log_outside_the_checkout_or_without_a_driver_is_refused() {
    let (_dir, ledger_path) = ledger_with(Vec::new());
    let checkout = spend_checkout(TWO_STARTS);
    let mut ledger = Ledger::open(&ledger_path, new_run_id()).expect("open");
    for (spend_log, driver) in [
        ("../raw/api_spend.md", "flow/omni_api.py"),
        ("/raw/api_spend.md", "flow/omni_api.py"),
        ("raw/api_spend.md", " "),
    ] {
        let request = ExternalSpendRequest {
            checkout: checkout.path(),
            spend_log: std::path::Path::new(spend_log),
            driver,
            agent: "fixture agent",
        };
        let refused = record_external_spend(&spend_budget(), &[], &mut ledger, &request)
            .expect_err("refused");
        assert!(
            matches!(
                refused,
                ExternalSpendError::LogPathOutside { .. }
                    | ExternalSpendError::EmptyField { field: "driver" }
            ),
            "{spend_log}: {refused}"
        );
    }
    assert_eq!(read_ledger(&ledger_path).expect("read").len(), 0);
}

/// An `external_mode_clip_downloaded` line of the enter morph of mode `fixture_mode`.
fn external_mode_enter(sha256: &str) -> LedgerEvent {
    LedgerEvent::ExternalModeClipDownloaded {
        slug: SLUG.to_string(),
        stance: "fixture_mode".to_string(),
        slot: SliceKey::Morph(Morph::Enter),
        model: "fixture-model".to_string(),
        generator_environment: "Fixture Studio".to_string(),
        generator_agent: "a test".to_string(),
        generated_utc: "unrecorded".to_string(),
        prompt: "a prompt".to_string(),
        prompt_sha256: "0".repeat(64),
        style_version: "g".to_string(),
        keyframe_sha256: "1".repeat(64),
        last_frame_sha256: Some("5".repeat(64)),
        cost_usd_cents: 0,
        bytes: 10,
        sha256: sha256.to_string(),
        duration_seconds: 4.0,
        frames: 96,
        width: 1280,
        height: 720,
        path: "raw/videos_g/fixture_identity-fixture_mode_enter.mp4".to_string(),
        media: MediaHandin {
            clip: "raw/videos_g/fixture_identity-fixture_mode_enter.mp4".to_string(),
            keyframe: Some("raw/keyframes_g/fixture_identity_idle.png".to_string()),
            keyframe_size: Some((2720, 1530)),
            prompts: "prompts/clips_g.json".to_string(),
            prompts_sha256: "4".repeat(64),
            log_entry: "fixture_identity-fixture_mode_enter.mp4 | M (G) | grey/fixture_identity_idle.png start, grey/fixture_identity-fixture_mode.png end | 1s | n".to_string(),
            end_keyframe: Some("raw/keyframes_g/fixture_identity-fixture_mode.png".to_string()),
        },
    }
}

#[test]
fn a_mode_handin_line_round_trips_names_its_slot_and_folds_into_the_mode_history() {
    let sha = "3".repeat(64);
    let handin = external_mode_enter(&sha);
    assert_eq!(
        handin.mode_clip(),
        Some((SLUG, "fixture_mode", SliceKey::Morph(Morph::Enter)))
    );
    assert_eq!(handin.clip(), None, "it names no unit state");
    let rejected = LedgerEvent::ModeClipRejected {
        slug: SLUG.to_string(),
        stance: "fixture_mode".to_string(),
        slot: SliceKey::Morph(Morph::Enter),
        sha256: sha.clone(),
        reason: "the legs pop in".to_string(),
    };
    let (_dir, path) = ledger_with(vec![handin.clone(), rejected]);
    let text = std::fs::read_to_string(&path).expect("ledger text");
    let first = text.lines().next().expect("a line");
    assert!(
        first.contains(r#""event":"external_mode_clip_downloaded""#),
        "{first}"
    );
    assert!(first.contains(r#""slot":"enter""#), "{first}");
    assert!(first.contains(r#""end_keyframe":"raw/keyframes_g/fixture_identity-fixture_mode.png""#));
    let records = read_ledger(&path).expect("read");
    assert_eq!(records[0].event, handin);
    // The line's bytes are its own serialisation: it reads back to exactly what was written.
    assert_eq!(
        serde_json::to_string(&records[0]).expect("encode"),
        first,
        "a mode hand-in line keeps its bytes"
    );
    let history = LedgerHistory::from_records(&records);
    let clip = history
        .mode_clip(SLUG, "fixture_mode", SliceKey::Morph(Morph::Enter))
        .expect("the mode history knows the slot");
    assert!(clip.downloaded_sha256.contains(&sha));
    assert!(clip.rejected_sha256.contains(&sha));
    assert_eq!(
        clip.downloaded, None,
        "the rejected download is not offered"
    );
    assert_eq!(clip.paid_attempts, 0, "a hand-in is no paid start");
    let numbered = asset_baker::ledger::read_ledger_numbered(&path).expect("numbered");
    assert!(asset_baker::provenance::mode_clip_rejection_stands(
        &numbered,
        SLUG,
        "fixture_mode",
        SliceKey::Morph(Morph::Enter),
        &sha
    ));
}

#[test]
fn a_media_handin_without_an_end_keyframe_writes_none() {
    let mut handin = external_mode_enter(&"3".repeat(64));
    if let LedgerEvent::ExternalModeClipDownloaded { media, .. } = &mut handin {
        media.end_keyframe = None;
    }
    let (_dir, path) = ledger_with(vec![handin]);
    let text = std::fs::read_to_string(&path).expect("ledger text");
    assert!(!text.contains("end_keyframe"), "{text}");
}
