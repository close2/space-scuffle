//! Terrain fields of the clean-room movement pipeline (plan `2026-12-20-cleanroom-movement`
//! WP-C3, §2.3; design `docs/research/movement-cleanroom/DESIGN.md` §3.1, §3.5, §5).
//!
//! # Responsibility
//! Pure terrain functions with no world state, beside the navigation mesh. Layer 1 (Route) and
//! layer 5 (terrain clamp) of the clean-room pipeline in `sim_core` read them:
//!
//! - [`FineLattice`] and [`WallMask`]: the quarter-cell lattice and one wall bit per point;
//! - [`BeliefPassability`]: one player's belief, static terrain plus the structures that player
//!   has seen plus the bodies on Hold Position, composed into a wall mask and versioned;
//! - [`WallDistanceField`]: signed distance to the nearest wall in 1/64 world units, from an
//!   exact squared Euclidean distance transform, with integer bilinear sampling, a gradient and
//!   the escape direction of the terrain clamp;
//! - [`RadiusClass`], [`RadiusClasses`] and [`ComponentLabels`]: who fits where, and which
//!   points are connected for one radius class;
//! - [`CostField`] and [`CostFieldBuilder`]: the integer cost-to-go field (Dijkstra with a
//!   bucket queue, 8-connected, wall cost), buildable in slices counted in points expanded;
//! - [`TileGrid`], [`TileComponents`], [`PortalGraph`] and [`CorridorFieldBuilder`]: the
//!   route layer's coarse level (WP-C4, Amendments 6 (b) and 7): 16×16-point tiles, component
//!   labels from per-tile regions joined by a union–find over portals, the portal graph with
//!   its channel search, and cost fields confined to a channel's tiles;
//! - [`sphere_trace`]: the bounded clearance test of a straight segment;
//! - [`downhill_aim`]: the bounded walk down a cost field with on-the-fly string pulling.
//!
//! # How it fits
//! `sim_map` owns terrain; these fields are terrain plus a caller-supplied wall mask, so they
//! know nothing of units, players or orders. The clean-room route layer (`sim_core`, WP-C4)
//! keys and caches them per (player, belief version, radius class, goal) and spends a budget of
//! points expanded per tick (plan D-5′ of Amendment 6 (c)); the clearance field and the navigation mesh
//! serve the straight-path queries. The distance transform is shared with the clearance field.
//!
//! # Invariants
//! - Integer arithmetic only; every division states its rounding (plan §4.1). No hashed
//!   collection and no clock (charter §3.1).
//! - Every loop over the lattice is bounded by the lattice size, and the per-query walks
//!   ([`sphere_trace`], [`downhill_aim`]) by named step constants.
//! - Every tie is broken by point index (lower first).

pub(crate) mod edt;

mod belief;
mod chain;
mod components;
mod cost_field;
pub(crate) mod lattice;
mod portal_graph;
mod tile_components;
mod tiles;
mod trace;
mod wall_distance;

pub use belief::{BeliefPassability, HolderStamp};
pub use chain::{downhill_aim, ChainAim, CHAIN_CELLS};
pub use components::{
    ComponentLabels, RadiusClass, RadiusClasses, CLEARANCE_TOLERANCE, MAX_RADIUS_CLASSES,
};
pub use cost_field::{
    BuildProgress, CorridorFieldBuilder, CostField, CostFieldBuilder, DIAGONAL_STEP_COST,
    FIELD_WALL_COST_SIXTEENTHS, FIELD_WALL_FADE, STRAIGHT_STEP_COST,
};
pub use lattice::{CliffSeam, FineLattice, WallMask, MAX_LATTICE_SIDE};
pub use portal_graph::{ChannelSearch, GraphWork, PortalGraph, PortalNode};
pub use tile_components::{LabelWork, TileComponents};
pub use tiles::{TileBounds, TileGrid, TILE_SIDE};
pub use trace::{sphere_trace, Trace, TRACE_MAX_STEPS, TRACE_MIN_STEP, TRACE_TOLERANCE};
pub use wall_distance::{
    EscapeDirection, EscapeSource, Projection, WallDistanceField, DIAGONAL_CREST_MARGIN,
    GRADIENT_PROBE, WALL_DISTANCE_CAP,
};

use thiserror::Error;

/// Lattice points per map cell side: the fine grid is a quarter world unit (plan D-6).
pub const FINE_STEPS_PER_CELL: u32 = 4;

/// Wall-distance units per world unit: distances are stored in 1/64 world units (plan §4.1).
pub const WALL_UNITS_PER_WORLD: i32 = 64;

/// Wall-distance units per lattice step (a quarter world unit).
pub const WALL_UNITS_PER_STEP: i32 = WALL_UNITS_PER_WORLD / FINE_STEPS_PER_CELL.cast_signed();

/// Why a field could not be built or queried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FieldError {
    /// A lattice side lies outside `2..=MAX_LATTICE_SIDE` points.
    #[error("lattice of {width}x{height} points is outside the supported size")]
    LatticeSize {
        /// Points per row.
        width: u32,
        /// Points per column.
        height: u32,
    },
    /// Two inputs cover different lattices.
    #[error("the inputs cover different lattices")]
    LatticeMismatch,
    /// More distinct radius classes than [`MAX_RADIUS_CLASSES`] (plan D-5′ of Amendment 6 (c) fails loudly).
    #[error("{count} radius classes exceed the limit of {MAX_RADIUS_CLASSES}")]
    TooManyRadiusClasses {
        /// Distinct classes requested.
        count: usize,
    },
    /// A radius is negative or too large to be a terrain radius.
    #[error("radius of raw value {raw} is not a valid terrain radius")]
    InvalidRadius {
        /// The radius's raw Q32.32 value.
        raw: i64,
    },
    /// The goal point of a cost field is not passable for its radius class.
    #[error("goal point {goal} is not passable for the radius class")]
    GoalBlocked {
        /// The goal's point index.
        goal: u32,
    },
    /// A point index lies off the lattice.
    #[error("point {index} lies off the lattice")]
    PointOffLattice {
        /// The offending index.
        index: u32,
    },
    /// A sliced build was finished before its queue emptied.
    #[error("the cost field build has not finished")]
    BuildUnfinished,
    /// A channel search was asked of a portal graph with repair jobs still queued.
    #[error("the portal graph has repair jobs pending")]
    GraphNotClean,
}

/// `numerator / denominator` rounded to the nearest integer, halves away from zero (plan §4.1).
/// `denominator` is positive.
pub(crate) const fn div_round_half_away(numerator: i64, denominator: i64) -> i64 {
    let half = denominator / 2;
    if numerator >= 0 {
        (numerator + half) / denominator
    } else {
        -((-numerator + half) / denominator)
    }
}

#[cfg(test)]
mod tests {
    use super::div_round_half_away;

    #[test]
    fn rounding_is_half_away_from_zero_for_both_signs() {
        assert_eq!(div_round_half_away(5, 2), 3);
        assert_eq!(div_round_half_away(-5, 2), -3);
        assert_eq!(div_round_half_away(4, 3), 1);
        assert_eq!(div_round_half_away(-4, 3), -1);
        assert_eq!(div_round_half_away(128, 256), 1);
        assert_eq!(div_round_half_away(127, 256), 0);
        assert_eq!(div_round_half_away(-128, 256), -1);
        assert_eq!(div_round_half_away(0, 7), 0);
    }
}
