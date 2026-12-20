//! The shipped faction derivation, read from `assets/catalog/faction_derivations.ron`, and the
//! map that turns a source row's `Debug` text into its twin's (plan
//! `2026-12-09-nocturne-coven-faction` T-C1 and T-M1).
//!
//! # Responsibility
//! Gives the Coven tests one way to name the derived faction and its source without naming
//! either in Rust (charter §3.3): [`shipped`] loads the catalog the binaries load and the one
//! derivation the file ships, and [`TwinMap`] rewrites the identities of the source faction
//! (quoted slugs and weapon names, tagged unit, class and faction IDs) into the derived
//! faction's, in one pass so a replacement is never replaced again. Quoted effect-tree and
//! status keys are kept, since keys are inherited.
//!
//! # How it fits
//! `coven_catalog_tests.rs` compares each derived row with its rewritten twin;
//! `coven_mirror_tests.rs` compares a Coven match's state with the rewritten state of the same
//! Swarm match; `asset_baker`'s `published_actions_tests.rs` (T-C4) compares the states each
//! twin publishes. Each test file uses part of this module, so it allows `dead_code`.
//!
//! # Invariants
//! - IDs are rewritten only as `Debug` prints them compactly (`UnitTypeId(34)`); callers format
//!   with `{:?}`, never `{:#?}`, which splits a tagged ID over lines.
//! - Ordered collections keyed by a rewritten value keep their order only when the rewrite is
//!   monotonic; callers that compare such collections normalise them first.

#![allow(dead_code)]

use serde::Deserialize;
use sim_core::catalog::RuntimeCatalogs;
use sim_core::UnitArchetype;
use sim_types::FactionId;
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

/// The fields of `faction_derivations.ron` the tests read; the rest are ignored.
#[derive(Deserialize)]
pub struct DerivationsFile {
    pub derivations: Vec<Derivation>,
}

/// One derivation entry.
#[derive(Deserialize)]
pub struct Derivation {
    pub faction: String,
    pub from: String,
    pub weapon_classes: BTreeMap<String, String>,
    pub armor_classes: BTreeMap<String, String>,
    pub units: Vec<Row>,
    pub structures: Vec<Row>,
    pub upgrades: Vec<UpgradeRow>,
}

/// A derived unit or structure: its source slug, slug and weapon display names.
#[derive(Deserialize)]
pub struct Row {
    pub from: String,
    pub slug: String,
    #[serde(default)]
    pub weapon_names: BTreeMap<String, String>,
}

/// A derived upgrade: its source slug and slug.
#[derive(Deserialize)]
pub struct UpgradeRow {
    pub from: String,
    pub slug: String,
}

/// The shipped catalog directory, the one the binaries load.
pub fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

/// The shipped catalogs and the shipped file's only derivation.
pub fn shipped() -> Result<(RuntimeCatalogs, Derivation), Box<dyn Error>> {
    let directory = catalog_directory();
    let catalogs = RuntimeCatalogs::load_from_directory(&directory)?;
    let text = std::fs::read_to_string(directory.join("faction_derivations.ron"))?;
    let mut file: DerivationsFile = ron::from_str(&text)?;
    assert_eq!(file.derivations.len(), 1, "the plan ships one derivation");
    let derivation = file.derivations.pop().ok_or("one derivation")?;
    Ok((catalogs, derivation))
}

/// The derived and source factions' IDs.
pub fn faction_ids(
    catalogs: &RuntimeCatalogs,
    derivation: &Derivation,
) -> Result<(FactionId, FactionId), String> {
    let factions = catalogs.units.factions();
    let id = |slug: &str| {
        factions
            .faction_by_slug(slug)
            .map(|faction| faction.faction_id)
            .ok_or_else(|| format!("no faction {slug}"))
    };
    Ok((id(&derivation.faction)?, id(&derivation.from)?))
}

/// The row `slug` of `catalogs`.
pub fn slug_row<'a>(
    catalogs: &'a RuntimeCatalogs,
    slug: &str,
) -> Result<&'a UnitArchetype, String> {
    catalogs
        .units
        .get_by_slug(slug)
        .ok_or_else(|| format!("no row {slug}"))
}

/// What a source row's `Debug` text becomes in its twin: quoted strings and tagged IDs.
#[derive(Default, Clone)]
pub struct TwinMap {
    /// Quoted texts: source slugs to derived slugs, and weapon display names.
    pub strings: BTreeMap<String, String>,
    /// Tagged IDs as `Debug` prints them, such as `UnitTypeId(34)`.
    pub ids: BTreeMap<String, String>,
}

impl TwinMap {
    /// The map every row shares: row slugs, row IDs, class IDs and the faction ID.
    pub fn new(
        catalogs: &RuntimeCatalogs,
        derivation: &Derivation,
    ) -> Result<Self, Box<dyn Error>> {
        let mut map = Self::default();
        for row in derivation.units.iter().chain(&derivation.structures) {
            map.strings.insert(row.from.clone(), row.slug.clone());
            let source = slug_row(catalogs, &row.from)?.unit_type_id;
            let derived = slug_row(catalogs, &row.slug)?.unit_type_id;
            map.ids
                .insert(format!("{source:?}"), format!("{derived:?}"));
        }
        for row in &derivation.upgrades {
            map.strings.insert(row.from.clone(), row.slug.clone());
            let id = |slug: &str| {
                catalogs
                    .upgrades
                    .get_by_slug(slug)
                    .map(|upgrade| upgrade.upgrade_id)
                    .ok_or_else(|| format!("no upgrade {slug}"))
            };
            // An upgrade ID is a bare `u32`; `Debug` tags it only as a research job's item.
            map.ids.insert(
                format!("Research({})", id(&row.from)?),
                format!("Research({})", id(&row.slug)?),
            );
        }
        let factions = catalogs.units.factions();
        for (from, to) in &derivation.weapon_classes {
            let class = |slug: &str| {
                factions
                    .weapon_class_by_slug(slug)
                    .map(|class| format!("{:?}", class.class_id))
                    .ok_or_else(|| format!("no weapon class {slug}"))
            };
            map.ids.insert(class(from)?, class(to)?);
        }
        for (from, to) in &derivation.armor_classes {
            let class = |slug: &str| {
                factions
                    .armor_class_by_slug(slug)
                    .map(|class| format!("{:?}", class.class_id))
                    .ok_or_else(|| format!("no armour class {slug}"))
            };
            map.ids.insert(class(from)?, class(to)?);
        }
        let (derived, source) = faction_ids(catalogs, derivation)?;
        map.ids
            .insert(format!("{source:?}"), format!("{derived:?}"));
        Ok(map)
    }

    /// This map plus `row`'s weapon display names.
    pub fn for_row(&self, row: &Row) -> Self {
        let mut map = self.clone();
        map.strings.extend(
            row.weapon_names
                .iter()
                .map(|(from, to)| (from.clone(), to.clone())),
        );
        map
    }

    /// This map plus every row's weapon display names, for state that holds weapons of several
    /// rows (projectiles carry their weapon). Fails when two rows translate one source name
    /// differently, or a name is also a slug the map translates, which would make the union
    /// ambiguous.
    pub fn with_all_weapon_names(&self, derivation: &Derivation) -> Result<Self, String> {
        let mut map = self.clone();
        for row in derivation.units.iter().chain(&derivation.structures) {
            for (from, to) in &row.weapon_names {
                if let Some(other) = map.strings.insert(from.clone(), to.clone()) {
                    if &other != to {
                        return Err(format!("{from} is both {other} and {to}"));
                    }
                }
            }
        }
        Ok(map)
    }

    /// The derived twin of the source slug `slug`, or `slug` itself when it is not mapped.
    pub fn slug<'a>(&'a self, slug: &'a str) -> &'a str {
        self.strings.get(slug).map_or(slug, String::as_str)
    }

    /// `text` with every quoted string and tagged ID in the map replaced, in one pass.
    ///
    /// A quoted effect-tree or status key is kept even when it spells a source slug: keys are
    /// shared by every faction and inherited, never remapped (plan
    /// `2026-12-09-nocturne-coven-faction` D-4). The control spells' `neural_parasite` tree and
    /// status share their spelling with the source upgrade of that slug.
    pub fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut field = "";
        while let Some(character) = rest.chars().next() {
            if character == '"' {
                let end = closing_quote(rest);
                let inner = &rest[1..end];
                let key = out.ends_with(EFFECT_KEY_PREFIX) || field.ends_with(STATUS_FIELD_SUFFIX);
                match self.strings.get(inner).filter(|_| !key) {
                    Some(to) => {
                        out.push('"');
                        out.push_str(to);
                        out.push('"');
                    }
                    None => out.push_str(&rest[..=end]),
                }
                rest = &rest[end + 1..];
            } else if character.is_ascii_alphabetic() || character == '_' {
                let word = identifier_or_tag(rest);
                rest = &rest[word.len()..];
                if rest.starts_with(':') {
                    field = word;
                }
                out.push_str(self.ids.get(word).map_or(word, String::as_str));
            } else {
                out.push(character);
                rest = &rest[character.len_utf8()..];
            }
        }
        out
    }
}

/// What `Debug` prints right before an effect-tree key: `AbilityEffectSpec::Effect`'s tag.
const EFFECT_KEY_PREFIX: &str = "Effect(";

/// How the name of a field that lists status keys ends (`without_statuses`, `innate_statuses`).
const STATUS_FIELD_SUFFIX: &str = "statuses";

/// The identifier `text` starts with, extended by a following `(digits)` when there is one, so
/// a tagged ID such as `UnitTypeId(34)` is one token and `XUnitTypeId(1)` never matches it.
fn identifier_or_tag(text: &str) -> &str {
    let name = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    let after = &text[name..];
    let Some(digits) = after.strip_prefix('(') else {
        return &text[..name];
    };
    let count = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if count > 0 && digits[count..].starts_with(')') {
        &text[..=(name + 1 + count)]
    } else {
        &text[..name]
    }
}

/// The byte index of the quote closing the `Debug` string `text` opens.
fn closing_quote(text: &str) -> usize {
    let mut escaped = false;
    for (index, character) in text.char_indices().skip(1) {
        match character {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return index,
            _ => escaped = false,
        }
    }
    text.len() - 1
}

/// The neighbourhood of the first byte at which two `Debug` texts differ, for a readable failure.
pub fn first_difference(expected: &str, actual: &str) -> String {
    let at = expected
        .bytes()
        .zip(actual.bytes())
        .position(|(e, a)| e != a)
        .unwrap_or_else(|| expected.len().min(actual.len()));
    let window = |text: &str| -> String {
        let start = text.floor_char_boundary(at.saturating_sub(80));
        let end = text.ceil_char_boundary((at + 80).min(text.len()));
        text[start..end].to_owned()
    };
    format!(
        "expected …{}…\nfound    …{}…",
        window(expected),
        window(actual)
    )
}
