//! How a unit moves in one stance (plan `2026-12-08-liberator-defender-viking-landing` D-5, D-7).
//!
//! # Responsibility
//! Defines [`StanceLocomotion`]: the plane a unit occupies and its motion (speeds, accelerations,
//! turn rates, the turn-before-move flag and the radius it keeps from terrain). An archetype holds
//! one for its default stance, and a mode may author another (5.0.14's landed Viking is a ground
//! walker of its own speed); `sim_core` reads a live unit's through `Entity::locomotion`.
//!
//! # Invariants
//! - Catalog data, not hashed: the stance a unit is in is hashed, the locomotion it implies is not.
//! - Every value is resolved at load: speeds and accelerations in world units per tick (per tick
//!   squared), turn rates as binary angles per tick.

use crate::enums::MoverType;
use crate::math::{SimAngle, SimScalar};
use serde::{Deserialize, Serialize};

/// The plane and motion of one stance (plan `2026-12-08-liberator-defender-viking-landing`
/// D-5). Distances are world units; times are simulation ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StanceLocomotion {
    /// The plane and terrain rule (5.0.14 `PlaneArray` and `Mover`): ground, air, cliff walker
    /// or cliff jumper.
    pub mover_type: MoverType,
    /// Greatest speed, world units per tick.
    pub max_speed: SimScalar,
    /// Speed gained per tick while the unit's own motion speeds up, world units per tick per
    /// tick; at or above `max_speed` it is instant.
    pub acceleration: SimScalar,
    /// Speed lost per tick while a walking unit brakes into its destination, world units per tick
    /// per tick; at or above `max_speed` it stops within one tick.
    pub deceleration: SimScalar,
    /// Greatest hull turn per tick on a tick the unit translates, binary angle.
    pub turn_rate: SimAngle,
    /// Greatest hull turn per tick on a tick it stands, binary angle (5.0.14
    /// `StationaryTurningRate`).
    pub stationary_turn_rate: SimAngle,
    /// Whether the unit turns towards a step before taking it (5.0.14 `TurnBeforeMove`).
    #[serde(default)]
    pub turn_before_move: bool,
    /// The radius the unit keeps from terrain, world units (5.0.14 `InnerRadius`).
    pub terrain_radius: SimScalar,
    /// The largest change of the unit's own velocity across its last direction of motion per
    /// tick, world units per tick per tick (5.0.14 `LateralAcceleration`, read plainly as a
    /// friction-circle bound: plan `2026-12-19-lateral-acceleration-and-separation` D-2);
    /// `None` = unbounded (5.0.14 leaves it unset).
    #[serde(default)]
    pub lateral_acceleration: Option<SimScalar>,
}
