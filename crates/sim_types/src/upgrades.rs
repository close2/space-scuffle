//! # Deterministic Upgrade Effects & Player Upgrade State
//!
//! Upgrade effects and the deterministic per-player state they modify: weapon damage levels per
//! weapon class, armor levels per armor class, unit stat modifications, and research progress.
//! Weapon and armor classes are data (`assets/catalog/factions.ron`); the simulation stores only
//! their resolved [`WeaponClassId`] and [`ArmorClassId`].
//!
//! ## Invariants Maintained
//! 1. All stat deltas and bonus scaling values strictly use [`SimScalar`].
//! 2. Zero non-deterministic collections: upgrade state uses deterministic [`BTreeMap`] and [`BTreeSet`].
//! 3. Zero heap allocations during per-tick combat damage resolution.

use crate::ids::{ArmorClassId, WeaponClassId};
use crate::math::SimScalar;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Stat whose cumulative upgrade adjustment exceeded its representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeStat {
    /// Maximum hull hit points.
    MaxHp,
    /// Movement speed per tick.
    MoveSpeed,
    /// Sight radius in world units.
    Sight,
    /// Weapon range in world units.
    WeaponRange,
    /// Armor points.
    Armor,
    /// Signed attack interval adjustment in ticks.
    AttackCooldown,
    /// Bonus damage per strike.
    BonusDamage,
}

/// An upgrade transaction could not represent one of its accumulated adjustments.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("upgrade adjustment overflow for '{target_slug}', stat {stat:?}")]
pub struct UpgradeApplicationError {
    /// Catalog slug receiving the overflowing adjustment.
    pub target_slug: String,
    /// Stat whose checked addition failed.
    pub stat: UpgradeStat,
}

/// Composable upgrade effect modifying weapon scaling, armor, unit stats, or abilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeEffect {
    /// Advances scaling weapon level for an entire weapon class.
    WeaponDamageLevel {
        /// Weapon class receiving the level advancement, as resolved from its catalog slug.
        weapon_class: WeaponClassId,
        /// New level tier (1..=3).
        level: u8,
    },
    /// Advances life armor level for an entire armor class.
    ArmorLevel {
        /// Armor class receiving the level advancement, as resolved from its catalog slug.
        armor_class: ArmorClassId,
        /// New level tier (1..=3).
        level: u8,
    },
    /// Advances global plasma shield armor level (+1 per level).
    ShieldLevel {
        /// New level tier (1..=3).
        level: u8,
    },
    /// Modifies baseline statistics for a specific unit archetype slug.
    ModifyUnitStat {
        /// Target unit archetype slug (e.g. `unit_infantry`, `unit_walker`).
        target_slug: String,
        /// Maximum HP adjustment.
        #[serde(default)]
        max_hp_delta: SimScalar,
        /// Movement speed adjustment per tick.
        #[serde(default)]
        move_speed_delta: SimScalar,
        /// Sight radius adjustment.
        #[serde(default)]
        sight_delta: SimScalar,
        /// Weapon range adjustment.
        #[serde(default)]
        weapon_range_delta: SimScalar,
        /// Armor adjustment.
        #[serde(default)]
        armor_delta: SimScalar,
        /// Attack cooldown / period ticks adjustment (negative means faster attack rate).
        #[serde(default)]
        attack_cooldown_delta: i32,
        /// Damage points added to the attribute bonus of the unit's weapons: once per strike
        /// against a target with an attribute the weapon has a bonus against, else nothing. The
        /// catalog refuses it on a unit with a weapon that has no attribute bonus.
        #[serde(default)]
        bonus_damage_delta: SimScalar,
    },
    /// Unlocks an active or passive ability for a specific unit archetype slug.
    UnlockAbility {
        /// Target unit archetype slug.
        target_slug: String,
        /// Unlocked ability slug.
        ability_slug: String,
    },
    /// Runs an effect of `ability_effects.ron` on each unit the weapons of a specific unit
    /// archetype strike directly, once the owner has completed the upgrade (the game's
    /// `CValidatorPlayerRequirement` on a weapon's impact effect).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read at each hit.
    WeaponHitEffect {
        /// Target unit archetype slug whose weapons gain the effect.
        target_slug: String,
        /// Effect key of `ability_effects.ron`, run with the struck unit as its target.
        effect: String,
    },
    /// Adds slots and places to a carrier archetype's transport, once the owner has completed
    /// the upgrade (5.0.14 Neosteel Armor's `Abil,CommandCenterTransport,MaxCargoCount` and
    /// `TotalCargoSpace` deltas; plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A9).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read by the
    /// carrier's spec query.
    ModifyTransport {
        /// Target carrier archetype slug.
        target_slug: String,
        /// Slots added to `TransportSpec::cargo_space`.
        cargo_space_delta: u32,
        /// Places added to `TransportSpec::max_cargo_count`.
        max_cargo_count_delta: u32,
    },
    /// Changes the channel of a mode switch of a specific unit archetype once the owner has
    /// completed the upgrade (`StarCraft` II's `EffectArray` on a morph's `InfoArray` sections,
    /// such as Adaptive Talons on the Lurker's burrow; plan `2026-11-05-sc2-deviation-fixes`
    /// Amendment 31, D-31-1).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read when a channel
    /// of the mode starts. Each delta is added to the mode's authored value of the same name;
    /// catalog validation keeps every adjusted value non-negative, a re-timed landing glide
    /// inside both channels and a re-timed `Collide` tick below its channel.
    ModifyModeTiming {
        /// Target unit archetype slug whose mode is re-timed.
        target_slug: String,
        /// Name of the target's mode (`UnitModeSpec::mode_name`) whose channels change.
        mode_name: String,
        /// Change of the entering channel's fixed time, in ticks (negative is faster).
        #[serde(default)]
        cast_ticks_delta: i32,
        /// Change of the leaving channel's fixed time, in ticks.
        #[serde(default)]
        leave_cast_ticks_delta: i32,
        /// Change of the entering channel's greatest random extra, in ticks.
        #[serde(default)]
        cast_random_delay_max_delta: SimScalar,
        /// Change of the leaving channel's greatest random extra, in ticks.
        #[serde(default)]
        leave_random_delay_max_delta: SimScalar,
        /// Change of the landing glide's start (`LandingSpec::glide_from_ticks`; 5.0.14's `Mover`
        /// section `Delay`), in ticks of the entering channel; the mode must author a `landing`
        /// (plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-2). Fixed point, read exactly.
        #[serde(default)]
        glide_from_ticks_delta: SimScalar,
        /// Change of the landing glide's end (`LandingSpec::glide_until_ticks`; the `Mover`
        /// section's `Delay` plus `Duration`), in ticks of the entering channel.
        #[serde(default)]
        glide_until_ticks_delta: SimScalar,
        /// Change of the entering channel's `Collide` tick (`UnitModeSpec::collide_ticks`;
        /// 5.0.14's `Collide` section `Delay`), in ticks; the mode must author one (plan
        /// `2026-12-14-morph-sections` D-2).
        #[serde(default)]
        collide_ticks_delta: i32,
        /// Change of the leaving channel's `Collide` tick (`UnitModeSpec::leave_collide_ticks`),
        /// in ticks; the mode must author one.
        #[serde(default)]
        leave_collide_ticks_delta: i32,
    },
    /// Changes the duration and random extra of a unit morph once the owner has completed the
    /// upgrade (5.0.14's `EffectArray` on a `CAbilMorph`'s `Stats` section and `RandomDelayMax`,
    /// Smart Servos on the Hellion's two morphs, `balancemulti` UpgradeData:738–784; plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-2).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read when a morph
    /// starts; a morph already running keeps its countdown. Each delta is added to the morph's
    /// authored value (`MorphSpec::ticks`, `MorphSpec::random_delay_max_ticks`); catalog
    /// validation keeps the duration positive and the random maximum at least 0 with every
    /// re-timing applied.
    ModifyMorphTiming {
        /// Slug of the morphing archetype, whose `morphs` list holds the morph.
        source_slug: String,
        /// Slug of the morph's target (`MorphSpec::into`), naming which of the source's morphs.
        into_slug: String,
        /// Change of the morph's duration, exact ticks (negative is faster).
        #[serde(default)]
        ticks_delta: SimScalar,
        /// Change of the morph's greatest random extra, exact ticks.
        #[serde(default)]
        random_delay_max_delta: SimScalar,
    },
    /// Changes how a unit type moves in one stance once the owner has completed the upgrade
    /// (plan `2026-12-08-zerg-burrow` D-4): 5.0.14 upgrades that name a morphed unit type's
    /// `Speed`, `Acceleration` or `Collide` (Tunneling Claws on `RoachBurrowed`, `voidmulti`
    /// UpgradeData:552–559).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read by the stance's
    /// motion (`SimWorld::stance_motion`). Catalog validation requires the mode to author a
    /// locomotion, both deltas to be non-negative and at most one such effect per (archetype,
    /// mode) to set a class.
    ModifyModeMotion {
        /// Target unit archetype slug.
        target_slug: String,
        /// Name of the target's mode (`UnitModeSpec::mode_name`) whose locomotion changes.
        mode_name: String,
        /// Added to the stance's `max_speed`, world units per tick.
        #[serde(default)]
        max_speed_delta: SimScalar,
        /// Added to the stance's `acceleration` and its `deceleration` (Q0067), world units per
        /// tick per tick.
        #[serde(default)]
        acceleration_delta: SimScalar,
        /// Name of the authored collision class the stance takes instead of its own; `None`
        /// keeps it.
        #[serde(default)]
        collision_class: Option<String>,
    },
    /// Changes one weapon of an archetype once the owner has completed the upgrade: 5.0.14's
    /// `Weapon,<id>,Range` and `Weapon,<id>,MinScanRange` and, for a weapon whose area is a line,
    /// `Effect,<persistent>,PeriodCount` (plan `2026-12-10-weapon-and-ability-range-upgrades`
    /// D-1 and Amendment 1, A1.2).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read where the
    /// weapon's range, scan or line is used. The weapon is named as the archetype's presentation
    /// block names it ([`crate::presentation::WeaponKey`]): its slot, and the mode whose override
    /// of that slot is meant. Other weapons of the archetype are untouched.
    ModifyWeapon {
        /// Target unit archetype slug.
        target_slug: String,
        /// The slot the weapon is authored in, or the slot the mode's override replaces.
        weapon: crate::presentation::WeaponSlot,
        /// Name of the mode (`UnitModeSpec::mode_name`) whose override of that slot is meant;
        /// `None` for the archetype's own weapon.
        #[serde(default)]
        mode: Option<String>,
        /// Added to the weapon's `max_range`, world units.
        #[serde(default)]
        range_delta: SimScalar,
        /// Added to the archetype's scan range when it scans with this weapon (5.0.14
        /// `MinScanRange`), world units.
        #[serde(default)]
        scan_range_delta: SimScalar,
        /// Added to the number of searches the weapon's line runs (`SplashLine::count`).
        #[serde(default)]
        line_count_delta: u16,
    },
    /// Changes the cast range of one ability of an archetype once the owner has completed the
    /// upgrade (5.0.14 `Abil,<id>,Range[0]`; plan `2026-12-10-weapon-and-ability-range-upgrades`
    /// D-1).
    ///
    /// Adds no per-player state: the completed upgrade slug is the unlock, read where the cast
    /// range is used (`SimWorld::effective_cast_range`).
    ModifyAbilityRange {
        /// Target unit archetype slug.
        target_slug: String,
        /// `AbilitySpec::name` of the ability; catalog validation requires exactly one ability
        /// of the target to carry it. Only `name` is read: a mode switch's `leave_name` names
        /// the way back, which has no cast range.
        ability_name: String,
        /// Added to `AbilitySpec::cast_range`, world units.
        cast_range_delta: SimScalar,
    },
}

/// Cumulative stat modifications applied to a specific unit type for a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnitStatDeltas {
    /// Maximum HP adjustment.
    pub max_hp_delta: SimScalar,
    /// Movement speed adjustment per tick.
    pub move_speed_delta: SimScalar,
    /// Sight radius adjustment.
    pub sight_delta: SimScalar,
    /// Weapon range adjustment.
    pub weapon_range_delta: SimScalar,
    /// Armor adjustment.
    pub armor_delta: SimScalar,
    /// Attack cooldown adjustment.
    pub attack_cooldown_delta: i32,
    /// Attribute bonus adjustment, damage points: added to a strike only when one of the
    /// weapon's attribute bonuses applies to the target.
    pub bonus_damage_delta: SimScalar,
}

/// Authoritative upgrade state tracked per player inside simulation world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayerUpgradeState {
    /// Researched weapon level (0..=3) per weapon classification.
    pub weapon_levels: BTreeMap<WeaponClassId, u8>,
    /// Researched armor level (0..=3) per armor classification.
    pub armor_levels: BTreeMap<ArmorClassId, u8>,
    /// Researched global shield armor level (0..=3).
    pub shield_level: u8,
    /// Set of completed upgrade slugs (e.g. `combat_shield`, `phase_blink`).
    pub completed_upgrade_slugs: BTreeSet<String>,
    /// Accumulated stat deltas keyed by unit slug.
    pub unit_stat_modifiers: BTreeMap<String, UnitStatDeltas>,
    /// Unlocked abilities keyed by unit slug.
    pub unlocked_abilities: BTreeMap<String, BTreeSet<String>>,
}

impl PlayerUpgradeState {
    /// Creates an empty upgrade state: no levels, no research, no modifiers.
    ///
    /// `const`, so a `static` empty state can stand in for owners without a player slot.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            weapon_levels: BTreeMap::new(),
            armor_levels: BTreeMap::new(),
            shield_level: 0,
            completed_upgrade_slugs: BTreeSet::new(),
            unit_stat_modifiers: BTreeMap::new(),
            unlocked_abilities: BTreeMap::new(),
        }
    }

    /// Atomically applies effects and completed research identity.
    ///
    /// # Errors
    /// On any cumulative stat overflow returns typed evidence without changing state.
    pub fn apply_upgrade(
        &mut self,
        upgrade_slug: &str,
        effects: &[UpgradeEffect],
    ) -> Result<(), UpgradeApplicationError> {
        // Research is infrequent; staging the complete player state keeps all
        // effects, unlocks and completion identity atomic on checked failure.
        let mut staged = self.clone();
        staged
            .completed_upgrade_slugs
            .insert(upgrade_slug.to_string());
        for effect in effects {
            match effect {
                UpgradeEffect::WeaponDamageLevel {
                    weapon_class,
                    level,
                } => {
                    staged.weapon_levels.insert(*weapon_class, *level);
                }
                UpgradeEffect::ArmorLevel { armor_class, level } => {
                    staged.armor_levels.insert(*armor_class, *level);
                }
                UpgradeEffect::ShieldLevel { level } => {
                    staged.shield_level = *level;
                }
                UpgradeEffect::ModifyUnitStat {
                    target_slug,
                    max_hp_delta,
                    move_speed_delta,
                    sight_delta,
                    weapon_range_delta,
                    armor_delta,
                    attack_cooldown_delta,
                    bonus_damage_delta,
                } => {
                    let entry = staged
                        .unit_stat_modifiers
                        .entry(target_slug.clone())
                        .or_default();
                    let overflow = |stat| UpgradeApplicationError {
                        target_slug: target_slug.clone(),
                        stat,
                    };
                    entry.max_hp_delta = entry
                        .max_hp_delta
                        .checked_add(*max_hp_delta)
                        .ok_or_else(|| overflow(UpgradeStat::MaxHp))?;
                    entry.move_speed_delta = entry
                        .move_speed_delta
                        .checked_add(*move_speed_delta)
                        .ok_or_else(|| overflow(UpgradeStat::MoveSpeed))?;
                    entry.sight_delta = entry
                        .sight_delta
                        .checked_add(*sight_delta)
                        .ok_or_else(|| overflow(UpgradeStat::Sight))?;
                    entry.weapon_range_delta = entry
                        .weapon_range_delta
                        .checked_add(*weapon_range_delta)
                        .ok_or_else(|| overflow(UpgradeStat::WeaponRange))?;
                    entry.armor_delta = entry
                        .armor_delta
                        .checked_add(*armor_delta)
                        .ok_or_else(|| overflow(UpgradeStat::Armor))?;
                    entry.attack_cooldown_delta = entry
                        .attack_cooldown_delta
                        .checked_add(*attack_cooldown_delta)
                        .ok_or_else(|| overflow(UpgradeStat::AttackCooldown))?;
                    entry.bonus_damage_delta = entry
                        .bonus_damage_delta
                        .checked_add(*bonus_damage_delta)
                        .ok_or_else(|| overflow(UpgradeStat::BonusDamage))?;
                }
                UpgradeEffect::UnlockAbility {
                    target_slug,
                    ability_slug,
                } => {
                    staged
                        .unlocked_abilities
                        .entry(target_slug.clone())
                        .or_default()
                        .insert(ability_slug.clone());
                }
                // The completed slug inserted above is the whole unlock; the hit, the channel, the
                // stance's motion (plan `2026-12-08-zerg-burrow` D-4), the weapon's range or the
                // cast range (plan `2026-12-10-weapon-and-ability-range-upgrades` D-1) or the
                // carrier's spec query (plan `2026-12-07-transport-unload-cadence` D-A9) reads it.
                UpgradeEffect::WeaponHitEffect { .. }
                | UpgradeEffect::ModifyModeTiming { .. }
                | UpgradeEffect::ModifyMorphTiming { .. }
                | UpgradeEffect::ModifyModeMotion { .. }
                | UpgradeEffect::ModifyWeapon { .. }
                | UpgradeEffect::ModifyAbilityRange { .. }
                | UpgradeEffect::ModifyTransport { .. } => {}
            }
        }
        *self = staged;
        Ok(())
    }
}
