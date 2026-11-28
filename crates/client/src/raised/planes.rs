//! Per-archetype strike plane lookup for raised targets (plan
//! `2026-11-28-raised-bubble-mist-pillar` D-7).
//!
//! # Responsibility
//! Owns [`StrikePlane`] and the Bevy resource [`StrikePlanes`], classifying whether a strike
//! against a raised target lands [`StrikePlane::Aloft`] (on the raised bubble) or
//! [`StrikePlane::Foot`] (on the mist pillar's ground foot).
//!
//! # How it fits
//! Built once per session from [`UnitCatalog`] at startup, on [`CatalogResource`] reload, and on
//! [`BattleSession`](crate::battle_pipeline::session::BattleSession) prepare. Effect placement
//! ([`crate::effects::struck`]) and foot-ripple recording ([`crate::effects::systems`]) consult
//! [`StrikePlanes`] without branching on unit identities (charter §3.3, C5).
//!
//! # Invariants
//! - A strike lands [`StrikePlane::Aloft`] when the attacker's fired weapon is in
//!   [`WeaponSlot::Air`], OR when the attacker's weapon set in effect (the archetype's default or
//!   the mode named by `WeaponKey::mode`) has an air weapon; otherwise [`StrikePlane::Foot`].
//! - Missing or unknown [`EffectSource`]s and events without [`StrikeEnds`](sim_types::StrikeEnds)
//!   return [`StrikePlane::Aloft`], preserving existing placement behaviour.
//! - Zero heap allocations on lookup (dense `UnitTypeId` index + binary search over sorted keys).

use bevy::prelude::*;
use sim_core::catalog::{UnitArchetype, UnitCatalog};
use sim_types::snapshot::CombatEventVisual;
use sim_types::{EffectSource, UnitTypeId, WeaponKey, WeaponSlot};

use crate::effects::struck::strike_ends;
use crate::CatalogResource;

/// Which vertical plane a strike against a raised unit lands on (plan
/// `2026-11-28-raised-bubble-mist-pillar` D-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrikePlane {
    /// Strikes the raised bubble itself (anti-air weapons and synthetic events).
    Aloft,
    /// Strikes the mist pillar's foot on the ground (melee and ground-only weapons).
    Foot,
}

/// Dense [`UnitTypeId`]-indexed table of per-weapon [`StrikePlane`] entries built once from the
/// active [`UnitCatalog`] (plan `2026-11-28-raised-bubble-mist-pillar` D-7).
// PERFORMANCE RATIONALE:
// Why: Every admitted strike event is classified against the attacker's weapon set on the hot
//      event path; re-scanning the catalog's modes or hashing on each event would add overhead.
// What: A dense `Vec` indexed by `UnitTypeId`, holding a small `WeaponKey`-sorted slice searched
//       by binary search with zero steady-state allocations.
// Trade-off: Allocates one small `Vec<(WeaponKey, StrikePlane)>` per unit type once at session
//      start in exchange for O(log W) allocation-free lookups.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct StrikePlanes {
    by_type: Vec<Vec<(WeaponKey, StrikePlane)>>,
}

impl StrikePlanes {
    /// Builds the strike-plane table once from `catalog`.
    #[must_use]
    pub fn from_catalog(catalog: &UnitCatalog) -> Self {
        let mut by_type = Vec::new();
        for archetype in catalog.archetypes() {
            let index = usize::from(archetype.unit_type_id.0);
            if by_type.len() <= index {
                by_type.resize_with(index + 1, Vec::new);
            }
            by_type[index] = build_unit_table(archetype);
        }
        Self { by_type }
    }

    /// Builds a table from explicit `(UnitTypeId, Vec<(WeaponKey, StrikePlane)>)` entries.
    #[must_use]
    pub fn from_entries(
        entries: impl IntoIterator<Item = (UnitTypeId, Vec<(WeaponKey, StrikePlane)>)>,
    ) -> Self {
        let mut by_type = Vec::new();
        for (unit_type, mut table) in entries {
            table.sort_unstable_by_key(|(key, _)| *key);
            table.dedup_by_key(|(key, _)| *key);
            let index = usize::from(unit_type.0);
            if by_type.len() <= index {
                by_type.resize_with(index + 1, Vec::new);
            }
            by_type[index] = table;
        }
        Self { by_type }
    }

    /// Returns `true` if the table holds no unit entries yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_type.iter().all(Vec::is_empty)
    }

    /// Returns the [`StrikePlane`] for an attack from `source` against a raised target.
    ///
    /// Returns [`StrikePlane::Aloft`] when `source.weapon.slot == WeaponSlot::Air`, or when
    /// `source` is not found in the table.
    #[must_use]
    pub fn plane_for(&self, source: EffectSource) -> StrikePlane {
        if source.weapon.slot == WeaponSlot::Air {
            return StrikePlane::Aloft;
        }
        let Some(table) = self.by_type.get(usize::from(source.unit_type.0)) else {
            return StrikePlane::Aloft;
        };
        table
            .binary_search_by_key(&source.weapon, |(key, _)| *key)
            .ok()
            .map_or(StrikePlane::Aloft, |index| table[index].1)
    }

    /// Returns the [`StrikePlane`] for `event` against a raised target.
    ///
    /// Missing [`EffectSource`] or missing [`StrikeEnds`](sim_types::StrikeEnds) returns
    /// [`StrikePlane::Aloft`], preserving existing fallback behaviour for synthetic events.
    #[must_use]
    pub fn for_event(&self, event: &CombatEventVisual) -> StrikePlane {
        let (Some(source), Some(_ends)) = (event.source(), strike_ends(event)) else {
            return StrikePlane::Aloft;
        };
        self.plane_for(source)
    }
}

/// Builds the sorted `(WeaponKey, StrikePlane)` list for one `archetype`.
fn build_unit_table(archetype: &UnitArchetype) -> Vec<(WeaponKey, StrikePlane)> {
    let default_has_air = archetype.air_weapon.is_some();
    let default_plane = if default_has_air {
        StrikePlane::Aloft
    } else {
        StrikePlane::Foot
    };
    let mut entries = Vec::with_capacity(3 + archetype.modes.len() * 3);
    push_stance_entries(&mut entries, None, default_plane);
    for (index, mode) in archetype.modes.iter().enumerate() {
        let Ok(mode_idx) = u8::try_from(index) else {
            continue;
        };
        let mode_has_air = mode
            .air_weapon_override
            .as_ref()
            .map_or(default_has_air, Option::is_some);
        let mode_plane = if mode_has_air {
            StrikePlane::Aloft
        } else {
            StrikePlane::Foot
        };
        push_stance_entries(&mut entries, Some(mode_idx), mode_plane);
    }
    entries.sort_unstable_by_key(|(key, _)| *key);
    entries.dedup_by_key(|(key, _)| *key);
    entries
}

/// Appends the three [`WeaponSlot`] entries for `mode` (`None` = default stance).
fn push_stance_entries(
    entries: &mut Vec<(WeaponKey, StrikePlane)>,
    mode: Option<u8>,
    ground_plane: StrikePlane,
) {
    entries.push((
        WeaponKey {
            slot: WeaponSlot::Primary,
            mode,
        },
        ground_plane,
    ));
    entries.push((
        WeaponKey {
            slot: WeaponSlot::Ground,
            mode,
        },
        ground_plane,
    ));
    entries.push((
        WeaponKey {
            slot: WeaponSlot::Air,
            mode,
        },
        StrikePlane::Aloft,
    ));
}

/// Rebuilds [`StrikePlanes`] from [`CatalogResource`] at startup and whenever the catalog changes.
pub fn sync_strike_planes(
    catalog: Option<Res<'_, CatalogResource>>,
    mut planes: ResMut<'_, StrikePlanes>,
) {
    let Some(catalog) = catalog else {
        return;
    };
    *planes = StrikePlanes::from_catalog(&catalog.0);
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;
    use sim_types::{EntityId, PlayerId, StrikeEnds, WeaponSpec};

    fn source(unit_type: UnitTypeId, slot: WeaponSlot, mode: Option<u8>) -> EffectSource {
        EffectSource {
            unit_type,
            weapon: WeaponKey { slot, mode },
        }
    }

    #[test]
    fn u5_air_slot_is_always_aloft() {
        let mut units = sim_fixtures::shipped_catalogs().units;
        let ground_only_id = units
            .archetypes()
            .find(|arch| arch.air_weapon.is_none() && arch.modes.is_empty())
            .expect("shipped catalog has a ground-only archetype without modes")
            .unit_type_id;
        // Even if a mode disables air weapons, an explicit Air slot fires Aloft.
        let mode_template = units
            .archetypes()
            .find_map(|a| a.modes.first().cloned())
            .expect("shipped catalog has at least one mode");
        let arch = units.get_mut(ground_only_id).expect("ground-only unit");
        let mut disabled_air_mode = mode_template;
        disabled_air_mode.air_weapon_override = Some(None);
        arch.modes.push(disabled_air_mode);

        let planes = StrikePlanes::from_catalog(&units);
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Air, None)),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Air, Some(0))),
            StrikePlane::Aloft
        );
    }

    #[test]
    fn u5_ground_only_archetype_lands_at_foot() {
        let units = sim_fixtures::shipped_catalogs().units;
        let ground_only_id = units
            .archetypes()
            .find(|arch| arch.air_weapon.is_none() && arch.modes.is_empty())
            .expect("shipped catalog has a ground-only archetype")
            .unit_type_id;
        let planes = StrikePlanes::from_catalog(&units);
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Primary, None)),
            StrikePlane::Foot
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Ground, None)),
            StrikePlane::Foot
        );
    }

    #[test]
    fn u5_twin_weapon_archetype_firing_ground_slot_lands_aloft() {
        let units = sim_fixtures::shipped_catalogs().units;
        let twin_id = units
            .archetypes()
            .find(|arch| {
                arch.air_weapon.is_some()
                    && (arch.ground_weapon.is_some() || arch.weapon.is_some())
            })
            .expect("shipped catalog has a twin-weapon archetype")
            .unit_type_id;
        let planes = StrikePlanes::from_catalog(&units);
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Ground, None)),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Primary, None)),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Air, None)),
            StrikePlane::Aloft
        );
    }

    #[test]
    fn u5_mode_override_adds_or_removes_air_weapon() {
        let mut units = sim_fixtures::shipped_catalogs().units;
        let sample_weapon: WeaponSpec = units
            .archetypes()
            .find_map(|arch| arch.air_weapon.clone().or_else(|| arch.weapon.clone()))
            .expect("shipped catalog has a weapon");
        let mode_template = units
            .archetypes()
            .find_map(|arch| arch.modes.first().cloned())
            .expect("shipped catalog has a mode template");

        // 1. Ground-only archetype gains an air weapon in mode 0.
        let ground_only_id = units
            .archetypes()
            .find(|arch| arch.air_weapon.is_none() && arch.modes.is_empty())
            .expect("ground-only archetype")
            .unit_type_id;
        {
            let arch = units.get_mut(ground_only_id).expect("ground-only");
            let mut add_air = mode_template.clone();
            add_air.mode_name = "add_air".to_string();
            add_air.air_weapon_override = Some(Some(sample_weapon));
            let mut keep_default = mode_template.clone();
            keep_default.mode_name = "keep_default".to_string();
            keep_default.air_weapon_override = None;
            arch.modes.push(add_air);
            arch.modes.push(keep_default);
        }

        // 2. Twin-weapon archetype loses its air weapon in mode 0.
        let twin_id = units
            .archetypes()
            .find(|arch| {
                arch.air_weapon.is_some()
                    && (arch.ground_weapon.is_some() || arch.weapon.is_some())
                    && arch.modes.is_empty()
            })
            .expect("twin-weapon archetype without modes")
            .unit_type_id;
        {
            let arch = units.get_mut(twin_id).expect("twin");
            let mut remove_air = mode_template;
            remove_air.mode_name = "remove_air".to_string();
            remove_air.air_weapon_override = Some(None);
            arch.modes.push(remove_air);
        }

        let planes = StrikePlanes::from_catalog(&units);
        // Mode adding air weapon flips Primary/Ground from Foot to Aloft; mode 1 inherits Foot.
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Primary, None)),
            StrikePlane::Foot
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Primary, Some(0))),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Ground, Some(0))),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Primary, Some(1))),
            StrikePlane::Foot
        );

        // Mode removing air weapon flips Primary/Ground from Aloft to Foot.
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Ground, None)),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Ground, Some(0))),
            StrikePlane::Foot
        );
        assert_eq!(
            planes.plane_for(source(twin_id, WeaponSlot::Primary, Some(0))),
            StrikePlane::Foot
        );
    }

    #[test]
    fn u5_missing_source_or_missing_strike_ends_returns_aloft() {
        let units = sim_fixtures::shipped_catalogs().units;
        let ground_only_id = units
            .archetypes()
            .find(|arch| arch.air_weapon.is_none() && arch.modes.is_empty())
            .expect("ground-only archetype")
            .unit_type_id;
        let planes = StrikePlanes::from_catalog(&units);

        // Unknown unit type and unknown mode both default to Aloft.
        assert_eq!(
            planes.plane_for(source(UnitTypeId(u16::MAX), WeaponSlot::Primary, None)),
            StrikePlane::Aloft
        );
        assert_eq!(
            planes.plane_for(source(ground_only_id, WeaponSlot::Primary, Some(99))),
            StrikePlane::Aloft
        );

        // Synthetic strike event without StrikeEnds returns Aloft even for a ground-only source.
        let synthetic = CombatEventVisual::HitscanTracer {
            from: [0.0, 0.0, 0.5],
            to: [4.0, 0.0, 0.5],
            owner: PlayerId(0),
            source: source(ground_only_id, WeaponSlot::Primary, None),
            ends: None,
        };
        assert_eq!(planes.for_event(&synthetic), StrikePlane::Aloft);

        // Real strike event with StrikeEnds uses the table (Foot).
        let real_hit = CombatEventVisual::HitscanTracer {
            from: [0.0, 0.0, 0.5],
            to: [4.0, 0.0, 0.5],
            owner: PlayerId(0),
            source: source(ground_only_id, WeaponSlot::Primary, None),
            ends: Some(StrikeEnds {
                attacker: EntityId(1),
                target: EntityId(2),
            }),
        };
        assert_eq!(planes.for_event(&real_hit), StrikePlane::Foot);

        // Events without EffectSource return Aloft.
        let shatter = CombatEventVisual::BubbleShatter {
            pos: [0.0, 0.0, 0.5],
            radius: 1.0,
            is_dome: false,
            owner: PlayerId(0),
            unit_type: ground_only_id,
        };
        assert_eq!(planes.for_event(&shatter), StrikePlane::Aloft);
    }
}
