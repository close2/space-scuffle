//! # Authoritative Upgrade Catalog & In-Memory Upgrade Registry
//!
//! Provides deterministic indexed lookup for weapon/armor scaling upgrades and unit-specific tech upgrades.
//!
//! ## Invariants Maintained
//! 1. All upgrades are strictly data-driven loaded from `assets/catalog/upgrades.ron`.
//! 2. Zero hardcoded upgrade slugs in engine logic.
//! 3. Deterministic upgrade IDs and effects.
//! 4. Authored upgrades name their faction and weapon or armor classes by slug; loading resolves
//!    them against a [`FactionCatalog`] into [`UpgradeDef`] and [`UpgradeEffect`], which carry
//!    only the numeric IDs, and fails with a typed error naming the upgrade for an unknown slug.
//! 5. The weapon hit effects ([`UpgradeEffect::WeaponHitEffect`]) and transport deltas
//!    ([`UpgradeEffect::ModifyTransport`]) are also indexed by target archetype slug in catalog
//!    order, so a hit or a carrier's spec query finds its archetype's entries without scanning
//!    every upgrade.

use crate::catalog::FactionCatalog;
use crate::error::{SimCoreError, SimResult};
use serde::{Deserialize, Serialize};
use sim_types::{FactionId, SimScalar, UpgradeEffect};
use std::collections::BTreeMap;
use std::path::Path;

/// Ability slug under which `UnlockAbility` effects address the overclock capability.
pub const OVERCLOCK_ABILITY_SLUG: &str = "overclock";

/// Ability slug under which `UnlockAbility` effects address the attack dash capability
/// (`ArchetypeCapabilities::attack_dash`, `StarCraft` II's Charge).
pub const ATTACK_DASH_ABILITY_SLUG: &str = "attack_dash";

/// Unique upgrade identifier type.
pub type UpgradeId = u32;

/// The authored shape of `assets/catalog/upgrades.ron`.
#[derive(Debug, Deserialize)]
struct UpgradeCatalogFile {
    upgrades: Vec<UpgradeDefFile>,
}

/// An authored upgrade, whose faction and effect classes are still slugs.
#[derive(Debug, Deserialize)]
struct UpgradeDefFile {
    upgrade_id: UpgradeId,
    slug: String,
    name: String,
    display_name: String,
    faction: String,
    level: u8,
    mineral_cost: u32,
    gas_cost: u32,
    research_ticks: u32,
    researched_at: String,
    #[serde(default)]
    requires_structures: Vec<String>,
    effects: Vec<UpgradeEffectDef>,
}

/// An authored [`UpgradeEffect`]: the same shape, with weapon and armor classes named by slug.
#[derive(Debug, Deserialize)]
enum UpgradeEffectDef {
    WeaponDamageLevel {
        weapon_class: String,
        level: u8,
    },
    ArmorLevel {
        armor_class: String,
        level: u8,
    },
    ShieldLevel {
        level: u8,
    },
    ModifyUnitStat {
        target_slug: String,
        #[serde(default)]
        max_hp_delta: SimScalar,
        #[serde(default)]
        move_speed_delta: SimScalar,
        #[serde(default)]
        sight_delta: SimScalar,
        #[serde(default)]
        weapon_range_delta: SimScalar,
        #[serde(default)]
        armor_delta: SimScalar,
        #[serde(default)]
        attack_cooldown_delta: i32,
        #[serde(default)]
        bonus_damage_delta: SimScalar,
    },
    UnlockAbility {
        target_slug: String,
        ability_slug: String,
    },
    WeaponHitEffect {
        target_slug: String,
        effect: String,
    },
    ModifyTransport {
        target_slug: String,
        cargo_space_delta: u32,
        max_cargo_count_delta: u32,
    },
}

impl UpgradeEffectDef {
    /// Resolves this effect of the upgrade `upgrade` against `factions`.
    fn resolve(self, factions: &FactionCatalog, upgrade: &str) -> SimResult<UpgradeEffect> {
        Ok(match self {
            Self::WeaponDamageLevel {
                weapon_class,
                level,
            } => UpgradeEffect::WeaponDamageLevel {
                weapon_class: factions.resolve_weapon_class(upgrade, &weapon_class)?,
                level,
            },
            Self::ArmorLevel { armor_class, level } => UpgradeEffect::ArmorLevel {
                armor_class: factions.resolve_armor_class(upgrade, &armor_class)?,
                level,
            },
            Self::ShieldLevel { level } => UpgradeEffect::ShieldLevel { level },
            Self::ModifyUnitStat {
                target_slug,
                max_hp_delta,
                move_speed_delta,
                sight_delta,
                weapon_range_delta,
                armor_delta,
                attack_cooldown_delta,
                bonus_damage_delta,
            } => UpgradeEffect::ModifyUnitStat {
                target_slug,
                max_hp_delta,
                move_speed_delta,
                sight_delta,
                weapon_range_delta,
                armor_delta,
                attack_cooldown_delta,
                bonus_damage_delta,
            },
            Self::UnlockAbility {
                target_slug,
                ability_slug,
            } => UpgradeEffect::UnlockAbility {
                target_slug,
                ability_slug,
            },
            Self::WeaponHitEffect {
                target_slug,
                effect,
            } => UpgradeEffect::WeaponHitEffect {
                target_slug,
                effect,
            },
            Self::ModifyTransport {
                target_slug,
                cargo_space_delta,
                max_cargo_count_delta,
            } => UpgradeEffect::ModifyTransport {
                target_slug,
                cargo_space_delta,
                max_cargo_count_delta,
            },
        })
    }
}

impl UpgradeDefFile {
    /// Resolves this upgrade's faction and effect classes against `factions`.
    fn resolve(self, factions: &FactionCatalog) -> SimResult<UpgradeDef> {
        let faction = factions.resolve_faction(&self.slug, &self.faction)?;
        let effects = self
            .effects
            .into_iter()
            .map(|effect| effect.resolve(factions, &self.slug))
            .collect::<SimResult<Vec<_>>>()?;
        Ok(UpgradeDef {
            upgrade_id: self.upgrade_id,
            slug: self.slug,
            name: self.name,
            display_name: self.display_name,
            faction,
            level: self.level,
            mineral_cost: self.mineral_cost,
            gas_cost: self.gas_cost,
            research_ticks: self.research_ticks,
            researched_at: self.researched_at,
            requires_structures: self.requires_structures,
            effects,
        })
    }
}

/// Resolved specification for an upgrade in Space Scuffle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpgradeDef {
    /// Unique integer identifier.
    pub upgrade_id: UpgradeId,
    /// Canonical internal slug name.
    pub slug: String,
    /// Canonical internal name.
    pub name: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Owning faction, resolved from its slug in `factions.ron`.
    pub faction: FactionId,
    /// Tier level (1..=3).
    pub level: u8,
    /// Mineral resource cost.
    pub mineral_cost: u32,
    /// Vespene gas resource cost.
    pub gas_cost: u32,
    /// Duration of research in ticks (at 25 Hz).
    pub research_ticks: u32,
    /// Slug of the structure dome where this upgrade is researched.
    pub researched_at: String,
    /// Prerequisite structure slugs required before research can begin.
    pub requires_structures: Vec<String>,
    /// Immediate mechanical effects applied to player state upon completion.
    pub effects: Vec<UpgradeEffect>,
}

/// One weapon hit effect an upgrade unlocks for an archetype ([`UpgradeEffect::WeaponHitEffect`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponHitUnlock {
    /// Slug of the upgrade whose completion unlocks the effect.
    pub upgrade_slug: String,
    /// Effect key of `ability_effects.ron` run on the struck unit.
    pub effect: String,
}

/// Slots and places an upgrade adds to a carrier archetype's transport
/// ([`UpgradeEffect::ModifyTransport`]; plan `2026-12-07-transport-unload-cadence` Amendment 1,
/// D-A9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportUnlock {
    /// Slug of the upgrade whose completion adds them.
    pub upgrade_slug: String,
    /// Slots added to `cargo_space`.
    pub cargo_space_delta: u32,
    /// Places added to `max_cargo_count`.
    pub max_cargo_count_delta: u32,
}

/// Read-only indexed catalog of all registered game upgrades.
#[derive(Debug, Clone, Default)]
pub struct UpgradeCatalog {
    upgrades_by_id: BTreeMap<UpgradeId, UpgradeDef>,
    upgrades_by_slug: BTreeMap<String, UpgradeId>,
    /// Weapon hit effects by target archetype slug, in upgrade-id then effect order.
    hit_effects_by_target: BTreeMap<String, Vec<WeaponHitUnlock>>,
    /// Transport deltas by target archetype slug, in upgrade-id then effect order.
    transport_deltas_by_target: BTreeMap<String, Vec<TransportUnlock>>,
}

impl UpgradeCatalog {
    /// Deserializes an upgrade catalog from raw RON text, resolving faction and class slugs
    /// against `factions`.
    ///
    /// # Errors
    /// Returns [`SimCoreError`] for malformed RON, duplicate IDs/slugs, blank slugs, or a
    /// faction or class slug `factions` does not define ([`SimCoreError::UnknownFaction`],
    /// [`SimCoreError::UnknownWeaponClass`], [`SimCoreError::UnknownArmorClass`]).
    pub fn from_ron_str(factions: &FactionCatalog, ron_data: &str) -> SimResult<Self> {
        let catalog_file: UpgradeCatalogFile = ron::from_str(ron_data)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))?;
        let definitions = catalog_file
            .upgrades
            .into_iter()
            .map(|def| def.resolve(factions))
            .collect::<SimResult<Vec<_>>>()?;
        Self::from_definitions(definitions)
    }

    /// Builds a catalog from already resolved definitions, as tools and tests edit them.
    ///
    /// # Errors
    /// Returns [`SimCoreError`] for duplicate IDs/slugs or blank slugs.
    pub fn from_definitions(definitions: impl IntoIterator<Item = UpgradeDef>) -> SimResult<Self> {
        let mut catalog = Self::default();

        for def in definitions {
            let id = def.upgrade_id;
            if def.slug.trim().is_empty() {
                return Err(SimCoreError::CatalogInvalidValue {
                    definition: def.name,
                    field: "slug".to_owned(),
                    reason: "must not be blank",
                });
            }
            if catalog.upgrades_by_id.contains_key(&id) {
                return Err(SimCoreError::CatalogDuplicateId {
                    kind: "upgrade",
                    id,
                });
            }
            if catalog.upgrades_by_slug.contains_key(&def.slug) {
                return Err(SimCoreError::CatalogDuplicateSlug {
                    kind: "upgrade",
                    slug: def.slug,
                });
            }
            catalog.upgrades_by_slug.insert(def.slug.clone(), id);
            // Sparse authored u32 IDs must not trigger allocation proportional to
            // their numeric value. Ordered storage also preserves ID-order iteration.
            catalog.upgrades_by_id.insert(id, def);
        }
        for def in catalog.upgrades_by_id.values() {
            for effect in &def.effects {
                match effect {
                    UpgradeEffect::WeaponHitEffect {
                        target_slug,
                        effect,
                    } => catalog
                        .hit_effects_by_target
                        .entry(target_slug.clone())
                        .or_default()
                        .push(WeaponHitUnlock {
                            upgrade_slug: def.slug.clone(),
                            effect: effect.clone(),
                        }),
                    UpgradeEffect::ModifyTransport {
                        target_slug,
                        cargo_space_delta,
                        max_cargo_count_delta,
                    } => catalog
                        .transport_deltas_by_target
                        .entry(target_slug.clone())
                        .or_default()
                        .push(TransportUnlock {
                            upgrade_slug: def.slug.clone(),
                            cargo_space_delta: *cargo_space_delta,
                            max_cargo_count_delta: *max_cargo_count_delta,
                        }),
                    _ => {}
                }
            }
        }

        Ok(catalog)
    }

    /// Loads an upgrade catalog from an on-disk RON file, resolving slugs against `factions`.
    ///
    /// # Errors
    /// Returns [`SimCoreError::IoError`] if the file cannot be read, or any error of
    /// [`Self::from_ron_str`].
    pub fn load_from_file(factions: &FactionCatalog, path: impl AsRef<Path>) -> SimResult<Self> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|e| SimCoreError::IoError(e.to_string()))?;
        Self::from_ron_str(factions, &content)
    }

    /// Looks up an upgrade by its integer [`UpgradeId`].
    #[must_use]
    pub fn get_by_id(&self, id: UpgradeId) -> Option<&UpgradeDef> {
        self.upgrades_by_id.get(&id)
    }

    /// Looks up an upgrade by its canonical slug string.
    #[must_use]
    pub fn get_by_slug(&self, slug: &str) -> Option<&UpgradeDef> {
        self.upgrades_by_slug
            .get(slug)
            .and_then(|&id| self.get_by_id(id))
    }

    /// Whether any upgrade unlocks `ability_slug` for the archetype `target_slug`.
    #[must_use]
    pub fn unlocks_ability(&self, target_slug: &str, ability_slug: &str) -> bool {
        self.upgrades().any(|upgrade| {
            upgrade.effects.iter().any(|effect| {
                matches!(
                    effect,
                    UpgradeEffect::UnlockAbility { target_slug: target, ability_slug: ability }
                        if target == target_slug && ability == ability_slug
                )
            })
        })
    }

    /// The weapon hit effects upgrades unlock for the archetype `target_slug`, in upgrade-id
    /// order; empty when none does.
    #[must_use]
    pub fn weapon_hit_effects(&self, target_slug: &str) -> &[WeaponHitUnlock] {
        self.hit_effects_by_target
            .get(target_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// The transport deltas upgrades add to the archetype `target_slug`, in upgrade-id order;
    /// empty when none does (plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A9).
    #[must_use]
    pub fn transport_deltas(&self, target_slug: &str) -> &[TransportUnlock] {
        self.transport_deltas_by_target
            .get(target_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// Iterates over all registered upgrade definitions.
    pub fn upgrades(&self) -> impl Iterator<Item = &UpgradeDef> {
        self.upgrades_by_id.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upgrade(upgrade_id: UpgradeId, slug: &str, effects: Vec<UpgradeEffect>) -> UpgradeDef {
        UpgradeDef {
            upgrade_id,
            slug: slug.to_owned(),
            name: slug.to_owned(),
            display_name: slug.to_owned(),
            faction: FactionId(0),
            level: 1,
            mineral_cost: 0,
            gas_cost: 0,
            research_ticks: 1,
            researched_at: "lab".to_owned(),
            requires_structures: Vec::new(),
            effects,
        }
    }

    fn hit(target: &str, effect: &str) -> UpgradeEffect {
        UpgradeEffect::WeaponHitEffect {
            target_slug: target.to_owned(),
            effect: effect.to_owned(),
        }
    }

    #[test]
    fn weapon_hit_effects_are_indexed_by_target_in_upgrade_id_order() -> SimResult<()> {
        let catalog = UpgradeCatalog::from_definitions([
            upgrade(7, "late", vec![hit("a", "second")]),
            upgrade(3, "early", vec![hit("a", "first"), hit("b", "other")]),
            upgrade(5, "plain", Vec::new()),
        ])?;
        let effects: Vec<_> = catalog
            .weapon_hit_effects("a")
            .iter()
            .map(|unlock| (unlock.upgrade_slug.as_str(), unlock.effect.as_str()))
            .collect();
        assert_eq!(effects, [("early", "first"), ("late", "second")]);
        assert_eq!(catalog.weapon_hit_effects("b").len(), 1);
        assert_eq!(catalog.weapon_hit_effects("none"), []);
        Ok(())
    }

    #[test]
    fn a_weapon_hit_effect_is_parsed_from_ron() -> SimResult<()> {
        let effect: UpgradeEffectDef =
            ron::from_str(r#"WeaponHitEffect(target_slug: "a", effect: "e")"#)
                .map_err(|error| SimCoreError::RonDeserializationError(error.to_string()))?;
        let resolved = effect.resolve(&FactionCatalog::default(), "u")?;
        assert_eq!(resolved, hit("a", "e"));
        Ok(())
    }
}
