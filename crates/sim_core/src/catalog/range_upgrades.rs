//! Weapon keys and the validation of range upgrades (plan
//! `2026-12-10-weapon-and-ability-range-upgrades` D-2, D-5).
//!
//! # Responsibility
//! - **Weapon keys (D-2).** Every weapon of an archetype carries the [`WeaponKey`] it is authored
//!   under, so every copy the combat phase steps still knows which weapon it is.
//!   [`assign_weapon_keys`] sets them when the unit catalog registers an archetype, by the
//!   convention of the presentation block: `weapon` is [`WeaponSlot::Primary`], `air_weapon`
//!   [`WeaponSlot::Air`], `ground_weapon` the archetype's ground slot ([`WeaponSlot::Ground`] for
//!   a structure or a unit that authored its ground weapon apart from `weapon`, else `Primary`);
//!   a slot that defaults to `weapon` (a copy of it) is that weapon and carries its key (the
//!   ground slot's when `weapon` is the ground weapon); a mode's `ground_weapon_override` takes
//!   the ground slot and the mode's index, its
//!   `air_weapon_override` `Air` and the mode's index.
//! - **Validation (D-5).** [`UnitCatalog::validate_range_upgrades`] refuses, with a typed
//!   [`SimCoreError::CatalogInvalidValue`] naming the upgrade and the field, every
//!   [`UpgradeEffect::ModifyWeapon`] and [`UpgradeEffect::ModifyAbilityRange`] the simulation
//!   could not apply: an unknown target, slot, mode or ability name; a target with a legacy
//!   `SiegeModeToggle` ability (its sieged weapon is authored inside the ability, where no key
//!   names it apart from the ground weapon); an ability name two
//!   abilities share; a cast range that is not positive; a line delta on a weapon whose area is
//!   not a line with a count, or one that would run past the line's offsets; deltas whose sum could carry a range, a scan or a cast range below 0; and a
//!   zoned mode whose researched cast range would leave its zone uncovered or beyond its leash.
//!
//! # How it fits
//! [`UnitCatalog::register`] assigns keys; [`UnitCatalog::validate_upgrade_references`] runs the
//! validation after the other upgrade checks. The range readers (`SimWorld::effective_weapon_range`,
//! `SimWorld::effective_scan_range`, `SimWorld::effective_cast_range`) read only effects that
//! passed it.
//!
//! # Invariants
//! On a loaded catalog each weapon's key names its place on the archetype, distinct weapons of
//! one archetype have distinct keys, and every range, scan range and cast range stays
//! non-negative under every set of completed upgrades.

use super::{UnitArchetype, UnitCatalog};
use crate::error::{SimCoreError, SimResult};
use crate::upgrades::UpgradeCatalog;
use sim_types::{
    AbilityEffectSpec, ShapeKind, SimScalar, SplashShape, UpgradeEffect, WeaponKey, WeaponSlot,
    WeaponSpec,
};
use std::collections::BTreeMap;

/// The slot under which `arch`'s ground-plane weapon is authored, which a mode's ground
/// override also takes: [`WeaponSlot::Ground`] for a structure or a unit whose `ground_weapon`
/// differs from its `weapon` (keys aside), else [`WeaponSlot::Primary`]. The rule of the
/// presentation block (`world/presentation.rs`).
pub(crate) fn ground_slot(arch: &UnitArchetype) -> WeaponSlot {
    let differs = match (&arch.ground_weapon, &arch.weapon) {
        (Some(ground), Some(primary)) => !same_weapon(ground, primary),
        (None, None) => false,
        _ => true,
    };
    if matches!(arch.shape, ShapeKind::BuildingDome { .. }) || differs {
        WeaponSlot::Ground
    } else {
        WeaponSlot::Primary
    }
}

/// Whether `a` and `b` are the same authored weapon, whatever their keys.
fn same_weapon(a: &WeaponSpec, b: &WeaponSpec) -> bool {
    WeaponSpec {
        key: b.key,
        ..a.clone()
    } == *b
}

/// Sets the [`WeaponSpec::key`] of every weapon of `arch` (D-2). A mode whose index does not fit
/// a `u8` keeps no index; [`validate_weapon_keys`] refuses such an archetype at load.
pub(super) fn assign_weapon_keys(arch: &mut UnitArchetype) {
    let ground = ground_slot(arch);
    let key = |slot, mode| WeaponKey { slot, mode };
    // A slot that defaults to the archetype's `weapon` (a copy of it) is that weapon, so it
    // carries that weapon's key: the ground slot's when `weapon` is also the ground weapon.
    let primary = arch.weapon.as_ref().map(|weapon| {
        let is_ground = arch
            .ground_weapon
            .as_ref()
            .is_some_and(|ground_weapon| same_weapon(ground_weapon, weapon));
        if is_ground {
            key(ground, None)
        } else {
            key(WeaponSlot::Primary, None)
        }
    });
    let copies = |slot: &Option<WeaponSpec>| {
        slot.as_ref()
            .zip(arch.weapon.as_ref())
            .is_some_and(|(copy, weapon)| same_weapon(copy, weapon))
    };
    let (ground_copy, air_copy) = (copies(&arch.ground_weapon), copies(&arch.air_weapon));
    if let (Some(weapon), Some(primary)) = (arch.weapon.as_mut(), primary) {
        weapon.key = primary;
    }
    if let Some(weapon) = arch.ground_weapon.as_mut() {
        weapon.key = primary.filter(|_| ground_copy).unwrap_or(key(ground, None));
    }
    if let Some(weapon) = arch.air_weapon.as_mut() {
        weapon.key = primary
            .filter(|_| air_copy)
            .unwrap_or(key(WeaponSlot::Air, None));
    }
    for (index, mode) in arch.modes.iter_mut().enumerate() {
        let index = u8::try_from(index).ok();
        if let Some(Some(weapon)) = mode.ground_weapon_override.as_mut() {
            weapon.key = key(ground, index);
        }
        if let Some(Some(weapon)) = mode.air_weapon_override.as_mut() {
            weapon.key = key(WeaponSlot::Air, index);
        }
    }
}

/// Every weapon `arch` authors, the archetype's own and its modes' overrides.
pub(crate) fn authored_weapons(arch: &UnitArchetype) -> impl Iterator<Item = &WeaponSpec> {
    let modes = arch.modes.iter().flat_map(|mode| {
        [&mode.ground_weapon_override, &mode.air_weapon_override]
            .into_iter()
            .flatten()
            .flatten()
    });
    [&arch.weapon, &arch.ground_weapon, &arch.air_weapon]
        .into_iter()
        .flatten()
        .chain(modes)
}

/// Refuses an archetype whose weapons' keys are not unique (D-2): more modes than a `u8` index
/// names, or two different weapons under one key. The archetype's `weapon` and the
/// `ground_weapon` it defaults to are one weapon under one key.
///
/// # Errors
/// [`SimCoreError::CatalogInvalidValue`] naming the archetype.
pub(super) fn validate_weapon_keys(arch: &UnitArchetype) -> SimResult<()> {
    let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
        definition: arch.slug.clone(),
        field: field.to_owned(),
        reason,
    };
    if arch.modes.len() > usize::from(u8::MAX) + 1 {
        return Err(invalid(
            "modes",
            "at most 256 modes: a weapon key names its mode by a u8 index",
        ));
    }
    let mut seen: BTreeMap<WeaponKey, &WeaponSpec> = BTreeMap::new();
    for weapon in authored_weapons(arch) {
        if let Some(earlier) = seen.insert(weapon.key, weapon) {
            if !same_weapon(earlier, weapon) {
                return Err(invalid(
                    "weapon key",
                    "two different weapons of one archetype share a slot and mode",
                ));
            }
        }
    }
    Ok(())
}

/// The weapon of `arch` under `slot` and the mode named `mode` (`None`: the archetype's own),
/// as an upgrade names it.
pub(crate) fn weapon_named<'a>(
    arch: &'a UnitArchetype,
    slot: WeaponSlot,
    mode: Option<&str>,
) -> Option<&'a WeaponSpec> {
    let mode = match mode {
        Some(name) => Some(
            arch.modes
                .iter()
                .position(|candidate| candidate.mode_name == name)
                .and_then(|index| u8::try_from(index).ok())?,
        ),
        None => None,
    };
    let key = WeaponKey { slot, mode };
    authored_weapons(arch).find(|weapon| weapon.key == key)
}

/// The least scan range a unit of `arch` has in any stance: its own and every mode's override
/// (`Entity::scan_range`).
fn least_scan_range(arch: &UnitArchetype) -> SimScalar {
    arch.modes
        .iter()
        .filter_map(|mode| mode.scan_range_override)
        .fold(arch.scan_range, SimScalar::min)
}

/// The least and greatest sums of a set of signed deltas: every negative one, every positive
/// one; [`Span::add`] returns `None` when a sum overflows.
#[derive(Clone, Copy)]
struct Span {
    least: SimScalar,
    greatest: SimScalar,
}

impl Span {
    const fn at(base: SimScalar) -> Self {
        Self {
            least: base,
            greatest: base,
        }
    }

    fn add(self, delta: SimScalar) -> Option<Self> {
        Some(if delta < SimScalar::ZERO {
            Self {
                least: self.least.checked_add(delta)?,
                greatest: self.greatest,
            }
        } else {
            Self {
                least: self.least,
                greatest: self.greatest.checked_add(delta)?,
            }
        })
    }
}

/// A researched weapon as upgrades name it: the target archetype's slug, the slot and the mode.
type WeaponName<'a> = (&'a str, WeaponSlot, Option<&'a str>);

/// What the validation accumulates per researched weapon or ability.
#[derive(Default)]
struct Sums<'a> {
    /// The range span, the scan span and the line's researched searches of each researched
    /// weapon.
    weapons: BTreeMap<WeaponName<'a>, (Span, Span, u32)>,
    /// (target, ability name) → cast range span.
    casts: BTreeMap<(&'a str, &'a str), Span>,
}

/// The refusal of `upgrade`'s `field` for `reason`.
fn refusal(upgrade: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: upgrade.to_owned(),
        field: field.to_owned(),
        reason,
    }
}

impl UnitCatalog {
    /// Checks every [`UpgradeEffect::ModifyWeapon`] and [`UpgradeEffect::ModifyAbilityRange`] of
    /// `upgrades` against this catalog (plan `2026-12-10-weapon-and-ability-range-upgrades` D-5).
    /// Run after every archetype is registered.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the upgrade and the broken field.
    pub(super) fn validate_range_upgrades(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let mut sums = Sums::default();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                self.check_weapon_change(&upgrade.slug, effect, &mut sums)?;
                self.check_cast_change(&upgrade.slug, effect, &mut sums)?;
            }
        }
        self.validate_zone_coverage(upgrades, &sums.casts)
    }

    /// The weapon `effect` of `upgrade` names, when it is a [`UpgradeEffect::ModifyWeapon`]:
    /// its target exists and has no legacy siege toggle, its mode exists, and its slot and mode
    /// name a weapon. `None` for any other effect.
    fn changed_weapon<'a>(
        &'a self,
        upgrade: &str,
        effect: &UpgradeEffect,
    ) -> SimResult<Option<(&'a UnitArchetype, &'a WeaponSpec)>> {
        let UpgradeEffect::ModifyWeapon {
            target_slug,
            weapon,
            mode,
            ..
        } = effect
        else {
            return Ok(None);
        };
        let target = self.get_by_slug(target_slug).ok_or_else(|| {
            refusal(
                upgrade,
                "ModifyWeapon.target_slug",
                "must reference an archetype in the unit catalog",
            )
        })?;
        // The legacy siege toggle authors its weapon inside the ability, where no key names it
        // apart from the ground weapon.
        if target
            .abilities
            .iter()
            .any(|ability| matches!(ability.effect, AbilityEffectSpec::SiegeModeToggle { .. }))
        {
            return Err(refusal(
                upgrade,
                "ModifyWeapon.target_slug",
                "must not name an archetype with a SiegeModeToggle ability, whose sieged weapon \
                 no weapon key names",
            ));
        }
        if let Some(name) = mode {
            target.get_mode(name).ok_or_else(|| {
                refusal(
                    upgrade,
                    "ModifyWeapon.mode",
                    "must name a mode the target archetype has",
                )
            })?;
        }
        let spec = weapon_named(target, *weapon, mode.as_deref()).ok_or_else(|| {
            refusal(
                upgrade,
                "ModifyWeapon.weapon",
                "must name a weapon the target authors in that slot and mode",
            )
        })?;
        Ok(Some((target, spec)))
    }

    /// D-5 rule 1 for `effect` of `upgrade`, when it is a [`UpgradeEffect::ModifyWeapon`]: it
    /// names a weapon ([`Self::changed_weapon`]); a line delta only on a line; and, summed in
    /// `sums` with every earlier change of the same weapon, the range and the scan range plus
    /// every negative delta stay non-negative and every sum representable.
    fn check_weapon_change<'a>(
        &self,
        upgrade: &str,
        effect: &'a UpgradeEffect,
        sums: &mut Sums<'a>,
    ) -> SimResult<()> {
        let Some((target, spec)) = self.changed_weapon(upgrade, effect)? else {
            return Ok(());
        };
        let UpgradeEffect::ModifyWeapon {
            target_slug,
            weapon,
            mode,
            range_delta,
            scan_range_delta,
            line_count_delta,
        } = effect
        else {
            return Ok(());
        };
        // A line that counts its searches, and the offsets it may run (D-6).
        let line = match spec.splash.as_ref().map(|splash| &splash.shape) {
            Some(SplashShape::Line(line)) => line.count.map(|count| (count, line.offsets.len())),
            _ => None,
        };
        if *line_count_delta > 0 && line.is_none() {
            return Err(refusal(
                upgrade,
                "ModifyWeapon.line_count_delta",
                "must be 0 unless the weapon's area is a line with a count",
            ));
        }
        let overflow = || {
            refusal(
                upgrade,
                "ModifyWeapon",
                "the deltas must keep the weapon's range and scan representable",
            )
        };
        let (range, scan, searches) = sums
            .weapons
            .entry((target_slug.as_str(), *weapon, mode.as_deref()))
            .or_insert((
                Span::at(spec.max_range),
                Span::at(least_scan_range(target)),
                0,
            ));
        *searches = searches.saturating_add(u32::from(*line_count_delta));
        if let Some((count, offsets)) = line {
            let runs = u32::from(count).saturating_add(*searches);
            if usize::try_from(runs).map_or(true, |runs| runs > offsets) {
                return Err(refusal(
                    upgrade,
                    "ModifyWeapon.line_count_delta",
                    "the line's count plus every researched search must not pass its offsets",
                ));
            }
        }
        *range = range.add(*range_delta).ok_or_else(overflow)?;
        *scan = scan.add(*scan_range_delta).ok_or_else(overflow)?;
        if range.least < SimScalar::ZERO {
            return Err(refusal(
                upgrade,
                "ModifyWeapon.range_delta",
                "the weapon's range plus every negative delta must not be negative",
            ));
        }
        if scan.least < SimScalar::ZERO {
            return Err(refusal(
                upgrade,
                "ModifyWeapon.scan_range_delta",
                "the scan range plus every negative delta must not be negative",
            ));
        }
        Ok(())
    }

    /// D-5 rule 2 for `effect` of `upgrade`, when it is a [`UpgradeEffect::ModifyAbilityRange`]:
    /// exactly one ability of an existing target carries the name, its cast range is positive,
    /// and, summed in `sums` with every earlier change of it, the cast range plus every negative
    /// delta stays non-negative and every sum representable.
    fn check_cast_change<'a>(
        &self,
        upgrade: &str,
        effect: &'a UpgradeEffect,
        sums: &mut Sums<'a>,
    ) -> SimResult<()> {
        let UpgradeEffect::ModifyAbilityRange {
            target_slug,
            ability_name,
            cast_range_delta,
        } = effect
        else {
            return Ok(());
        };
        let field = "ModifyAbilityRange.ability_name";
        let target = self.get_by_slug(target_slug).ok_or_else(|| {
            refusal(
                upgrade,
                "ModifyAbilityRange.target_slug",
                "must reference an archetype in the unit catalog",
            )
        })?;
        let mut named = target
            .abilities
            .iter()
            .filter(|ability| ability.name == *ability_name);
        let (Some(ability), None) = (named.next(), named.next()) else {
            return Err(refusal(
                upgrade,
                field,
                "must name exactly one ability of the target archetype",
            ));
        };
        if ability.cast_range <= SimScalar::ZERO {
            return Err(refusal(
                upgrade,
                field,
                "must name an ability with a positive cast range",
            ));
        }
        let field = "ModifyAbilityRange.cast_range_delta";
        let span = sums
            .casts
            .entry((target_slug.as_str(), ability_name.as_str()))
            .or_insert(Span::at(ability.cast_range));
        *span = span.add(*cast_range_delta).ok_or_else(|| {
            refusal(
                upgrade,
                field,
                "the deltas must keep the cast range representable",
            )
        })?;
        if span.least < SimScalar::ZERO {
            return Err(refusal(
                upgrade,
                field,
                "the cast range plus every negative delta must not be negative",
            ));
        }
        Ok(())
    }

    /// D-5 rule 3, zone coverage (rule 2 of the plan's §2.2): for each switch into a zoned mode,
    /// every upgrade's cast-range delta on the switch is matched, in the same upgrade, by a range
    /// delta at least as large on the mode's ground override, so a unit cast from its full range
    /// still reaches the far edge of its circle; and the switch's cast range plus every positive
    /// delta plus the archetype's collision radius stays within the zone's leash.
    fn validate_zone_coverage(
        &self,
        upgrades: &UpgradeCatalog,
        casts: &BTreeMap<(&str, &str), Span>,
    ) -> SimResult<()> {
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyAbilityRange {
                    target_slug,
                    ability_name,
                    cast_range_delta,
                } = effect
                else {
                    continue;
                };
                let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
                    definition: upgrade.slug.clone(),
                    field: field.to_owned(),
                    reason,
                };
                let Some(target) = self.get_by_slug(target_slug) else {
                    continue;
                };
                let zoned = target
                    .abilities
                    .iter()
                    .find(|ability| ability.name == *ability_name)
                    .and_then(|ability| match &ability.effect {
                        AbilityEffectSpec::SwitchMode { mode_name } => target.get_mode(mode_name),
                        _ => None,
                    })
                    .and_then(|mode| mode.zone.as_ref().map(|zone| (mode, zone)));
                let Some((mode, zone)) = zoned else {
                    continue;
                };
                let slot = ground_slot(target);
                let covered = upgrade.effects.iter().any(|other| {
                    matches!(
                        other,
                        UpgradeEffect::ModifyWeapon {
                            target_slug: weapon_target,
                            weapon,
                            mode: Some(weapon_mode),
                            range_delta,
                            ..
                        } if weapon_target == target_slug
                            && *weapon == slot
                            && *weapon_mode == mode.mode_name
                            && *range_delta >= *cast_range_delta
                    )
                });
                if !covered {
                    return Err(invalid(
                        "ModifyAbilityRange.cast_range_delta",
                        "a zoned switch's cast-range delta needs a range delta at least as large, \
                         in the same upgrade, on the zoned mode's ground weapon",
                    ));
                }
                let greatest = casts
                    .get(&(target_slug.as_str(), ability_name.as_str()))
                    .map_or(SimScalar::ZERO, |span| span.greatest);
                if greatest.saturating_add(target.collision_radius) > zone.leash {
                    return Err(invalid(
                        "ModifyAbilityRange.cast_range_delta",
                        "a zoned switch's researched cast range plus the unit's radius must stay \
                         within the zone's leash",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::test_support::shipped_catalogs;
    use crate::upgrades::UpgradeDef;
    use sim_types::{FactionId, UnitModeSpec};

    fn s(value: f64) -> SimScalar {
        SimScalar::from_num(value)
    }

    /// The shipped archetype with a switch into a zoned mode, the switch's name, the mode's name
    /// and its index (found by capability: the Liberator analogue today).
    fn zoned(catalog: &UnitCatalog) -> (UnitArchetype, String, String, u8) {
        catalog
            .archetypes()
            .find_map(|arch| {
                arch.abilities.iter().find_map(|ability| {
                    let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                        return None;
                    };
                    let index = arch
                        .modes
                        .iter()
                        .position(|mode| mode.mode_name == *mode_name && mode.zone.is_some())?;
                    Some((
                        arch.clone(),
                        ability.name.clone(),
                        mode_name.clone(),
                        u8::try_from(index).ok()?,
                    ))
                })
            })
            .expect("invariant: the shipped catalog has a switch into a zoned mode")
    }

    fn upgrade(effects: Vec<UpgradeEffect>) -> UpgradeCatalog {
        UpgradeCatalog::from_definitions([UpgradeDef {
            upgrade_id: 1,
            slug: "probe".to_owned(),
            name: "probe".to_owned(),
            display_name: "probe".to_owned(),
            faction: FactionId(0),
            level: 1,
            mineral_cost: 0,
            gas_cost: 0,
            research_ticks: 1,
            researched_at: "lab".to_owned(),
            requires_structures: Vec::new(),
            effects,
        }])
        .expect("invariant: one upgrade with a unique id and slug")
    }

    fn weapon(
        target: &str,
        slot: WeaponSlot,
        mode: Option<&str>,
        range: SimScalar,
    ) -> UpgradeEffect {
        UpgradeEffect::ModifyWeapon {
            target_slug: target.to_owned(),
            weapon: slot,
            mode: mode.map(str::to_owned),
            range_delta: range,
            scan_range_delta: SimScalar::ZERO,
            line_count_delta: 0,
        }
    }

    fn cast(target: &str, ability: &str, delta: SimScalar) -> UpgradeEffect {
        UpgradeEffect::ModifyAbilityRange {
            target_slug: target.to_owned(),
            ability_name: ability.to_owned(),
            cast_range_delta: delta,
        }
    }

    /// The field a refusal names, or a panic naming what passed.
    fn refused_field(catalog: &UnitCatalog, effects: Vec<UpgradeEffect>) -> String {
        match catalog.validate_range_upgrades(&upgrade(effects)) {
            Err(SimCoreError::CatalogInvalidValue {
                definition, field, ..
            }) => {
                assert_eq!(definition, "probe", "the refusal names the upgrade");
                field
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    /// D-2: every shipped weapon carries the key of its place, by the presentation block's
    /// convention, and keys are unique within each archetype.
    #[test]
    fn shipped_weapons_carry_the_key_of_their_place() {
        let catalog = shipped_catalogs().units;
        for arch in catalog.archetypes() {
            assert!(validate_weapon_keys(arch).is_ok(), "{}", arch.slug);
            let ground = ground_slot(arch);
            let copy_of_weapon = |slot: &Option<WeaponSpec>| {
                slot.as_ref()
                    .zip(arch.weapon.as_ref())
                    .is_some_and(|(copy, weapon)| same_weapon(copy, weapon))
            };
            if let Some(weapon) = &arch.weapon {
                let expected = if copy_of_weapon(&arch.ground_weapon) {
                    ground
                } else {
                    WeaponSlot::Primary
                };
                assert_eq!(weapon.key.slot, expected, "{}", arch.slug);
            }
            for (slot, own) in [
                (&arch.ground_weapon, ground),
                (&arch.air_weapon, WeaponSlot::Air),
            ] {
                if let Some(weapon) = slot {
                    let expected = if copy_of_weapon(slot) {
                        arch.weapon.as_ref().map_or(own, |primary| primary.key.slot)
                    } else {
                        own
                    };
                    assert_eq!(weapon.key.slot, expected, "{}", arch.slug);
                    assert_eq!(weapon.key.mode, None);
                }
            }
            for (index, mode) in arch.modes.iter().enumerate() {
                let index = u8::try_from(index).ok();
                if let Some(Some(weapon)) = &mode.ground_weapon_override {
                    assert_eq!(
                        weapon.key,
                        WeaponKey {
                            slot: ground,
                            mode: index
                        }
                    );
                }
                if let Some(Some(weapon)) = &mode.air_weapon_override {
                    assert_eq!(
                        weapon.key,
                        WeaponKey {
                            slot: WeaponSlot::Air,
                            mode: index
                        }
                    );
                }
            }
        }
    }

    /// D-2: a mode count a `u8` index cannot name, and two different weapons under one key, are
    /// refused.
    #[test]
    fn keys_that_cannot_be_unique_are_refused() {
        let catalog = shipped_catalogs().units;
        let (arch, _, _, index) = zoned(&catalog);
        let mut many = arch.clone();
        let filler: UnitModeSpec = many.modes[usize::from(index)].clone();
        many.modes = vec![filler; 257];
        assert!(matches!(
            validate_weapon_keys(&many),
            Err(SimCoreError::CatalogInvalidValue { field, .. }) if field == "modes"
        ));
        let mut clash = arch;
        let mut other = clash.modes[usize::from(index)].clone();
        if let Some(Some(weapon)) = other.ground_weapon_override.as_mut() {
            weapon.max_range += s(1.0);
        }
        clash.modes.push(other);
        // Keys as a registered archetype carries them, then one forced onto another's.
        assign_weapon_keys(&mut clash);
        let last = clash.modes.len() - 1;
        if let Some(Some(weapon)) = clash.modes[last].ground_weapon_override.as_mut() {
            weapon.key.mode = Some(index);
        }
        assert!(matches!(
            validate_weapon_keys(&clash),
            Err(SimCoreError::CatalogInvalidValue { field, .. }) if field == "weapon key"
        ));
    }

    /// D-5 rules 1, 2 and 4: a matched pair passes; each broken reference is refused with the
    /// field it breaks.
    #[test]
    fn range_upgrades_are_validated_against_the_catalog() {
        let catalog = shipped_catalogs().units;
        let (arch, switch, mode, _) = zoned(&catalog);
        let slug = arch.slug.as_str();
        let pair = || {
            vec![
                cast(slug, &switch, s(3.0)),
                weapon(slug, WeaponSlot::Primary, Some(&mode), s(3.0)),
            ]
        };
        assert!(catalog.validate_range_upgrades(&upgrade(pair())).is_ok());

        let mut unknown = pair();
        unknown.push(weapon("no_such_unit", WeaponSlot::Primary, None, s(1.0)));
        assert_eq!(refused_field(&catalog, unknown), "ModifyWeapon.target_slug");
        let unknown_mode = vec![weapon(
            slug,
            WeaponSlot::Primary,
            Some("no_such_mode"),
            s(1.0),
        )];
        assert_eq!(refused_field(&catalog, unknown_mode), "ModifyWeapon.mode");
        let unknown_slot = vec![weapon(slug, WeaponSlot::Ground, Some(&mode), s(1.0))];
        assert_eq!(refused_field(&catalog, unknown_slot), "ModifyWeapon.weapon");
        let unknown_ability = vec![cast(slug, "No Such Ability", s(1.0))];
        assert_eq!(
            refused_field(&catalog, unknown_ability),
            "ModifyAbilityRange.ability_name"
        );
        let negative = vec![weapon(slug, WeaponSlot::Primary, Some(&mode), s(-100.0))];
        assert_eq!(
            refused_field(&catalog, negative),
            "ModifyWeapon.range_delta"
        );
        let mut scan = weapon(slug, WeaponSlot::Primary, Some(&mode), s(0.0));
        if let UpgradeEffect::ModifyWeapon {
            scan_range_delta, ..
        } = &mut scan
        {
            *scan_range_delta = s(-100.0);
        }
        assert_eq!(
            refused_field(&catalog, vec![scan]),
            "ModifyWeapon.scan_range_delta"
        );
        let mut line = weapon(slug, WeaponSlot::Primary, Some(&mode), s(0.0));
        if let UpgradeEffect::ModifyWeapon {
            line_count_delta, ..
        } = &mut line
        {
            *line_count_delta = 2;
        }
        assert_eq!(
            refused_field(&catalog, vec![line]),
            "ModifyWeapon.line_count_delta",
            "the zoned mode's weapon is not a line"
        );
        // A counted line: the researched searches may not run past its offsets.
        let (liner, slot, liner_mode, room) = catalog
            .archetypes()
            .find_map(|arch| {
                authored_weapons(arch).find_map(|weapon| {
                    let SplashShape::Line(line) = &weapon.splash.as_ref()?.shape else {
                        return None;
                    };
                    let room = line.offsets.len().checked_sub(usize::from(line.count?))?;
                    let mode = weapon
                        .key
                        .mode
                        .and_then(|index| arch.modes.get(usize::from(index)))
                        .map(|mode| mode.mode_name.clone());
                    Some((arch.slug.clone(), weapon.key.slot, mode, room))
                })
            })
            .expect("invariant: the shipped catalog has a counted line");
        let lengthen = |delta: usize| UpgradeEffect::ModifyWeapon {
            target_slug: liner.clone(),
            weapon: slot,
            mode: liner_mode.clone(),
            range_delta: SimScalar::ZERO,
            scan_range_delta: SimScalar::ZERO,
            line_count_delta: u16::try_from(delta).expect("invariant: a small count"),
        };
        assert!(catalog
            .validate_range_upgrades(&upgrade(vec![lengthen(room)]))
            .is_ok());
        assert_eq!(
            refused_field(&catalog, vec![lengthen(room), lengthen(1)]),
            "ModifyWeapon.line_count_delta",
            "two researches together pass the offsets"
        );
    }

    /// D-5 rule 2: an ability name two abilities share is refused, and so is a cast range that
    /// is not positive.
    #[test]
    fn an_ambiguous_or_rangeless_ability_is_refused() {
        let mut catalog = shipped_catalogs().units;
        let (arch, switch, mode, _) = zoned(&catalog);
        let mut twin = arch.clone();
        let copy = twin
            .abilities
            .iter()
            .find(|ability| ability.name == switch)
            .cloned()
            .expect("invariant: the switch exists");
        twin.abilities.push(copy);
        catalog.register(twin);
        let effects = vec![
            cast(&arch.slug, &switch, s(1.0)),
            weapon(&arch.slug, WeaponSlot::Primary, Some(&mode), s(1.0)),
        ];
        assert_eq!(
            refused_field(&catalog, effects.clone()),
            "ModifyAbilityRange.ability_name"
        );
        let mut rangeless = arch;
        for ability in &mut rangeless.abilities {
            if ability.name == switch {
                ability.cast_range = SimScalar::ZERO;
            }
        }
        catalog.register(rangeless);
        assert_eq!(
            refused_field(&catalog, effects),
            "ModifyAbilityRange.ability_name"
        );
    }

    /// D-5 rule 3: a zoned switch's cast delta must be matched in the same upgrade by a range
    /// delta as large on the mode's weapon, and the researched cast range plus the unit's
    /// radius must stay within the leash.
    #[test]
    fn a_zoned_switch_keeps_its_zone_covered_and_leashed() {
        let catalog = shipped_catalogs().units;
        let (arch, switch, mode, index) = zoned(&catalog);
        let slug = arch.slug.as_str();
        let unmatched = vec![cast(slug, &switch, s(3.0))];
        assert_eq!(
            refused_field(&catalog, unmatched),
            "ModifyAbilityRange.cast_range_delta"
        );
        let short = vec![
            cast(slug, &switch, s(3.0)),
            weapon(slug, WeaponSlot::Primary, Some(&mode), s(2.0)),
        ];
        assert_eq!(
            refused_field(&catalog, short),
            "ModifyAbilityRange.cast_range_delta"
        );
        let leash = arch.modes[usize::from(index)]
            .zone
            .as_ref()
            .map(|zone| zone.leash)
            .expect("invariant: the mode is zoned");
        let cast_range = arch
            .abilities
            .iter()
            .find(|ability| ability.name == switch)
            .map(|ability| ability.cast_range)
            .expect("invariant: the switch exists");
        // Exactly to the leash passes; a fixed-point step beyond is refused.
        let fits = leash - cast_range - arch.collision_radius;
        let at_leash = vec![
            cast(slug, &switch, fits),
            weapon(slug, WeaponSlot::Primary, Some(&mode), fits),
        ];
        assert!(catalog.validate_range_upgrades(&upgrade(at_leash)).is_ok());
        let beyond = fits + SimScalar::from_raw(1);
        let past = vec![
            cast(slug, &switch, beyond),
            weapon(slug, WeaponSlot::Primary, Some(&mode), beyond),
        ];
        assert_eq!(
            refused_field(&catalog, past),
            "ModifyAbilityRange.cast_range_delta"
        );
    }
}
