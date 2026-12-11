//! The one rule for a researched weapon range, scan range, line length and cast range (plan
//! `2026-12-10-weapon-and-ability-range-upgrades` D-3, D-4, D-6 and Amendment 1, A1.2).
//!
//! # Responsibility
//! [`WeaponResearch`] answers, for a weapon or an ability of an archetype and its owner's
//! research:
//! - the weapon's range: its authored `max_range`, plus the archetype-wide
//!   `ModifyUnitStat::weapon_range_delta`, plus every completed `ModifyWeapon::range_delta` that
//!   names this weapon (by its [`sim_types::WeaponKey`]);
//! - the scan range the unit acquires with when it scans with that weapon: its stance's scan
//!   range plus every completed `ModifyWeapon::scan_range_delta` on the weapon (5.0.14
//!   `MinScanRange`);
//! - an ability's cast range: its authored `cast_range` plus every completed
//!   `ModifyAbilityRange::cast_range_delta` on it;
//! - the searches a line weapon adds (`ModifyWeapon::line_count_delta`).
//!
//! Statuses apply after it, where the readers apply them today.
//!
//! # How it fits
//! Every reader of a weapon's range (acquisition, the weapon step, the movement phase's weapon
//! band) and every reader of a placed cast's range goes through it, so two code paths cannot
//! state the rule twice. It borrows the world's upgrade states and upgrade catalog apart, so a
//! phase that holds the entities mutably can still build it.
//!
//! # Invariants
//! - The unlock is the completed upgrade slug, which is hashed; no state is added.
//! - An archetype without a `ModifyWeapon` or `ModifyAbilityRange` costs one map probe of the
//!   upgrade catalog's index, which returns an empty slice.
//! - Catalog validation (`catalog/range_upgrades.rs`) keeps every sum non-negative and
//!   representable on a loaded catalog; the non-fallible readers saturate, as the range sum did
//!   before this module, and agree with the checked one wherever validation passed.

use crate::catalog::{UnitArchetype, WeaponSpec};
use crate::entity::Entity;
use crate::movement::MovementMathError;
use crate::upgrades::UpgradeCatalog;
use crate::SimWorld;
use sim_types::{AbilitySpec, PerPlayer, PlayerId, PlayerUpgradeState, SimScalar, WeaponKey};

/// The research a range read needs: the upgrade state of every player and the upgrade
/// catalog's index of weapon and cast-range changes. Two borrows, so a phase that holds the
/// entities mutably can still build it from the world's other fields.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WeaponResearch<'a> {
    upgrades: &'a PerPlayer<PlayerUpgradeState>,
    unlocks: &'a UpgradeCatalog,
}

impl<'a> WeaponResearch<'a> {
    /// The research of `upgrades` (the world's `player_upgrades`) and `unlocks` (its upgrade
    /// catalog).
    pub(crate) const fn new(
        upgrades: &'a PerPlayer<PlayerUpgradeState>,
        unlocks: &'a UpgradeCatalog,
    ) -> Self {
        Self { upgrades, unlocks }
    }

    /// The upgrade state `owner` fights with ([`SimWorld::upgrades_of`]).
    pub(crate) fn state(self, owner: PlayerId) -> &'a PlayerUpgradeState {
        SimWorld::upgrades_of(self.upgrades, owner)
    }

    /// The sum of the completed `ModifyWeapon` range deltas on `weapon` of `arch`, and of their
    /// scan deltas, for `owner`; `None` when a sum overflows.
    fn weapon_deltas(
        self,
        arch: &UnitArchetype,
        key: WeaponKey,
        owner: PlayerId,
    ) -> Option<(SimScalar, SimScalar, u16)> {
        let state = self.state(owner);
        self.unlocks
            .researched_weapon_changes(state, arch, key)
            .try_fold(
                (SimScalar::ZERO, SimScalar::ZERO, 0_u16),
                |(range, scan, line), unlock| {
                    Some((
                        range.checked_add(unlock.range_delta)?,
                        scan.checked_add(unlock.scan_range_delta)?,
                        line.checked_add(unlock.line_count_delta)?,
                    ))
                },
            )
    }

    /// The range of `weapon` (of `arch`) for `owner` before statuses, world units (D-3): its
    /// `max_range`, the archetype-wide `weapon_range_delta`, then every completed
    /// `ModifyWeapon::range_delta` naming the weapon.
    ///
    /// # Errors
    /// [`MovementMathError::Unrepresentable`] when a sum overflows. A negative result is
    /// returned as it is; a caller that needs a distance refuses it.
    pub(crate) fn checked_range(
        self,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
        owner: PlayerId,
    ) -> Result<SimScalar, MovementMathError> {
        let archetype_delta = self
            .state(owner)
            .unit_stat_modifiers
            .get(&arch.slug)
            .map_or(SimScalar::ZERO, |m| m.weapon_range_delta);
        let (weapon_delta, _, _) = self
            .weapon_deltas(arch, weapon.key, owner)
            .ok_or(MovementMathError::Unrepresentable)?;
        weapon
            .max_range
            .checked_add(archetype_delta)
            .and_then(|range| range.checked_add(weapon_delta))
            .ok_or(MovementMathError::Unrepresentable)
    }

    /// [`Self::checked_range`], saturating where it would fail (never on a validated catalog).
    pub(crate) fn range(
        self,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
        owner: PlayerId,
    ) -> SimScalar {
        self.checked_range(arch, weapon, owner)
            .unwrap_or(SimScalar::MAX)
    }

    /// The scan range a unit of `arch` owned by `owner`, whose stance scans `base` world units,
    /// acquires with when it scans with `weapon`: `base` plus every completed
    /// `ModifyWeapon::scan_range_delta` naming the weapon (5.0.14 `MinScanRange`; plan Amendment
    /// 1, A1.2). Never negative.
    pub(crate) fn scan_range(
        self,
        base: SimScalar,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
        owner: PlayerId,
    ) -> SimScalar {
        let delta = self
            .weapon_deltas(arch, weapon.key, owner)
            .map_or(SimScalar::MAX, |(_, scan, _)| scan);
        base.saturating_add(delta).max(SimScalar::ZERO)
    }

    /// The range of `weapon` (of `arch`) for `owner` before statuses, and the scan range a stance
    /// scanning `base` world units acquires with when it scans with it: [`Self::range`] and
    /// [`Self::scan_range`] with one read of the index, for acquisition's per-candidate test.
    pub(crate) fn range_and_scan(
        self,
        base: SimScalar,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
        owner: PlayerId,
    ) -> (SimScalar, SimScalar) {
        let archetype_delta = self
            .state(owner)
            .unit_stat_modifiers
            .get(&arch.slug)
            .map_or(SimScalar::ZERO, |m| m.weapon_range_delta);
        let (range_delta, scan_delta) = self
            .weapon_deltas(arch, weapon.key, owner)
            .map_or((SimScalar::MAX, SimScalar::MAX), |(range, scan, _)| {
                (range, scan)
            });
        let range = weapon
            .max_range
            .saturating_add(archetype_delta)
            .saturating_add(range_delta);
        (range, base.saturating_add(scan_delta).max(SimScalar::ZERO))
    }

    /// The searches `owner`'s research adds to the line of `arch`'s weapon `key` (D-6): the sum
    /// of the completed `ModifyWeapon::line_count_delta` naming it, saturating (validation keeps
    /// every sum within the authored offsets).
    pub(crate) fn line_count_bonus(
        self,
        arch: &UnitArchetype,
        key: WeaponKey,
        owner: PlayerId,
    ) -> u16 {
        let state = self.state(owner);
        self.unlocks
            .researched_weapon_changes(state, arch, key)
            .fold(0_u16, |line, unlock| {
                line.saturating_add(unlock.line_count_delta)
            })
    }

    /// The cast range of `ability` of `arch` for `owner`, world units (D-4): its `cast_range`
    /// plus every completed `ModifyAbilityRange::cast_range_delta` naming it, saturating.
    pub(crate) fn cast_range(
        self,
        arch: &UnitArchetype,
        ability: &AbilitySpec,
        owner: PlayerId,
    ) -> SimScalar {
        let state = self.state(owner);
        self.unlocks
            .cast_range_changes(&arch.slug)
            .iter()
            .filter(|unlock| {
                unlock.ability_name == ability.name
                    && state.completed_upgrade_slugs.contains(&unlock.upgrade_slug)
            })
            .fold(ability.cast_range, |range, unlock| {
                range.saturating_add(unlock.cast_range_delta)
            })
    }
}

impl SimWorld {
    /// The research context of this world for range reads ([`WeaponResearch`]).
    pub(crate) fn weapon_research(&self) -> WeaponResearch<'_> {
        WeaponResearch::new(&self.player_upgrades, &self.upgrade_catalog)
    }

    /// The cast range of `ability` for `caster`, world units: the ability's `cast_range` plus
    /// the caster's owner's completed `ModifyAbilityRange` deltas on it (plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` D-4). The authored range for a caster whose
    /// archetype is not in the catalog.
    #[must_use]
    pub fn effective_cast_range(&self, caster: &Entity, ability: &AbilitySpec) -> SimScalar {
        self.catalog
            .get(caster.unit_type_id)
            .map_or(ability.cast_range, |arch| {
                self.weapon_research()
                    .cast_range(arch, ability, caster.owner)
            })
    }

    /// The range of `entity`'s `weapon` (of archetype `arch`) after its owner's research and its
    /// statuses, and the scan range it acquires with when it scans with that weapon
    /// ([`Self::effective_scan_range`]), world units; acquisition reads both per candidate.
    pub(crate) fn acquisition_reach(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
    ) -> (SimScalar, SimScalar) {
        let (range, scan) = self.weapon_research().range_and_scan(
            entity.scan_range(arch),
            arch,
            weapon,
            entity.owner,
        );
        (
            entity.status_modifiers().weapon_range(range, weapon.melee),
            scan,
        )
    }

    /// The scan range `entity` (of archetype `arch`) acquires with when it scans with `weapon`,
    /// world units: its stance's scan range ([`Entity::scan_range`]) plus its owner's completed
    /// `ModifyWeapon::scan_range_delta` on the weapon (plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` Amendment 1, A1.2). Acquisition takes the
    /// greater of it and the weapon's effective range.
    #[must_use]
    pub fn effective_scan_range(
        &self,
        entity: &Entity,
        arch: &UnitArchetype,
        weapon: &WeaponSpec,
    ) -> SimScalar {
        self.weapon_research()
            .scan_range(entity.scan_range(arch), arch, weapon, entity.owner)
    }
}
