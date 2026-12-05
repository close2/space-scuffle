//! Larva capability specs: what a hatchery authors about spawning larva, and what a larva
//! authors about its own life (plan `2026-12-02-morphs-larva-warpin-power` D-8, D-14, §11; WP7).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14 makes Zerg units from larva. The Hatchery, Lair and Hive carry the
//! `SpawnLarva` behaviour (`liberty` BehaviorData:996–1036): one larva every 15 Normal seconds
//! while fewer than 3 stand by the structure, and, after a Queen's inject, extra larva one per
//! 0.25 Normal seconds up to 19, placed on a ring of offsets below the structure. The larva itself
//! carries `LarvaWander` (leash 1, range 0.6, delay 2 Normal seconds) and `DeathOffCreep` (it dies
//! once no creep lies within its radius plus 0.365), and walks on creep only (`Mover Creep`;
//! `liberty` UnitData:6931–6973). This module names those parts as plain capability data, keyed
//! by nothing but the archetype that authors them (charter §3.3):
//! - [`LarvaSpec`] is the spawner's rule (on the hatchery rows);
//! - [`LarvaBodySpec`] is the larva's own rule (on the larva row).
//!
//! The units a larva becomes are not listed here: they are the larva row's morphs
//! ([`crate::MorphSpec`] with a hatch range, 5.0.14 `LarvaTrain`, a `CAbilTrain` whose
//! `MorphUnit Egg` turns the larva into an egg until the product hatches).
//!
//! # How it fits
//! `sim_core`'s catalog reads `larva` from a row of `structures.ron` (resolving the larva's slug
//! and turning the authored offsets into spawn points) and `capabilities.larva_body` from a row of
//! `units.ron`, and checks both against the complete catalog. The simulation's larva phase reads
//! them. Nothing here is hashed: archetypes are catalog data.
//!
//! # Invariants
//! - A loaded [`LarvaSpec`] names a unit row that has a [`LarvaBodySpec`], has a natural cap of
//!   at least 1 and at most its limit, positive period and release times, and at least one spawn
//!   point.
//! - A loaded [`LarvaBodySpec`] has a positive leash, range and delay, and a radius bonus of at
//!   least zero.

use crate::ids::UnitTypeId;
use crate::math::{SimScalar, SimVec2};
use serde::{Deserialize, Serialize};

/// A structure's larva spawning (5.0.14 `CBehaviorSpawn` `SpawnLarva`; plan
/// `2026-12-02-morphs-larva-warpin-power` D-8).
///
/// Times are exact ticks (Normal seconds × 25 ÷ 1.4), distances world units. A natural spawn
/// accumulates one tick per tick while fewer than [`Self::natural_cap`] larva of the structure
/// stand, and adds one larva each time the accumulator reaches [`Self::period_ticks`]; while the
/// cap is reached the accumulator stands. Larva released by an inject come one per
/// [`Self::release_ticks`] while fewer than [`Self::limit`] stand; one that would pass the limit
/// is lost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LarvaSpec {
    /// The larva archetype spawned.
    pub larva: UnitTypeId,
    /// Larva below which the natural spawn runs (`InfoArray MaxCount 3`); at least 1.
    pub natural_cap: u8,
    /// Exact ticks between natural spawns (`Delay 15`: 267.857); positive.
    pub period_ticks: SimScalar,
    /// Larva an inject may raise the count to (`InfoArray MaxCount 19`, `Limit 19`); at least
    /// [`Self::natural_cap`].
    pub limit: u8,
    /// Exact ticks between released larva (`InfoArray Delay 0.25`: 4.464); positive.
    pub release_ticks: SimScalar,
    /// Where larva appear, relative to the structure's centre, world units: one point per
    /// authored offset (`Center` plus each `Offset` scaled so the ring's Chebyshev radius is
    /// `Range`). The `n`-th larva standing is placed at point `n` modulo their count.
    pub spawn_points: Vec<SimVec2>,
    /// World units around a spawn point searched for a free place (`Slop 1`); positive.
    pub spawn_slop: SimScalar,
}

impl LarvaSpec {
    /// The spawn point, relative to the structure's centre, of a larva spawned while `standing`
    /// larva of the structure stand: point `standing` modulo the point count; the origin when
    /// the spec has no point (a loaded spec always has one).
    #[must_use]
    pub fn spawn_point(&self, standing: usize) -> SimVec2 {
        if self.spawn_points.is_empty() {
            return SimVec2::ZERO;
        }
        self.spawn_points[standing % self.spawn_points.len()]
    }
}

/// A larva's own rules (5.0.14 `LarvaWander`, `DeathOffCreep` and `Mover Creep`; plan
/// `2026-12-02-morphs-larva-warpin-power` D-14 and §11).
///
/// Every [`Self::wander_delay_ticks`] an idle larva draws a point within
/// [`Self::wander_range`] of where it stands, kept within [`Self::wander_leash`] of where it was
/// spawned, and walks there. With [`Self::requires_creep`], a drawn point without creep is not
/// taken, and the larva dies on any tick no creep cell lies within its collision radius plus
/// [`Self::creep_radius_bonus`] of its centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LarvaBodySpec {
    /// World units from its spawn point beyond which a larva never wanders (`Leash 1`);
    /// positive.
    pub wander_leash: SimScalar,
    /// World units from its position within which a wander point is drawn (`Range 0.6`);
    /// positive.
    pub wander_range: SimScalar,
    /// Exact ticks between wander draws (`Delay 2`: 35.714); positive.
    pub wander_delay_ticks: SimScalar,
    /// Whether the larva lives and wanders on creep only (`Mover Creep`, `DeathOffCreep`).
    #[serde(default)]
    pub requires_creep: bool,
    /// World units added to the larva's collision radius in its creep test
    /// (`NotNearCreep` `RadiusBonus 0.365`, `core` ValidatorData:683–687); at least zero.
    #[serde(default)]
    pub creep_radius_bonus: SimScalar,
}

#[cfg(test)]
mod tests {
    use super::{LarvaBodySpec, LarvaSpec};
    use crate::{SimScalar, SimVec2, UnitTypeId};

    fn spec(points: Vec<SimVec2>) -> LarvaSpec {
        LarvaSpec {
            larva: UnitTypeId(1),
            natural_cap: 3,
            period_ticks: SimScalar::from_num(267.857),
            limit: 19,
            release_ticks: SimScalar::from_num(4.464),
            spawn_points: points,
            spawn_slop: SimScalar::ONE,
        }
    }

    /// The `n`-th larva takes point `n` modulo the count; no point gives the origin.
    #[test]
    fn spawn_points_cycle_with_the_count_standing() {
        let a = SimVec2::from_i32(1, -4);
        let b = SimVec2::from_i32(-1, -4);
        let ring = spec(vec![a, b]);
        assert_eq!(ring.spawn_point(0), a);
        assert_eq!(ring.spawn_point(1), b);
        assert_eq!(ring.spawn_point(2), a);
        assert_eq!(spec(Vec::new()).spawn_point(5), SimVec2::ZERO);
    }

    /// The body rule reads from RON with its defaults, and refuses an unknown field.
    #[test]
    fn the_body_rule_reads_with_defaults() -> Result<(), ron::error::SpannedError> {
        let body: LarvaBodySpec =
            ron::from_str("(wander_leash: 1.0, wander_range: 0.6, wander_delay_ticks: 35.714286)")?;
        assert!(!body.requires_creep);
        assert_eq!(body.creep_radius_bonus, SimScalar::ZERO);
        assert_eq!(body.wander_leash, SimScalar::ONE);
        assert!(ron::from_str::<LarvaBodySpec>(
            "(wander_leash: 1.0, wander_range: 0.6, wander_delay_ticks: 1.0, leash: 2.0)"
        )
        .is_err());
        Ok(())
    }
}
