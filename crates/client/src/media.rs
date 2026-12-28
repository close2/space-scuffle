//! Exact-media startup registration and allocation-free request admission.
//!
//! The CPU loader admits only an identity's own files. This module publishes GPU
//! handles together with immutable admission evidence, retains unavailable entries
//! for diagnostics, and makes runtime requests fail explicitly. Existing legacy art
//! remains visible but unapproved; this status is never an authenticity certificate.
//!
//! A unit with catalog modes may also ship one **mode atlas** per mode, `<slug>-<mode>` (plan
//! `2026-11-09-effect-visualization.md` WP13): what it shows in the mode and while it morphs
//! into or out of it. A mode atlas is admitted with the identity: it must hold every slice its
//! mode needs ([`asset_baker::mode_media::required_mode_slices`]), or the identity is not
//! admitted at all. A mode without an atlas shows the default atlas, as before mode media
//! existed.
//!
//! A harvester may also ship one **loaded atlas** per kind of resource, `<slug>-minerals` and
//! `<slug>-gas` ([`asset_baker::mode_media::load_stances`]): what it shows while it carries that
//! kind. It is admitted as a mode atlas is, with its own required slices, and is as optional: a
//! load without an atlas shows the default atlas.
//!
//! An identity listed in `media/interim_placeholders.ron` (plan
//! `2026-12-15-swarm-playable.md`, D-6 and Amendment 2; owner answers Q0223 (b) and
//! Q0227 (b)) is admitted exactly like any other, from its own files; this module only reads the
//! list once to label it: its line, "Interim placeholder media: shows <donor>", is built at
//! load, and the summary counts the placeholders and names the grants' authorities. A retained
//! mode atlas the list names (`mode_atlases`, owner decision of 2026-12-16: its clips left the
//! bundle with `assets/videos/`) labels its unit "Interim placeholder media: <mode> mode keeps
//! its earlier atlas until its clips are re-created", and the summary counts it too. Nothing is
//! resolved from the list at run time.
//!
//! **GPU files** (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, WP2 and Amendment 2
//! §A2.4). An atlas that ships `<name>.ktx2` is admitted from that file alone
//! ([`asset_baker::gpu_media::read_unit_gpu_media`]: manifest, provenance and KTX2 header) and
//! uploaded as BC7 sRGB with its mip chain, sampled trilinearly ([`gpu_texture_array`]); its PNG
//! master is never read, and a file that does not match its manifest and its provenance's
//! master is the identity's typed failure, never a reason to decode the PNG instead. An adapter
//! without BC texture compression admits no BC7 file and stops presentation with
//! [`ClientMediaError::NoBlockCompression`] (charter §1.2). An atlas without a GPU file is still
//! decoded from its PNG master, as before WP2, until the converted set is committed (work package 1b); the
//! summary line says how many atlases came from each.
//!
//! **Residency** (WP3, D-4): admission uploads no GPU file. A GPU atlas is uploaded only while
//! the working set of a session that shows it includes its identity, at the session's budget
//! tier, and released when no working set needs it ([`residency`]). An atlas decoded from its
//! PNG master is uploaded at admission and stays resident, as before WP3, until work package 1b
//! removes that path.
//!
//! **Damaged companions** (D-4; damaged-media plan Amendment 1): an identity's damaged clip
//! ships as `<slug>.damaged`, admitted with its identity's GPU file and composed into the
//! identity's array under a budget tier with damaged clips ([`companion`]).
//!
//! **Playback rates**: admission retimes the slices that `catalog/playback_rates.ron` names
//! ([`playback`]), so every manifest in the registry states the time its slices play in.

mod companion;
mod playback;
mod residency;
pub mod still;
mod texture_layout;

pub use texture_layout::TextureLayout;

pub use playback::{PlaybackRates, PlaybackRatesError, MAX_RATE_PERCENT, PLAYBACK_RATES_PATH};
pub use residency::{apply_media_residency_system, ResidencyRequests};

use crate::bubble_shader::{AtlasOrigin, AtlasSource, AtlasStance, FlipbookRegistry, ModeAtlas};
use crate::media_budget::{
    AtlasFootprint, MediaBudget, MediaBudgetError, TierChoice, UploadFootprint,
};
use crate::parallel::{load_workers, map_in_parallel};
use asset_baker::{
    gpu_media::{has_gpu_media, read_unit_gpu_media, GpuMediaError, UnitGpuMediaFiles},
    gpu_texture::ktx2_file::{self, TextureArray},
    media::{
        load_unit_media, media_paths, read_unit_media, require_slices, LoadedUnitMedia,
        MediaLoadError, TextureLimits, UnitMediaFiles,
    },
    media_audit::{MediaAuditRecord, MediaAuditStatus},
    mode_media::{load_stances, required_mode_slices, ModeAtlasId, REQUIRED_LOAD_SLICES},
    FlipbookAtlasMeta, SliceKey,
};
use asset_baker::{publishable_actions, ActionSet};
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::{
    prelude::*,
    render::{
        render_asset::RenderAssetUsages,
        render_resource::{
            Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
            TextureViewDescriptor, TextureViewDimension,
        },
        renderer::RenderDevice,
    },
};
use residency::{Residency, Slot};
use sim_core::{UnitArchetype, UnitCatalog};
use sim_types::{AnimState, UnitTypeId};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// Media-failure lifecycle policy shared with the native runner.
///
/// Ordinary windows retain the diagnostic until the user closes them. Automated
/// bounded runs fail immediately. Shared evidence survives Bevy runner ownership
/// transfer so closing a failed ordinary game still returns a nonzero exit.
#[derive(Resource, Clone, Default)]
pub struct MediaFailurePolicy {
    fail_fast: bool,
    failed: Arc<AtomicBool>,
}

impl MediaFailurePolicy {
    /// Creates a policy; `fail_fast` is true only for automated bounded runners.
    #[must_use]
    pub fn new(fail_fast: bool) -> Self {
        Self {
            fail_fast,
            failed: Arc::default(),
        }
    }

    /// Preserves an existing failure exit and turns a failed presentation's otherwise
    /// successful close into a nonzero exit, after orderly renderer shutdown.
    #[must_use]
    pub fn final_exit(&self, exit: AppExit) -> AppExit {
        if self.failed.load(Ordering::Acquire) && matches!(exit, AppExit::Success) {
            AppExit::error()
        } else {
            exit
        }
    }
}

/// An attempted presentation that cannot bind its own admitted media.
#[derive(Debug, thiserror::Error)]
pub enum ClientMediaError {
    /// A simulation identity was never present in the loaded catalog.
    #[error("no media admission exists for unit type {unit_type:?}")]
    UnknownIdentity {
        /// Requested runtime unit identity.
        unit_type: UnitTypeId,
    },
    /// A requested own-file pair or animation action is unavailable.
    #[error("cannot present {slug}: {source}")]
    Unavailable {
        /// Requested external catalog slug or explicit concept identity.
        slug: String,
        /// Original typed loader/action failure.
        #[source]
        source: Arc<MediaLoadError>,
    },
    /// The interim placeholder list (`media/interim_placeholders.ron`) could not be read.
    #[error("cannot read the interim placeholder list: {message}")]
    PlaceholderList {
        /// The loader's error.
        message: String,
    },
    /// The playback rates (`catalog/playback_rates.ron`) could not be used.
    #[error(transparent)]
    PlaybackRates(#[from] PlaybackRatesError),
    /// Public registry mutation broke the relationship to validated bytes/metadata.
    #[error("media registry binding for {slug} differs from its admitted own-file pair")]
    BindingChanged {
        /// Identity whose handle or metadata was substituted.
        slug: String,
    },
    /// The adapter cannot sample BC7, and an atlas ships only as a BC7 GPU file (plan
    /// `2026-12-16-flipbook-media-memory.md` D-2): no RGBA copy is decoded in its place.
    #[error(
        "the graphics adapter has no BC texture compression, which the GPU file of {atlas} \
         needs; no uncompressed copy is substituted"
    )]
    NoBlockCompression {
        /// The first atlas (in catalog order) refused for it.
        atlas: String,
    },
    /// An admitted identity whose atlas is not resident was requested: no working set applied
    /// so far includes it (plan `2026-12-16-flipbook-media-memory.md` D-4). A context that shows
    /// an identity outside its session's working set fails here rather than drawing nothing,
    /// except the live battle while the identity is not yet requested
    /// ([`ClientMediaStatus::require_live`], Amendment 3).
    #[error("the atlas of {slug} is not resident: no session's media working set includes it")]
    NotResident {
        /// The identity's slug (`concept_video` for the concept control).
        slug: String,
    },
    /// The media budget could not be loaded, or a tier of the working set starts beyond an
    /// atlas's mip chain.
    #[error("the media working set cannot be made resident: {0}")]
    Budget(#[from] MediaBudgetError),
    /// The threads reading a loading match's atlases ended before all were read.
    #[error("reading the match's atlases stopped before all were read")]
    ReadingStopped,
    /// The smog presentation could not start or continue.
    #[error(transparent)]
    Smog(#[from] crate::smog::SmogError),
}

struct Admitted {
    metadata: FlipbookAtlasMeta,
    metadata_path: PathBuf,
    /// The upload its atlas shares; its handle is in [`Residency::resident`] while resident.
    key: UploadKey,
}

struct Entry {
    audit: MediaAuditRecord,
    admission: Result<Admitted, Arc<MediaLoadError>>,
    /// Actions the simulation can publish for this identity, from
    /// [`publishable_actions`]. Empty for the concept control.
    publishable: ActionSet,
    /// The units this identity brings into a battle by itself, [`UnitArchetype::created_units`]:
    /// a hangar unit's member (plan `2026-11-28-carrier-interceptors` D-11 item 1) and the units
    /// its missiles create (plan `2026-11-28-broodlings` D-12 item 1). Their media are required
    /// too.
    creates: Vec<UnitTypeId>,
    /// "Interim placeholder media: shows <donor>" for an identity of the placeholder list, or
    /// the retained-mode line for the unit of a listed mode atlas, built at load (plan
    /// `2026-12-15-swarm-playable.md` D-6); `None` for every other.
    placeholder: Option<String>,
    /// What each atlas of the identity (its own, then its mode atlases) costs on the GPU, keyed
    /// by what its upload is shared by ([`UploadKey`]); empty for an identity not admitted.
    uploads: Vec<(UploadKey, AtlasFootprint)>,
    /// Its damaged companion, composed into its own atlas's array under a tier with damaged
    /// clips ([`companion`]); `None` when it ships none.
    companion: Option<companion::AdmittedCompanion>,
}

/// What identities sharing one texture array share: the atlas's origin (PNG BLAKE3 or master
/// SHA-256) and its frame split (`frame_height`, `total_frames`), as [`SharedAtlases`] keys it.
type UploadKey = (AtlasKind, String, u32, u32);

/// Where an atlas's texture array comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AtlasKind {
    /// Decoded from its PNG master.
    Png,
    /// Its GPU file.
    Ktx2,
}

/// Persistent availability, provenance evidence and first fatal presentation error.
///
/// Consumers must stop progression and expose `failure()` when a request fails.
/// Missing unrequested catalog media is retained for inspection, never substituted.
#[derive(Resource)]
pub struct ClientMediaStatus {
    entries: BTreeMap<UnitTypeId, Entry>,
    concept: Entry,
    failure: Option<ClientMediaError>,
    failure_text: Option<String>,
    /// Whether the bundle was refused as a whole at admission, so that no match can be shown.
    unusable: bool,
    summary: String,
    /// The admission summary, to which a working set's tier line is appended.
    base_summary: String,
    policy: MediaFailurePolicy,
    /// Which uploads are resident and how to upload the others.
    residency: Residency,
}

impl ClientMediaStatus {
    /// First fatal request error, retained until the match it stopped is left for the setup screen
    /// (`forget_match_failure`).
    #[must_use]
    pub fn failure(&self) -> Option<&ClientMediaError> {
        self.failure.as_ref()
    }

    /// Cached first-failure message, retained across simulation resets and tab changes.
    #[must_use]
    pub fn failure_text(&self) -> Option<&str> {
        self.failure_text.as_deref()
    }

    pub(crate) fn retain_failure(&self, lab: &mut crate::LabState) -> bool {
        if let Some(message) = &self.failure_text {
            lab.battle_paused = true;
            if lab.battle_failure.is_none() {
                lab.battle_failure = Some(message.clone());
            }
            true
        } else {
            false
        }
    }

    /// Cached truthful availability/provenance summary for UI presentation.
    #[must_use]
    pub fn summary_text(&self) -> &str {
        &self.summary
    }

    /// The interim placeholder line of `unit_type` ("Interim placeholder media: shows
    /// <donor>", or the retained-mode line of a listed mode atlas, module docs), if the
    /// placeholder list names it (plan `2026-12-15-swarm-playable.md` D-6).
    #[must_use]
    pub fn placeholder_line(&self, unit_type: UnitTypeId) -> Option<&str> {
        self.entries
            .get(&unit_type)
            .and_then(|entry| entry.placeholder.as_deref())
    }

    /// Audit evidence for an external catalog identity, including unavailable ones.
    #[must_use]
    pub fn audit(&self, unit_type: UnitTypeId) -> Option<&MediaAuditRecord> {
        self.entries.get(&unit_type).map(|entry| &entry.audit)
    }

    /// [`Self::require`] for a record of the live battle (plan
    /// `2026-12-16-flipbook-media-memory.md` Amendment 3). Returns `Ok(true)` when the record's
    /// atlas is resident and bound, and `Ok(false)` when the identity is admitted but its atlas is
    /// not resident because no working set applied so far includes it: a unit of a faction new to
    /// the session, which the residency requests on its next run
    /// ([`apply_media_residency_system`]), or one whose atlas is still being read in the first
    /// seconds of a match ([`Self::begin_working_set`]). Until then the unit is drawn with no
    /// flipbook frame; no other art is drawn in its place (charter §1.2). Allocates nothing when
    /// resident.
    ///
    /// # Errors
    /// As [`Self::require`], and [`ClientMediaError::NotResident`] for an identity the applied
    /// working set includes (its upload failed, so it will never become resident).
    pub fn require_live(
        &self,
        registry: &FlipbookRegistry,
        unit_type: UnitTypeId,
        action: AnimState,
    ) -> Result<bool, ClientMediaError> {
        match self.require(registry, unit_type, action) {
            Ok(()) => Ok(true),
            Err(ClientMediaError::NotResident { .. }) if self.is_awaited(unit_type) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Whether `unit_type`'s atlas is on its way: no applied working set includes it yet, or it is
    /// still being read for the one that does.
    fn is_awaited(&self, unit_type: UnitTypeId) -> bool {
        let applied = self.residency.applied.as_ref();
        if !applied.is_some_and(|set| set.contains(unit_type)) {
            return true;
        }
        let (Some(reading), Some(entry)) = (&self.residency.reading, self.entries.get(&unit_type))
        else {
            return false;
        };
        let own = entry.admission.as_ref().ok().map(|admitted| &admitted.key);
        let composed = entry.companion.as_ref().map(|companion| &companion.key);
        own.into_iter()
            .chain(composed)
            .any(|key| reading.awaits(key))
    }

    /// Validates the exact registered pair and explicitly authored requested action.
    /// Performs no I/O or allocations on successful steady-state requests.
    ///
    /// # Errors
    /// Returns a typed missing identity/file/action or changed-binding failure.
    pub fn require(
        &self,
        registry: &FlipbookRegistry,
        unit_type: UnitTypeId,
        action: AnimState,
    ) -> Result<(), ClientMediaError> {
        let entry = self
            .entries
            .get(&unit_type)
            .ok_or(ClientMediaError::UnknownIdentity { unit_type })?;
        self.require_entry(
            entry,
            registry.manifests_by_id.get(&unit_type),
            registry.textures_by_id.get(&unit_type),
            action,
        )
    }

    /// Whether `unit_type`'s media is admitted and authors `action`, whatever is resident: the
    /// check for a consumer that chooses identities before a working set makes them resident
    /// (the smog showcase at startup, D-4). [`Self::require`] adds the residency and binding
    /// checks a draw needs. Performs no I/O.
    ///
    /// # Errors
    /// [`ClientMediaError::UnknownIdentity`] for an identity outside the catalog;
    /// [`ClientMediaError::Unavailable`] for a failed admission or a missing action.
    pub fn admits(&self, unit_type: UnitTypeId, action: AnimState) -> Result<(), ClientMediaError> {
        let entry = self
            .entries
            .get(&unit_type)
            .ok_or(ClientMediaError::UnknownIdentity { unit_type })?;
        Self::admitted_with(entry, action).map(|_| ())
    }

    /// `entry`'s admission when it is admitted and authors `action`.
    fn admitted_with(entry: &Entry, action: AnimState) -> Result<&Admitted, ClientMediaError> {
        let admitted =
            entry
                .admission
                .as_ref()
                .map_err(|source| ClientMediaError::Unavailable {
                    slug: entry.audit.slug.clone(),
                    source: source.clone(),
                })?;
        asset_baker::media::require_action(&admitted.metadata, &admitted.metadata_path, action)
            .map_err(|source| ClientMediaError::Unavailable {
                slug: entry.audit.slug.clone(),
                source: Arc::new(source),
            })?;
        Ok(admitted)
    }

    /// Whether every action the simulation can publish for `unit_type` is admitted.
    ///
    /// The tick driver refuses a snapshot action by action, so an identity is presentable only
    /// if no action of it could stop the match. Which actions those are is the simulation's
    /// rule, [`publishable_actions`], evaluated once at load: a structure is never
    /// asked for a walk, so media without one does not disable it. A hangar unit is presentable
    /// only if its member is too, since it launches the member into the battle (plan
    /// `2026-11-28-carrier-interceptors` D-11 item 1), and a unit whose missiles create units
    /// only if they are too (plan `2026-11-28-broodlings` D-12 item 1). Performs no I/O.
    ///
    /// Residency is not a property of the identity: an atlas outside the working set applied so
    /// far is requested once the identity appears in the world (plan
    /// `2026-12-16-flipbook-media-memory.md` Amendment 3), so the tick draws it a frame later
    /// instead of stopping the match ([`Self::require_live`]). Presentability follows the same
    /// rule: a not-yet-resident identity is presentable, while one the applied working set
    /// includes must be resident and bound (B-431).
    ///
    /// # Errors
    /// Returns [`ClientMediaError::UnknownIdentity`] for an identity outside the catalog, or the
    /// first failure of [`Self::require_live`] in [`AnimState::ALL`] order.
    pub fn presentable(
        &self,
        registry: &FlipbookRegistry,
        unit_type: UnitTypeId,
    ) -> Result<(), ClientMediaError> {
        let entry = self
            .entries
            .get(&unit_type)
            .ok_or(ClientMediaError::UnknownIdentity { unit_type })?;
        entry
            .publishable
            .iter()
            .try_for_each(|action| self.require_live(registry, unit_type, action).map(|_| ()))?;
        // A member or a spawned unit creates nothing of its own (catalog validation), so this
        // recurses once.
        entry
            .creates
            .iter()
            .try_for_each(|&created| self.presentable(registry, created))
    }

    /// Admits the explicit concept-demo control without relabeling it as unit media.
    ///
    /// # Errors
    /// Returns the exact concept failure or an unavailable authored action.
    pub fn require_concept(
        &self,
        registry: &FlipbookRegistry,
        action: AnimState,
    ) -> Result<(), ClientMediaError> {
        self.require_entry(
            &self.concept,
            registry.manifests.get("concept_video"),
            registry.textures.get("concept_video"),
            action,
        )
    }

    fn require_entry(
        &self,
        entry: &Entry,
        metadata: Option<&FlipbookAtlasMeta>,
        texture: Option<&Handle<Image>>,
        action: AnimState,
    ) -> Result<(), ClientMediaError> {
        // A missing action is a fact of the admitted manifest, whatever is resident, so it is
        // reported before residency.
        let admitted = Self::admitted_with(entry, action)?;
        // Under a tier with damaged clips the identity is resident composed with its companion
        // and bound with the composed manifest ([`companion`]); otherwise plain.
        let composed = entry.companion.as_ref().and_then(|companion| {
            self.residency
                .resident
                .get(&companion.key)
                .map(|handle| (handle, &companion.composed))
        });
        let (resident, bound) = composed
            .or_else(|| {
                self.residency
                    .resident
                    .get(&admitted.key)
                    .map(|handle| (handle, &admitted.metadata))
            })
            .ok_or_else(|| ClientMediaError::NotResident {
                slug: entry.audit.slug.clone(),
            })?;
        if metadata != Some(bound) || texture != Some(resident) {
            return Err(ClientMediaError::BindingChanged {
                slug: entry.audit.slug.clone(),
            });
        }
        Ok(())
    }

    /// The distinct uploads of the working set `set` with the concept control (plan
    /// `2026-12-16-flipbook-media-memory.md` D-4): each admitted identity's atlas and mode atlases,
    /// counted once however many identities share them. An identity's own atlas carries its
    /// damaged companion's footprint ([`UploadFootprint::companion`]), which a tier with damaged
    /// clips adds.
    #[must_use]
    pub fn working_set_uploads(
        &self,
        set: &crate::media_working_set::WorkingSet,
    ) -> Vec<UploadFootprint> {
        type Distinct<'a> = BTreeMap<(&'a UploadKey, Option<&'a UploadKey>), UploadFootprint>;
        let mut distinct: Distinct<'_> = BTreeMap::new();
        let entries = set.identities().filter_map(|id| self.entries.get(&id));
        for entry in std::iter::once(&self.concept).chain(entries) {
            for (index, (key, footprint)) in entry.uploads.iter().enumerate() {
                // The first upload is the identity's own atlas, the one a companion joins.
                let companion = entry.companion.as_ref().filter(|_| index == 0);
                distinct
                    .entry((key, companion.map(|companion| &companion.key)))
                    .or_insert_with(|| UploadFootprint {
                        atlas: footprint.clone(),
                        companion: companion.map(|companion| companion.footprint.clone()),
                    });
            }
        }
        distinct.into_values().collect()
    }

    /// The tier `budget` picks for the working set `set` ([`Self::working_set_uploads`],
    /// [`MediaBudget::choose`]).
    ///
    /// # Errors
    /// [`MediaBudgetError::FirstMipBeyondChain`] for a tier beyond an atlas's chain.
    pub fn working_set_tier(
        &self,
        set: &crate::media_working_set::WorkingSet,
        budget: &MediaBudget,
    ) -> Result<TierChoice, MediaBudgetError> {
        budget.choose(&self.working_set_uploads(set), self.residency.device.layout)
    }

    /// Forgets a failure that stopped a match, when the player leaves that match: another one may
    /// not need what failed, and reports it again if it does. A bundle refused at admission stays
    /// refused, and the client still exits with an error.
    pub(crate) fn forget_match_failure(&mut self) {
        if !self.unusable {
            self.failure = None;
            self.failure_text = None;
        }
    }

    /// Records the first failure; later systems must not hide or replace its cause.
    pub fn record_failure(&mut self, error: ClientMediaError) {
        self.policy.failed.store(true, Ordering::Release);
        if self.failure.is_none() {
            self.failure_text = Some(error.to_string());
            self.failure = Some(error);
        }
    }
}

/// What the rendering device allows the media loader to upload.
#[derive(Debug, Clone, Copy)]
pub struct MediaDevice {
    /// The device's texture limits; `None` without a device (CPU tests), which then checks
    /// none.
    pub limits: Option<TextureLimits>,
    /// Whether the device can sample BC formats (`TEXTURE_COMPRESSION_BC`). `true` without a
    /// device, where no texture is ever uploaded.
    pub block_compression: bool,
    /// How the device stores the arrays, which the media budget counts with.
    pub layout: TextureLayout,
}

impl MediaDevice {
    /// No device: nothing is uploaded and no limit is checked.
    pub const CPU_ONLY: Self = Self {
        limits: None,
        block_compression: true,
        layout: TextureLayout::Exact,
    };

    /// The limits, BC support and texture layout of `device` ([`TextureLayout::of`] says when it may
    /// be called).
    #[must_use]
    pub fn of(device: &RenderDevice) -> Self {
        let limits = device.limits();
        Self {
            limits: Some(TextureLimits {
                max_dimension_2d: limits.max_texture_dimension_2d,
                max_array_layers: limits.max_texture_array_layers,
            }),
            block_compression: device
                .features()
                .contains(bevy::render::render_resource::WgpuFeatures::TEXTURE_COMPRESSION_BC),
            layout: TextureLayout::of(device),
        }
    }
}

/// Whether an app keeps the decoded pixels of its atlases in its main world until the
/// renderer uploads them (B-399).
///
/// Every atlas is read, hashed, checked and decoded either way, so admission, the audit
/// (alpha range included) and the recorded [`AtlasSource`] are the same; only what the app's
/// `Assets<Image>` holds afterwards differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasPixels {
    /// The app renders: each texture array carries its RGBA bytes, which Bevy uploads and then
    /// drops from the main world ([`RenderAssetUsages::RENDER_WORLD`], B-388).
    Upload,
    /// The app has no renderer (no `RenderDevice`, so no render world): nothing will ever upload
    /// an atlas, so each texture array keeps its descriptor, view and usage but no pixel bytes.
    /// Without this, every headless app (each CPU test thread's client) held all 152 shipped
    /// atlases, 4.66 GiB of RGBA, that nothing reads (B-399).
    DescriptorOnly,
}

impl AtlasPixels {
    /// Drops the pixel bytes of the atlas texture array `array` under
    /// [`AtlasPixels::DescriptorOnly`], keeping its descriptor, view and usage; leaves it whole
    /// under [`AtlasPixels::Upload`]. Every atlas array the client adds, from a PNG master or a
    /// GPU file ([`residency`]), passes through here.
    // PERFORMANCE RATIONALE:
    // Why: an app without a renderer never extracts or uploads an atlas, so a RENDER_WORLD array
    //   keeps its bytes in the main world for the app's whole life: 4.66 GiB for the 152 shipped
    //   atlases per headless client, and libtest runs one client per test thread, which took
    //   twelve client test targets past CI's 13 GiB per-target limit (B-399). A working set of
    //   GPU files made resident in such an app would hold its levels alike.
    // What: such an app adds the array with its full descriptor and no pixel bytes.
    // Trade-off: a headless app cannot read an atlas's pixels back from `Assets<Image>`; nothing
    //   in the client does, the recorded `AtlasSource` (PNG digest or master SHA-256, and the
    //   shape) identifies each array, and tests that need the bytes build them with
    //   `texture_array` or `gpu_texture_array` from the loader.
    pub fn apply(self, array: &mut Image) {
        if self == Self::DescriptorOnly {
            array.data = Vec::new();
        }
    }

    /// [`AtlasPixels::Upload`] when the app has a render device, else
    /// [`AtlasPixels::DescriptorOnly`].
    #[must_use]
    pub fn for_renderer(has_render_device: bool) -> Self {
        if has_render_device {
            Self::Upload
        } else {
            Self::DescriptorOnly
        }
    }
}

/// The identity of the concept atlas, admitted before every catalog identity.
const CONCEPT_SLUG: &str = "concept_video";

/// Admits every catalog identity's media (and the concept atlas) from `directory`, the bundle's
/// `textures`, adding each distinct PNG-decoded atlas's texture array to `images` for `device`
/// (with or without its pixels, as `pixels` says, B-399), and returns the registry with the
/// admission status (see the module docs). The startup system
/// [`crate::setup_bubble_assets_system`] calls it with the render device's [`MediaDevice`].
#[must_use]
pub fn load_registry(
    directory: &Path,
    catalog: &UnitCatalog,
    images: &mut Assets<Image>,
    device: MediaDevice,
    pixels: AtlasPixels,
    policy: MediaFailurePolicy,
) -> (FlipbookRegistry, ClientMediaStatus) {
    let mut registry = FlipbookRegistry::default();
    let mut residency = Residency::new(directory, device, pixels);
    let mut atlases = SharedAtlases::new(pixels);
    let (rates, rates_error) = load_rates(directory, catalog);
    let concept_media = atlases.admit(directory, CONCEPT_SLUG, device, None, images);
    let slugs: Vec<&str> = catalog
        .archetypes()
        .map(|archetype| archetype.slug.as_str())
        .collect();
    let prepared = atlases.prepare_catalog(directory, slugs, device);
    let concept_digest = concept_media.as_ref().ok().and_then(|media| {
        let audit = &media.audit;
        audit
            .png_digest
            .clone()
            .or_else(|| audit.master_sha256.clone())
    });
    let concept = register(
        directory,
        CONCEPT_SLUG,
        None,
        concept_media,
        &mut registry,
        &mut residency,
    );
    let mut entries = BTreeMap::new();
    for (archetype, media) in catalog.archetypes().zip(prepared) {
        let media = atlases
            .admit_prepared(&archetype.slug, media, concept_digest.as_deref(), images)
            .map(|media| media.retimed(&archetype.slug, &rates));
        let mut entry = register(
            directory,
            &archetype.slug,
            Some(archetype.unit_type_id),
            media,
            &mut registry,
            &mut residency,
        );
        entry.publishable = publishable_actions(catalog, archetype);
        entry.creates = archetype.created_units();
        if entry.admission.is_ok() {
            match register_stances(
                directory,
                (archetype, &rates),
                device,
                pixels,
                images,
                &mut registry,
                &mut residency,
            ) {
                Ok(uploads) => entry.uploads.extend(uploads),
                Err(error) => entry.admission = Err(Arc::new(error)),
            }
        }
        entries.insert(archetype.unit_type_id, entry);
    }
    let no_block_compression =
        std::iter::once(&concept)
            .chain(entries.values())
            .find_map(|entry| match &entry.admission {
                Err(error)
                    if matches!(
                        &**error,
                        MediaLoadError::GpuTexture { cause, .. }
                            if matches!(**cause, GpuMediaError::NoBlockCompression)
                    ) =>
                {
                    Some(entry.audit.slug.clone())
                }
                _ => None,
            });
    let placeholders = label_placeholders(directory, catalog, &mut entries);
    let summary = admission_summary(
        &entries,
        placeholders.as_ref().ok().and_then(Option::as_ref),
    );
    // Its words are for whoever audits the media. To a player they read like a fault.
    debug!("{summary}");
    let mut status = ClientMediaStatus {
        entries,
        concept,
        failure: None,
        failure_text: None,
        unusable: false,
        base_summary: summary.clone(),
        summary,
        policy,
        residency,
    };
    if let Some(atlas) = no_block_compression {
        status.record_failure(ClientMediaError::NoBlockCompression { atlas });
    }
    if let Some(error) = rates_error {
        status.record_failure(error.into());
    }
    if let Err(error) = placeholders {
        status.record_failure(error);
    }
    status.unusable = status.failure.is_some();
    (registry, status)
}

/// The playback rates of the bundle whose `textures` is `directory`, and why they could not be
/// used if they could not: every clip then plays as filmed until the failure stops presentation.
fn load_rates(
    directory: &Path,
    catalog: &UnitCatalog,
) -> (PlaybackRates, Option<PlaybackRatesError>) {
    match directory
        .parent()
        .map(|root| PlaybackRates::load_from_bundle(root, catalog))
    {
        Some(Ok(rates)) => (rates, None),
        Some(Err(error)) => (PlaybackRates::default(), Some(error)),
        None => (PlaybackRates::default(), None),
    }
}

/// The admission summary line: admitted and unavailable identities, concept copies, atlases
/// from GPU files and from PNG masters, and the interim placeholders with their authorities.
fn admission_summary(
    entries: &BTreeMap<UnitTypeId, Entry>,
    placeholders: Option<&(usize, String)>,
) -> String {
    let loaded = entries
        .values()
        .filter(|entry| entry.admission.is_ok())
        .count();
    let concept_copies = entries
        .values()
        .filter(|entry| entry.audit.status == MediaAuditStatus::KnownConceptDuplicate)
        .count();
    let from_gpu_files = entries
        .values()
        .filter(|entry| entry.admission.is_ok() && entry.audit.master_sha256.is_some())
        .count();
    let mut summary = format!("Media unapproved: {loaded} exact legacy pairs ({concept_copies} concept copies); {} catalog entries unavailable. No verified build provenance.", entries.len() - loaded);
    // Writing to a `String` cannot fail.
    let _ = write!(
        summary,
        " Atlases: {from_gpu_files} from GPU files, {} decoded from PNG masters.",
        loaded - from_gpu_files
    );
    if let Some((count, authority)) = placeholders {
        // Writing to a `String` cannot fail.
        let _ = write!(summary, " {count} interim placeholders ({authority}).");
    }
    summary
}

/// Labels the identities of the bundle's placeholder list (the list beside `directory`, the
/// bundle's `textures`) and the units of its retained mode atlases, returning how many of them
/// are admitted (identities and mode atlases together) and the grants' authorities (e.g.
/// `Q0223 (b), Q0227 (b)`); `None` for a bundle without a list (a temporary test bundle).
fn label_placeholders(
    directory: &Path,
    catalog: &UnitCatalog,
    entries: &mut BTreeMap<UnitTypeId, Entry>,
) -> Result<Option<(usize, String)>, ClientMediaError> {
    let Some(root) = directory.parent() else {
        return Ok(None);
    };
    let list = asset_baker::placeholders::PlaceholderList::load_from_bundle(root, catalog)
        .map_err(|error| ClientMediaError::PlaceholderList {
            message: error.to_string(),
        })?;
    let Some(list) = list else {
        return Ok(None);
    };
    let mut admitted = 0;
    for (_, placeholder) in list.entries() {
        // The loader checked both slugs against this catalog.
        let (Some(slug), Some(donor)) = (
            catalog.get_by_slug(&placeholder.slug),
            catalog.get_by_slug(&placeholder.donor),
        ) else {
            continue;
        };
        if let Some(entry) = entries.get_mut(&slug.unit_type_id) {
            admitted += usize::from(entry.admission.is_ok());
            entry.placeholder = Some(format!(
                "Interim placeholder media: shows {}",
                donor.display_name
            ));
        }
    }
    for (_, retained) in list.mode_entries() {
        // The loader checked the slug and its mode against this catalog.
        let Some(unit) = catalog.get_by_slug(&retained.slug) else {
            continue;
        };
        if let Some(entry) = entries.get_mut(&unit.unit_type_id) {
            admitted += usize::from(entry.admission.is_ok());
            let line = format!(
                "Interim placeholder media: {} mode keeps its earlier atlas until its clips are \
                 re-created",
                retained.mode
            );
            entry.placeholder = Some(match entry.placeholder.take() {
                Some(earlier) => format!("{earlier}; {line}"),
                None => line,
            });
        }
    }
    Ok(Some((admitted, list.authorities())))
}

/// One identity's admitted media: its own audit and metadata, the (possibly shared) texture
/// array of its pixels with what it was made from if admission uploaded it (an atlas decoded
/// from its PNG master; a GPU file is uploaded by [`residency`]), and its upload key and
/// footprint.
struct AdmittedMedia {
    audit: MediaAuditRecord,
    metadata: FlipbookAtlasMeta,
    uploaded: Option<(Handle<Image>, AtlasSource)>,
    upload: (UploadKey, AtlasFootprint),
    companion: Option<companion::AdmittedCompanion>,
}

impl AdmittedMedia {
    /// This media with the slices of its atlas `slug` that `rates` names retimed, in the plain
    /// and in the composed manifest.
    fn retimed(mut self, slug: &str, rates: &PlaybackRates) -> Self {
        rates.retime(slug, &mut self.metadata);
        if let Some(companion) = &mut self.companion {
            rates.retime(slug, &mut companion.composed);
        }
        self
    }
}

/// The GPU texture array of one decoded PNG, what it was made from, and the alpha range its
/// decode measured.
struct SharedAtlas {
    texture: Handle<Image>,
    source: AtlasSource,
    alpha_range: [u8; 2],
}

/// The atlases decoded from PNG masters so far at startup, keyed by the PNG's BLAKE3 digest and
/// the frame split its texture array's layers follow (`frame_height`, `total_frames`; the width
/// and strip height are the PNG's own, so equal bytes give equal values), and whether their
/// arrays keep their pixels ([`AtlasPixels`]). GPU files are shared by their [`UploadKey`] in
/// [`Residency`] instead.
struct SharedAtlases {
    by_png: BTreeMap<(String, u32, u32), SharedAtlas>,
    pixels: AtlasPixels,
}

impl SharedAtlases {
    /// No atlas decoded yet; each array added later keeps its pixels as `pixels` says.
    fn new(pixels: AtlasPixels) -> Self {
        Self {
            by_png: BTreeMap::new(),
            pixels,
        }
    }

    /// Admits `slug`'s own files from `directory`: its GPU file if it ships one
    /// ([`Self::admit_gpu`]), else its PNG master, which it reads and checks, then decodes and
    /// uploads unless an identity admitted earlier had a PNG with the same digest and frame
    /// split, whose images it then shares. Each identity keeps its own metadata and audit
    /// record; `concept_digest` (the concept atlas's PNG BLAKE3 or master SHA-256) marks a
    /// concept copy as in [`MediaAuditRecord::loaded`].
    ///
    /// # Errors
    /// The identity's first read, check or decode failure; nothing is shared for it.
    // PERFORMANCE RATIONALE:
    // Why: startup admits every catalog identity, and interim placeholders (plan
    //   `2026-12-15-swarm-playable.md`, D-1 and Amendment 2) are byte copies of a few donor PNGs:
    //   110 of the 150 shipped atlases share 40 distinct PNGs. Decoding and uploading each copy
    //   took 4.55 GiB of RGBA and doubled GPU-test startup (status_gpu_tests: 22-30 s without
    //   the 71 Coven and Enclave copies, 55-68 s with them).
    // What: decode and upload one texture array per distinct (PNG digest or master SHA-256,
    //   frame split); later identities with those bytes reuse the handle.
    // Trade-off: identities may share an `Image` handle, so no code may mutate a unit's atlas
    //   image in place (none does: atlases are immutable once admitted); each identity's files
    //   are still read and checked, so admission and the digest evidence stay per identity.
    fn admit(
        &mut self,
        directory: &Path,
        slug: &str,
        device: MediaDevice,
        concept_digest: Option<&str>,
        images: &mut Assets<Image>,
    ) -> Result<AdmittedMedia, MediaLoadError> {
        let prepared = prepare_read(directory, slug, device);
        self.admit_prepared(slug, prepared, concept_digest, images)
    }

    /// Admits `slug` from `prepared` exactly as [`Self::admit`] would from its files: an
    /// identity that ships a GPU file is admitted from it ([`admit_gpu`]); a decode made ahead
    /// of time is used only for an identity no earlier identity shares a key with (otherwise it
    /// shares that identity's arrays), and files read but not decoded are decoded here unless an
    /// earlier identity's arrays can be shared.
    ///
    /// # Errors
    /// As [`Self::admit`].
    fn admit_prepared(
        &mut self,
        slug: &str,
        prepared: PreparedMedia,
        concept_digest: Option<&str>,
        images: &mut Assets<Image>,
    ) -> Result<AdmittedMedia, MediaLoadError> {
        let media = match prepared {
            PreparedMedia::Gpu(checked) => return Ok(admit_gpu(slug, (*checked)?, concept_digest)),
            PreparedMedia::Decoded(media) => media?,
            PreparedMedia::Read(files) => {
                let files = files?;
                let key = atlas_key(&files.png_digest, &files.metadata);
                if let Some(shared) = self.by_png.get(&key) {
                    return Ok(AdmittedMedia {
                        audit: MediaAuditRecord::loaded_shared(
                            slug,
                            &files,
                            shared.alpha_range,
                            concept_digest,
                        ),
                        upload: png_upload(slug, &files.png_digest, &files.metadata),
                        metadata: files.metadata,
                        uploaded: Some((shared.texture.clone(), shared.source.clone())),
                        companion: None,
                    });
                }
                files.decode()?
            }
        };
        let upload = png_upload(slug, &media.png_digest, &media.metadata);
        let audit = MediaAuditRecord::loaded(slug, &media, concept_digest);
        let key = atlas_key(&media.png_digest, &media.metadata);
        let (texture, source) = upload_atlas(
            images,
            &media.metadata,
            media.rgba,
            &media.png_digest,
            self.pixels,
        );
        self.by_png.insert(
            key,
            SharedAtlas {
                texture: texture.clone(),
                source: source.clone(),
                alpha_range: media.alpha_range,
            },
        );
        Ok(AdmittedMedia {
            audit,
            metadata: media.metadata,
            uploaded: Some((texture, source)),
            upload,
            companion: None,
        })
    }

    /// What admission needs of every identity in `slugs`, in `slugs` order, read ahead from
    /// `directory`: on [`Self::prepare_in_parallel`]'s worker pool when the arrays keep their
    /// pixels; read lazily one identity at a time otherwise, since a renderer-less app holds one
    /// PNG at a time and libtest already runs one such client per test thread (B-399).
    fn prepare_catalog<'a>(
        &self,
        directory: &'a Path,
        slugs: Vec<&'a str>,
        device: MediaDevice,
    ) -> Box<dyn Iterator<Item = PreparedMedia> + 'a> {
        match self.pixels {
            AtlasPixels::Upload => Box::new(
                self.prepare_in_parallel(directory, &slugs, device, load_workers())
                    .into_iter(),
            ),
            AtlasPixels::DescriptorOnly => Box::new(
                slugs
                    .into_iter()
                    .map(move |slug| prepare_read(directory, slug, device)),
            ),
        }
    }

    /// Reads the files of every identity in `slugs`, then decodes, ahead of admission, the PNG
    /// of each identity that is the first (in `slugs` order) with its key and shares it with no
    /// atlas admitted so far; both steps run on up to `workers` threads. Returns one
    /// [`PreparedMedia`] per slug, in `slugs` order, for [`Self::admit_prepared`]: admitting
    /// them in that order gives the same arrays, handles, audits and errors as [`Self::admit`]
    /// on each slug in turn.
    // PERFORMANCE RATIONALE:
    // Why: a rendering client decodes every distinct shipped atlas at startup, 174 PNGs and
    //   4.81 GiB of RGBA on 2026-12-18. Decoded on one thread this took about 20 s of each GPU
    //   test child, which pushed the slowest radv children past their 120 s limit (B-401).
    // What: the reads and the decodes, which touch no shared state, run on a bounded pool of
    //   scoped threads; deduplication, uploads and registration stay serial, in catalog order.
    // Trade-off: every identity's PNG bytes (0.9 GiB compressed) are held at once until
    //   admitted instead of one at a time, and the code needs this second, prepared admission
    //   path beside the serial one (a unit test holds the two equal). A renderer-less app, which
    //   keeps no pixels and of which libtest runs one per test thread, stays on the serial path.
    fn prepare_in_parallel(
        &self,
        directory: &Path,
        slugs: &[&str],
        device: MediaDevice,
        workers: NonZeroUsize,
    ) -> Vec<PreparedMedia> {
        let read = map_in_parallel(slugs.to_vec(), workers, |slug| {
            prepare_read(directory, slug, device)
        });
        let mut keys: BTreeSet<_> = self.by_png.keys().cloned().collect();
        let mut decodes = Vec::new();
        let mut prepared: Vec<Option<PreparedMedia>> = read
            .into_iter()
            .map(|prepared| match prepared {
                PreparedMedia::Read(Ok(files))
                    if keys.insert(atlas_key(&files.png_digest, &files.metadata)) =>
                {
                    decodes.push(files);
                    None
                }
                prepared => Some(prepared),
            })
            .collect();
        let mut decoded = map_in_parallel(decodes, workers, UnitMediaFiles::decode).into_iter();
        for slot in prepared.iter_mut().filter(|slot| slot.is_none()) {
            *slot = decoded.next().map(PreparedMedia::Decoded);
        }
        // Each empty slot pushed one decode, in the same order, so every slot is now filled.
        prepared.into_iter().flatten().collect()
    }
}

/// The key of an atlas's texture arrays: its PNG's BLAKE3 digest and the frame split its layers
/// follow (see [`SharedAtlases`]).
fn atlas_key(png_digest: &str, metadata: &FlipbookAtlasMeta) -> (String, u32, u32) {
    (
        png_digest.to_owned(),
        metadata.frame_height,
        metadata.total_frames,
    )
}

/// One identity's media made ready ahead of admission (see
/// [`SharedAtlases::prepare_in_parallel`]).
enum PreparedMedia {
    /// The identity's GPU file and companion as read and checked ([`check_gpu`]), or why they are
    /// refused.
    Gpu(Box<Result<CheckedGpuMedia, MediaLoadError>>),
    /// The identity's files as read and checked, or why they could not be; not decoded.
    Read(Result<UnitMediaFiles, MediaLoadError>),
    /// The decode of the identity's PNG, which no earlier identity shares.
    Decoded(Result<LoadedUnitMedia, MediaLoadError>),
}

/// What admission needs read ahead for `slug` in `directory`: its GPU file as checked for
/// `device` ([`check_gpu`]) when it ships one, else its PNG master's files as read and checked
/// ([`read_unit_media`]), after refusing a companion beside a PNG-only identity (see
/// [`companion::refuse_png_companion`]).
fn prepare_read(directory: &Path, slug: &str, device: MediaDevice) -> PreparedMedia {
    match has_gpu_media(directory, slug) {
        Ok(true) => PreparedMedia::Gpu(Box::new(check_gpu(directory, slug, device))),
        Ok(false) => PreparedMedia::Read(
            companion::refuse_png_companion(directory, slug)
                .and_then(|()| read_unit_media(directory, slug, device.limits)),
        ),
        Err(error) => PreparedMedia::Read(Err(error)),
    }
}

/// An identity's GPU file as read and checked, and its damaged companion if it ships one.
type CheckedGpuMedia = (UnitGpuMediaFiles, Option<companion::AdmittedCompanion>);

/// Reads and checks `slug`'s GPU file (its manifest, provenance record and KTX2 header, see the
/// module docs) and its companion; no level is read.
///
/// # Errors
/// The read and check failures of [`read_unit_gpu_media`]; [`GpuMediaError::NoBlockCompression`]
/// for a BC7 file on a device without BC.
fn check_gpu(
    directory: &Path,
    slug: &str,
    device: MediaDevice,
) -> Result<CheckedGpuMedia, MediaLoadError> {
    let files = read_gpu_files(directory, slug, device)?;
    let companion = companion::admit_companion(directory, slug, &files, device.limits)?;
    Ok((files, companion))
}

/// Admits `slug` from its GPU file alone, `checked` by [`check_gpu`]; nothing is uploaded
/// ([`residency`] uploads it when a working set needs it).
fn admit_gpu(
    slug: &str,
    (files, companion): CheckedGpuMedia,
    concept_digest: Option<&str>,
) -> AdmittedMedia {
    AdmittedMedia {
        audit: MediaAuditRecord::loaded_gpu(slug, &files, concept_digest),
        upload: gpu_upload(slug, &files),
        metadata: files.manifest.metadata,
        uploaded: None,
        companion,
    }
}

/// The upload key and GPU footprint of `atlas`, decoded from a PNG with BLAKE3 digest `digest`:
/// one RGBA8 level, no chain.
fn png_upload(
    atlas: &str,
    digest: &str,
    metadata: &FlipbookAtlasMeta,
) -> (UploadKey, AtlasFootprint) {
    (
        (
            AtlasKind::Png,
            digest.to_owned(),
            metadata.frame_height,
            metadata.total_frames,
        ),
        AtlasFootprint {
            atlas: atlas.to_owned(),
            format: ktx2_file::TextureFormat::Rgba8Srgb,
            width: metadata.frame_width,
            height: metadata.frame_height,
            layers: metadata.total_frames,
            levels: 1,
            has_chain: false,
        },
    )
}

/// The upload key and GPU footprint of `atlas`'s GPU file `files`, from its header.
fn gpu_upload(atlas: &str, files: &UnitGpuMediaFiles) -> (UploadKey, AtlasFootprint) {
    let metadata = &files.manifest.metadata;
    (
        (
            AtlasKind::Ktx2,
            files.master_sha256.clone(),
            metadata.frame_height,
            metadata.total_frames,
        ),
        AtlasFootprint {
            atlas: atlas.to_owned(),
            format: files.header.format,
            width: files.header.width,
            height: files.header.height,
            layers: files.header.layers,
            levels: files.header.level_count,
            has_chain: true,
        },
    )
}

/// Reads and checks `slug`'s GPU file for `device`: [`read_unit_gpu_media`], then refuses a BC7
/// file on a device without BC.
/// Reads and checks atlas `name`'s files in `directory` as admission does, for a CPU-only caller
/// that must know an atlas would be admitted without uploading it (the showcase storyboard's
/// "has media" check): when `<name>.ktx2` exists, its manifest, provenance record and KTX2
/// header ([`read_unit_gpu_media`], no texel decoded and the PNG master never read); otherwise
/// its manifest and decoded PNG master ([`load_unit_media`]), the path work package 1b removes.
/// Device limits are not checked (`None`): the caller has no device.
///
/// Returns the atlas's checked manifest.
///
/// # Errors
/// The first [`MediaLoadError`] of the path taken; a GPU file that does not match its manifest
/// or provenance is an error even when a PNG master is present, as at admission.
pub fn check_atlas_files(
    directory: &Path,
    name: &str,
) -> Result<FlipbookAtlasMeta, MediaLoadError> {
    if has_gpu_media(directory, name)? {
        return Ok(read_unit_gpu_media(directory, name, None)?
            .manifest
            .metadata);
    }
    Ok(load_unit_media(directory, name, None)?.metadata)
}

fn read_gpu_files(
    directory: &Path,
    slug: &str,
    device: MediaDevice,
) -> Result<UnitGpuMediaFiles, MediaLoadError> {
    let files = read_unit_gpu_media(directory, slug, device.limits)?;
    if files.header.format == ktx2_file::TextureFormat::Bc7Srgb && !device.block_compression {
        return Err(MediaLoadError::GpuTexture {
            path: files.path,
            cause: Box::new(GpuMediaError::NoBlockCompression),
        });
    }
    Ok(files)
}

fn register(
    directory: &Path,
    slug: &str,
    unit_type: Option<UnitTypeId>,
    media: Result<AdmittedMedia, MediaLoadError>,
    registry: &mut FlipbookRegistry,
    residency: &mut Residency,
) -> Entry {
    let media = match media {
        Ok(media) => media,
        Err(error) => {
            return Entry {
                audit: MediaAuditRecord::failed(slug, &error),
                admission: Err(Arc::new(error)),
                publishable: ActionSet::EMPTY,
                creates: Vec::new(),
                placeholder: None,
                uploads: Vec::new(),
                companion: None,
            }
        }
    };
    let AdmittedMedia {
        audit,
        metadata,
        uploaded,
        upload,
        companion,
    } = media;
    if let Some(id) = unit_type {
        registry.manifests_by_id.insert(id, metadata.clone());
    }
    registry.manifests.insert(slug.into(), metadata.clone());
    let slot = Slot::Atlas {
        unit_type,
        name: slug.to_owned(),
    };
    match uploaded {
        Some((texture, source)) => {
            slot.bind(registry, &texture);
            registry.atlas_sources.insert(texture.id(), source);
            residency
                .resident
                .entry(upload.0.clone())
                .or_insert(texture);
        }
        None => residency.add_gpu_slot(&upload.0, slug, slot),
    }
    if let Some(companion) = &companion {
        residency.add_composed_slot(
            &companion.key,
            slug,
            Slot::Composed {
                unit_type,
                name: slug.to_owned(),
                plain: metadata.clone(),
                composed: companion.composed.clone(),
            },
        );
    }
    Entry {
        audit,
        admission: Ok(Admitted {
            metadata,
            metadata_path: directory.join(format!("{slug}.flipbook.ron")),
            key: upload.0.clone(),
        }),
        publishable: ActionSet::EMPTY,
        creates: Vec::new(),
        placeholder: None,
        uploads: vec![upload],
        companion,
    }
}

/// Adds the texture array of an atlas (see [`texture_array`]) decoded from the PNG with BLAKE3
/// digest `png_digest`, and returns its handle with what it was made from. With
/// [`AtlasPixels::DescriptorOnly`] the added array holds no pixel bytes (the `rgba` buffer is
/// freed here); its descriptor and the returned source are those of the full array.
fn upload_atlas(
    images: &mut Assets<Image>,
    metadata: &FlipbookAtlasMeta,
    rgba: Vec<u8>,
    png_digest: &str,
    pixels: AtlasPixels,
) -> (Handle<Image>, AtlasSource) {
    let mut array = texture_array(metadata, rgba);
    pixels.apply(&mut array);
    let source = AtlasSource {
        origin: AtlasOrigin::Png {
            blake3: png_digest.to_owned(),
        },
        size: array.texture_descriptor.size,
        dimension: array.texture_descriptor.dimension,
        format: array.texture_descriptor.format,
    };
    (images.add(array), source)
}

/// The texture array of an atlas: one layer per frame of the vertical strip `rgba`, sRGB
/// colour with the atlas's own alpha (straight for a matted atlas, 255 for an opaque one).
///
/// The image lives only in the render world ([`RenderAssetUsages::RENDER_WORLD`]): once Bevy
/// has uploaded it, it leaves the main world's `Assets<Image>`, so no client process keeps a
/// CPU copy of any atlas (B-388). It may be the source of a copy (`COPY_SRC`), from which the
/// Lab portrait ([`crate::lab_portrait`]) takes the frame it shows.
#[must_use]
pub fn texture_array(metadata: &FlipbookAtlasMeta, rgba: Vec<u8>) -> Image {
    let mut array = Image::new(
        Extent3d {
            width: metadata.frame_width,
            height: metadata.frame_height,
            depth_or_array_layers: metadata.total_frames,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    array.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    array.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    array
}

/// The texture array of a GPU file: one layer per frame with its whole mip chain, BC7 sRGB
/// (`Bc7RgbaUnormSrgb`) or, for an identity the owner keeps uncompressed, RGBA8 sRGB, sampled
/// trilinearly ([`atlas_sampler`]).
///
/// Like [`texture_array`], it lives only in the render world and may be the source of a copy.
/// The file stores each level's layers together (level-major); Bevy uploads an image's data
/// layer by layer, each with its whole chain (`TextureDataOrder::LayerMajor`, Bevy 0.15's
/// `GpuImage`), so the levels are interleaved here.
#[must_use]
pub fn gpu_texture_array(texture: &TextureArray) -> Image {
    let layers = texture.layers as usize;
    let mut data = Vec::with_capacity(texture.levels.iter().map(Vec::len).sum());
    for layer in 0..layers {
        for level in &texture.levels {
            let per_layer = level.len() / layers.max(1);
            data.extend_from_slice(&level[layer * per_layer..(layer + 1) * per_layer]);
        }
    }
    let format = match texture.format {
        ktx2_file::TextureFormat::Bc7Srgb => TextureFormat::Bc7RgbaUnormSrgb,
        ktx2_file::TextureFormat::Rgba8Srgb => TextureFormat::Rgba8UnormSrgb,
    };
    let mip_level_count = u32::try_from(texture.levels.len()).unwrap_or(u32::MAX);
    Image {
        data,
        texture_descriptor: TextureDescriptor {
            label: None,
            size: Extent3d {
                width: texture.width,
                height: texture.height,
                depth_or_array_layers: texture.layers,
            },
            mip_level_count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(atlas_sampler()),
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        }),
        asset_usage: RenderAssetUsages::RENDER_WORLD,
    }
}

/// The sampler of a GPU file's atlas: linear magnification, minification and mip filtering
/// (trilinear), clamped to the edge.
#[must_use]
pub fn atlas_sampler() -> ImageSamplerDescriptor {
    ImageSamplerDescriptor::linear()
}

/// Admits the mode atlas of each of `archetype`'s modes and the loaded atlas of each of its
/// loads that ships one (see the module docs) into `registry` under its [`AtlasStance`] (a GPU
/// file into `residency`, which binds it there while it is resident), and returns their upload
/// keys and footprints.
///
/// # Errors
/// The first such atlas that cannot be loaded, lacks a slice its mode or load needs, or belongs
/// to a mode whose index the snapshot cannot publish (more than 256 modes); nothing of that mode
/// or load is registered.
fn register_stances(
    directory: &Path,
    (archetype, rates): (&UnitArchetype, &PlaybackRates),
    device: MediaDevice,
    pixels: AtlasPixels,
    images: &mut Assets<Image>,
    registry: &mut FlipbookRegistry,
    residency: &mut Residency,
) -> Result<Vec<(UploadKey, AtlasFootprint)>, MediaLoadError> {
    let mut uploads = Vec::new();
    // GPU slots join the residency only once every mode and load is admitted.
    let mut gpu_slots = Vec::new();
    for (stance, atlas, required) in atlas_stances(archetype) {
        let name = atlas.atlas_name();
        let (png_path, metadata_path) = media_paths(directory, &name)?;
        let gpu = has_gpu_media(directory, &name)?;
        if !gpu && !png_path.exists() && !metadata_path.exists() {
            continue;
        }
        let (mut metadata, upload) = if gpu {
            let files = read_gpu_files(directory, &name, device)?;
            let upload = gpu_upload(&name, &files);
            (files.manifest.metadata, ModeUpload::Gpu(upload))
        } else {
            let media = load_unit_media(directory, &name, device.limits)?;
            uploads.push(png_upload(&name, &media.png_digest, &media.metadata));
            (media.metadata.clone(), ModeUpload::Png(media))
        };
        require_slices(&metadata, &metadata_path, &required)?;
        rates.retime(&name, &mut metadata);
        let stance = stance.ok_or_else(|| MediaLoadError::Representation {
            path: metadata_path.clone(),
            reason: "a mode index beyond 255 cannot be published by the snapshot".into(),
        })?;
        let unit_type = archetype.unit_type_id;
        match upload {
            ModeUpload::Gpu((key, footprint)) => {
                let slot = Slot::Stance {
                    unit_type,
                    stance,
                    meta: metadata,
                };
                gpu_slots.push((key.clone(), name, slot));
                uploads.push((key, footprint));
            }
            ModeUpload::Png(media) => {
                let (texture, source) = upload_atlas(
                    images,
                    &media.metadata,
                    media.rgba,
                    &media.png_digest,
                    pixels,
                );
                registry.atlas_sources.insert(texture.id(), source);
                registry.bind_stance(
                    unit_type,
                    stance,
                    ModeAtlas {
                        meta: metadata,
                        texture,
                    },
                );
            }
        }
    }
    for (key, name, slot) in gpu_slots {
        residency.add_gpu_slot(&key, &name, slot);
    }
    Ok(uploads)
}

/// Every atlas `archetype` may ship beside its default one, with the slices it must hold: its
/// modes' in catalog order, then its loads'. The key is `None` for a mode whose index the
/// snapshot cannot publish.
fn atlas_stances(
    archetype: &UnitArchetype,
) -> impl Iterator<Item = (Option<AtlasStance>, ModeAtlasId<'_>, Vec<SliceKey>)> {
    let atlas = |stance| ModeAtlasId {
        slug: &archetype.slug,
        stance,
    };
    let modes = archetype
        .modes
        .iter()
        .enumerate()
        .map(move |(index, mode)| {
            (
                u8::try_from(index).ok().map(AtlasStance::Mode),
                atlas(mode.mode_name.as_str()),
                required_mode_slices(archetype, mode),
            )
        });
    let loads = load_stances(archetype).map(move |(kind, stance)| {
        (
            Some(AtlasStance::Load(kind)),
            atlas(stance),
            REQUIRED_LOAD_SLICES.to_vec(),
        )
    });
    modes.chain(loads)
}

/// A mode or loaded atlas's files, read and checked, before upload.
enum ModeUpload {
    /// Its GPU file's upload key and footprint (uploaded by [`residency`]).
    Gpu((UploadKey, AtlasFootprint)),
    /// Its decoded PNG master.
    Png(LoadedUnitMedia),
}

/// Stops presentation after a typed media failure and preserves visible diagnostics.
/// The application error exit also makes native verification failures observable.
pub(crate) fn reject(
    error: ClientMediaError,
    status: &mut ClientMediaStatus,
    lab: &mut crate::LabState,
    exit: &mut EventWriter<'_, AppExit>,
) {
    error!("Media presentation failed: {error}");
    lab.battle_failure = Some(error.to_string());
    lab.battle_paused = true;
    status.record_failure(error);
    if status.policy.fail_fast {
        exit.send(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_baker::{manifest::AtlasAlpha, ActionSlice, FlipbookLayout};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A one-action vertical strip of `total_frames` frames of 2×`frame_height` pixels.
    fn meta(name: &str, frame_height: u32, total_frames: u32) -> FlipbookAtlasMeta {
        FlipbookAtlasMeta {
            name: name.to_owned(),
            frame_width: 2,
            frame_height,
            fps: 12,
            total_frames,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([(
                AnimState::Idle,
                ActionSlice {
                    start_frame: 0,
                    frame_count: total_frames,
                    looping: true,
                    hold_last_frame: false,
                    duration_ms: None,
                },
            )]),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: AtlasAlpha::Opaque,
        }
    }

    /// Writes `name`'s metadata and a 2×4 PNG whose pixels all have red `shade`.
    fn write(directory: &Path, meta: &FlipbookAtlasMeta, shade: u8) -> TestResult {
        std::fs::write(
            directory.join(format!("{}.flipbook.ron", meta.name)),
            ron::to_string(meta)?,
        )?;
        image::RgbaImage::from_pixel(2, 4, image::Rgba([shade, 0, 0, 255]))
            .save(directory.join(format!("{}.png", meta.name)))?;
        Ok(())
    }

    #[test]
    fn byte_identical_atlases_are_decoded_and_uploaded_once_and_keep_their_own_evidence(
    ) -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), &meta("donor", 2, 2), 10)?;
        write(dir.path(), &meta("copy", 2, 2), 10)?;
        write(dir.path(), &meta("other", 2, 2), 200)?;
        // Same PNG bytes, another frame split: its texture array has other layers.
        write(dir.path(), &meta("resplit", 4, 1), 10)?;
        let mut images = Assets::<Image>::default();
        let mut atlases = SharedAtlases::new(AtlasPixels::Upload);
        let mut admit =
            |slug: &str| atlases.admit(dir.path(), slug, MediaDevice::CPU_ONLY, None, &mut images);
        let donor = admit("donor")?;
        let copy = admit("copy")?;
        let other = admit("other")?;
        let resplit = admit("resplit")?;
        let uploaded = |media: &AdmittedMedia| media.uploaded.clone().ok_or("a PNG is uploaded");
        let (donor_texture, donor_source) = uploaded(&donor)?;
        let (copy_texture, copy_source) = uploaded(&copy)?;
        let (other_texture, other_source) = uploaded(&other)?;
        let (resplit_texture, resplit_source) = uploaded(&resplit)?;

        assert_eq!(copy_texture, donor_texture);
        assert_eq!(copy_source, donor_source);
        assert_ne!(other_texture, donor_texture);
        assert_ne!(other_source.origin, donor_source.origin);
        assert_ne!(resplit_texture, donor_texture);
        assert_eq!(resplit_source.origin, donor_source.origin);
        assert_ne!(resplit_source.size, donor_source.size);
        // donor, other and resplit each upload one array and nothing else; the copy none.
        assert_eq!(images.len(), 3);

        assert_eq!(copy.metadata.name, "copy");
        assert_eq!(copy.audit.slug, "copy");
        assert_eq!(copy.audit.png_digest, donor.audit.png_digest);
        assert_ne!(copy.audit.metadata_digest, donor.audit.metadata_digest);
        assert_eq!(copy.audit.alpha_range, Some([255, 255]));
        assert_eq!(resplit.metadata.total_frames, 1);
        Ok(())
    }

    #[test]
    fn a_failed_identity_shares_nothing_and_reports_its_own_error() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), &meta("donor", 2, 2), 10)?;
        let mut images = Assets::<Image>::default();
        let mut atlases = SharedAtlases::new(AtlasPixels::Upload);
        atlases.admit(
            dir.path(),
            "donor",
            MediaDevice::CPU_ONLY,
            None,
            &mut images,
        )?;
        // A copy whose metadata names another identity is refused before any sharing.
        std::fs::copy(dir.path().join("donor.png"), dir.path().join("copy.png"))?;
        std::fs::write(
            dir.path().join("copy.flipbook.ron"),
            ron::to_string(&meta("donor", 2, 2))?,
        )?;
        assert!(matches!(
            atlases.admit(dir.path(), "copy", MediaDevice::CPU_ONLY, None, &mut images),
            Err(MediaLoadError::Representation { .. })
        ));
        assert!(matches!(
            atlases.admit(
                dir.path(),
                "absent",
                MediaDevice::CPU_ONLY,
                None,
                &mut images
            ),
            Err(MediaLoadError::Io { .. })
        ));
        assert_eq!(images.len(), 1);
        Ok(())
    }

    /// B-399: an app without a renderer admits the same atlas with the same source, audit and
    /// array descriptor, but the array holds no pixel bytes; a rendering app's holds all of them.
    #[test]
    fn a_renderer_less_app_keeps_each_atlas_descriptor_without_its_pixels() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), &meta("donor", 2, 2), 10)?;
        let mut rendered = Assets::<Image>::default();
        let mut headless = Assets::<Image>::default();
        let full = SharedAtlases::new(AtlasPixels::for_renderer(true)).admit(
            dir.path(),
            "donor",
            MediaDevice::CPU_ONLY,
            None,
            &mut rendered,
        )?;
        let bare = SharedAtlases::new(AtlasPixels::for_renderer(false)).admit(
            dir.path(),
            "donor",
            MediaDevice::CPU_ONLY,
            None,
            &mut headless,
        )?;
        let (full_texture, full_source) = full.uploaded.ok_or("a PNG array is uploaded")?;
        let (bare_texture, bare_source) = bare.uploaded.ok_or("a PNG array is uploaded")?;
        assert_eq!(bare_source, full_source);
        assert_eq!(bare.audit.png_digest, full.audit.png_digest);
        assert_eq!(bare.audit.alpha_range, full.audit.alpha_range);
        assert_eq!(bare.audit.status, full.audit.status);
        let full_image = rendered.get(&full_texture).ok_or("the full array")?;
        let bare_image = headless.get(&bare_texture).ok_or("the bare array")?;
        assert_eq!(full_image.data.len(), 2 * 2 * 2 * 4, "every texel's RGBA");
        assert!(
            bare_image.data.is_empty(),
            "no pixel bytes without a renderer"
        );
        assert_eq!(bare_image.texture_descriptor, full_image.texture_descriptor);
        assert_eq!(
            bare_image.texture_view_descriptor,
            full_image.texture_view_descriptor
        );
        assert_eq!(bare_image.asset_usage, full_image.asset_usage);
        Ok(())
    }

    /// B-388: an admitted atlas is uploaded once, to the render world only, as a copyable
    /// texture array, and its source records the PNG's digest and the array's shape; nothing
    /// else (no whole-strip portrait) is added for it.
    #[test]
    fn an_atlas_lives_only_in_the_render_world_as_one_texture_array() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), &meta("donor", 2, 2), 10)?;
        let mut images = Assets::<Image>::default();
        let mut atlases = SharedAtlases::new(AtlasPixels::Upload);
        let donor = atlases.admit(
            dir.path(),
            "donor",
            MediaDevice::CPU_ONLY,
            None,
            &mut images,
        )?;
        assert_eq!(images.len(), 1, "one image per atlas, no portrait strip");
        let (donor_texture, donor_source) = donor.uploaded.clone().ok_or("a PNG is uploaded")?;
        let image = images.get(&donor_texture).ok_or("the array is added")?;
        assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
        assert!(image
            .texture_descriptor
            .usage
            .contains(TextureUsages::COPY_SRC));
        assert_eq!(
            image
                .texture_view_descriptor
                .as_ref()
                .and_then(|view| view.dimension),
            Some(TextureViewDimension::D2Array)
        );
        assert_eq!(
            donor_source,
            AtlasSource {
                origin: AtlasOrigin::Png {
                    blake3: donor.audit.png_digest.clone().ok_or("digest")?,
                },
                size: Extent3d {
                    width: 2,
                    height: 2,
                    depth_or_array_layers: 2,
                },
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
            }
        );
        Ok(())
    }

    /// A GPU file's levels are stored level by level; Bevy uploads layer by layer, each with its
    /// chain, so `gpu_texture_array` interleaves them, keeps every level and samples trilinearly.
    /// `check_atlas_files` takes admission's path: a PNG master when no GPU file exists, and a
    /// GPU file, when one exists, even if a valid PNG master sits beside it.
    #[test]
    fn checking_atlas_files_follows_admission_and_never_falls_back_to_the_png() -> TestResult {
        let dir = tempfile::tempdir()?;
        let donor = meta("donor", 2, 2);
        write(dir.path(), &donor, 10)?;
        assert_eq!(check_atlas_files(dir.path(), "donor")?, donor);
        // A GPU file without a provenance record is refused; the PNG is not used instead.
        std::fs::write(dir.path().join("donor.ktx2"), b"not a ktx2 file")?;
        assert!(matches!(
            check_atlas_files(dir.path(), "donor"),
            Err(MediaLoadError::GpuTexture { .. })
        ));
        assert!(check_atlas_files(dir.path(), "absent").is_err());
        assert!(matches!(
            check_atlas_files(dir.path(), "../escape"),
            Err(MediaLoadError::InvalidSlug { .. })
        ));
        Ok(())
    }

    /// What one admission left behind, comparable across two loaders: the audit (as its RON),
    /// the metadata, the handle, the source and the added array's bytes; or the error's text.
    fn admitted_view(
        admitted: Result<AdmittedMedia, MediaLoadError>,
        images: &Assets<Image>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Ok(match admitted {
            Ok(media) => {
                let (texture, source) = media.uploaded.as_ref().ok_or("a PNG array")?;
                let image = images.get(texture).ok_or("the array is added")?;
                format!(
                    "{} {:?} {:?} {:?} {:?} {:?}",
                    ron::to_string(&media.audit)?,
                    media.metadata,
                    texture.id(),
                    source,
                    image.texture_descriptor,
                    image.data,
                )
            }
            Err(error) => format!("error: {error}"),
        })
    }

    /// B-401: admitting identities prepared on several threads gives exactly what the serial
    /// loader gives, identity by identity and in order: the same audits and errors, the same
    /// shared and distinct arrays with the same handles, and the same pixel bytes.
    #[test]
    fn the_parallel_loader_admits_exactly_what_the_serial_loader_admits() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), &meta("first", 2, 2), 10)?;
        write(dir.path(), &meta("copy", 2, 2), 10)?;
        write(dir.path(), &meta("other", 2, 2), 200)?;
        write(dir.path(), &meta("resplit", 4, 1), 10)?;
        write(dir.path(), &meta("third", 2, 2), 90)?;
        write(dir.path(), &meta("copy_of_third", 2, 2), 90)?;
        // A PNG that does not decode, and a byte copy of it: each reports its own error.
        for slug in ["broken", "broken_copy"] {
            std::fs::write(
                dir.path().join(format!("{slug}.flipbook.ron")),
                ron::to_string(&meta(slug, 2, 2))?,
            )?;
            // Its header is whole, so it reads; its pixel data and end are cut, so it fails to
            // decode.
            let mut png = std::fs::read(dir.path().join("first.png"))?;
            png.truncate(png.len().saturating_sub(20));
            std::fs::write(dir.path().join(format!("{slug}.png")), png)?;
        }
        let slugs = [
            "copy",
            "first",
            "other",
            "absent",
            "resplit",
            "broken",
            "third",
            "broken_copy",
            "copy_of_third",
            "concept",
        ];
        // `concept` is admitted before the others, as `load_registry` admits the concept atlas.
        write(dir.path(), &meta("concept", 2, 2), 90)?;

        let mut serial_images = Assets::<Image>::default();
        let mut serial = SharedAtlases::new(AtlasPixels::Upload);
        let mut expected = vec![admitted_view(
            serial.admit(
                dir.path(),
                "concept",
                MediaDevice::CPU_ONLY,
                None,
                &mut serial_images,
            ),
            &serial_images,
        )?];
        for slug in slugs {
            let admitted = serial.admit(
                dir.path(),
                slug,
                MediaDevice::CPU_ONLY,
                Some("digest"),
                &mut serial_images,
            );
            expected.push(admitted_view(admitted, &serial_images)?);
        }

        for workers in [1, 3, 16] {
            let workers = NonZeroUsize::new(workers).ok_or("workers")?;
            let mut images = Assets::<Image>::default();
            let mut atlases = SharedAtlases::new(AtlasPixels::Upload);
            let mut actual = vec![admitted_view(
                atlases.admit(
                    dir.path(),
                    "concept",
                    MediaDevice::CPU_ONLY,
                    None,
                    &mut images,
                ),
                &images,
            )?];
            let prepared =
                atlases.prepare_in_parallel(dir.path(), &slugs, MediaDevice::CPU_ONLY, workers);
            assert_eq!(prepared.len(), slugs.len());
            for (slug, media) in slugs.into_iter().zip(prepared) {
                let admitted = atlases.admit_prepared(slug, media, Some("digest"), &mut images);
                actual.push(admitted_view(admitted, &images)?);
            }
            assert_eq!(actual, expected, "{workers} workers");
            assert_eq!(images.len(), serial_images.len(), "{workers} workers");
        }
        // concept/third/copy_of_third share, first/copy share, other and resplit stand alone.
        assert_eq!(serial_images.len(), 4);
        assert_eq!(
            expected
                .iter()
                .filter(|view| view.starts_with("error"))
                .count(),
            3
        );
        Ok(())
    }

    #[test]
    fn a_gpu_file_becomes_a_layer_major_render_world_array_with_its_mips() {
        // Two 8×8 layers of RGBA8: level 0 holds bytes 1 (layer 0) and 2 (layer 1), level 1
        // (4×4) bytes 3 and 4.
        let level = |size: usize, first: u8| {
            let mut bytes = vec![first; size * size * 4];
            bytes.extend(vec![first + 1; size * size * 4]);
            bytes
        };
        let texture = TextureArray {
            format: ktx2_file::TextureFormat::Rgba8Srgb,
            width: 8,
            height: 8,
            layers: 2,
            levels: vec![level(8, 1), level(4, 3)],
            key_values: BTreeMap::new(),
        };
        let image = gpu_texture_array(&texture);
        let (level0, level1) = (8 * 8 * 4, 4 * 4 * 4);
        let runs: Vec<(u8, usize)> = image
            .data
            .chunk_by(|a, b| a == b)
            .map(|run| (run[0], run.len()))
            .collect();
        assert_eq!(
            runs,
            vec![(1, level0), (3, level1), (2, level0), (4, level1)],
            "layer 0's chain, then layer 1's"
        );
        let descriptor = &image.texture_descriptor;
        assert_eq!(descriptor.mip_level_count, 2);
        assert_eq!(descriptor.format, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(
            descriptor.size,
            Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 2
            }
        );
        assert!(descriptor.usage.contains(TextureUsages::COPY_SRC));
        assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
        assert!(matches!(
            &image.sampler,
            ImageSampler::Descriptor(ImageSamplerDescriptor {
                mipmap_filter: bevy::image::ImageFilterMode::Linear,
                min_filter: bevy::image::ImageFilterMode::Linear,
                mag_filter: bevy::image::ImageFilterMode::Linear,
                ..
            })
        ));

        let bc7 = TextureArray {
            format: ktx2_file::TextureFormat::Bc7Srgb,
            levels: vec![vec![0; 4 * 16 * 2], vec![0; 16 * 2]],
            ..texture
        };
        assert_eq!(
            gpu_texture_array(&bc7).texture_descriptor.format,
            TextureFormat::Bc7RgbaUnormSrgb
        );
    }
}
