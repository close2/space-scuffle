//! Interim placeholder media: the list, its loader, and the installer (plan
//! `docs/plans/2026-12-15-swarm-playable.md`, D-1 to D-5 and Amendment 2; owner answers
//! Q0223 (b) and Q0227 (b)).
//!
//! # Responsibility
//! - **The list.** [`PlaceholderList`] is `assets/media/interim_placeholders.ron`: one
//!   [`PlaceholderGrant`] per authorised faction, naming the owner answer that authorises it and,
//!   for each identity of that faction that ships no media of its own, the **donor** whose
//!   verified real atlas it shows until the owner's media pipeline delivers its own clips.
//!   [`PlaceholderList`] refuses a faction granted twice, an unknown faction, slug or donor, a
//!   repeated slug, a slug that is also a donor (or a donor that is itself listed) anywhere in
//!   the list, a slug outside its grant's faction, a slug of the required set and a blank
//!   authority ([`PlaceholderError`]).
//! - **Retained mode atlases.** A grant may also list, in `mode_atlases`, mode atlases
//!   (`<slug>-<mode>`, [`ModePlaceholderEntry`]) whose clips left the bundle when the owner removed
//!   `assets/videos/` (owner decision of 2026-12-16; charter §1.2, Q0223 (b)). Such an atlas keeps
//!   its own committed bake, PNG and manifest byte for byte, as the placeholder image until the
//!   owner's media pipeline re-creates its clips; it has no donor. The list refuses an unknown
//!   slug or mode, a slug outside the grant's faction and a mode atlas listed twice.
//! - **Install.** [`install`] writes, for each entry, the donor's PNG byte for byte, the donor's
//!   manifest with only `name` changed, and a format-5 provenance record
//!   ([`crate::provenance::PlaceholderRecord`]) under the placeholder's slug, and the donor's GPU
//!   texture (`<donor>.ktx2`, plan `2026-12-16-flipbook-media-memory.md` WP1) byte for byte when
//!   the donor has one (its `ss.source_png_sha256` names the same PNG bytes); a placeholder
//!   whose donor has none keeps none. It refuses, before
//!   writing anything, when a donor does not audit `Verified`, lacks a state the placeholder
//!   publishes, or when the slug already has a real atlas.
//!
//! # How it fits
//! `asset_baker placeholders install | check` calls [`install`] and
//! [`crate::media_audit::MediaAuditReport::placeholder_problems`]; the audit grades an installed
//! placeholder `InterimPlaceholder` against this list, and a listed mode atlas
//! `InterimPlaceholder` when every check but its absent clips' bytes passes; the client reads
//! the list to label the identities that show a placeholder (in a mode, for a mode atlas). The
//! list is data (charter §3.3, C6): adding, removing or
//! re-pointing an entry needs no rebuild.
//!
//! # Invariants
//! - A placeholder is a byte copy of a strict-verified real atlas, never procedural, never a
//!   concept copy and never another placeholder (charter §1.2, D-1). Nothing here edits a frame,
//!   runs FFmpeg or reads `assets/videos/`. A retained mode atlas is the one exception to
//!   "byte copy of a donor": it is the atlas's own earlier bake, never edited, and [`install`]
//!   never writes it.
//! - Install is all or nothing: every selected entry is checked before the first file is
//!   written, and a re-run with unchanged donors writes identical bytes.
//! - A real atlas always wins: an identity whose atlas is not itself a placeholder is never
//!   overwritten.

use crate::gpu_texture::gpu_texture_path;
use crate::ledger::sha256_hex;
use crate::manifest::{damaged_companion_name, FlipbookAtlasMeta};
use crate::media::atlas_paths;
use crate::media_audit::{audit_media, AuditInputs, MediaAuditStatus};
use crate::provenance::{
    provenance_path, MediaProvenance, PlaceholderRecord, ProvenanceError, RequiredSet,
    PLACEHOLDER_PROVENANCE_FORMAT_VERSION,
};
use crate::published_actions::publishable_actions;
use serde::{Deserialize, Serialize};
use sim_core::UnitCatalog;
use sim_types::AnimState;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The list's path relative to the asset root.
pub const PLACEHOLDER_LIST_FILE: &str = "media/interim_placeholders.ron";

/// Version of the list's file format read by this module.
/// Version 2 groups the entries in one grant per faction (Amendment 2); version 1, a single
/// faction's list, is no longer read.
pub const PLACEHOLDER_LIST_FORMAT_VERSION: u32 = 2;

/// Failures to read the list or to install a placeholder. Every variant names the entry.
#[derive(Debug, thiserror::Error)]
pub enum PlaceholderError {
    /// A file could not be read, copied or written.
    #[error("placeholder I/O error at '{path}': {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The list is not valid RON of the expected shape.
    #[error("cannot parse the placeholder list '{source_name}': {message}")]
    Parse {
        /// Where it came from.
        source_name: String,
        /// Parser error.
        message: String,
    },
    /// The list's format version is not [`PLACEHOLDER_LIST_FORMAT_VERSION`].
    #[error(
        "the placeholder list's format_version {found} is not {PLACEHOLDER_LIST_FORMAT_VERSION}"
    )]
    FormatVersion {
        /// The version found.
        found: u32,
    },
    /// A grant names no authority.
    #[error("the placeholder grant of '{faction}' names no authority")]
    BlankAuthority {
        /// The grant's faction slug.
        faction: String,
    },
    /// A grant's faction is not in `factions.ron`.
    #[error("the placeholder grant's faction '{faction}' is not a catalog faction")]
    UnknownFaction {
        /// The faction slug.
        faction: String,
    },
    /// Two grants name the same faction: each faction has one authority.
    #[error("the placeholder list grants the faction '{faction}' twice")]
    DuplicateFaction {
        /// The faction slug.
        faction: String,
    },
    /// A listed slug is not a catalog identity.
    #[error("placeholder '{slug}' is not a catalog identity")]
    UnknownSlug {
        /// The slug.
        slug: String,
    },
    /// A listed donor is not a catalog identity.
    #[error("placeholder '{slug}': donor '{donor}' is not a catalog identity")]
    UnknownDonor {
        /// The placeholder.
        slug: String,
        /// The donor.
        donor: String,
    },
    /// A slug is listed twice.
    #[error("placeholder '{slug}' is listed twice")]
    DuplicateSlug {
        /// The slug.
        slug: String,
    },
    /// A slug is also a donor, or a donor is itself listed: a placeholder never shows another
    /// placeholder.
    #[error("'{slug}' is both a placeholder and a donor")]
    SlugIsDonor {
        /// The identity listed in both roles.
        slug: String,
    },
    /// A listed slug is not of its grant's faction (D-1 rule 5).
    #[error("placeholder '{slug}' is not of the faction '{faction}' its grant authorises")]
    OutsideFaction {
        /// The slug.
        slug: String,
        /// The grant's faction.
        faction: String,
    },
    /// A listed slug is in the required set, which only real, verified media may satisfy.
    #[error("placeholder '{slug}' is in the required set")]
    InRequiredSet {
        /// The slug.
        slug: String,
    },
    /// The required set could not be read.
    #[error(transparent)]
    Provenance(#[from] ProvenanceError),
    /// `--slug` names an identity the list does not.
    #[error("'{slug}' is not in the placeholder list")]
    NotListed {
        /// The slug.
        slug: String,
    },
    /// A listed mode atlas's mode is not one of its identity's catalog modes.
    #[error("retained mode atlas '{slug}-{mode}': '{mode}' is not a mode of '{slug}'")]
    UnknownMode {
        /// The identity.
        slug: String,
        /// The mode name.
        mode: String,
    },
    /// A mode atlas is listed twice.
    #[error("retained mode atlas '{atlas}' is listed twice")]
    DuplicateModeAtlas {
        /// The atlas name, `<slug>-<mode>`.
        atlas: String,
    },
    /// The donor does not audit `Verified` (D-1 rule 1).
    #[error("placeholder '{slug}': donor '{donor}' is {status}, not Verified{}", if reasons.is_empty() { String::new() } else { format!(": {}", reasons.join(", ")) })]
    DonorNotVerified {
        /// The placeholder.
        slug: String,
        /// The donor.
        donor: String,
        /// The donor's audit status.
        status: String,
        /// Why it is not verified.
        reasons: Vec<String>,
    },
    /// The donor's atlas lacks a state the placeholder publishes (D-1 rule 2).
    #[error(
        "placeholder '{slug}': donor '{donor}' has no {state:?} clip, which '{slug}' publishes"
    )]
    StateMissing {
        /// The placeholder.
        slug: String,
        /// The donor.
        donor: String,
        /// The missing state.
        state: AnimState,
    },
    /// The slug already has an atlas that is not a placeholder: a real atlas always wins.
    #[error("'{slug}' has a real atlas; a placeholder never replaces it")]
    RealAtlasPresent {
        /// The slug.
        slug: String,
    },
    /// The donor's manifest does not hold its `name` exactly once, so a copy with only the
    /// name changed cannot be made.
    #[error("placeholder '{slug}': the manifest of donor '{donor}' cannot be renamed: {reason}")]
    ManifestNotRenamable {
        /// The placeholder.
        slug: String,
        /// The donor.
        donor: String,
        /// Why.
        reason: String,
    },
}

/// One listed placeholder: `slug` shows `donor`'s atlas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceholderEntry {
    /// The identity that shows a placeholder; exact catalog slug.
    pub slug: String,
    /// The identity whose verified atlas it shows; exact catalog slug.
    pub donor: String,
}

/// One retained mode atlas: `<slug>-<mode>` keeps its own committed bake as its placeholder
/// image although its clips are no longer in the bundle (owner decision of 2026-12-16, removal
/// of `assets/videos/`). It has no donor and [`install`] never writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModePlaceholderEntry {
    /// The identity whose mode atlas it is; exact catalog slug of the grant's faction.
    pub slug: String,
    /// The mode's exact catalog `mode_name`.
    pub mode: String,
}

impl ModePlaceholderEntry {
    /// The atlas name, `<slug>-<mode>` ([`crate::mode_media::ModeAtlasId::atlas_name`]).
    #[must_use]
    pub fn atlas(&self) -> String {
        crate::mode_media::ModeAtlasId {
            slug: &self.slug,
            stance: &self.mode,
        }
        .atlas_name()
    }
}

/// One faction's placeholders and the owner answer that authorises them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceholderGrant {
    /// The owner answer that authorises the grant (e.g. `Q0223 (b)`); copied into each
    /// installed record's `placeholder.authority`.
    pub authority: String,
    /// The faction slug whose identities the grant may list.
    pub faction: String,
    /// The entries, each slug once in the whole list.
    pub placeholders: Vec<PlaceholderEntry>,
    /// The retained mode atlases ([`ModePlaceholderEntry`]), each once in the whole list;
    /// may be omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mode_atlases: Vec<ModePlaceholderEntry>,
}

/// `assets/media/interim_placeholders.ron`, checked against the catalog and the required set.
/// See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceholderList {
    /// [`PLACEHOLDER_LIST_FORMAT_VERSION`].
    pub format_version: u32,
    /// One grant per authorised faction, each faction once.
    pub grants: Vec<PlaceholderGrant>,
}

impl PlaceholderList {
    /// Reads the list at `path` and checks it against `catalog` and `required`.
    ///
    /// # Errors
    /// [`PlaceholderError::Io`], or as [`Self::from_ron_str`].
    pub fn load(
        path: &Path,
        catalog: &UnitCatalog,
        required: &RequiredSet,
    ) -> Result<Self, PlaceholderError> {
        let text = std::fs::read_to_string(path).map_err(|source| PlaceholderError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text, &path.display().to_string(), catalog, required)
    }

    /// The list of the bundle at `assets_root`, checked against `catalog` and the bundle's
    /// required set; `None` when the bundle has no list file (a temporary test bundle). The
    /// shipped bundle always has one, possibly with no entry.
    ///
    /// # Errors
    /// As [`Self::load`], or [`PlaceholderError::Provenance`] for the required set.
    pub fn load_from_bundle(
        assets_root: &Path,
        catalog: &UnitCatalog,
    ) -> Result<Option<Self>, PlaceholderError> {
        let path = assets_root.join(PLACEHOLDER_LIST_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let required = RequiredSet::load(
            &assets_root.join(crate::provenance::REQUIRED_SET_FILE),
            catalog,
        )?;
        Self::load(&path, catalog, &required).map(Some)
    }

    /// Parses a list and checks it against `catalog` and `required`.
    ///
    /// # Errors
    /// [`PlaceholderError::Parse`], [`PlaceholderError::FormatVersion`], or the first grant or
    /// entry that is invalid, in list order ([`PlaceholderError::BlankAuthority`],
    /// [`PlaceholderError::UnknownFaction`], [`PlaceholderError::DuplicateFaction`] for a
    /// grant).
    pub fn from_ron_str(
        text: &str,
        catalog: &UnitCatalog,
        required: &RequiredSet,
    ) -> Result<Self, PlaceholderError> {
        Self::parse(text, "<string>", catalog, required)
    }

    fn parse(
        text: &str,
        source_name: &str,
        catalog: &UnitCatalog,
        required: &RequiredSet,
    ) -> Result<Self, PlaceholderError> {
        let list: Self = ron::from_str(text).map_err(|error| PlaceholderError::Parse {
            source_name: source_name.to_string(),
            message: error.to_string(),
        })?;
        list.validate(catalog, required)?;
        Ok(list)
    }

    fn validate(
        &self,
        catalog: &UnitCatalog,
        required: &RequiredSet,
    ) -> Result<(), PlaceholderError> {
        if self.format_version != PLACEHOLDER_LIST_FORMAT_VERSION {
            return Err(PlaceholderError::FormatVersion {
                found: self.format_version,
            });
        }
        let slugs: BTreeSet<&str> = self.entries().map(|(_, e)| e.slug.as_str()).collect();
        let donors: BTreeSet<&str> = self.entries().map(|(_, e)| e.donor.as_str()).collect();
        let mut factions = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut seen_modes = BTreeSet::new();
        for grant in &self.grants {
            if grant.authority.trim().is_empty() {
                return Err(PlaceholderError::BlankAuthority {
                    faction: grant.faction.clone(),
                });
            }
            let faction = catalog
                .factions()
                .faction_by_slug(&grant.faction)
                .ok_or_else(|| PlaceholderError::UnknownFaction {
                    faction: grant.faction.clone(),
                })?
                .faction_id;
            if !factions.insert(faction) {
                return Err(PlaceholderError::DuplicateFaction {
                    faction: grant.faction.clone(),
                });
            }
            for entry in &grant.placeholders {
                if !seen.insert(entry.slug.as_str()) {
                    return Err(PlaceholderError::DuplicateSlug {
                        slug: entry.slug.clone(),
                    });
                }
                validate_entry(entry, grant, faction, (&slugs, &donors), catalog, required)?;
            }
            for entry in &grant.mode_atlases {
                if !seen_modes.insert(entry.atlas()) {
                    return Err(PlaceholderError::DuplicateModeAtlas {
                        atlas: entry.atlas(),
                    });
                }
                validate_mode_entry(entry, grant, faction, catalog)?;
            }
        }
        Ok(())
    }

    /// Every entry with its grant, in list order.
    pub fn entries(&self) -> impl Iterator<Item = (&PlaceholderGrant, &PlaceholderEntry)> {
        self.grants
            .iter()
            .flat_map(|grant| grant.placeholders.iter().map(move |entry| (grant, entry)))
    }

    /// Every retained mode atlas with its grant, in list order.
    pub fn mode_entries(&self) -> impl Iterator<Item = (&PlaceholderGrant, &ModePlaceholderEntry)> {
        self.grants
            .iter()
            .flat_map(|grant| grant.mode_atlases.iter().map(move |entry| (grant, entry)))
    }

    /// The grant that lists the mode atlas `atlas` (`<slug>-<mode>`), if any.
    #[must_use]
    pub fn mode_grant_of(&self, atlas: &str) -> Option<&PlaceholderGrant> {
        self.mode_entries()
            .find(|(_, entry)| entry.atlas() == atlas)
            .map(|(grant, _)| grant)
    }

    /// The grant that lists `slug`, if any.
    #[must_use]
    pub fn grant_of(&self, slug: &str) -> Option<&PlaceholderGrant> {
        self.entries()
            .find(|(_, entry)| entry.slug == slug)
            .map(|(grant, _)| grant)
    }

    /// The grants' distinct authorities in list order, joined by ", " (e.g.
    /// `Q0223 (b), Q0227 (b)`), for the summaries that name them.
    #[must_use]
    pub fn authorities(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        for grant in &self.grants {
            if !names.contains(&grant.authority.as_str()) {
                names.push(&grant.authority);
            }
        }
        names.join(", ")
    }

    /// The number of identity entries in all grants (retained mode atlases are not counted;
    /// see [`Self::mode_entries`]).
    #[must_use]
    pub fn len(&self) -> usize {
        self.grants
            .iter()
            .map(|grant| grant.placeholders.len())
            .sum()
    }

    /// The donor listed for `slug`, if the list names it.
    #[must_use]
    pub fn donor_of(&self, slug: &str) -> Option<&str> {
        self.entries()
            .find(|(_, entry)| entry.slug == slug)
            .map(|(_, entry)| entry.donor.as_str())
    }

    /// Whether the list has no entry, of an identity or a mode atlas (it may still have
    /// grants).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0 && self.mode_entries().next().is_none()
    }
}

/// Checks one entry of `grant` (whose faction is `faction`) against the catalog, the required
/// set and the list's slugs and donors (`roles`): a placeholder never shows another one.
fn validate_entry(
    entry: &PlaceholderEntry,
    grant: &PlaceholderGrant,
    faction: sim_types::FactionId,
    roles: (&BTreeSet<&str>, &BTreeSet<&str>),
    catalog: &UnitCatalog,
    required: &RequiredSet,
) -> Result<(), PlaceholderError> {
    let (slugs, donors) = roles;
    let slug = entry.slug.clone();
    let Some(archetype) = catalog.get_by_slug(&entry.slug) else {
        return Err(PlaceholderError::UnknownSlug { slug });
    };
    if catalog.get_by_slug(&entry.donor).is_none() {
        return Err(PlaceholderError::UnknownDonor {
            slug,
            donor: entry.donor.clone(),
        });
    }
    if donors.contains(entry.slug.as_str()) {
        return Err(PlaceholderError::SlugIsDonor { slug });
    }
    if slugs.contains(entry.donor.as_str()) {
        return Err(PlaceholderError::SlugIsDonor {
            slug: entry.donor.clone(),
        });
    }
    if archetype.faction != faction {
        return Err(PlaceholderError::OutsideFaction {
            slug,
            faction: grant.faction.clone(),
        });
    }
    if required.tier_of(&entry.slug).is_some() {
        return Err(PlaceholderError::InRequiredSet { slug });
    }
    Ok(())
}

/// Checks one retained mode atlas of `grant` (whose faction is `faction`) against the catalog:
/// its slug is an identity of the grant's faction and its mode one of that identity's modes.
fn validate_mode_entry(
    entry: &ModePlaceholderEntry,
    grant: &PlaceholderGrant,
    faction: sim_types::FactionId,
    catalog: &UnitCatalog,
) -> Result<(), PlaceholderError> {
    let Some(archetype) = catalog.get_by_slug(&entry.slug) else {
        return Err(PlaceholderError::UnknownSlug {
            slug: entry.slug.clone(),
        });
    };
    if archetype.faction != faction {
        return Err(PlaceholderError::OutsideFaction {
            slug: entry.slug.clone(),
            faction: grant.faction.clone(),
        });
    }
    if !archetype
        .modes
        .iter()
        .any(|mode| mode.mode_name == entry.mode)
    {
        return Err(PlaceholderError::UnknownMode {
            slug: entry.slug.clone(),
            mode: entry.mode.clone(),
        });
    }
    Ok(())
}

/// What [`install`] did for one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlaceholder {
    /// The placeholder.
    pub slug: String,
    /// Its donor.
    pub donor: String,
    /// Whether any of its three files changed (`false` on an idempotent re-run).
    pub changed: bool,
}

/// One atlas copied from a donor's atlas under the placeholder's name: the PNG and GPU
/// texture to copy, and the manifest and record texts to write.
struct PlannedCopy {
    donor_png: PathBuf,
    png: PathBuf,
    donor_gpu: PathBuf,
    gpu: PathBuf,
    manifest: PathBuf,
    manifest_text: String,
    record_path: PathBuf,
    record: MediaProvenance,
}

impl PlannedCopy {
    /// The files the copy writes.
    fn files(&self) -> [&Path; 4] {
        [&self.png, &self.manifest, &self.record_path, &self.gpu]
    }
}

/// What happens to the placeholder's damaged companion (`<slug>.damaged`, plan
/// `2026-12-16-damaged-media-state.md` Amendment 1).
enum CompanionCopy {
    /// The donor has a companion: copy it.
    Copy(Box<PlannedCopy>),
    /// The donor has none: remove these files of an earlier placeholder companion.
    Remove(Vec<PathBuf>),
}

/// One entry checked and ready to write: its atlas and its damaged companion.
struct PlannedPlaceholder {
    slug: String,
    donor: String,
    atlas: PlannedCopy,
    companion: CompanionCopy,
}

/// Installs the placeholders of `list` into `assets_root/textures` (every entry, or only those
/// of `only` when it is not empty), as the module docs and plan D-4 say. The donors are audited
/// with `inputs` (strict: give it the ledger and the media style), so a donor is used only when
/// it audits `Verified`.
///
/// # Errors
/// [`PlaceholderError::NotListed`] for an `only` slug the list does not name; the first entry,
/// in list order, that fails a check ([`PlaceholderError::DonorNotVerified`],
/// [`PlaceholderError::StateMissing`], [`PlaceholderError::RealAtlasPresent`],
/// [`PlaceholderError::ManifestNotRenamable`]), in which case nothing is written; or an I/O
/// failure while writing.
pub fn install(
    assets_root: &Path,
    catalog: &UnitCatalog,
    list: &PlaceholderList,
    inputs: &AuditInputs<'_>,
    only: &[String],
) -> Result<Vec<InstalledPlaceholder>, PlaceholderError> {
    if let Some(slug) = only.iter().find(|slug| list.donor_of(slug).is_none()) {
        return Err(PlaceholderError::NotListed { slug: slug.clone() });
    }
    let report = audit_media(assets_root, catalog, inputs);
    let textures = assets_root.join("textures");
    let mut planned = Vec::new();
    for (grant, entry) in list
        .entries()
        .filter(|(_, entry)| only.is_empty() || only.contains(&entry.slug))
    {
        let donor_entry = report.entries.iter().find(|e| e.slug == entry.donor);
        if let Some(donor) = donor_entry.filter(|e| e.status != MediaAuditStatus::Verified) {
            return Err(PlaceholderError::DonorNotVerified {
                slug: entry.slug.clone(),
                donor: entry.donor.clone(),
                status: format!("{:?}", donor.status),
                reasons: donor.unverified.iter().map(ToString::to_string).collect(),
            });
        }
        planned.push(plan_entry(&textures, catalog, grant, entry)?);
    }
    planned.into_iter().map(write_planned).collect()
}

/// Checks one entry of `grant` against its donor's files and the catalog, and prepares its
/// files: the donor's atlas, and its damaged companion when it has one.
fn plan_entry(
    textures: &Path,
    catalog: &UnitCatalog,
    grant: &PlaceholderGrant,
    entry: &PlaceholderEntry,
) -> Result<PlannedPlaceholder, PlaceholderError> {
    let (slug, donor) = (entry.slug.clone(), entry.donor.clone());
    let (atlas, donor_meta) = plan_copy(textures, grant, (&donor, &slug))?;
    let archetype = catalog
        .get_by_slug(&slug)
        .ok_or_else(|| PlaceholderError::UnknownSlug { slug: slug.clone() })?;
    if let Some(state) = publishable_actions(catalog, archetype)
        .iter()
        .find(|state| !donor_meta.actions.contains_key(state))
    {
        return Err(PlaceholderError::StateMissing { slug, donor, state });
    }
    let companion = plan_companion(textures, grant, entry, &donor_meta)?;
    Ok(PlannedPlaceholder {
        slug,
        donor,
        atlas,
        companion,
    })
}

/// The donor's damaged companion copied under the placeholder's companion name, checked
/// against the donor's atlas ([`FlipbookAtlasMeta::validate_companion`]); or, when the donor
/// has none, the placeholder companion files to remove. A real companion of the placeholder
/// is never overwritten.
fn plan_companion(
    textures: &Path,
    grant: &PlaceholderGrant,
    entry: &PlaceholderEntry,
    donor_meta: &FlipbookAtlasMeta,
) -> Result<CompanionCopy, PlaceholderError> {
    let donor = damaged_companion_name(&entry.donor);
    let name = damaged_companion_name(&entry.slug);
    let (png, manifest, record_path) = copy_paths(textures, &name)?;
    if (png.exists() || manifest.exists()) && !is_placeholder_record(&record_path) {
        return Err(PlaceholderError::RealAtlasPresent { slug: name });
    }
    if !copy_paths(textures, &donor)?.1.is_file() {
        let stale = [
            png,
            manifest,
            record_path,
            gpu_texture_path(textures, &name),
        ];
        return Ok(CompanionCopy::Remove(
            stale.into_iter().filter(|path| path.exists()).collect(),
        ));
    }
    let (copy, companion_meta) = plan_copy(textures, grant, (&donor, &name))?;
    let mut identity = donor_meta.clone();
    identity.name.clone_from(&entry.donor);
    companion_meta
        .validate_companion(&identity)
        .map_err(|error| PlaceholderError::ManifestNotRenamable {
            slug: name.clone(),
            donor: donor.clone(),
            reason: error.to_string(),
        })?;
    Ok(CompanionCopy::Copy(Box::new(copy)))
}

/// The PNG, manifest and provenance paths of the atlas `name` (an identity or a companion).
fn copy_paths(
    textures: &Path,
    name: &str,
) -> Result<(PathBuf, PathBuf, PathBuf), PlaceholderError> {
    let (png, manifest) =
        atlas_paths(textures, name).map_err(|_| PlaceholderError::UnknownSlug {
            slug: name.to_string(),
        })?;
    Ok((png, manifest, provenance_path(textures, name)?))
}

/// Prepares the copy of the donor atlas `donor` as the atlas `name` under `grant`: the donor's
/// PNG and GPU texture, its manifest with only `name` changed, and a placeholder record. Returns
/// it with the donor's manifest.
///
/// # Errors
/// [`PlaceholderError::RealAtlasPresent`] when `name` is a real atlas, a manifest that cannot
/// be renamed, or an unreadable donor file.
fn plan_copy(
    textures: &Path,
    grant: &PlaceholderGrant,
    (donor, name): (&str, &str),
) -> Result<(PlannedCopy, FlipbookAtlasMeta), PlaceholderError> {
    let (png, manifest, record_path) = copy_paths(textures, name)?;
    let (donor_png, donor_manifest, donor_record_path) = copy_paths(textures, donor)?;
    if (png.exists() || manifest.exists()) && !is_placeholder_record(&record_path) {
        return Err(PlaceholderError::RealAtlasPresent {
            slug: name.to_string(),
        });
    }
    let read = |path: &Path| {
        std::fs::read(path).map_err(|source| PlaceholderError::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    let donor_manifest_bytes = read(&donor_manifest)?;
    let donor_meta = FlipbookAtlasMeta::load_from_ron(&donor_manifest).map_err(|error| {
        PlaceholderError::ManifestNotRenamable {
            slug: name.to_string(),
            donor: donor.to_string(),
            reason: error.to_string(),
        }
    })?;
    let manifest_text = renamed_manifest(&donor_manifest_bytes, &donor_meta, (donor, name))?;
    let donor_record = MediaProvenance::load(&donor_record_path)?;
    let record = MediaProvenance {
        format_version: PLACEHOLDER_PROVENANCE_FORMAT_VERSION,
        name: name.to_string(),
        atlas_sha256: donor_record.atlas_sha256.clone(),
        manifest_sha256: sha256_hex(manifest_text.as_bytes()),
        master: None,
        bake: donor_record.bake,
        states: donor_record.states,
        damaged: donor_record.damaged,
        morphs: donor_record.morphs,
        placeholder: Some(PlaceholderRecord {
            donor: donor.to_string(),
            donor_atlas_sha256: sha256_hex(&read(&donor_png)?),
            donor_manifest_sha256: sha256_hex(&donor_manifest_bytes),
            donor_provenance_sha256: sha256_hex(&read(&donor_record_path)?),
            authority: grant.authority.clone(),
        }),
    };
    let copy = PlannedCopy {
        donor_gpu: gpu_texture_path(textures, donor),
        gpu: gpu_texture_path(textures, name),
        donor_png,
        png,
        manifest,
        manifest_text,
        record_path,
        record,
    };
    Ok((copy, donor_meta))
}

/// The donor's manifest text with only its `name` changed to the placeholder's, checked by
/// parsing: the result must be the donor's manifest with that one field set (D-1 rule 3).
fn renamed_manifest(
    donor_bytes: &[u8],
    donor_meta: &FlipbookAtlasMeta,
    (donor, name): (&str, &str),
) -> Result<String, PlaceholderError> {
    let refuse = |reason: &str| PlaceholderError::ManifestNotRenamable {
        slug: name.to_string(),
        donor: donor.to_string(),
        reason: reason.to_string(),
    };
    let text = std::str::from_utf8(donor_bytes).map_err(|_| refuse("it is not UTF-8"))?;
    let field = format!("name: \"{donor}\",");
    if text.matches(&field).count() != 1 {
        return Err(refuse("its `name` field does not appear exactly once"));
    }
    let renamed = text.replacen(&field, &format!("name: \"{name}\","), 1);
    let mut expected = donor_meta.clone();
    expected.name = name.to_string();
    let parsed: FlipbookAtlasMeta =
        ron::from_str(&renamed).map_err(|_| refuse("the renamed text does not parse"))?;
    if parsed != expected {
        return Err(refuse("renaming changed another field"));
    }
    Ok(renamed)
}

/// Whether `path` holds a provenance record that is an interim placeholder's. A missing or
/// unreadable record is not one, so an atlas without a readable placeholder record counts as
/// real.
fn is_placeholder_record(path: &Path) -> bool {
    MediaProvenance::load(path).is_ok_and(|record| record.placeholder.is_some())
}

/// The problems of the listed placeholders' damaged companions (plan
/// `2026-12-16-damaged-media-state.md`, Amendment 1 A1.4) in `assets_root/textures`, sorted: a
/// donor's companion that its placeholder does not carry byte for byte (PNG, GPU texture,
/// renamed manifest, placeholder record), and a placeholder companion left behind by a donor
/// that has none. `placeholders check` reports them with the audit's; `placeholders install`
/// fixes each one.
#[must_use]
pub fn companion_problems(assets_root: &Path, list: &PlaceholderList) -> Vec<String> {
    let textures = assets_root.join("textures");
    let mut problems = Vec::new();
    for (grant, entry) in list.entries() {
        let name = damaged_companion_name(&entry.slug);
        let donor_meta = copy_paths(&textures, &entry.donor).and_then(|(_, manifest, _)| {
            FlipbookAtlasMeta::load_from_ron(&manifest).map_err(|error| {
                PlaceholderError::ManifestNotRenamable {
                    slug: entry.slug.clone(),
                    donor: entry.donor.clone(),
                    reason: error.to_string(),
                }
            })
        });
        let planned = donor_meta.and_then(|meta| plan_companion(&textures, grant, entry, &meta));
        match planned {
            Err(error) => problems.push(format!("{name}: {error}")),
            Ok(CompanionCopy::Remove(stale)) if !stale.is_empty() => problems.push(format!(
                "{name}: its donor '{}' has no damaged companion, but a placeholder companion is installed; re-run `placeholders install`",
                entry.donor
            )),
            Ok(CompanionCopy::Remove(_)) => {}
            Ok(CompanionCopy::Copy(copy)) => {
                if let Some(problem) = copy_problem(&copy) {
                    problems.push(format!(
                        "{name}: {problem} its donor's damaged companion '{}'; re-run `placeholders install`",
                        damaged_companion_name(&entry.donor)
                    ));
                }
            }
        }
    }
    problems.sort();
    problems
}

/// What an installed copy lacks against its plan, or `None` when every file is as planned.
fn copy_problem(copy: &PlannedCopy) -> Option<&'static str> {
    let bytes = |path: &Path| std::fs::read(path).ok();
    if bytes(&copy.png).is_none() || bytes(&copy.png) != bytes(&copy.donor_png) {
        return Some("its PNG is not a copy of");
    }
    if bytes(&copy.gpu) != bytes(&copy.donor_gpu) {
        return Some("its GPU texture is not a copy of");
    }
    if bytes(&copy.manifest).as_deref() != Some(copy.manifest_text.as_bytes()) {
        return Some("its manifest is not the renamed manifest of");
    }
    if MediaProvenance::load(&copy.record_path).ok().as_ref() != Some(&copy.record) {
        return Some("its provenance record is not the placeholder record of");
    }
    None
}

/// Writes one planned placeholder's files (its atlas's PNG, manifest, record, and the donor's
/// GPU texture when it has one; then its damaged companion's, or removes a stale one),
/// reporting whether any byte changed.
fn write_planned(planned: PlannedPlaceholder) -> Result<InstalledPlaceholder, PlaceholderError> {
    let mut files: Vec<PathBuf> = planned
        .atlas
        .files()
        .into_iter()
        .map(Path::to_path_buf)
        .collect();
    match &planned.companion {
        CompanionCopy::Copy(copy) => files.extend(copy.files().into_iter().map(Path::to_path_buf)),
        CompanionCopy::Remove(stale) => files.extend(stale.iter().cloned()),
    }
    let before = snapshot(&files);
    write_copy(&planned.atlas)?;
    match &planned.companion {
        CompanionCopy::Copy(copy) => write_copy(copy)?,
        CompanionCopy::Remove(stale) => {
            for path in stale {
                std::fs::remove_file(path).map_err(|source| PlaceholderError::Io {
                    path: path.clone(),
                    source,
                })?;
            }
        }
    }
    let after = snapshot(&files);
    Ok(InstalledPlaceholder {
        slug: planned.slug,
        donor: planned.donor,
        changed: before != after,
    })
}

/// Writes one planned copy: the PNG, the GPU texture (or removes a stale one when the donor
/// has none), the manifest and the record.
fn write_copy(copy: &PlannedCopy) -> Result<(), PlaceholderError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| PlaceholderError::Io { path, source }
    };
    std::fs::copy(&copy.donor_png, &copy.png).map_err(io(&copy.png))?;
    if copy.donor_gpu.is_file() {
        std::fs::copy(&copy.donor_gpu, &copy.gpu).map_err(io(&copy.gpu))?;
    } else if copy.gpu.exists() {
        // A GPU texture is derived from its PNG; without the donor's, an old one could be stale.
        std::fs::remove_file(&copy.gpu).map_err(io(&copy.gpu))?;
    }
    std::fs::write(&copy.manifest, &copy.manifest_text).map_err(io(&copy.manifest))?;
    copy.record.save(&copy.record_path)?;
    Ok(())
}

/// The SHA-256 of each file, or `None` for one that cannot be read.
fn snapshot(paths: &[PathBuf]) -> Vec<Option<String>> {
    paths
        .iter()
        .map(|path| std::fs::read(path).ok().map(|bytes| sha256_hex(&bytes)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{renamed_manifest, PlaceholderError};
    use crate::manifest::{ActionSlice, AtlasAlpha, FlipbookAtlasMeta, FlipbookLayout};
    use sim_types::AnimState;
    use std::collections::BTreeMap;

    fn meta(name: &str) -> FlipbookAtlasMeta {
        FlipbookAtlasMeta {
            name: name.into(),
            frame_width: 2,
            frame_height: 2,
            fps: 12,
            total_frames: 2,
            layout: FlipbookLayout::VerticalStrip,
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            actions: BTreeMap::from([(
                AnimState::Idle,
                ActionSlice {
                    start_frame: 0,
                    frame_count: 2,
                    looping: true,
                    hold_last_frame: false,
                    duration_ms: None,
                },
            )]),
            alpha: AtlasAlpha::Opaque,
        }
    }

    /// The renamed manifest differs from the donor's text in the name alone and parses back to
    /// the donor's manifest with that name.
    #[test]
    fn renaming_changes_the_name_alone() -> Result<(), Box<dyn std::error::Error>> {
        let donor = meta("donor");
        let text = ron::ser::to_string_pretty(&donor, ron::ser::PrettyConfig::default())?;
        let renamed = renamed_manifest(text.as_bytes(), &donor, ("donor", "copy"))?;
        assert_eq!(renamed, text.replacen("\"donor\"", "\"copy\"", 1));
        let parsed: FlipbookAtlasMeta = ron::from_str(&renamed)?;
        assert_eq!(parsed, meta("copy"));
        Ok(())
    }

    /// A manifest whose name field cannot be found once is refused, not guessed at.
    #[test]
    fn a_manifest_without_one_name_field_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let donor = meta("donor");
        let compact = ron::to_string(&donor)?;
        assert!(matches!(
            renamed_manifest(compact.as_bytes(), &donor, ("donor", "copy")),
            Err(PlaceholderError::ManifestNotRenamable { .. })
        ));
        Ok(())
    }
}
