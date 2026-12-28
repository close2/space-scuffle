//! Map validation engine for `Space Scuffle`.
//!
//! # Responsibility
//! This module implements strict, deterministic validation of editable map documents
//! ([`MapDocument`]). Every defect is categorized into strongly-typed errors with
//! precise cell bounding boxes ([`CellRect`]) for visual in-editor highlighting.
//!
//! # Invariants Maintained
//! - Deterministic check order: errors are checked in fixed numerical order (1..=22)
//!   and sorted deterministically by (check order, y, x).
//! - All defects are collected (not first-only), allowing map authors to see all issues at once.
//! - Pathfinding connectivity between bases is only evaluated if fundamental terrain
//!   and start location invariants are satisfied.
//! - Zero heap allocations during hot-path coordinate lookups; no non-deterministic collections.

use std::collections::{BTreeMap, BTreeSet};

use sim_types::{PlayerSlot, ResourceNodeId, SimScalar, SimVec2, MAX_PLAYERS};

use crate::error::{PlacementFailureReason, ResourceFootprintFailure};
use crate::fields::{ComponentLabels, FineLattice, RadiusClass, WallDistanceField, WallMask};
use crate::footprint::ResourceFootprints;
use crate::grid::ResourceKind;
use crate::grid::{CellFlags, CliffLevel, GameMap, RampDir, TerrainKind, MAX_RAMP_RUN_CELLS};
use crate::map_format::{
    MapDocument, MapEntityId, MapStartLocation, MAX_MAP_DIMENSION, MIN_MAP_DIMENSION,
    WATCHTOWER_ENTITY_ID_BASE,
};
use crate::vision::MAX_SIGHT_RADIUS_CELLS;

/// Minimum number of player start locations required for a valid playable map.
pub const MIN_START_LOCATIONS: usize = 2;

/// Minimum Chebyshev distance between start location footprint centers.
pub const MIN_START_SEPARATION_CELLS: u32 = 16;

/// Maximum cell radius within which natural resources are associated with a start location.
pub const RESOURCE_ASSOCIATION_RADIUS_CELLS: u32 = 12;

/// Recommended minimum width (perpendicular to direction) for navigable ramps.
pub const MIN_RECOMMENDED_RAMP_WIDTH: u8 = 2;

/// Radius in world units of the unit that must reach every start location from every other,
/// 0.625: a standard combat unit, which needs a gap two cells wide.
pub const VALIDATION_PATH_RADIUS: SimScalar = SimScalar::from_raw(5 << 29);

/// Axis-aligned bounding box of grid cells on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    /// Minimum corner `(min_x, min_y)`.
    pub min: (u32, u32),
    /// Maximum corner inclusive `(max_x, max_y)`.
    pub max_inclusive: (u32, u32),
}

/// Comprehensive report of all validation errors and warnings for a map document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapValidationReport {
    /// Critical defects preventing playability.
    pub errors: Vec<MapValidationError>,
    /// Design warnings that do not block simulation execution.
    pub warnings: Vec<MapValidationWarning>,
}

impl MapValidationReport {
    /// Returns `true` if the map contains zero critical validation errors.
    #[must_use]
    pub fn is_playable(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Strongly-typed map validation errors that prevent a map from being simulated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MapValidationError {
    /// Document dimensions are unsupported or disagree with the stored cell grid.
    ///
    /// Reported alone: no other check can index a grid whose shape is unknown.
    #[error("map grid has {cells} cells, which does not fit dimensions {width}x{height}")]
    CellGridMismatch {
        /// Declared width in cells.
        width: u32,
        /// Declared height in cells.
        height: u32,
        /// Number of cells actually stored.
        cells: usize,
    },

    /// Abyss terrain marked as buildable or ground pathable.
    #[error("abyss cell at ({x}, {y}) is marked traversable or buildable")]
    AbyssCellTraversable {
        /// X coordinate of cell.
        x: u32,
        /// Y coordinate of cell.
        y: u32,
    },

    /// Ramp placed on an abyss cell.
    #[error("ramp placed on abyss cell at ({x}, {y})")]
    RampOnAbyss {
        /// X coordinate of cell.
        x: u32,
        /// Y coordinate of cell.
        y: u32,
    },

    /// Ramp placed at maximum cliff level.
    #[error("ramp placed at maximum cliff level (3) at ({x}, {y})")]
    RampAtTopLevel {
        /// X coordinate of cell.
        x: u32,
        /// Y coordinate of cell.
        y: u32,
    },

    /// Watchtower identifier cannot be mapped into the simulation entity ID range.
    #[error("watchtower {id:?} identifier is too large for the simulation entity range")]
    EntityIdOutOfRange {
        /// Entity ID of watchtower.
        id: MapEntityId,
    },

    /// Ramp cell lacking the ground pathable flag.
    #[error("ramp cell at ({x}, {y}) is not marked ground pathable")]
    RampNotPathable {
        /// X coordinate of cell.
        x: u32,
        /// Y coordinate of cell.
        y: u32,
    },

    /// Ramp cell erroneously marked as buildable.
    #[error("ramp cell at ({x}, {y}) is marked buildable")]
    RampBuildable {
        /// X coordinate of cell.
        x: u32,
        /// Y coordinate of cell.
        y: u32,
    },

    /// Contiguous ramp run exceeds the maximum supported length.
    #[error(
        "ramp run at ({x}, {y}) exceeds maximum run length of {MAX_RAMP_RUN_CELLS} (found {len})"
    )]
    RampRunTooLong {
        /// X coordinate of run's first cell.
        x: u32,
        /// Y coordinate of run's first cell.
        y: u32,
        /// Contiguous run length encountered.
        len: u8,
    },

    /// Upper landing of ramp does not connect to non-ramp terrain at level + 1.
    #[error(
        "ramp upper landing at ({x}, {y}) does not connect to valid non-ramp terrain at level + 1"
    )]
    RampUpperLandingMismatch {
        /// X coordinate of run's last cell.
        x: u32,
        /// Y coordinate of run's last cell.
        y: u32,
    },

    /// Lower landing of ramp does not connect to non-ramp terrain at low level.
    #[error(
        "ramp lower landing at ({x}, {y}) does not connect to valid non-ramp terrain at base level"
    )]
    RampLowerLandingMismatch {
        /// X coordinate of run's first cell.
        x: u32,
        /// Y coordinate of run's first cell.
        y: u32,
    },

    /// Ramp cells in the same contiguous run have differing elevation levels.
    #[error("ramp run cells at ({x}, {y}) have differing cliff elevation levels")]
    RampRunLevelMismatch {
        /// X coordinate of mismatching cell.
        x: u32,
        /// Y coordinate of mismatching cell.
        y: u32,
    },

    /// Map has fewer start locations than the required minimum.
    #[error("map has {count} start locations, minimum required is {MIN_START_LOCATIONS}")]
    TooFewStartLocations {
        /// Number of start locations found.
        count: usize,
    },

    /// Player slot index is out of supported range `0..sim_types::MAX_PLAYERS`.
    #[error(
        "player slot {slot} for start location {id:?} exceeds maximum allowed ({MAX_PLAYERS})"
    )]
    PlayerSlotOutOfRange {
        /// Entity ID of start location.
        id: MapEntityId,
        /// Slot index found.
        slot: u8,
    },

    /// Duplicate player slot assigned to multiple start locations.
    #[error("duplicate player slot {slot} assigned to start location {id:?}")]
    DuplicatePlayerSlot {
        /// Entity ID of start location.
        id: MapEntityId,
        /// Duplicate slot index.
        slot: u8,
    },

    /// Start location footprint is blocked by unbuildable terrain, ramps, or elevation splits.
    #[error("start location footprint {id:?} is obstructed: {reason}")]
    StartFootprintBlocked {
        /// Entity ID of start location.
        id: MapEntityId,
        /// Underlying placement failure reason.
        reason: PlacementFailureReason,
    },

    /// Two start locations are placed closer than the required minimum separation distance.
    #[error("start locations {a:?} and {b:?} are too close ({distance} cells apart, minimum is {MIN_START_SEPARATION_CELLS})")]
    StartLocationsTooClose {
        /// Entity ID of first start location.
        a: MapEntityId,
        /// Entity ID of second start location.
        b: MapEntityId,
        /// Measured Chebyshev distance.
        distance: u32,
    },

    /// Duplicate entity ID shared by multiple resources, watchtowers, or start locations.
    #[error("duplicate entity id {id:?} discovered")]
    DuplicateEntityId {
        /// Duplicate entity ID.
        id: MapEntityId,
    },

    /// Entity position or start footprint extends outside map dimensions.
    #[error("entity {id:?} position ({x}, {y}) extends outside map bounds")]
    EntityOutOfBounds {
        /// Entity ID.
        id: MapEntityId,
        /// Target X coordinate.
        x: u32,
        /// Target Y coordinate.
        y: u32,
    },

    /// Resource node placed on abyss, ramp, or non-pathable terrain.
    #[error("resource {id:?} is placed on a blocked, abyss, or ramp cell")]
    ResourceOnBlockedCell {
        /// Entity ID of resource node.
        id: MapEntityId,
    },

    /// Resource node placed inside a player start footprint.
    #[error("resource {id:?} overlaps start location {start:?} footprint")]
    ResourceInsideStartFootprint {
        /// Entity ID of resource node.
        id: MapEntityId,
        /// Entity ID of start location.
        start: MapEntityId,
    },

    /// Multiple resources or watchtowers occupy the exact same grid cell.
    #[error("entities {a:?} and {b:?} occupy the exact same cell")]
    EntitiesOverlap {
        /// First entity ID.
        a: MapEntityId,
        /// Second entity ID.
        b: MapEntityId,
    },

    /// Resource node has zero remaining harvestable units.
    #[error("resource {id:?} has zero remaining harvestable amount")]
    ZeroResourceAmount {
        /// Entity ID of resource.
        id: MapEntityId,
    },

    /// Watchtower has zero capture radius or zero reveal radius.
    #[error("watchtower {id:?} has zero capture or reveal radius")]
    ZeroWatchtowerRadius {
        /// Entity ID of watchtower.
        id: MapEntityId,
    },

    /// Watchtower reveal radius is larger than vision can honour.
    #[error("watchtower {id:?} reveal radius exceeds {MAX_SIGHT_RADIUS_CELLS} cells")]
    WatchtowerRevealTooLarge {
        /// Entity ID of watchtower.
        id: MapEntityId,
    },

    /// A resource node's footprint cannot be placed (plan `2026-11-20-resource-footprints`
    /// D-4): its kind has no footprint, or a cell lies beyond the map, overlaps another node, is
    /// not open buildable ground or is on another cliff level than its anchor.
    #[error("resource {id:?} footprint cannot be placed: {reason}")]
    ResourceFootprintInvalid {
        /// Entity ID of resource node.
        id: MapEntityId,
        /// Why.
        reason: ResourceFootprintFailure,
    },

    /// A resource node's footprint covers a cell of a start footprint.
    #[error("resource {id:?} footprint overlaps start location {start:?} footprint")]
    ResourceFootprintUnderStart {
        /// Entity ID of resource node.
        id: MapEntityId,
        /// Entity ID of start location.
        start: MapEntityId,
    },

    /// A start footprint cell lies in a resource node's ring, where a town hall may not stand
    /// (plan `2026-11-19-footprint-flags` WP4, on the rings of `placement_rules.ron`).
    #[error("start location {start:?} footprint lies in the ring of resource {id:?}")]
    StartInResourceRing {
        /// Entity ID of start location.
        start: MapEntityId,
        /// Entity ID of resource node.
        id: MapEntityId,
    },

    /// No walkable cell of the node's cliff level, outside every footprint, lies beside a
    /// resource node's footprint: no worker can reach it.
    #[error("resource {id:?} has no walkable cell beside its footprint")]
    ResourceEnclosed {
        /// Entity ID of resource node.
        id: MapEntityId,
    },

    /// A resource node or watchtower stands on a cell with a diagonal cut, whose outer triangle
    /// is terrain no ground unit enters (plan `2026-12-02-diagonal-cliff-walkability` D-6).
    #[error("entity {id:?} at ({x}, {y}) stands on a cell cut by a diagonal cliff")]
    EntityOnDiagonalCliff {
        /// Entity ID of the resource node or watchtower.
        id: MapEntityId,
        /// Cell column.
        x: u32,
        /// Cell row.
        y: u32,
    },

    /// Pathfinding between start locations failed (bases are disconnected).
    #[error("pathfinding between start locations {a:?} and {b:?} failed; bases are unreachable")]
    StartLocationsUnreachable {
        /// First start location entity ID.
        a: MapEntityId,
        /// Second start location entity ID.
        b: MapEntityId,
    },
}

impl MapValidationError {
    /// Returns the cell bounding box associated with this defect for editor highlighting.
    #[must_use]
    pub fn location(&self) -> CellRect {
        match self {
            Self::AbyssCellTraversable { x, y }
            | Self::RampOnAbyss { x, y }
            | Self::RampAtTopLevel { x, y }
            | Self::RampNotPathable { x, y }
            | Self::RampBuildable { x, y }
            | Self::RampRunTooLong { x, y, .. }
            | Self::RampUpperLandingMismatch { x, y }
            | Self::RampLowerLandingMismatch { x, y }
            | Self::RampRunLevelMismatch { x, y }
            | Self::EntityOutOfBounds { x, y, .. }
            | Self::EntityOnDiagonalCliff { x, y, .. } => CellRect {
                min: (*x, *y),
                max_inclusive: (*x, *y),
            },
            Self::TooFewStartLocations { .. } => CellRect {
                min: (0, 0),
                max_inclusive: (u32::MAX, u32::MAX),
            },
            _ => CellRect {
                min: (0, 0),
                max_inclusive: (0, 0),
            },
        }
    }
}

/// Advisory design warnings for map authors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MapValidationWarning {
    /// Ramp run width is less than the recommended minimum.
    #[error("narrow ramp at ({x}, {y}) with width {width} (recommended minimum is {MIN_RECOMMENDED_RAMP_WIDTH})")]
    NarrowRamp {
        /// X coordinate of ramp run's first cell.
        x: u32,
        /// Y coordinate of ramp run's first cell.
        y: u32,
        /// Measured ramp run width.
        width: u8,
    },

    /// Diagonal pinch in terrain height (2x2 diagonal check).
    #[error("diagonal pinch detected at 2x2 block starting at ({x}, {y})")]
    DiagonalPinch {
        /// Top-left X coordinate of 2x2 block.
        x: u32,
        /// Top-left Y coordinate of 2x2 block.
        y: u32,
    },

    /// Asymmetric resource distribution between player start bases.
    #[error("resource imbalance: player slot {slot} has {count} associated resources, while maximum is {max_count}")]
    ResourceImbalance {
        /// Player slot index.
        slot: u8,
        /// Resources associated with this slot.
        count: usize,
        /// Maximum resources associated with any slot.
        max_count: usize,
    },

    /// Resource node is further than `RESOURCE_ASSOCIATION_RADIUS_CELLS` from any player start base.
    #[error("resource {id:?} is not associated with any player base within {RESOURCE_ASSOCIATION_RADIUS_CELLS} cells")]
    UnassignedResource {
        /// Entity ID of unassigned resource.
        id: MapEntityId,
    },
}

impl MapValidationWarning {
    /// Returns the cell bounding box associated with this warning for editor highlighting.
    #[must_use]
    pub fn location(&self) -> CellRect {
        match self {
            Self::NarrowRamp { x, y, .. } => CellRect {
                min: (*x, *y),
                max_inclusive: (*x, *y),
            },
            Self::DiagonalPinch { x, y } => CellRect {
                min: (*x, *y),
                max_inclusive: (*x + 1, *y + 1),
            },
            Self::ResourceImbalance { .. } | Self::UnassignedResource { .. } => CellRect {
                min: (0, 0),
                max_inclusive: (0, 0),
            },
        }
    }
}

#[derive(Debug, Clone)]
struct RampRunInfo {
    first: (u32, u32),
    last: (u32, u32),
    dir: RampDir,
    cells: Vec<(u32, u32)>,
}

/// Returns the grid step of a cardinal ramp, or `None` for a legacy diagonal direction.
fn ramp_axis(dir: RampDir) -> Option<(i32, i32)> {
    match dir {
        RampDir::North => Some((0, 1)),
        RampDir::South => Some((0, -1)),
        RampDir::East => Some((1, 0)),
        RampDir::West => Some((-1, 0)),
        _ => None,
    }
}

/// Tests whether a start footprint fits on the grid, widening so huge coordinates cannot wrap.
fn footprint_in_bounds(start: &MapStartLocation, width: u32, height: u32) -> bool {
    u64::from(start.cell.0) + u64::from(start.footprint.0) <= u64::from(width)
        && u64::from(start.cell.1) + u64::from(start.footprint.1) <= u64::from(height)
}

/// Evaluates all validation rules on the given map document, returning a deterministic report.
///
/// Checks run in their documented numerical order (0 to 23, then warnings W1 to W4). Check 0
/// proves the grid's shape and, on failure, is reported alone. Check 22 runs only when no
/// fundamental terrain, ramp, start or bounds error was found.
#[must_use]
pub fn validate_map(doc: &MapDocument) -> MapValidationReport {
    if let Err(mismatch) = check_grid_shape(doc) {
        return MapValidationReport {
            errors: vec![mismatch],
            warnings: Vec::new(),
        };
    }

    let mut ctx = ValidationContext {
        doc,
        width: doc.width,
        height: doc.height,
        errors: Vec::new(),
        warnings: Vec::new(),
        ramp_runs: Vec::new(),
        game_map: None,
    };
    ctx.check_cells();
    ctx.check_ramp_cells();
    ctx.ramp_runs = collect_ramp_runs(doc);
    ctx.check_ramp_runs();
    ctx.check_start_slots();
    // Build temporary GameMap for footprint and pathability testing
    ctx.game_map = doc.to_game_map().ok();
    ctx.check_start_placement();
    ctx.check_entity_ids_and_bounds();
    ctx.check_entity_placement();
    ctx.check_reachability();
    ctx.check_diagonal_cliffs();
    ctx.collect_warnings();

    MapValidationReport {
        errors: ctx.errors,
        warnings: ctx.warnings,
    }
}

/// Check 0: `CellGridMismatch`.
///
/// Every later check indexes `cells` by `y * width + x`, so an untrusted document must prove its
/// shape before any of them may run.
fn check_grid_shape(doc: &MapDocument) -> Result<(), MapValidationError> {
    let width = doc.width;
    let height = doc.height;
    let supported = (MIN_MAP_DIMENSION..=MAX_MAP_DIMENSION).contains(&width)
        && (MIN_MAP_DIMENSION..=MAX_MAP_DIMENSION).contains(&height);
    if !supported || doc.cells.len() as u64 != u64::from(width) * u64::from(height) {
        return Err(MapValidationError::CellGridMismatch {
            width,
            height,
            cells: doc.cells.len(),
        });
    }
    Ok(())
}

/// Finds every contiguous cardinal ramp run, in row-major order of its first (lowest) cell.
///
/// A run starts at a ramp cell whose predecessor against the ramp's direction is not a ramp of
/// the same direction, and extends along that direction while cells keep it. Legacy diagonal
/// ramps form no run.
fn collect_ramp_runs(doc: &MapDocument) -> Vec<RampRunInfo> {
    let mut ramp_runs: Vec<RampRunInfo> = Vec::new();
    for y in 0..doc.height {
        for x in 0..doc.width {
            let spec = &doc.cells[(y * doc.width + x) as usize];
            let Some(dir) = spec.ramp else { continue };
            let Some((dx, dy)) = ramp_axis(dir) else {
                continue;
            };

            let previous = doc
                .offset_cell((x, y), (-dx, -dy))
                .and_then(|cell| doc.cell(cell.0, cell.1));
            let is_first = previous.and_then(|c| c.ramp) != Some(dir);

            if is_first {
                let mut run_cells = Vec::new();
                let mut next = Some((x, y));
                while let Some(cell) = next {
                    if doc.cell(cell.0, cell.1).and_then(|c| c.ramp) != Some(dir) {
                        break;
                    }
                    run_cells.push(cell);
                    next = doc.offset_cell(cell, (dx, dy));
                }
                let Some(&last) = run_cells.last() else {
                    continue;
                };
                ramp_runs.push(RampRunInfo {
                    first: (x, y),
                    last,
                    dir,
                    cells: run_cells,
                });
            }
        }
    }
    ramp_runs
}

/// State shared by the check groups of one [`validate_map`] call.
///
/// Invariant: constructed only after [`check_grid_shape`] accepted `doc`, so every
/// `y * width + x` index with `x < width` and `y < height` is inside `doc.cells`.
struct ValidationContext<'d> {
    /// The document under validation.
    doc: &'d MapDocument,
    /// Grid width in cells, equal to `doc.width`.
    width: u32,
    /// Grid height in cells, equal to `doc.height`.
    height: u32,
    /// Errors in check order.
    errors: Vec<MapValidationError>,
    /// Warnings in warning order.
    warnings: Vec<MapValidationWarning>,
    /// Contiguous ramp runs, filled before checks 6 to 9 and reused by warning W1.
    ramp_runs: Vec<RampRunInfo>,
    /// The document as a runtime map, or `None` when it does not convert. Used by checks 13
    /// and 22.
    game_map: Option<GameMap>,
}

impl ValidationContext<'_> {
    /// Check 1: `AbyssCellTraversable`.
    fn check_cells(&mut self) {
        let doc = self.doc;
        for y in 0..self.height {
            for x in 0..self.width {
                let spec = &doc.cells[(y * self.width + x) as usize];
                if spec.terrain == TerrainKind::Abyss
                    && (spec.flags.contains(CellFlags::BUILDABLE)
                        || spec.flags.contains(CellFlags::GROUND_PATHABLE))
                {
                    self.errors
                        .push(MapValidationError::AbyssCellTraversable { x, y });
                }
            }
        }
    }

    /// Checks 2 to 5: per-cell ramp rules, each a full row-major pass in check order.
    fn check_ramp_cells(&mut self) {
        let doc = self.doc;
        let width = self.width;
        let height = self.height;

        // Check 2: RampOnAbyss
        for y in 0..height {
            for x in 0..width {
                let spec = &doc.cells[(y * width + x) as usize];
                if spec.ramp.is_some() && spec.terrain == TerrainKind::Abyss {
                    self.errors.push(MapValidationError::RampOnAbyss { x, y });
                }
            }
        }

        // Check 3: RampAtTopLevel
        for y in 0..height {
            for x in 0..width {
                let spec = &doc.cells[(y * width + x) as usize];
                if spec.ramp.is_some() && spec.level == CliffLevel::MAX {
                    self.errors
                        .push(MapValidationError::RampAtTopLevel { x, y });
                }
            }
        }

        // Check 4: RampNotPathable
        for y in 0..height {
            for x in 0..width {
                let spec = &doc.cells[(y * width + x) as usize];
                if spec.ramp.is_some() && !spec.flags.contains(CellFlags::GROUND_PATHABLE) {
                    self.errors
                        .push(MapValidationError::RampNotPathable { x, y });
                }
            }
        }

        // Check 5: RampBuildable
        for y in 0..height {
            for x in 0..width {
                let spec = &doc.cells[(y * width + x) as usize];
                if spec.ramp.is_some() && spec.flags.contains(CellFlags::BUILDABLE) {
                    self.errors.push(MapValidationError::RampBuildable { x, y });
                }
            }
        }
    }

    /// Checks 6 to 9: per-run ramp rules over `ramp_runs`, each a full pass in check order.
    fn check_ramp_runs(&mut self) {
        let doc = self.doc;

        // Check 6: RampRunTooLong
        for run in &self.ramp_runs {
            if run.cells.len() > MAX_RAMP_RUN_CELLS as usize {
                self.errors.push(MapValidationError::RampRunTooLong {
                    x: run.first.0,
                    y: run.first.1,
                    len: u8::try_from(run.cells.len()).unwrap_or(u8::MAX),
                });
            }
        }

        // Check 7: RampUpperLandingMismatch
        for run in &self.ramp_runs {
            let Some((dx, dy)) = ramp_axis(run.dir) else {
                continue;
            };
            let Some(first_cell) = doc.cell(run.first.0, run.first.1) else {
                continue;
            };
            let low_level = first_cell.level;

            let upper = doc
                .offset_cell(run.last, (dx, dy))
                .and_then(|cell| doc.cell(cell.0, cell.1));
            let mismatch = upper.is_none_or(|next_cell| {
                next_cell.ramp.is_some()
                    || next_cell.terrain == TerrainKind::Abyss
                    || !next_cell.flags.contains(CellFlags::GROUND_PATHABLE)
                    || next_cell.level.0 != low_level.0 + 1
            });

            if mismatch {
                self.errors
                    .push(MapValidationError::RampUpperLandingMismatch {
                        x: run.last.0,
                        y: run.last.1,
                    });
            }
        }

        // Check 8: RampLowerLandingMismatch
        for run in &self.ramp_runs {
            let Some((dx, dy)) = ramp_axis(run.dir) else {
                continue;
            };
            let Some(first_cell) = doc.cell(run.first.0, run.first.1) else {
                continue;
            };
            let low_level = first_cell.level;

            let lower = doc
                .offset_cell(run.first, (-dx, -dy))
                .and_then(|cell| doc.cell(cell.0, cell.1));
            let mismatch = lower.is_none_or(|prev_cell| {
                prev_cell.ramp.is_some()
                    || prev_cell.terrain == TerrainKind::Abyss
                    || !prev_cell.flags.contains(CellFlags::GROUND_PATHABLE)
                    || prev_cell.level != low_level
            });

            if mismatch {
                self.errors
                    .push(MapValidationError::RampLowerLandingMismatch {
                        x: run.first.0,
                        y: run.first.1,
                    });
            }
        }

        // Check 9: RampRunLevelMismatch
        for run in &self.ramp_runs {
            for window in run.cells.windows(2) {
                let (c1_x, c1_y) = window[0];
                let (c2_x, c2_y) = window[1];
                let Some(spec1) = doc.cell(c1_x, c1_y) else {
                    continue;
                };
                let Some(spec2) = doc.cell(c2_x, c2_y) else {
                    continue;
                };
                if spec1.level != spec2.level {
                    self.errors
                        .push(MapValidationError::RampRunLevelMismatch { x: c2_x, y: c2_y });
                }
            }
        }
    }

    /// Checks 10 to 12: start location count and player slots.
    fn check_start_slots(&mut self) {
        let doc = self.doc;

        // Check 10: TooFewStartLocations
        if doc.start_locations.len() < MIN_START_LOCATIONS {
            self.errors.push(MapValidationError::TooFewStartLocations {
                count: doc.start_locations.len(),
            });
        }

        // Check 11: PlayerSlotOutOfRange
        for start in &doc.start_locations {
            if PlayerSlot::new(start.player_slot).is_none() {
                self.errors.push(MapValidationError::PlayerSlotOutOfRange {
                    id: start.id,
                    slot: start.player_slot,
                });
            }
        }

        // Check 12: DuplicatePlayerSlot
        let mut seen_slots = BTreeSet::new();
        for start in &doc.start_locations {
            if !seen_slots.insert(start.player_slot) {
                self.errors.push(MapValidationError::DuplicatePlayerSlot {
                    id: start.id,
                    slot: start.player_slot,
                });
            }
        }
    }

    /// Checks 13 and 14: start footprints on the runtime map, then pairwise start separation.
    fn check_start_placement(&mut self) {
        let doc = self.doc;

        // Check 13: StartFootprintBlocked
        if let Some(ref map) = self.game_map {
            for start in &doc.start_locations {
                match map.can_place_building(
                    start.cell.0,
                    start.cell.1,
                    start.footprint.0,
                    start.footprint.1,
                ) {
                    Ok(()) => {}
                    Err(crate::error::MapError::PlacementBlocked { reason, .. }) => {
                        self.errors.push(MapValidationError::StartFootprintBlocked {
                            id: start.id,
                            reason,
                        });
                    }
                    Err(
                        crate::error::MapError::OutOfBounds { .. }
                        | crate::error::MapError::InvalidFootprintDimensions { .. },
                    ) => {
                        self.errors.push(MapValidationError::StartFootprintBlocked {
                            id: start.id,
                            reason: PlacementFailureReason::OutOfBounds,
                        });
                    }
                    Err(_) => {
                        self.errors.push(MapValidationError::StartFootprintBlocked {
                            id: start.id,
                            reason: PlacementFailureReason::UnbuildableTerrain,
                        });
                    }
                }
            }
        }

        // Check 14: StartLocationsTooClose
        for i in 0..doc.start_locations.len() {
            for j in (i + 1)..doc.start_locations.len() {
                let start_a = &doc.start_locations[i];
                let start_b = &doc.start_locations[j];

                let ca_x = i64::from(start_a.cell.0) * 2 + i64::from(start_a.footprint.0);
                let ca_y = i64::from(start_a.cell.1) * 2 + i64::from(start_a.footprint.1);
                let cb_x = i64::from(start_b.cell.0) * 2 + i64::from(start_b.footprint.0);
                let cb_y = i64::from(start_b.cell.1) * 2 + i64::from(start_b.footprint.1);

                let diff_x = (ca_x - cb_x).abs();
                let diff_y = (ca_y - cb_y).abs();
                let chebyshev_doubled = diff_x.max(diff_y);
                let distance = u32::try_from(chebyshev_doubled / 2).unwrap_or(u32::MAX);

                if distance < MIN_START_SEPARATION_CELLS {
                    self.errors
                        .push(MapValidationError::StartLocationsTooClose {
                            a: start_a.id,
                            b: start_b.id,
                            distance,
                        });
                }
            }
        }
    }

    /// Checks 15 and 16: duplicate entity IDs, then entity bounds and watchtower ID range.
    fn check_entity_ids_and_bounds(&mut self) {
        let doc = self.doc;
        let width = self.width;
        let height = self.height;

        // Check 15: DuplicateEntityId
        let mut seen_ids = BTreeSet::new();
        for r in &doc.resources {
            if !seen_ids.insert(r.id) {
                self.errors
                    .push(MapValidationError::DuplicateEntityId { id: r.id });
            }
        }
        for wt in &doc.watchtowers {
            if !seen_ids.insert(wt.id) {
                self.errors
                    .push(MapValidationError::DuplicateEntityId { id: wt.id });
            }
        }
        for s in &doc.start_locations {
            if !seen_ids.insert(s.id) {
                self.errors
                    .push(MapValidationError::DuplicateEntityId { id: s.id });
            }
        }

        // Check 16: EntityOutOfBounds
        for r in &doc.resources {
            if r.cell.0 >= width || r.cell.1 >= height {
                self.errors.push(MapValidationError::EntityOutOfBounds {
                    id: r.id,
                    x: r.cell.0,
                    y: r.cell.1,
                });
            }
        }
        for wt in &doc.watchtowers {
            if wt.cell.0 >= width || wt.cell.1 >= height {
                self.errors.push(MapValidationError::EntityOutOfBounds {
                    id: wt.id,
                    x: wt.cell.0,
                    y: wt.cell.1,
                });
            }
        }
        for s in &doc.start_locations {
            if !footprint_in_bounds(s, width, height) {
                self.errors.push(MapValidationError::EntityOutOfBounds {
                    id: s.id,
                    x: s.cell.0,
                    y: s.cell.1,
                });
            }
        }
        for wt in &doc.watchtowers {
            if WATCHTOWER_ENTITY_ID_BASE.checked_add(wt.id.0).is_none() {
                self.errors
                    .push(MapValidationError::EntityIdOutOfRange { id: wt.id });
            }
        }
    }

    /// Checks 17 to 21: resource cells and footprints, overlaps, amounts and watchtower radii.
    fn check_entity_placement(&mut self) {
        let doc = self.doc;
        let width = self.width;
        let height = self.height;

        // Check 17: ResourceOnBlockedCell
        for r in &doc.resources {
            if r.cell.0 < width && r.cell.1 < height {
                let spec = &doc.cells[(r.cell.1 * width + r.cell.0) as usize];
                if spec.terrain == TerrainKind::Abyss
                    || spec.ramp.is_some()
                    || !spec.flags.contains(CellFlags::GROUND_PATHABLE)
                {
                    self.errors
                        .push(MapValidationError::ResourceOnBlockedCell { id: r.id });
                }
            }
        }

        // Check 18: ResourceInsideStartFootprint
        for r in &doc.resources {
            for s in &doc.start_locations {
                let in_axis = |value: u32, start: u32, size: u8| {
                    value >= start && u64::from(value) < u64::from(start) + u64::from(size)
                };
                if in_axis(r.cell.0, s.cell.0, s.footprint.0)
                    && in_axis(r.cell.1, s.cell.1, s.footprint.1)
                {
                    self.errors
                        .push(MapValidationError::ResourceInsideStartFootprint {
                            id: r.id,
                            start: s.id,
                        });
                }
            }
        }

        // Check 19: EntitiesOverlap (resources and watchtowers sharing the same cell)
        let mut cell_entities: Vec<(MapEntityId, (u32, u32))> = Vec::new();
        for r in &doc.resources {
            cell_entities.push((r.id, r.cell));
        }
        for wt in &doc.watchtowers {
            cell_entities.push((wt.id, wt.cell));
        }
        for i in 0..cell_entities.len() {
            for j in (i + 1)..cell_entities.len() {
                if cell_entities[i].1 == cell_entities[j].1 {
                    self.errors.push(MapValidationError::EntitiesOverlap {
                        a: cell_entities[i].0,
                        b: cell_entities[j].0,
                    });
                }
            }
        }

        // Check 20: ZeroResourceAmount
        for r in &doc.resources {
            if r.amount == 0 {
                self.errors
                    .push(MapValidationError::ZeroResourceAmount { id: r.id });
            }
        }

        // Check 21: ZeroWatchtowerRadius
        for wt in &doc.watchtowers {
            if wt.capture_radius_tenths == 0 || wt.reveal_radius_tenths == 0 {
                self.errors
                    .push(MapValidationError::ZeroWatchtowerRadius { id: wt.id });
            }
            if u32::from(wt.reveal_radius_tenths) > MAX_SIGHT_RADIUS_CELLS * 10 {
                self.errors
                    .push(MapValidationError::WatchtowerRevealTooLarge { id: wt.id });
            }
        }
    }

    /// Check 22: `StartLocationsUnreachable`, for every pair of starts in player-slot order.
    ///
    /// Pathfinding is only evaluated if fundamental terrain, ramp, and start errors are absent.
    fn check_reachability(&mut self) {
        let has_fundamental_errors = self.errors.iter().any(|e| {
            matches!(
                e,
                MapValidationError::AbyssCellTraversable { .. }
                    | MapValidationError::RampOnAbyss { .. }
                    | MapValidationError::RampAtTopLevel { .. }
                    | MapValidationError::RampNotPathable { .. }
                    | MapValidationError::RampBuildable { .. }
                    | MapValidationError::RampRunTooLong { .. }
                    | MapValidationError::RampUpperLandingMismatch { .. }
                    | MapValidationError::RampLowerLandingMismatch { .. }
                    | MapValidationError::RampRunLevelMismatch { .. }
                    | MapValidationError::TooFewStartLocations { .. }
                    | MapValidationError::PlayerSlotOutOfRange { .. }
                    | MapValidationError::DuplicatePlayerSlot { .. }
                    | MapValidationError::StartFootprintBlocked { .. }
                    | MapValidationError::StartLocationsTooClose { .. }
                    | MapValidationError::EntityOutOfBounds { .. }
            )
        });
        if has_fundamental_errors {
            return;
        }
        let Some(ref map) = self.game_map else {
            return;
        };

        // Two starts are connected when a disc of the validation radius stands at each and their
        // points lie in one component of the map's true walls (terrain, structures and standing
        // resource nodes): the connection the units' own routes are searched in.
        let Some((lattice, labels)) = validation_components(map) else {
            return;
        };
        let component = |start: &MapStartLocation| {
            let centre = SimVec2::new(
                SimScalar::from_num(start.cell.0)
                    + SimScalar::from_num(start.footprint.0) * SimScalar::HALF,
                SimScalar::from_num(start.cell.1)
                    + SimScalar::from_num(start.footprint.1) * SimScalar::HALF,
            );
            labels.label(lattice.nearest_point(centre))
        };

        let mut sorted_starts = self.doc.start_locations.clone();
        sorted_starts.sort_by_key(|s| s.player_slot);

        for i in 0..sorted_starts.len() {
            for j in (i + 1)..sorted_starts.len() {
                let start_a = &sorted_starts[i];
                let start_b = &sorted_starts[j];
                let (a, b) = (component(start_a), component(start_b));
                if a == 0 || a != b {
                    self.errors
                        .push(MapValidationError::StartLocationsUnreachable {
                            a: start_a.id,
                            b: start_b.id,
                        });
                }
            }
        }
    }

    /// Check 23: `EntityOnDiagonalCliff`, for every resource node and then every watchtower, in
    /// document order, whose cell has a diagonal cut (plan
    /// `2026-12-02-diagonal-cliff-walkability` D-6 item 3). A start footprint on one is check
    /// 13's `StartFootprintBlocked`, with the reason `DiagonalCliff`. A convex bevel refuses
    /// nothing here (the same plan's Amendment 3, A3.10): nodes, towers and starts may cover
    /// bevelled cells. The one bevel refusal, an outline crossing a toe (D-6′ item 2), needs the
    /// node's shape, so [`validate_resource_footprints`] reports it as `ResourceFootprintInvalid`
    /// with the reason `DiagonalCliff`; a start footprint is a box, whose outline never crosses a
    /// toe.
    fn check_diagonal_cliffs(&mut self) {
        let Some(ref map) = self.game_map else {
            return;
        };
        let resources = self.doc.resources.iter().map(|r| (r.id, r.cell));
        let towers = self.doc.watchtowers.iter().map(|w| (w.id, w.cell));
        for (id, (x, y)) in resources.chain(towers) {
            if map.diagonal_cut(x, y).is_some() {
                self.errors
                    .push(MapValidationError::EntityOnDiagonalCliff { id, x, y });
            }
        }
    }

    /// Warnings W1 to W4, in order: narrow ramps, diagonal pinches, then resource association
    /// and balance.
    fn collect_warnings(&mut self) {
        self.warn_narrow_ramps();
        self.warn_diagonal_pinches();
        self.warn_resource_balance();
    }

    /// W1. `NarrowRamp`: run width perpendicular to its direction below
    /// [`MIN_RECOMMENDED_RAMP_WIDTH`].
    fn warn_narrow_ramps(&mut self) {
        let doc = self.doc;
        for run in &self.ramp_runs {
            let perpendicular = match run.dir {
                RampDir::North | RampDir::South => (1i32, 0i32),
                RampDir::East | RampDir::West => (0i32, 1i32),
                _ => continue,
            };

            let (x, y) = run.first;
            let Some(first_cell) = doc.cell(x, y) else {
                continue;
            };
            let base_level = first_cell.level;

            let count_beside = |step: (i32, i32)| {
                let mut count = 0u8;
                let mut at = (x, y);
                while let Some(next) = doc.offset_cell(at, step) {
                    let matches_run = doc.cell(next.0, next.1).is_some_and(|neighbor| {
                        neighbor.ramp == Some(run.dir) && neighbor.level == base_level
                    });
                    if !matches_run {
                        break;
                    }
                    count = count.saturating_add(1);
                    at = next;
                }
                count
            };
            let count_neg = count_beside((-perpendicular.0, -perpendicular.1));
            let count_pos = count_beside(perpendicular);

            let width = count_neg.saturating_add(count_pos).saturating_add(1);
            if width < MIN_RECOMMENDED_RAMP_WIDTH {
                self.warnings
                    .push(MapValidationWarning::NarrowRamp { x, y, width });
            }
        }
    }

    /// W2. `DiagonalPinch`: a 2x2 block where exactly the two diagonal cells are higher.
    fn warn_diagonal_pinches(&mut self) {
        let doc = self.doc;
        for y in 0..(self.height.saturating_sub(1)) {
            for x in 0..(self.width.saturating_sub(1)) {
                let (Some(c00), Some(c10), Some(c01), Some(c11)) = (
                    doc.cell(x, y),
                    doc.cell(x + 1, y),
                    doc.cell(x, y + 1),
                    doc.cell(x + 1, y + 1),
                ) else {
                    continue;
                };
                let l00 = c00.level.0;
                let l10 = c10.level.0;
                let l01 = c01.level.0;
                let l11 = c11.level.0;

                let is_pinch = (l10 > l00 || l00 > l10) && l10 == l01 && l00 == l11;

                if is_pinch {
                    self.warnings
                        .push(MapValidationWarning::DiagonalPinch { x, y });
                }
            }
        }
    }

    /// W3 and W4. `UnassignedResource` for each resource no start claims, then
    /// `ResourceImbalance` for each start with fewer resources than the best-served one.
    fn warn_resource_balance(&mut self) {
        let doc = self.doc;
        let width = self.width;
        let height = self.height;

        let radius_sq = i64::from(RESOURCE_ASSOCIATION_RADIUS_CELLS)
            * i64::from(RESOURCE_ASSOCIATION_RADIUS_CELLS);
        let mut slot_resource_counts: BTreeMap<u8, usize> = BTreeMap::new();
        for s in &doc.start_locations {
            slot_resource_counts.insert(s.player_slot, 0);
        }

        for r in &doc.resources {
            // Out-of-bounds entities are already errors; association is only defined on the grid.
            if r.cell.0 >= width || r.cell.1 >= height {
                continue;
            }
            let mut best: Option<(u8, i64)> = None;

            for s in &doc.start_locations {
                if !footprint_in_bounds(s, width, height) {
                    continue;
                }
                let center_x = i64::from(s.cell.0) + i64::from(s.footprint.0) / 2;
                let center_y = i64::from(s.cell.1) + i64::from(s.footprint.1) / 2;
                let dx = i64::from(r.cell.0) - center_x;
                let dy = i64::from(r.cell.1) - center_y;
                let dist_sq = dx * dx + dy * dy;

                if dist_sq <= radius_sq {
                    match best {
                        None => best = Some((s.player_slot, dist_sq)),
                        Some((best_slot, best_dist)) => {
                            if dist_sq < best_dist
                                || (dist_sq == best_dist && s.player_slot < best_slot)
                            {
                                best = Some((s.player_slot, dist_sq));
                            }
                        }
                    }
                }
            }

            if let Some((slot, _)) = best {
                *slot_resource_counts.entry(slot).or_insert(0) += 1;
            } else {
                self.warnings
                    .push(MapValidationWarning::UnassignedResource { id: r.id });
            }
        }

        let max_count = slot_resource_counts.values().copied().max().unwrap_or(0);
        for s in &doc.start_locations {
            let count = slot_resource_counts
                .get(&s.player_slot)
                .copied()
                .unwrap_or(0);
            if count < max_count {
                self.warnings.push(MapValidationWarning::ResourceImbalance {
                    slot: s.player_slot,
                    count,
                    max_count,
                });
            }
        }
    }
}

/// A cell rectangle `(left, bottom, width, height)`, signed so neighbours may lie off the map.
type CellBox = (i64, i64, i64, i64);

/// Whether two cell rectangles share a cell.
fn boxes_meet(a: CellBox, b: CellBox) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// The connected components of `map` for a disc of [`VALIDATION_PATH_RADIUS`] on the map's true
/// walls, with the lattice their points are on. `None` for a map no lattice or radius class can
/// be built for: its side is beyond the supported dimensions, which decoding has refused.
fn validation_components(map: &GameMap) -> Option<(FineLattice, ComponentLabels)> {
    let mask = WallMask::from_map(map).ok()?;
    let class = RadiusClass::from_terrain_radius(VALIDATION_PATH_RADIUS).ok()?;
    let labels = ComponentLabels::build(&WallDistanceField::build(&mask), class);
    Some((mask.lattice(), labels))
}

/// Checks every resource node of `doc` against its kind's footprint in `table` (plan
/// `2026-11-20-resource-footprints` D-4): each footprint can be placed (in bounds, on open
/// buildable non-ramp ground of its anchor's cliff level, overlapping no node placed before it),
/// covers no start footprint cell, and has a walkable cell of its level beside it outside every
/// footprint; and no start footprint cell lies in any node's ring, as `in_ring(kind, dx, dy)`
/// answers for a cell `(dx, dy)` grid cells from the node's anchor (the rings are the catalog's
/// `NearResources` reach). Errors come in node order, then start order.
///
/// A document whose grid or resources cannot be converted reports nothing here:
/// [`validate_map`] reports those defects.
#[must_use]
pub fn validate_resource_footprints(
    doc: &MapDocument,
    table: &ResourceFootprints,
    in_ring: impl Fn(ResourceKind, i64, i64) -> bool,
) -> Vec<MapValidationError> {
    let Ok(mut map) = doc.to_game_map() else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    let mut placed: Vec<Option<CellBox>> = Vec::with_capacity(doc.resources.len());
    for (index, resource) in doc.resources.iter().enumerate() {
        let node = ResourceNodeId(u32::try_from(index).unwrap_or(u32::MAX));
        match map.place_resource_footprint(node, index, table) {
            Ok(()) => placed.push(map.resources()[index].placed.map(|p| {
                let f = p.footprint;
                (
                    i64::from(f.top_left.0),
                    i64::from(f.top_left.1),
                    i64::from(f.width),
                    i64::from(f.height),
                )
            })),
            Err(reason) => {
                errors.push(MapValidationError::ResourceFootprintInvalid {
                    id: resource.id,
                    reason,
                });
                placed.push(None);
            }
        }
    }
    let starts: Vec<(MapEntityId, CellBox)> = doc
        .start_locations
        .iter()
        .map(|start| {
            let (x, y) = start.cell;
            let (w, h) = start.footprint;
            (
                start.id,
                (i64::from(x), i64::from(y), i64::from(w), i64::from(h)),
            )
        })
        .collect();
    let in_footprint = |x: i64, y: i64| {
        placed
            .iter()
            .flatten()
            .chain(starts.iter().map(|(_, b)| b))
            .any(|&b| boxes_meet(b, (x, y, 1, 1)))
    };
    for (resource, rect) in doc.resources.iter().zip(&placed) {
        let Some(rect) = *rect else { continue };
        for &(start, footprint) in &starts {
            if boxes_meet(rect, footprint) {
                errors.push(MapValidationError::ResourceFootprintUnderStart {
                    id: resource.id,
                    start,
                });
            }
        }
        let level = map
            .cell(resource.cell.0, resource.cell.1)
            .map(|cell| cell.cliff_level)
            .ok();
        let beside = (rect.1 - 1..=rect.1 + rect.3).any(|y| {
            (rect.0 - 1..=rect.0 + rect.2).any(|x| {
                !in_footprint(x, y)
                    && u32::try_from(x)
                        .ok()
                        .zip(u32::try_from(y).ok())
                        .and_then(|(x, y)| map.cell(x, y).ok())
                        .is_some_and(|cell| {
                            cell.flags.contains(CellFlags::GROUND_PATHABLE)
                                && Some(cell.cliff_level) == level
                        })
            })
        });
        if !beside {
            errors.push(MapValidationError::ResourceEnclosed { id: resource.id });
        }
    }
    for &(start, (left, bottom, width, height)) in &starts {
        for resource in &doc.resources {
            let (ax, ay) = (i64::from(resource.cell.0), i64::from(resource.cell.1));
            let covered = (bottom..bottom + height)
                .any(|y| (left..left + width).any(|x| in_ring(resource.kind, x - ax, y - ay)));
            if covered {
                errors.push(MapValidationError::StartInResourceRing {
                    start,
                    id: resource.id,
                });
            }
        }
    }
    errors
}
