//! Read-only, stable-order audit of exact catalog media, its provenance and content duplication.
//!
//! # Responsibility
//! For every catalog identity, admits its own atlas pair with the exact loader and classifies
//! it: missing, malformed, a byte copy of the concept atlas, verified, or legacy (unverified,
//! with every reason). `Verified` means the provenance record (`provenance`) matches the
//! committed atlas, manifest and clips (or, for a state that names its media in the media
//! repository, a well-formed reference to it), every published action has its own frame range from its
//! own clip, no range repeats a concept frame, and every paid clip has its ledger line
//! (plan `docs/plans/2026-11-04-phase-8-5-veo-media.md`, D-6). Every shipped mode atlas
//! (`<slug>-<mode>`, plan `docs/plans/2026-11-09-effect-visualization.md` WP13) is checked the
//! same way against its record and the ledger, including that no clip it ships has a standing
//! review rejection ([`verify_mode_provenance`]).
//!
//! # How it fits
//! `asset_baker audit-media` writes the report and, with `--strict`, fails unless every
//! identity of the data-defined required set (`media/required_set.ron`) is `Verified` and every
//! shipped mode atlas verifies.
//! Identities outside the set are reported, never failed. The client builds the same records
//! without provenance checks ([`MediaAuditRecord::loaded`]) for its own diagnostics.
//!
//! # Invariants
//! - Structural availability and provenance are separate; no status claims artistic approval.
//! - Nothing is rewritten, re-baked or guessed from a file name; FFmpeg is never run.
//! - Entries are sorted by slug; every reason is kept.
//! - An interim placeholder (plan `docs/plans/2026-12-15-swarm-playable.md`, D-3) is graded
//!   [`MediaAuditStatus::InterimPlaceholder`] when its record passes every check and its donor
//!   is `Verified`, and never `Verified`. `--strict` also requires every installed placeholder
//!   and every listed one to be so ([`MediaAuditReport::placeholder_problems`]).
//! - The bundle holds no clips (owner decision of 2026-12-16: `assets/videos/` was removed; the
//!   clips live in the media repository). A state that names its clip in the media repository is
//!   checked here only for the form of its reference; a mode atlas listed in `mode_atlases` of
//!   the placeholder list (a retained interim placeholder) is checked in everything but its
//!   absent clips' bytes and graded `InterimPlaceholder`. Neither is skipped silently: the report
//!   says, in [`MediaAuditReport::not_checked_here`] and each mode entry's `unchecked`, what this
//!   audit did not verify and what verifies it instead.

use crate::ledger::NumberedRecord;
use crate::manifest::damaged_companion_name;
use crate::media::{has_companion, media_paths};
use crate::media::{load_unit_media, LoadedUnitMedia, MediaLoadError, UnitMediaFiles};
use crate::mode_media::{load_stances, ModeAtlasId};
use crate::placeholders::PlaceholderList;
use crate::provenance::{
    frame_hashes, provenance_path, retained_clips, verify_companion_verdict,
    verify_mode_provenance, verify_provenance_verdict, MediaProvenance, ModeVerifyContext,
    ProvenanceVerdict, RequiredSet, Tier, UnverifiedReason, VerifyContext,
};
use crate::published_actions::publishable_actions;
use crate::FlipbookAtlasMeta;
use serde::Serialize;
use sim_core::UnitCatalog;
use sim_types::AnimState;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
};

/// Failure to publish audit evidence or satisfy strict media acceptance.
#[derive(Debug, thiserror::Error)]
pub enum MediaAuditError {
    /// Report output could not be created or fully written; existing reports are never overwritten.
    #[error("cannot write media audit {path}: {source}")]
    Io {
        /// Requested report destination.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// The report could not be serialized before file creation.
    #[error("cannot serialize media audit {path}: {source}")]
    Serialization {
        /// Requested report destination.
        path: PathBuf,
        /// Serialization failure.
        #[source]
        source: serde_json::Error,
    },
    /// Identities of the required set are not verified, or interim placeholders are not
    /// graded `InterimPlaceholder` (plan `2026-12-15-swarm-playable.md`, D-3).
    #[error("strict media audit failed: {} identit{} not accepted: {}", identities.len(), if identities.len() == 1 { "y is" } else { "ies are" }, identities.join("; "))]
    Unverified {
        /// One `<slug> (<status>): <reasons>` line per unverified required identity, and one
        /// line per placeholder problem.
        identities: Vec<String>,
    },
}

/// Explicit audit result; no variant claims artistic approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MediaAuditStatus {
    /// Own files match a provenance record that passed every check (see the module docs).
    Verified,
    /// Own files are an interim placeholder (plan `2026-12-15-swarm-playable.md`, D-3): a
    /// byte copy of a `Verified` donor's atlas, listed in `media/interim_placeholders.ron`,
    /// whose record passed every check. Never final media, and never `Verified`.
    InterimPlaceholder,
    /// Own files are structurally valid but lack verified build provenance.
    LegacyUnverified,
    /// Own PNG bytes exactly duplicate the explicitly named concept atlas.
    KnownConceptDuplicate,
    /// A required own-file member is absent.
    MissingAsset,
    /// The own-file pair is unreadable or fails structural admission.
    MalformedAsset,
}

/// One catalog identity's inspectable availability and provenance evidence.
#[derive(Debug, Clone, Serialize)]
pub struct MediaAuditRecord {
    /// External catalog identity; records are sorted by this field.
    pub slug: String,
    /// Availability/provenance outcome, independent of artistic judgment.
    pub status: MediaAuditStatus,
    /// Exact-path failure, when structural admission failed.
    pub failure: Option<String>,
    /// BLAKE3 digest of the encoded PNG bytes actually decoded, if admitted from the PNG.
    pub png_digest: Option<String>,
    /// SHA-256 of the PNG master named by the GPU file, if admitted from its KTX2 (plan
    /// `2026-12-16-flipbook-media-memory.md` WP2); absent from the JSON otherwise, so reports
    /// of PNG admissions keep their exact text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master_sha256: Option<String>,
    /// BLAKE3 digest of the actual parsed metadata buffer, if admitted.
    pub metadata_digest: Option<String>,
    /// Full decoded strip dimensions in pixels, if admitted.
    pub dimensions: Option<[u32; 2]>,
    /// Observed min/max alpha; opaque pixels are reported, never replaced.
    pub alpha_range: Option<[u8; 2]>,
    /// Explicitly present action slices, in enum order.
    pub actions: Vec<AnimState>,
    /// Groups of action names sharing the same frame range, for review.
    pub shared_action_ranges: Vec<Vec<AnimState>>,
    /// Why a loaded identity is not `Verified`; empty when it is, or when provenance was not
    /// checked (client diagnostics, missing or malformed media, concept copies).
    pub unverified: Vec<UnverifiedReason>,
    /// The identity's tier in the required set, if the set lists it.
    pub required_tier: Option<Tier>,
    /// The donor named by the identity's record when it is an interim placeholder's, whether
    /// or not it passed; `None` for a real record or when provenance was not checked.
    pub placeholder_donor: Option<String>,
}

/// The admitted facts of one identity's media that its audit record reports.
struct AdmittedEvidence<'a> {
    metadata: &'a FlipbookAtlasMeta,
    strip_height: u32,
    png_digest: &'a str,
    metadata_digest: &'a str,
    alpha_range: [u8; 2],
}

impl MediaAuditRecord {
    /// Builds evidence from bytes admitted by the exact loader, without provenance checks;
    /// `concept_digest` is supplied only from successfully read explicit concept PNG bytes.
    #[must_use]
    pub fn loaded(slug: &str, media: &LoadedUnitMedia, concept_digest: Option<&str>) -> Self {
        Self::admitted(
            slug,
            &AdmittedEvidence {
                metadata: &media.metadata,
                strip_height: media.strip_height,
                png_digest: &media.png_digest,
                metadata_digest: &media.metadata_digest,
                alpha_range: media.alpha_range,
            },
            concept_digest,
        )
    }

    /// Builds the same evidence as [`Self::loaded`] for an identity whose PNG bytes were read
    /// but not decoded again because another identity's PNG with the same digest already was:
    /// `alpha_range` is that decode's, which the identical bytes share.
    #[must_use]
    pub fn loaded_shared(
        slug: &str,
        files: &UnitMediaFiles,
        alpha_range: [u8; 2],
        concept_digest: Option<&str>,
    ) -> Self {
        Self::admitted(
            slug,
            &AdmittedEvidence {
                metadata: &files.metadata,
                strip_height: files.strip_height,
                png_digest: &files.png_digest,
                metadata_digest: &files.metadata_digest,
                alpha_range,
            },
            concept_digest,
        )
    }

    fn admitted(slug: &str, media: &AdmittedEvidence<'_>, concept_digest: Option<&str>) -> Self {
        let mut ranges: BTreeMap<(u32, u32), Vec<AnimState>> = BTreeMap::new();
        for (&action, slice) in &media.metadata.actions {
            ranges
                .entry((slice.start_frame, slice.frame_count))
                .or_default()
                .push(action);
        }
        Self {
            slug: slug.into(),
            status: if concept_digest == Some(media.png_digest) {
                MediaAuditStatus::KnownConceptDuplicate
            } else {
                MediaAuditStatus::LegacyUnverified
            },
            failure: None,
            png_digest: Some(media.png_digest.to_owned()),
            master_sha256: None,
            metadata_digest: Some(media.metadata_digest.to_owned()),
            dimensions: Some([media.metadata.frame_width, media.strip_height]),
            alpha_range: Some(media.alpha_range),
            actions: media.metadata.actions.keys().copied().collect(),
            shared_action_ranges: ranges
                .into_values()
                .filter(|range| range.len() > 1)
                .collect(),
            unverified: Vec::new(),
            required_tier: None,
            placeholder_donor: None,
        }
    }

    /// Builds evidence for an identity admitted from its GPU file
    /// ([`crate::gpu_media::read_unit_gpu_media`]), without provenance checks: the master's
    /// SHA-256 stands where a PNG admission records the PNG's BLAKE3 digest, and no alpha range
    /// is reported, since no texel is decoded on the CPU. `concept_master` is the concept
    /// atlas's master SHA-256 when it too was admitted from its GPU file; equal masters mark a
    /// concept copy.
    #[must_use]
    pub fn loaded_gpu(
        slug: &str,
        files: &crate::gpu_media::UnitGpuMediaFiles,
        concept_master: Option<&str>,
    ) -> Self {
        let manifest = &files.manifest;
        let mut record = Self::admitted(
            slug,
            &AdmittedEvidence {
                metadata: &manifest.metadata,
                strip_height: manifest.strip_height,
                png_digest: &files.master_sha256,
                metadata_digest: &manifest.metadata_digest,
                alpha_range: [0, 0],
            },
            concept_master,
        );
        record.png_digest = None;
        record.master_sha256 = Some(files.master_sha256.clone());
        record.alpha_range = None;
        record
    }

    /// Preserves a typed loader failure as stable human-readable audit evidence.
    #[must_use]
    pub fn failed(slug: &str, error: &MediaLoadError) -> Self {
        let missing = matches!(error, MediaLoadError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound);
        Self {
            slug: slug.into(),
            status: if missing {
                MediaAuditStatus::MissingAsset
            } else {
                MediaAuditStatus::MalformedAsset
            },
            failure: Some(error.to_string()),
            png_digest: None,
            master_sha256: None,
            metadata_digest: None,
            dimensions: None,
            alpha_range: None,
            actions: Vec::new(),
            shared_action_ranges: Vec::new(),
            unverified: Vec::new(),
            required_tier: None,
            placeholder_donor: None,
        }
    }

    /// Applies provenance verification: `Verified` when `reasons` is empty, otherwise legacy
    /// with the reasons. A concept copy keeps its status.
    #[must_use]
    pub fn with_verification(self, reasons: Vec<UnverifiedReason>) -> Self {
        self.with_verdict(ProvenanceVerdict {
            reasons,
            placeholder: None,
        })
    }

    /// Applies a provenance verdict: with no reason, `Verified` for a real record and
    /// `InterimPlaceholder` for a placeholder's; otherwise legacy with the reasons. A concept
    /// copy keeps its status.
    #[must_use]
    pub fn with_verdict(mut self, verdict: ProvenanceVerdict) -> Self {
        let placeholder = verdict.placeholder.map(|record| record.donor);
        if self.status == MediaAuditStatus::LegacyUnverified && verdict.reasons.is_empty() {
            self.status = if placeholder.is_some() {
                MediaAuditStatus::InterimPlaceholder
            } else {
                MediaAuditStatus::Verified
            };
        }
        self.unverified = verdict.reasons;
        self.placeholder_donor = placeholder;
        self
    }

    /// One line naming the identity, its status and why it is not verified.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut line = format!("{} ({:?})", self.slug, self.status);
        if !self.unverified.is_empty() {
            let reasons: Vec<String> = self.unverified.iter().map(ToString::to_string).collect();
            line.push_str(": ");
            line.push_str(&reasons.join(", "));
        }
        line
    }
}

/// Deterministic audit report over the external catalog, without generating files.
#[derive(Debug, Serialize)]
pub struct MediaAuditReport {
    /// Version of this report's machine-readable schema.
    pub format_version: u32,
    /// Digest algorithm of `png_digest` and `metadata_digest`; provenance uses SHA-256.
    pub digest_algorithm: &'static str,
    /// Whether every identity of the required set is `Verified`.
    pub strict_accepted: bool,
    /// Whether a ledger was supplied to check `Veo` origins.
    pub ledger_supplied: bool,
    /// Failure to load the explicit concept asset, retained rather than hidden.
    pub concept_failure: Option<String>,
    /// Stable slug-ordered outcomes for every catalog entry.
    pub entries: Vec<MediaAuditRecord>,
    /// Slug groups with identical admitted PNG bytes, excluding singleton groups.
    pub duplicate_groups: Vec<Vec<String>>,
    /// Every shipped mode atlas (`<slug>-<mode>`) in slug then mode order, with every reason
    /// it is not verified ([`verify_mode_provenance`]).
    pub mode_entries: Vec<ModeAuditRecord>,
    /// Every shipped damaged companion (`<slug>.damaged`, plan
    /// `2026-12-16-damaged-media-state.md` Amendment 1) in slug order, with every reason it is
    /// not verified ([`verify_companion_verdict`]); `InterimPlaceholder` for a placeholder's
    /// copy of its donor's companion, which needs the donor's companion `Verified`.
    pub companion_entries: Vec<ModeAuditRecord>,
    /// Why the installed interim placeholders and the list disagree; empty when every
    /// installed placeholder and every listed one is `InterimPlaceholder`
    /// ([`Self::placeholder_problems`]).
    pub placeholder_problems: Vec<String>,
    /// What this audit did not verify itself, one statement each, and what verifies it instead
    /// (the bundle holds no clips; see the module docs). Evidence, never a failure.
    pub not_checked_here: Vec<String>,
}

/// The audit of one shipped mode atlas (plan `2026-11-09-effect-visualization.md` WP13).
#[derive(Debug, Clone, Serialize)]
pub struct ModeAuditRecord {
    /// The atlas name, `<slug>-<mode>`.
    pub atlas: String,
    /// `Verified` when no reason stands and the atlas is not listed; `InterimPlaceholder` when
    /// no reason stands and it is a listed retained mode atlas; `LegacyUnverified` otherwise.
    pub status: MediaAuditStatus,
    /// Every reason it is not verified; empty when it is (or when it is a passing placeholder).
    pub unverified: Vec<UnverifiedReason>,
    /// The authority of the grant that lists it as a retained mode atlas, if one does.
    pub placeholder_authority: Option<String>,
    /// The clips the audit could not check because they are not in the bundle (a retained
    /// mode atlas's slices without a media reference, [`retained_clips`]); empty otherwise.
    pub unchecked: Vec<String>,
}

impl ModeAuditRecord {
    /// Grades a mode atlas from its reasons and its listing (see [`Self::status`]).
    #[must_use]
    pub fn graded(
        atlas: String,
        unverified: Vec<UnverifiedReason>,
        placeholder: Option<(String, Vec<String>)>,
    ) -> Self {
        let status = match (&placeholder, unverified.is_empty()) {
            (_, false) => MediaAuditStatus::LegacyUnverified,
            (None, true) => MediaAuditStatus::Verified,
            (Some(_), true) => MediaAuditStatus::InterimPlaceholder,
        };
        let (placeholder_authority, unchecked) =
            placeholder.map_or((None, Vec::new()), |(a, u)| (Some(a), u));
        Self {
            atlas,
            status,
            unverified,
            placeholder_authority,
            unchecked,
        }
    }

    /// `<atlas>: <reasons>`.
    #[must_use]
    pub fn summary(&self) -> String {
        let reasons: Vec<String> = self.unverified.iter().map(ToString::to_string).collect();
        format!("{}: {}", self.atlas, reasons.join(", "))
    }
}

impl MediaAuditReport {
    /// Writes JSON to a new report path, preserving any existing file unchanged.
    ///
    /// # Errors
    /// Returns exact-path serialization/I/O errors, including an existing destination.
    pub fn write_json(&self, path: &Path) -> Result<(), MediaAuditError> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|source| MediaAuditError::Serialization {
                path: path.to_owned(),
                source,
            })?;
        let io_error = |source| MediaAuditError::Io {
            path: path.to_owned(),
            source,
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(io_error)?;
        file.write_all(&bytes).map_err(io_error)?;
        file.sync_all().map_err(io_error)
    }

    /// The slugs graded `InterimPlaceholder`, in slug order.
    pub fn interim_placeholders(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|entry| entry.status == MediaAuditStatus::InterimPlaceholder)
            .map(|entry| entry.slug.as_str())
    }

    /// Why the bundle's interim placeholders and `list` disagree (plan
    /// `2026-12-15-swarm-playable.md`, D-3 and D-4), one line each, in slug order: an installed
    /// placeholder (or placeholder damaged companion) that is not `InterimPlaceholder` (with its
    /// reasons), and a listed identity
    /// that is not installed as one. Empty when they agree.
    #[must_use]
    pub fn placeholder_problems(&self, list: Option<&PlaceholderList>) -> Vec<String> {
        let mut problems: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.placeholder_donor.is_some()
                    && entry.status != MediaAuditStatus::InterimPlaceholder
            })
            .map(MediaAuditRecord::summary)
            .collect();
        problems.extend(
            self.companion_entries
                .iter()
                .filter(|entry| {
                    entry.placeholder_authority.is_some()
                        && entry.status != MediaAuditStatus::InterimPlaceholder
                })
                .map(ModeAuditRecord::summary),
        );
        for (_, entry) in list.into_iter().flat_map(PlaceholderList::entries) {
            let installed = self.entries.iter().any(|e| {
                e.slug == entry.slug
                    && e.status == MediaAuditStatus::InterimPlaceholder
                    && e.placeholder_donor.as_deref() == Some(entry.donor.as_str())
            });
            let reported = self
                .entries
                .iter()
                .any(|e| e.slug == entry.slug && e.placeholder_donor.is_some());
            if !installed && !reported {
                problems.push(format!(
                    "{}: listed with donor '{}' but not installed as a placeholder",
                    entry.slug, entry.donor
                ));
            }
        }
        for (_, entry) in list.into_iter().flat_map(PlaceholderList::mode_entries) {
            let atlas = entry.atlas();
            match self.mode_entries.iter().find(|mode| mode.atlas == atlas) {
                None => problems.push(format!(
                    "{atlas}: listed as a retained mode atlas but not shipped"
                )),
                Some(mode) if mode.unchecked.is_empty() => problems.push(format!(
                    "{atlas}: listed as a retained mode atlas, but every slice names its media; \
                     remove its entry"
                )),
                Some(_) => {}
            }
        }
        problems.sort();
        problems
    }

    /// The entries of the required set that are not `Verified`, in slug order.
    pub fn unverified_required(&self) -> impl Iterator<Item = &MediaAuditRecord> {
        self.entries.iter().filter(|entry| {
            entry.required_tier.is_some() && entry.status != MediaAuditStatus::Verified
        })
    }

    /// Requires every identity of the required set, and every shipped mode atlas, to be
    /// verified, and the interim placeholders to agree with their list.
    ///
    /// # Errors
    /// Returns [`MediaAuditError::Unverified`] naming each one that is not, with its reasons.
    pub fn require_verified(&self) -> Result<(), MediaAuditError> {
        let identities: Vec<String> = self
            .unverified_required()
            .map(MediaAuditRecord::summary)
            .chain(
                self.mode_entries
                    .iter()
                    .chain(&self.companion_entries)
                    .filter(|entry| !entry.unverified.is_empty())
                    .map(ModeAuditRecord::summary),
            )
            .chain(self.placeholder_problems.iter().cloned())
            .collect();
        if self.strict_accepted && identities.is_empty() {
            Ok(())
        } else {
            Err(MediaAuditError::Unverified { identities })
        }
    }
}

/// What the audit checks the bundle against.
#[derive(Debug, Clone, Copy)]
pub struct AuditInputs<'a> {
    /// The identities `--strict` requires, already checked against the catalog.
    pub required: &'a RequiredSet,
    /// The ledger, needed to verify `Veo` origins; without it they are reported unverified.
    pub ledger: Option<&'a [NumberedRecord]>,
    /// The registered style generations of `media_style.ron`: a clip whose origin names one is
    /// checked against it (plan `2026-12-03-swarm-media` A1.3); without them such a clip is
    /// reported unverified. A clip whose origin names none is checked as before.
    pub styles: Option<&'a crate::style_generations::StyleGenerations>,
    /// The `plates` block of `media_style.ron`, against whose accepted tools a plated state is
    /// checked (P-8); without it a plated state is reported unverified.
    pub plates: Option<&'a crate::plates::PlatesSpec>,
    /// The `routes` of `media_style.ron`: each state's matte must agree with the route of its
    /// clip's style generation (plan `2026-12-09-grey-backdrop-ml-matting` D-6); without them
    /// no route is checked.
    pub routes: Option<&'a BTreeMap<String, crate::plates::AlphaRoute>>,
    /// The declared media repository (`media/media_repository.ron`, plan
    /// `2026-12-09-grey-backdrop-ml-matting` Amendment 7): a state whose record names its
    /// media must reference it, so without it such a state is reported unverified.
    pub media_repository: Option<&'a crate::provenance::MediaRepository>,
    /// The interim placeholder list (`media/interim_placeholders.ron`, plan
    /// `2026-12-15-swarm-playable.md` D-2): a placeholder's record must be listed with its
    /// donor, so without it every placeholder is reported unverified.
    pub placeholders: Option<&'a PlaceholderList>,
}

/// Audits `assets_root/textures` against the catalog, reading a clip from `assets_root/videos`
/// only for a state that names no media reference (none ships today; the directory need not
/// exist).
///
/// Reads actual bytes, retains per-entry errors, and never rewrites assets or invokes FFmpeg.
/// The optional concept pair is inspected explicitly; its failure is evidence, not permission
/// to substitute another asset.
#[must_use]
pub fn audit_media(
    assets_root: &Path,
    catalog: &UnitCatalog,
    inputs: &AuditInputs<'_>,
) -> MediaAuditReport {
    let textures = assets_root.join("textures");
    let videos = assets_root.join("videos");
    let concept = load_unit_media(&textures, "concept_video", None);
    let concept_failure = concept.as_ref().err().map(ToString::to_string);
    let concept_digest = concept.as_ref().ok().map(|media| media.png_digest.as_str());
    let concept_frames: BTreeSet<[u8; 32]> = concept
        .as_ref()
        .map_or_default(|media| frame_hashes(media).into_iter().collect());
    let mut entries: Vec<_> = catalog
        .archetypes()
        .map(|archetype| {
            let slug = archetype.slug.as_str();
            let mut record = match load_unit_media(&textures, slug, None) {
                Ok(media) => {
                    let published: Vec<AnimState> =
                        publishable_actions(catalog, archetype).iter().collect();
                    let context = VerifyContext {
                        textures_dir: &textures,
                        videos_dir: &videos,
                        published: &published,
                        ledger: inputs.ledger,
                        concept_frames: &concept_frames,
                        styles: inputs.styles,
                        plates: inputs.plates,
                        routes: inputs.routes,
                        media_repository: inputs.media_repository,
                        placeholders: inputs.placeholders,
                    };
                    let record = MediaAuditRecord::loaded(slug, &media, concept_digest);
                    if record.status == MediaAuditStatus::KnownConceptDuplicate {
                        record
                    } else {
                        record.with_verdict(verify_provenance_verdict(slug, &media, &context))
                    }
                }
                Err(error) => MediaAuditRecord::failed(slug, &error),
            };
            record.required_tier = inputs.required.tier_of(slug);
            record
        })
        .collect();
    entries.sort_by(|left, right| left.slug.cmp(&right.slug));
    require_verified_donors(&mut entries);
    let mut duplicates: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for entry in &entries {
        if let Some(digest) = &entry.png_digest {
            duplicates
                .entry(digest)
                .or_default()
                .push(entry.slug.clone());
        }
    }
    let mut duplicate_groups: Vec<_> = duplicates
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    duplicate_groups.sort();
    let mode_entries = audit_mode_atlases(catalog, &textures, &videos, inputs);
    let companion_entries = audit_companions(catalog, &textures, &videos, &concept_frames, inputs);
    let strict_accepted = !inputs.required.identities.is_empty()
        && mode_entries.iter().all(|entry| entry.unverified.is_empty())
        && companion_entries
            .iter()
            .all(|entry| entry.unverified.is_empty())
        && inputs.required.identities.iter().all(|identity| {
            entries
                .iter()
                .any(|e| e.slug == identity.slug && e.status == MediaAuditStatus::Verified)
        });
    let mut report = MediaAuditReport {
        format_version: 5,
        digest_algorithm: "BLAKE3-256 lowercase hex",
        strict_accepted,
        ledger_supplied: inputs.ledger.is_some(),
        concept_failure,
        entries,
        duplicate_groups,
        mode_entries,
        companion_entries,
        placeholder_problems: Vec::new(),
        not_checked_here: Vec::new(),
    };
    report.not_checked_here = not_checked_here(&textures, &report, inputs);
    report.placeholder_problems = report.placeholder_problems(inputs.placeholders);
    report.strict_accepted &= report.placeholder_problems.is_empty();
    report
}

/// One shipped mode atlas's record: a listed retained mode atlas is verified without its absent
/// clips' bytes and keeps them as `unchecked` (module docs).
fn audit_mode_atlas(
    slug: &str,
    stance: &str,
    atlas: String,
    context: &ModeVerifyContext<'_>,
    inputs: &AuditInputs<'_>,
) -> ModeAuditRecord {
    let grant = inputs
        .placeholders
        .and_then(|list| list.mode_grant_of(&atlas));
    let Some(grant) = grant else {
        let unverified = verify_mode_provenance(slug, stance, context);
        return ModeAuditRecord::graded(atlas, unverified, None);
    };
    let retained = ModeVerifyContext {
        clips_retained: true,
        ..*context
    };
    let unverified = verify_mode_provenance(slug, stance, &retained);
    let unchecked = provenance_path(context.textures_dir, &atlas)
        .ok()
        .and_then(|path| MediaProvenance::load(&path).ok())
        .map_or_else(Vec::new, |record| retained_clips(&record));
    ModeAuditRecord::graded(
        atlas,
        unverified,
        Some((grant.authority.clone(), unchecked)),
    )
}

/// What the audit of `report` did not verify itself (module docs): the media references of
/// every shipped record, whose clips, plate sets and decodes `verify-media` checks against the
/// pinned media commit, and each retained mode atlas's absent clips.
fn not_checked_here(
    textures: &Path,
    report: &MediaAuditReport,
    inputs: &AuditInputs<'_>,
) -> Vec<String> {
    let names = report
        .entries
        .iter()
        .map(|entry| entry.slug.as_str())
        .chain(report.mode_entries.iter().map(|entry| entry.atlas.as_str()))
        .chain(
            report
                .companion_entries
                .iter()
                .map(|entry| entry.atlas.as_str()),
        );
    let (mut atlases, mut slices) = (0_usize, 0_usize);
    for name in names {
        let Some(record) = provenance_path(textures, name)
            .ok()
            .filter(|path| path.is_file())
            .and_then(|path| MediaProvenance::load(&path).ok())
        else {
            continue;
        };
        let referenced = record
            .states
            .values()
            .chain(record.morphs.values())
            .filter(|slice| slice.media.is_some())
            .count();
        atlases += usize::from(referenced > 0);
        slices += referenced;
    }
    let repository = inputs.media_repository.map_or_else(
        || "no declared media repository".to_string(),
        |r| r.url.clone(),
    );
    let mut lines = vec![format!(
        "{slices} slice(s) of {atlases} atlas(es) name their clip in the media repository \
         ({repository}): this audit checks each reference's form; the clip's bytes, its plate \
         set and its canonical decode are verified by `asset_baker verify-media` against the \
         pinned commit, not here"
    )];
    for mode in &report.mode_entries {
        if let Some(authority) = &mode.placeholder_authority {
            lines.push(format!(
                "{}: retained interim placeholder ({authority}): its atlas and manifest bytes, \
                 its record's identity, ledger download lines, rejections and style generations \
                 are checked; the bytes of its {} clip(s) not in the bundle are not: {}",
                mode.atlas,
                mode.unchecked.len(),
                mode.unchecked.join(", ")
            ));
        }
    }
    lines
}

/// D-1 rule 1: a placeholder whose donor is not `Verified` is not `InterimPlaceholder`; it is
/// reported legacy with [`UnverifiedReason::PlaceholderDonorUnverified`]. `entries` are sorted
/// by slug.
fn require_verified_donors(entries: &mut [MediaAuditRecord]) {
    let verified: BTreeSet<String> = entries
        .iter()
        .filter(|entry| entry.status == MediaAuditStatus::Verified)
        .map(|entry| entry.slug.clone())
        .collect();
    for entry in entries.iter_mut() {
        let Some(donor) = entry.placeholder_donor.clone() else {
            continue;
        };
        if !verified.contains(&donor) {
            entry
                .unverified
                .push(UnverifiedReason::PlaceholderDonorUnverified { donor });
            if entry.status == MediaAuditStatus::InterimPlaceholder {
                entry.status = MediaAuditStatus::LegacyUnverified;
            }
        }
    }
}

/// The audit of every mode atlas and loaded atlas the bundle ships: a catalog mode or a
/// harvester's load ([`load_stances`]) whose atlas or provenance record exists in `textures`. A
/// mode or load without media is not reported (it shows the default
/// atlas).
fn audit_mode_atlases(
    catalog: &UnitCatalog,
    textures: &Path,
    videos: &Path,
    inputs: &AuditInputs<'_>,
) -> Vec<ModeAuditRecord> {
    let context = ModeVerifyContext {
        textures_dir: textures,
        videos_dir: videos,
        ledger: inputs.ledger,
        styles: inputs.styles,
        media_repository: inputs.media_repository,
        routes: inputs.routes,
        clips_retained: false,
    };
    let mut records: Vec<ModeAuditRecord> = catalog
        .archetypes()
        .flat_map(|archetype| {
            let modes = archetype.modes.iter().map(|mode| mode.mode_name.as_str());
            modes
                .chain(load_stances(archetype).map(|(_, word)| word))
                .map(move |stance| (archetype.slug.as_str(), stance))
        })
        .filter_map(|(slug, stance)| {
            let atlas = ModeAtlasId { slug, stance }.atlas_name();
            let shipped = media_paths(textures, &atlas).is_ok_and(|(png, _)| png.is_file())
                || provenance_path(textures, &atlas).is_ok_and(|path| path.is_file());
            shipped.then(|| audit_mode_atlas(slug, stance, atlas, &context, inputs))
        })
        .collect();
    records.sort_by(|left, right| left.atlas.cmp(&right.atlas));
    records
}

/// The audit of every damaged companion the bundle ships (any of its files exists,
/// [`has_companion`]), one record per catalog identity that has one, in slug order. A
/// placeholder companion with no reasons is `InterimPlaceholder` only while its donor's
/// companion is `Verified`; otherwise it is reported with
/// [`UnverifiedReason::PlaceholderDonorUnverified`].
fn audit_companions(
    catalog: &UnitCatalog,
    textures: &Path,
    videos: &Path,
    concept_frames: &BTreeSet<[u8; 32]>,
    inputs: &AuditInputs<'_>,
) -> Vec<ModeAuditRecord> {
    let mut graded: Vec<(ModeAuditRecord, Option<String>)> = catalog
        .archetypes()
        .filter(|archetype| has_companion(textures, &archetype.slug).is_ok_and(|shipped| shipped))
        .map(|archetype| {
            let slug = archetype.slug.as_str();
            let context = VerifyContext {
                textures_dir: textures,
                videos_dir: videos,
                published: &[],
                ledger: inputs.ledger,
                concept_frames,
                styles: inputs.styles,
                plates: inputs.plates,
                routes: inputs.routes,
                media_repository: inputs.media_repository,
                placeholders: inputs.placeholders,
            };
            let verdict = verify_companion_verdict(slug, &context);
            let donor = verdict.placeholder.as_ref().map(|p| p.donor.clone());
            let placeholder = verdict.placeholder.map(|p| (p.authority, Vec::new()));
            (
                ModeAuditRecord::graded(damaged_companion_name(slug), verdict.reasons, placeholder),
                donor,
            )
        })
        .collect();
    graded.sort_by(|left, right| left.0.atlas.cmp(&right.0.atlas));
    let verified: BTreeSet<String> = graded
        .iter()
        .filter(|(entry, _)| entry.status == MediaAuditStatus::Verified)
        .map(|(entry, _)| entry.atlas.clone())
        .collect();
    graded
        .into_iter()
        .map(|(mut entry, donor)| {
            if let Some(donor) = donor.filter(|donor| !verified.contains(donor)) {
                entry
                    .unverified
                    .push(UnverifiedReason::PlaceholderDonorUnverified { donor });
                entry.status = MediaAuditStatus::LegacyUnverified;
            }
            entry
        })
        .collect()
}
