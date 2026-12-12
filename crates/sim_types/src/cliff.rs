//! How a ground unit crosses cliffs (plan `2026-12-10-cliff-walkers-and-jumpers` D-1 and
//! Amendment 1 C-1, C-5).
//!
//! # Responsibility
//! Defines [`CliffTraversalSpec`], the catalog capability of a cliff walker (5.0.14 mover
//! `PathMode Scaler`, the Colossus) or a cliff jumper (`PathMode Jumper` with the `CBehaviorJump`
//! `ReaperJump`, the Reaper), and [`CliffJumpSpec`], one jump's motion. The simulation reads the
//! spec, never a unit identity or a `MoverType`, for terrain: `sim_core` turns
//! [`CliffTraversalSpec::max_level_step`] into the unit's terrain class (a `sim_map`
//! `TerrainClass`) and the pathfinder builds one navigation mesh per class.
//!
//! # Invariants
//! - Catalog data, not hashed: a unit's spec is implied by its hashed archetype.
//! - Authored in the simulation's units and stored as authored (C-5): distances in world units,
//!   speeds in world units per tick, durations in ticks. The loader converts nothing.
//! - Validated at catalog load (`sim_core`): the spec is present exactly on a `CliffWalker` or
//!   `CliffJumper` default stance, the jump exactly on a `CliffJumper`; the step lies in
//!   [`MIN_LEVEL_STEP`]`..=`[`MAX_LEVEL_STEP`]; ranges, the span and the speed are positive, the
//!   span covers both initiate ranges, the land adjustments and the apex clearance are
//!   nonnegative, and the pre-launch and post-land pauses last at least one tick.

use crate::math::SimScalar;
use serde::{Deserialize, Serialize};

/// The smallest cliff step a cliff mover may author, in cliff levels: a spec that steps nothing
/// is a ground unit, which authors no spec.
pub const MIN_LEVEL_STEP: u8 = 1;

/// The largest cliff step a cliff mover may author, in cliff levels: the map's three playable
/// levels differ by at most this much (`sim_map` `CliffLevel`).
pub const MAX_LEVEL_STEP: u8 = 3;

/// How a ground unit crosses cliffs (5.0.14 mover `PathMode Scaler` or `Jumper`; plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-1).
///
/// A walker (`jump: None`) routes and steps across a flat cliff edge whose two cells differ by
/// at most [`Self::max_level_step`] levels. A jumper (`jump: Some`) routes with the same class
/// but walks as ground and crosses only by jumping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliffTraversalSpec {
    /// Largest difference of cliff levels between the two flat cells of a cliff edge this unit
    /// crosses, in levels, [`MIN_LEVEL_STEP`] to [`MAX_LEVEL_STEP`].
    pub max_level_step: u8,
    /// `Some` for a jumper, which walks as ground and crosses only by jumping (5.0.14
    /// `CBehaviorJump`); `None` for a walker, which steps across.
    #[serde(default)]
    pub jump: Option<CliffJumpSpec>,
}

impl CliffTraversalSpec {
    /// Whether this unit crosses cliffs by jumping rather than by stepping.
    #[must_use]
    pub const fn is_jumper(&self) -> bool {
        self.jump.is_some()
    }
}

/// One cliff jump's motion (5.0.14 `CBehaviorJump` `ReaperJump`, `liberty` BehaviorData:853–871,
/// and its mover `ReaperJumpDown`, `liberty` MoverData:383–406; plan D-1, Amendment 1 C-1, C-5).
///
/// Distances are world units, the speed world units per tick, durations ticks (5.0.14 seconds
/// rounded to the nearest tick, as the catalog's other durations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliffJumpSpec {
    /// Greatest distance from the cliff edge at which a jump up begins (`InitiateRangeUp`), world
    /// units, positive.
    pub initiate_range_up: SimScalar,
    /// Greatest distance from the cliff edge at which a jump down begins
    /// (`InitiateRangeDown`), world units, positive.
    pub initiate_range_down: SimScalar,
    /// Greatest distance from launch to landing (`JumpRangeMax`), world units, at least the sum
    /// of both initiate ranges.
    pub max_span: SimScalar,
    /// How far beyond the edge a jump up lands at least (`LandAdjustmentUp`), world units,
    /// nonnegative (C-1).
    pub land_adjustment_up: SimScalar,
    /// How far beyond the edge a jump down lands at least (`LandAdjustmentDown`), world units,
    /// nonnegative (C-1).
    pub land_adjustment_down: SimScalar,
    /// Flight speed (the jump mover's `Speed`), world units per tick, positive.
    pub flight_speed: SimScalar,
    /// Ticks the unit holds still before it leaves the ground (`DurationPreLaunch`), at least 1.
    pub pre_launch_ticks: u32,
    /// Ticks the unit holds still after it lands (`DurationPostLand`), at least 1.
    pub post_land_ticks: u32,
    /// Ticks after the post-land pause during which no new jump may begin
    /// (`DurationMoveOut`).
    pub move_out_ticks: u32,
    /// Height of the drawn arc above its higher end (the mover's first
    /// `AdaptableParabolaClearance` value), world units, nonnegative. Read by presentation only.
    pub apex_clearance: SimScalar,
}

impl CliffJumpSpec {
    /// The landing adjustment for a jump up (`true`) or down (`false`), world units.
    #[must_use]
    pub const fn land_adjustment(&self, up: bool) -> SimScalar {
        if up {
            self.land_adjustment_up
        } else {
            self.land_adjustment_down
        }
    }

    /// The initiate range for a jump up (`true`) or down (`false`), world units.
    #[must_use]
    pub const fn initiate_range(&self, up: bool) -> SimScalar {
        if up {
            self.initiate_range_up
        } else {
            self.initiate_range_down
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jump() -> CliffJumpSpec {
        CliffJumpSpec {
            initiate_range_up: SimScalar::from_num(3) / SimScalar::from_num(2),
            initiate_range_down: SimScalar::ONE / SimScalar::from_num(2),
            max_span: SimScalar::from_num(12),
            land_adjustment_up: SimScalar::ZERO,
            land_adjustment_down: SimScalar::ONE,
            flight_speed: SimScalar::from_num(392) / SimScalar::from_num(1000),
            pre_launch_ticks: 1,
            post_land_ticks: 1,
            move_out_ticks: 1,
            apex_clearance: SimScalar::from_num(5) / SimScalar::from_num(4),
        }
    }

    #[test]
    fn a_walker_is_no_jumper_and_a_jumper_is_one() {
        let walker = CliffTraversalSpec {
            max_level_step: 1,
            jump: None,
        };
        let jumper = CliffTraversalSpec {
            max_level_step: 2,
            jump: Some(jump()),
        };
        assert!(!walker.is_jumper());
        assert!(jumper.is_jumper());
    }

    #[test]
    fn direction_selects_the_up_or_down_value() {
        let spec = jump();
        assert_eq!(spec.initiate_range(true), spec.initiate_range_up);
        assert_eq!(spec.initiate_range(false), spec.initiate_range_down);
        assert_eq!(spec.land_adjustment(true), SimScalar::ZERO);
        assert_eq!(spec.land_adjustment(false), SimScalar::ONE);
    }

    #[test]
    fn the_jump_defaults_to_none_and_unknown_fields_are_refused(
    ) -> Result<(), ron::error::SpannedError> {
        let walker: CliffTraversalSpec = ron::from_str("(max_level_step: 1)")?;
        assert_eq!(walker.jump, None);
        assert!(ron::from_str::<CliffTraversalSpec>("(max_level_step: 1, step: 2)").is_err());
        Ok(())
    }
}
