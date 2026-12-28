//! What the buttons of the command card do, in words: `assets/catalog/card_words.ron`.
//!
//! # Responsibility
//! Reads one authored sentence per ability, mode, shared command and research, and the names under
//! which a faction shows an ability it shares with another; fills the numbers of a sentence in from
//! the catalogs' own rows. Also holds what the panel says of a watchtower
//! and of a resource node ([`MapObjectWords`]).
//!
//! # How it fits
//! Read once at the start, as [`CardNames`](super::card_names::CardNames) is.
//! [`CommandCatalog::describe`](super::catalog::CommandCatalog::describe) copies the filled
//! sentences into the session's catalog, and the card's tooltip shows them under the price.
//!
//! # Invariants
//! - No identity is named here: the file's keys are names and slugs of the catalog.
//! - Numbers come from the rows the simulation uses, so a sentence cannot disagree with them.
//! - A sentence whose placeholder has no value is not shown half filled: it is empty, and the
//!   catalog's test over every button names it.
//! - A file that cannot be read ends the app with an error, as the card's short names do.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::{error, AppExit, EventWriter, Res, ResMut, Resource};
use serde::Deserialize;
use sim_core::catalog::{EffectNode, SpellCatalog};
use sim_core::upgrades::UpgradeDef;
use sim_core::{UnitArchetype, UnitCatalog};
use sim_types::enums::ShapeKind;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, Attribute, FactionId, HealedVital, ResourceKind, SimScalar,
    StructureRule, UpgradeEffect,
};

use crate::ResolvedAssetsRoot;

/// The file, beneath the assets root.
const CARD_WORDS_FILE: &str = "catalog/card_words.ron";

/// Simulation ticks in a second.
const TICKS_PER_SECOND: f32 = 25.0;

/// The authored sentences and names, with their placeholders unfilled.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardWords {
    /// Of abilities and autocasts, by catalog name.
    pub abilities: BTreeMap<String, String>,
    /// Of the two buttons of a mode, by mode name.
    pub modes: BTreeMap<String, ModeWords>,
    /// Of the commands that are no authored ability.
    pub commands: CommandWords,
    /// Of upgrades.
    pub upgrades: Vec<UpgradeWords>,
    /// Shown names by the ability's catalog name, by faction slug.
    pub names: BTreeMap<String, BTreeMap<String, String>>,
    /// What a left click on a thing of the map says about it.
    pub map_objects: MapObjectWords,
}

/// What a left click on each kind of thing of the map says about it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapObjectWords {
    /// Of a watchtower.
    pub watchtower: ObjectWords,
    /// Of a node of [`ResourceKind::Mineral`].
    pub mineral: ObjectWords,
    /// Of a node of [`ResourceKind::Gas`].
    pub gas: ObjectWords,
    /// How much a node in sight holds; `{amount}` stands for the number.
    pub left: String,
    /// How much a node out of sight held when it was last seen; `{amount}` stands for the number.
    pub last_seen: String,
    /// Of a node that was never in sight.
    pub unseen: String,
}

impl MapObjectWords {
    /// What a node of `kind` is called and good for.
    #[must_use]
    pub const fn node(&self, kind: ResourceKind) -> &ObjectWords {
        match kind {
            ResourceKind::Mineral => &self.mineral,
            ResourceKind::Gas => &self.gas,
        }
    }
}

/// What a thing of the map is called and does.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectWords {
    /// Its name.
    pub name: String,
    /// What it does, in one sentence.
    pub says: String,
}

/// The sentences of one mode.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeWords {
    /// Of the button that enters it.
    pub enter: String,
    /// Of the button that leaves it.
    pub leave: String,
}

/// The sentences of the commands that are no authored ability.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandWords {
    /// The attack move of a unit without a weapon.
    pub scan_move: String,
    /// The overclock.
    pub overclock: String,
    /// The merge of two units.
    pub merge: String,
    /// Both loads.
    pub load: String,
    /// Both unloads.
    pub unload: String,
    /// The switch of a hangar's automatic builds.
    pub auto_build: String,
    /// The switch that starts the making of creep.
    pub start_creep: String,
    /// The switch that ends it.
    pub stop_creep: String,
}

/// One sentence and the upgrades it is true of.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpgradeWords {
    /// The upgrades' slugs.
    pub slugs: Vec<String>,
    /// The sentence.
    pub says: String,
}

impl CardWords {
    /// Reads the file beneath `assets_root`.
    ///
    /// # Errors
    /// The file cannot be read, or is not a table of words.
    pub fn read(assets_root: &Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(assets_root.join(CARD_WORDS_FILE))?;
        ron::from_str(&text).map_err(std::io::Error::other)
    }

    /// The name under which `faction` shows the ability called `name`.
    #[must_use]
    pub fn shown_name<'a>(
        &'a self,
        units: &UnitCatalog,
        faction: FactionId,
        name: &'a str,
    ) -> &'a str {
        units
            .factions()
            .faction(faction)
            .and_then(|faction| self.names.get(&faction.slug)?.get(name))
            .map_or(name, String::as_str)
    }

    /// The filled sentence of `ability` of `holder`, or an empty one.
    #[must_use]
    pub fn of_ability(
        &self,
        units: &UnitCatalog,
        holder: &UnitArchetype,
        ability: &AbilitySpec,
    ) -> String {
        self.abilities
            .get(&ability.name)
            .and_then(|says| {
                fill(says, |key| match key {
                    "targets" => healed_units(units, holder, ability),
                    _ => ability_value(units, ability, key),
                })
            })
            .unwrap_or_default()
    }

    /// The filled sentence of `upgrade`, or an empty one.
    #[must_use]
    pub fn of_upgrade(&self, units: &UnitCatalog, upgrade: &UpgradeDef) -> String {
        self.upgrades
            .iter()
            .find(|words| words.slugs.contains(&upgrade.slug))
            .and_then(|words| fill(&words.says, |key| self.upgrade_value(units, upgrade, key)))
            .unwrap_or_default()
    }

    /// What the placeholder `key` of the sentence of `upgrade` stands for.
    fn upgrade_value(
        &self,
        units: &UnitCatalog,
        upgrade: &UpgradeDef,
        key: &str,
    ) -> Option<String> {
        match key {
            "units" => shown_names(units.archetypes().filter(|unit| helps(upgrade, unit))),
            "ability" => upgrade.effects.iter().find_map(|effect| match effect {
                UpgradeEffect::UnlockAbility { ability_slug, .. } => Some(
                    self.shown_name(units, upgrade.faction, ability_slug)
                        .to_owned(),
                ),
                _ => None,
            }),
            _ => match key.split_once(':') {
                Some((fact, name)) => spell_value(units.spells(), fact, name),
                None => gain(units, upgrade, key),
            },
        }
    }
}

/// `text` with each `{key}` replaced by its value, or `None` when one has none.
fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (key, behind) = after.split_once('}')?;
        filled.push_str(before);
        filled.push_str(&value(key)?);
        rest = behind;
    }
    filled.push_str(rest);
    Some(filled)
}

/// The shown names of `units`, each once, as [`listed`] writes them.
fn shown_names<'a>(units: impl Iterator<Item = &'a UnitArchetype>) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for unit in units {
        if !names.contains(&unit.display_name.as_str()) {
            names.push(&unit.display_name);
        }
    }
    listed(&names)
}

/// The units of `holder`'s own faction whose attributes the filter of its healer `ability`
/// admits, by name. `None` when `ability` heals no life, takes buildings too or takes no unit.
pub(super) fn healed_units(
    units: &UnitCatalog,
    holder: &UnitArchetype,
    ability: &AbilitySpec,
) -> Option<String> {
    let healer = ability.effect.healer()?;
    let filter = ability.target_filter.as_ref()?;
    if healer.vital != HealedVital::Life || filter.structures != StructureRule::Exclude {
        return None;
    }
    shown_names(units.archetypes().filter(|unit| {
        let has = |attribute: &Attribute| unit.attributes.contains(attribute.flag());
        unit.faction == holder.faction
            && matches!(unit.shape, ShapeKind::UnitSphere)
            && filter.with_attributes.iter().all(has)
            && !filter.without_attributes.iter().any(has)
    }))
}

/// "A", "A and B" or "A, B and C"; `None` for no name.
pub(super) fn listed(names: &[&str]) -> Option<String> {
    let (last, others) = names.split_last()?;
    Some(if others.is_empty() {
        (*last).to_owned()
    } else {
        format!("{} and {last}", others.join(", "))
    })
}

/// A number as a player reads it: whole from ten on, else with one decimal where it has one.
fn number(value: f32) -> String {
    let rounded = if value.abs() < 10.0 {
        (value * 10.0).round() / 10.0
    } else {
        value.round()
    };
    rounded.to_string()
}

/// `ticks` as seconds.
fn seconds(ticks: SimScalar) -> String {
    number(ticks.0.to_num::<f32>() / TICKS_PER_SECOND)
}

/// What the placeholder `key` of the sentence of `ability` stands for.
fn ability_value(units: &UnitCatalog, ability: &AbilitySpec, key: &str) -> Option<String> {
    if let Some((fact, name)) = key.split_once(':') {
        return spell_value(units.spells(), fact, name);
    }
    match (key, &ability.effect) {
        ("range", AbilityEffectSpec::BlinkTeleport { max_range, .. }) => {
            Some(number(max_range.0.to_num()))
        }
        ("range", AbilityEffectSpec::Healer(_)) => Some(number(ability.cast_range.0.to_num())),
        ("seconds", AbilityEffectSpec::Salvage(spec)) => {
            Some(number(f32::from(spec.duration_ticks) / TICKS_PER_SECOND))
        }
        ("refund", AbilityEffectSpec::Salvage(spec)) => {
            Some(number(spec.refund_fraction.0.to_num::<f32>() * 100.0))
        }
        ("structure", AbilityEffectSpec::PlaceStructure(spec)) => {
            Some(units.get_by_slug(&spec.structure)?.display_name.clone())
        }
        _ => None,
    }
}

/// `fact` of the effect or status `name`.
fn spell_value(spells: &SpellCatalog, fact: &str, name: &str) -> Option<String> {
    if fact == "lasts" {
        let status = spells.status(spells.status_id(name)?)?;
        return Some(seconds(status.spec.duration_ticks));
    }
    match (fact, spells.node(spells.effect_id(name)?)?.kind) {
        ("count", EffectNode::QueueLarvaInject { count, .. }) => Some(count.to_string()),
        ("seconds", EffectNode::QueueLarvaInject { delay_ticks, .. }) => Some(seconds(delay_ticks)),
        (
            "seconds",
            EffectNode::Persistent {
                period_ticks,
                count,
                ..
            },
        ) => Some(seconds(period_ticks * SimScalar::from_i32(count.into()))),
        ("damage", EffectNode::Damage { amount, .. }) => Some(number(amount.0.to_num())),
        _ => None,
    }
}

/// Whether an effect of `upgrade` changes `unit`. A weapon of the raised class that gains nothing
/// per level is not changed.
fn helps(upgrade: &UpgradeDef, unit: &UnitArchetype) -> bool {
    upgrade.effects.iter().any(|effect| match effect {
        UpgradeEffect::WeaponDamageLevel { weapon_class, .. } => {
            let stances = unit.modes.iter().flat_map(|mode| {
                [&mode.ground_weapon_override, &mode.air_weapon_override]
                    .into_iter()
                    .filter_map(|weapon| weapon.as_ref()?.as_ref())
            });
            [&unit.ground_weapon, &unit.air_weapon]
                .into_iter()
                .flatten()
                .chain(stances)
                .any(|weapon| {
                    weapon.weapon_class == Some(*weapon_class)
                        && (weapon.upgrade_bonus_per_level > SimScalar::ZERO
                            || weapon.bonus_upgrade_per_level > SimScalar::ZERO)
                })
        }
        UpgradeEffect::ArmorLevel { armor_class, .. } => unit.armor_class == Some(*armor_class),
        UpgradeEffect::ShieldLevel { .. } => false,
        UpgradeEffect::ModifyUnitStat { target_slug, .. }
        | UpgradeEffect::UnlockAbility { target_slug, .. }
        | UpgradeEffect::WeaponHitEffect { target_slug, .. }
        | UpgradeEffect::ModifyTransport { target_slug, .. }
        | UpgradeEffect::ModifyModeTiming { target_slug, .. }
        | UpgradeEffect::ModifyModeMotion { target_slug, .. }
        | UpgradeEffect::ModifyWeapon { target_slug, .. }
        | UpgradeEffect::ModifyAbilityRange { target_slug, .. } => *target_slug == unit.slug,
        UpgradeEffect::ModifyMorphTiming { source_slug, .. } => *source_slug == unit.slug,
    })
}

/// What `upgrade` adds of `stat`, or `None` when it adds nothing or not the same to all it helps:
/// one number would then be wrong of some of them.
fn gain(units: &UnitCatalog, upgrade: &UpgradeDef, stat: &str) -> Option<String> {
    let mut gains = upgrade
        .effects
        .iter()
        .filter_map(|effect| gain_of(units, effect, stat));
    let first = gains.next()?;
    gains.all(|other| other == first).then_some(first)
}

/// What one effect adds of `stat`.
fn gain_of(units: &UnitCatalog, effect: &UpgradeEffect, stat: &str) -> Option<String> {
    let (target, added) = match (stat, effect) {
        ("health", UpgradeEffect::ModifyUnitStat { max_hp_delta, .. }) => (None, *max_hp_delta),
        ("armor", UpgradeEffect::ModifyUnitStat { armor_delta, .. }) => (None, *armor_delta),
        (
            "range",
            UpgradeEffect::ModifyUnitStat {
                weapon_range_delta: added,
                ..
            }
            | UpgradeEffect::ModifyWeapon {
                range_delta: added, ..
            }
            | UpgradeEffect::ModifyAbilityRange {
                cast_range_delta: added,
                ..
            },
        ) => (None, *added),
        (
            "speed",
            UpgradeEffect::ModifyUnitStat {
                target_slug,
                move_speed_delta,
                ..
            },
        ) => (Some(target_slug), *move_speed_delta),
        (
            "rate",
            UpgradeEffect::ModifyUnitStat {
                target_slug,
                attack_cooldown_delta,
                ..
            },
        ) => (
            Some(target_slug),
            SimScalar::from_i32(*attack_cooldown_delta),
        ),
        _ => return None,
    };
    if added == SimScalar::ZERO {
        return None;
    }
    let added: f32 = added.0.to_num();
    let Some(target) = target else {
        return Some(number(added));
    };
    let target = units.get_by_slug(target)?;
    let factor = if stat == "speed" {
        let speed: f32 = target.default_locomotion.max_speed.0.to_num();
        (speed + added) / speed
    } else {
        let weapon = target
            .ground_weapon
            .as_ref()
            .or(target.air_weapon.as_ref())?;
        let period = f32::from(weapon.period_ticks);
        period / (period + added)
    };
    Some(number(((factor - 1.0) * 100.0).round()))
}

/// Reads the words at the start, or says why it cannot and ends the app with an error.
pub fn read_card_words(
    root: Option<Res<'_, ResolvedAssetsRoot>>,
    mut words: ResMut<'_, CardWords>,
    mut exit: EventWriter<'_, AppExit>,
) {
    let Some(root) = root else {
        return;
    };
    match CardWords::read(root.as_path()) {
        Ok(read) => *words = read,
        Err(error) => {
            error!("The card's words ({CARD_WORDS_FILE}) cannot be read: {error}");
            exit.send(AppExit::error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::CommandCatalog;
    use super::*;
    use sim_types::AutocastKey;
    use std::collections::BTreeSet;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Every ability, mode, autocast, shared command and research a card can offer says what it
    /// does, in full sentences and with every number filled in; units that share a button agree on
    /// them; and the file holds no key that nothing uses.
    #[test]
    fn every_ability_and_research_button_says_what_it_does() -> TestResult {
        let catalogs = sim_fixtures::shipped_catalogs();
        let (units, upgrades) = (&catalogs.units, &catalogs.upgrades);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let words = CardWords::read(&assets)?;
        let mut catalog = CommandCatalog::build(units, upgrades, |_| None);
        catalog.describe(&words, units, upgrades);

        let mut said: Vec<(String, String)> = Vec::new();
        let mut used: BTreeSet<&str> = BTreeSet::new();
        for unit in units.archetypes() {
            let commands = catalog.archetype(unit.unit_type_id).ok_or("a unit")?;
            for command in &commands.casts {
                let labels = catalog.cast(command.cast).ok_or("a cast")?;
                let ability = &unit.abilities[usize::from(command.ability_index)];
                used.insert(&ability.name);
                assert_eq!(
                    labels.says,
                    words.of_ability(units, unit, ability),
                    "{}",
                    unit.slug
                );
                said.push((
                    format!("{}: {}", unit.slug, labels.name),
                    labels.says.clone(),
                ));
            }
            for command in &commands.modes {
                let mode = catalog.mode(command.mode).ok_or("a mode")?;
                used.insert(&mode.mode_name);
                said.push((mode.enter.clone(), mode.enter_says.clone()));
                said.push((mode.leave.clone(), mode.leave_says.clone()));
            }
            // The other autocasts are the right click of a button that has its own words.
            for command in commands.autocasts.iter().filter(|command| {
                matches!(
                    command.key,
                    AutocastKey::AttackDash | AutocastKey::AcquireExcluded
                )
            }) {
                let name = catalog.autocast_name(command.key);
                used.insert(name);
                said.push((name.to_owned(), catalog.autocast_says(command.key).into()));
            }
            for &upgrade in &commands.researches {
                let upgrade = catalog.upgrade(upgrade).ok_or("a research")?;
                said.push((upgrade.label.clone(), upgrade.says.clone()));
            }
        }
        let shared = catalog.command_words();
        for says in [
            &shared.scan_move,
            &shared.overclock,
            &shared.merge,
            &shared.load,
            &shared.unload,
            &shared.auto_build,
            &shared.start_creep,
            &shared.stop_creep,
        ] {
            said.push(("a shared command".into(), says.clone()));
        }
        let wrong: Vec<_> = said
            .iter()
            .filter(|(_, says)| !says.ends_with('.') || says.contains(['{', '}']))
            .collect();
        assert!(wrong.is_empty(), "no true sentence: {wrong:#?}");

        let keys = words.abilities.keys().chain(words.modes.keys());
        let stray: Vec<_> = keys.filter(|key| !used.contains(key.as_str())).collect();
        assert!(stray.is_empty(), "no such ability: {stray:?}");
        let slugs = words.upgrades.iter().flat_map(|words| &words.slugs);
        let stray: Vec<_> = slugs
            .filter(|slug| upgrades.get_by_slug(slug).is_none())
            .collect();
        assert!(stray.is_empty(), "no such research: {stray:?}");
        for (faction, names) in &words.names {
            let id = units.factions().faction_by_slug(faction);
            let id = id.ok_or("no such faction")?.faction_id;
            let has = |name: &String| {
                units
                    .archetypes()
                    .filter(|unit| unit.faction == id)
                    .any(|unit| unit.abilities.iter().any(|ability| ability.name == *name))
            };
            assert!(names.keys().all(has), "{faction} lacks one of {names:?}");
        }
        Ok(())
    }

    /// The order of a unit's casts gives them their keys, so a faction's own names leave it alone.
    #[test]
    fn a_factions_own_names_move_no_key() -> TestResult {
        let catalogs = sim_fixtures::shipped_catalogs();
        let (units, upgrades) = (&catalogs.units, &catalogs.upgrades);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let plain = CommandCatalog::build(units, upgrades, |_| None);
        let mut named = CommandCatalog::build(units, upgrades, |_| None);
        named.describe(&CardWords::read(&assets)?, units, upgrades);
        assert!(named.cast_ids().count() > plain.cast_ids().count());
        for unit in units.archetypes() {
            let order = |catalog: &CommandCatalog| -> Option<Vec<u8>> {
                let commands = catalog.archetype(unit.unit_type_id)?;
                Some(commands.casts.iter().map(|c| c.ability_index).collect())
            };
            assert_eq!(order(&named), order(&plain), "{}", unit.slug);
        }
        Ok(())
    }

    /// The sentence of a weapon research names a unit exactly when a level raises its damage: a
    /// weapon may carry the class and gain nothing from it.
    #[test]
    fn a_weapon_research_names_only_what_gains_from_it() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let mut without_gain = 0;
        for upgrade in catalogs.upgrades.upgrades() {
            let Some(class) = upgrade.effects.iter().find_map(|effect| match effect {
                UpgradeEffect::WeaponDamageLevel { weapon_class, .. } => Some(*weapon_class),
                _ => None,
            }) else {
                continue;
            };
            for unit in catalogs.units.archetypes().filter(|u| u.modes.is_empty()) {
                let mut weapons = [&unit.ground_weapon, &unit.air_weapon]
                    .into_iter()
                    .flatten()
                    .filter(|weapon| weapon.weapon_class == Some(class))
                    .peekable();
                if weapons.peek().is_none() {
                    continue;
                }
                let gains = weapons.any(|weapon| {
                    weapon.upgrade_bonus_per_level + weapon.bonus_upgrade_per_level
                        > SimScalar::ZERO
                });
                without_gain += usize::from(!gains);
                assert_eq!(
                    helps(upgrade, unit),
                    gains,
                    "{}: {}",
                    upgrade.slug,
                    unit.slug
                );
            }
        }
        assert!(
            without_gain > 0,
            "premise: a weapon with a class and no gain"
        );
    }

    #[test]
    fn a_placeholder_without_a_value_gives_no_sentence() {
        let value = |key: &str| (key == "known").then(|| "3".to_owned());
        assert_eq!(fill("Adds {known}.", value), Some("Adds 3.".into()));
        assert_eq!(fill("Adds {other}.", value), None);
        assert_eq!(fill("Adds {known.", value), None);
        assert_eq!(listed(&["A", "B", "C"]), Some("A, B and C".into()));
        assert_eq!(number(28.571), "29");
        assert_eq!(number(2.857), "2.9");
        assert_eq!(number(20.0), "20");
    }
}
