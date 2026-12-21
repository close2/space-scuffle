//! Interim placeholder media (plan `docs/plans/2026-12-15-swarm-playable.md`, D-1 to D-4;
//! properties P-1 to P-4 and P-6) through the public API, on temporary bundles.
//!
//! # Responsibility
//! - P-1: `install` writes, for each entry, a PNG byte-identical to the donor's, a manifest
//!   equal to the donor's but for `name`, and a format-5 record; a second run changes no byte.
//! - P-2: `install` refuses an entry, writing nothing for any entry, when the donor is not
//!   `Verified` (no record, or itself an unlisted placeholder), a published state is missing or
//!   the slug has a real atlas; the list refuses `concept_video`, a donor that is listed (in any
//!   grant), a slug outside its grant's faction, a slug of the required set, a repeated slug, a
//!   blank authority, an unknown faction and a faction granted twice (Amendment 2).
//! - Amendment 2: each installed record carries its own grant's authority, and a record whose
//!   authority is not its grant's is not listed.
//! - P-3: the audit grades an installed placeholder `InterimPlaceholder`, never `Verified`; a
//!   changed donor, an unlisted record, an edited frame and an edited manifest each give their
//!   reason.
//! - P-4 (bundle part): a listed entry that is not installed, and a placeholder put in the
//!   required set, fail the strict audit.
//! - Retained mode atlases (owner decision of 2026-12-16, `assets/videos/` removed): the list
//!   checks each `mode_atlases` entry, and the audit grades a listed mode atlas without its
//!   clips `InterimPlaceholder` and an unlisted one unverified.
//! - P-6: every shipped record (formats 1 to 4) and an installed format-5 record round-trip
//!   byte for byte (but for a format-1 record without the later defaulted fields, which the
//!   writer spells out; it reads back equal).
//!
//! # How it fits
//! Each temporary bundle is a copy of the shipped `catalog/` and `media/` and of the real atlases
//! and records of the identities a test needs (the bundle holds no clips since `assets/videos/`
//! left main; every donor's states name their media), audited against the committed ledger, so a
//! donor is `Verified` exactly as in the shipped bundle (charter §1.2: no fixture media). The
//! placeholder factions, slugs and donors are chosen from the data (the catalog's factions and
//! published states and the shipped required set), never named here. A placeholder slug is an
//! identity outside the required set; a temporary bundle holds only the files of the identities
//! it copies, so the slug has no atlas there even when the shipped bundle ships one.
//!
//! # Invariants
//! - Nothing under the repository's `assets/` is written.

use asset_baker::ledger::{read_ledger_numbered, sha256_hex, NumberedRecord};
use asset_baker::media_audit::{audit_media, AuditInputs, MediaAuditReport, MediaAuditStatus};
use asset_baker::placeholders::{
    install, PlaceholderError, PlaceholderList, PLACEHOLDER_LIST_FILE,
};
use asset_baker::provenance::{
    provenance_path, MediaProvenance, MediaRepository, RequiredIdentity, RequiredSet, Tier,
    UnverifiedReason, PLACEHOLDER_PROVENANCE_FORMAT_VERSION, REQUIRED_SET_FILE,
};
use asset_baker::publishable_actions;
use asset_baker::{FlipbookAtlasMeta, MediaStyle};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::UnitCatalog;
use sim_types::AnimState;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn ledger() -> Result<Vec<NumberedRecord>, Box<dyn std::error::Error>> {
    Ok(read_ledger_numbered(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/veo/ledger.jsonl"),
    )?)
}

fn catalog() -> Result<UnitCatalog, Box<dyn std::error::Error>> {
    Ok(RuntimeCatalogs::load_from_directory(shipped().join("catalog"))?.units)
}

/// The authority of the tests' grants, named as the owner's answers name the shipped ones.
const TEST_AUTHORITY: &str = "owner, Q0223 (b) (test grant)";

/// The faction of the tests' list: the first faction, in catalog order, with a structure and a
/// worker placeholder candidate whose donors are both of other factions (so a donor listed as a
/// slug is outside the faction).
fn listed_faction() -> Result<String, Box<dyn std::error::Error>> {
    let catalog = catalog()?;
    let faction_of = |slug: &str| catalog.get_by_slug(slug).map(|arch| arch.faction);
    let listed = catalog
        .factions()
        .factions()
        .find(|faction| {
            pair_in(&catalog, &faction.slug).is_ok_and(|pair| {
                [&pair.structure_donor, &pair.worker_donor]
                    .iter()
                    .all(|donor| faction_of(donor) != Some(faction.faction_id))
            })
        })
        .map(|faction| faction.slug.clone())
        .ok_or("a faction with placeholder candidates and donors of other factions")?;
    Ok(listed)
}

/// One grant of a list written by a test: `(authority, faction, [(slug, donor)])`.
type GrantText<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// A list text of format 2 with one grant per `(authority, faction, entries)`.
fn list_text(grants: &[GrantText<'_>]) -> String {
    let grants: Vec<String> = grants
        .iter()
        .map(|(authority, faction, entries)| {
            let body: Vec<String> = entries
                .iter()
                .map(|(slug, donor)| format!("(slug: \"{slug}\", donor: \"{donor}\")"))
                .collect();
            format!(
                "(authority: \"{authority}\", faction: \"{faction}\", placeholders: [{}])",
                body.join(", ")
            )
        })
        .collect();
    format!("(format_version: 2, grants: [{}])", grants.join(", "))
}

/// The shipped required set.
fn shipped_required(catalog: &UnitCatalog) -> Result<RequiredSet, Box<dyn std::error::Error>> {
    Ok(RequiredSet::load(
        &shipped().join(REQUIRED_SET_FILE),
        catalog,
    )?)
}

/// Whether the shipped bundle has a record of `slug` that is not a placeholder's.
fn has_real_record(slug: &str) -> bool {
    provenance_path(&shipped().join("textures"), slug)
        .ok()
        .and_then(|path| MediaProvenance::load(&path).ok())
        .is_some_and(|record| record.placeholder.is_none())
}

/// The first identity of `faction`, in slug order, outside the shipped required set that
/// publishes Cast (`cast`) or, without Cast, Constructing; the slug of a placeholder under test.
fn placeholder_candidate(
    catalog: &UnitCatalog,
    faction: &str,
    cast: bool,
) -> Result<String, Box<dyn std::error::Error>> {
    let faction = catalog
        .factions()
        .faction_by_slug(faction)
        .ok_or("the listed faction")?
        .faction_id;
    let required = shipped_required(catalog)?;
    let mut slugs: Vec<&str> = catalog
        .archetypes()
        .filter(|arch| arch.faction == faction)
        .filter(|arch| {
            !required
                .identities
                .iter()
                .any(|identity| identity.slug == arch.slug)
        })
        .filter(|arch| {
            let published = publishable_actions(catalog, arch);
            published.iter().any(|state| state == AnimState::Cast) == cast
                && (cast
                    || published
                        .iter()
                        .any(|state| state == AnimState::Constructing))
        })
        .map(|arch| arch.slug.as_str())
        .collect();
    slugs.sort_unstable();
    slugs
        .first()
        .map(ToString::to_string)
        .ok_or_else(|| "no candidate placeholder in the data".into())
}

/// The first identity of the shipped required set, in slug order, whose shipped atlas holds
/// every state `slug` publishes, other than those of `exclude`: a donor the shipped strict audit
/// verifies.
fn donor_for(
    catalog: &UnitCatalog,
    slug: &str,
    exclude: &[&str],
) -> Result<String, Box<dyn std::error::Error>> {
    let required = shipped_required(catalog)?;
    let wanted: Vec<AnimState> =
        publishable_actions(catalog, catalog.get_by_slug(slug).ok_or("the slug")?)
            .iter()
            .collect();
    let mut donors: Vec<&str> = required
        .identities
        .iter()
        .map(|identity| identity.slug.as_str())
        .filter(|donor| !exclude.contains(donor) && has_real_record(donor))
        .filter(|donor| {
            FlipbookAtlasMeta::load_from_ron(
                &shipped()
                    .join("textures")
                    .join(format!("{donor}.flipbook.ron")),
            )
            .is_ok_and(|meta| wanted.iter().all(|state| meta.actions.contains_key(state)))
        })
        .collect();
    donors.sort_unstable();
    donors
        .first()
        .map(ToString::to_string)
        .ok_or_else(|| format!("no donor for {slug}").into())
}

fn copy_dir(from: &Path, to: &Path) -> TestResult {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        if path.is_file() {
            std::fs::copy(&path, to.join(path.file_name().ok_or("a name")?))?;
        }
    }
    Ok(())
}

/// A temporary bundle: the shipped catalog and media files, the concept atlas, and the real
/// atlases, records and clips of `identities`.
struct Bundle {
    dir: tempfile::TempDir,
}

impl Bundle {
    fn new(identities: &[&str]) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        copy_dir(&shipped().join("catalog"), &root.join("catalog"))?;
        copy_dir(&shipped().join("media"), &root.join("media"))?;
        std::fs::create_dir_all(root.join("textures"))?;
        std::fs::create_dir_all(root.join("videos"))?;
        let bundle = Self { dir };
        for name in std::iter::once("concept_video").chain(identities.iter().copied()) {
            bundle.copy_identity(name)?;
        }
        Ok(bundle)
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn textures(&self) -> PathBuf {
        self.root().join("textures")
    }

    /// Copies `name`'s atlas, manifest, record (if any) and the clips its record names.
    fn copy_identity(&self, name: &str) -> TestResult {
        for suffix in ["png", "flipbook.ron", "provenance.ron"] {
            let file = format!("{name}.{suffix}");
            let from = shipped().join("textures").join(&file);
            if from.is_file() {
                std::fs::copy(&from, self.textures().join(&file))?;
            }
        }
        if let Ok(record) = MediaProvenance::load(
            &shipped()
                .join("textures")
                .join(format!("{name}.provenance.ron")),
        ) {
            for state in record.states.values().chain(record.morphs.values()) {
                let clip = shipped().join("videos").join(&state.clip);
                if clip.is_file() {
                    std::fs::copy(&clip, self.root().join("videos").join(&state.clip))?;
                }
            }
        }
        Ok(())
    }

    /// Writes the list with `entries` in one grant of [`TEST_AUTHORITY`] and the tests'
    /// faction ([`listed_faction`]). The shipped list has no grant since mode hand-in v2 WP4.
    fn write_list(&self, entries: &[(&str, &str)]) -> TestResult {
        self.write_grants(&[(TEST_AUTHORITY, &listed_faction()?, entries)])
    }

    /// Writes the list with one grant per `(authority, faction, entries)`.
    fn write_grants(&self, grants: &[GrantText<'_>]) -> TestResult {
        std::fs::write(self.root().join(PLACEHOLDER_LIST_FILE), list_text(grants))?;
        Ok(())
    }

    fn list(
        &self,
        catalog: &UnitCatalog,
        required: &RequiredSet,
    ) -> Result<PlaceholderList, Box<dyn std::error::Error>> {
        Ok(PlaceholderList::load(
            &self.root().join(PLACEHOLDER_LIST_FILE),
            catalog,
            required,
        )?)
    }

    /// Audits the bundle as `audit-media --strict --ledger` does, with `list`.
    fn audit(
        &self,
        catalog: &UnitCatalog,
        required: &RequiredSet,
        list: Option<&PlaceholderList>,
    ) -> Result<MediaAuditReport, Box<dyn std::error::Error>> {
        let records = ledger()?;
        let style = MediaStyle::load(self.root())?;
        let repository = MediaRepository::load(self.root()).ok();
        Ok(audit_media(
            self.root(),
            catalog,
            &AuditInputs {
                required,
                ledger: Some(&records),
                styles: Some(&style.style),
                plates: Some(&style.plates),
                routes: Some(&style.routes),
                media_repository: repository.as_ref(),
                placeholders: list,
            },
        ))
    }

    /// Installs `list`'s entries (only `only` when not empty).
    fn install(
        &self,
        catalog: &UnitCatalog,
        required: &RequiredSet,
        list: &PlaceholderList,
        only: &[String],
    ) -> Result<Vec<asset_baker::placeholders::InstalledPlaceholder>, PlaceholderError> {
        let records = ledger().map_err(|error| PlaceholderError::Parse {
            source_name: "ledger".into(),
            message: error.to_string(),
        })?;
        let style = MediaStyle::load(self.root()).map_err(|error| PlaceholderError::Parse {
            source_name: "media style".into(),
            message: error.to_string(),
        })?;
        let repository = MediaRepository::load(self.root()).ok();
        install(
            self.root(),
            catalog,
            list,
            &AuditInputs {
                required,
                ledger: Some(&records),
                styles: Some(&style.style),
                plates: Some(&style.plates),
                routes: Some(&style.routes),
                media_repository: repository.as_ref(),
                placeholders: Some(list),
            },
            only,
        )
    }

    fn file(&self, name: &str) -> Result<Vec<u8>, std::io::Error> {
        std::fs::read(self.textures().join(name))
    }
}

/// The two placeholders every test uses: a structure that publishes Constructing and a worker
/// that publishes Cast, each with its donor from the required set.
struct Pair {
    structure: String,
    structure_donor: String,
    worker: String,
    worker_donor: String,
}

fn pair(catalog: &UnitCatalog) -> Result<Pair, Box<dyn std::error::Error>> {
    pair_in(catalog, &listed_faction()?)
}

/// The [`Pair`] of `faction`'s placeholder candidates and their donors.
fn pair_in(catalog: &UnitCatalog, faction: &str) -> Result<Pair, Box<dyn std::error::Error>> {
    let structure = placeholder_candidate(catalog, faction, false)?;
    let worker = placeholder_candidate(catalog, faction, true)?;
    let structure_donor = donor_for(catalog, &structure, &[])?;
    let worker_donor = donor_for(catalog, &worker, &[&structure_donor])?;
    Ok(Pair {
        structure,
        structure_donor,
        worker,
        worker_donor,
    })
}

/// The donors as the bundle's required set, so the strict audit has something to require.
fn donors_required(pair: &Pair) -> RequiredSet {
    RequiredSet::new(
        [&pair.structure_donor, &pair.worker_donor]
            .into_iter()
            .map(|slug| RequiredIdentity {
                slug: slug.clone(),
                tier: Tier::Required,
            })
            .collect(),
    )
}

fn status_of<'a>(report: &'a MediaAuditReport, slug: &str) -> Option<&'a MediaAuditStatus> {
    report
        .entries
        .iter()
        .find(|entry| entry.slug == slug)
        .map(|entry| &entry.status)
}

fn reasons_of(report: &MediaAuditReport, slug: &str) -> Vec<UnverifiedReason> {
    report
        .entries
        .iter()
        .find(|entry| entry.slug == slug)
        .map_or_else(Vec::new, |entry| entry.unverified.clone())
}

/// P-1: byte copy, renamed manifest, format-5 record; a re-run changes nothing; the audit
/// grades both `InterimPlaceholder` and the strict audit passes.
#[test]
fn install_copies_and_is_idempotent() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.worker_donor),
    ])?;
    let required = donors_required(&pair);
    let list = bundle.list(&catalog, &required)?;
    let first = bundle.install(&catalog, &required, &list, &[])?;
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|entry| entry.changed));
    for (slug, donor) in [
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.worker_donor),
    ] {
        assert_eq!(
            bundle.file(&format!("{slug}.png"))?,
            bundle.file(&format!("{donor}.png"))?,
            "{slug}: a byte copy of {donor}"
        );
        let own = FlipbookAtlasMeta::load_from_ron(
            &bundle.textures().join(format!("{slug}.flipbook.ron")),
        )?;
        let mut expected = FlipbookAtlasMeta::load_from_ron(
            &bundle.textures().join(format!("{donor}.flipbook.ron")),
        )?;
        expected.name.clone_from(slug);
        assert_eq!(
            own, expected,
            "{slug}: the donor's manifest but for its name"
        );
        let record = MediaProvenance::load(&provenance_path(&bundle.textures(), slug)?)?;
        let donor_record = MediaProvenance::load(&provenance_path(&bundle.textures(), donor)?)?;
        assert_eq!(record.format_version, PLACEHOLDER_PROVENANCE_FORMAT_VERSION);
        assert_eq!(record.name, *slug);
        assert_eq!(
            record.states, donor_record.states,
            "the donor's states, verbatim"
        );
        let placeholder = record.placeholder.ok_or("a placeholder record")?;
        assert_eq!(placeholder.donor, *donor);
        let grant = list.grant_of(slug).ok_or("the slug's grant")?;
        assert_eq!(placeholder.authority, grant.authority);
        assert_eq!(
            placeholder.donor_provenance_sha256,
            sha256_hex(&bundle.file(&format!("{donor}.provenance.ron"))?)
        );
    }
    let snapshot: Vec<Vec<u8>> = [&pair.structure, &pair.worker]
        .iter()
        .flat_map(|slug| ["png", "flipbook.ron", "provenance.ron"].map(|s| format!("{slug}.{s}")))
        .map(|name| bundle.file(&name))
        .collect::<Result<_, _>>()?;
    let second = bundle.install(&catalog, &required, &list, &[])?;
    assert!(second.iter().all(|entry| !entry.changed), "{second:?}");
    let again: Vec<Vec<u8>> = [&pair.structure, &pair.worker]
        .iter()
        .flat_map(|slug| ["png", "flipbook.ron", "provenance.ron"].map(|s| format!("{slug}.{s}")))
        .map(|name| bundle.file(&name))
        .collect::<Result<_, _>>()?;
    assert!(snapshot == again, "a re-run writes identical bytes");
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    for slug in [&pair.structure, &pair.worker] {
        assert_eq!(
            status_of(&report, slug),
            Some(&MediaAuditStatus::InterimPlaceholder),
            "{slug}: {:?}",
            reasons_of(&report, slug)
        );
    }
    assert_eq!(report.interim_placeholders().count(), 2);
    assert_eq!(report.placeholder_problems, Vec::<String>::new());
    assert!(report.require_verified().is_ok());
    Ok(())
}

/// P-2 (install part): each invalid entry is refused with its typed error, and nothing is
/// written for any entry, a valid one listed before it included.
#[test]
fn install_refuses_each_invalid_entry() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let written = |bundle: &Bundle, slug: &str| {
        ["png", "flipbook.ron", "provenance.ron"]
            .iter()
            .any(|suffix| bundle.textures().join(format!("{slug}.{suffix}")).exists())
    };

    // A published state missing: the worker's Cast from the structure's donor. The valid
    // structure entry before it is not written either.
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.structure_donor),
    ])?;
    let list = bundle.list(&catalog, &required)?;
    let refused = bundle.install(&catalog, &required, &list, &[]);
    assert!(
        matches!(&refused, Err(PlaceholderError::StateMissing { slug, .. }) if *slug == pair.worker),
        "{refused:?}"
    );
    assert!(!written(&bundle, &pair.structure) && !written(&bundle, &pair.worker));

    // A donor without a record (legacy, unverified).
    std::fs::remove_file(provenance_path(&bundle.textures(), &pair.structure_donor)?)?;
    bundle.write_list(&[(&pair.structure, &pair.structure_donor)])?;
    let list = bundle.list(&catalog, &required)?;
    let refused = bundle.install(&catalog, &required, &list, &[]);
    assert!(
        matches!(&refused, Err(PlaceholderError::DonorNotVerified { status, .. }) if status == "LegacyUnverified"),
        "{refused:?}"
    );
    assert!(!written(&bundle, &pair.structure));

    // A real atlas present under the slug: never overwritten.
    let bundle = Bundle::new(&[&pair.structure_donor])?;
    std::fs::copy(
        bundle
            .textures()
            .join(format!("{}.png", pair.structure_donor)),
        bundle.textures().join(format!("{}.png", pair.structure)),
    )?;
    bundle.write_list(&[(&pair.structure, &pair.structure_donor)])?;
    let list = bundle.list(&catalog, &required)?;
    let refused = bundle.install(&catalog, &required, &list, &[]);
    assert!(
        matches!(&refused, Err(PlaceholderError::RealAtlasPresent { slug }) if *slug == pair.structure),
        "{refused:?}"
    );

    // A donor that is itself a placeholder, installed but no longer listed: not Verified.
    let bundle = Bundle::new(&[&pair.worker_donor])?;
    bundle.write_list(&[(&pair.worker, &pair.worker_donor)])?;
    let list = bundle.list(&catalog, &required)?;
    bundle.install(&catalog, &required, &list, &[])?;
    let faction = listed_faction()?;
    let second = placeholder_candidate(&catalog, &faction, false)?;
    bundle.write_list(&[(&second, &pair.worker)])?;
    let list = bundle.list(&catalog, &required)?;
    let refused = bundle.install(&catalog, &required, &list, &[]);
    assert!(
        matches!(&refused, Err(PlaceholderError::DonorNotVerified { donor, .. }) if *donor == pair.worker),
        "{refused:?}"
    );
    assert!(!written(&bundle, &second));

    // A slug the list does not name.
    let refused = bundle.install(
        &catalog,
        &required,
        &list,
        std::slice::from_ref(&pair.structure_donor),
    );
    assert!(matches!(refused, Err(PlaceholderError::NotListed { .. })));
    Ok(())
}

/// P-2 (list part): the loader refuses `concept_video`, a listed donor, a slug outside the
/// faction, a slug of the required set, a repeated slug and a blank authority.
#[test]
fn the_list_refuses_each_invalid_entry() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let faction = listed_faction()?;
    let required = donors_required(&pair);
    let parse = |entries: &[(&str, &str)], authority: &str, required: &RequiredSet| {
        PlaceholderList::from_ron_str(
            &list_text(&[(authority, &faction, entries)]),
            &catalog,
            required,
        )
    };
    let (s, d, w) = (
        pair.structure.as_str(),
        pair.structure_donor.as_str(),
        pair.worker.as_str(),
    );
    assert!(parse(&[(s, d)], "Q0223 (b)", &required).is_ok());
    assert!(matches!(
        parse(&[(s, "concept_video")], "Q0223 (b)", &required),
        Err(PlaceholderError::UnknownDonor { .. })
    ));
    assert!(matches!(
        parse(&[(s, d), (w, s)], "Q0223 (b)", &required),
        Err(PlaceholderError::SlugIsDonor { .. })
    ));
    // The donor is of another faction, so listing it as a slug is outside the faction.
    assert!(matches!(
        parse(&[(d, &pair.worker_donor)], "Q0223 (b)", &required),
        Err(PlaceholderError::OutsideFaction { .. })
    ));
    let with_slug = RequiredSet::new(vec![RequiredIdentity {
        slug: s.to_string(),
        tier: Tier::Expansion,
    }]);
    assert!(matches!(
        parse(&[(s, d)], "Q0223 (b)", &with_slug),
        Err(PlaceholderError::InRequiredSet { .. })
    ));
    assert!(matches!(
        parse(&[(s, d), (s, d)], "Q0223 (b)", &required),
        Err(PlaceholderError::DuplicateSlug { .. })
    ));
    assert!(matches!(
        parse(&[(s, d)], "  ", &required),
        Err(PlaceholderError::BlankAuthority { .. })
    ));
    assert!(matches!(
        parse(&[("no_such_identity", d)], "Q0223 (b)", &required),
        Err(PlaceholderError::UnknownSlug { .. })
    ));
    Ok(())
}

/// The tests' faction ([`listed_faction`]), the next faction in catalog order with a structure
/// placeholder candidate, and that candidate, read from the data.
fn second_grant(
    catalog: &UnitCatalog,
) -> Result<(String, String, String), Box<dyn std::error::Error>> {
    let first = listed_faction()?;
    let (second, structure) = catalog
        .factions()
        .factions()
        .filter(|faction| faction.slug != first)
        .find_map(|faction| {
            placeholder_candidate(catalog, &faction.slug, false)
                .ok()
                .map(|structure| (faction.slug.clone(), structure))
        })
        .ok_or("a second faction with a structure placeholder candidate")?;
    Ok((first, second, structure))
}

/// P-2 (grants, Amendment 2): the loader refuses an unknown faction, a faction granted twice,
/// a slug listed under another faction's grant and a donor listed as a slug in another grant,
/// and accepts two factions' grants side by side.
#[test]
fn the_list_refuses_each_invalid_grant() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let (first, second, other) = second_grant(&catalog)?;
    let (s, d) = (pair.structure.as_str(), pair.structure_donor.as_str());
    let parse = |grants: &[GrantText<'_>]| {
        PlaceholderList::from_ron_str(&list_text(grants), &catalog, &required)
    };
    let both = parse(&[
        ("A (b)", &first, &[(s, d)]),
        ("B (b)", &second, &[(&other, d)]),
    ])?;
    assert_eq!(both.len(), 2);
    assert_eq!(both.authorities(), "A (b), B (b)");
    assert_eq!(
        both.grant_of(&other).map(|grant| grant.faction.as_str()),
        Some(second.as_str())
    );
    let same = parse(&[
        ("A (b)", &first, &[(s, d)]),
        ("A (b)", &second, &[(&other, d)]),
    ])?;
    assert_eq!(same.authorities(), "A (b)", "each authority named once");
    assert!(matches!(
        parse(&[("A (b)", "no_such_faction", &[(s, d)])]),
        Err(PlaceholderError::UnknownFaction { .. })
    ));
    assert!(matches!(
        parse(&[("A (b)", &first, &[(s, d)]), ("B (b)", &first, &[])]),
        Err(PlaceholderError::DuplicateFaction { .. })
    ));
    assert!(matches!(
        parse(&[("A (b)", &first, &[(s, d)]), ("B (b)", &second, &[])]).map(|l| l.is_empty()),
        Ok(false)
    ));
    assert!(matches!(
        parse(&[("A (b)", &first, &[(&other, d)])]),
        Err(PlaceholderError::OutsideFaction { .. })
    ));
    assert!(matches!(
        parse(&[
            ("A (b)", &first, &[(s, d)]),
            ("B (b)", &second, &[(&other, s)])
        ]),
        Err(PlaceholderError::SlugIsDonor { .. })
    ));
    assert!(matches!(
        parse(&[("A (b)", &first, &[(s, d)]), ("B (b)", &second, &[(s, d)])]),
        Err(PlaceholderError::DuplicateSlug { .. })
    ));
    Ok(())
}

/// Amendment 2: each installed record carries its own grant's authority and audits
/// `InterimPlaceholder`; listed under a grant of another authority, it is not listed.
#[test]
fn each_record_carries_its_grants_authority() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let (first, second, other) = second_grant(&catalog)?;
    let (s, d) = (pair.structure.as_str(), pair.structure_donor.as_str());
    let bundle = Bundle::new(&[d])?;
    bundle.write_grants(&[
        ("A (b)", &first, &[(s, d)]),
        ("B (b)", &second, &[(&other, d)]),
    ])?;
    let list = bundle.list(&catalog, &required)?;
    let installed = bundle.install(&catalog, &required, &list, &[])?;
    assert_eq!(installed.len(), 2);
    for (slug, authority) in [(s, "A (b)"), (other.as_str(), "B (b)")] {
        let record = MediaProvenance::load(&provenance_path(&bundle.textures(), slug)?)?;
        let placeholder = record.placeholder.ok_or("a placeholder record")?;
        assert_eq!(placeholder.authority, authority, "{slug}");
    }
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    for slug in [s, other.as_str()] {
        assert_eq!(
            status_of(&report, slug),
            Some(&MediaAuditStatus::InterimPlaceholder),
            "{slug}: {:?}",
            reasons_of(&report, slug)
        );
    }
    assert_eq!(report.placeholder_problems, Vec::<String>::new());

    // The same entries under swapped authorities: neither record is listed any more.
    bundle.write_grants(&[
        ("B (b)", &first, &[(s, d)]),
        ("A (b)", &second, &[(&other, d)]),
    ])?;
    let swapped = bundle.list(&catalog, &required)?;
    let report = bundle.audit(&catalog, &required, Some(&swapped))?;
    for slug in [s, other.as_str()] {
        assert!(
            reasons_of(&report, slug)
                .iter()
                .any(|r| matches!(r, UnverifiedReason::PlaceholderNotListed { .. })),
            "{slug}: {:?}",
            reasons_of(&report, slug)
        );
    }
    assert!(report.require_verified().is_err());
    Ok(())
}

/// P-3: an installed placeholder is `InterimPlaceholder`, never `Verified`; a changed donor
/// byte, an unlisted record, an edited frame and an edited manifest each give their reason.
#[test]
fn placeholders_audit_as_interim_and_never_verified() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[(&pair.structure, &pair.structure_donor)])?;
    let list = bundle.list(&catalog, &required)?;
    bundle.install(&catalog, &required, &list, &[])?;
    let slug = pair.structure.as_str();
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert_eq!(
        status_of(&report, slug),
        Some(&MediaAuditStatus::InterimPlaceholder)
    );
    assert_eq!(
        report
            .entries
            .iter()
            .find(|e| e.slug == slug)
            .and_then(|e| e.placeholder_donor.clone()),
        Some(pair.structure_donor.clone())
    );

    // Unlisted: no list supplied.
    let report = bundle.audit(&catalog, &required, None)?;
    assert_ne!(
        status_of(&report, slug),
        Some(&MediaAuditStatus::InterimPlaceholder)
    );
    assert!(reasons_of(&report, slug)
        .iter()
        .any(|r| matches!(r, UnverifiedReason::PlaceholderNotListed { .. })));
    assert!(report.require_verified().is_err());

    // An edited manifest whose record was re-hashed: it differs from the donor's.
    let manifest_path = bundle.textures().join(format!("{slug}.flipbook.ron"));
    let original_manifest = std::fs::read_to_string(&manifest_path)?;
    let mut meta = FlipbookAtlasMeta::load_from_ron(&manifest_path)?;
    meta.fps += 1;
    meta.save_to_ron(&manifest_path)?;
    let record_path = provenance_path(&bundle.textures(), slug)?;
    let original_record = MediaProvenance::load(&record_path)?;
    let mut record = original_record.clone();
    record.manifest_sha256 = sha256_hex(&std::fs::read(&manifest_path)?);
    record.save(&record_path)?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert!(reasons_of(&report, slug)
        .iter()
        .any(|r| matches!(r, UnverifiedReason::PlaceholderManifestDiffers { .. })));
    std::fs::write(&manifest_path, original_manifest)?;
    original_record.save(&record_path)?;

    // An edited frame of the placeholder fails the file hash.
    let png = bundle.textures().join(format!("{slug}.png"));
    let original_png = std::fs::read(&png)?;
    let mut pixels = image::open(&png)?.to_rgba8();
    let first = pixels.get_pixel_mut(0, 0);
    first.0[0] ^= 0xff;
    pixels.save_with_format(&png, image::ImageFormat::Png)?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert!(reasons_of(&report, slug)
        .iter()
        .any(|r| matches!(r, UnverifiedReason::AtlasHashMismatch { .. })));
    std::fs::write(&png, &original_png)?;

    // A changed donor byte: the donor's record changes, so the donor is re-hashed differently.
    let donor_record_path = provenance_path(&bundle.textures(), &pair.structure_donor)?;
    let donor_text = std::fs::read_to_string(&donor_record_path)?;
    std::fs::write(&donor_record_path, format!("{donor_text}\n"))?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert!(reasons_of(&report, slug)
        .iter()
        .any(|r| matches!(r, UnverifiedReason::PlaceholderDonorChanged { .. })));
    assert_ne!(report.placeholder_problems, Vec::<String>::new());
    std::fs::write(&donor_record_path, donor_text)?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert_eq!(
        status_of(&report, slug),
        Some(&MediaAuditStatus::InterimPlaceholder)
    );
    Ok(())
}

/// P-4 (bundle part): a listed entry that is not installed is a placeholder problem, and a
/// placeholder in the required set is not `Verified`; either fails the strict audit.
#[test]
fn strict_fails_on_a_missing_listed_entry_or_a_required_placeholder() -> TestResult {
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.worker_donor),
    ])?;
    let list = bundle.list(&catalog, &required)?;
    bundle.install(
        &catalog,
        &required,
        &list,
        std::slice::from_ref(&pair.structure),
    )?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert!(
        report
            .placeholder_problems
            .iter()
            .any(|problem| problem.starts_with(&pair.worker)),
        "{:?}",
        report.placeholder_problems
    );
    assert!(report.require_verified().is_err());

    bundle.install(&catalog, &required, &list, &[])?;
    assert!(bundle
        .audit(&catalog, &required, Some(&list))?
        .require_verified()
        .is_ok());
    let mut with_placeholder = required.identities.clone();
    with_placeholder.push(RequiredIdentity {
        slug: pair.structure.clone(),
        tier: Tier::Expansion,
    });
    let report = bundle.audit(&catalog, &RequiredSet::new(with_placeholder), Some(&list))?;
    assert!(report.require_verified().is_err());
    Ok(())
}

/// P-6: every shipped record (formats 1 to 4) round-trips byte for byte, and so does an
/// installed format-5 record. The one exception predates this plan: a format-1 record written
/// before `framing` and `bar_rgb` existed is written with their defaults, and reads back equal.
#[test]
fn every_record_round_trips_byte_for_byte() -> TestResult {
    let check = |path: &Path| -> TestResult {
        let bytes = std::fs::read(path)?;
        let record = MediaProvenance::load(path)?;
        let out = tempfile::NamedTempFile::new()?;
        record.save(out.path())?;
        let written = std::fs::read(out.path())?;
        if written != bytes {
            // A format-1 record written before letterboxing lacks the fields added since
            // (`framing`, `bar_rgb`), which the writer spells out at their defaults; it must
            // still read back as the same record.
            assert!(
                record.format_version == 1,
                "{} does not round-trip",
                path.display()
            );
            assert_eq!(MediaProvenance::load(out.path())?, record);
        }
        Ok(())
    };
    let mut shipped_records = 0;
    for entry in std::fs::read_dir(shipped().join("textures"))? {
        let path = entry?.path();
        if path.to_string_lossy().ends_with(".provenance.ron") {
            let record = MediaProvenance::load(&path)?;
            if record.placeholder.is_none() {
                assert!(
                    (1..=4).contains(&record.format_version),
                    "{}",
                    path.display()
                );
                check(&path)?;
                shipped_records += 1;
            }
        }
    }
    assert!(shipped_records > 0);
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let required = donors_required(&pair);
    let bundle = Bundle::new(&[&pair.structure_donor])?;
    bundle.write_list(&[(&pair.structure, &pair.structure_donor)])?;
    bundle.install(&catalog, &required, &bundle.list(&catalog, &required)?, &[])?;
    check(&provenance_path(&bundle.textures(), &pair.structure)?)
}

/// One shipped mode atlas: `(slug, mode, faction)`.
type ShippedMode = (String, String, String);

/// The first catalog mode whose atlas the shipped bundle holds, with its identity's faction,
/// found at run time (never named here). Since mode hand-in v2 WP4 the shipped placeholder list
/// retains no mode atlas, so the retained-atlas tests list a shipped one in a temporary bundle.
fn shipped_mode_atlas(catalog: &UnitCatalog) -> Result<ShippedMode, Box<dyn std::error::Error>> {
    catalog
        .archetypes()
        .flat_map(|archetype| {
            archetype
                .modes
                .iter()
                .map(move |mode| (archetype, mode.mode_name.clone()))
        })
        .find(|(archetype, mode)| {
            shipped()
                .join("textures")
                .join(format!("{}-{mode}.provenance.ron", archetype.slug))
                .is_file()
        })
        .and_then(|(archetype, mode)| {
            let faction = catalog.factions().faction(archetype.faction)?.slug.clone();
            Some((archetype.slug.clone(), mode, faction))
        })
        .ok_or_else(|| "the bundle ships a mode atlas".into())
}

/// A list text with one grant of `faction` that retains `modes` (`(slug, mode)`) and lists no
/// identity.
fn mode_list_text(faction: &str, modes: &[(&str, &str)]) -> String {
    let body: Vec<String> = modes
        .iter()
        .map(|(slug, mode)| format!("(slug: \"{slug}\", mode: \"{mode}\")"))
        .collect();
    format!(
        "(format_version: 2, grants: [(authority: \"R (b)\", faction: \"{faction}\", \
         placeholders: [], mode_atlases: [{}])])",
        body.join(", ")
    )
}

/// Retained mode atlases (owner decision of 2026-12-16, `assets/videos/` removed): the list
/// accepts a catalog mode of an identity of the grant's faction and refuses an unknown slug, an
/// unknown mode, an identity of another faction and a mode atlas listed twice. The identity is a
/// shipped mode atlas's, found at run time, never named here.
#[test]
fn the_list_checks_each_retained_mode_atlas() -> TestResult {
    let catalog = catalog()?;
    let required = shipped_required(&catalog)?;
    let (slug, mode, faction) = &shipped_mode_atlas(&catalog)?;
    let other = catalog
        .factions()
        .factions()
        .find(|candidate| candidate.slug != *faction)
        .ok_or("a second faction")?
        .slug
        .clone();
    let parse = |faction: &str, modes: &[(&str, &str)]| {
        PlaceholderList::from_ron_str(&mode_list_text(faction, modes), &catalog, &required)
    };
    let list = parse(faction, &[(slug, mode)])?;
    assert_eq!(
        list.len(),
        0,
        "a retained mode atlas is not an identity entry"
    );
    assert!(!list.is_empty());
    let atlas = format!("{slug}-{mode}");
    assert_eq!(
        list.mode_grant_of(&atlas)
            .map(|grant| grant.authority.as_str()),
        Some("R (b)")
    );
    assert!(matches!(
        parse(faction, &[("no_such_identity", mode)]),
        Err(PlaceholderError::UnknownSlug { .. })
    ));
    assert!(matches!(
        parse(faction, &[(slug, "no_such_mode")]),
        Err(PlaceholderError::UnknownMode { .. })
    ));
    assert!(matches!(
        parse(&other, &[(slug, mode)]),
        Err(PlaceholderError::OutsideFaction { .. })
    ));
    assert!(matches!(
        parse(faction, &[(slug, mode), (slug, mode)]),
        Err(PlaceholderError::DuplicateModeAtlas { .. })
    ));
    Ok(())
}

/// Retained mode atlases in the audit: a shipped mode atlas whose clips are not in the bundle
/// is `InterimPlaceholder` when listed (no reason stands, its absent clips are named as
/// unchecked, and the report says what it did not check), and fails, never passes, when not
/// listed; a listed mode atlas the bundle does not ship is a placeholder problem. The atlas is
/// a real shipped one, copied byte for byte, whose record drops its media references.
#[test]
fn a_retained_mode_atlas_audits_as_interim_only_while_listed() -> TestResult {
    let catalog = catalog()?;
    let required = RequiredSet::new(Vec::new());
    let (slug, mode, faction) = &shipped_mode_atlas(&catalog)?;
    let atlas = format!("{slug}-{mode}");
    let bundle = Bundle::new(&[slug.as_str(), atlas.as_str()])?;
    // A retained atlas's clips are in no bundle and no media repository: the copy's slices drop
    // their media references, as the atlases retained before g3 had none.
    let record_path = provenance_path(&bundle.textures(), &atlas)?;
    let mut record = MediaProvenance::load(&record_path)?;
    for slice in record.states.values_mut().chain(record.morphs.values_mut()) {
        slice.media = None;
    }
    record.save(&record_path)?;
    std::fs::write(
        bundle.root().join(PLACEHOLDER_LIST_FILE),
        mode_list_text(faction, &[(slug, mode)]),
    )?;
    let list = bundle.list(&catalog, &required)?;

    let listed = bundle.audit(&catalog, &required, Some(&list))?;
    let entry = listed
        .mode_entries
        .iter()
        .find(|entry| entry.atlas == atlas)
        .ok_or("the mode atlas is audited")?;
    assert_eq!(
        entry.status,
        MediaAuditStatus::InterimPlaceholder,
        "{entry:?}"
    );
    assert!(entry.unverified.is_empty(), "{entry:?}");
    assert_eq!(entry.placeholder_authority.as_deref(), Some("R (b)"));
    assert!(!entry.unchecked.is_empty(), "{entry:?}");
    assert!(
        listed
            .not_checked_here
            .iter()
            .any(|line| line.starts_with(&format!("{atlas}: retained interim placeholder"))),
        "{:?}",
        listed.not_checked_here
    );
    assert!(
        listed.placeholder_problems.is_empty(),
        "{:?}",
        listed.placeholder_problems
    );

    let unlisted = bundle.audit(&catalog, &required, None)?;
    let entry = unlisted
        .mode_entries
        .iter()
        .find(|entry| entry.atlas == atlas)
        .ok_or("the mode atlas is audited")?;
    assert_eq!(
        entry.status,
        MediaAuditStatus::LegacyUnverified,
        "{entry:?}"
    );
    assert!(
        entry
            .unverified
            .iter()
            .any(|reason| matches!(reason, UnverifiedReason::ModeClipMismatch { .. })),
        "an absent clip of an unlisted atlas fails: {entry:?}"
    );
    assert!(unlisted.require_verified().is_err());

    let empty = Bundle::new(&[slug.as_str()])?;
    std::fs::write(
        empty.root().join(PLACEHOLDER_LIST_FILE),
        mode_list_text(faction, &[(slug, mode)]),
    )?;
    let list = empty.list(&catalog, &required)?;
    let report = empty.audit(&catalog, &required, Some(&list))?;
    assert!(
        report
            .placeholder_problems
            .iter()
            .any(|problem| problem.contains(&atlas) && problem.contains("not shipped")),
        "{:?}",
        report.placeholder_problems
    );
    Ok(())
}

/// T-MH11 (plan `2026-12-17-mode-handin-v2.md`, WP4): a mode atlas re-baked from g3 media
/// names its media in every slice, so a list that still retains it is a placeholder problem
/// ("every slice names its media; remove its entry") and the strict audit refuses the bundle;
/// without the entry the atlas is `Verified`. The atlas is a shipped one, found at run time.
#[test]
fn a_list_that_still_retains_a_g3_mode_atlas_is_reported() -> TestResult {
    let catalog = catalog()?;
    let required = RequiredSet::new(Vec::new());
    let (slug, mode, faction) = &shipped_mode_atlas(&catalog)?;
    let atlas = format!("{slug}-{mode}");
    let bundle = Bundle::new(&[slug.as_str(), atlas.as_str()])?;
    std::fs::write(
        bundle.root().join(PLACEHOLDER_LIST_FILE),
        mode_list_text(faction, &[(slug, mode)]),
    )?;
    let list = bundle.list(&catalog, &required)?;
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert!(
        report.placeholder_problems.iter().any(|problem| problem
            == &format!(
                "{atlas}: listed as a retained mode atlas, but every slice names its media; \
                 remove its entry"
            )),
        "{:?}",
        report.placeholder_problems
    );
    assert!(!report.strict_accepted);
    let unlisted = bundle.audit(&catalog, &required, None)?;
    let entry = unlisted
        .mode_entries
        .iter()
        .find(|entry| entry.atlas == atlas)
        .ok_or("the mode atlas is audited")?;
    assert_eq!(entry.status, MediaAuditStatus::Verified, "{entry:?}");
    Ok(())
}

/// A placeholder gets its donor's GPU texture byte for byte when the donor has one (plan
/// `2026-12-16-flipbook-media-memory.md` WP1), which then checks against the placeholder's own
/// PNG; a placeholder whose donor has none keeps none.
#[test]
fn install_copies_the_donors_gpu_texture_when_it_has_one() -> TestResult {
    use asset_baker::gpu_texture::{self, gpu_texture_path, EncodeOptions};
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.worker_donor),
    ])?;
    let style = MediaStyle::load(bundle.root())?;
    let options =
        EncodeOptions::of_budget(&style.frame_budget, std::thread::available_parallelism()?);
    gpu_texture::encode_atlas(
        &bundle.textures(),
        &pair.structure_donor,
        options,
        &style.gpu_format,
    )?;
    let required = donors_required(&pair);
    let list = bundle.list(&catalog, &required)?;
    bundle.install(&catalog, &required, &list, &[])?;
    assert_eq!(
        bundle.file(&format!("{}.ktx2", pair.structure))?,
        bundle.file(&format!("{}.ktx2", pair.structure_donor))?,
        "a byte copy of the donor's GPU texture"
    );
    gpu_texture::check_atlas(
        &bundle.textures(),
        &pair.structure,
        &style.gpu_format,
        false,
    )?;
    assert!(
        !gpu_texture_path(&bundle.textures(), &pair.worker).exists(),
        "no GPU texture without the donor's"
    );
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert_eq!(report.placeholder_problems, Vec::<String>::new());
    Ok(())
}

/// Writes a damaged companion `<donor>.damaged` for the real atlas `donor` of `bundle`: the
/// donor's own PNG and frames, with its Idle slice as the companion's damaged Idle slice and
/// its Idle record as the damaged record. It is a temporary test fixture of real bytes, never
/// shipped (charter §1.2). Its damaged slice cites the Idle clip's ledger line, which records
/// the state and not its damaged variant, so the audit reports it unverified.
fn write_donor_companion(bundle: &Bundle, donor: &str) -> TestResult {
    let textures = bundle.textures();
    let name = asset_baker::manifest::damaged_companion_name(donor);
    let mut meta =
        FlipbookAtlasMeta::load_from_ron(&textures.join(format!("{donor}.flipbook.ron")))?;
    let idle = *meta
        .actions
        .get(&AnimState::Idle)
        .ok_or("the donor has Idle")?;
    meta.name.clone_from(&name);
    meta.actions.clear();
    meta.damaged.insert(AnimState::Idle, idle);
    meta.save_to_ron(&textures.join(format!("{name}.flipbook.ron")))?;
    std::fs::copy(
        textures.join(format!("{donor}.png")),
        textures.join(format!("{name}.png")),
    )?;
    let mut record = MediaProvenance::load(&provenance_path(&textures, donor)?)?;
    let idle_record = record
        .states
        .remove(&AnimState::Idle)
        .ok_or("the donor records Idle")?;
    record.name.clone_from(&name);
    record.states.clear();
    record.damaged.insert(AnimState::Idle, idle_record);
    record.manifest_sha256 = sha256_hex(&std::fs::read(
        textures.join(format!("{name}.flipbook.ron")),
    )?);
    record.save(&provenance_path(&textures, &name)?)?;
    Ok(())
}

/// WP2 (plan `2026-12-16-damaged-media-state.md` §6, Amendment 1 A1.4): `install` copies a
/// donor's damaged companion as the placeholder's companion (PNG byte for byte, the manifest
/// but for its name, a placeholder record); `check`'s companion problems are empty and the
/// placeholder's label is unchanged; a changed copy is reported, and a donor that loses its
/// companion takes the placeholder's with it.
#[test]
#[allow(clippy::too_many_lines)]
fn install_carries_the_donors_damaged_companion() -> TestResult {
    use asset_baker::manifest::damaged_companion_name;
    use asset_baker::placeholders::companion_problems;
    let catalog = catalog()?;
    let pair = pair(&catalog)?;
    let bundle = Bundle::new(&[&pair.structure_donor, &pair.worker_donor])?;
    bundle.write_list(&[
        (&pair.structure, &pair.structure_donor),
        (&pair.worker, &pair.worker_donor),
    ])?;
    let (slug, donor) = (&pair.worker, &pair.worker_donor);
    write_donor_companion(&bundle, donor)?;
    let required = donors_required(&pair);
    let list = bundle.list(&catalog, &required)?;
    bundle.install(&catalog, &required, &list, &[])?;
    let (companion, donor_companion) =
        (damaged_companion_name(slug), damaged_companion_name(donor));
    assert_eq!(
        bundle.file(&format!("{companion}.png"))?,
        bundle.file(&format!("{donor_companion}.png"))?
    );
    let own = FlipbookAtlasMeta::load_from_ron(
        &bundle.textures().join(format!("{companion}.flipbook.ron")),
    )?;
    let identity =
        FlipbookAtlasMeta::load_from_ron(&bundle.textures().join(format!("{slug}.flipbook.ron")))?;
    own.validate_companion(&identity)?;
    let record = MediaProvenance::load(&provenance_path(&bundle.textures(), &companion)?)?;
    assert_eq!(record.name, companion);
    assert!(record.damaged.contains_key(&AnimState::Idle));
    assert_eq!(
        record.placeholder.ok_or("a placeholder record")?.donor,
        donor_companion
    );
    assert!(
        !bundle
            .textures()
            .join(format!("{}.damaged.png", pair.structure))
            .exists(),
        "a donor without a companion gives none"
    );
    assert_eq!(
        companion_problems(bundle.root(), &list),
        Vec::<String>::new()
    );
    let report = bundle.audit(&catalog, &required, Some(&list))?;
    assert_eq!(
        status_of(&report, slug),
        Some(&MediaAuditStatus::InterimPlaceholder),
        "the label is unchanged"
    );
    // WP2b: the audit reads both companions. The fixture's damaged slice cites the Idle clip's
    // ledger line, so the donor's companion is unverified and the copy is reported, not hidden.
    let donor_entry = report
        .companion_entries
        .iter()
        .find(|entry| entry.atlas == donor_companion)
        .ok_or("the donor's companion is audited")?;
    assert_eq!(donor_entry.status, MediaAuditStatus::LegacyUnverified);
    assert_eq!(
        report.placeholder_problems.len(),
        1,
        "{:?}",
        report.placeholder_problems
    );
    assert!(
        report.placeholder_problems[0].starts_with(&format!("{companion}: "))
            && report.placeholder_problems[0].contains("the donor is not verified"),
        "{:?}",
        report.placeholder_problems
    );
    let again = bundle.install(&catalog, &required, &list, &[])?;
    assert!(again.iter().all(|entry| !entry.changed), "{again:?}");

    std::fs::write(
        bundle.textures().join(format!("{companion}.png")),
        b"edited",
    )?;
    let problems = companion_problems(bundle.root(), &list);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("its PNG is not a copy of"),
        "{problems:?}"
    );

    for suffix in ["png", "flipbook.ron", "provenance.ron"] {
        std::fs::remove_file(
            bundle
                .textures()
                .join(format!("{donor_companion}.{suffix}")),
        )?;
    }
    let problems = companion_problems(bundle.root(), &list);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("has no damaged companion")),
        "{problems:?}"
    );
    bundle.install(&catalog, &required, &list, &[])?;
    assert!(!bundle.textures().join(format!("{companion}.png")).exists());
    assert_eq!(
        companion_problems(bundle.root(), &list),
        Vec::<String>::new()
    );
    Ok(())
}
