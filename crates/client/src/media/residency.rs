//! Residency of the media working set (plan `docs/plans/2026-12-16-flipbook-media-memory.md`
//! D-4, D-5 and Amendment 2 §A2.5; WP3 part 2).
//!
//! # Responsibility
//! Admission ([`super::load_registry`]) reads and checks every GPU file's manifest, provenance
//! record and KTX2 header and uploads none of them. This module owns which GPU uploads are
//! resident: [`ClientMediaStatus::apply_working_set`] makes exactly the uploads of a working set
//! (the identities of a session's factions, the units they create, their mode atlases and the
//! concept control) resident at the tier the [`MediaBudget`] picks for that set, and releases
//! every other GPU upload; [`apply_media_residency_system`] derives the working set each frame
//! from what the client shows (the battle session's factions, the Lab lineup's, the swarm
//! stress test's) and applies it when it changes.
//!
//! # How it fits
//! An atlas image lives only in the render world (`RenderAssetUsages::RENDER_WORLD`, B-388): once
//! extracted it leaves the main world's `Assets<Image>`, so removing it there would free nothing.
//! Its GPU texture is freed when its last strong handle is dropped: Bevy then removes the asset
//! and the render world drops the `GpuImage`. Releasing an upload therefore drops every handle
//! this module and the [`FlipbookRegistry`] hold; a material that still binds it (a bubble of the
//! session that ended) keeps it alive until that bubble is despawned. Atlases decoded from PNG
//! masters are uploaded at admission and never released (they are the interim path until work
//! package 1b), so on a bundle without GPU files this module does nothing at all.
//!
//! # Invariants
//! - A GPU upload is resident exactly when the last applied working set includes it; its handle
//!   is then bound in every registry slot that shares it, and in none otherwise.
//! - The tier never changes while a working set stays the same; a new tier re-uploads every
//!   resident GPU atlas from its new first level.
//! - The per-frame system allocates nothing while the requested factions do not change.
//! - An identity with a damaged companion ([`super::companion`]) has two GPU uploads, its plain
//!   array and the array composed with the companion; a tier with `damaged` makes the composed
//!   one resident, any other tier the plain one, never both for one working set. While the
//!   composed array is bound, the registry's manifest for the identity is the composed manifest
//!   (the companion's slices in `damaged`); otherwise it is the identity's own.
//! - A resident upload of a trimmed GPU file (plan WP5) has its [`ContentWindow`] in
//!   [`FlipbookRegistry::content_windows`] under its handle's id, for exactly as long as it is
//!   resident.

use super::{
    gpu_texture_array, read_gpu_files, AtlasKind, AtlasOrigin, AtlasPixels, AtlasSource,
    ClientMediaError, ClientMediaStatus, FlipbookRegistry, MediaDevice, ModeAtlas, UploadKey,
};
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::bubble_shader::ContentWindow;
use crate::media_budget::{MediaBudget, MediaBudgetError, TierChoice};
use crate::media_working_set::WorkingSet;
use crate::scene_controller::{swarm_archetype, ShowcaseLineup, LAB_LINEUP_SLOTS};
use crate::{CatalogResource, LabState, LabTab};
use asset_baker::gpu_media::GpuMediaError;
use asset_baker::gpu_texture::ktx2_file;
use asset_baker::media::MediaLoadError;
use asset_baker::FlipbookAtlasMeta;
use bevy::prelude::*;
use sim_core::UnitCatalog;
use sim_types::{FactionId, UnitTypeId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A registry slot a GPU upload binds while it is resident.
pub(super) enum Slot {
    /// An atlas of its own: `textures[name]` and, for a catalog identity, `textures_by_id`.
    Atlas {
        /// The catalog identity; `None` for the concept control.
        unit_type: Option<UnitTypeId>,
        /// The atlas's name (the identity's slug, or `concept_video`).
        name: String,
    },
    /// An identity's atlas composed with its damaged companion ([`super::companion`]):
    /// `textures[name]` and `textures_by_id` as [`Slot::Atlas`], and the composed manifest in
    /// `manifests[name]` and `manifests_by_id` while bound; unbinding puts the plain manifest
    /// back.
    Composed {
        /// The catalog identity.
        unit_type: Option<UnitTypeId>,
        /// The identity's slug.
        name: String,
        /// Its admitted manifest.
        plain: FlipbookAtlasMeta,
        /// Its manifest with the companion's slices in `damaged`.
        composed: FlipbookAtlasMeta,
    },
    /// A mode atlas: `modes_by_id[(unit_type, index)]`.
    Mode {
        /// The unit whose mode it is.
        unit_type: UnitTypeId,
        /// The mode's index in the archetype's `modes`.
        index: u8,
        /// Its admitted metadata.
        meta: FlipbookAtlasMeta,
    },
}

impl Slot {
    /// Binds `texture` in this slot of `registry`.
    pub(super) fn bind(&self, registry: &mut FlipbookRegistry, texture: &Handle<Image>) {
        match self {
            Self::Atlas { unit_type, name } => {
                if let Some(id) = unit_type {
                    registry.textures_by_id.insert(*id, texture.clone());
                }
                registry.textures.insert(name.clone(), texture.clone());
            }
            Self::Composed {
                unit_type,
                name,
                composed,
                ..
            } => {
                Self::Atlas {
                    unit_type: *unit_type,
                    name: name.clone(),
                }
                .bind(registry, texture);
                set_manifest(registry, *unit_type, name, composed);
            }
            Self::Mode {
                unit_type,
                index,
                meta,
            } => {
                registry.modes_by_id.insert(
                    (*unit_type, *index),
                    ModeAtlas {
                        meta: meta.clone(),
                        texture: texture.clone(),
                    },
                );
            }
        }
    }

    /// Removes this slot's binding from `registry`.
    fn unbind(&self, registry: &mut FlipbookRegistry) {
        match self {
            Self::Atlas { unit_type, name } => {
                if let Some(id) = unit_type {
                    registry.textures_by_id.remove(id);
                }
                registry.textures.remove(name);
            }
            Self::Composed {
                unit_type,
                name,
                plain,
                ..
            } => {
                if let Some(id) = unit_type {
                    registry.textures_by_id.remove(id);
                }
                registry.textures.remove(name);
                set_manifest(registry, *unit_type, name, plain);
            }
            Self::Mode {
                unit_type, index, ..
            } => {
                registry.modes_by_id.remove(&(*unit_type, *index));
            }
        }
    }
}

/// Puts `meta` in the registry's manifest maps for the atlas `name` (and `unit_type`).
fn set_manifest(
    registry: &mut FlipbookRegistry,
    unit_type: Option<UnitTypeId>,
    name: &str,
    meta: &FlipbookAtlasMeta,
) {
    if let Some(id) = unit_type {
        registry.manifests_by_id.insert(id, meta.clone());
    }
    registry.manifests.insert(name.to_owned(), meta.clone());
}

/// One GPU upload: the file it is read from (the first atlas admitted with its key), whether
/// it is that file composed with its damaged companion, and every slot that shares it.
pub(super) struct GpuAtlas {
    file: String,
    composed: bool,
    slots: Vec<Slot>,
}

/// Which uploads are resident and what the others need to become resident.
pub(super) struct Residency {
    /// The handle of every resident upload: PNG atlases from admission on, GPU atlases while a
    /// working set includes them.
    pub(super) resident: BTreeMap<UploadKey, Handle<Image>>,
    /// Every admitted GPU upload, resident or not.
    gpu: BTreeMap<UploadKey, GpuAtlas>,
    /// The bundle's `textures` directory, which GPU files are read from again at upload.
    directory: PathBuf,
    /// The device the files were admitted for.
    device: MediaDevice,
    /// Whether uploaded arrays keep their levels' bytes (none without a renderer, B-399).
    pixels: AtlasPixels,
    /// The ladder index of the tier the resident GPU atlases were uploaded at.
    tier: Option<usize>,
    /// The working set applied last, `None` before the first. An admitted identity outside it
    /// that a live battle shows is not yet requested (Amendment 3): admission latency, not a
    /// failure ([`ClientMediaStatus::require_live`]).
    pub(super) applied: Option<WorkingSet>,
}

impl Residency {
    /// An empty residency for the bundle directory `directory` and `device`, whose uploads keep
    /// their bytes as `pixels` says.
    pub(super) fn new(directory: &Path, device: MediaDevice, pixels: AtlasPixels) -> Self {
        Self {
            resident: BTreeMap::new(),
            gpu: BTreeMap::new(),
            directory: directory.to_owned(),
            device,
            pixels,
            tier: None,
            applied: None,
        }
    }

    /// Records that `slot` binds the GPU upload `key`, read from the atlas `file` if no atlas
    /// admitted earlier shares the key.
    pub(super) fn add_gpu_slot(&mut self, key: &UploadKey, file: &str, slot: Slot) {
        self.add_slot(key, file, false, slot);
    }

    /// Records that `slot` binds the upload `key` of the atlas `file` composed with its damaged
    /// companion, read from `file` and `<file>.damaged` if no identity admitted earlier shares
    /// the key.
    pub(super) fn add_composed_slot(&mut self, key: &UploadKey, file: &str, slot: Slot) {
        self.add_slot(key, file, true, slot);
    }

    fn add_slot(&mut self, key: &UploadKey, file: &str, composed: bool, slot: Slot) {
        self.gpu
            .entry(key.clone())
            .or_insert_with(|| GpuAtlas {
                file: file.to_owned(),
                composed,
                slots: Vec::new(),
            })
            .slots
            .push(slot);
    }

    /// Reads the GPU file of `key` again (re-checking it), drops the levels finer than
    /// `first_mip`, uploads the rest and binds the handle in every slot that shares it.
    ///
    /// # Errors
    /// The file's read and check failures as [`ClientMediaError::Unavailable`];
    /// [`ClientMediaError::BindingChanged`] if its master is no longer the admitted one;
    /// [`MediaBudgetError::FirstMipBeyondChain`] for a chain shorter than `first_mip`.
    fn upload(
        &mut self,
        key: &UploadKey,
        tier_name: &str,
        first_mip: u32,
        registry: &mut FlipbookRegistry,
        images: &mut Assets<Image>,
    ) -> Result<(), ClientMediaError> {
        let Some(atlas) = self.gpu.get(key) else {
            return Ok(());
        };
        let unavailable = |source| ClientMediaError::Unavailable {
            slug: atlas.file.clone(),
            source: Arc::new(source),
        };
        let files =
            read_gpu_files(&self.directory, &atlas.file, self.device).map_err(unavailable)?;
        if !atlas.composed && files.master_sha256 != key.1 {
            return Err(ClientMediaError::BindingChanged {
                slug: atlas.file.clone(),
            });
        }
        let master_sha256 = files.master_sha256.clone();
        let content = ContentWindow::new(
            files.content_rect,
            [
                files.manifest.metadata.frame_width,
                files.manifest.metadata.frame_height,
            ],
        )
        .map_err(|_| {
            unavailable(MediaLoadError::GpuTexture {
                path: files.path.clone(),
                cause: Box::new(GpuMediaError::ContentRect {
                    rect: files.content_rect.to_string(),
                    size: [files.header.width, files.header.height],
                    frame: [
                        files.manifest.metadata.frame_width,
                        files.manifest.metadata.frame_height,
                    ],
                }),
            })
        })?;
        let mut texture = if atlas.composed {
            super::companion::read_composed(
                &self.directory,
                &atlas.file,
                files,
                key,
                self.device.limits,
            )
            .map_err(unavailable)?
        } else {
            files.read_levels().map_err(unavailable)?
        };
        let first = usize::try_from(first_mip).unwrap_or(usize::MAX);
        if first >= texture.levels.len() {
            return Err(MediaBudgetError::FirstMipBeyondChain {
                tier: tier_name.to_owned(),
                first_mip,
                levels: u32::try_from(texture.levels.len()).unwrap_or(u32::MAX),
                atlas: atlas.file.clone(),
            }
            .into());
        }
        texture.levels.drain(..first);
        texture.width = (texture.width >> first_mip).max(1);
        texture.height = (texture.height >> first_mip).max(1);
        let block = ktx2_file::BC7_BLOCK_SIDE;
        if texture.format == ktx2_file::TextureFormat::Bc7Srgb
            && (texture.width % block != 0 || texture.height % block != 0)
        {
            return Err(MediaBudgetError::PartialBlocks {
                tier: tier_name.to_owned(),
                first_mip,
                size: [texture.width, texture.height],
                atlas: atlas.file.clone(),
            }
            .into());
        }
        let mut array = gpu_texture_array(&texture);
        self.pixels.apply(&mut array);
        let source = AtlasSource {
            origin: AtlasOrigin::Ktx2 { master_sha256 },
            size: array.texture_descriptor.size,
            dimension: array.texture_descriptor.dimension,
            format: array.texture_descriptor.format,
        };
        let handle = images.add(array);
        registry.atlas_sources.insert(handle.id(), source);
        if let Some(content) = content {
            registry.content_windows.insert(handle.id(), content);
        }
        for slot in &atlas.slots {
            slot.bind(registry, &handle);
        }
        self.resident.insert(key.clone(), handle);
        Ok(())
    }

    /// Drops every handle of the GPU upload `key`: its own and each slot's in `registry`.
    fn release(&mut self, key: &UploadKey, registry: &mut FlipbookRegistry) {
        let Some(handle) = self.resident.remove(key) else {
            return;
        };
        registry.atlas_sources.remove(&handle.id());
        registry.content_windows.remove(&handle.id());
        if let Some(atlas) = self.gpu.get(key) {
            for slot in &atlas.slots {
                slot.unbind(registry);
            }
        }
    }

    /// The resident GPU uploads' keys.
    fn resident_gpu_keys(&self) -> Vec<UploadKey> {
        self.resident
            .keys()
            .filter(|key| key.0 == AtlasKind::Ktx2)
            .cloned()
            .collect()
    }
}

impl ClientMediaStatus {
    /// Whether any admitted atlas is a GPU file, i.e. whether residency has anything to do.
    #[must_use]
    pub fn has_gpu_atlases(&self) -> bool {
        !self.residency.gpu.is_empty()
    }

    /// The handles of the resident GPU uploads, one per upload however many identities share
    /// it (the PNG atlases, always resident, are not included).
    pub fn resident_gpu_textures(&self) -> impl Iterator<Item = &Handle<Image>> + '_ {
        self.residency
            .resident
            .iter()
            .filter(|(key, _)| key.0 == AtlasKind::Ktx2)
            .map(|(_, handle)| handle)
    }

    /// The texel formats of every admitted atlas, resident or not (the Lab portrait holds one
    /// image per format, [`crate::lab_portrait::LabPortrait::with_formats`]).
    pub fn admitted_formats(
        &self,
    ) -> impl Iterator<Item = bevy::render::render_resource::TextureFormat> + '_ {
        self.admitted_footprints()
            .map(|footprint| match footprint.format {
                ktx2_file::TextureFormat::Bc7Srgb => {
                    bevy::render::render_resource::TextureFormat::Bc7RgbaUnormSrgb
                }
                ktx2_file::TextureFormat::Rgba8Srgb => {
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb
                }
            })
    }

    /// The largest frame, in texels at the finest level, of any admitted atlas, resident or not;
    /// `(1, 1)` when none is admitted. The Lab portrait is this large, so any tier fits it.
    #[must_use]
    pub fn largest_admitted_frame(&self) -> UVec2 {
        self.admitted_footprints()
            .fold(UVec2::ONE, |largest, footprint| {
                largest.max(UVec2::new(footprint.width, footprint.height))
            })
    }

    /// The footprint of every atlas of every admitted identity and of the concept control.
    fn admitted_footprints(&self) -> impl Iterator<Item = &crate::media_budget::AtlasFootprint> {
        std::iter::once(&self.concept)
            .chain(self.entries.values())
            .filter(|entry| entry.admission.is_ok())
            .flat_map(|entry| entry.uploads.iter().map(|(_, footprint)| footprint))
    }

    /// Makes exactly the GPU uploads of `set` (with the concept control) resident at the tier
    /// `budget` picks for it, releasing every other GPU upload, and appends the tier's line to
    /// the summary. A tier other than the one applied last re-uploads every resident GPU atlas.
    /// Allocates; callers apply a set only when it changes.
    ///
    /// # Errors
    /// [`ClientMediaError::Budget`] for a tier beyond an atlas's chain, or the first upload's
    /// failure ([`Residency::upload`]); uploads before it stay resident.
    pub fn apply_working_set(
        &mut self,
        set: &WorkingSet,
        budget: &MediaBudget,
        registry: &mut FlipbookRegistry,
        images: &mut Assets<Image>,
    ) -> Result<TierChoice, ClientMediaError> {
        let choice = self.working_set_tier(set, budget)?;
        let (tier_name, first_mip, damaged) = budget.tiers.get(choice.index).map_or_else(
            || (String::new(), 0, false),
            |tier| (tier.name.clone(), tier.first_mip, tier.damaged),
        );
        // Under a tier with damaged clips an identity's own atlas is uploaded composed with its
        // companion (its first upload), under any other tier plain.
        let wanted: BTreeSet<UploadKey> = std::iter::once(&self.concept)
            .chain(set.identities().filter_map(|id| self.entries.get(&id)))
            .flat_map(|entry| {
                let composed = entry.companion.as_ref().filter(|_| damaged);
                entry
                    .uploads
                    .iter()
                    .enumerate()
                    .map(
                        move |(index, (key, _))| match composed.filter(|_| index == 0) {
                            Some(companion) => &companion.key,
                            None => key,
                        },
                    )
            })
            .filter(|key| key.0 == AtlasKind::Ktx2 && self.residency.gpu.contains_key(*key))
            .cloned()
            .collect();
        let tier_changed = self.residency.tier != Some(choice.index);
        for key in self.residency.resident_gpu_keys() {
            if tier_changed || !wanted.contains(&key) {
                self.residency.release(&key, registry);
            }
        }
        self.residency.tier = Some(choice.index);
        self.residency.applied = Some(set.clone());
        for key in &wanted {
            if !self.residency.resident.contains_key(key) {
                self.residency
                    .upload(key, &tier_name, first_mip, registry, images)?;
            }
        }
        let line = budget.summary(&choice);
        info!("{line}");
        self.summary = format!("{} {line}", self.base_summary);
        Ok(choice)
    }
}

/// What [`apply_media_residency_system`] keeps between frames: the Lab lineup it reads the
/// shown factions from, the factions requested this frame and those applied last, and the
/// factions the battle session's world has shown since the session began (Amendment 3).
// PERFORMANCE RATIONALE:
// Why: the system runs every frame, and charter §3.3 forbids steady-state allocation.
// What: the requested factions are gathered into a retained vector and compared with the
//   applied ones; a working set is built only when they differ. The session's world is scanned
//   into a retained vector of the factions seen, pushing a faction only when it is new.
// Trade-off: three small vectors of faction ids live for the app's lifetime, and every frame
//   of a live battle walks the current snapshot's bubbles once (a catalog index per bubble and
//   a search of a list of at most a few factions).
#[derive(Debug, Default)]
pub struct ResidencyRequests {
    lineup: ShowcaseLineup,
    requested: Vec<FactionId>,
    applied: Option<Vec<FactionId>>,
    /// The session generation `seen` belongs to.
    generation: Option<SessionGeneration>,
    /// Every faction of an identity the session's world has shown, in first-seen order. It
    /// only grows within a session, so an atlas stays resident once its faction has appeared.
    seen: Vec<FactionId>,
}

impl ResidencyRequests {
    /// Adds to `seen` the faction of every identity in `session`'s current snapshot (plan
    /// Amendment 3, part (b)); a new session generation starts the list afresh. Allocates only
    /// when a faction is seen for the first time in the app's life.
    fn observe_world(&mut self, catalog: &UnitCatalog, session: &BattleSession) {
        let generation = session.commands.generation();
        if self.generation != generation {
            self.generation = generation;
            self.seen.clear();
        }
        for bubble in &session.frames.current().bubbles {
            // An identity outside the catalog cannot be admitted; the tick reports it.
            if let Ok(archetype) = catalog.get(bubble.unit_type) {
                if !self.seen.contains(&archetype.faction) {
                    self.seen.push(archetype.faction);
                }
            }
        }
    }
}

/// Derives the media working set from what the client shows and applies it when it changes
/// (plan `2026-12-16-flipbook-media-memory.md` D-4 and Amendment 3): the factions of the battle
/// session's start loadouts and of every identity its world has shown (a unit of another
/// faction appearing mid-match is requested on the next frame), of the Lab lineup's shown identities while the Visual Lab tab is open, and of the
/// swarm stress test's identity while it runs. Does nothing on a bundle without GPU files.
/// Runs after a session is committed and before anything presents it; a failure is recorded on
/// the [`ClientMediaStatus`], which stops presentation.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub fn apply_media_residency_system(
    catalog: Res<'_, CatalogResource>,
    budget: Option<Res<'_, MediaBudget>>,
    session: Option<Res<'_, BattleSession>>,
    lab: Option<Res<'_, LabState>>,
    smog_actors: Option<Res<'_, crate::smog::SmogShowcaseActors>>,
    status: Option<ResMut<'_, ClientMediaStatus>>,
    registry: Option<ResMut<'_, FlipbookRegistry>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut requests: Local<'_, ResidencyRequests>,
) {
    let requests = &mut *requests;
    // Runs before any early return, because `is_changed` reports a change only once.
    requests.lineup.refresh(&catalog.0, catalog.is_changed());
    let (Some(mut status), Some(mut registry), Some(budget)) = (status, registry, budget) else {
        return;
    };
    if !status.has_gpu_atlases() {
        return;
    }
    requests.requested.clear();
    if let Some(session) = &session {
        requests.observe_world(&catalog.0, session);
        requests
            .requested
            .extend(session.metadata.factions.iter().copied());
        requests.requested.extend(requests.seen.iter().copied());
    }
    if let Some(lab) = &lab {
        match lab.current_tab {
            LabTab::VisualLab => {
                requests.requested.extend(
                    requests
                        .lineup
                        .archetypes(&catalog.0)
                        .take(LAB_LINEUP_SLOTS)
                        .map(|archetype| archetype.faction),
                );
                // The smog showcase's bubbles, while it runs (see `SmogShowcaseActors`).
                if let Some(actors) = smog_actors.as_ref().filter(|_| lab.smog_bouncing_active) {
                    requests.requested.extend(
                        actors
                            .0
                            .iter()
                            .filter_map(|&id| catalog.0.get(id).ok())
                            .map(|archetype| archetype.faction),
                    );
                }
            }
            LabTab::SwarmStressTest if lab.swarm_active => requests
                .requested
                .extend(swarm_archetype(&catalog.0).map(|archetype| archetype.faction)),
            _ => {}
        }
    }
    requests.requested.sort_unstable();
    requests.requested.dedup();
    if !budget.is_changed() && requests.applied.as_deref() == Some(requests.requested.as_slice()) {
        return;
    }
    requests.applied = Some(requests.requested.clone());
    let factions: BTreeSet<FactionId> = requests.requested.iter().copied().collect();
    let set = WorkingSet::of_factions(&catalog.0, &factions);
    if let Err(error) = status.apply_working_set(&set, &budget, &mut registry, &mut images) {
        error!("Media residency failed: {error}");
        status.record_failure(error);
    }
}
