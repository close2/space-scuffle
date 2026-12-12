//! The derived, unhashed per-player cache of researched weapon changes (plan
//! `2026-12-10-weapon-and-ability-range-upgrades` D-3, stop rule S-R5).
//!
//! # Responsibility
//! [`ResearchedRangeCache`] holds, for every player and every archetype of the unit catalog, the
//! sums of the completed `ModifyWeapon` range, scan and line deltas on each weapon some
//! completed change names. [`super::WeaponResearch`] reads it in place of filtering the upgrade
//! catalog's slug-keyed index on every range read.
//!
//! # How it fits
//! The cache is derived from hashed state (the completed upgrade slugs) and the catalogs, and is
//! never hashed itself. [`crate::SimWorld`] rebuilds a player's cache when research completes
//! (`research_upgrade`) and every player's when a world is built (`with_catalogs`), the two
//! points where that state is set in a match.
//!
//! # Invariants
//! - [`sum_weapon_deltas`] is the one statement of the sum; the cache stores its results and
//!   nothing else, so a cached read equals the uncached one by construction.
//! - A cache built from a different number of completed slugs than its player now has is not
//!   read ([`ResearchedRangeCache::lookup`] answers `None`), so a state edited past the two
//!   rebuild points (tests and tools write `player_upgrades` directly) falls back to the
//!   uncached sum instead of reading a stale one.

use crate::catalog::{UnitArchetype, UnitCatalog};
use crate::upgrades::UpgradeCatalog;
use sim_types::{PerPlayer, PlayerId, PlayerSlot, PlayerUpgradeState, SimScalar, WeaponKey};

/// The sums of the completed `ModifyWeapon` changes on one weapon: range delta and scan delta
/// (world units) and added line searches; `None` when a sum overflows.
pub(crate) type WeaponDeltas = Option<(SimScalar, SimScalar, u16)>;

/// The sums of a weapon no completed change names.
pub(crate) const NO_DELTAS: WeaponDeltas = Some((SimScalar::ZERO, SimScalar::ZERO, 0));

/// The sums of the completed `ModifyWeapon` changes `state` has on the weapon `key` of `arch`,
/// checked (D-3). The uncached rule; the cache stores its results.
pub(crate) fn sum_weapon_deltas(
    unlocks: &UpgradeCatalog,
    state: &PlayerUpgradeState,
    arch: &UnitArchetype,
    key: WeaponKey,
) -> WeaponDeltas {
    unlocks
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

/// One player's cached sums.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PlayerRangeCache {
    /// How many completed upgrade slugs the player had when this was built.
    completed: usize,
    /// By `UnitTypeId`: every weapon key some completed change names, with its sums. Empty for
    /// an archetype no completed change touches (no allocation).
    by_type: Vec<Vec<(WeaponKey, WeaponDeltas)>>,
}

// PERFORMANCE RATIONALE:
// Why: Acquisition, the weapon step and the movement band read a weapon's researched range for
//      every armed unit and candidate each tick. Filtering the upgrade catalog's index (a
//      `BTreeMap<String, _>` probe by archetype slug, then a completed-slug check per change)
//      on each read cost +2.9 % instructions per tick on the 400-unit and squad bench rows
//      (S-R5, evidence §6).
// What: Sum the completed changes once per player and archetype when research completes or a
//       world is built, and keep them in a table indexed by `UnitTypeId`; a read is an index and
//       a scan of the (usually empty) list of named weapons.
// Trade-off: A derived copy of hashed state that must be rebuilt where research changes; a
//            completed-slug count guards it, and debug builds check every read against the
//            uncached sum.
/// The derived per-player cache of researched weapon sums (D-3; never hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ResearchedRangeCache {
    players: PerPlayer<PlayerRangeCache>,
}

impl ResearchedRangeCache {
    /// Rebuilds every player's cache from `upgrades`, the unit `catalog` and the upgrade
    /// catalog `unlocks`.
    pub(crate) fn rebuild(
        &mut self,
        catalog: &UnitCatalog,
        unlocks: &UpgradeCatalog,
        upgrades: &PerPlayer<PlayerUpgradeState>,
    ) {
        for slot in PlayerSlot::ALL {
            self.rebuild_player(slot, catalog, unlocks, &upgrades[slot]);
        }
    }

    /// Rebuilds the cache of the player in `slot` from its upgrade `state`.
    pub(crate) fn rebuild_player(
        &mut self,
        slot: PlayerSlot,
        catalog: &UnitCatalog,
        unlocks: &UpgradeCatalog,
        state: &PlayerUpgradeState,
    ) {
        let player = &mut self.players[slot];
        player.completed = state.completed_upgrade_slugs.len();
        player.by_type.clear();
        if state.completed_upgrade_slugs.is_empty() {
            return;
        }
        for arch in catalog.archetypes() {
            let entries = archetype_entries(unlocks, state, arch);
            if entries.is_empty() {
                continue;
            }
            let index = usize::from(arch.unit_type_id.0);
            if player.by_type.len() <= index {
                player.by_type.resize_with(index + 1, Vec::new);
            }
            player.by_type[index] = entries;
        }
    }

    /// The cached sums of `owner`'s completed changes on the weapon `key` of `arch`, whose
    /// upgrade state is `state`; `None` when the cache cannot answer (no player slot, or a
    /// state changed since the last rebuild), and the caller sums uncached.
    pub(crate) fn lookup(
        &self,
        owner: PlayerId,
        state: &PlayerUpgradeState,
        arch: &UnitArchetype,
        key: WeaponKey,
    ) -> Option<WeaponDeltas> {
        if state.completed_upgrade_slugs.is_empty() {
            return Some(NO_DELTAS);
        }
        let player = &self.players[owner.slot()?];
        if player.completed != state.completed_upgrade_slugs.len() {
            return None;
        }
        let entries = player
            .by_type
            .get(usize::from(arch.unit_type_id.0))
            .map_or(&[][..], Vec::as_slice);
        Some(
            entries
                .iter()
                .find(|(named, _)| *named == key)
                .map_or(NO_DELTAS, |&(_, deltas)| deltas),
        )
    }
}

/// Every weapon key of `arch` some change `state` has completed names, with its sums, in key
/// order. A change names its slot without a mode, or its slot in every mode of its name whose
/// index fits a key (`WeaponChangeUnlock::names`); a key no change names sums to nothing.
fn archetype_entries(
    unlocks: &UpgradeCatalog,
    state: &PlayerUpgradeState,
    arch: &UnitArchetype,
) -> Vec<(WeaponKey, WeaponDeltas)> {
    let mut keys = Vec::new();
    for unlock in unlocks
        .weapon_changes(&arch.slug)
        .iter()
        .filter(|unlock| state.completed_upgrade_slugs.contains(&unlock.upgrade_slug))
    {
        match unlock.mode_name.as_deref() {
            None => keys.push(WeaponKey {
                slot: unlock.weapon,
                mode: None,
            }),
            Some(name) => keys.extend(
                arch.modes
                    .iter()
                    .enumerate()
                    .filter(|(_, mode)| mode.mode_name == name)
                    .filter_map(|(index, _)| u8::try_from(index).ok())
                    .map(|index| WeaponKey {
                        slot: unlock.weapon,
                        mode: Some(index),
                    }),
            ),
        }
    }
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter()
        .map(|key| (key, sum_weapon_deltas(unlocks, state, arch, key)))
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{sum_weapon_deltas, NO_DELTAS};
    use crate::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        PlayerId, SimVec2, Tick, TickBundle, UpgradeEffect, WeaponKey, WeaponSlot, MAX_PLAYERS,
    };
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    fn world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        Ok(crate::test_support::world(map, seed))
    }

    /// Every player, every archetype of the catalog and every key a weapon of it can carry
    /// (each slot, own or in each mode, and one mode past the last): the cache answers, and
    /// equals the uncached sum. Returns how many reads named a researched weapon.
    fn assert_cache_agrees(world: &SimWorld) -> Result<usize, Box<dyn Error>> {
        let mut researched = 0;
        for raw in 0..MAX_PLAYERS {
            let owner = PlayerId(u8::try_from(raw)?);
            let state = SimWorld::upgrades_of(&world.player_upgrades, owner);
            for arch in world.catalog.archetypes() {
                let modes = u8::try_from(arch.modes.len())?;
                let mode_keys = (0..=modes).map(Some).chain([None]);
                for mode in mode_keys {
                    for slot in [WeaponSlot::Primary, WeaponSlot::Ground, WeaponSlot::Air] {
                        let key = WeaponKey { slot, mode };
                        let uncached = sum_weapon_deltas(&world.upgrade_catalog, state, arch, key);
                        let cached = world.range_cache.lookup(owner, state, arch, key);
                        assert_eq!(
                            cached,
                            Some(uncached),
                            "{owner:?} {} {key:?}: the cache equals the uncached sum",
                            arch.slug
                        );
                        if uncached != NO_DELTAS {
                            researched += 1;
                        }
                    }
                }
            }
        }
        Ok(researched)
    }

    /// The shipped upgrades that change a weapon, by slug.
    fn weapon_upgrades(world: &SimWorld) -> Vec<String> {
        world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade
                    .effects
                    .iter()
                    .any(|effect| matches!(effect, UpgradeEffect::ModifyWeapon { .. }))
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect()
    }

    fn step(world: &mut SimWorld) {
        let tick = Tick(world.current_tick + 1);
        world.step(&TickBundle {
            tick,
            commands: Vec::new(),
            state_checksum: None,
        });
    }

    /// Plan `2026-12-10-weapon-and-ability-range-upgrades` D-3 (S-R5): over the shipped catalog,
    /// after every research of player 0 (every upgrade, in catalog order) and of player 1 (the
    /// weapon upgrades only, in reverse), the cache equals the uncached sum for every player,
    /// archetype and weapon key, and the weapon upgrades are seen.
    #[test]
    fn the_cache_equals_the_uncached_sum_over_the_catalog() -> TestResult {
        let mut world = world(0x5_45)?;
        assert_eq!(
            assert_cache_agrees(&world)?,
            0,
            "nothing is researched at load"
        );
        let all: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        for slug in &all {
            world.research_upgrade(PlayerId(0), slug)?;
            assert_cache_agrees(&world)?;
        }
        let weapon = weapon_upgrades(&world);
        assert!(!weapon.is_empty(), "the shipped catalog changes a weapon");
        for slug in weapon.iter().rev() {
            world.research_upgrade(PlayerId(1), slug)?;
            assert_cache_agrees(&world)?;
        }
        assert!(
            assert_cache_agrees(&world)? > 0,
            "the property read researched weapons"
        );
        Ok(())
    }

    /// D-3 (S-R5): research completed in the middle of a battle between the targets of the
    /// weapon upgrades rebuilds the cache, and every range read of the following ticks agrees
    /// with the uncached sum (debug builds check each read in `WeaponResearch::weapon_deltas`).
    #[test]
    fn a_mid_battle_research_rebuilds_the_cache() -> TestResult {
        let mut world = world(0x5_46)?;
        let weapon = weapon_upgrades(&world);
        let targets: Vec<_> = world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| weapon.contains(&upgrade.slug))
            .flat_map(|upgrade| upgrade.effects.iter())
            .filter_map(|effect| match effect {
                UpgradeEffect::ModifyWeapon { target_slug, .. } => Some(target_slug.clone()),
                _ => None,
            })
            .collect();
        let mut row = 0;
        for slug in &targets {
            let kind = world
                .catalog
                .archetypes()
                .find(|arch| arch.slug == *slug)
                .map(|arch| arch.unit_type_id)
                .ok_or("a weapon upgrade's target is in the catalog")?;
            world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(20, 12 + row))?;
            world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(34, 12 + row))?;
            row += 4;
        }
        for _ in 0..40 {
            step(&mut world);
        }
        for slug in &weapon {
            world.research_upgrade(PlayerId(0), slug)?;
        }
        assert!(
            assert_cache_agrees(&world)? > 0,
            "player 0's weapons changed"
        );
        for _ in 0..80 {
            step(&mut world);
        }
        assert_cache_agrees(&world)?;
        Ok(())
    }

    /// The guard: a completed slug written into the state past the rebuild points (as tests
    /// and tools may) leaves a cache that does not answer, so the reader sums uncached; a
    /// rebuild answers again.
    #[test]
    fn a_state_changed_since_the_rebuild_is_not_read() -> TestResult {
        let mut world = world(0x5_47)?;
        let slug = weapon_upgrades(&world)
            .into_iter()
            .next()
            .ok_or("a weapon upgrade")?;
        let owner = PlayerId(0);
        let slot = owner.slot().ok_or("a slot")?;
        world.player_upgrades[slot]
            .completed_upgrade_slugs
            .insert(slug);
        let arch = world.catalog.archetypes().next().ok_or("an archetype")?;
        let state = &world.player_upgrades[slot];
        assert_eq!(
            world
                .range_cache
                .lookup(owner, state, arch, WeaponKey::default()),
            None
        );
        world.range_cache.rebuild(
            &world.catalog,
            &world.upgrade_catalog,
            &world.player_upgrades,
        );
        assert_cache_agrees(&world)?;
        Ok(())
    }
}
