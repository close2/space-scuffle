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
//! 6. The mode timings ([`UpgradeEffect::ModifyModeTiming`]) are indexed the same way, so a mode
//!    channel finds its archetype's re-timings without scanning every upgrade (plan
//!    `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-1).
//!    The morph re-timings ([`UpgradeEffect::ModifyMorphTiming`]) are indexed by their source
//!    archetype likewise, so a starting morph finds them with one map probe (plan
//!    `2026-12-15-hellbat-archon-battlecruiser` D-2).
//! 7. The stance motions ([`UpgradeEffect::ModifyModeMotion`]) are indexed the same way, so a
//!    unit in a mode finds its archetype's motion changes without scanning every upgrade (plan
//!    `2026-12-08-zerg-burrow` D-4).
//! 8. The weapon changes ([`UpgradeEffect::ModifyWeapon`]) and cast-range changes
//!    ([`UpgradeEffect::ModifyAbilityRange`]) are indexed the same way, so a range read finds its
//!    archetype's entries with one map probe; an archetype without any reads an empty slice
//!    (plan `2026-12-10-weapon-and-ability-range-upgrades` D-1, D-3).

use crate::catalog::{FactionCatalog, UnitArchetype};
use crate::error::{SimCoreError, SimResult};
use serde::{Deserialize, Serialize};
use sim_types::{FactionId, PlayerUpgradeState, SimScalar, UpgradeEffect, WeaponKey, WeaponSlot};
use std::collections::BTreeMap;
use std::path::Path;

/// Ability slug under which `UnlockAbility` effects address the overclock capability.
pub const OVERCLOCK_ABILITY_SLUG: &str = "overclock";

/// Ability slug under which `UnlockAbility` effects address the attack dash capability
/// (`ArchetypeCapabilities::attack_dash`, `StarCraft` II's Charge).
pub const ATTACK_DASH_ABILITY_SLUG: &str = "attack_dash";

/// Unique upgrade identifier type.
pub type UpgradeId = u32;

/// The authored shape of `assets/catalog/upgrades.ron`: its raw rows, parsed and not yet
/// resolved. The faction derivation
/// (`catalog/derivation.rs`) appends derived rows to them before resolution.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UpgradeCatalogFile {
    pub(crate) upgrades: Vec<UpgradeDefFile>,
}

/// An authored upgrade, whose faction, classes and references are still slugs.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UpgradeDefFile {
    pub(crate) upgrade_id: UpgradeId,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) display_name: String,
    pub(crate) faction: String,
    pub(crate) level: u8,
    pub(crate) mineral_cost: u32,
    pub(crate) gas_cost: u32,
    pub(crate) research_ticks: u32,
    pub(crate) researched_at: String,
    #[serde(default)]
    pub(crate) requires_structures: Vec<String>,
    pub(crate) effects: Vec<UpgradeEffectDef>,
}

/// An authored [`UpgradeEffect`]: the same shape, with weapon and armor classes named by slug.
#[derive(Debug, Clone, Deserialize)]
pub(crate) enum UpgradeEffectDef {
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
    ModifyModeTiming {
        target_slug: String,
        mode_name: String,
        #[serde(default)]
        cast_ticks_delta: i32,
        #[serde(default)]
        leave_cast_ticks_delta: i32,
        #[serde(default)]
        cast_random_delay_max_delta: SimScalar,
        #[serde(default)]
        leave_random_delay_max_delta: SimScalar,
        #[serde(default)]
        glide_from_ticks_delta: SimScalar,
        #[serde(default)]
        glide_until_ticks_delta: SimScalar,
        #[serde(default)]
        collide_ticks_delta: i32,
        #[serde(default)]
        leave_collide_ticks_delta: i32,
    },
    ModifyMorphTiming {
        source_slug: String,
        into_slug: String,
        #[serde(default)]
        ticks_delta: SimScalar,
        #[serde(default)]
        random_delay_max_delta: SimScalar,
    },
    ModifyModeMotion {
        target_slug: String,
        mode_name: String,
        #[serde(default)]
        max_speed_delta: SimScalar,
        #[serde(default)]
        acceleration_delta: SimScalar,
        #[serde(default)]
        collision_class: Option<String>,
    },
    ModifyWeapon {
        target_slug: String,
        weapon: WeaponSlot,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        range_delta: SimScalar,
        #[serde(default)]
        scan_range_delta: SimScalar,
        #[serde(default)]
        line_count_delta: u16,
    },
    ModifyAbilityRange {
        target_slug: String,
        ability_name: String,
        cast_range_delta: SimScalar,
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
            stance @ (Self::ModifyModeTiming { .. }
            | Self::ModifyMorphTiming { .. }
            | Self::ModifyModeMotion { .. }
            | Self::ModifyWeapon { .. }
            | Self::ModifyAbilityRange { .. }) => {
                stance
                    .into_stance_effect()
                    .map_err(|_| SimCoreError::CatalogInvalidValue {
                        definition: upgrade.to_owned(),
                        field: "effects".to_owned(),
                        reason: "a stance or range effect the loader does not convert",
                    })?
            }
        })
    }

    /// The resolved form of an effect on a mode or a range, which names no class and converts
    /// field for field (split from [`Self::resolve`] to keep each conversion short); any other
    /// effect is returned unchanged as the error.
    fn into_stance_effect(self) -> Result<UpgradeEffect, Self> {
        Ok(match self {
            Self::ModifyModeTiming {
                target_slug,
                mode_name,
                cast_ticks_delta,
                leave_cast_ticks_delta,
                cast_random_delay_max_delta,
                leave_random_delay_max_delta,
                glide_from_ticks_delta,
                glide_until_ticks_delta,
                collide_ticks_delta,
                leave_collide_ticks_delta,
            } => UpgradeEffect::ModifyModeTiming {
                target_slug,
                mode_name,
                cast_ticks_delta,
                leave_cast_ticks_delta,
                cast_random_delay_max_delta,
                leave_random_delay_max_delta,
                glide_from_ticks_delta,
                glide_until_ticks_delta,
                collide_ticks_delta,
                leave_collide_ticks_delta,
            },
            Self::ModifyMorphTiming {
                source_slug,
                into_slug,
                ticks_delta,
                random_delay_max_delta,
            } => UpgradeEffect::ModifyMorphTiming {
                source_slug,
                into_slug,
                ticks_delta,
                random_delay_max_delta,
            },
            Self::ModifyModeMotion {
                target_slug,
                mode_name,
                max_speed_delta,
                acceleration_delta,
                collision_class,
            } => UpgradeEffect::ModifyModeMotion {
                target_slug,
                mode_name,
                max_speed_delta,
                acceleration_delta,
                collision_class,
            },
            Self::ModifyWeapon {
                target_slug,
                weapon,
                mode,
                range_delta,
                scan_range_delta,
                line_count_delta,
            } => UpgradeEffect::ModifyWeapon {
                target_slug,
                weapon,
                mode,
                range_delta,
                scan_range_delta,
                line_count_delta,
            },
            Self::ModifyAbilityRange {
                target_slug,
                ability_name,
                cast_range_delta,
            } => UpgradeEffect::ModifyAbilityRange {
                target_slug,
                ability_name,
                cast_range_delta,
            },
            other => return Err(other),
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

/// One mode re-timing an upgrade makes for an archetype ([`UpgradeEffect::ModifyModeTiming`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeTimingUnlock {
    /// Slug of the upgrade whose completion applies the re-timing.
    pub upgrade_slug: String,
    /// Name of the re-timed mode.
    pub mode_name: String,
    /// Change of the entering channel's fixed time, ticks.
    pub cast_ticks_delta: i32,
    /// Change of the leaving channel's fixed time, ticks.
    pub leave_cast_ticks_delta: i32,
    /// Change of the entering channel's greatest random extra, ticks.
    pub cast_random_delay_max_delta: SimScalar,
    /// Change of the leaving channel's greatest random extra, ticks.
    pub leave_random_delay_max_delta: SimScalar,
    /// Change of the landing glide's start, ticks of the entering channel (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2).
    pub glide_from_ticks_delta: SimScalar,
    /// Change of the landing glide's end, ticks of the entering channel.
    pub glide_until_ticks_delta: SimScalar,
    /// Change of the entering channel's `Collide` tick, ticks (plan
    /// `2026-12-14-morph-sections` D-2).
    pub collide_ticks_delta: i32,
    /// Change of the leaving channel's `Collide` tick, ticks.
    pub leave_collide_ticks_delta: i32,
}

impl ModeTimingUnlock {
    /// The re-timing `effect` of the upgrade `upgrade_slug` makes, field for field; `None` when
    /// `effect` is not a [`UpgradeEffect::ModifyModeTiming`].
    fn of(upgrade_slug: &str, effect: &UpgradeEffect) -> Option<Self> {
        let UpgradeEffect::ModifyModeTiming {
            target_slug: _,
            mode_name,
            cast_ticks_delta,
            leave_cast_ticks_delta,
            cast_random_delay_max_delta,
            leave_random_delay_max_delta,
            glide_from_ticks_delta,
            glide_until_ticks_delta,
            collide_ticks_delta,
            leave_collide_ticks_delta,
        } = effect
        else {
            return None;
        };
        Some(Self {
            upgrade_slug: upgrade_slug.to_owned(),
            mode_name: mode_name.clone(),
            cast_ticks_delta: *cast_ticks_delta,
            leave_cast_ticks_delta: *leave_cast_ticks_delta,
            cast_random_delay_max_delta: *cast_random_delay_max_delta,
            leave_random_delay_max_delta: *leave_random_delay_max_delta,
            glide_from_ticks_delta: *glide_from_ticks_delta,
            glide_until_ticks_delta: *glide_until_ticks_delta,
            collide_ticks_delta: *collide_ticks_delta,
            leave_collide_ticks_delta: *leave_collide_ticks_delta,
        })
    }
}

/// One morph re-timing an upgrade makes for an archetype ([`UpgradeEffect::ModifyMorphTiming`];
/// plan `2026-12-15-hellbat-archon-battlecruiser` D-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MorphTimingUnlock {
    /// Slug of the upgrade whose completion applies the re-timing.
    pub upgrade_slug: String,
    /// Slug of the re-timed morph's target (`MorphSpec::into`).
    pub into_slug: String,
    /// Change of the morph's duration, exact ticks.
    pub ticks_delta: SimScalar,
    /// Change of the morph's greatest random extra, exact ticks.
    pub random_delay_max_delta: SimScalar,
}

/// One stance motion change an upgrade makes for an archetype ([`UpgradeEffect::ModifyModeMotion`];
/// plan `2026-12-08-zerg-burrow` D-4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeMotionUnlock {
    /// Slug of the upgrade whose completion applies the change.
    pub upgrade_slug: String,
    /// Name of the mode whose locomotion changes.
    pub mode_name: String,
    /// Added to the stance's greatest speed, world units per tick.
    pub max_speed_delta: SimScalar,
    /// Added to the stance's acceleration and deceleration, world units per tick per tick.
    pub acceleration_delta: SimScalar,
    /// Name of the authored collision class the stance takes instead of its own, if any.
    pub collision_class: Option<String>,
}

/// One weapon change an upgrade makes for an archetype ([`UpgradeEffect::ModifyWeapon`]; plan
/// `2026-12-10-weapon-and-ability-range-upgrades` D-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponChangeUnlock {
    /// Slug of the upgrade whose completion applies the change.
    pub upgrade_slug: String,
    /// The slot the weapon is authored in, or the slot the mode's override replaces.
    pub weapon: WeaponSlot,
    /// Name of the mode whose override of the slot is meant; `None` for the archetype's own
    /// weapon.
    pub mode_name: Option<String>,
    /// Added to the weapon's `max_range`, world units.
    pub range_delta: SimScalar,
    /// Added to the archetype's scan range when it scans with the weapon, world units.
    pub scan_range_delta: SimScalar,
    /// Added to the number of searches the weapon's line runs.
    pub line_count_delta: u16,
}

impl WeaponChangeUnlock {
    /// Whether this change names the weapon `key` of `arch`: the same slot, and the same mode
    /// by name (the key carries the mode's index into `arch.modes`).
    #[must_use]
    pub fn names(&self, arch: &UnitArchetype, key: WeaponKey) -> bool {
        let key_mode = key.mode.map(|index| {
            arch.modes
                .get(usize::from(index))
                .map(|mode| mode.mode_name.as_str())
        });
        self.weapon == key.slot
            && match (self.mode_name.as_deref(), key_mode) {
                (None, None) => true,
                (Some(name), Some(Some(mode))) => name == mode,
                _ => false,
            }
    }
}

/// One cast-range change an upgrade makes for an ability of an archetype
/// ([`UpgradeEffect::ModifyAbilityRange`]; plan `2026-12-10-weapon-and-ability-range-upgrades`
/// D-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastRangeUnlock {
    /// Slug of the upgrade whose completion applies the change.
    pub upgrade_slug: String,
    /// `AbilitySpec::name` of the changed ability.
    pub ability_name: String,
    /// Added to the ability's `cast_range`, world units.
    pub cast_range_delta: SimScalar,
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
    /// Mode re-timings by target archetype slug, in upgrade-id then effect order.
    mode_timings_by_target: BTreeMap<String, Vec<ModeTimingUnlock>>,
    /// Morph re-timings by source archetype slug, in upgrade-id then effect order.
    morph_timings_by_source: BTreeMap<String, Vec<MorphTimingUnlock>>,
    /// Stance motion changes by target archetype slug, in upgrade-id then effect order.
    mode_motions_by_target: BTreeMap<String, Vec<ModeMotionUnlock>>,
    /// Weapon changes by target archetype slug, in upgrade-id then effect order.
    weapon_changes_by_target: BTreeMap<String, Vec<WeaponChangeUnlock>>,
    /// Cast-range changes by target archetype slug, in upgrade-id then effect order.
    cast_ranges_by_target: BTreeMap<String, Vec<CastRangeUnlock>>,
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
        Self::from_file(factions, Self::parse_file(ron_data)?)
    }

    /// Parses the text of an `upgrades.ron` into its raw rows, unresolved.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON or a row of the wrong shape.
    pub(crate) fn parse_file(ron_data: &str) -> SimResult<UpgradeCatalogFile> {
        ron::from_str(ron_data).map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))
    }

    /// Resolves parsed rows against `factions`, as [`Self::from_ron_str`] does after parsing.
    ///
    /// # Errors
    /// Every error of [`Self::from_ron_str`] except the parse error.
    pub(crate) fn from_file(
        factions: &FactionCatalog,
        catalog_file: UpgradeCatalogFile,
    ) -> SimResult<Self> {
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
                    UpgradeEffect::ModifyModeTiming { target_slug, .. } => {
                        if let Some(unlock) = ModeTimingUnlock::of(&def.slug, effect) {
                            catalog
                                .mode_timings_by_target
                                .entry(target_slug.clone())
                                .or_default()
                                .push(unlock);
                        }
                    }
                    UpgradeEffect::ModifyMorphTiming {
                        source_slug,
                        into_slug,
                        ticks_delta,
                        random_delay_max_delta,
                    } => catalog
                        .morph_timings_by_source
                        .entry(source_slug.clone())
                        .or_default()
                        .push(MorphTimingUnlock {
                            upgrade_slug: def.slug.clone(),
                            into_slug: into_slug.clone(),
                            ticks_delta: *ticks_delta,
                            random_delay_max_delta: *random_delay_max_delta,
                        }),
                    UpgradeEffect::ModifyModeMotion {
                        target_slug,
                        mode_name,
                        max_speed_delta,
                        acceleration_delta,
                        collision_class,
                    } => catalog
                        .mode_motions_by_target
                        .entry(target_slug.clone())
                        .or_default()
                        .push(ModeMotionUnlock {
                            upgrade_slug: def.slug.clone(),
                            mode_name: mode_name.clone(),
                            max_speed_delta: *max_speed_delta,
                            acceleration_delta: *acceleration_delta,
                            collision_class: collision_class.clone(),
                        }),
                    _ => {}
                }
            }
        }

        catalog.index_range_changes();
        Ok(catalog)
    }

    /// Indexes every [`UpgradeEffect::ModifyWeapon`] and [`UpgradeEffect::ModifyAbilityRange`] by
    /// target archetype slug, in upgrade-id then effect order (plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` D-1).
    fn index_range_changes(&mut self) {
        let Self {
            upgrades_by_id,
            weapon_changes_by_target,
            cast_ranges_by_target,
            ..
        } = self;
        for def in upgrades_by_id.values() {
            for effect in &def.effects {
                match effect {
                    UpgradeEffect::ModifyWeapon {
                        target_slug,
                        weapon,
                        mode,
                        range_delta,
                        scan_range_delta,
                        line_count_delta,
                    } => weapon_changes_by_target
                        .entry(target_slug.clone())
                        .or_default()
                        .push(WeaponChangeUnlock {
                            upgrade_slug: def.slug.clone(),
                            weapon: *weapon,
                            mode_name: mode.clone(),
                            range_delta: *range_delta,
                            scan_range_delta: *scan_range_delta,
                            line_count_delta: *line_count_delta,
                        }),
                    UpgradeEffect::ModifyAbilityRange {
                        target_slug,
                        ability_name,
                        cast_range_delta,
                    } => cast_ranges_by_target
                        .entry(target_slug.clone())
                        .or_default()
                        .push(CastRangeUnlock {
                            upgrade_slug: def.slug.clone(),
                            ability_name: ability_name.clone(),
                            cast_range_delta: *cast_range_delta,
                        }),
                    // Indexed by `from_definitions`, or read from the definition itself.
                    _ => {}
                }
            }
        }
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

    /// The mode re-timings upgrades make for the archetype `target_slug`, every mode's, in
    /// upgrade-id order; empty when none does. A reader keeps those of its mode.
    #[must_use]
    pub fn mode_timings(&self, target_slug: &str) -> &[ModeTimingUnlock] {
        self.mode_timings_by_target
            .get(target_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// The morph re-timings upgrades make for morphs of the archetype `source_slug`, every
    /// morph's, in upgrade-id order; empty when none does (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-2). A reader keeps those of its target.
    #[must_use]
    pub fn morph_timings(&self, source_slug: &str) -> &[MorphTimingUnlock] {
        self.morph_timings_by_source
            .get(source_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// The stance motion changes upgrades make for the archetype `target_slug`, every mode's, in
    /// upgrade-id order; empty when none does (plan `2026-12-08-zerg-burrow` D-4). A reader keeps
    /// those of its mode whose upgrade the owner has completed.
    #[must_use]
    pub fn mode_motions(&self, target_slug: &str) -> &[ModeMotionUnlock] {
        self.mode_motions_by_target
            .get(target_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// The weapon changes upgrades make for the archetype `target_slug`, every weapon's, in
    /// upgrade-id order; empty when none does (plan `2026-12-10-weapon-and-ability-range-upgrades`
    /// D-1).
    #[must_use]
    pub fn weapon_changes(&self, target_slug: &str) -> &[WeaponChangeUnlock] {
        self.weapon_changes_by_target
            .get(target_slug)
            .map_or(&[], Vec::as_slice)
    }

    /// The weapon changes to the weapon `key` of `arch` whose upgrade `state` has completed, in
    /// upgrade-id order (plan `2026-12-10-weapon-and-ability-range-upgrades` D-3).
    pub fn researched_weapon_changes<'a>(
        &'a self,
        state: &'a PlayerUpgradeState,
        arch: &'a UnitArchetype,
        key: WeaponKey,
    ) -> impl Iterator<Item = &'a WeaponChangeUnlock> {
        self.weapon_changes(&arch.slug)
            .iter()
            .filter(move |unlock| {
                unlock.names(arch, key)
                    && state.completed_upgrade_slugs.contains(&unlock.upgrade_slug)
            })
    }

    /// The cast-range changes upgrades make for abilities of the archetype `target_slug`, in
    /// upgrade-id order; empty when none does (plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` D-1).
    #[must_use]
    pub fn cast_range_changes(&self, target_slug: &str) -> &[CastRangeUnlock] {
        self.cast_ranges_by_target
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

    fn retime(target: &str, mode: &str, enter: i32) -> UpgradeEffect {
        UpgradeEffect::ModifyModeTiming {
            target_slug: target.to_owned(),
            mode_name: mode.to_owned(),
            cast_ticks_delta: enter,
            leave_cast_ticks_delta: 0,
            cast_random_delay_max_delta: SimScalar::ZERO,
            leave_random_delay_max_delta: SimScalar::ZERO,
            glide_from_ticks_delta: SimScalar::ZERO,
            glide_until_ticks_delta: SimScalar::ZERO,
            collide_ticks_delta: 0,
            leave_collide_ticks_delta: 0,
        }
    }

    #[test]
    fn mode_timings_are_indexed_by_target_in_upgrade_id_order() -> SimResult<()> {
        let catalog = UpgradeCatalog::from_definitions([
            upgrade(9, "late", vec![retime("a", "m", -1)]),
            upgrade(2, "early", vec![retime("a", "n", -2), hit("a", "e")]),
        ])?;
        let timings: Vec<_> = catalog
            .mode_timings("a")
            .iter()
            .map(|unlock| {
                (
                    unlock.upgrade_slug.as_str(),
                    unlock.mode_name.as_str(),
                    unlock.cast_ticks_delta,
                )
            })
            .collect();
        assert_eq!(timings, [("early", "n", -2), ("late", "m", -1)]);
        assert_eq!(
            catalog.weapon_hit_effects("a").len(),
            1,
            "hit effects are kept apart"
        );
        assert_eq!(catalog.mode_timings("b"), []);
        Ok(())
    }

    #[test]
    fn a_mode_timing_is_parsed_from_ron_with_its_deltas_defaulting_to_zero() -> SimResult<()> {
        let effect: UpgradeEffectDef = ron::from_str(
            r#"ModifyModeTiming(target_slug: "a", mode_name: "m", cast_ticks_delta: -12)"#,
        )
        .map_err(|error| SimCoreError::RonDeserializationError(error.to_string()))?;
        let resolved = effect.resolve(&FactionCatalog::default(), "u")?;
        assert_eq!(resolved, retime("a", "m", -12));
        Ok(())
    }

    fn motion(target: &str, mode: &str, speed: f64, class: Option<&str>) -> UpgradeEffect {
        UpgradeEffect::ModifyModeMotion {
            target_slug: target.to_owned(),
            mode_name: mode.to_owned(),
            max_speed_delta: SimScalar::from_num(speed),
            acceleration_delta: SimScalar::ZERO,
            collision_class: class.map(str::to_owned),
        }
    }

    #[test]
    fn mode_motions_are_indexed_by_target_in_upgrade_id_order() -> SimResult<()> {
        let catalog = UpgradeCatalog::from_definitions([
            upgrade(8, "late", vec![motion("a", "m", 0.5, None)]),
            upgrade(
                4,
                "early",
                vec![motion("a", "m", 0.25, Some("c")), retime("a", "m", 1)],
            ),
        ])?;
        let motions: Vec<_> = catalog
            .mode_motions("a")
            .iter()
            .map(|unlock| {
                (
                    unlock.upgrade_slug.as_str(),
                    unlock.max_speed_delta,
                    unlock.collision_class.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            motions,
            [
                ("early", SimScalar::from_num(0.25), Some("c")),
                ("late", SimScalar::from_num(0.5), None)
            ]
        );
        assert_eq!(
            catalog.mode_timings("a").len(),
            1,
            "re-timings are kept apart"
        );
        assert_eq!(catalog.mode_motions("b"), []);
        Ok(())
    }

    #[test]
    fn a_mode_motion_is_parsed_from_ron_with_its_fields_defaulting_to_none() -> SimResult<()> {
        let effect: UpgradeEffectDef = ron::from_str(
            r#"ModifyModeMotion(target_slug: "a", mode_name: "m", max_speed_delta: 0.5)"#,
        )
        .map_err(|error| SimCoreError::RonDeserializationError(error.to_string()))?;
        let resolved = effect.resolve(&FactionCatalog::default(), "u")?;
        assert_eq!(resolved, motion("a", "m", 0.5, None));
        let effect: UpgradeEffectDef = ron::from_str(
            r#"ModifyModeMotion(target_slug: "a", mode_name: "m", collision_class: Some("c"))"#,
        )
        .map_err(|error| SimCoreError::RonDeserializationError(error.to_string()))?;
        let resolved = effect.resolve(&FactionCatalog::default(), "u")?;
        assert_eq!(resolved, motion("a", "m", 0.0, Some("c")));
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

    fn reach(target: &str, slot: WeaponSlot, mode: Option<&str>, range: i32) -> UpgradeEffect {
        UpgradeEffect::ModifyWeapon {
            target_slug: target.to_owned(),
            weapon: slot,
            mode: mode.map(str::to_owned),
            range_delta: SimScalar::from_i32(range),
            scan_range_delta: SimScalar::ZERO,
            line_count_delta: 0,
        }
    }

    /// Plan `2026-12-10-weapon-and-ability-range-upgrades` D-1: weapon and cast-range changes are
    /// indexed by target in upgrade-id order; a change names a weapon by slot and by its mode's
    /// name; only completed upgrades are researched changes.
    #[test]
    #[allow(clippy::expect_used)]
    fn weapon_and_cast_range_changes_are_indexed_and_name_one_weapon() -> SimResult<()> {
        let cast = UpgradeEffect::ModifyAbilityRange {
            target_slug: "a".to_owned(),
            ability_name: "Zap".to_owned(),
            cast_range_delta: SimScalar::from_i32(3),
        };
        let catalog = UpgradeCatalog::from_definitions([
            upgrade(7, "late", vec![reach("a", WeaponSlot::Air, None, 1)]),
            upgrade(
                3,
                "early",
                vec![reach("a", WeaponSlot::Primary, Some("m"), 2), cast],
            ),
        ])?;
        let order: Vec<_> = catalog
            .weapon_changes("a")
            .iter()
            .map(|unlock| unlock.upgrade_slug.as_str())
            .collect();
        assert_eq!(order, ["early", "late"]);
        assert_eq!(catalog.weapon_changes("b"), []);
        assert_eq!(catalog.cast_range_changes("a").len(), 1);
        assert_eq!(catalog.cast_range_changes("a")[0].ability_name, "Zap");

        let mut arch = crate::test_support::shipped_catalogs()
            .units
            .archetypes()
            .find(|arch| !arch.modes.is_empty())
            .cloned()
            .expect("invariant: the shipped catalog has an archetype with modes");
        arch.slug = "a".to_owned();
        arch.modes.truncate(1);
        arch.modes[0].mode_name = "m".to_owned();
        let moded = WeaponKey {
            slot: WeaponSlot::Primary,
            mode: Some(0),
        };
        let own = WeaponKey::default();
        let early = &catalog.weapon_changes("a")[0];
        assert!(early.names(&arch, moded));
        assert!(
            !early.names(&arch, own),
            "the mode's override, not the archetype's own"
        );
        assert!(
            !early.names(
                &arch,
                WeaponKey {
                    mode: Some(1),
                    ..moded
                }
            ),
            "no such mode"
        );

        let mut state = PlayerUpgradeState::new();
        assert_eq!(
            catalog
                .researched_weapon_changes(&state, &arch, moded)
                .count(),
            0
        );
        state.completed_upgrade_slugs.insert("early".to_owned());
        let researched: Vec<_> = catalog
            .researched_weapon_changes(&state, &arch, moded)
            .map(|unlock| unlock.range_delta)
            .collect();
        assert_eq!(researched, [SimScalar::from_i32(2)]);
        Ok(())
    }
}
