//! Provenance records, the data-defined required set and the strict audit (plan
//! `docs/plans/2026-11-04-phase-8-5-veo-media.md`, decision D-6).
//!
//! Most tests build a throw-away asset root: a tiny hand-written atlas, stand-in clip files (the
//! audit only hashes clips, it never decodes them) and a provenance file sealed over them. Each
//! test then breaks one thing and checks that the audit names it with a typed reason. One test
//! bakes real clips with `FFmpeg` end to end, and the last ones audit the shipped bundle.
//! Identities are chosen from the shipped catalog by what they publish, never by name.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod common;

use asset_baker::ledger::{
    read_ledger_numbered, sha256_hex, LedgerEvent, LedgerRecord, NumberedRecord,
};
use asset_baker::loop_metrics::SeamRepair;
use asset_baker::media_audit::{
    audit_media, AuditInputs, MediaAuditError, MediaAuditRecord, MediaAuditReport, MediaAuditStatus,
};
use asset_baker::provenance::{
    bake_with_provenance, bake_with_provenance_and_seams, provenance_path, BakeClip,
    BakeParameters, ClipOrigin, FrameSampling, MediaProvenance, ProvenanceError, RequiredIdentity,
    RequiredSet, SeamRecord, StateProvenance, Tier, UnverifiedReason, PROVENANCE_FORMAT_VERSION,
};
use asset_baker::style_generations::{StyleGenerations, StyleVersion};
use asset_baker::BakerError;
use asset_baker::SliceKey;
use asset_baker::{ActionSlice, BakeFraming, FlipbookAtlasMeta, FlipbookLayout, FrameSpec};
use common::cli::{baker, identity_with_actions, shipped_assets, text};
use sim_types::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The commit that added the original Veo clips; any well-formed commit would do here.
const LEGACY_COMMIT: &str = "3d9a9c4428803292e470bb339454c892566dd44f";

/// The states of the fixture identity, in strip order.
const STATES: [AnimState; 3] = [AnimState::Idle, AnimState::Walk, AnimState::Attack];

/// Side of one square fixture frame, in pixels.
const FRAME: u32 = 2;

/// A centre-cropped bake at 32 px and 5 fps, as every bake was before letterboxing existed.
const CROP_32_AT_5: FrameSpec = FrameSpec {
    size: 32,
    fps: 5,
    framing: BakeFraming::CenterCrop,
    budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
};

fn catalog() -> sim_core::UnitCatalog {
    sim_fixtures::shipped_catalogs().units
}

/// An identity that publishes exactly Idle, Walk and Attack.
fn combat_identity(catalog: &sim_core::UnitCatalog) -> String {
    identity_with_actions(catalog, &STATES, false, |_| true)
}

/// Another identity, with no media in a fixture root.
fn other_identity(catalog: &sim_core::UnitCatalog, not: &str) -> String {
    identity_with_actions(catalog, &STATES, false, |archetype| archetype.slug != not)
}

/// A throw-away asset root holding one identity's atlas, clips and provenance.
struct Fixture {
    root: tempfile::TempDir,
    slug: String,
    /// One grey level per frame of the strip.
    frames: Vec<u8>,
    meta: FlipbookAtlasMeta,
    origins: BTreeMap<AnimState, ClipOrigin>,
}

impl Fixture {
    /// Writes the atlas (one frame per state), a distinct stand-in clip per state, a concept
    /// atlas whose pixels differ from every fixture frame, and a sealed provenance file.
    fn new(slug: &str) -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(root.path().join("textures")).expect("textures dir");
        std::fs::create_dir_all(root.path().join("videos")).expect("videos dir");
        let actions = STATES
            .iter()
            .zip(0u32..)
            .map(|(state, frame)| (*state, slice(frame, 1)))
            .collect();
        let fixture = Self {
            root,
            slug: slug.to_string(),
            frames: vec![40, 80, 120],
            meta: FlipbookAtlasMeta {
                name: slug.to_string(),
                frame_width: FRAME,
                frame_height: FRAME,
                fps: 15,
                total_frames: 3,
                layout: FlipbookLayout::VerticalStrip,
                damaged: BTreeMap::new(),
                morphs: BTreeMap::new(),
                actions,
                alpha: asset_baker::manifest::AtlasAlpha::Opaque,
            },
            origins: STATES
                .iter()
                .map(|state| {
                    (
                        *state,
                        ClipOrigin::LegacyVeo {
                            commit: LEGACY_COMMIT.to_string(),
                        },
                    )
                })
                .collect(),
        };
        for state in STATES {
            std::fs::write(
                fixture.clip_path(state),
                format!("stand-in clip of {state:?}"),
            )
            .expect("clip");
        }
        write_strip(
            &fixture.root.path().join("textures/concept_video.png"),
            &[200],
        );
        let mut concept = fixture.meta.clone();
        concept.name = "concept_video".into();
        concept.total_frames = 1;
        concept.actions = BTreeMap::from([(AnimState::Idle, slice(0, 1))]);
        concept
            .save_to_ron(
                &fixture
                    .root
                    .path()
                    .join("textures/concept_video.flipbook.ron"),
            )
            .expect("concept manifest");
        fixture.write_atlas();
        fixture.seal();
        fixture
    }

    fn textures(&self) -> PathBuf {
        self.root.path().join("textures")
    }

    fn clip_name(&self, state: AnimState) -> String {
        format!("{}_{}.mp4", self.slug, format!("{state:?}").to_lowercase())
    }

    fn clip_path(&self, state: AnimState) -> PathBuf {
        self.root.path().join("videos").join(self.clip_name(state))
    }

    fn atlas_path(&self) -> PathBuf {
        self.textures().join(format!("{}.png", self.slug))
    }

    fn manifest_path(&self) -> PathBuf {
        self.textures().join(format!("{}.flipbook.ron", self.slug))
    }

    fn write_atlas(&self) {
        write_strip(&self.atlas_path(), &self.frames);
        self.meta
            .save_to_ron(&self.manifest_path())
            .expect("manifest");
    }

    /// The stand-in clip of the damaged Idle slice ([`Self::with_damaged_idle`]).
    fn damaged_clip_path(&self) -> PathBuf {
        self.root
            .path()
            .join("videos")
            .join(format!("{}_damaged.mp4", self.slug))
    }

    /// Adds a damaged Idle slice (plan `2026-12-16-damaged-media-state.md`, D-1) packed after
    /// the states, with its own stand-in clip, and re-seals.
    fn with_damaged_idle(mut self) -> Self {
        self.frames.push(160);
        self.meta.total_frames += 1;
        self.meta.damaged = BTreeMap::from([(AnimState::Idle, slice(3, 1))]);
        std::fs::write(
            self.damaged_clip_path(),
            "stand-in clip of the damaged Idle",
        )
        .expect("damaged clip");
        self.write_atlas();
        self.seal();
        self
    }

    /// Writes a provenance file that matches the files as they are now.
    fn seal(&self) {
        let states = self
            .meta
            .actions
            .iter()
            .map(|(state, slice)| {
                let origin = self.origins[state].clone();
                (*state, slice_record(&self.clip_path(*state), slice, origin))
            })
            .collect();
        let damaged = self
            .meta
            .damaged
            .iter()
            .map(|(state, slice)| {
                let origin = ClipOrigin::LegacyVeo {
                    commit: LEGACY_COMMIT.to_string(),
                };
                (
                    *state,
                    slice_record(&self.damaged_clip_path(), slice, origin),
                )
            })
            .collect();
        let provenance = MediaProvenance {
            format_version: PROVENANCE_FORMAT_VERSION,
            damaged,
            morphs: BTreeMap::new(),
            name: self.slug.clone(),
            atlas_sha256: sha256_hex(&std::fs::read(self.atlas_path()).expect("atlas")),
            manifest_sha256: sha256_hex(&std::fs::read(self.manifest_path()).expect("manifest")),
            master: None,
            bake: BakeParameters {
                frame_size: FRAME,
                fps: 15,
                max_frames_per_state: 1,
                ffmpeg_version: "ffmpeg version fixture".into(),
                framing: BakeFraming::CenterCrop,
                reframe: None,
            },
            states,
            placeholder: None,
        };
        let path = provenance_path(&self.textures(), &self.slug).expect("valid slug");
        provenance.save(&path).expect("provenance");
    }

    fn audit(&self, required: &RequiredSet, ledger: Option<&[NumberedRecord]>) -> MediaAuditReport {
        self.audit_with_styles(required, ledger, None)
    }

    fn audit_with_styles(
        &self,
        required: &RequiredSet,
        ledger: Option<&[NumberedRecord]>,
        styles: Option<&StyleGenerations>,
    ) -> MediaAuditReport {
        audit_media(
            self.root.path(),
            &catalog(),
            &AuditInputs {
                required,
                ledger,
                styles,
                plates: None,
                routes: None,
                media_repository: None,
                placeholders: None,
            },
        )
    }

    fn entry(&self, report: &MediaAuditReport) -> MediaAuditRecord {
        report
            .entries
            .iter()
            .find(|entry| entry.slug == self.slug)
            .cloned()
            .expect("the fixture identity is in the report")
    }

    fn required(&self) -> RequiredSet {
        RequiredSet::new(vec![RequiredIdentity {
            slug: self.slug.clone(),
            tier: Tier::Required,
        }])
    }

    /// The fixture's audit entry with only its own identity required and no ledger.
    fn audited(&self) -> MediaAuditRecord {
        self.entry(&self.audit(&self.required(), None))
    }
}

/// The record of one slice whose clip is at `path`, as the files are now.
fn slice_record(path: &Path, slice: &ActionSlice, origin: ClipOrigin) -> StateProvenance {
    let bytes = std::fs::read(path).expect("clip bytes");
    StateProvenance {
        clip: path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("clip name")
            .to_string(),
        clip_sha256: sha256_hex(&bytes),
        start_frame: slice.start_frame,
        frame_count: slice.frame_count,
        origin,
        bar_rgb: None,
        seam: None,
        decode: None,
        matte: None,
        media: None,
    }
}

fn slice(start_frame: u32, frame_count: u32) -> ActionSlice {
    ActionSlice {
        start_frame,
        frame_count,
        looping: true,
        hold_last_frame: false,
        duration_ms: None,
    }
}

/// A vertical strip of opaque square frames, each filled with one grey level.
fn write_strip(path: &Path, frames: &[u8]) {
    let height = FRAME * u32::try_from(frames.len()).expect("few frames");
    let image = image::RgbaImage::from_fn(FRAME, height, |_, y| {
        let grey = frames[usize::try_from(y / FRAME).expect("small index")];
        image::Rgba([grey, grey, grey, 255])
    });
    image.save(path).expect("strip");
}

fn assert_unverified(entry: &MediaAuditRecord, expected: impl Fn(&UnverifiedReason) -> bool) {
    assert_eq!(
        entry.status,
        MediaAuditStatus::LegacyUnverified,
        "{entry:?}"
    );
    assert!(
        entry.unverified.iter().any(expected),
        "expected reason missing: {:?}",
        entry.unverified
    );
}

// --- Verified --------------------------------------------------------------------------------

#[test]
fn an_identity_with_matching_provenance_is_verified() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let report = fixture.audit(&fixture.required(), None);
    let entry = fixture.entry(&report);
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
    assert_eq!(entry.unverified, Vec::<UnverifiedReason>::new());
    assert_eq!(entry.required_tier, Some(Tier::Required));
    assert!(report.strict_accepted);
    report.require_verified().expect("strict passes");
}

#[test]
fn a_provenance_file_round_trips_and_uses_unix_newlines() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let path = provenance_path(&fixture.textures(), &fixture.slug).expect("valid slug");
    let bytes = std::fs::read(&path).expect("provenance");
    assert!(!bytes.contains(&b'\r'));
    let loaded = MediaProvenance::load(&path).expect("parses");
    assert_eq!(loaded.name, fixture.slug);
    assert_eq!(loaded.states.len(), STATES.len());
    assert!(matches!(
        loaded.states[&AnimState::Idle].origin,
        ClipOrigin::LegacyVeo { ref commit } if commit == LEGACY_COMMIT
    ));
}

// --- Each break is named ----------------------------------------------------------------------

#[test]
fn a_missing_provenance_file_is_named() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    std::fs::remove_file(provenance_path(&fixture.textures(), &fixture.slug).unwrap()).unwrap();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(reason, UnverifiedReason::ProvenanceMissing)
    });
}

#[test]
fn a_changed_atlas_byte_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.frames[1] += 1;
    write_strip(&fixture.atlas_path(), &fixture.frames);
    assert_unverified(&fixture.audited(), |reason| {
        matches!(reason, UnverifiedReason::AtlasHashMismatch { .. })
    });
}

#[test]
fn a_changed_manifest_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.meta.fps = 30;
    fixture.meta.save_to_ron(&fixture.manifest_path()).unwrap();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(reason, UnverifiedReason::ManifestHashMismatch { .. })
    });
}

#[test]
fn a_changed_clip_byte_is_named() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let path = fixture.clip_path(AnimState::Walk);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::ClipHashMismatch {
                slot: SliceKey::Action(AnimState::Walk),
                ..
            }
        )
    });
}

#[test]
fn a_missing_clip_is_named() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    std::fs::remove_file(fixture.clip_path(AnimState::Attack)).unwrap();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::ClipUnreadable {
                slot: SliceKey::Action(AnimState::Attack),
                ..
            }
        )
    });
}

#[test]
fn a_shared_frame_range_is_named_even_when_sealed() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.meta.actions.insert(AnimState::Walk, slice(0, 1));
    fixture.write_atlas();
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(reason, UnverifiedReason::SharedFrameRange { .. })
    });
}

#[test]
fn a_shared_clip_is_named_even_when_sealed() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    std::fs::copy(
        fixture.clip_path(AnimState::Idle),
        fixture.clip_path(AnimState::Walk),
    )
    .unwrap();
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(reason, UnverifiedReason::SharedClip { .. })
    });
}

#[test]
fn a_published_action_without_its_own_clip_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.meta.actions.remove(&AnimState::Attack);
    fixture.write_atlas();
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::PublishedActionMissing {
                state: AnimState::Attack
            }
        )
    });
}

#[test]
fn a_frame_range_that_copies_concept_frames_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.frames[0] = 200;
    write_strip(&fixture.atlas_path(), &fixture.frames);
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::ConceptFrames {
                slot: SliceKey::Action(AnimState::Idle)
            }
        )
    });
}

#[test]
fn an_atlas_identical_to_the_concept_atlas_stays_a_known_duplicate() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    std::fs::copy(
        fixture.textures().join("concept_video.png"),
        fixture.atlas_path(),
    )
    .unwrap();
    let mut meta = fixture.meta.clone();
    meta.total_frames = 1;
    meta.actions = BTreeMap::from([(AnimState::Idle, slice(0, 1))]);
    meta.save_to_ron(&fixture.manifest_path()).unwrap();
    let entry = fixture.audited();
    assert_eq!(entry.status, MediaAuditStatus::KnownConceptDuplicate);
}

#[test]
fn a_malformed_legacy_commit_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(
        AnimState::Idle,
        ClipOrigin::LegacyVeo {
            commit: "HEAD".into(),
        },
    );
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::InvalidLegacyCommit {
                slot: SliceKey::Action(AnimState::Idle),
                ..
            }
        )
    });
}

// --- Veo origins and the ledger ---------------------------------------------------------------

fn veo_origin(line: usize) -> ClipOrigin {
    ClipOrigin::Veo {
        model: "veo-test-model".into(),
        operation: "operations/fixture-1".into(),
        prompt_sha256: sha256_hex(b"prompt"),
        keyframe_sha256: None,
        last_frame_sha256: None,
        ledger_line: line,
        style_version: None,
    }
}

fn downloaded(fixture: &Fixture, state: AnimState, operation: &str) -> LedgerRecord {
    let bytes = std::fs::read(fixture.clip_path(state)).unwrap();
    LedgerRecord {
        time_utc: "2026-11-04T00:00:00Z".into(),
        unix_seconds: 1_793_750_400,
        run_id: "fixture-run".into(),
        event: LedgerEvent::Downloaded {
            slug: fixture.slug.clone(),
            state,
            operation: operation.into(),
            bytes: u64::try_from(bytes.len()).unwrap(),
            sha256: sha256_hex(&bytes),
            duration_seconds: 4.0,
            frames: 96,
            width: 1280,
            height: 720,
            path: "clips/fixture.mp4".into(),
        },
    }
}

fn write_ledger(dir: &Path, records: &[LedgerRecord]) -> Vec<NumberedRecord> {
    let path = dir.join("ledger.jsonl");
    let text: String = records
        .iter()
        .map(|record| serde_json::to_string(record).unwrap() + "\n")
        .collect();
    std::fs::write(&path, text).unwrap();
    read_ledger_numbered(&path).expect("ledger parses")
}

#[test]
fn a_veo_origin_with_its_downloaded_line_is_verified() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(2));
    fixture.seal();
    let other = downloaded(&fixture, AnimState::Idle, "operations/other");
    let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
    let ledger = write_ledger(fixture.root.path(), &[other, line]);
    let entry = fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)));
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
}

#[test]
fn a_veo_origin_without_a_ledger_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(1));
    fixture.seal();
    assert_unverified(&fixture.audited(), |reason| {
        matches!(
            reason,
            UnverifiedReason::LedgerNotSupplied {
                slot: SliceKey::Action(AnimState::Walk)
            }
        )
    });
}

#[test]
fn a_missing_ledger_line_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(5));
    fixture.seal();
    let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
    let ledger = write_ledger(fixture.root.path(), &[line]);
    let entry = fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)));
    assert_unverified(&entry, |reason| {
        matches!(
            reason,
            UnverifiedReason::LedgerLineMismatch {
                slot: SliceKey::Action(AnimState::Walk),
                line: 5,
                ..
            }
        )
    });
}

#[test]
fn a_ledger_line_for_another_clip_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(1));
    fixture.seal();
    let wrong = downloaded(&fixture, AnimState::Idle, "operations/fixture-1");
    let ledger = write_ledger(fixture.root.path(), &[wrong]);
    let entry = fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)));
    assert_unverified(&entry, |reason| {
        matches!(
            reason,
            UnverifiedReason::LedgerLineMismatch {
                slot: SliceKey::Action(AnimState::Walk),
                line: 1,
                ..
            }
        )
    });
}

#[test]
fn a_clip_rejected_in_review_is_named() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(1));
    fixture.seal();
    let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
    let LedgerEvent::Downloaded { sha256, .. } = &line.event else {
        panic!("built as a download")
    };
    let rejected = LedgerRecord {
        event: LedgerEvent::RejectedInReview {
            slug: fixture.slug.clone(),
            state: AnimState::Walk,
            sha256: sha256.clone(),
            reason: "morphs into another object".into(),
        },
        ..line.clone()
    };
    let ledger = write_ledger(fixture.root.path(), &[line, rejected]);
    let entry = fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)));
    assert_unverified(&entry, |reason| {
        matches!(
            reason,
            UnverifiedReason::RejectedInReview {
                slot: SliceKey::Action(AnimState::Walk)
            }
        )
    });
}

/// Plan `2026-12-03-swarm-media` A2.2 item 1, mirroring the mode atlases' audit: a shipped
/// clip whose rejection was withdrawn verifies again, and a later rejection of the same bytes
/// stands again.
#[test]
fn a_withdrawn_rejection_verifies_again_until_the_bytes_are_rejected_again() {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    fixture.origins.insert(AnimState::Walk, veo_origin(1));
    fixture.seal();
    let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
    let LedgerEvent::Downloaded { sha256, .. } = &line.event else {
        panic!("built as a download")
    };
    let review = |event| LedgerRecord {
        event,
        ..line.clone()
    };
    let rejected = review(LedgerEvent::RejectedInReview {
        slug: fixture.slug.clone(),
        state: AnimState::Walk,
        sha256: sha256.clone(),
        reason: "R-4 refused it".into(),
    });
    let withdrawn = review(LedgerEvent::RejectionWithdrawn {
        slug: fixture.slug.clone(),
        state: AnimState::Walk,
        sha256: sha256.clone(),
        reason: "the corrected matte keys it".into(),
    });
    let audited = |records: &[LedgerRecord]| {
        let ledger = write_ledger(fixture.root.path(), records);
        fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)))
    };
    let other_bytes = review(LedgerEvent::RejectionWithdrawn {
        slug: fixture.slug.clone(),
        state: AnimState::Walk,
        sha256: "0".repeat(64),
        reason: "other bytes".into(),
    });
    let rejection_named = |reason: &UnverifiedReason| {
        matches!(
            reason,
            UnverifiedReason::RejectedInReview {
                slot: SliceKey::Action(AnimState::Walk)
            }
        )
    };
    assert_unverified(
        &audited(&[line.clone(), rejected.clone(), other_bytes]),
        rejection_named,
    );
    let entry = audited(&[line.clone(), rejected.clone(), withdrawn.clone()]);
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
    assert_unverified(
        &audited(&[line, rejected.clone(), withdrawn, rejected]),
        rejection_named,
    );
}

/// The `request_started` and `operation_named` records of the request that produced
/// `operation`, with the end frame it sent.
fn started_request(
    fixture: &Fixture,
    state: AnimState,
    operation: &str,
    last_frame_sha256: Option<String>,
) -> [LedgerRecord; 2] {
    let stamp = |event| LedgerRecord {
        time_utc: "2026-11-04T00:00:00Z".into(),
        unix_seconds: 1_793_750_400,
        run_id: "fixture-run".into(),
        event,
    };
    [
        stamp(LedgerEvent::RequestStarted {
            request_id: "fixture-run/1".into(),
            slug: fixture.slug.clone(),
            state,
            model: "veo-test-model".into(),
            mode: asset_baker::ledger::ApiMode::VertexExpress,
            prompt_sha256: sha256_hex(b"prompt"),
            prompt: "prompt".into(),
            keyframe_sha256: last_frame_sha256.clone(),
            last_frame_sha256,
            style_version: None,
            parameters: asset_baker::VeoParameters::default(),
        }),
        stamp(LedgerEvent::OperationNamed {
            request_id: "fixture-run/1".into(),
            slug: fixture.slug.clone(),
            state,
            model: "veo-test-model".into(),
            operation: operation.into(),
        }),
    ]
}

#[test]
fn an_end_frame_that_differs_from_its_request_is_named() {
    let pin = sha256_hex(b"pin");
    for (recorded, requested, verified) in [
        (Some(pin.clone()), Some(pin.clone()), true),
        (None, None, true),
        (Some(pin.clone()), None, false),
        (None, Some(pin.clone()), false),
    ] {
        let mut fixture = Fixture::new(&combat_identity(&catalog()));
        let ClipOrigin::Veo {
            model,
            operation,
            prompt_sha256,
            ledger_line,
            ..
        } = veo_origin(3)
        else {
            panic!("built as a Veo origin")
        };
        fixture.origins.insert(
            AnimState::Walk,
            ClipOrigin::Veo {
                model,
                operation,
                prompt_sha256,
                keyframe_sha256: recorded.clone(),
                last_frame_sha256: recorded.clone(),
                ledger_line,
                style_version: None,
            },
        );
        fixture.seal();
        let [started, named] =
            started_request(&fixture, AnimState::Walk, "operations/fixture-1", requested);
        let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
        let ledger = write_ledger(fixture.root.path(), &[started, named, line]);
        let entry = fixture.entry(&fixture.audit(&fixture.required(), Some(&ledger)));
        if verified {
            assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
        } else {
            assert_unverified(&entry, |reason| {
                matches!(
                    reason,
                    UnverifiedReason::LastFrameMismatch {
                        slot: SliceKey::Action(AnimState::Walk),
                        ..
                    }
                )
            });
        }
    }
}

// --- Style generations (plan 2026-12-03-swarm-media A1.3) -------------------------------------

/// Two generations: `old` without terms, `new` (current) with terms.
fn generations() -> StyleGenerations {
    StyleGenerations::new(
        "new",
        BTreeMap::from([
            (
                "old".to_string(),
                StyleVersion {
                    since: "2026-11-30".into(),
                    text: "Old house sentence.".into(),
                    negative_terms: None,
                    state_texts: BTreeMap::new(),
                },
            ),
            (
                "new".to_string(),
                StyleVersion {
                    since: "2026-12-03".into(),
                    text: "New house sentence.".into(),
                    negative_terms: Some("floor, cast shadow".into()),
                    state_texts: BTreeMap::new(),
                },
            ),
        ]),
    )
    .expect("valid generations")
}

/// The audit entry of a fixture whose Walk clip has a `Veo` origin naming `origin_version`,
/// requested with `started_version`, `prompt` and `negative`, under `styles`.
fn audited_on_generation(
    origin_version: Option<&str>,
    started_version: Option<&str>,
    (prompt, negative): (&str, Option<&str>),
    styles: Option<&StyleGenerations>,
) -> MediaAuditRecord {
    let mut fixture = Fixture::new(&combat_identity(&catalog()));
    let mut origin = veo_origin(3);
    if let ClipOrigin::Veo { style_version, .. } = &mut origin {
        *style_version = origin_version.map(str::to_string);
    }
    fixture.origins.insert(AnimState::Walk, origin);
    fixture.seal();
    let [mut started, named] =
        started_request(&fixture, AnimState::Walk, "operations/fixture-1", None);
    if let LedgerEvent::RequestStarted {
        style_version,
        prompt: sent,
        prompt_sha256,
        parameters,
        ..
    } = &mut started.event
    {
        *style_version = started_version.map(str::to_string);
        *sent = prompt.to_string();
        *prompt_sha256 = sha256_hex(prompt.as_bytes());
        parameters.negative_prompt = negative.map(str::to_string);
    }
    let line = downloaded(&fixture, AnimState::Walk, "operations/fixture-1");
    let ledger = write_ledger(fixture.root.path(), &[started, named, line]);
    fixture.entry(&fixture.audit_with_styles(&fixture.required(), Some(&ledger), styles))
}

fn is_style_mismatch(reason: &UnverifiedReason) -> bool {
    matches!(reason, UnverifiedReason::StyleGenerationMismatch { slice, .. } if slice == "Walk")
}

#[test]
fn a_clip_is_verified_against_its_own_style_generation() {
    let styles = generations();
    let current = audited_on_generation(
        Some("new"),
        Some("new"),
        (
            "A beetle. New house sentence.",
            Some("text, floor, cast shadow"),
        ),
        Some(&styles),
    );
    assert_eq!(current.status, MediaAuditStatus::Verified, "{current:?}");
    // A clip asked on an older generation is judged by that one, not by today's.
    let older = audited_on_generation(
        Some("old"),
        Some("old"),
        ("A beetle. Old house sentence.", Some("text")),
        Some(&styles),
    );
    assert_eq!(older.status, MediaAuditStatus::Verified, "{older:?}");
}

#[test]
fn a_mismatched_style_generation_is_named() {
    let styles = generations();
    // The origin names a generation the request did not record.
    let other_line = audited_on_generation(
        Some("new"),
        Some("old"),
        ("A beetle. New house sentence.", Some("floor, cast shadow")),
        Some(&styles),
    );
    assert_unverified(&other_line, is_style_mismatch);
    // The request's text lacks the generation's sentence (a used text was edited).
    let edited = audited_on_generation(
        Some("new"),
        Some("new"),
        (
            "A beetle. New house sentence, edited.",
            Some("floor, cast shadow"),
        ),
        Some(&styles),
    );
    assert_unverified(&edited, is_style_mismatch);
    // The request's negative prompt lacks the generation's terms.
    let terms = audited_on_generation(
        Some("new"),
        Some("new"),
        ("A beetle. New house sentence.", Some("text")),
        Some(&styles),
    );
    assert_unverified(&terms, is_style_mismatch);
    // An unregistered generation, and no style supplied at all.
    let unknown = audited_on_generation(
        Some("gone"),
        Some("gone"),
        ("A beetle. New house sentence.", None),
        Some(&styles),
    );
    assert_unverified(&unknown, is_style_mismatch);
    let unsupplied = audited_on_generation(
        Some("new"),
        Some("new"),
        ("A beetle. New house sentence.", Some("floor, cast shadow")),
        None,
    );
    assert_unverified(&unsupplied, is_style_mismatch);
}

#[test]
fn a_clip_without_a_style_generation_is_checked_as_before() {
    let styles = generations();
    // A record and request from before generations: any prompt, no generation check.
    let entry = audited_on_generation(None, None, ("prompt", None), Some(&styles));
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
    let without_styles = audited_on_generation(None, None, ("prompt", None), None);
    assert_eq!(without_styles.status, MediaAuditStatus::Verified);
}

#[test]
fn a_style_version_is_written_only_when_present() {
    let text = |origin: ClipOrigin| ron::to_string(&origin).expect("serializes");
    let mut origin = veo_origin(3);
    assert!(!text(origin.clone()).contains("style_version"));
    if let ClipOrigin::Veo { style_version, .. } = &mut origin {
        *style_version = Some("g2".into());
    }
    assert!(text(origin).contains("style_version:Some(\"g2\")"));
}

// --- Strict audit over the required set -------------------------------------------------------

#[test]
fn strict_fails_naming_each_unverified_required_identity() {
    let catalog = catalog();
    let fixture = Fixture::new(&combat_identity(&catalog));
    let missing = other_identity(&catalog, &fixture.slug);
    let required = RequiredSet::new(vec![
        RequiredIdentity {
            slug: fixture.slug.clone(),
            tier: Tier::Required,
        },
        RequiredIdentity {
            slug: missing.clone(),
            tier: Tier::Expansion,
        },
    ]);
    let report = fixture.audit(&required, None);
    assert!(!report.strict_accepted);
    match report.require_verified() {
        Err(MediaAuditError::Unverified { identities }) => {
            assert_eq!(identities.len(), 1, "{identities:?}");
            assert!(identities[0].contains(&missing), "{identities:?}");
            assert!(identities[0].contains("MissingAsset"), "{identities:?}");
        }
        other => panic!("strict must fail naming {missing}: {other:?}"),
    }
}

#[test]
fn identities_outside_the_required_set_are_reported_not_failed() {
    let catalog = catalog();
    let fixture = Fixture::new(&combat_identity(&catalog));
    let report = fixture.audit(&fixture.required(), None);
    assert!(report.strict_accepted);
    assert!(report.entries.iter().any(
        |entry| entry.status == MediaAuditStatus::MissingAsset && entry.required_tier.is_none()
    ));
}

#[test]
fn a_required_set_is_validated_against_the_catalog() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let parse = |text: &str| RequiredSet::from_ron_str(text, &catalog);
    let entry = |slug: &str| format!("(slug: \"{slug}\", tier: Required)");

    let good = parse(&format!(
        "(format_version: 1, identities: [{}])",
        entry(&slug)
    ))
    .expect("a known slug parses");
    assert_eq!(good.identities.len(), 1);
    assert!(matches!(
        parse("(format_version: 1, identities: [])"),
        Err(ProvenanceError::RequiredSetInvalid { .. })
    ));
    assert!(matches!(
        parse(&format!(
            "(format_version: 1, identities: [{}])",
            entry("no_such_identity")
        )),
        Err(ProvenanceError::RequiredSetInvalid { .. })
    ));
    assert!(matches!(
        parse(&format!(
            "(format_version: 1, identities: [{}, {}])",
            entry(&slug),
            entry(&slug)
        )),
        Err(ProvenanceError::RequiredSetInvalid { .. })
    ));
    assert!(matches!(
        parse(&format!(
            "(format_version: 2, identities: [{}])",
            entry(&slug)
        )),
        Err(ProvenanceError::RequiredSetInvalid { .. })
    ));
}

// --- The baker writes provenance (real FFmpeg) ------------------------------------------------

/// Re-encodes the fixture clip through `filter`, so that each state gets its own real clip.
fn variant_clip(dir: &Path, name: &str, filter: &str) -> PathBuf {
    let output = dir.join(name);
    let status = std::process::Command::new("/usr/bin/ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(common::fixture_clip())
        .args(["-vf", filter])
        // 8-bit 4:2:0, the only format the canonical decode reads; `lutrgb` would give 4:4:4.
        .args(["-pix_fmt", "yuv420p"])
        .arg(&output)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg failed for {filter}");
    output
}

#[test]
fn a_bake_writes_provenance_that_the_audit_verifies() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let filters = ["null", "negate", "lutrgb=r=0"];
    let clips: Vec<BakeClip> = STATES
        .iter()
        .zip(filters)
        .map(|(state, filter)| BakeClip {
            state: *state,
            path: variant_clip(&videos, &format!("{slug}_{state:?}.mp4"), filter),
            origin: ClipOrigin::LegacyVeo {
                commit: LEGACY_COMMIT.into(),
            },
        })
        .collect();
    let textures = root.path().join("textures");
    let provenance = bake_with_provenance(&slug, &clips, &videos, &textures, CROP_32_AT_5)
        .expect("bake succeeds");
    assert_eq!(provenance.states.len(), 3);
    assert!(provenance.bake.ffmpeg_version.starts_with("ffmpeg version"));
    assert_eq!(provenance.bake.framing, BakeFraming::CenterCrop);
    assert!(provenance
        .states
        .values()
        .all(|state| state.bar_rgb.is_none()));
    assert!(provenance_path(&textures, &slug).unwrap().is_file());
    // Every clip records its canonical decode (plan 2026-11-30-unit-matte-v2, D-10), and the
    // written record reads back with it.
    for (state, record) in &provenance.states {
        let decode = record
            .decode
            .as_ref()
            .expect("a canonical decode is recorded");
        assert_eq!(decode.decoded_sha256.len(), 64, "{state:?}");
        assert!(decode.decoder.starts_with("ffmpeg version"), "{decode:?}");
    }
    let reloaded = MediaProvenance::load(&provenance_path(&textures, &slug).unwrap()).unwrap();
    assert_eq!(reloaded, provenance);

    let required = RequiredSet::new(vec![RequiredIdentity {
        slug: slug.clone(),
        tier: Tier::Required,
    }]);
    let report = audit_media(
        root.path(),
        &catalog,
        &AuditInputs {
            required: &required,
            ledger: None,
            styles: None,
            plates: None,
            routes: None,
            media_repository: None,
            placeholders: None,
        },
    );
    let entry = report.entries.iter().find(|e| e.slug == slug).unwrap();
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
}

#[test]
fn a_bake_refuses_a_clip_outside_the_videos_directory() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let clips = [BakeClip {
        state: AnimState::Idle,
        path: common::fixture_clip(),
        origin: ClipOrigin::LegacyVeo {
            commit: LEGACY_COMMIT.into(),
        },
    }];
    let textures = root.path().join("textures");
    assert!(matches!(
        bake_with_provenance(&slug, &clips, &videos, &textures, CROP_32_AT_5),
        Err(ProvenanceError::ClipOutsideVideos { .. })
    ));
    assert!(!textures.join(format!("{slug}.png")).exists());
}

// --- Seam repair records (plan `docs/plans/2026-11-04-veo-seamless-loops.md`, D-4) ------------

/// The default treatment of a looping state in `media_style.ron`.
const REPAIR: SeamRepair = SeamRepair {
    scale_lock: true,
    crossfade_frames: 2,
};

/// Bakes the fixture identity with a 6 % push-in as Idle and distinct fixture clips for the rest.
fn bake_with_a_repaired_idle(
    root: &Path,
    slug: &str,
    seams: &BTreeMap<AnimState, SeamRepair>,
) -> Result<MediaProvenance, ProvenanceError> {
    let videos = root.join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let ramp = common::loop_clip::steady_ramp(31, 0.06);
    let idle = common::loop_clip::zoom_clip(&videos, &format!("{slug}_idle.mkv"), 160, &ramp);
    let filters = ["", "negate", "lutrgb=r=0"];
    let clips: Vec<BakeClip> = STATES
        .iter()
        .zip(filters)
        .map(|(state, filter)| BakeClip {
            state: *state,
            path: if *state == AnimState::Idle {
                idle.clone()
            } else {
                variant_clip(&videos, &format!("{slug}_{state:?}.mp4"), filter)
            },
            origin: ClipOrigin::LegacyVeo {
                commit: LEGACY_COMMIT.into(),
            },
        })
        .collect();
    let spec = FrameSpec {
        size: 64,
        fps: 15,
        framing: BakeFraming::CenterCrop,
        budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
    };
    bake_with_provenance_and_seams(slug, &clips, &videos, &root.join("textures"), spec, seams)
}

#[test]
fn a_repaired_state_records_its_seam_and_the_audit_still_verifies() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let root = tempfile::tempdir().unwrap();
    let seams = BTreeMap::from([(AnimState::Idle, REPAIR)]);
    let provenance = bake_with_a_repaired_idle(root.path(), &slug, &seams).expect("bake");
    let idle = provenance.states[&AnimState::Idle].seam.expect("Idle seam");
    assert_eq!(idle.sampling, FrameSampling::Loop);
    assert_eq!(idle.crossfade_frames, 2);
    assert!(idle.scale_permille.abs_diff(57) <= 5, "{idle:?}");
    assert!(provenance.states[&AnimState::Walk].seam.is_none());
    assert!(provenance.states[&AnimState::Attack].seam.is_none());

    let path = provenance_path(&root.path().join("textures"), &slug).unwrap();
    assert_eq!(MediaProvenance::load(&path).unwrap(), provenance);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.matches("seam:").count(),
        1,
        "only Idle names a seam:\n{text}"
    );

    let required = RequiredSet::new(vec![RequiredIdentity {
        slug: slug.clone(),
        tier: Tier::Required,
    }]);
    let report = audit_media(
        root.path(),
        &catalog,
        &AuditInputs {
            required: &required,
            ledger: None,
            styles: None,
            plates: None,
            routes: None,
            media_repository: None,
            placeholders: None,
        },
    );
    let entry = report.entries.iter().find(|e| e.slug == slug).unwrap();
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
}

#[test]
fn a_seam_on_a_state_that_does_not_loop_is_refused() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let root = tempfile::tempdir().unwrap();
    let seams = BTreeMap::from([(AnimState::Attack, REPAIR)]);
    let refused = bake_with_a_repaired_idle(root.path(), &slug, &seams);
    assert!(
        matches!(
            refused,
            Err(ProvenanceError::Bake(BakerError::ValidationFailed { .. }))
        ),
        "{refused:?}"
    );
    assert!(!root.path().join(format!("textures/{slug}.png")).exists());
}

#[test]
fn bake_unit_videos_repairs_the_states_the_shipped_loop_policy_names() {
    let catalog = catalog();
    let slug = combat_identity(&catalog);
    let style = asset_baker::MediaStyle::load_for_catalog(&shipped_assets(), &catalog).unwrap();
    let idle_seam = style
        .loops
        .spec_for(&slug, AnimState::Idle)
        .and_then(|spec| spec.seam)
        .expect("the shipped policy repairs Idle");
    assert!(
        style
            .loops
            .spec_for(&slug, AnimState::Attack)
            .and_then(|spec| spec.seam)
            .is_none(),
        "Attack does not loop"
    );

    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let ramp = common::loop_clip::steady_ramp(31, 0.06);
    let idle = common::loop_clip::zoom_clip(&videos, &format!("{slug}_idle.mkv"), 160, &ramp);
    let attack = variant_clip(&videos, &format!("{slug}_attack.mp4"), "negate");
    let textures = root.path().join("textures");
    // The fixture clips are not shot on the matte key: the bundle declares the unit Opaque.
    let bundle = common::cli::bundle_with_opaque_clips(&[&slug]);
    let output = common::cli::baker_with_assets(bundle.path())
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
        .arg(&idle)
        .arg("--attack")
        .arg(&attack)
        .arg("--videos-dir")
        .arg(&videos)
        .arg("--output-dir")
        .arg(&textures)
        .args(["--legacy-veo", &format!("idle={LEGACY_COMMIT}")])
        .args(["--legacy-veo", &format!("attack={LEGACY_COMMIT}")])
        .args(["--size", "64", "--fps", "15"])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    let record = MediaProvenance::load(&provenance_path(&textures, &slug).unwrap()).unwrap();
    let seam = record.states[&AnimState::Idle].seam.expect("Idle repaired");
    assert_eq!(seam.sampling, FrameSampling::Loop);
    assert_eq!(seam.crossfade_frames, idle_seam.crossfade_frames);
    if idle_seam.scale_lock {
        assert!(seam.scale_permille.abs_diff(57) <= 5, "{seam:?}");
    }
    assert!(record.states[&AnimState::Attack].seam.is_none());
    assert!(text(&output).contains("seam repair"), "{}", text(&output));
}

#[test]
fn a_record_written_before_seam_repair_existed_still_loads() {
    let record = StateProvenance {
        clip: "x_idle.mp4".into(),
        clip_sha256: "0".repeat(64),
        start_frame: 0,
        frame_count: 8,
        origin: ClipOrigin::LegacyVeo {
            commit: LEGACY_COMMIT.into(),
        },
        bar_rgb: None,
        seam: None,
        decode: None,
        matte: None,
        media: None,
    };
    let text = ron::to_string(&record).unwrap();
    assert!(
        !text.contains("seam"),
        "no seam is written when none was done: {text}"
    );
    assert!(
        !text.contains("matte"),
        "no matte is written for a bake without one: {text}"
    );
    let loaded: StateProvenance = ron::from_str(&text).unwrap();
    assert_eq!(loaded, record);

    let repaired = StateProvenance {
        seam: Some(SeamRecord {
            sampling: FrameSampling::Loop,
            scale_permille: 61,
            crossfade_frames: 2,
            scale_lock: None,
        }),
        ..record
    };
    let text = ron::to_string(&repaired).unwrap();
    assert_eq!(ron::from_str::<StateProvenance>(&text).unwrap(), repaired);
}

/// A provenance record of the given format with one Idle state whose extra fields are `extra`.
fn record_text(format_version: u32, extra: &str) -> String {
    format!(
        r#"(
    format_version: {format_version},
    name: "fixture",
    atlas_sha256: "{a}",
    manifest_sha256: "{b}",
    bake: (frame_size: 512, fps: 15, max_frames_per_state: 10, ffmpeg_version: "ffmpeg version 7.1.5",
        framing: Letterbox(feather_permille: 30)),
    states: {{
        Idle: (
            clip: "fixture_idle.mp4",
            clip_sha256: "{c}",
            start_frame: 0,
            frame_count: 10,
            origin: LegacyVeo(commit: "{LEGACY_COMMIT}"),
            bar_rgb: None,
            {extra}
        ),
    }},
)"#,
        a = "a".repeat(64),
        b = "b".repeat(64),
        c = "c".repeat(64),
    )
}

/// Plan `2026-11-30-unit-matte-v2-and-glass-landing.md` D-10: format 1 records read with no
/// matte, the reviewed branch's format 2 records (`6d5a8fca`) read with their own matte, and
/// format 3 records round-trip `Keyed` and `Opaque`; every one of them passes the identity
/// check's format range.
#[test]
fn provenance_formats_one_two_and_three_all_read() {
    use asset_baker::matte::{LegacyMatteOutcome, OpaqueReason, StateMatte};
    let v1: MediaProvenance = ron::from_str(&record_text(1, "")).expect("format 1 reads");
    assert!(v1.states[&AnimState::Idle].matte.is_none());

    let v2 = record_text(
        2,
        r#"matte: Some((params_sha256: "6bf9", outcome: Matted(quality_rms_milli: 12, coverage_permille: 840))),"#,
    );
    let v2: MediaProvenance = ron::from_str(&v2).expect("format 2 reads");
    assert!(matches!(
        &v2.states[&AnimState::Idle].matte,
        Some(StateMatte::LegacyV2(legacy)) if legacy.outcome == LegacyMatteOutcome::Matted { quality_rms_milli: 12, coverage_permille: 840 }
    ));

    let keyed = record_text(
        3,
        r#"matte: Some(Keyed(spec_sha256: "s", key_oklab_milli: (660, 271, -49), noise_milli: 9, coverage_permille: 300)),"#,
    );
    let keyed: MediaProvenance = ron::from_str(&keyed).expect("format 3 reads");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.provenance.ron");
    keyed.save(&path).unwrap();
    assert_eq!(MediaProvenance::load(&path).unwrap(), keyed);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Keyed("));

    let opaque = record_text(3, "matte: Some(Opaque(reason: PerClipOpaque)),");
    let opaque: MediaProvenance = ron::from_str(&opaque).expect("format 3 Opaque reads");
    assert_eq!(
        opaque.states[&AnimState::Idle].matte,
        Some(StateMatte::Opaque {
            reason: OpaqueReason::PerClipOpaque
        })
    );
    assert_eq!(PROVENANCE_FORMAT_VERSION, 3);
}

// --- Media references (plan 2026-12-09-grey-backdrop-ml-matting, Amendment 7 §A7.5 (1)) ------

/// The committed plates fixture's plate set: its id and the SHA-256 of its `plates.ron`.
fn fixture_plate_set() -> (String, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plates/400b43dc651d109b");
    let plates = asset_baker::plates::record::load_plate_set(&dir).expect("the fixture loads");
    let record = std::fs::read(dir.join("plates.ron")).expect("plates.ron");
    (plates.record.plate_set_id(), sha256_hex(&record))
}

impl Fixture {
    /// Rewrites the provenance record with `change` applied to its Idle state.
    fn edit_idle(&self, change: impl FnOnce(&mut StateProvenance)) {
        let path = provenance_path(&self.textures(), &self.slug).expect("valid slug");
        let mut record = MediaProvenance::load(&path).expect("record");
        change(record.states.get_mut(&AnimState::Idle).expect("Idle"));
        record.save(&path).expect("save");
    }

    /// The fixture's entry when audited with `repository` declared.
    fn audited_with_repository(
        &self,
        repository: Option<&asset_baker::provenance::MediaRepository>,
    ) -> MediaAuditRecord {
        let required = self.required();
        self.entry(&audit_media(
            self.root.path(),
            &catalog(),
            &AuditInputs {
                required: &required,
                ledger: None,
                styles: None,
                plates: None,
                routes: None,
                media_repository: repository,
                placeholders: None,
            },
        ))
    }
}

fn is_media_invalid(reason: &UnverifiedReason) -> bool {
    matches!(reason, UnverifiedReason::MediaReferenceInvalid { state, .. } if state == "Idle")
}

/// A state whose record names its clip in the media repository verifies without the clip in
/// the bundle; each malformed field of the reference, and an undeclared repository, is named;
/// the same record without the reference and without the clip is `ClipUnreadable`, so a bake
/// that forgot `--media-source` cannot ship.
#[test]
fn a_state_that_names_its_media_verifies_without_its_clip_in_the_bundle() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let repository = asset_baker::provenance::MediaRepository::load(&shipped_assets())
        .expect("the shipped media repository loads");
    let clip = fixture.clip_name(AnimState::Idle);
    std::fs::remove_file(fixture.clip_path(AnimState::Idle)).expect("remove the clip");
    let reference = asset_baker::provenance::MediaReference {
        commit: "1".repeat(40),
        clip: format!("raw/videos_g3/{clip}"),
        plates: None,
        plates_record_sha256: None,
    };
    fixture.edit_idle(|state| state.media = Some(reference.clone()));
    let entry = fixture.audited_with_repository(Some(&repository));
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
    assert_unverified(&fixture.audited_with_repository(None), is_media_invalid);

    let broken: [fn(&mut asset_baker::provenance::MediaReference); 5] = [
        |m| m.commit = "not a commit".into(),
        |m| m.clip = "raw/videos_g3/another_idle.mp4".into(),
        |m| m.clip = "/raw/videos_g3/x.mp4".into(),
        |m| m.plates = Some("plates/g3/x/0123456789abcdef".into()),
        |m| m.plates_record_sha256 = Some("e".repeat(64)),
    ];
    for change in broken {
        let mut malformed = reference.clone();
        change(&mut malformed);
        fixture.edit_idle(|state| state.media = Some(malformed));
        assert_unverified(
            &fixture.audited_with_repository(Some(&repository)),
            is_media_invalid,
        );
    }

    fixture.edit_idle(|state| state.media = None);
    assert_unverified(
        &fixture.audited_with_repository(Some(&repository)),
        |reason| {
            matches!(
                reason,
                UnverifiedReason::ClipUnreadable {
                    slot: SliceKey::Action(AnimState::Idle),
                    ..
                }
            )
        },
    );
}

/// A plated state's reference names the plates fixture's set at
/// `plates/<generation>/<clip stem>/<plate-set id>` with its `plates.ron` hash; any other path,
/// or a missing hash, is `MediaReferenceInvalid`.
#[test]
fn a_plated_reference_must_name_its_plate_set_under_its_generation() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let repository = asset_baker::provenance::MediaRepository::load(&shipped_assets())
        .expect("the shipped media repository loads");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plates/400b43dc651d109b");
    let plates = asset_baker::plates::record::load_plate_set(&dir).expect("the fixture loads");
    let (id, record_sha256) = fixture_plate_set();
    let clip = fixture.clip_name(AnimState::Idle);
    let stem = clip.trim_end_matches(".mp4").to_string();
    let spec = asset_baker::MediaStyle::load(&shipped_assets())
        .expect("the shipped style loads")
        .plates;
    let matte = asset_baker::StateMatte::Plates {
        plates_sha256: plates.record.plates_sha256.clone(),
        plate_set_id: id.clone(),
        tool: Box::new(plates.record.tool.clone()),
        alpha_source: Box::new(plates.record.alpha_source.clone()),
        params_sha256: spec.params_sha256(),
        backdrop_srgb8: plates.record.backdrop.srgb8,
        checks: asset_baker::plates::checks::PlatesChecks {
            backdrop_delta_srgb8: 0,
            noise_milli: 0,
            cut_subject_ppm: 0,
            cut_subject_region: None,
            stray_veil_ppm: 0,
            stray_veil_region: None,
            far_transparent_ppm: 0,
            kept_backdrop_ppm: 0,
            coverage_min_permille: 0,
            coverage_max_permille: 0,
            core_hole: None,
        },
        model_input_sha256: plates.record.source.model_input_sha256.clone(),
        algorithm_version: Some(asset_baker::plates::PLATES_ALGORITHM_VERSION),
    };
    let well_formed = asset_baker::provenance::MediaReference {
        commit: "2".repeat(40),
        clip: format!("raw/videos_g3/{clip}"),
        plates: Some(format!("plates/g3/{stem}/{id}")),
        plates_record_sha256: Some(record_sha256),
    };
    let audited = |reference: asset_baker::provenance::MediaReference| {
        fixture.edit_idle(|state| {
            state.origin = ClipOrigin::ExternalClip {
                generator: "Flow".into(),
                model: "Omni".into(),
                prompt_sha256: None,
                prompt_variant: None,
                keyframe_sha256: None,
                last_frame_sha256: None,
                style_version: Some("g3".into()),
                ledger_line: None,
            };
            state.matte = Some(matte.clone());
            state.media = Some(reference);
        });
        fixture
            .audited_with_repository(Some(&repository))
            .unverified
    };
    let reasons = audited(well_formed.clone());
    assert!(!reasons.iter().any(is_media_invalid), "{reasons:?}");
    for plates in [
        Some(format!("plates/g2/{stem}/{id}")),
        Some(format!("plates/g3/{stem}/0000000000000000")),
        Some(format!("plates/g3/other_idle/{id}")),
        None,
    ] {
        let reasons = audited(asset_baker::provenance::MediaReference {
            plates,
            ..well_formed.clone()
        });
        assert!(reasons.iter().any(is_media_invalid), "{reasons:?}");
    }
    let reasons = audited(asset_baker::provenance::MediaReference {
        plates_record_sha256: None,
        ..well_formed
    });
    assert!(reasons.iter().any(is_media_invalid), "{reasons:?}");
}

// --- Damaged slices (plan 2026-12-16-damaged-media-state, D-1) ---------------------------------

/// A record with a damaged slice writes it under `damaged`, reads back equal, and walks it
/// between the states and the morphs; a record without one writes no `damaged` at all.
#[test]
fn a_record_with_a_damaged_slice_round_trips() {
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let path = provenance_path(&fixture.textures(), &fixture.slug).expect("valid slug");
    let plain = std::fs::read_to_string(&path).expect("record text");
    assert!(!plain.contains("damaged"), "{plain}");

    let fixture = fixture.with_damaged_idle();
    let text = std::fs::read_to_string(&path).expect("record text");
    assert!(text.contains("damaged: {"), "{text}");
    let loaded = MediaProvenance::load(&path).expect("parses");
    assert_eq!(loaded.damaged.len(), 1);
    assert_eq!(
        loaded.damaged[&AnimState::Idle].clip,
        format!("{}_damaged.mp4", fixture.slug)
    );
    let directory = tempfile::tempdir().expect("tempdir");
    let copy = directory.path().join("copy.provenance.ron");
    loaded.save(&copy).expect("save");
    assert_eq!(std::fs::read_to_string(&copy).expect("copy text"), text);
    assert_eq!(MediaProvenance::load(&copy).expect("copy parses"), loaded);
    let slots: Vec<SliceKey> = loaded.slices().map(|(slot, _)| slot).collect();
    assert_eq!(
        slots,
        vec![
            SliceKey::Action(AnimState::Idle),
            SliceKey::Action(AnimState::Walk),
            SliceKey::Action(AnimState::Attack),
            SliceKey::Damaged(AnimState::Idle),
        ]
    );
    assert_eq!(
        loaded.slice(SliceKey::Damaged(AnimState::Idle)),
        loaded.damaged.get(&AnimState::Idle)
    );
    assert_eq!(loaded.slice(SliceKey::Damaged(AnimState::Walk)), None);
}

/// Every committed provenance record re-serialises to its exact bytes, so the `damaged` map
/// (empty in each) changes no record and no hash that pins one (plan R5, stop rule S-2).
#[test]
fn every_shipped_provenance_record_keeps_its_bytes() {
    let textures = shipped_assets().join("textures");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&textures)
        .expect("assets/textures is readable")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".provenance.ron"))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no shipped provenance record was found");
    let directory = tempfile::tempdir().expect("tempdir");
    for path in paths {
        let text = std::fs::read_to_string(&path).expect("record text");
        let record = MediaProvenance::load(&path).expect("the shipped record loads");
        assert!(record.damaged.is_empty(), "{}", path.display());
        let copy = directory.path().join("copy.provenance.ron");
        record.save(&copy).expect("save");
        assert_eq!(
            std::fs::read_to_string(&copy).expect("copy text"),
            text,
            "{} must keep its bytes",
            path.display()
        );
    }
}

/// The audit checks a packed damaged slice like a state: it verifies as baked, and a changed
/// damaged clip, a damaged slice missing from the record and one missing from the manifest are
/// each named by the slot `Damaged Idle`.
#[test]
fn the_audit_checks_a_damaged_slice_like_a_state() {
    let fixture = Fixture::new(&combat_identity(&catalog())).with_damaged_idle();
    let entry = fixture.audited();
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");

    std::fs::write(fixture.damaged_clip_path(), "another damaged clip").expect("clip");
    let entry = fixture.audited();
    assert_unverified(&entry, |reason| {
        matches!(
            reason,
            UnverifiedReason::ClipHashMismatch {
                slot: SliceKey::Damaged(AnimState::Idle),
                ..
            }
        )
    });
    assert!(
        entry
            .unverified
            .iter()
            .any(|reason| reason.to_string().starts_with("Damaged Idle: clip")),
        "{:?}",
        entry.unverified
    );
    fixture.seal();

    let path = provenance_path(&fixture.textures(), &fixture.slug).expect("valid slug");
    let mut record = MediaProvenance::load(&path).expect("record");
    let damaged = record
        .damaged
        .remove(&AnimState::Idle)
        .expect("damaged Idle");
    record.save(&path).expect("save");
    assert_unverified(&fixture.audited(), |reason| {
        *reason
            == UnverifiedReason::UnrecordedAction {
                slot: SliceKey::Damaged(AnimState::Idle),
            }
    });

    record.damaged.insert(AnimState::Walk, damaged);
    record.save(&path).expect("save");
    assert_unverified(&fixture.audited(), |reason| {
        *reason
            == UnverifiedReason::RecordedActionMissingFromAtlas {
                slot: SliceKey::Damaged(AnimState::Walk),
            }
    });
}

/// `verify-media`'s reference form covers a damaged slot: a damaged slice that names its clip
/// in the media repository verifies without the clip in the bundle, its paths are among those
/// `verify-media` checks out, and a malformed reference is named `Damaged Idle`.
#[test]
fn a_damaged_slice_that_names_its_media_is_checked_by_reference() {
    let fixture = Fixture::new(&combat_identity(&catalog())).with_damaged_idle();
    let repository = asset_baker::provenance::MediaRepository::load(&shipped_assets())
        .expect("the shipped media repository loads");
    let clip = format!("{}_damaged.mp4", fixture.slug);
    std::fs::remove_file(fixture.damaged_clip_path()).expect("remove the clip");
    let reference = asset_baker::provenance::MediaReference {
        commit: "1".repeat(40),
        clip: format!("raw/videos_g3/{clip}"),
        plates: None,
        plates_record_sha256: None,
    };
    let path = provenance_path(&fixture.textures(), &fixture.slug).expect("valid slug");
    let mut record = MediaProvenance::load(&path).expect("record");
    record
        .damaged
        .get_mut(&AnimState::Idle)
        .expect("damaged Idle")
        .media = Some(reference.clone());
    record.save(&path).expect("save");
    let entry = fixture.audited_with_repository(Some(&repository));
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");

    let paths = asset_baker::media_verify::referenced_paths(
        std::slice::from_ref(&record),
        &fixture.textures(),
    )
    .expect("the paths are listed");
    assert!(
        paths.contains(&(reference.commit.clone(), reference.clip.clone())),
        "{paths:?}"
    );
    let records = asset_baker::media_verify::media_records(&fixture.textures(), &[])
        .expect("the fixture's records load");
    assert_eq!(records.len(), 1, "the atlas is found by its damaged slice");
    assert!(asset_baker::rebake::slices(&record)
        .iter()
        .any(|(slot, _)| *slot == SliceKey::Damaged(AnimState::Idle)));

    record
        .damaged
        .get_mut(&AnimState::Idle)
        .expect("damaged Idle")
        .media = Some(asset_baker::provenance::MediaReference {
        commit: "not a commit".into(),
        ..reference
    });
    record.save(&path).expect("save");
    assert_unverified(
        &fixture.audited_with_repository(Some(&repository)),
        |reason| {
            matches!(reason, UnverifiedReason::MediaReferenceInvalid { state, .. }
                if state == "Damaged Idle")
        },
    );
}

// --- The shipped bundle -------------------------------------------------------------------

#[test]
fn the_shipped_required_set_names_catalog_identities() {
    let set = RequiredSet::load(
        &shipped_assets().join(asset_baker::provenance::REQUIRED_SET_FILE),
        &catalog(),
    )
    .expect("the shipped required set loads");
    assert!(set
        .identities
        .iter()
        .any(|identity| identity.tier == Tier::Required));
}

#[test]
fn every_shipped_provenance_file_verifies() {
    let catalog = catalog();
    let required = RequiredSet::load(
        &shipped_assets().join(asset_baker::provenance::REQUIRED_SET_FILE),
        &catalog,
    )
    .unwrap();
    // Clips generated by the pipeline (`Veo` origins) verify only against the committed ledger,
    // as `audit-media --ledger docs/evidence/veo/ledger.jsonl` does.
    let ledger = read_ledger_numbered(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/veo/ledger.jsonl"),
    )
    .expect("the committed ledger parses");
    assert!(!ledger.is_empty(), "the committed ledger was found");
    let shipped_style =
        asset_baker::MediaStyle::load(&shipped_assets()).expect("the shipped style loads");
    let shipped_repository = asset_baker::provenance::MediaRepository::load(&shipped_assets())
        .expect("the shipped media repository loads");
    let placeholders = asset_baker::placeholders::PlaceholderList::load(
        &shipped_assets().join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE),
        &catalog,
        &required,
    )
    .expect("the shipped placeholder list loads");
    let report = audit_media(
        &shipped_assets(),
        &catalog,
        &AuditInputs {
            required: &required,
            ledger: Some(&ledger),
            styles: Some(&shipped_style.style),
            plates: Some(&shipped_style.plates),
            routes: Some(&shipped_style.routes),
            media_repository: Some(&shipped_repository),
            placeholders: Some(&placeholders),
        },
    );
    let textures = shipped_assets().join("textures");
    let with_provenance: Vec<&MediaAuditRecord> = report
        .entries
        .iter()
        .filter(|entry| provenance_path(&textures, &entry.slug).unwrap().is_file())
        .collect();
    assert!(!with_provenance.is_empty(), "WP2 re-bakes two identities");
    for entry in with_provenance {
        let only_missing_actions = entry
            .unverified
            .iter()
            .all(|reason| matches!(reason, UnverifiedReason::PublishedActionMissing { .. }));
        // An interim placeholder's record (plan 2026-12-15-swarm-playable D-3) passes every
        // check but is never `Verified`.
        let interim = entry.placeholder_donor.is_some()
            && entry.status == MediaAuditStatus::InterimPlaceholder
            && entry.unverified.is_empty();
        assert!(
            entry.status == MediaAuditStatus::Verified
                || interim
                || (entry.status == MediaAuditStatus::LegacyUnverified && only_missing_actions),
            "{entry:?}"
        );
    }
    assert!(report
        .entries
        .iter()
        .any(|entry| entry.status == MediaAuditStatus::Verified));
    // Every shipped mode atlas verifies too: its clips match (or, for a retained interim
    // placeholder whose clips left the bundle, are named as unchecked), cite their download
    // lines, and none has a standing review rejection in the ledger.
    assert!(!report.mode_entries.is_empty(), "WP13 ships mode atlases");
    for entry in &report.mode_entries {
        assert!(entry.unverified.is_empty(), "{}", entry.summary());
        match entry.status {
            MediaAuditStatus::Verified => assert!(entry.unchecked.is_empty(), "{entry:?}"),
            MediaAuditStatus::InterimPlaceholder => {
                assert!(entry.placeholder_authority.is_some(), "{entry:?}");
                assert!(!entry.unchecked.is_empty(), "{entry:?}");
                assert!(
                    report
                        .not_checked_here
                        .iter()
                        .any(|line| line.starts_with(&format!("{}:", entry.atlas))),
                    "the report says what it did not check: {:?}",
                    report.not_checked_here
                );
            }
            other => panic!("{}: {other:?}", entry.atlas),
        }
    }
    assert!(
        report.not_checked_here[0].contains("verify-media"),
        "{:?}",
        report.not_checked_here
    );
}

#[test]
fn a_strict_audit_fails_on_an_unverified_mode_atlas() {
    let report = |unverified: Vec<UnverifiedReason>| MediaAuditReport {
        format_version: 5,
        digest_algorithm: "BLAKE3-256 lowercase hex",
        strict_accepted: true,
        ledger_supplied: true,
        concept_failure: None,
        entries: Vec::new(),
        duplicate_groups: Vec::new(),
        mode_entries: vec![asset_baker::media_audit::ModeAuditRecord::graded(
            "unit-mode".into(),
            unverified,
            None,
        )],
        companion_entries: Vec::new(),
        placeholder_problems: Vec::new(),
        not_checked_here: Vec::new(),
    };
    assert!(report(Vec::new()).require_verified().is_ok());
    let rejected = report(vec![UnverifiedReason::ModeClipRejected {
        slot: SliceKey::Morph(asset_baker::Morph::Enter),
    }]);
    match rejected.require_verified() {
        Err(MediaAuditError::Unverified { identities }) => {
            assert_eq!(identities.len(), 1);
            assert!(identities[0].contains("unit-mode"), "{identities:?}");
            assert!(identities[0].contains("not withdrawn"), "{identities:?}");
        }
        other => panic!("{other:?}"),
    }
    let json = serde_json::to_string(&rejected.mode_entries[0]).unwrap();
    assert!(json.contains("\"reason\":\"ModeClipRejected\""), "{json}");
    assert!(json.contains("\"slot\":\"enter\""), "{json}");
}

/// Committed provenance records written before letterboxing name no framing and no bar colour,
/// and each loads as a centre crop without bars (plan `2026-11-04-veo-letterbox-bake.md`, D-5).
/// Records baked since (batch 1 onwards) name their framing and are not checked here. The last
/// such shipped record (`pulse_bot`'s slate atlas, replaced by its g3 bake in grey matting
/// WP-H4b) is kept byte for byte under `tests/fixtures/provenance/`, so the claim keeps a
/// subject once the bundle holds none.
#[test]
fn committed_records_without_framing_load_as_centre_crops() {
    let textures = shipped_assets().join("textures");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/provenance");
    let mut records = 0;
    let entries = std::fs::read_dir(&textures)
        .unwrap()
        .chain(std::fs::read_dir(&fixtures).unwrap());
    for entry in entries {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with(".provenance.ron") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if text.contains("framing") {
            continue;
        }
        assert!(!text.contains("bar_rgb"), "{}", path.display());
        let record = MediaProvenance::load(&path).expect("a version 1 record loads");
        assert_eq!(record.format_version, 1);
        assert_eq!(record.bake.framing, BakeFraming::CenterCrop);
        assert!(record.states.values().all(|state| state.bar_rgb.is_none()));
        assert!(record.states.values().all(|state| state.matte.is_none()));
        records += 1;
    }
    assert!(records > 0, "the bundle has committed provenance records");
}

#[test]
fn strict_cli_audit_fails_naming_the_unverified_required_identities() {
    let catalog = catalog();
    let required = RequiredSet::load(
        &shipped_assets().join(asset_baker::provenance::REQUIRED_SET_FILE),
        &catalog,
    )
    .unwrap();
    let out = tempfile::tempdir().unwrap();
    let output = baker()
        .args(["audit-media", "--strict", "--report"])
        .arg(out.path().join("audit.json"))
        .output()
        .expect("run baker");
    assert!(!output.status.success(), "{}", text(&output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.path().join("audit.json")).unwrap()).unwrap();
    for identity in &required.identities {
        let status = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["slug"] == identity.slug.as_str())
            .map(|entry| entry["status"].as_str().unwrap().to_string())
            .unwrap();
        assert_eq!(
            stderr.contains(&identity.slug),
            status != "Verified",
            "{}: {status}\n{stderr}",
            identity.slug
        );
    }
}

// --- T-9: byte identity of the canonical decode (plan 2026-11-30-unit-matte-v2, D-1, D-10) ---

mod t9 {
    use super::*;
    use asset_baker::canonical_decode::{verify_decoded, DecodeError, DecodedSource};
    use asset_baker::ffmpeg_importer::bake_repaired_action_videos;

    const FFMPEG: &str = "/usr/bin/ffmpeg";

    /// A temporary clip of a Veo clip's shape (`common::loop_clip::veo_shaped_clip`), made once
    /// per test process: the review hard unit's real clip this test once read left the bundle
    /// with `assets/videos/` (owner decision of 2026-12-16). T-9 checks the decoder's byte
    /// identity, which depends on the clip's shape and tags, not on its picture.
    fn hard_unit_clip() -> PathBuf {
        static CLIP: std::sync::OnceLock<(tempfile::TempDir, PathBuf)> = std::sync::OnceLock::new();
        CLIP.get_or_init(|| {
            let dir = tempfile::tempdir().expect("tempdir");
            let clip = common::loop_clip::veo_shaped_clip(dir.path(), "t9_idle.mp4");
            (dir, clip)
        })
        .1
        .clone()
    }

    /// Bakes the clip as Idle with a scale-locked seam repair (the supersampled decode) and as
    /// Attack without one, letterboxed at 256 px, and returns the atlas bytes and the bake.
    fn bake(dir: &Path) -> (Vec<u8>, asset_baker::FramedBake) {
        let clip = hard_unit_clip();
        let spec = FrameSpec {
            size: 256,
            fps: 15,
            framing: BakeFraming::Letterbox {
                feather_permille: 30,
            },
            budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
        };
        let clips = [
            (AnimState::Idle, clip.as_path()),
            (AnimState::Attack, clip.as_path()),
        ];
        let seams = BTreeMap::from([(AnimState::Idle, REPAIR)]);
        let bake =
            bake_repaired_action_videos("t9", &clips, dir, spec, &seams).expect("bake succeeds");
        (std::fs::read(dir.join("t9.png")).expect("atlas"), bake)
    }

    #[test]
    fn t9_two_bakes_are_identical_and_a_fresh_decode_matches_the_record() {
        let (first_dir, second_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (first, first_bake) = bake(first_dir.path());
        let (second, second_bake) = bake(second_dir.path());
        assert!(first == second, "two bakes of one clip differ");
        assert_eq!(first_bake.decode, second_bake.decode);
        let record = &first_bake.decode[&AnimState::Idle];
        // Both states decode the same clip; the record does not depend on the geometry.
        assert_eq!(record, &first_bake.decode[&AnimState::Attack]);
        assert_eq!(
            record.source,
            DecodedSource::Yuv {
                matrix: asset_baker::canonical_decode::yuv::YuvMatrix::Bt601,
                range: asset_baker::canonical_decode::yuv::YuvRange::Limited,
                matrix_tagged: true,
            }
        );
        verify_decoded(Path::new(FFMPEG), &hard_unit_clip(), record).expect("no decode drift");
    }

    #[test]
    fn t9_a_decode_that_does_not_match_its_record_names_both_decoders() {
        let (_, bake) = bake(tempfile::tempdir().unwrap().path());
        let mut record = bake.decode[&AnimState::Attack].clone();
        record.decoded_sha256 = "0".repeat(64);
        record.decoder = "ffmpeg version n0.0-recorded".into();
        match verify_decoded(Path::new(FFMPEG), &hard_unit_clip(), &record) {
            Err(BakerError::Decode(error)) => match *error {
                DecodeError::DecodedHashMismatch {
                    recorded,
                    actual,
                    recorded_decoder,
                    current_decoder,
                    ..
                } => {
                    assert_eq!(recorded, "0".repeat(64));
                    assert_eq!(actual, bake.decode[&AnimState::Attack].decoded_sha256);
                    assert_eq!(recorded_decoder, "ffmpeg version n0.0-recorded");
                    assert!(current_decoder.starts_with("ffmpeg version"));
                }
                other => panic!("expected a hash mismatch, got {other}"),
            },
            other => panic!("expected a hash mismatch, got {other:?}"),
        }
    }
}

/// T-MH9 (plan `2026-12-17-mode-handin-v2.md`, D-7): a reframe record's `picture`, the
/// reframed start picture's path in the media repository, round-trips through a saved record
/// and is absent from a record without it (every shipped record keeps its bytes:
/// `every_shipped_provenance_record_keeps_its_bytes`); `verify-media` lists it among the paths
/// to check out at the slices' commit, passes with the recorded bytes there, and fails on other
/// bytes or a missing picture.
#[test]
fn t_mh9_a_reframed_picture_in_the_media_repository_round_trips_and_is_verified_there() {
    use asset_baker::media_verify::{referenced_paths, verify_media, MediaVerifyRequest};
    use asset_baker::provenance::{MediaReference, ReframeRecord};
    let fixture = Fixture::new(&combat_identity(&catalog()));
    let path = provenance_path(&fixture.textures(), &fixture.slug).expect("valid slug");
    let mut record = MediaProvenance::load(&path).expect("record");
    let saved_text = |record: &MediaProvenance| {
        record.save(&path).expect("save");
        assert_eq!(&MediaProvenance::load(&path).expect("reload"), record);
        std::fs::read_to_string(&path).expect("record text")
    };
    let commit = "2".repeat(40);
    let picture = format!("raw/keyframes_g3/{}-mode_reframed_idle.png", fixture.slug);
    let bytes = b"the reframed start picture".to_vec();
    let reframe = ReframeRecord {
        scale_permille: 700,
        picture_feather_permille: 60,
        picture_sha256: sha256_hex(&bytes),
        picture: None,
    };
    record.bake.reframe = Some(reframe.clone());
    assert!(
        !saved_text(&record).contains("picture:"),
        "absent, not None"
    );
    record.bake.reframe = Some(ReframeRecord {
        picture: Some(picture.clone()),
        ..reframe
    });
    assert!(saved_text(&record).contains(&format!("picture: Some(\"{picture}\")")));

    // The picture is checked at the commit the atlas's slices name.
    let idle = record.states.get_mut(&AnimState::Idle).expect("Idle");
    idle.media = Some(MediaReference {
        commit: commit.clone(),
        clip: format!("raw/videos_g3/{}", idle.clip),
        plates: None,
        plates_record_sha256: None,
    });
    saved_text(&record);
    let paths = referenced_paths(std::slice::from_ref(&record), &fixture.textures())
        .expect("the referenced paths are listed");
    assert!(
        paths.contains(&(commit.clone(), picture.clone())),
        "{paths:?}"
    );

    let checkouts = tempfile::tempdir().expect("tempdir");
    let at_commit = checkouts.path().join(&commit).join(&picture);
    std::fs::create_dir_all(at_commit.parent().expect("a parent")).expect("dirs");
    let textures = fixture.textures();
    let reframe_failures = || {
        let verdicts = verify_media(
            std::slice::from_ref(&record),
            &MediaVerifyRequest {
                textures_dir: &textures,
                checkouts: checkouts.path(),
                ffmpeg: Path::new("/usr/bin/ffmpeg"),
                rebake: None,
                gpu: None,
            },
        )
        .expect("the verification runs");
        verdicts[0]
            .failures
            .iter()
            .filter(|failure| failure.starts_with("reframe: "))
            .cloned()
            .collect::<Vec<_>>()
    };
    std::fs::write(&at_commit, &bytes).expect("picture");
    assert_eq!(reframe_failures(), Vec::<String>::new());
    std::fs::write(&at_commit, b"another picture").expect("picture");
    let wrong = reframe_failures();
    assert!(
        wrong.len() == 1 && wrong[0].contains(&format!("'{picture}' hashes")),
        "{wrong:?}"
    );
    std::fs::remove_file(&at_commit).expect("remove");
    assert_eq!(reframe_failures().len(), 1, "a missing picture fails");
}
