//! A faction derived from another in data loads at run time (plan
//! `2026-12-09-nocturne-coven-faction` T-D7, charter §3.3).
//!
//! # Responsibility
//! Proves through [`RuntimeCatalogs::load_from_directory`] that `faction_derivations.ron` is read
//! at run time: a temporary copy of the shipped catalog gains a new faction and a derivation of
//! a whole shipped faction under it, written by this test from the loaded rows, and the copy
//! loads with no rebuild; every derived row is its source under a new identity, with its
//! references pointing at its twins. Removing one entry fails the load naming the derivation
//! file and the unmapped source row.
//!
//! # How it fits
//! The unit tests of `catalog/derivation.rs` cover each rule on a synthetic catalog; this test
//! covers the loader hook, the file on disk and the shipped rows, which exercise every reference
//! kind a real faction has.
//!
//! # Invariants
//! - The shipped files are never modified; every edit happens on a temporary copy.
//! - No faction, unit or class is named in Rust: the source is the shipped faction with the most
//!   rows (the lowest faction ID among equals), and every slug is read from the data.

use sim_core::catalog::{CatalogLoadError, FactionDerivationError, RuntimeCatalogs};
use sim_core::{SimCoreError, UnitArchetype};
use sim_types::{AbilityEffectSpec, FactionId, ShapeKind, WeaponSpec};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

/// The slug prefix of every identity this test plants.
const TWIN: &str = "test_twin_";

/// A private copy of the shipped catalog directory, removed by [`Bundle::finish`].
struct Bundle {
    directory: PathBuf,
}

impl Bundle {
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let directory = std::env::temp_dir().join(format!(
            "space-scuffle-derivation-{}-{label}",
            std::process::id()
        ));
        if directory.exists() {
            std::fs::remove_dir_all(&directory)?;
        }
        std::fs::create_dir(&directory)?;
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        for entry in std::fs::read_dir(shipped)? {
            let entry = entry?;
            if entry.path().extension().is_some_and(|ext| ext == "ron") {
                std::fs::copy(entry.path(), directory.join(entry.file_name()))?;
            }
        }
        Ok(Self { directory })
    }

    fn read(&self, file: &str) -> Result<String, std::io::Error> {
        std::fs::read_to_string(self.directory.join(file))
    }

    fn write(&self, file: &str, text: &str) -> Result<(), std::io::Error> {
        std::fs::write(self.directory.join(file), text)
    }

    fn load(&self) -> Result<RuntimeCatalogs, CatalogLoadError> {
        RuntimeCatalogs::load_from_directory(&self.directory)
    }

    fn finish(self) -> Result<(), std::io::Error> {
        std::fs::remove_dir_all(self.directory)
    }
}

/// `list`'s closing `]` replaced by `entry` and the `]`: `entry` appended to the RON list
/// `name: [ ... ]` that opens first in `text`.
fn append_to_list(text: &str, name: &str, entry: &str) -> Result<String, String> {
    let open = text
        .find(&format!("{name}: ["))
        .ok_or_else(|| format!("no list {name}"))?;
    let mut depth = 0_i32;
    let mut quoted = false;
    for (offset, character) in text[open..].char_indices() {
        match character {
            '"' => quoted = !quoted,
            '[' | '(' | '{' if !quoted => depth += 1,
            ']' | ')' | '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    let close = open + offset;
                    return Ok(format!("{}{entry},\n{}", &text[..close], &text[close..]));
                }
            }
            _ => {}
        }
    }
    Err(format!("unbalanced list {name}"))
}

/// The shipped faction with the most unit and structure rows, the lowest ID among equals.
fn richest_faction(catalogs: &RuntimeCatalogs) -> Result<FactionId, String> {
    let mut counts: BTreeMap<FactionId, usize> = BTreeMap::new();
    for archetype in catalogs.units.archetypes() {
        *counts.entry(archetype.faction).or_default() += 1;
    }
    let most = counts.values().copied().max().ok_or("no rows")?;
    counts
        .into_iter()
        .find(|(_, count)| *count == most)
        .map(|(faction, _)| faction)
        .ok_or_else(|| "no faction".to_owned())
}

/// Every weapon display name of `archetype`: its weapons, its modes' overrides and its siege
/// toggles' weapons.
fn weapon_names(archetype: &UnitArchetype) -> BTreeSet<String> {
    let mut weapons: Vec<&WeaponSpec> = [
        &archetype.weapon,
        &archetype.ground_weapon,
        &archetype.air_weapon,
    ]
    .into_iter()
    .flatten()
    .collect();
    for mode in &archetype.modes {
        for weapon in [&mode.ground_weapon_override, &mode.air_weapon_override] {
            if let Some(Some(weapon)) = weapon {
                weapons.push(weapon);
            }
        }
    }
    for ability in &archetype.abilities {
        if let AbilityEffectSpec::SiegeModeToggle { sieged_weapon, .. } = &ability.effect {
            weapons.push(sieged_weapon);
        }
    }
    weapons
        .into_iter()
        .map(|weapon| weapon.name.clone())
        .collect()
}

/// A RON map literal of `pairs`, keys quoted when `quote_keys`.
fn ron_map<'a>(
    pairs: impl Iterator<Item = (&'a str, String)>,
    quote_keys: bool,
) -> Result<String, std::fmt::Error> {
    let mut text = String::from("{");
    for (key, value) in pairs {
        if quote_keys {
            write!(text, "{key:?}: {value:?}, ")?;
        } else {
            write!(text, "{key}: {value:?}, ")?;
        }
    }
    text.push('}');
    Ok(text)
}

/// The twin faction, its classes, and the derivation of `source` under it.
struct Plan {
    /// The new `factions.ron`.
    factions: String,
    /// The derivation entry, a RON value of the `derivations` list.
    derivation: String,
    /// The first unit entry's text, which [`unmapped_row_fails_naming_the_file_and_row`]
    /// removes, and its source slug.
    first_unit: (String, String),
}

/// `factions_text` with the twin faction and a twin of each class of `source` added, and the
/// derivation's weapon and armour class maps as RON map bodies.
fn twin_factions(
    factions_text: &str,
    shipped: &RuntimeCatalogs,
    source: FactionId,
) -> Result<(String, (String, String)), Box<dyn Error>> {
    let factions = shipped.units.factions();
    let next_faction = factions
        .factions()
        .map(|f| f.faction_id.0)
        .max()
        .ok_or("a faction")?
        + 1;
    let mut text = append_to_list(
        factions_text,
        "factions",
        &format!(
            "(faction_id: {next_faction}, slug: \"{TWIN}faction\", display_name: \"Twin\", \
             accent_srgb: (1, 2, 3), lore: \"Exists only in this test's catalog.\")"
        ),
    )?;
    let mut class_maps = (String::new(), String::new());
    let mut next = factions
        .weapon_classes()
        .map(|c| c.class_id.0)
        .max()
        .ok_or("a class")?;
    for class in factions.weapon_classes().filter(|c| c.faction == source) {
        next += 1;
        let entry = format!(
            "(class_id: {next}, slug: \"{TWIN}{}\", faction: \"{TWIN}faction\", display_name: \"Twin\")",
            class.slug
        );
        text = append_to_list(&text, "weapon_classes", &entry)?;
        write!(class_maps.0, "{:?}: \"{TWIN}{}\", ", class.slug, class.slug)?;
    }
    let mut next = factions
        .armor_classes()
        .map(|c| c.class_id.0)
        .max()
        .ok_or("a class")?;
    for class in factions.armor_classes().filter(|c| c.faction == source) {
        next += 1;
        let entry = format!(
            "(class_id: {next}, slug: \"{TWIN}{}\", faction: \"{TWIN}faction\", display_name: \"Twin\")",
            class.slug
        );
        text = append_to_list(&text, "armor_classes", &entry)?;
        write!(class_maps.1, "{:?}: \"{TWIN}{}\", ", class.slug, class.slug)?;
    }
    Ok((text, class_maps))
}

/// Writes the twin of the richest shipped faction, reading every identity from the data.
fn plan(bundle: &Bundle, shipped: &RuntimeCatalogs) -> Result<Plan, Box<dyn Error>> {
    let factions = shipped.units.factions();
    let source = richest_faction(shipped)?;
    let source_slug = &factions.faction(source).ok_or("source faction")?.slug;
    let (text, class_maps) = twin_factions(&bundle.read("factions.ron")?, shipped, source)?;
    let units_text = bundle.read("units.ron")?;
    let (mut units, mut structures, mut upgrades) = (Vec::new(), Vec::new(), Vec::new());
    let mut next_id = 400_u32;
    for archetype in shipped.units.archetypes().filter(|a| a.faction == source) {
        next_id += 1;
        let names = ron_map(
            weapon_names(archetype)
                .iter()
                .map(|name| (name.as_str(), format!("Twin {name}"))),
            true,
        )?;
        let in_units = units_text.contains(&format!("slug: \"{}\"", archetype.slug));
        let prompts = archetype
            .veo_prompts
            .keys()
            .map(|state| (state.as_str(), format!("twin {state}")));
        let slug = &archetype.slug;
        if in_units {
            units.push((
                slug.clone(),
                format!(
                    "(from: {slug:?}, slug: \"{TWIN}{slug}\", unit_type_id: {next_id}, \
                 display_name: \"Twin {slug}\", lore: \"twin\", sc2_analogue: \"twin\", \
                 weapon_names: {names}, veo_prompts: {})",
                    ron_map(prompts, false)?
                ),
            ));
        } else {
            structures.push(format!(
                "(from: {slug:?}, slug: \"{TWIN}{slug}\", structure_type_id: {next_id}, \
                 display_name: \"Twin {slug}\", lore_description: \"twin\", \
                 sc2_inspiration: \"twin\", weapon_names: {names}, veo_prompts: {})",
                ron_map(prompts, true)?
            ));
        }
    }
    let mut next_upgrade = 5000_u32;
    for upgrade in shipped.upgrades.upgrades().filter(|u| u.faction == source) {
        next_upgrade += 1;
        upgrades.push(format!(
            "(from: {:?}, slug: \"{TWIN}{}\", upgrade_id: {next_upgrade}, display_name: \"Twin\")",
            upgrade.slug, upgrade.slug
        ));
    }
    let first_unit = units.first().cloned().ok_or("the source has a unit")?;
    let derivation = format!(
        "(faction: \"{TWIN}faction\", from: {source_slug:?}, weapon_classes: {{{}}}, \
         armor_classes: {{{}}}, units: [{}], structures: [{}], upgrades: [{}])",
        class_maps.0,
        class_maps.1,
        units
            .iter()
            .map(|(_, entry)| entry.as_str())
            .collect::<Vec<_>>()
            .join(",\n"),
        structures.join(",\n"),
        upgrades.join(",\n"),
    );
    Ok(Plan {
        factions: text,
        derivation,
        first_unit: (first_unit.1, first_unit.0),
    })
}

/// A whole shipped faction derived on disk loads with no rebuild, each row its source's twin.
#[test]
fn a_faction_derived_on_disk_loads_at_run_time() -> TestResult {
    let bundle = Bundle::new("twin")?;
    let shipped = bundle.load()?;
    let plan = plan(&bundle, &shipped)?;
    bundle.write("factions.ron", &plan.factions)?;
    let derivations = append_to_list(
        &bundle.read("faction_derivations.ron")?,
        "derivations",
        &plan.derivation,
    )?;
    bundle.write("faction_derivations.ron", &derivations)?;
    let loaded = bundle.load()?;
    let source = richest_faction(&shipped)?;
    let twin = loaded
        .units
        .factions()
        .faction_by_slug(&format!("{TWIN}faction"))
        .ok_or("twin faction")?
        .faction_id;
    let mut twins = 0;
    for original in shipped.units.archetypes().filter(|a| a.faction == source) {
        let derived = loaded
            .units
            .get_by_slug(&format!("{TWIN}{}", original.slug))
            .ok_or_else(|| format!("no twin of {}", original.slug))?;
        twins += 1;
        assert_eq!(derived.faction, twin);
        assert_eq!(derived.display_name, format!("Twin {}", original.slug));
        assert_eq!(
            (
                derived.max_hp,
                derived.mineral_cost,
                derived.gas_cost,
                derived.build_time_ticks
            ),
            (
                original.max_hp,
                original.mineral_cost,
                original.gas_cost,
                original.build_time_ticks
            ),
            "{}",
            original.slug
        );
        assert_eq!(derived.abilities.len(), original.abilities.len());
        // P-10 of plan `2026-12-14-cast-facing`: each ability's facing arc is copied unchanged.
        let arcs = |arch: &UnitArchetype| -> Vec<_> {
            arch.abilities.iter().map(|a| a.facing_arc_deg).collect()
        };
        assert_eq!(
            arcs(derived),
            arcs(original),
            "{} facing arcs",
            original.slug
        );
        assert_eq!(derived.modes.len(), original.modes.len());
        for (field, references, originals) in [
            (
                "requires_structures",
                &derived.requires_structures,
                &original.requires_structures,
            ),
            (
                "trains_units",
                &derived.trains_units,
                &original.trains_units,
            ),
            (
                "researches_upgrades",
                &derived.researches_upgrades,
                &original.researches_upgrades,
            ),
        ] {
            let expected: Vec<String> = originals.iter().map(|s| format!("{TWIN}{s}")).collect();
            assert_eq!(references, &expected, "{} {field}", original.slug);
        }
        for name in weapon_names(derived) {
            assert!(name.starts_with("Twin "), "{} shows {name}", derived.slug);
        }
        if matches!(original.shape, ShapeKind::BuildingDome { .. }) {
            assert!(matches!(derived.shape, ShapeKind::BuildingDome { .. }));
        }
    }
    assert!(twins > 0);
    let twin_upgrades = loaded
        .upgrades
        .upgrades()
        .filter(|u| u.faction == twin)
        .count();
    let source_upgrades = shipped
        .upgrades
        .upgrades()
        .filter(|u| u.faction == source)
        .count();
    assert_eq!(twin_upgrades, source_upgrades);
    for original in shipped.units.archetypes() {
        let kept = loaded.units.get(original.unit_type_id)?;
        assert_eq!(kept.slug, original.slug, "an authored row moved");
    }
    bundle.finish()?;
    Ok(())
}

/// Removing one entry fails the load, naming the derivation file and the unmapped source row.
#[test]
fn an_unmapped_row_fails_naming_the_file_and_row() -> TestResult {
    let bundle = Bundle::new("unmapped")?;
    let shipped = bundle.load()?;
    let plan = plan(&bundle, &shipped)?;
    bundle.write("factions.ron", &plan.factions)?;
    let without_first = plan
        .derivation
        .replacen(&format!("{},\n", plan.first_unit.0), "", 1);
    assert_ne!(
        without_first, plan.derivation,
        "the first entry was removed"
    );
    let derivations = append_to_list(
        &bundle.read("faction_derivations.ron")?,
        "derivations",
        &without_first,
    )?;
    bundle.write("faction_derivations.ron", &derivations)?;
    match bundle.load() {
        Err(CatalogLoadError::Invalid { path, source }) => {
            assert_eq!(path, bundle.directory.join("faction_derivations.ron"));
            let SimCoreError::FactionDerivation(error) = source else {
                return Err(format!("expected a derivation error, got {source}").into());
            };
            assert!(
                matches!(&*error, FactionDerivationError::UnmappedSourceRow { slug, .. }
                    if *slug == plan.first_unit.1),
                "{error}"
            );
        }
        other => return Err(format!("expected an invalid derivation file, got {other:?}").into()),
    }
    bundle.finish()?;
    Ok(())
}

/// P-7 (plan `2026-12-16-per-faction-creep` D-2): every shipped faction that spreads creep
/// resolves a creep look; a derived faction that names its own look resolves it, not its
/// source's; with that look removed from a temporary copy of `factions.ron` it resolves its
/// source's; and with a look written back it resolves that one. No faction or look is named in
/// Rust: all are read from the data.
#[test]
fn a_derived_faction_inherits_its_sources_creep_look_unless_it_names_its_own() -> TestResult {
    let bundle = Bundle::new("creep-look")?;
    let shipped = bundle.load()?;
    let factions = shipped.units.factions();
    let spreading: BTreeSet<FactionId> = shipped
        .units
        .archetypes()
        .filter(|a| {
            a.capabilities.creep_source.is_some() || a.capabilities.creep_generation.is_some()
        })
        .map(|a| a.faction)
        .collect();
    assert!(!spreading.is_empty(), "the shipped data spreads creep");
    for &faction in &spreading {
        assert!(
            factions.creep_look(faction).is_some(),
            "faction {faction:?} spreads creep and resolves no look"
        );
    }
    let derived = factions
        .factions()
        .find(|f| f.derived_from.is_some())
        .ok_or("the shipped data has no derived faction")?;
    let source = derived.derived_from.ok_or("derived")?;
    let source_look = factions.creep_look(source);
    assert!(source_look.is_some(), "the source resolves a look");
    let text = bundle.read("factions.ron")?;
    // Half one: strip the faction's own look, if the shipped data names one, so it inherits.
    let inheriting = match derived.creep_look.as_deref() {
        Some(own) => {
            assert_eq!(
                factions.creep_look(derived.faction_id),
                Some(own),
                "{} resolves its own look, not its source's",
                derived.slug
            );
            let written = format!("creep_look: Some({own:?}),");
            assert_eq!(text.matches(&written).count(), 1, "{written} once");
            text.replacen(&written, "", 1)
        }
        None => text.clone(),
    };
    bundle.write("factions.ron", &inheriting)?;
    let stripped = bundle.load()?;
    let stripped_factions = stripped.units.factions();
    let stripped_def = stripped_factions
        .factions()
        .find(|f| f.faction_id == derived.faction_id)
        .ok_or("the derived faction survives the edit")?;
    assert!(stripped_def.creep_look.is_none(), "no look of its own");
    assert_eq!(
        stripped_factions.creep_look(derived.faction_id),
        source_look,
        "{} inherits its source's look",
        derived.slug
    );
    // Half two: name a look of its own; it wins over the inherited one.
    let anchor = format!("slug: \"{}\",", derived.slug);
    assert_eq!(inheriting.matches(&anchor).count(), 1, "{anchor} once");
    let own = format!("{TWIN}look");
    bundle.write(
        "factions.ron",
        &inheriting.replacen(&anchor, &format!("{anchor} creep_look: Some({own:?}),"), 1),
    )?;
    let loaded = bundle.load()?;
    assert_eq!(
        loaded.units.factions().creep_look(derived.faction_id),
        Some(own.as_str()),
        "its own look overrides the inherited one"
    );
    assert_eq!(
        loaded.units.factions().creep_look(source),
        source_look,
        "the source keeps its look"
    );
    bundle.finish()?;
    Ok(())
}
