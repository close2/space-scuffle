//! Faction derivation: whole factions whose rows are another faction's rows under new identities.
//!
//! # Responsibility
//! Reads `assets/catalog/faction_derivations.ron` and appends, for every derivation it lists,
//! one *derived* raw row per unit, structure and upgrade of the source faction (plan
//! `2026-12-09-nocturne-coven-faction` D-1 to D-4). A derived row is its source row with:
//! - its identity replaced: slug, type ID, faction, display name, lore and analogue text;
//! - its presentation optionally replaced: silhouette, effect looks, showcase place and the
//!   video prompts;
//! - every weapon display name translated through the entry's `weapon_names`;
//! - every reference to a row or class of the source faction replaced by its target twin.
//!
//! Every number, capability and citation is the source's, so a mechanical fix to a source row
//! reaches its derived twin by construction, and the derivation file cannot express a
//! mechanical difference: its entry types have no field for one.
//!
//! # How it fits
//! [`super::RuntimeCatalogs`] parses `units.ron`, `structures.ron` and `upgrades.ron` into their
//! raw rows, calls [`apply`], and only then resolves and validates the rows as it always has.
//! Derived rows therefore pass exactly the checks an authored row passes; this module adds no
//! second validator, only the checks of the derivation file itself ([`FactionDerivationError`]).
//!
//! # Teaching point: an exhaustive, typed visitor
//! A reference is found by the [`References`] walk each raw row type implements. Every
//! implementation destructures its type **without `..`**:
//!
//! ```text
//! let Self { slug: _, requires_structures, trains_units, weapon, /* … every field … */ } = self;
//! ```
//!
//! so a field added to any raw type later fails to compile here until its author decides
//! whether it holds a reference. A text substitution on RON values could not give that
//! guarantee. The same walk serves three visitors: the remapper, the leftover check that makes
//! a remapping bug loud ([`FactionDerivationError::UnresolvedReference`]), and the tests' census.
//!
//! # Invariants
//! - The map of a derivation is total: every source row has exactly one entry, so a new source
//!   row fails the load until its twin is named ([`FactionDerivationError::UnmappedSourceRow`]).
//! - Derived rows sort after every authored row of their file by ID order of appending, and
//!   authored rows are untouched, so a catalog with an empty derivation list equals one without
//!   the mechanism.
//! - A reference to a row or class of any faction other than the source is kept unchanged.
//! - Keys (ability, mode, autocast, effect-tree, status, creep-source, power-network and
//!   shared-hold names) are inherited, never patched: code and other files match them. A derived
//!   carrier therefore opens on its source's hold; holds are per player, so the two factions'
//!   exits never share cargo.

use super::DeathSpawnSpecDef;
use super::{
    ArchetypeEffects, CapabilitiesDef, FactionCatalog, HangarSpecDef, ImpactSpawnDef,
    StructureArchetypeDef, TransportSpecDef, UnitArchetypeDef, UnitModeSpecDef, WeaponSpecDef,
};
use crate::error::{SimCoreError, SimResult};
use crate::upgrades::{UpgradeDefFile, UpgradeEffectDef, UpgradeId};
use serde::Deserialize;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityUsage, AnimState, AutocastSource, AutocastSpec,
    CreepGenerationSpec, MergeSpec, MorphSpec, PlaceStructureSpec, RallySlotSpec, RallySpec,
    SilhouetteClass, UnitTypeId, WeaponClassId, WeaponSpec,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

/// The only `format_version` this loader reads.
const FORMAT_VERSION: u32 = 1;

/// A fault of `faction_derivations.ron`, or a derived row that would break an invariant of the
/// derivation (plan `2026-12-09-nocturne-coven-faction` D-3). Surfaced through
/// [`SimCoreError::FactionDerivation`] and, from the loader, as a
/// [`super::CatalogLoadError::Invalid`] naming `faction_derivations.ron`.
///
/// No variant reports a field the remapping forgot, because that cannot compile: every walk of
/// a raw row destructures it without `..`, so a row type that gains a field no longer matches
/// the walk's pattern until the field's author classifies it as a reference or not (plan T-D8):
///
/// ```compile_fail
/// struct Row {
///     slug: String,
///     requires_structures: Vec<String>,
///     added_later: Vec<String>,
/// }
/// fn walk(row: &mut Row) {
///     // error[E0027]: pattern does not mention field `added_later`
///     let Row { slug: _, requires_structures } = row;
///     requires_structures.clear();
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FactionDerivationError {
    /// The file's `format_version` is not one this loader reads.
    #[error("faction_derivations.ron has format_version {found}; this loader reads {expected}")]
    FormatVersion {
        /// The version the file states.
        found: u32,
        /// The version this loader reads.
        expected: u32,
    },
    /// A derivation's source or target faction is not declared in `factions.ron`.
    #[error("faction derivation names unknown faction '{faction}'")]
    UnknownFaction {
        /// The undeclared faction slug.
        faction: String,
    },
    /// A derivation derives a faction from itself.
    #[error("faction '{faction}' cannot be derived from itself")]
    DerivedFromItself {
        /// The faction slug.
        faction: String,
    },
    /// A faction is the target of two derivations.
    #[error("faction '{faction}' is derived twice")]
    DerivedTwice {
        /// The faction slug.
        faction: String,
    },
    /// A derivation's source is itself derived; one level keeps the model obvious.
    #[error("faction '{faction}' is derived, so it cannot be the source of another derivation")]
    SourceIsDerived {
        /// The derived faction named as a source.
        faction: String,
    },
    /// The target faction already has authored rows, which a derivation would mix with its own.
    #[error("faction '{faction}' is derived but also has the authored row '{slug}'")]
    TargetHasAuthoredRows {
        /// The derived faction.
        faction: String,
        /// One of its authored rows.
        slug: String,
    },
    /// A unit, structure or upgrade of the source faction has no entry: the map is total, so
    /// a new source row needs its twin in the same change.
    #[error("row '{slug}' of source faction '{source_faction}' has no derivation entry")]
    UnmappedSourceRow {
        /// The source faction.
        source_faction: String,
        /// The unmapped source row.
        slug: String,
    },
    /// An entry's `from` names no row of that kind in the source faction.
    #[error("derivation entry '{slug}' derives from '{from}', which is no {kind} of the source")]
    UnknownSourceRow {
        /// The entry's target slug.
        slug: String,
        /// The named source row.
        from: String,
        /// `unit`, `structure` or `upgrade`.
        kind: &'static str,
    },
    /// Two entries derive from the same source row.
    #[error("source row '{from}' is derived twice")]
    SourceMappedTwice {
        /// The source row.
        from: String,
    },
    /// A target slug is used twice, or by an existing row (compared ASCII-insensitively).
    #[error("derived slug '{slug}' is already used")]
    DuplicateTargetSlug {
        /// The slug.
        slug: String,
    },
    /// A target ID is used twice, or by an existing row of its ID space.
    #[error("derived {kind} ID {id} is already used")]
    DuplicateTargetId {
        /// `unit or structure` or `upgrade`.
        kind: &'static str,
        /// The ID.
        id: u32,
    },
    /// A weapon or armour class of the source faction has no target class.
    #[error("class '{class}' of the source faction has no target class")]
    UnmappedClass {
        /// The source class slug.
        class: String,
    },
    /// A class of the class maps is not declared for the faction its side requires: a key for
    /// the source, a value for the target.
    #[error("class '{class}' is not a class of faction '{faction}'")]
    ClassOfWrongFaction {
        /// The class slug.
        class: String,
        /// The faction it must belong to.
        faction: String,
    },
    /// A `weapon_names` key names no weapon of the source row.
    #[error("derived row '{row}' translates '{text}', which is no weapon name of its source")]
    UnknownDisplayText {
        /// The derived row.
        row: String,
        /// The unknown source text.
        text: String,
    },
    /// A weapon name of the source row has no translation, so the derived row would show the
    /// source's word.
    #[error("derived row '{row}' has no translation of the weapon name '{text}'")]
    UntranslatedDisplayText {
        /// The derived row.
        row: String,
        /// The untranslated source text.
        text: String,
    },
    /// The derived row's prompts do not cover exactly the animation states the source's cover.
    #[error("derived row '{row}' must give a video prompt for exactly its source's states")]
    PromptStatesDiffer {
        /// The derived row.
        row: String,
    },
    /// A reference to a source-faction row or class survived remapping. An internal invariant
    /// check: it makes a bug in a walk loud instead of silently mixing factions.
    #[error("derived row '{row}' still names source '{slug}' in {field}")]
    UnresolvedReference {
        /// The derived row.
        row: String,
        /// The field path.
        field: &'static str,
        /// The surviving source slug or ID.
        slug: String,
    },
}

impl From<FactionDerivationError> for SimCoreError {
    fn from(error: FactionDerivationError) -> Self {
        Self::FactionDerivation(Box::new(error))
    }
}

/// The authored shape of `faction_derivations.ron`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FactionDerivationsFile {
    /// Must equal [`FORMAT_VERSION`].
    format_version: u32,
    /// The derivations; empty for none.
    derivations: Vec<DerivationDef>,
}

/// One derived faction: its source and the total maps of its classes and rows.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DerivationDef {
    /// The derived (target) faction's slug, declared in `factions.ron`.
    faction: String,
    /// The source faction's slug.
    from: String,
    /// Source weapon class slug → target weapon class slug; total over the source's classes.
    weapon_classes: BTreeMap<String, String>,
    /// Source armour class slug → target armour class slug; total over the source's classes.
    armor_classes: BTreeMap<String, String>,
    /// One entry per unit of the source faction.
    units: Vec<DerivedUnitDef>,
    /// One entry per structure of the source faction.
    structures: Vec<DerivedStructureDef>,
    /// One entry per upgrade of the source faction.
    upgrades: Vec<DerivedUpgradeDef>,
}

/// The identity and presentation of one derived unit; everything else is its source's.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DerivedUnitDef {
    /// The source unit's slug.
    from: String,
    /// The derived unit's slug.
    slug: String,
    /// The derived unit's ID, in the shared unit and structure ID space.
    unit_type_id: u16,
    /// Display name.
    display_name: String,
    /// Lore line.
    lore: String,
    /// The `StarCraft` II analogue, in the derived faction's words.
    sc2_analogue: String,
    /// Silhouette class; `None` keeps the source's.
    #[serde(default)]
    silhouette: Option<SilhouetteClass>,
    /// Source weapon name → derived weapon name; total over the source's weapon names.
    #[serde(default)]
    weapon_names: BTreeMap<String, String>,
    /// Effect looks; `None` keeps the source's.
    #[serde(default)]
    effects: Option<ArchetypeEffects>,
    /// Whether the unit is a showcase hero; omitted, `false` (a derived row is not in the
    /// showcase unless it says so).
    #[serde(default)]
    showcase_hero: bool,
    /// Showcase order; omitted, none.
    #[serde(default)]
    showcase_order: Option<u8>,
    /// Video prompts, for exactly the states the source has prompts for.
    veo_prompts: BTreeMap<AnimState, String>,
}

/// The identity and presentation of one derived structure; everything else is its source's.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DerivedStructureDef {
    /// The source structure's slug.
    from: String,
    /// The derived structure's slug (also its internal `name`).
    slug: String,
    /// The derived structure's ID, in the shared unit and structure ID space.
    structure_type_id: u32,
    /// Display name.
    display_name: String,
    /// Lore line.
    lore_description: String,
    /// The `StarCraft` II inspiration, in the derived faction's words.
    sc2_inspiration: String,
    /// Source weapon name → derived weapon name; total over the source's weapon names.
    #[serde(default)]
    weapon_names: BTreeMap<String, String>,
    /// Effect looks; `None` keeps the source's.
    #[serde(default)]
    effects: Option<ArchetypeEffects>,
    /// Whether the structure is a showcase hero; omitted, `false`.
    #[serde(default)]
    showcase_hero: bool,
    /// Showcase order; omitted, none.
    #[serde(default)]
    showcase_order: Option<u8>,
    /// Video prompts, for exactly the states the source has prompts for.
    veo_prompts: BTreeMap<String, String>,
}

/// The identity of one derived upgrade; everything else is its source's.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DerivedUpgradeDef {
    /// The source upgrade's slug.
    from: String,
    /// The derived upgrade's slug (also its internal `name`); upgrade slugs are global.
    slug: String,
    /// The derived upgrade's ID.
    upgrade_id: UpgradeId,
    /// Display name.
    display_name: String,
}

/// Parses the text of a `faction_derivations.ron`.
///
/// # Errors
/// [`SimCoreError::RonDeserializationError`] for malformed RON or an unknown field, and
/// [`FactionDerivationError::FormatVersion`] for a version this loader does not read.
pub(crate) fn parse(ron_data: &str) -> SimResult<FactionDerivationsFile> {
    let file: FactionDerivationsFile = ron::from_str(ron_data)
        .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))?;
    if file.format_version != FORMAT_VERSION {
        return Err(FactionDerivationError::FormatVersion {
            found: file.format_version,
            expected: FORMAT_VERSION,
        }
        .into());
    }
    Ok(file)
}

impl FactionDerivationsFile {
    /// Each derivation's target and source faction slugs, in file order.
    pub(crate) fn faction_pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.derivations
            .iter()
            .map(|d| (d.faction.as_str(), d.from.as_str()))
    }

    /// The slugs of every row this file derives, for attributing a later validation failure of a
    /// derived row to this file.
    pub(crate) fn derived_slugs(&self) -> BTreeSet<String> {
        self.derivations
            .iter()
            .flat_map(|d| {
                let units = d.units.iter().map(|u| u.slug.clone());
                let structures = d.structures.iter().map(|s| s.slug.clone());
                units.chain(structures)
            })
            .collect()
    }
}

/// The raw rows of the three row files, parsed and unresolved, that [`apply`] extends.
pub(crate) struct RawRows<'a> {
    /// The rows of `units.ron`.
    pub(crate) units: &'a mut Vec<UnitArchetypeDef>,
    /// The rows of `structures.ron`.
    pub(crate) structures: &'a mut Vec<StructureArchetypeDef>,
    /// The rows of `upgrades.ron`.
    pub(crate) upgrades: &'a mut Vec<UpgradeDefFile>,
}

/// Appends every derived row of `file` to `rows`, units, structures and upgrades each in
/// ascending ID order after the authored rows. Authored rows are not changed.
///
/// # Errors
/// The first [`FactionDerivationError`] of the file, in derivation order; `rows` may then hold
/// the rows of earlier derivations, and the caller discards them with the failed load.
pub(crate) fn apply(
    file: &FactionDerivationsFile,
    factions: &FactionCatalog,
    rows: &mut RawRows<'_>,
) -> Result<(), FactionDerivationError> {
    check_faction_graph(file, factions)?;
    for derivation in &file.derivations {
        let map = DerivationMap::build(derivation, factions, rows)?;
        let mut units = derive_units(derivation, &map, rows.units)?;
        let mut structures = derive_structures(derivation, &map, rows.structures)?;
        let mut upgrades = derive_upgrades(derivation, &map, rows.upgrades)?;
        units.sort_by_key(|row| row.unit_type_id);
        structures.sort_by_key(|row| row.structure_type_id);
        upgrades.sort_by_key(|row| row.upgrade_id);
        rows.units.extend(units);
        rows.structures.extend(structures);
        rows.upgrades.extend(upgrades);
    }
    Ok(())
}

/// Checks that every named faction exists, no faction derives from itself or twice, and no
/// source is itself derived.
fn check_faction_graph(
    file: &FactionDerivationsFile,
    factions: &FactionCatalog,
) -> Result<(), FactionDerivationError> {
    let mut targets = BTreeSet::new();
    for derivation in &file.derivations {
        for faction in [&derivation.faction, &derivation.from] {
            if factions.faction_by_slug(faction).is_none() {
                return Err(FactionDerivationError::UnknownFaction {
                    faction: faction.clone(),
                });
            }
        }
        if derivation.faction == derivation.from {
            return Err(FactionDerivationError::DerivedFromItself {
                faction: derivation.faction.clone(),
            });
        }
        if !targets.insert(derivation.faction.as_str()) {
            return Err(FactionDerivationError::DerivedTwice {
                faction: derivation.faction.clone(),
            });
        }
    }
    if let Some(derivation) = file
        .derivations
        .iter()
        .find(|d| targets.contains(d.from.as_str()))
    {
        return Err(FactionDerivationError::SourceIsDerived {
            faction: derivation.from.clone(),
        });
    }
    Ok(())
}

/// The total maps of one derivation: source slug, ID and class to target.
#[derive(Debug)]
pub(crate) struct DerivationMap {
    /// The source faction's slug.
    source: String,
    /// The target faction's slug, the image of [`Self::source`] where a row names a faction.
    target: String,
    /// Source unit or structure slug → target slug.
    archetypes: BTreeMap<String, String>,
    /// Source unit or structure ID → target ID.
    archetype_ids: BTreeMap<UnitTypeId, UnitTypeId>,
    /// Source upgrade slug → target slug.
    upgrades: BTreeMap<String, String>,
    /// Source weapon class slug → target slug.
    weapon_classes: BTreeMap<String, String>,
    /// Source weapon class ID → target ID.
    weapon_class_ids: BTreeMap<WeaponClassId, WeaponClassId>,
    /// Source armour class slug → target slug.
    armor_classes: BTreeMap<String, String>,
}

impl DerivationMap {
    /// Builds and checks the maps of `derivation` against the source rows in `rows`.
    fn build(
        derivation: &DerivationDef,
        factions: &FactionCatalog,
        rows: &RawRows<'_>,
    ) -> Result<Self, FactionDerivationError> {
        check_target_has_no_rows(derivation, rows)?;
        let mut used = UsedIdentities::of(rows);
        let mut archetypes = BTreeMap::new();
        let mut archetype_ids = BTreeMap::new();
        let source_units = rows.units.iter().filter(|r| r.faction == derivation.from);
        let unit_entries = derivation.units.iter().map(|e| {
            let id = u32::from(e.unit_type_id);
            (e.from.as_str(), e.slug.as_str(), id)
        });
        let unit_ids = map_rows(
            (&derivation.from, "unit"),
            source_units.map(|r| (r.slug.as_str(), u32::from(r.unit_type_id))),
            unit_entries,
            (&mut used, &mut archetypes),
        )?;
        let source_structures = rows
            .structures
            .iter()
            .filter(|r| r.faction == derivation.from);
        let structure_entries = derivation
            .structures
            .iter()
            .map(|e| (e.from.as_str(), e.slug.as_str(), e.structure_type_id));
        let structure_ids = map_rows(
            (&derivation.from, "structure"),
            source_structures.map(|r| (r.slug.as_str(), r.structure_type_id)),
            structure_entries,
            (&mut used, &mut archetypes),
        )?;
        for (source, target) in unit_ids.into_iter().chain(structure_ids) {
            archetype_ids.insert(archetype_id(source), archetype_id(target));
        }
        let mut upgrades = BTreeMap::new();
        used.switch_to_upgrades(rows);
        let source_upgrades = rows
            .upgrades
            .iter()
            .filter(|r| r.faction == derivation.from);
        let upgrade_entries = derivation
            .upgrades
            .iter()
            .map(|e| (e.from.as_str(), e.slug.as_str(), e.upgrade_id));
        map_rows(
            (&derivation.from, "upgrade"),
            source_upgrades.map(|r| (r.slug.as_str(), r.upgrade_id)),
            upgrade_entries,
            (&mut used, &mut upgrades),
        )?;
        let classes = ClassMaps::build(derivation, factions)?;
        Ok(Self {
            source: derivation.from.clone(),
            target: derivation.faction.clone(),
            archetypes,
            archetype_ids,
            upgrades,
            weapon_classes: classes.weapon,
            weapon_class_ids: classes.weapon_ids,
            armor_classes: classes.armor,
        })
    }

    /// The source rows' slugs and the source classes, each of which must not survive in a
    /// derived row.
    fn is_source_slug(&self, slug: &str) -> bool {
        self.archetypes.contains_key(slug)
            || self.upgrades.contains_key(slug)
            || self.weapon_classes.contains_key(slug)
            || self.armor_classes.contains_key(slug)
    }
}

/// Converts a checked ID of the shared unit and structure space to a [`UnitTypeId`]. Unit IDs
/// are `u16` and structure IDs are `u32` in their files; the resolved catalog stores both as
/// `u16`, and a structure ID above `u16::MAX` is refused later by the structure's own
/// validation, so the saturated value only has to differ from every valid ID.
fn archetype_id(id: u32) -> UnitTypeId {
    UnitTypeId(u16::try_from(id).unwrap_or(u16::MAX))
}

/// Refuses a derivation whose target faction already has authored rows.
fn check_target_has_no_rows(
    derivation: &DerivationDef,
    rows: &RawRows<'_>,
) -> Result<(), FactionDerivationError> {
    let authored = rows
        .units
        .iter()
        .filter(|r| r.faction == derivation.faction)
        .map(|r| &r.slug)
        .chain(
            rows.structures
                .iter()
                .filter(|r| r.faction == derivation.faction)
                .map(|r| &r.slug),
        )
        .chain(
            rows.upgrades
                .iter()
                .filter(|r| r.faction == derivation.faction)
                .map(|r| &r.slug),
        )
        .next();
    authored.map_or(Ok(()), |slug| {
        Err(FactionDerivationError::TargetHasAuthoredRows {
            faction: derivation.faction.clone(),
            slug: slug.clone(),
        })
    })
}

/// The slugs (ASCII-lowercased) and IDs already taken in the ID space being mapped.
struct UsedIdentities {
    /// Taken slugs, lowercased.
    slugs: BTreeSet<String>,
    /// Taken IDs.
    ids: BTreeSet<u32>,
    /// The ID space's name for errors.
    kind: &'static str,
}

impl UsedIdentities {
    /// The identities of every unit and structure row.
    fn of(rows: &RawRows<'_>) -> Self {
        let slugs = rows
            .units
            .iter()
            .map(|r| r.slug.to_ascii_lowercase())
            .chain(rows.structures.iter().map(|r| r.slug.to_ascii_lowercase()))
            .collect();
        let ids = rows
            .units
            .iter()
            .map(|r| u32::from(r.unit_type_id))
            .chain(rows.structures.iter().map(|r| r.structure_type_id))
            .collect();
        Self {
            slugs,
            ids,
            kind: "unit or structure",
        }
    }

    /// Switches to the upgrade ID and slug space.
    fn switch_to_upgrades(&mut self, rows: &RawRows<'_>) {
        self.slugs = rows
            .upgrades
            .iter()
            .map(|r| r.slug.to_ascii_lowercase())
            .collect();
        self.ids = rows.upgrades.iter().map(|r| r.upgrade_id).collect();
        self.kind = "upgrade";
    }

    /// Claims a target slug and ID.
    fn claim(&mut self, slug: &str, id: u32) -> Result<(), FactionDerivationError> {
        if !self.slugs.insert(slug.to_ascii_lowercase()) {
            return Err(FactionDerivationError::DuplicateTargetSlug {
                slug: slug.to_owned(),
            });
        }
        if !self.ids.insert(id) {
            return Err(FactionDerivationError::DuplicateTargetId {
                kind: self.kind,
                id,
            });
        }
        Ok(())
    }
}

/// Maps the source rows of one kind (`(slug, id)`) through the entries (`(from, slug, id)`),
/// checking that the map is total and injective and that every target is new. Inserts each
/// `source slug → target slug` into `slugs` and returns the `(source id, target id)` pairs.
fn map_rows<'a>(
    (source_faction, kind): (&str, &'static str),
    sources: impl Iterator<Item = (&'a str, u32)>,
    entries: impl Iterator<Item = (&'a str, &'a str, u32)>,
    (used, slugs): (&mut UsedIdentities, &mut BTreeMap<String, String>),
) -> Result<Vec<(u32, u32)>, FactionDerivationError> {
    let sources: BTreeMap<&str, u32> = sources.collect();
    let mut ids = Vec::new();
    let mut mapped = BTreeSet::new();
    for (from, slug, id) in entries {
        let Some(&source_id) = sources.get(from) else {
            return Err(FactionDerivationError::UnknownSourceRow {
                slug: slug.to_owned(),
                from: from.to_owned(),
                kind,
            });
        };
        if !mapped.insert(from) {
            return Err(FactionDerivationError::SourceMappedTwice {
                from: from.to_owned(),
            });
        }
        used.claim(slug, id)?;
        slugs.insert(from.to_owned(), slug.to_owned());
        ids.push((source_id, id));
    }
    if let Some(unmapped) = sources.keys().find(|slug| !mapped.contains(*slug)) {
        return Err(FactionDerivationError::UnmappedSourceRow {
            source_faction: source_faction.to_owned(),
            slug: (*unmapped).to_owned(),
        });
    }
    Ok(ids)
}

/// The checked class maps of one derivation.
struct ClassMaps {
    /// Weapon class slugs.
    weapon: BTreeMap<String, String>,
    /// Weapon class IDs.
    weapon_ids: BTreeMap<WeaponClassId, WeaponClassId>,
    /// Armour class slugs.
    armor: BTreeMap<String, String>,
}

impl ClassMaps {
    /// Checks that each key is a class of the source, each value a class of the target, and
    /// every class of the source is mapped.
    fn build(
        derivation: &DerivationDef,
        factions: &FactionCatalog,
    ) -> Result<Self, FactionDerivationError> {
        let faction_of = |slug: &str| {
            factions
                .faction_by_slug(slug)
                .map(|faction| faction.faction_id)
        };
        let source = faction_of(&derivation.from);
        let target = faction_of(&derivation.faction);
        let wrong = |class: &str, faction: &str| FactionDerivationError::ClassOfWrongFaction {
            class: class.to_owned(),
            faction: faction.to_owned(),
        };
        let mut weapon_ids = BTreeMap::new();
        for (from, to) in &derivation.weapon_classes {
            let from_class = factions
                .weapon_class_by_slug(from)
                .filter(|c| Some(c.faction) == source)
                .ok_or_else(|| wrong(from, &derivation.from))?;
            let to_class = factions
                .weapon_class_by_slug(to)
                .filter(|c| Some(c.faction) == target)
                .ok_or_else(|| wrong(to, &derivation.faction))?;
            weapon_ids.insert(from_class.class_id, to_class.class_id);
        }
        for (from, to) in &derivation.armor_classes {
            let from_ok = factions
                .armor_class_by_slug(from)
                .is_some_and(|c| Some(c.faction) == source);
            if !from_ok {
                return Err(wrong(from, &derivation.from));
            }
            let to_ok = factions
                .armor_class_by_slug(to)
                .is_some_and(|c| Some(c.faction) == target);
            if !to_ok {
                return Err(wrong(to, &derivation.faction));
            }
        }
        let unmapped_weapon = factions
            .weapon_classes()
            .filter(|c| Some(c.faction) == source)
            .map(|c| &c.slug)
            .find(|slug| !derivation.weapon_classes.contains_key(*slug));
        let unmapped_armor = factions
            .armor_classes()
            .filter(|c| Some(c.faction) == source)
            .map(|c| &c.slug)
            .find(|slug| !derivation.armor_classes.contains_key(*slug));
        if let Some(class) = unmapped_weapon.or(unmapped_armor) {
            return Err(FactionDerivationError::UnmappedClass {
                class: class.clone(),
            });
        }
        Ok(Self {
            weapon: derivation.weapon_classes.clone(),
            weapon_ids,
            armor: derivation.armor_classes.clone(),
        })
    }
}

/// Derives the unit rows of `derivation`, in entry order.
fn derive_units(
    derivation: &DerivationDef,
    map: &DerivationMap,
    units: &[UnitArchetypeDef],
) -> Result<Vec<UnitArchetypeDef>, FactionDerivationError> {
    let mut derived = Vec::with_capacity(derivation.units.len());
    for entry in &derivation.units {
        let source = units
            .iter()
            .find(|row| row.slug == entry.from && row.faction == derivation.from)
            .ok_or_else(|| FactionDerivationError::UnknownSourceRow {
                slug: entry.slug.clone(),
                from: entry.from.clone(),
                kind: "unit",
            })?;
        if !entry.veo_prompts.keys().eq(source.veo_prompts.keys()) {
            return Err(FactionDerivationError::PromptStatesDiffer {
                row: entry.slug.clone(),
            });
        }
        let mut row = source.clone();
        remap_row(&mut row, map, (&entry.slug, &entry.weapon_names))?;
        row.slug.clone_from(&entry.slug);
        row.unit_type_id = entry.unit_type_id;
        row.faction.clone_from(&derivation.faction);
        row.display_name.clone_from(&entry.display_name);
        row.lore.clone_from(&entry.lore);
        row.sc2_analogue.clone_from(&entry.sc2_analogue);
        if let Some(silhouette) = entry.silhouette {
            row.silhouette = silhouette;
        }
        if let Some(effects) = &entry.effects {
            row.effects = effects.clone();
        }
        row.showcase_hero = entry.showcase_hero;
        row.showcase_order = entry.showcase_order;
        row.veo_prompts.clone_from(&entry.veo_prompts);
        derived.push(row);
    }
    Ok(derived)
}

/// Derives the structure rows of `derivation`, in entry order.
fn derive_structures(
    derivation: &DerivationDef,
    map: &DerivationMap,
    structures: &[StructureArchetypeDef],
) -> Result<Vec<StructureArchetypeDef>, FactionDerivationError> {
    let mut derived = Vec::with_capacity(derivation.structures.len());
    for entry in &derivation.structures {
        let source = structures
            .iter()
            .find(|row| row.slug == entry.from && row.faction == derivation.from)
            .ok_or_else(|| FactionDerivationError::UnknownSourceRow {
                slug: entry.slug.clone(),
                from: entry.from.clone(),
                kind: "structure",
            })?;
        if !entry.veo_prompts.keys().eq(source.veo_prompts.keys()) {
            return Err(FactionDerivationError::PromptStatesDiffer {
                row: entry.slug.clone(),
            });
        }
        let mut row = source.clone();
        remap_row(&mut row, map, (&entry.slug, &entry.weapon_names))?;
        row.slug.clone_from(&entry.slug);
        row.name.clone_from(&entry.slug);
        row.structure_type_id = entry.structure_type_id;
        row.faction.clone_from(&derivation.faction);
        row.display_name.clone_from(&entry.display_name);
        row.lore_description.clone_from(&entry.lore_description);
        row.sc2_inspiration = Some(entry.sc2_inspiration.clone());
        if let Some(effects) = &entry.effects {
            row.effects = effects.clone();
        }
        row.showcase_hero = entry.showcase_hero;
        row.showcase_order = entry.showcase_order;
        row.veo_prompts.clone_from(&entry.veo_prompts);
        derived.push(row);
    }
    Ok(derived)
}

/// Derives the upgrade rows of `derivation`, in entry order.
fn derive_upgrades(
    derivation: &DerivationDef,
    map: &DerivationMap,
    upgrades: &[UpgradeDefFile],
) -> Result<Vec<UpgradeDefFile>, FactionDerivationError> {
    let mut derived = Vec::with_capacity(derivation.upgrades.len());
    let no_names = BTreeMap::new();
    for entry in &derivation.upgrades {
        let source = upgrades
            .iter()
            .find(|row| row.slug == entry.from && row.faction == derivation.from)
            .ok_or_else(|| FactionDerivationError::UnknownSourceRow {
                slug: entry.slug.clone(),
                from: entry.from.clone(),
                kind: "upgrade",
            })?;
        let mut row = source.clone();
        remap_row(&mut row, map, (&entry.slug, &no_names))?;
        row.slug.clone_from(&entry.slug);
        row.name.clone_from(&entry.slug);
        row.upgrade_id = entry.upgrade_id;
        row.faction.clone_from(&derivation.faction);
        row.display_name.clone_from(&entry.display_name);
        derived.push(row);
    }
    Ok(derived)
}

/// Remaps every reference of `row` through `map` and translates its weapon names, then checks
/// that no source reference survived and every translation was used.
fn remap_row<R: References>(
    row: &mut R,
    map: &DerivationMap,
    (slug, weapon_names): (&str, &BTreeMap<String, String>),
) -> Result<(), FactionDerivationError> {
    let mut remapper = Remapper {
        map,
        row: slug,
        weapon_names,
        translated: BTreeSet::new(),
    };
    row.walk(&mut remapper)?;
    if let Some(unused) = weapon_names
        .keys()
        .find(|text| !remapper.translated.contains(text.as_str()))
    {
        return Err(FactionDerivationError::UnknownDisplayText {
            row: slug.to_owned(),
            text: unused.clone(),
        });
    }
    row.walk(&mut LeftoverCheck { map, row: slug })
}

/// What a [`References`] walk reports, one call per reference or display text.
///
/// `field` is the path of the field in the row, for error messages.
pub(crate) trait ReferenceVisitor {
    /// A unit or structure named by slug.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn archetype(&mut self, field: &'static str, slug: &mut String) -> VisitResult;
    /// A unit or structure named by resolved ID.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn archetype_id(&mut self, field: &'static str, id: &mut UnitTypeId) -> VisitResult;
    /// An upgrade named by slug.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn upgrade(&mut self, field: &'static str, slug: &mut String) -> VisitResult;
    /// A weapon class named by slug.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn weapon_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult;
    /// A weapon class named by resolved ID.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn weapon_class_id(&mut self, field: &'static str, id: &mut WeaponClassId) -> VisitResult;
    /// An armour class named by slug.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn armor_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult;
    /// A faction named by slug (an admission list, not the row's own identity).
    ///
    /// # Errors
    /// The visitor's refusal.
    fn faction(&mut self, field: &'static str, slug: &mut String) -> VisitResult;
    /// A weapon's display name.
    ///
    /// # Errors
    /// The visitor's refusal.
    fn weapon_name(&mut self, name: &mut String) -> VisitResult;
}

/// The result of one visit.
pub(crate) type VisitResult = Result<(), FactionDerivationError>;

/// A raw catalog type whose references a [`ReferenceVisitor`] can visit and replace.
///
/// Implementations destructure `self` without `..` (see the module docs), so that adding a
/// field to a raw type forces a decision about whether it holds a reference.
pub(crate) trait References {
    /// Visits every reference and display text of `self`, in field order.
    ///
    /// # Errors
    /// The first refusal of `visitor`.
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult;
}

impl<T: References> References for Option<T> {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        self.as_mut().map_or(Ok(()), |inner| inner.walk(visitor))
    }
}

impl<T: References> References for Vec<T> {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        self.iter_mut().try_for_each(|inner| inner.walk(visitor))
    }
}

impl<T: References> References for Box<T> {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        self.as_mut().walk(visitor)
    }
}

/// Visits every slug of `slugs` as `kind`.
fn each<V: ReferenceVisitor>(
    slugs: &mut [String],
    field: &'static str,
    visit: impl Fn(&mut V, &'static str, &mut String) -> VisitResult,
    visitor: &mut V,
) -> VisitResult {
    slugs
        .iter_mut()
        .try_for_each(|slug| visit(visitor, field, slug))
}

/// The visitor that replaces source references with their targets.
struct Remapper<'m> {
    /// The derivation's maps.
    map: &'m DerivationMap,
    /// The derived row, for errors.
    row: &'m str,
    /// The row's weapon name translations.
    weapon_names: &'m BTreeMap<String, String>,
    /// The source texts translated so far.
    translated: BTreeSet<String>,
}

/// Replaces `value` by its image under `map` when it has one.
fn replace(map: &BTreeMap<String, String>, value: &mut String) {
    if let Some(target) = map.get(value.as_str()) {
        value.clone_from(target);
    }
}

impl ReferenceVisitor for Remapper<'_> {
    fn archetype(&mut self, _: &'static str, slug: &mut String) -> VisitResult {
        replace(&self.map.archetypes, slug);
        Ok(())
    }

    fn archetype_id(&mut self, _: &'static str, id: &mut UnitTypeId) -> VisitResult {
        if let Some(target) = self.map.archetype_ids.get(id) {
            *id = *target;
        }
        Ok(())
    }

    fn upgrade(&mut self, _: &'static str, slug: &mut String) -> VisitResult {
        replace(&self.map.upgrades, slug);
        Ok(())
    }

    fn weapon_class(&mut self, _: &'static str, slug: &mut String) -> VisitResult {
        replace(&self.map.weapon_classes, slug);
        Ok(())
    }

    fn weapon_class_id(&mut self, _: &'static str, id: &mut WeaponClassId) -> VisitResult {
        if let Some(target) = self.map.weapon_class_ids.get(id) {
            *id = *target;
        }
        Ok(())
    }

    fn armor_class(&mut self, _: &'static str, slug: &mut String) -> VisitResult {
        replace(&self.map.armor_classes, slug);
        Ok(())
    }

    fn faction(&mut self, _: &'static str, slug: &mut String) -> VisitResult {
        if *slug == self.map.source {
            slug.clone_from(&self.map.target);
        }
        Ok(())
    }

    fn weapon_name(&mut self, name: &mut String) -> VisitResult {
        let Some(target) = self.weapon_names.get(name.as_str()) else {
            return Err(FactionDerivationError::UntranslatedDisplayText {
                row: self.row.to_owned(),
                text: name.clone(),
            });
        };
        self.translated.insert(name.clone());
        name.clone_from(target);
        Ok(())
    }
}

/// The visitor that refuses any source reference left after remapping.
struct LeftoverCheck<'m> {
    /// The derivation's maps.
    map: &'m DerivationMap,
    /// The derived row, for errors.
    row: &'m str,
}

impl LeftoverCheck<'_> {
    /// Refuses `value` when it names a source row or class.
    fn check(&self, field: &'static str, value: &str) -> VisitResult {
        if self.map.is_source_slug(value) {
            return Err(FactionDerivationError::UnresolvedReference {
                row: self.row.to_owned(),
                field,
                slug: value.to_owned(),
            });
        }
        Ok(())
    }
}

impl ReferenceVisitor for LeftoverCheck<'_> {
    fn archetype(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.check(field, slug)
    }

    fn archetype_id(&mut self, field: &'static str, id: &mut UnitTypeId) -> VisitResult {
        if self.map.archetype_ids.contains_key(id) {
            return self.check(field, &self.map.source);
        }
        Ok(())
    }

    fn upgrade(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.check(field, slug)
    }

    fn weapon_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.check(field, slug)
    }

    fn weapon_class_id(&mut self, field: &'static str, id: &mut WeaponClassId) -> VisitResult {
        if self.map.weapon_class_ids.contains_key(id) {
            return Err(FactionDerivationError::UnresolvedReference {
                row: self.row.to_owned(),
                field,
                slug: format!("weapon class {}", id.0),
            });
        }
        Ok(())
    }

    fn armor_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.check(field, slug)
    }

    fn faction(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        if *slug == self.map.source {
            return Err(FactionDerivationError::UnresolvedReference {
                row: self.row.to_owned(),
                field,
                slug: slug.clone(),
            });
        }
        Ok(())
    }

    fn weapon_name(&mut self, _: &mut String) -> VisitResult {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The walks. Every one destructures without `..`; a field bound to `_` holds no reference: it
// is a number, an enum, a flag, an identity the patch sets, or a key (see the module docs).
// ---------------------------------------------------------------------------------------------

impl References for UnitArchetypeDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            slug: _,
            unit_type_id: _,
            faction: _,
            display_name: _,
            lore: _,
            sc2_analogue: _,
            showcase_hero: _,
            showcase_order: _,
            shape: _,
            silhouette: _,
            mover_type: _,
            attributes: _,
            max_hp: _,
            max_shields: _,
            cargo_size: _,
            max_energy: _,
            start_energy: _,
            life_armor: _,
            shield_armor: _,
            hp_regen_per_tick: _,
            hp_regen_delay_ticks: _,
            shield_regen_per_tick: _,
            shield_regen_delay_ticks: _,
            energy_regen_per_tick: _,
            max_speed: _,
            acceleration: _,
            deceleration: _,
            turn_rate_deg_per_tick: _,
            turn_before_move: _,
            stationary_turn_rate_deg_per_tick: _,
            collision_radius: _,
            look_radius: _,
            terrain_radius: _,
            lateral_acceleration: _,
            separation_radius: _,
            push_priority: _,
            sight_radius: _,
            scan_range: _,
            attack_target_priority: _,
            always_a_threat: _,
            acquire_level: _,
            primary_weapon: _,
            acquire_tie_break: _,
            mineral_cost: _,
            gas_cost: _,
            supply_cost: _,
            supply_provided: _,
            build_time_ticks: _,
            ground_weapon,
            air_weapon,
            weapon,
            detection_radius: _,
            capabilities,
            abilities,
            veo_prompts: _,
            requires_structures,
            trains_units,
            researches_upgrades,
            armor_class,
            modes,
            effects: _,
            raised_body: _,
            default_stance_orders: _,
            // A collision class is a movement key shared by every faction.
            collision_class: _,
            selectable: _,
            order_targetable: _,
            creep_speed_multiplier: _,
            morph_only: _,
            merge_only: _,
            permanently_cloaked: _,
        } = self;
        ground_weapon.walk(visitor)?;
        air_weapon.walk(visitor)?;
        weapon.walk(visitor)?;
        capabilities.walk(visitor)?;
        abilities.walk(visitor)?;
        each(
            requires_structures,
            "requires_structures",
            V::archetype,
            visitor,
        )?;
        each(trains_units, "trains_units", V::archetype, visitor)?;
        each(
            researches_upgrades,
            "researches_upgrades",
            V::upgrade,
            visitor,
        )?;
        if let Some(class) = armor_class {
            visitor.armor_class("armor_class", class)?;
        }
        modes.walk(visitor)
    }
}

impl References for StructureArchetypeDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            structure_type_id: _,
            slug: _,
            name: _,
            faction: _,
            display_name: _,
            lore_description: _,
            sc2_inspiration: _,
            cargo_size: _,
            build_vital_start: _,
            cancelable: _,
            constructing_armor_bonus: _,
            completion_alert: _,
            armor_disabled_while_constructing: _,
            default_stance_orders: _,
            footprint: _,
            radius: _,
            footprint_shape: _,
            placement_excludes: _,
            placement_requires: _,
            mineral_cost: _,
            gas_cost: _,
            build_time_ticks: _,
            attributes: _,
            max_hp: _,
            max_shields: _,
            max_energy: _,
            start_energy: _,
            energy_regen_per_tick: _,
            hp_regen_per_tick: _,
            hp_regen_delay_ticks: _,
            shield_regen_per_tick: _,
            shield_regen_delay_ticks: _,
            life_armor: _,
            shield_armor: _,
            sight_radius: _,
            scan_range: _,
            attack_target_priority: _,
            supply_provided: _,
            is_resource_dropoff: _,
            auto_rally: _,
            is_gas_extractor: _,
            hides_harvesters: _,
            ignored_for_defeat: _,
            detection_radius: _,
            requires_structures,
            trains_units,
            rally,
            researches_upgrades,
            ground_weapon,
            air_weapon,
            abilities,
            modes,
            placed_by_ability: _,
            death_spawn,
            // A creep source names a rule of `creep_rules.ron`, shared by every creep faction.
            creep_source: _,
            off_creep_damage: _,
            morphs,
            autocasts,
            morph_only: _,
            // Power network names are keys shared by every row on the network.
            power_sources: _,
            power_user: _,
            extra_lines,
            warp_train,
            larva,
            transport,
            showcase_hero: _,
            showcase_order: _,
            veo_prompts: _,
            effects: _,
            raised_body: _,
        } = self;
        each(
            requires_structures,
            "requires_structures",
            V::archetype,
            visitor,
        )?;
        each(trains_units, "trains_units", V::archetype, visitor)?;
        rally.walk(visitor)?;
        each(
            researches_upgrades,
            "researches_upgrades",
            V::upgrade,
            visitor,
        )?;
        ground_weapon.walk(visitor)?;
        air_weapon.walk(visitor)?;
        abilities.walk(visitor)?;
        modes.walk(visitor)?;
        death_spawn.walk(visitor)?;
        morphs.walk(visitor)?;
        autocasts.walk(visitor)?;
        extra_lines.walk(visitor)?;
        warp_train.walk(visitor)?;
        larva.walk(visitor)?;
        transport.walk(visitor)
    }
}

impl References for UpgradeDefFile {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            upgrade_id: _,
            slug: _,
            name: _,
            display_name: _,
            faction: _,
            level: _,
            mineral_cost: _,
            gas_cost: _,
            research_ticks: _,
            researched_at,
            requires_structures,
            effects,
        } = self;
        visitor.archetype("researched_at", researched_at)?;
        each(
            requires_structures,
            "requires_structures",
            V::archetype,
            visitor,
        )?;
        effects.walk(visitor)
    }
}

impl References for UpgradeEffectDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        match self {
            Self::WeaponDamageLevel {
                weapon_class,
                level: _,
            } => visitor.weapon_class("effects.weapon_class", weapon_class),
            Self::ArmorLevel {
                armor_class,
                level: _,
            } => visitor.armor_class("effects.armor_class", armor_class),
            Self::ShieldLevel { level: _ } => Ok(()),
            Self::ModifyUnitStat {
                target_slug,
                max_hp_delta: _,
                move_speed_delta: _,
                sight_delta: _,
                weapon_range_delta: _,
                armor_delta: _,
                attack_cooldown_delta: _,
                bonus_damage_delta: _,
            }
            | Self::ModifyTransport {
                target_slug,
                cargo_space_delta: _,
                max_cargo_count_delta: _,
            }
            // The ability, hit effect and mode are keys of the target row, inherited by its twin.
            | Self::UnlockAbility {
                target_slug,
                ability_slug: _,
            }
            | Self::WeaponHitEffect {
                target_slug,
                effect: _,
            }
            | Self::ModifyModeTiming {
                target_slug,
                mode_name: _,
                cast_ticks_delta: _,
                leave_cast_ticks_delta: _,
                cast_random_delay_max_delta: _,
                leave_random_delay_max_delta: _,
                glide_from_ticks_delta: _,
                glide_until_ticks_delta: _,
                collide_ticks_delta: _,
                leave_collide_ticks_delta: _,
            }
            // A motion change's collision class is a class name shared by every faction.
            | Self::ModifyModeMotion {
                target_slug,
                mode_name: _,
                max_speed_delta: _,
                acceleration_delta: _,
                collision_class: _,
            }
            // The weapon's slot and mode and the ability's name are keys of the target row,
            // inherited by its twin (plan `2026-12-10-weapon-and-ability-range-upgrades` D-1).
            | Self::ModifyWeapon {
                target_slug,
                weapon: _,
                mode: _,
                range_delta: _,
                scan_range_delta: _,
                line_count_delta: _,
            }
            | Self::ModifyAbilityRange {
                target_slug,
                ability_name: _,
                cast_range_delta: _,
            } => visitor.archetype("effects.target_slug", target_slug),
            // A morph re-timing names its morph by source and target archetype (plan
            // `2026-12-15-hellbat-archon-battlecruiser` D-2, D-12): both derive.
            Self::ModifyMorphTiming {
                source_slug,
                into_slug,
                ticks_delta: _,
                random_delay_max_delta: _,
            } => {
                visitor.archetype("effects.source_slug", source_slug)?;
                visitor.archetype("effects.into_slug", into_slug)
            }
        }
    }
}

impl References for WeaponSpecDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            name,
            visual_kind: _,
            target_flags: _,
            acquire_excludes: _,
            min_range: _,
            max_range: _,
            range_slop: _,
            firing_arc_deg: _,
            acquire_arc_deg: _,
            has_turret: _,
            turret_turn_rate_deg_per_tick: _,
            turret_idle: _,
            allowed_movement: _,
            stops_without_deceleration: _,
            fires_outside_attack_order: _,
            fires_at_other_targets: _,
            locks_turret_while_firing: _,
            turret_tracks_any_enemy: _,
            base_damage: _,
            attribute_bonuses: _,
            attacks_count: _,
            first_strike_delay_ticks: _,
            strike_interval_ticks: _,
            uneven_strike_intervals_ticks: _,
            followup_max_distance: _,
            channeled: _,
            period_ticks: _,
            damage_point_ticks: _,
            backswing_ticks: _,
            random_delay_ticks: _,
            splash: _,
            projectile_speed: _,
            weapon_class,
            upgrade_bonus_per_level: _,
            bonus_upgrade_per_level: _,
            target_loss_behavior: _,
            max_projectile_lifetime_ticks: _,
            suicide_on_attack: _,
            structure_strike: _,
            melee: _,
            attack_visibility: _,
            missile_validation: _,
            launch_visibility: _,
            missile_movers: _,
            magazine_launch: _,
            impact_spawn,
            strafe: _,
            bounce: _,
        } = self;
        visitor.weapon_name(name)?;
        if let Some(class) = weapon_class {
            visitor.weapon_class("weapon.weapon_class", class)?;
        }
        impact_spawn.walk(visitor)
    }
}

impl References for WeaponSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            name,
            // Where the weapon sits on its archetype; the twin's sits in the same place.
            key: _,
            visual_kind: _,
            target_flags: _,
            acquire_excludes: _,
            min_range: _,
            max_range: _,
            range_slop: _,
            firing_arc: _,
            acquire_arc: _,
            has_turret: _,
            turret_turn_rate: _,
            turret_idle: _,
            allowed_movement: _,
            stops_without_deceleration: _,
            fires_outside_attack_order: _,
            fires_at_other_targets: _,
            locks_turret_while_firing: _,
            turret_tracks_any_enemy: _,
            base_damage: _,
            attribute_bonuses: _,
            attacks_count: _,
            first_strike_delay_ticks: _,
            strike_interval_ticks: _,
            uneven_strike_intervals: _,
            followup_max_distance: _,
            channeled: _,
            period_ticks: _,
            damage_point_ticks: _,
            backswing_ticks: _,
            random_delay_min: _,
            random_delay_max: _,
            splash: _,
            projectile_speed: _,
            weapon_class,
            upgrade_bonus_per_level: _,
            bonus_upgrade_per_level: _,
            target_loss_behavior: _,
            max_projectile_lifetime_ticks: _,
            suicide_on_attack: _,
            structure_strike: _,
            melee: _,
            attack_visibility: _,
            missile_validation: _,
            launch_visibility: _,
            missile_movers: _,
            magazine_launch: _,
            impact_spawn,
            strafe: _,
            bounce: _,
        } = self;
        visitor.weapon_name(name)?;
        if let Some(class) = weapon_class {
            visitor.weapon_class_id("weapon.weapon_class", class)?;
        }
        if let Some(spawn) = impact_spawn {
            visitor.archetype_id("weapon.impact_spawn.unit", &mut spawn.unit)?;
        }
        Ok(())
    }
}

impl References for ImpactSpawnDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            unit,
            per_strike: _,
            search_range: _,
            timed_life: _,
            order: _,
        } = self;
        visitor.archetype("weapon.impact_spawn.unit", unit)
    }
}

impl References for CapabilitiesDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            overclock: _,
            harvester: _,
            barrier: _,
            attack_dash: _,
            is_resource_dropoff: _,
            // A builder spec holds enums only, no catalog reference.
            builder: _,
            transport,
            abilities,
            modes,
            hangar,
            strike_magazine: _,
            death_spawn,
            creep_generation,
            morphs,
            merge,
            larva_body: _,
            morph_orders_only: _,
            autocasts,
            // Innate statuses are `statuses.ron` keys, shared by every faction and inherited.
            innate_statuses: _,
            // Numbers only: a step and a jump's motion name nothing.
            cliff_traversal: _,
            // A weapon slot and a flag name nothing.
            detonation: _,
        } = self;
        transport.walk(visitor)?;
        abilities.walk(visitor)?;
        modes.walk(visitor)?;
        hangar.walk(visitor)?;
        death_spawn.walk(visitor)?;
        creep_generation.walk(visitor)?;
        morphs.walk(visitor)?;
        if let Some(merge) = merge {
            merge.walk(visitor)?;
        }
        autocasts.walk(visitor)
    }
}

impl References for MergeSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            into,
            ticks: _,
            partners,
        } = self;
        visitor.archetype("merge.into", into)?;
        each(partners, "merge.partners", V::archetype, visitor)
    }
}

impl References for TransportSpecDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            cargo_space: _,
            max_cargo_count: _,
            max_cargo_size: _,
            load_range: _,
            max_unload_range: _,
            unload_period_ticks: _,
            cargo_death: _,
            smart_load: _,
            load_all_radius: _,
            passenger_types,
            passenger_factions,
            passenger_attributes: _,
            targeted_unload: _,
            garrison: _,
            hold: _,
            load_period_ticks: _,
            initial_unload_delay_ticks: _,
        } = self;
        each(
            passenger_types,
            "transport.passenger_types",
            V::archetype,
            visitor,
        )?;
        each(
            passenger_factions,
            "transport.passenger_factions",
            V::faction,
            visitor,
        )
    }
}

impl References for HangarSpecDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            member,
            max_count: _,
            start_count: _,
            build_ticks: _,
            queue_size: _,
            auto_build: _,
            auto_build_toggle: _,
            leash: _,
            on_death: _,
        } = self;
        visitor.archetype("hangar.member", member)
    }
}

impl References for DeathSpawnSpecDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            unit,
            count: _,
            delay_ticks: _,
            search_range: _,
            timed_life: _,
            disabled_while_constructing: _,
        } = self;
        visitor.archetype("death_spawn.unit", unit)
    }
}

impl References for UnitModeSpecDef {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            mode_name: _,
            cast_ticks: _,
            leave_cast_ticks: _,
            cast_random_delay_max_ticks: _,
            leave_random_delay_max_ticks: _,
            is_immobile: _,
            unpushable: _,
            is_cloaked: _,
            burrowed: _,
            collision_class: _,
            mover_type_override: _,
            sight_radius_override: _,
            ground_weapon_override,
            air_weapon_override,
            energy_cost_per_second: _,
            orders: _,
            // A zone's filter names statuses and attributes, keys shared by every faction.
            zone: _,
            locomotion: _,
            landing: _,
            scan_range_override: _,
            detection_radius_override: _,
            hp_regen_per_tick: _,
            // A stance's ability list names abilities of its own row, keys inherited by the twin.
            abilities: _,
            interruptible_enter: _,
            interruptible_leave: _,
            glides_to_rest: _,
            // Ticks of the twin's own channels, copied from its source row.
            collide_ticks: _,
            leave_collide_ticks: _,
            // A range and three filters name nothing.
            auto_leave: _,
            // A footprint class and a channel tick name nothing; the twin inherits both (plan
            // `2026-12-15-swarm-playable` D-12).
            footprint: _,
            footprint_ticks: _,
        } = self;
        ground_weapon_override.walk(visitor)?;
        air_weapon_override.walk(visitor)
    }
}

impl References for CreepGenerationSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            source: _,
            requires_any_structure,
        } = self;
        each(
            requires_any_structure,
            "creep_generation.requires_any_structure",
            V::archetype,
            visitor,
        )
    }
}

impl References for MorphSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            into,
            via,
            ticks: _,
            refund_percent: _,
            requires_structures,
            mobile_while_morphing: _,
            heal_on_finish: _,
            queue: _,
            cancel_kills: _,
            back_morph: _,
            requires_upgrades,
            hatch_range: _,
            hatch_crowd_range: _,
            disables_autocast_ticks: _,
            count: _,
            random_delay_max_ticks: _,
            to_selection: _,
        } = self;
        visitor.archetype("morphs.into", into)?;
        if let Some(via) = via {
            visitor.archetype("morphs.via", via)?;
        }
        each(
            requires_structures,
            "morphs.requires_structures",
            V::archetype,
            visitor,
        )?;
        each(
            requires_upgrades,
            "morphs.requires_upgrades",
            V::upgrade,
            visitor,
        )
    }
}

impl References for AutocastSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        // The autocast's name and toggle names are keys of the command card.
        let Self {
            source,
            name: _,
            on_at_creation: _,
            toggle: _,
        } = self;
        match source {
            AutocastSource::Morph(into) => visitor.archetype("autocasts.source", into),
            // A mode name is a key of the row itself, inherited by the twin.
            // An ability name is a key of the row itself too (plan `2026-12-16-heal-and-repair`
            // D-6).
            AutocastSource::AttackDash
            | AutocastSource::AcquireExcluded
            | AutocastSource::LeaveMode(_)
            | AutocastSource::Ability(_) => Ok(()),
        }
    }
}

impl References for AbilitySpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        // The ability's name and leave name are keys: an upgrade unlocks an ability by name and
        // the command card merges casts of one name across a selection.
        let Self {
            name: _,
            target_kind: _,
            energy_cost: _,
            cooldown_ticks: _,
            cast_range: _,
            effect,
            leave_name: _,
            cast_backswing_ticks: _,
            single_caster: _,
            target_filter: _,
            origin: _,
            usage,
            stops_without_deceleration: _,
            casts_while_moving: _,
            // The cast facing arc is a number of degrees, never a reference; the twin copies it.
            facing_arc_deg: _,
            transient: _,
            // A channel holds only a range slop and flags: numbers, never a reference.
            channel: _,
            // The prep, its slop, the finish hold and the flags are numbers (plan
            // `2026-12-15-hellbat-archon-battlecruiser` D-6 to D-8, D-12); the twin copies them.
            prep_ticks: _,
            range_slop: _,
            uninterruptible: _,
            silences_weapons: _,
            finish_ticks: _,
        } = self;
        let AbilityUsage {
            automatic: _,
            charges: _,
            start_cooldown_ticks: _,
            in_mode: _,
        } = usage;
        effect.walk(visitor)
    }
}

impl References for AbilityEffectSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        match self {
            Self::SiegeModeToggle {
                cast_ticks: _,
                sieged_weapon,
            } => sieged_weapon.walk(visitor),
            Self::PlaceStructure(PlaceStructureSpec {
                structure,
                site_excludes: _,
            }) => visitor.archetype("abilities.effect.structure", structure),
            // An effect tree, a mode and an after-effect are named by key.
            Self::Overclock(_)
            | Self::BlinkTeleport { .. }
            | Self::SwitchMode { .. }
            | Self::Effect(_)
            | Self::Detonate
            | Self::Salvage(_)
            // A healer holds numbers and sorts, never a reference (plan
            // `2026-12-16-heal-and-repair` D-1).
            | Self::Healer(_) => Ok(()),
        }
    }
}

impl References for RallySpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        let Self {
            max_waypoints: _,
            slots,
        } = self;
        slots.walk(visitor)
    }
}

impl References for RallySlotSpec {
    fn walk<V: ReferenceVisitor>(&mut self, visitor: &mut V) -> VisitResult {
        // The label is a generic button text, inherited.
        let Self {
            label: _,
            used_by: _,
            excludes,
            on_resources: _,
            smart_on_ground: _,
        } = self;
        each(excludes, "rally.slots.excludes", V::archetype, visitor)
    }
}
