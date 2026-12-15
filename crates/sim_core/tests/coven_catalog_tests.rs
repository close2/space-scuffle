//! The shipped derived faction is its source faction under new identities (plan
//! `2026-12-09-nocturne-coven-faction` T-C1, T-C2 and T-C4).
//!
//! # Responsibility
//! Loads the shipped catalog from `assets/catalog/` through
//! [`RuntimeCatalogs::load_from_directory`], the path the binaries use, and checks the one
//! derivation `faction_derivations.ron` ships:
//! - T-C1: the derived faction has 24 units, 18 structures and 30 upgrades with the ID blocks of
//!   the plan's D-5 (plus the Burrow research's twin, plan `2026-12-08-zerg-burrow`), and each
//!   derived row's mechanical projection equals its twin's;
//! - T-C2: no derived display text equals a display text of the source faction;
//! - T-C4: each derived identity publishes the same animation states as its twin;
//! - P-14 of plan `2026-12-15-swarm-playable` (larva half): a creep-bound larva's twin is
//!   creep-bound with the same reach.
//!
//! # How it fits
//! The unit tests of `catalog/derivation.rs` prove the derivation rules on a synthetic catalog and
//! `faction_derivation_tests.rs` proves the loader reads a derivation written on disk; this file
//! pins the data the game ships.
//!
//! # Invariants
//! - No faction, unit, structure or upgrade is named in Rust (charter §3.3): every slug and the
//!   twin map are read from `faction_derivations.ron`.
//! - The projection compares every field of a row except the identity and presentation fields
//!   the plan's D-4 lets a derivation set. References in the twin's row are mapped to the derived
//!   faction before the comparison, so a reference the derivation failed to remap shows up as a
//!   difference.

#[path = "support/twin_map.rs"]
mod support;

use sim_core::upgrades::UpgradeDef;
use sim_core::UnitArchetype;
use sim_types::{AbilityEffectSpec, FactionId, UnitTypeId, WeaponSpec};
use std::collections::BTreeSet;
use std::error::Error;
use std::ops::RangeInclusive;
use support::{faction_ids, first_difference, shipped, slug_row, Row, TwinMap};

type TestResult = Result<(), Box<dyn Error>>;

/// The plan's D-5 ID blocks of the derived faction: units, structures and upgrades.
const UNIT_IDS: RangeInclusive<u32> = 57..=80;
/// See [`UNIT_IDS`]. The derived structures take 148 to 165, and a source structure added later
/// gives its twin the next free ID after its own: 167, the Nydus Worm analogue's twin (plan
/// `2026-12-09-nydus-network` WP1; the Worm analogue itself is 166).
const STRUCTURE_IDS: [RangeInclusive<u32>; 2] = [148..=165, 167..=167];
/// See [`UNIT_IDS`].
const UPGRADE_IDS: RangeInclusive<u32> = 83..=111;
/// The twin of the Swarm's Burrow research (upgrade 112), which arrived after D-5's block and
/// takes the next free ID (plan `2026-12-08-zerg-burrow`, the Coven amendment; R-2).
const BURROW_TWIN_ID: u32 = 113;

/// `row` with the identity and presentation fields of the plan's D-4 cleared or, for the
/// presentation a derivation may override, set to `presentation`'s.
fn mechanical(row: &UnitArchetype, presentation: &UnitArchetype) -> UnitArchetype {
    let mut row = row.clone();
    row.unit_type_id = UnitTypeId(0);
    row.slug.clear();
    row.name.clear();
    row.faction = FactionId(0);
    row.display_name.clear();
    row.lore_description.clear();
    row.sc2_inspiration = None;
    row.showcase_hero = false;
    row.showcase_order = None;
    row.veo_prompts.clear();
    row.silhouette = presentation.silhouette;
    row.effects = presentation.effects.clone();
    row
}

/// `upgrade` with its identity cleared.
fn mechanical_upgrade(upgrade: &UpgradeDef) -> UpgradeDef {
    let mut upgrade = upgrade.clone();
    upgrade.upgrade_id = 0;
    upgrade.slug.clear();
    upgrade.name.clear();
    upgrade.display_name.clear();
    upgrade.faction = FactionId(0);
    upgrade
}

/// Every weapon of `archetype`: its weapons, its modes' overrides and its siege toggles'.
fn weapons(archetype: &UnitArchetype) -> Vec<&WeaponSpec> {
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
}

/// T-C1: the derived faction's rows, their counts and their ID blocks.
#[test]
fn the_derived_faction_has_the_planned_rows_and_ids() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let (derived, _) = faction_ids(&catalogs, &derivation)?;
    let ids = |rows: &[Row]| -> Result<Vec<u32>, String> {
        let mut ids = Vec::new();
        for row in rows {
            let archetype = slug_row(&catalogs, &row.slug)?;
            assert_eq!(archetype.faction, derived, "{}", row.slug);
            ids.push(u32::from(archetype.unit_type_id.0));
        }
        ids.sort_unstable();
        Ok(ids)
    };
    assert_eq!(ids(&derivation.units)?, UNIT_IDS.collect::<Vec<_>>());
    assert_eq!(
        ids(&derivation.structures)?,
        STRUCTURE_IDS.into_iter().flatten().collect::<Vec<_>>()
    );
    let mut upgrade_ids = Vec::new();
    for row in &derivation.upgrades {
        let upgrade = catalogs
            .upgrades
            .get_by_slug(&row.slug)
            .ok_or_else(|| format!("no upgrade {}", row.slug))?;
        assert_eq!(upgrade.faction, derived, "{}", row.slug);
        upgrade_ids.push(upgrade.upgrade_id);
    }
    upgrade_ids.sort_unstable();
    let expected_upgrades: Vec<u32> = UPGRADE_IDS.chain([BURROW_TWIN_ID]).collect();
    assert_eq!(upgrade_ids, expected_upgrades);
    let rows = catalogs
        .units
        .archetypes()
        .filter(|a| a.faction == derived)
        .count();
    let structures = STRUCTURE_IDS.into_iter().flatten().count();
    assert_eq!(rows, UNIT_IDS.count() + structures);
    let upgrades = catalogs
        .upgrades
        .upgrades()
        .filter(|u| u.faction == derived)
        .count();
    assert_eq!(upgrades, expected_upgrades.len());
    Ok(())
}

/// T-C1: each derived unit, structure and upgrade is mechanically its twin, with every reference
/// to the source faction pointing at the derived faction.
#[test]
fn each_derived_row_is_mechanically_its_twin() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let shared = TwinMap::new(&catalogs, &derivation)?;
    for row in derivation.units.iter().chain(&derivation.structures) {
        let source = slug_row(&catalogs, &row.from)?;
        let derived = slug_row(&catalogs, &row.slug)?;
        let expected = shared
            .for_row(row)
            .apply(&format!("{:?}", mechanical(source, derived)));
        let actual = format!("{:?}", mechanical(derived, derived));
        assert!(
            expected == actual,
            "{} differs from its twin {}:\n{}",
            row.slug,
            row.from,
            first_difference(&expected, &actual)
        );
    }
    for row in &derivation.upgrades {
        let upgrade = |slug: &str| {
            catalogs
                .upgrades
                .get_by_slug(slug)
                .ok_or_else(|| format!("no upgrade {slug}"))
        };
        let expected = shared.apply(&format!("{:?}", mechanical_upgrade(upgrade(&row.from)?)));
        let actual = format!("{:?}", mechanical_upgrade(upgrade(&row.slug)?));
        assert!(
            expected == actual,
            "{} differs from its twin {}:\n{}",
            row.slug,
            row.from,
            first_difference(&expected, &actual)
        );
    }
    Ok(())
}

/// T-C2: no derived display text (names, lore, weapon names, upgrade names) equals a display text
/// of the source faction.
#[test]
fn no_source_display_text_leaks_into_the_derived_faction() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let (derived, source) = faction_ids(&catalogs, &derivation)?;
    let texts = |faction: FactionId| -> BTreeSet<String> {
        let mut texts = BTreeSet::new();
        for archetype in catalogs.units.archetypes().filter(|a| a.faction == faction) {
            texts.insert(archetype.display_name.clone());
            texts.insert(archetype.lore_description.clone());
            texts.extend(weapons(archetype).into_iter().map(|w| w.name.clone()));
        }
        for upgrade in catalogs
            .upgrades
            .upgrades()
            .filter(|u| u.faction == faction)
        {
            texts.insert(upgrade.display_name.clone());
        }
        texts
    };
    let source_texts = texts(source);
    let derived_texts = texts(derived);
    let leaked: Vec<&String> = derived_texts.intersection(&source_texts).collect();
    assert!(leaked.is_empty(), "source display texts reused: {leaked:?}");
    assert!(
        !derived_texts.is_empty(),
        "the derived faction shows some text"
    );
    Ok(())
}

/// T-C4: each derived identity publishes the same animation states as its twin.
#[test]
fn each_derived_identity_publishes_its_twins_actions() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    for row in derivation.units.iter().chain(&derivation.structures) {
        let source = slug_row(&catalogs, &row.from)?;
        let derived = slug_row(&catalogs, &row.slug)?;
        assert_eq!(
            catalogs.units.publishable_actions(derived),
            catalogs.units.publishable_actions(source),
            "{}",
            row.slug
        );
    }
    Ok(())
}

/// P-14 of plan `2026-12-15-swarm-playable` (larva half, D-9, D-12): every larva body the source
/// faction ships that lives on creep has a derived twin that lives on creep too, with the same
/// reach, so the contact phase holds both to creep alike. At least one such row is shipped.
#[test]
fn each_derived_creep_bound_larva_keeps_its_twins_reach() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let mut creep_bound = 0;
    for row in &derivation.units {
        let source = slug_row(&catalogs, &row.from)?;
        let derived = slug_row(&catalogs, &row.slug)?;
        let Some(body) = source
            .capabilities
            .larva_body
            .filter(|body| body.requires_creep)
        else {
            continue;
        };
        let twin = derived
            .capabilities
            .larva_body
            .ok_or("the twin is a larva body")?;
        assert!(twin.requires_creep, "{} lives on creep", row.slug);
        assert_eq!(
            derived.collision_radius + twin.creep_radius_bonus,
            source.collision_radius + body.creep_radius_bonus,
            "{}: the same reach of creep",
            row.slug
        );
        creep_bound += 1;
    }
    assert!(
        creep_bound > 0,
        "the source faction ships a creep-bound larva"
    );
    Ok(())
}

/// P-14 of plan `2026-12-15-swarm-playable` (tumor half, D-8, D-12): every structure mode of
/// the source faction that changes its footprint has a twin mode, of the same name, on the derived
/// row, with the same footprint and footprint time. At least one such mode is shipped.
#[test]
fn each_derived_footprint_mode_keeps_its_twins_footprint() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let mut opened = 0;
    for row in &derivation.structures {
        let source = slug_row(&catalogs, &row.from)?;
        let derived = slug_row(&catalogs, &row.slug)?;
        for mode in source.modes.iter().filter(|mode| mode.footprint.is_some()) {
            let twin = derived
                .get_mode(&mode.mode_name)
                .ok_or("the twin has the mode")?;
            assert_eq!(
                (twin.footprint, twin.footprint_ticks),
                (mode.footprint, mode.footprint_ticks),
                "{}: the same footprint",
                row.slug
            );
            opened += 1;
        }
    }
    assert!(
        opened > 0,
        "the source faction ships a mode that opens its footprint"
    );
    Ok(())
}

/// P-12 of plan `2026-12-14-morph-sections`: every derived row carries its source row's
/// `Collide` ticks in both directions of every mode, and the derived faction's burrow rows
/// author some (the six Swarm burrow rows with a `Collide` section before `Stats` have twins).
#[test]
fn each_derived_mode_keeps_its_twins_collide_ticks() -> TestResult {
    let (catalogs, derivation) = shipped()?;
    let mut authored = 0;
    for row in derivation.units.iter().chain(&derivation.structures) {
        let source = slug_row(&catalogs, &row.from)?;
        let derived = slug_row(&catalogs, &row.slug)?;
        let ticks = |arch: &UnitArchetype| {
            arch.modes
                .iter()
                .map(|mode| {
                    (
                        mode.mode_name.clone(),
                        mode.collide_ticks,
                        mode.leave_collide_ticks,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(ticks(derived), ticks(source), "{}", row.slug);
        authored += derived
            .modes
            .iter()
            .filter(|mode| mode.collide_ticks.is_some() || mode.leave_collide_ticks.is_some())
            .count();
    }
    assert_eq!(authored, 6, "the six burrow twins");
    Ok(())
}
