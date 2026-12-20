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
//! An identity listed in `media/interim_placeholders.ron` (plan
//! `2026-12-15-swarm-playable.md`, D-6 and Amendment 2; owner answers Q0223 (b) and
//! Q0227 (b)) is admitted exactly like any other, from its own files; this module only reads the
//! list once to label it: its line, "Interim placeholder media: shows <donor>", is built at
//! load, and the summary counts the placeholders and names the grants' authorities. A retained
//! mode atlas the list names (`mode_atlases`, owner decision of 2026-12-16: its clips left the
//! bundle with `assets/videos/`) labels its unit "Interim placeholder media: <mode> mode keeps
//! its earlier atlas until its clips are re-created", and the summary counts it too. Nothing is
//! resolved from the list at run time.

use crate::bubble_shader::{AtlasSource, FlipbookRegistry, ModeAtlas};
use asset_baker::{
    media::{
        load_unit_media, media_paths, read_unit_media, require_slices, LoadedUnitMedia,
        MediaLoadError, TextureLimits, UnitMediaFiles,
    },
    media_audit::{MediaAuditRecord, MediaAuditStatus},
    mode_media::{required_mode_slices, ModeAtlasId},
    FlipbookAtlasMeta,
};
use asset_baker::{publishable_actions, ActionSet};
use bevy::{
    prelude::*,
    render::{
        render_asset::RenderAssetUsages,
        render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
            TextureViewDimension,
        },
    },
};
use sim_core::{UnitArchetype, UnitCatalog};
use sim_types::{AnimState, UnitTypeId};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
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
    /// Public registry mutation broke the relationship to validated bytes/metadata.
    #[error("media registry binding for {slug} differs from its admitted own-file pair")]
    BindingChanged {
        /// Identity whose handle or metadata was substituted.
        slug: String,
    },
    /// The smog presentation could not start or continue.
    #[error(transparent)]
    Smog(#[from] crate::smog::SmogError),
}

struct Admitted {
    metadata: FlipbookAtlasMeta,
    metadata_path: PathBuf,
    texture: Handle<Image>,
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
    summary: String,
    policy: MediaFailurePolicy,
}

impl ClientMediaStatus {
    /// First fatal request error, retained until this asset bundle is replaced.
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
        Self::require_entry(
            entry,
            registry.manifests_by_id.get(&unit_type),
            registry.textures_by_id.get(&unit_type),
            action,
        )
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
    /// # Errors
    /// Returns [`ClientMediaError::UnknownIdentity`] for an identity outside the catalog, or the
    /// first failure of [`Self::require`] in [`AnimState::ALL`] order.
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
            .try_for_each(|action| self.require(registry, unit_type, action))?;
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
        Self::require_entry(
            &self.concept,
            registry.manifests.get("concept_video"),
            registry.textures.get("concept_video"),
            action,
        )
    }

    fn require_entry(
        entry: &Entry,
        metadata: Option<&FlipbookAtlasMeta>,
        texture: Option<&Handle<Image>>,
        action: AnimState,
    ) -> Result<(), ClientMediaError> {
        let admitted =
            entry
                .admission
                .as_ref()
                .map_err(|source| ClientMediaError::Unavailable {
                    slug: entry.audit.slug.clone(),
                    source: source.clone(),
                })?;
        if metadata != Some(&admitted.metadata) || texture != Some(&admitted.texture) {
            return Err(ClientMediaError::BindingChanged {
                slug: entry.audit.slug.clone(),
            });
        }
        asset_baker::media::require_action(&admitted.metadata, &admitted.metadata_path, action)
            .map_err(|source| ClientMediaError::Unavailable {
                slug: entry.audit.slug.clone(),
                source: Arc::new(source),
            })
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

pub(crate) fn load_registry(
    directory: &Path,
    catalog: &UnitCatalog,
    images: &mut Assets<Image>,
    limits: Option<TextureLimits>,
    pixels: AtlasPixels,
    policy: MediaFailurePolicy,
) -> (FlipbookRegistry, ClientMediaStatus) {
    let mut registry = FlipbookRegistry::default();
    let mut atlases = SharedAtlases::new(pixels);
    let concept_media = atlases.admit(directory, CONCEPT_SLUG, limits, None, images);
    let slugs: Vec<&str> = catalog
        .archetypes()
        .map(|archetype| archetype.slug.as_str())
        .collect();
    // A renderer-less app keeps the streaming serial path: it holds one PNG at a time, and
    // libtest already runs one such client per test thread (B-399).
    let prepared: Box<dyn Iterator<Item = PreparedMedia>> = match pixels {
        AtlasPixels::Upload => Box::new(
            atlases
                .prepare_in_parallel(directory, &slugs, limits, decode_workers())
                .into_iter(),
        ),
        AtlasPixels::DescriptorOnly => Box::new(
            slugs
                .into_iter()
                .map(|slug| PreparedMedia::Read(read_unit_media(directory, slug, limits))),
        ),
    };
    let concept_digest = concept_media
        .as_ref()
        .ok()
        .and_then(|media| media.audit.png_digest.clone());
    let concept = register(directory, CONCEPT_SLUG, None, concept_media, &mut registry);
    let mut entries = BTreeMap::new();
    for (archetype, media) in catalog.archetypes().zip(prepared) {
        let media =
            atlases.admit_prepared(&archetype.slug, media, concept_digest.as_deref(), images);
        let mut entry = register(
            directory,
            &archetype.slug,
            Some(archetype.unit_type_id),
            media,
            &mut registry,
        );
        entry.publishable = publishable_actions(catalog, archetype);
        entry.creates = archetype.created_units();
        if entry.admission.is_ok() {
            if let Err(error) =
                register_modes(directory, archetype, limits, pixels, images, &mut registry)
            {
                entry.admission = Err(Arc::new(error));
            }
        }
        entries.insert(archetype.unit_type_id, entry);
    }
    let loaded = entries
        .values()
        .filter(|entry| entry.admission.is_ok())
        .count();
    let concept_copies = entries
        .values()
        .filter(|entry| entry.audit.status == MediaAuditStatus::KnownConceptDuplicate)
        .count();
    let placeholders = label_placeholders(directory, catalog, &mut entries);
    let mut summary = format!("Media unapproved: {loaded} exact legacy pairs ({concept_copies} concept copies); {} catalog entries unavailable. No verified build provenance.", entries.len() - loaded);
    if let Ok(Some((count, authority))) = &placeholders {
        // Writing to a `String` cannot fail.
        let _ = write!(summary, " {count} interim placeholders ({authority}).");
    }
    info!("{summary}");
    let mut status = ClientMediaStatus {
        entries,
        concept,
        failure: None,
        failure_text: None,
        summary,
        policy,
    };
    if let Err(error) = placeholders {
        status.record_failure(error);
    }
    (registry, status)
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

/// One identity's admitted media: its own audit and metadata, and the (possibly shared)
/// texture array of its PNG's pixels with what it was made from.
struct AdmittedMedia {
    audit: MediaAuditRecord,
    metadata: FlipbookAtlasMeta,
    texture: Handle<Image>,
    source: AtlasSource,
}

/// The GPU texture array of one decoded PNG, what it was made from, and the alpha range its
/// decode measured.
struct SharedAtlas {
    texture: Handle<Image>,
    source: AtlasSource,
    alpha_range: [u8; 2],
}

/// The atlases decoded so far at startup, keyed by the PNG's BLAKE3 digest and the frame
/// split its texture array's layers follow (`frame_height`, `total_frames`; the width and
/// strip height are the PNG's own, so equal bytes give equal values), and whether their arrays
/// keep their pixels ([`AtlasPixels`]).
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

    /// Admits `slug`'s own files from `directory`: reads and checks them, then decodes and
    /// uploads the PNG unless an identity admitted earlier had a PNG with the same digest and
    /// frame split, whose images it then shares. Each identity keeps its own metadata and audit
    /// record; `concept_digest` marks a concept copy as in [`MediaAuditRecord::loaded`].
    ///
    /// # Errors
    /// The identity's first read, check or decode failure; nothing is shared for it.
    // PERFORMANCE RATIONALE:
    // Why: startup admits every catalog identity, and interim placeholders (plan
    //   `2026-12-15-swarm-playable.md`, D-1 and Amendment 2) are byte copies of a few donor PNGs:
    //   110 of the 150 shipped atlases share 40 distinct PNGs. Decoding and uploading each copy
    //   took 4.55 GiB of RGBA and doubled GPU-test startup (status_gpu_tests: 22-30 s without
    //   the 71 Coven and Enclave copies, 55-68 s with them).
    // What: decode and upload one texture array per distinct (PNG digest, frame split); later
    //   identities with those bytes reuse the handle.
    // Trade-off: identities may share an `Image` handle, so no code may mutate a unit's atlas
    //   image in place (none does: atlases are immutable once admitted); the PNG bytes are still
    //   read and hashed per identity, so admission and the digest evidence stay per identity.
    fn admit(
        &mut self,
        directory: &Path,
        slug: &str,
        limits: Option<TextureLimits>,
        concept_digest: Option<&str>,
        images: &mut Assets<Image>,
    ) -> Result<AdmittedMedia, MediaLoadError> {
        let files = read_unit_media(directory, slug, limits);
        self.admit_prepared(slug, PreparedMedia::Read(files), concept_digest, images)
    }

    /// Admits `slug` from `prepared` exactly as [`Self::admit`] would from its files: a decode
    /// made ahead of time is used only for an identity no earlier identity shares a key with
    /// (otherwise it shares that identity's arrays), and files read but not decoded are decoded
    /// here unless an earlier identity's arrays can be shared.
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
                        metadata: files.metadata,
                        texture: shared.texture.clone(),
                        source: shared.source.clone(),
                    });
                }
                files.decode()?
            }
        };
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
            texture,
            source,
        })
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
        limits: Option<TextureLimits>,
        workers: NonZeroUsize,
    ) -> Vec<PreparedMedia> {
        let read = map_in_parallel(slugs.to_vec(), workers, |slug| {
            read_unit_media(directory, slug, limits)
        });
        let mut keys: BTreeSet<_> = self.by_png.keys().cloned().collect();
        let mut decodes = Vec::new();
        let mut prepared: Vec<Option<PreparedMedia>> = read
            .into_iter()
            .map(|files| match files {
                Ok(files) if keys.insert(atlas_key(&files.png_digest, &files.metadata)) => {
                    decodes.push(files);
                    None
                }
                files => Some(PreparedMedia::Read(files)),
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
    /// The identity's files as read and checked, or why they could not be; not decoded.
    Read(Result<UnitMediaFiles, MediaLoadError>),
    /// The decode of the identity's PNG, which no earlier identity shares.
    Decoded(Result<LoadedUnitMedia, MediaLoadError>),
}

/// The most threads that decode atlases at startup. Decoding is CPU-bound; the development
/// server gives this project 16 CPUs, and eight leave half of them to the jobs running beside
/// a GPU test child (other agents' builds and CPU tests).
const MAX_DECODE_WORKERS: usize = 8;

/// The threads that decode atlases at startup: the host's available parallelism, at most
/// [`MAX_DECODE_WORKERS`], and one when the host cannot say.
fn decode_workers() -> NonZeroUsize {
    std::thread::available_parallelism().map_or(NonZeroUsize::MIN, |available| {
        NonZeroUsize::new(available.get().min(MAX_DECODE_WORKERS)).unwrap_or(NonZeroUsize::MIN)
    })
}

/// Applies `work` to every item on up to `workers` scoped threads, each taking the next item
/// when it is free, and returns the results in the items' order whatever order they finish in.
/// A panic in `work` is resumed on the calling thread.
fn map_in_parallel<T: Send, R: Send>(
    items: Vec<T>,
    workers: NonZeroUsize,
    work: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let count = items.len();
    let queue = Mutex::new(items.into_iter().enumerate());
    let mut slots: Vec<Option<R>> = std::iter::repeat_with(|| None).take(count).collect();
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers.get().min(count))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        // A poisoned queue only means another worker panicked; its panic is
                        // resumed below, and the iterator itself is intact.
                        let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                        let Some((index, item)) = next else {
                            break done;
                        };
                        done.push((index, work(item)));
                    }
                })
            })
            .collect();
        for thread in threads {
            match thread.join() {
                Ok(done) => {
                    for (index, result) in done {
                        slots[index] = Some(result);
                    }
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    // Every item was taken by exactly one worker, so every slot is filled.
    slots.into_iter().flatten().collect()
}

fn register(
    directory: &Path,
    slug: &str,
    unit_type: Option<UnitTypeId>,
    media: Result<AdmittedMedia, MediaLoadError>,
    registry: &mut FlipbookRegistry,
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
            }
        }
    };
    let AdmittedMedia {
        audit,
        metadata,
        texture,
        source,
    } = media;
    if let Some(id) = unit_type {
        registry.textures_by_id.insert(id, texture.clone());
        registry.manifests_by_id.insert(id, metadata.clone());
    }
    registry.textures.insert(slug.into(), texture.clone());
    registry.manifests.insert(slug.into(), metadata.clone());
    registry.atlas_sources.insert(texture.id(), source);
    Entry {
        audit,
        admission: Ok(Admitted {
            metadata,
            metadata_path: directory.join(format!("{slug}.flipbook.ron")),
            texture,
        }),
        publishable: ActionSet::EMPTY,
        creates: Vec::new(),
        placeholder: None,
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
    // PERFORMANCE RATIONALE:
    // Why: an app without a renderer never extracts or uploads an atlas, so a RENDER_WORLD array
    //   keeps its bytes in the main world for the app's whole life: 4.66 GiB for the 152 shipped
    //   atlases per headless client, and libtest runs one client per test thread, which took
    //   twelve client test targets past CI's 13 GiB per-target limit (B-399).
    // What: such an app adds the array with its full descriptor and no pixel bytes.
    // Trade-off: a headless app cannot read an atlas's pixels back from `Assets<Image>`; nothing
    //   in the client does, the recorded `AtlasSource` (PNG digest and shape) identifies each
    //   array, and tests that need the bytes build them with `texture_array` from the loader.
    if pixels == AtlasPixels::DescriptorOnly {
        array.data = Vec::new();
    }
    let source = AtlasSource {
        png_digest: png_digest.to_owned(),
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

/// Admits the mode atlas of each of `archetype`'s modes that ships one (see the module docs)
/// into `registry.modes_by_id`, keyed by the mode's index.
///
/// # Errors
/// The first mode atlas that cannot be loaded, lacks a slice its mode needs, or belongs to a
/// mode whose index the snapshot cannot publish (more than 256 modes); nothing of that mode is
/// registered.
fn register_modes(
    directory: &Path,
    archetype: &UnitArchetype,
    limits: Option<TextureLimits>,
    pixels: AtlasPixels,
    images: &mut Assets<Image>,
    registry: &mut FlipbookRegistry,
) -> Result<(), MediaLoadError> {
    for (index, mode) in archetype.modes.iter().enumerate() {
        let name = ModeAtlasId {
            slug: &archetype.slug,
            stance: &mode.mode_name,
        }
        .atlas_name();
        let (png_path, metadata_path) = media_paths(directory, &name)?;
        if !png_path.exists() && !metadata_path.exists() {
            continue;
        }
        let media = load_unit_media(directory, &name, limits)?;
        require_slices(
            &media.metadata,
            &metadata_path,
            &required_mode_slices(archetype, mode),
        )?;
        let index = u8::try_from(index).map_err(|_| MediaLoadError::Representation {
            path: metadata_path.clone(),
            reason: "a mode index beyond 255 cannot be published by the snapshot".into(),
        })?;
        let (texture, source) = upload_atlas(
            images,
            &media.metadata,
            media.rgba,
            &media.png_digest,
            pixels,
        );
        registry.atlas_sources.insert(texture.id(), source);
        registry.modes_by_id.insert(
            (archetype.unit_type_id, index),
            ModeAtlas {
                meta: media.metadata,
                texture,
            },
        );
    }
    Ok(())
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
        let mut admit = |slug: &str| atlases.admit(dir.path(), slug, None, None, &mut images);
        let donor = admit("donor")?;
        let copy = admit("copy")?;
        let other = admit("other")?;
        let resplit = admit("resplit")?;

        assert_eq!(copy.texture, donor.texture);
        assert_eq!(copy.source, donor.source);
        assert_ne!(other.texture, donor.texture);
        assert_ne!(other.source.png_digest, donor.source.png_digest);
        assert_ne!(resplit.texture, donor.texture);
        assert_eq!(resplit.source.png_digest, donor.source.png_digest);
        assert_ne!(resplit.source.size, donor.source.size);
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
        atlases.admit(dir.path(), "donor", None, None, &mut images)?;
        // A copy whose metadata names another identity is refused before any sharing.
        std::fs::copy(dir.path().join("donor.png"), dir.path().join("copy.png"))?;
        std::fs::write(
            dir.path().join("copy.flipbook.ron"),
            ron::to_string(&meta("donor", 2, 2))?,
        )?;
        assert!(matches!(
            atlases.admit(dir.path(), "copy", None, None, &mut images),
            Err(MediaLoadError::Representation { .. })
        ));
        assert!(matches!(
            atlases.admit(dir.path(), "absent", None, None, &mut images),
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
            None,
            None,
            &mut rendered,
        )?;
        let bare = SharedAtlases::new(AtlasPixels::for_renderer(false)).admit(
            dir.path(),
            "donor",
            None,
            None,
            &mut headless,
        )?;
        assert_eq!(bare.source, full.source);
        assert_eq!(bare.audit.png_digest, full.audit.png_digest);
        assert_eq!(bare.audit.alpha_range, full.audit.alpha_range);
        assert_eq!(bare.audit.status, full.audit.status);
        let full_image = rendered.get(&full.texture).ok_or("the full array")?;
        let bare_image = headless.get(&bare.texture).ok_or("the bare array")?;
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
        let donor = atlases.admit(dir.path(), "donor", None, None, &mut images)?;
        assert_eq!(images.len(), 1, "one image per atlas, no portrait strip");
        let image = images.get(&donor.texture).ok_or("the array is added")?;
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
            donor.source,
            AtlasSource {
                png_digest: donor.audit.png_digest.clone().ok_or("digest")?,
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

    /// What one admission left behind, comparable across two loaders: the audit (as its RON),
    /// the metadata, the handle, the source and the added array's bytes; or the error's text.
    fn admitted_view(
        admitted: Result<AdmittedMedia, MediaLoadError>,
        images: &Assets<Image>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        Ok(match admitted {
            Ok(media) => {
                let image = images.get(&media.texture).ok_or("the array is added")?;
                format!(
                    "{} {:?} {:?} {:?} {:?} {:?}",
                    ron::to_string(&media.audit)?,
                    media.metadata,
                    media.texture.id(),
                    media.source,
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
            serial.admit(dir.path(), "concept", None, None, &mut serial_images),
            &serial_images,
        )?];
        for slug in slugs {
            let admitted = serial.admit(dir.path(), slug, None, Some("digest"), &mut serial_images);
            expected.push(admitted_view(admitted, &serial_images)?);
        }

        for workers in [1, 3, 16] {
            let workers = NonZeroUsize::new(workers).ok_or("workers")?;
            let mut images = Assets::<Image>::default();
            let mut atlases = SharedAtlases::new(AtlasPixels::Upload);
            let mut actual = vec![admitted_view(
                atlases.admit(dir.path(), "concept", None, None, &mut images),
                &images,
            )?];
            let prepared = atlases.prepare_in_parallel(dir.path(), &slugs, None, workers);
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
    fn map_in_parallel_keeps_the_items_order() {
        let items: Vec<u64> = (0..100).collect();
        for workers in [1, 4, 200] {
            let workers = NonZeroUsize::new(workers).unwrap_or(NonZeroUsize::MIN);
            let squares = map_in_parallel(items.clone(), workers, |item| item * item);
            assert_eq!(
                squares,
                items.iter().map(|item| item * item).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            map_in_parallel(Vec::<u8>::new(), NonZeroUsize::MIN, |item| item),
            Vec::<u8>::new()
        );
    }
}
