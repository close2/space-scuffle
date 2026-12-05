//! Warp-in capability specs: what a gate structure authors about warping units into a power field
//! (plan `2026-12-02-morphs-larva-warpin-power` D-11, D-13; WP6).
//!
//! # Responsibility
//! `StarCraft` II 5.0.14's Warp Gate trains nothing in a queue: its `CAbilWarpTrain`
//! (`WarpGateTrain`) places the product at once, anywhere the owner's power field reaches and the
//! owner sees, where the unit then "warps in" for 16 Normal seconds (`InfoArray Time 16`),
//! 3.2 times faster on a fast field (`PowerUserWarpable` `PowerStageArray MinPowerLevel 2`
//! `RateMultiplierArray Progress 3.2`), and dies if the field is lost (`KillIfUnpowered`). Each
//! warp spends the gate's one charge (`Charge CountMax 1`), which comes back after the product's
//! own time (`TimeUse`: 28, 32 or 45 Normal seconds). This module names those parts as plain
//! capability data on the gate's archetype, keyed by nothing but that archetype (charter §3.3):
//! - [`WarpTrainSpec`] is the gate's warp ability: the network it warps into, the warp time, the
//!   fast level and rate, the vitals a warping unit starts with, and its products.
//! - [`WarpProduct`] is one product and its charge time.
//!
//! # How it fits
//! `sim_core`'s catalog reads `warp_train` from a row of `structures.ron`, resolves the network
//! name and the product slugs, and checks every product against the complete catalog. The
//! simulation's warp-in admission and countdown (`sim_core::production`) read the resolved spec.
//! Nothing here is hashed: archetypes are catalog data.
//!
//! # Invariants
//! - A loaded spec has positive warp ticks, a fast rate of at least 1, a fast level of at least
//!   1, a start fraction in (0, 1], and at least one product, each a distinct mobile unit that
//!   provides no supply, with a positive charge time.

use crate::ids::UnitTypeId;
use crate::math::SimScalar;
use crate::power::PowerNetworkId;
use serde::{Deserialize, Serialize};

/// One unit a gate warps in and the time its charge takes to come back (5.0.14 `CAbilWarpTrain`
/// `InfoArray` `Charge TimeUse`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpProduct {
    /// The unit warped in.
    pub unit: UnitTypeId,
    /// Ticks until the gate's charge is ready again after warping this unit, exact (Normal
    /// seconds × 25 ÷ 1.4); positive.
    pub charge_ticks: SimScalar,
}

/// A gate's warp ability (5.0.14 `CAbilWarpTrain` with the warping unit's `CAbilWarpable` and
/// `PowerUserWarpable`; plan `2026-12-02-morphs-larva-warpin-power` D-13).
///
/// A warp-in places the product at a point where its owner's level on [`Self::network`] is at
/// least 1. The unit gains progress each tick, 1 on level 1 and [`Self::fast_rate`] from
/// [`Self::fast_level`] up, and completes when its progress reaches [`Self::ticks`]; on level 0
/// it dies, with its cost refunded and the gate's charge made ready. Its life and shields start
/// at [`Self::vital_start`] of their maxima and rise in proportion to its progress.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpTrainSpec {
    /// The power network whose fields the gate warps into (`PowerUserWarpable` `PowerLink`).
    pub network: PowerNetworkId,
    /// The warp's duration on level 1, exact ticks (`InfoArray Time 16`: 285.714); positive.
    pub ticks: SimScalar,
    /// The level from which the warp runs at [`Self::fast_rate`] (`MinPowerLevel 2`); at least 1.
    pub fast_level: u8,
    /// Progress per tick from [`Self::fast_level`] up (`RateMultiplierArray Progress 3.2`); at
    /// least 1.
    pub fast_rate: SimScalar,
    /// The fraction of their maxima a warping unit's life and shields start at
    /// (`CAbilWarpable` `VitalStartFactor` Life and Shields 0.1); in (0, 1].
    pub vital_start: SimScalar,
    /// The units the gate warps in, each with its charge time; distinct, not empty.
    pub products: Vec<WarpProduct>,
}

impl WarpTrainSpec {
    /// The product entry for `unit`, if the gate warps it in.
    #[must_use]
    pub fn product(&self, unit: UnitTypeId) -> Option<&WarpProduct> {
        self.products.iter().find(|product| product.unit == unit)
    }

    /// Progress a warping unit gains in one tick on power level `level`: 1 below
    /// [`Self::fast_level`], [`Self::fast_rate`] from it up. (Level 0 kills the unit instead; the
    /// caller decides that first.)
    #[must_use]
    pub fn rate_at(&self, level: u8) -> SimScalar {
        if level >= self.fast_level {
            self.fast_rate
        } else {
            SimScalar::ONE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WarpProduct, WarpTrainSpec};
    use crate::{PowerNetworkId, SimScalar, UnitTypeId};

    fn spec() -> WarpTrainSpec {
        WarpTrainSpec {
            network: PowerNetworkId(0),
            ticks: SimScalar::from_num(285.714),
            fast_level: 2,
            fast_rate: SimScalar::from_num(3.2),
            vital_start: SimScalar::from_num(0.1),
            products: vec![
                WarpProduct {
                    unit: UnitTypeId(4),
                    charge_ticks: SimScalar::from_i32(500),
                },
                WarpProduct {
                    unit: UnitTypeId(22),
                    charge_ticks: SimScalar::from_num(571.428),
                },
            ],
        }
    }

    #[test]
    fn the_rate_is_one_below_the_fast_level_and_the_fast_rate_from_it() {
        let spec = spec();
        assert_eq!(spec.rate_at(1), SimScalar::ONE);
        assert_eq!(spec.rate_at(2), SimScalar::from_num(3.2));
        assert_eq!(spec.rate_at(3), SimScalar::from_num(3.2));
    }

    #[test]
    fn a_product_is_found_by_its_unit() {
        let spec = spec();
        assert_eq!(
            spec.product(UnitTypeId(22)).map(|p| p.charge_ticks),
            Some(SimScalar::from_num(571.428))
        );
        assert!(spec.product(UnitTypeId(5)).is_none());
    }
}
