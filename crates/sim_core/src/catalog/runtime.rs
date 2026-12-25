//! Filesystem boundary for complete external simulation rule bundles.
//!
//! Loads the eleven selected files in fixed order and returns a bundle only after all parse and
//! authored-data checks succeed:
//! 1. `factions.ron` first, because the others name its factions and classes;
//! 2. `units.ron`, `structures.ron` and `upgrades.ron`, parsed into their raw rows;
//! 3. `faction_derivations.ron`, which appends each derived faction's rows to those raw rows
//!    (plan `2026-12-09-nocturne-coven-faction` D-2), so derived rows pass every check below;
//! 4. the rows resolved and validated; then `movement_rules.ron`, `placement_rules.ron`,
//!    `creep_rules.ron`, checked against the archetypes that name its sources, and
//!    `match_rules.ron`, and the spell
//!    tables `statuses.ron` and `ability_effects.ron` last, checked against the abilities that
//!    name them.
//!
//! Errors preserve the failing file; no embedded definitions or alternate directories replace
//! missing inputs. [`RuntimeCatalogs::from_texts`] runs the same steps on texts already in
//! memory, for the embedded copies the golden replay uses on `wasm32-wasip1`.

use super::derivation::{self, RawRows};
use super::{
    parse_structures_file, parse_units_file, CreepRules, FactionCatalog, MatchRules, MovementRules,
    PlacementRules, SpellCatalog, UnitCatalog,
};
use crate::error::SimCoreError;
use crate::upgrades::UpgradeCatalog;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Unit/structure and upgrade definitions loaded from one selected catalog directory.
#[derive(Debug, Clone)]
pub struct RuntimeCatalogs {
    /// Consolidated unit and structure definitions, indexed for runtime lookup. It also holds
    /// the faction and class identities ([`UnitCatalog::factions`]).
    pub units: UnitCatalog,
    /// Authored upgrade definitions and their deterministic lookup indexes.
    pub upgrades: UpgradeCatalog,
}

/// The texts of the eleven rule files of one catalog, as [`RuntimeCatalogs::from_texts`] reads
/// them; each field is the whole content of the file it is named after.
#[derive(Debug, Clone, Copy)]
pub struct CatalogTexts<'a> {
    /// `factions.ron`.
    pub factions: &'a str,
    /// `units.ron`.
    pub units: &'a str,
    /// `structures.ron`.
    pub structures: &'a str,
    /// `upgrades.ron`.
    pub upgrades: &'a str,
    /// `faction_derivations.ron`.
    pub faction_derivations: &'a str,
    /// `movement_rules.ron`.
    pub movement_rules: &'a str,
    /// `placement_rules.ron`.
    pub placement_rules: &'a str,
    /// `creep_rules.ron`.
    pub creep_rules: &'a str,
    /// `match_rules.ron`.
    pub match_rules: &'a str,
    /// `statuses.ron`.
    pub statuses: &'a str,
    /// `ability_effects.ron`.
    pub ability_effects: &'a str,
}

/// The file names of a catalog directory, in load order.
const FILES: [&str; 11] = [
    "factions.ron",
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "faction_derivations.ron",
    "movement_rules.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
    "match_rules.ron",
];

/// Failure to read or validate a specific external rule catalog.
#[derive(Debug, thiserror::Error)]
pub enum CatalogLoadError {
    /// A selected catalog file could not be read as UTF-8 text.
    #[error("cannot read catalog {path}: {source}")]
    Io {
        /// Exact selected filesystem path.
        path: PathBuf,
        /// Underlying filesystem or UTF-8 decoding failure.
        #[source]
        source: std::io::Error,
    },
    /// A selected catalog file contains invalid syntax or authored definitions.
    #[error("invalid catalog {path}: {source}")]
    Invalid {
        /// Exact selected filesystem path; from [`RuntimeCatalogs::from_texts`], the bare file
        /// name.
        path: PathBuf,
        /// Typed parser or authored-data failure.
        #[source]
        source: SimCoreError,
    },
}

/// A failure of one of the files, named by its file name, before it is placed in a directory.
type FileFault = (&'static str, SimCoreError);

impl RuntimeCatalogs {
    /// The names of the files [`Self::load_from_directory`] reads, in load order. Whoever needs
    /// to know what decides a match, such as the content digest of a network match, reads it here.
    pub const FILE_NAMES: [&'static str; 11] = FILES;

    /// Loads `factions.ron`, `units.ron`, `structures.ron`, `upgrades.ron`,
    /// `faction_derivations.ron`, `movement_rules.ron`, `placement_rules.ron`,
    /// `creep_rules.ron`, `match_rules.ron`, `statuses.ron` and `ability_effects.ron` from
    /// `directory`; the movement, placement, creep and match rules and the spell catalog travel in the unit catalog
    /// ([`UnitCatalog::movement_rules`], [`UnitCatalog::placement_rules`],
    /// [`UnitCatalog::creep_rules`], [`UnitCatalog::match_rules`], [`UnitCatalog::spells`]).
    ///
    /// The directory is the catalog directory itself, typically `asset_root/catalog`.
    /// Definitions are read at call time, so restarting the same binary observes edits.
    ///
    /// # Errors
    /// Returns [`CatalogLoadError`] naming the first unreadable file, in load order, or else the
    /// first invalid one. A unit, structure or upgrade naming an unknown faction or class is
    /// invalid in its own file, and so is a unit or structure naming an unknown creep source; a
    /// derived row failing a check of its file is invalid in `faction_derivations.ron`.
    pub fn load_from_directory(directory: impl AsRef<Path>) -> Result<Self, CatalogLoadError> {
        let directory = directory.as_ref();
        let read_file = |index: usize| read(&directory.join(FILES[index]));
        let factions = read_file(0)?;
        let units = read_file(1)?;
        let structures = read_file(2)?;
        let upgrades = read_file(3)?;
        let faction_derivations = read_file(4)?;
        let movement_rules = read_file(5)?;
        let placement_rules = read_file(6)?;
        let creep_rules = read_file(7)?;
        let statuses = read_file(8)?;
        let ability_effects = read_file(9)?;
        let match_rules = read_file(10)?;
        Self::build(&CatalogTexts {
            factions: &factions,
            units: &units,
            structures: &structures,
            upgrades: &upgrades,
            faction_derivations: &faction_derivations,
            movement_rules: &movement_rules,
            placement_rules: &placement_rules,
            creep_rules: &creep_rules,
            match_rules: &match_rules,
            statuses: &statuses,
            ability_effects: &ability_effects,
        })
        .map_err(|(file, source)| CatalogLoadError::Invalid {
            path: directory.join(file),
            source,
        })
    }

    /// Builds the catalogs from the texts of the eleven files, with every step and check of
    /// [`Self::load_from_directory`]; for catalogs embedded in a binary, such as the golden
    /// replay's on `wasm32-wasip1`.
    ///
    /// # Errors
    /// [`CatalogLoadError::Invalid`] whose `path` is the bare name of the first invalid file.
    pub fn from_texts(texts: &CatalogTexts<'_>) -> Result<Self, CatalogLoadError> {
        Self::build(texts).map_err(|(file, source)| CatalogLoadError::Invalid {
            path: PathBuf::from(file),
            source,
        })
    }

    /// The steps of the module docs on `texts`.
    fn build(texts: &CatalogTexts<'_>) -> Result<Self, FileFault> {
        let mut factions = FactionCatalog::from_ron_str(texts.factions).map_err(at(FILES[0]))?;
        let (rows, derived) = load_rows(&mut factions, texts)?;
        let mut units = UnitCatalog::from_units_file(&factions, rows.units)
            .map_err(at_row(FILES[1], &derived, None))?;
        let unit_slugs: BTreeSet<String> = units.archetypes().map(|a| a.slug.clone()).collect();
        units
            .load_structures_file(rows.structures)
            .map_err(at_row(FILES[2], &derived, None))?;
        units.validate_production_references().map_err(at_row(
            FILES[2],
            &derived,
            Some(&unit_slugs),
        ))?;
        let upgrades = UpgradeCatalog::from_file(&factions, rows.upgrades).map_err(at(FILES[3]))?;
        units
            .validate_upgrade_references(&upgrades)
            .map_err(at(FILES[3]))?;
        let mut catalogs = Self { units, upgrades };
        let rules = MovementRules::from_ron_str(texts.movement_rules).map_err(at(FILES[5]))?;
        catalogs.units.set_movement_rules(rules);
        let placement =
            PlacementRules::from_ron_str(texts.placement_rules).map_err(at(FILES[6]))?;
        catalogs.units.set_placement_rules(placement);
        let creep = CreepRules::from_ron_str(texts.creep_rules).map_err(at(FILES[7]))?;
        catalogs.units.set_creep_rules(creep).map_err(at_row(
            FILES[2],
            &derived,
            Some(&unit_slugs),
        ))?;
        let match_rules = MatchRules::from_ron_str(texts.match_rules).map_err(at(FILES[10]))?;
        catalogs.units.set_match_rules(match_rules);
        load_spells(texts, &mut catalogs.units)?;
        catalogs
            .units
            .validate_weapon_hit_effects(&catalogs.upgrades)
            .map_err(at(FILES[3]))?;
        Ok(catalogs)
    }
}

/// The raw rows of the three row files, derived rows appended.
struct Rows {
    /// `units.ron`'s rows.
    units: super::CatalogFile,
    /// `structures.ron`'s rows.
    structures: super::StructureCatalogFile,
    /// `upgrades.ron`'s rows.
    upgrades: crate::upgrades::UpgradeCatalogFile,
}

/// Parses the three row files and applies `faction_derivations.ron` to their raw rows, marking
/// each derived faction in `factions` ([`FactionCatalog::is_derived`]). Returns the rows and the slugs of every derived unit and structure, for attributing a later failure
/// of a derived row to the derivation file.
fn load_rows(
    factions: &mut FactionCatalog,
    texts: &CatalogTexts<'_>,
) -> Result<(Rows, BTreeSet<String>), FileFault> {
    let mut units = parse_units_file(texts.units).map_err(at(FILES[1]))?;
    let mut structures = parse_structures_file(texts.structures).map_err(at(FILES[2]))?;
    let mut upgrades = UpgradeCatalog::parse_file(texts.upgrades).map_err(at(FILES[3]))?;
    let derivations = derivation::parse(texts.faction_derivations).map_err(at(FILES[4]))?;
    derivation::apply(
        &derivations,
        factions,
        &mut RawRows {
            units: &mut units.units,
            structures: &mut structures.structures,
            upgrades: &mut upgrades.upgrades,
        },
    )
    .map_err(|error| (FILES[4], SimCoreError::from(error)))?;
    for (faction, from) in derivations.faction_pairs() {
        let resolve = |slug| factions.resolve_faction("faction_derivations", slug);
        let (faction, from) = (resolve(faction), resolve(from));
        let (faction, from) = (faction.map_err(at(FILES[4]))?, from.map_err(at(FILES[4]))?);
        factions.mark_derived(faction, from);
    }
    let rows = Rows {
        units,
        structures,
        upgrades,
    };
    Ok((rows, derivations.derived_slugs()))
}

/// Attributes a failure to `file`.
fn at(file: &'static str) -> impl Fn(SimCoreError) -> FileFault {
    move |source| (file, source)
}

/// Attributes a failure naming a row to the file that holds the row: the derivation file for a
/// derived row, `units.ron` for a row of `unit_slugs` when given, and `file` otherwise.
fn at_row<'a>(
    file: &'static str,
    derived: &'a BTreeSet<String>,
    unit_slugs: Option<&'a BTreeSet<String>>,
) -> impl Fn(SimCoreError) -> FileFault + 'a {
    move |source| {
        let row = match &source {
            SimCoreError::CatalogInvalidValue { definition, .. } => Some(definition),
            _ => None,
        };
        let file = match row {
            Some(row) if derived.contains(row) => FILES[4],
            Some(row) if unit_slugs.is_some_and(|units| units.contains(row)) => FILES[1],
            _ => file,
        };
        (file, source)
    }
}

/// Loads the spell tables and checks the abilities naming them. A failure names
/// `statuses.ron` when it lies in a status alone, `units.ron` when an ability is at fault, and
/// `ability_effects.ron` otherwise.
fn load_spells(texts: &CatalogTexts<'_>, units: &mut UnitCatalog) -> Result<(), FileFault> {
    let statuses = SpellCatalog::parse_statuses(texts.statuses).map_err(at(FILES[8]))?;
    let effects = SpellCatalog::parse_effects(texts.ability_effects).map_err(at(FILES[9]))?;
    let spells = SpellCatalog::from_defs(statuses, effects).map_err(|error| {
        let file = if error.is_status_only() {
            FILES[8]
        } else {
            FILES[9]
        };
        (file, error.into())
    })?;
    units.set_spell_catalog(spells).map_err(at(FILES[1]))
}

fn read(path: &Path) -> Result<String, CatalogLoadError> {
    std::fs::read_to_string(path).map_err(|source| CatalogLoadError::Io {
        path: path.to_owned(),
        source,
    })
}
