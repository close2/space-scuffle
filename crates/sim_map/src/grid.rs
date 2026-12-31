//! 1x1 Cell Grid, Cliff Levels, Ramps, and Building Placement.
//!
//! This module implements the discrete 1x1 tile grid foundation of Space Scuffle.
//! It models discrete cliff elevation plateaus (`0..=3`), ramp orientation,
//! cell passability and buildability flags, building footprint placement and removal,
//! and continuous altitude queries.

use crate::error::{MapError, PlacementFailureReason, ResourceFootprintFailure, Result};
use crate::footprint::{PlacedFootprint, ResourceFootprints, StructureFootprint};
use bitflags::bitflags;
use serde::{Deserialize, Serialize};
pub use sim_types::ResourceKind;
use sim_types::{EntityId, FootprintShape, PlayerId, ResourceNodeId, SimScalar, SimVec2};
use std::collections::BTreeMap;

/// Discrete cliff elevation plateau (0 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CliffLevel(pub u8);

impl CliffLevel {
    /// Minimum allowed cliff plateau level (ground level 0).
    pub const MIN: Self = Self(0);

    /// Maximum allowed cliff plateau level (high ground 3).
    pub const MAX: Self = Self(3);

    /// Computes deterministic fixed-point altitude for this cliff plateau.
    ///
    /// Each cliff level increments altitude by 3.0 world units.
    #[must_use]
    #[inline]
    pub fn height_scalar(self) -> SimScalar {
        SimScalar::from_num(self.0) * SimScalar::from_num(CLIFF_LEVEL_HEIGHT)
    }

    /// Computes visual floating-point altitude for rendering interpolation.
    #[must_use]
    #[inline]
    pub fn height_f32(self) -> f32 {
        self.height_scalar().to_f32()
    }
}

/// The cliff levels a ground position belongs to for `StarCraft` II's `SameCliff`: an inclusive
/// range. A flat cell spans its one level; a ramp cell spans its lower landing and the level
/// above it, so a ramp shares a level with both of its landings (owner answer Q0099 1(c), plan
/// `2026-11-24-owner-answers-cliff-and-vision` D-1). Two positions share a level when their
/// spans overlap; overlap is not transitive, so a ramp's two landings stay apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliffSpan {
    /// The lowest level the position belongs to.
    pub low: CliffLevel,
    /// The highest level the position belongs to; equal to `low` off a ramp.
    pub high: CliffLevel,
}

impl CliffSpan {
    /// Every level from [`CliffLevel::MIN`] to [`CliffLevel::MAX`]: the span of a position in
    /// the air, which no cliff separates from anything (owner answer Q0099 2(b)).
    pub const ALL: Self = Self {
        low: CliffLevel::MIN,
        high: CliffLevel::MAX,
    };

    /// The span of a position on the one level `level`.
    #[must_use]
    pub const fn single(level: CliffLevel) -> Self {
        Self {
            low: level,
            high: level,
        }
    }

    /// Whether the two spans share at least one level.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.low.0 <= other.high.0 && other.low.0 <= self.high.0
    }
}

/// World-unit height of one cliff level step.
pub const CLIFF_LEVEL_HEIGHT: i32 = 3;

/// Maximum allowed contiguous ramp run in cells along its ascending direction.
///
/// Maps containing contiguous ramp runs strictly exceeding this length are rejected by
/// [`crate::validation::validate_map`] with [`crate::validation::MapValidationError::RampRunTooLong`].
pub const MAX_RAMP_RUN_CELLS: u8 = 8;

/// Compass direction that a ramp ascends towards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RampDir {
    /// Ascends towards positive Y (+Y).
    North,
    /// Ascends towards negative Y (-Y).
    South,
    /// Ascends towards positive X (+X).
    East,
    /// Ascends towards negative X (-X).
    West,
    /// Ascends towards positive X and positive Y (+X, +Y).
    NorthEast,
    /// Ascends towards negative X and positive Y (-X, +Y).
    NorthWest,
    /// Ascends towards positive X and negative Y (+X, -Y).
    SouthEast,
    /// Ascends towards negative X and negative Y (-X, -Y).
    SouthWest,
}

/// Position of a ramp cell inside its contiguous ramp run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RampProfile {
    /// Compass direction that this ramp ascends towards.
    pub dir: RampDir,
    /// Base cliff level at the lower landing of this ramp run.
    pub low_level: CliffLevel,
    /// Zero-based cell index of this cell along the ascending direction within its run.
    pub index: u8,
    /// Total number of contiguous ramp cells in this run (invariant: strictly >= 1).
    pub run_len: u8,
}

impl RampProfile {
    /// Ramp progress t ∈ [0, 1] at cell-local coordinates `(fx, fy)` ∈ [0, 1]².
    #[must_use]
    pub fn progress(&self, fx: SimScalar, fy: SimScalar) -> SimScalar {
        let zero = SimScalar::ZERO;
        let one = SimScalar::ONE;
        let fx = fx.clamp(zero, one);
        let fy = fy.clamp(zero, one);

        let along = match self.dir {
            RampDir::North => fy,
            RampDir::South => one - fy,
            RampDir::East => fx,
            RampDir::West => one - fx,
            // Legacy diagonal progress formulas (not producible by map format v1)
            RampDir::NorthEast => (fx + fy) / SimScalar::from_num(2),
            RampDir::NorthWest => ((one - fx) + fy) / SimScalar::from_num(2),
            RampDir::SouthEast => (fx + (one - fy)) / SimScalar::from_num(2),
            RampDir::SouthWest => ((one - fx) + (one - fy)) / SimScalar::from_num(2),
        };

        if matches!(
            self.dir,
            RampDir::NorthEast | RampDir::NorthWest | RampDir::SouthEast | RampDir::SouthWest
        ) {
            along
        } else {
            (SimScalar::from_num(self.index) + along) / SimScalar::from_num(self.run_len)
        }
    }

    /// Surface altitude at cell-local coordinates `(fx, fy)` in world units.
    #[must_use]
    pub fn height_at(&self, fx: SimScalar, fy: SimScalar) -> SimScalar {
        self.low_level.height_scalar()
            + self.progress(fx, fy) * SimScalar::from_num(CLIFF_LEVEL_HEIGHT)
    }
}

/// Visual and acoustic terrain type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TerrainKind {
    /// Natural vegetation.
    Grass,
    /// Manufactured steel floor.
    MetalPlate,
    /// Barren rock and dust.
    Dirt,
    /// Bottomless void / space abyss.
    Abyss,
}

bitflags! {
    /// 16-bit flags defining spatial, pathfinding, and vision properties of a single 1x1 cell.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct CellFlags: u16 {
        /// Ground units can construct buildings on this cell.
        const BUILDABLE              = 1 << 0;
        /// Ground units can traverse this cell.
        const GROUND_PATHABLE        = 1 << 1;
        /// Ground units cannot see through this cell (e.g., tall grass or smoke vents).
        const LOS_BLOCKER            = 1 << 2;
        /// Modifies ground unit movement speed (creep or speed zone).
        const SPEED_ZONE             = 1 << 3;
        /// A structure currently occupies this cell.
        const OCCUPIED_BY_STRUCTURE  = 1 << 4;
        /// Cell is part of a ramp connecting two cliff levels.
        const RAMP                   = 1 << 5;
        /// Cell is an impassable cliff drop-off.
        const UNPASSABLE_CLIFF       = 1 << 6;
        /// A standing resource node's footprint occupies this cell (runtime state, plan
        /// `2026-11-20-resource-footprints` D-5).
        const OCCUPIED_BY_RESOURCE   = 1 << 7;
    }
}

impl CellFlags {
    /// Whether the cell's terrain is ground a unit may enter, whatever stands on it: a placed
    /// structure or resource node removes `GROUND_PATHABLE` from otherwise usable terrain, and
    /// stands on such terrain only.
    pub(crate) const fn is_usable_ground(self) -> bool {
        self.intersects(
            Self::GROUND_PATHABLE
                .union(Self::OCCUPIED_BY_STRUCTURE)
                .union(Self::OCCUPIED_BY_RESOURCE),
        ) && !self.contains(Self::UNPASSABLE_CLIFF)
    }
}

/// Properties of a single 1x1 tile on the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapCell {
    /// Elevation plateau of this cell.
    pub cliff_level: CliffLevel,
    /// Optional ramp ascending direction if this cell is a ramp tile.
    pub ramp: Option<RampDir>,
    /// Visual and material terrain category.
    pub terrain_kind: TerrainKind,
    /// Bitflags controlling passability, vision, and buildability.
    pub flags: CellFlags,
    /// Identifier of structure occupying this cell, if any.
    pub occupying_structure: Option<EntityId>,
    /// The standing resource node whose footprint occupies this cell, if any (runtime state).
    pub occupying_resource: Option<ResourceNodeId>,
}

impl MapCell {
    /// Creates a default buildable and pathable flat ground cell at the given cliff level.
    #[must_use]
    pub fn default_ground(cliff: CliffLevel) -> Self {
        Self {
            cliff_level: cliff,
            ramp: None,
            terrain_kind: TerrainKind::Grass,
            flags: CellFlags::BUILDABLE | CellFlags::GROUND_PATHABLE,
            occupying_structure: None,
            occupying_resource: None,
        }
    }
}

/// Natural resource node located on the map.
///
/// A node blocks exactly when it is placed (plan `2026-11-20-resource-footprints` D-4): its
/// footprint, from the catalog's resource footprint of its kind, takes cells relative to its
/// anchor `cell`, and its outline is cut into the navigation mesh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceNode {
    /// Continuous 2D world position: the anchor cell's centre until the node is first placed,
    /// the centre of its footprint from then on.
    pub pos: SimVec2,
    /// Type of resource.
    pub kind: ResourceKind,
    /// Remaining harvestable units.
    pub remaining: u32,
    /// The anchor cell: the node's footprint is placed relative to it.
    pub cell: (u32, u32),
    /// The node's placed footprint while it stands; `None` before placement and after removal.
    pub placed: Option<PlacedResource>,
}

/// A standing resource node's footprint and the flags its cells had before it was placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedResource {
    /// The footprint's cells and outline.
    pub footprint: PlacedFootprint,
    /// Row-major flags of the footprint cells from before placement, restored on removal; slots
    /// past the footprint's cell count are empty.
    pub prior_flags: [CellFlags; 16],
}

/// Neutral observation tower that grants vision when occupied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watchtower {
    /// Unique entity ID of the tower.
    pub id: EntityId,
    /// Continuous 2D world position.
    pub pos: SimVec2,
    /// Proximity radius required to capture control of the tower.
    pub capture_radius: SimScalar,
    /// Vision radius granted to controlling player.
    pub reveal_radius: SimScalar,
    /// Player ID currently controlling this tower, or `None` if neutral/contested.
    pub controlling_player: Option<PlayerId>,
}

/// Metadata tracking a building dome placed on the grid.
///
/// A structure has two layers (plan `2026-11-18-contour-footprints` D-1): its footprint cells
/// (`top_left`, `width`, `height`), which it takes from the placement grid, and its pathing
/// `shape`, centred on those cells, which the navigation mesh, the clearance field and ground
/// movement read. Its geometry is in `footprint.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedStructure {
    /// Structure entity ID.
    pub id: EntityId,
    /// Top-left (minimum X, minimum Y) cell coordinate.
    pub top_left: (u32, u32),
    /// Foundation width in 1x1 cells.
    pub width: u8,
    /// Foundation height in 1x1 cells.
    pub height: u8,
    /// Row-major flags of the footprint cells from before placement, restored on removal.
    pub prior_flags: Vec<CellFlags>,
    /// Pathing shape, centred on the footprint cells, in quarter cells; it lies in the cells.
    pub shape: FootprintShape,
    /// Whether the footprint lets ground units walk (plan `2026-12-15-swarm-playable` D-8: a
    /// burrowed Creep Tumor analogue's `Footprint1x1Underground`, set once by
    /// [`GameMap::open_structure_footprint`]). An open structure keeps its cells, its
    /// `OCCUPIED_BY_STRUCTURE` flag and its occupant, so placement still refuses them and it stays
    /// a target; every obstacle reader (the navigation mesh, the clearance walls, flee and the
    /// cell-walkability tests) passes over it ([`Self::blocks_ground`]). Hashed with the map.
    #[serde(default)]
    pub ground_open: bool,
}

impl PlacedStructure {
    /// Whether this structure is an obstacle to ground movement: every placed structure but one
    /// whose footprint was opened ([`Self::ground_open`]).
    #[must_use]
    #[inline]
    pub const fn blocks_ground(&self) -> bool {
        !self.ground_open
    }
}

/// The authoritative game map representing terrain, cliffs, ramps, and obstacles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameMap {
    width: u32,
    height: u32,
    cells: Vec<MapCell>,
    structures: BTreeMap<EntityId, PlacedStructure>,
    resources: Vec<ResourceNode>,
    watchtowers: Vec<Watchtower>,
    /// Counts mutable accesses to cells. Derived state, neither saved nor hashed.
    #[serde(skip)]
    cell_revision: u64,
    /// Counts the footprints of structures and resource nodes placed, removed or opened. Derived
    /// state, neither saved nor hashed.
    #[serde(skip)]
    footprint_revision: u64,
    /// Which cells are clipped (`crate::diagonal`): per cell in row-major order, its convex
    /// bevels' corner bits and a bit for a diagonal cut (plan
    /// `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-1′). Established by a scan when the
    /// map is constructed, and dropped by every mutable access to cells, after which
    /// [`Self::diagonal_cut`] and [`Self::convex_bevels`] evaluate their rules for every cell.
    /// Derived state, neither saved nor hashed; it only ever answers what the rules answered on
    /// the same cells, so it cannot go stale.
    #[serde(skip)]
    clip_summary: Option<ClipSummary>,
}

/// The clip of every cell of a map (see [`GameMap::diagonal_cut`] and
/// [`GameMap::convex_bevels`]): per cell, row-major, the low four bits are its
/// [`crate::diagonal::BevelCorners`] and [`ClipSummary::CUT`] is set when it has a diagonal cut.
/// Every map has at least the bevels of its four corner cells, so only the per-cell byte decides.
#[derive(Debug, Clone, Default)]
struct ClipSummary {
    /// One byte per cell, row-major.
    cells: Vec<u8>,
}

impl ClipSummary {
    /// The bit of a cell's byte set when the cell has a diagonal cut.
    const CUT: u8 = 1 << 4;
}

impl GameMap {
    /// Constructs a new empty game map initialized with `default_cell`.
    ///
    /// # Errors
    /// Returns `Err(MapError::InvalidDimensions)` if width or height is 0.
    pub fn new(width: u32, height: u32, default_cell: MapCell) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(MapError::InvalidDimensions { width, height });
        }
        let total = (width as usize)
            .checked_mul(height as usize)
            .ok_or(MapError::InvalidDimensions { width, height })?;
        let cells = vec![default_cell; total];
        Ok(Self {
            width,
            height,
            cells,
            structures: BTreeMap::new(),
            resources: Vec::new(),
            watchtowers: Vec::new(),
            cell_revision: 0,
            footprint_revision: 0,
            clip_summary: None,
        }
        .with_clip_summary())
    }

    /// Constructs a game map from an existing collection of cells and entities.
    ///
    /// # Errors
    /// Returns `Err(MapError::InvalidDimensions)` if dimensions do not match cell vector length.
    pub fn from_cells(
        width: u32,
        height: u32,
        cells: Vec<MapCell>,
        resources: Vec<ResourceNode>,
        watchtowers: Vec<Watchtower>,
    ) -> Result<Self> {
        if width == 0 || height == 0 || cells.len() != (width as usize) * (height as usize) {
            return Err(MapError::InvalidDimensions { width, height });
        }
        Ok(Self {
            width,
            height,
            cells,
            structures: BTreeMap::new(),
            resources,
            watchtowers,
            cell_revision: 0,
            footprint_revision: 0,
            clip_summary: None,
        }
        .with_clip_summary())
    }

    /// Width of the map in 1x1 grid cells.
    #[must_use]
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height of the map in 1x1 grid cells.
    #[must_use]
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns a slice of all cells in row-major order (`index = y * width + x`).
    #[must_use]
    #[inline]
    pub fn cells(&self) -> &[MapCell] {
        &self.cells
    }

    /// Returns a mutable slice of all cells.
    #[must_use]
    #[inline]
    pub fn cells_mut(&mut self) -> &mut [MapCell] {
        self.cell_revision = self.cell_revision.wrapping_add(1);
        self.clip_summary = None;
        &mut self.cells
    }

    /// `self` with its clip summary established: each cell's convex bevels and whether it has a
    /// diagonal cut.
    // PERFORMANCE RATIONALE:
    // Why: The traversal predicate, placement, the swept-body test and every navigation mesh and
    // clearance rebuild ask cells for their cut and bevels, tens of thousands of times a tick,
    // and evaluating the rules costs up to twenty cell reads per cell.
    // What: One scan when the map is built stores a byte per cell, the bevels' corner bits and a
    // cut bit; the queries answer a cell's bevels from its byte and skip the cut rule for a cell
    // without the cut bit.
    // Trade-off: A byte per cell and a scan of the map at construction (one 3x3 block per cell);
    // the summary is dropped by every mutable access to cells, so it can only answer what the
    // rules answer (`the_clip_summary_never_hides_a_clip`).
    fn with_clip_summary(mut self) -> Self {
        let mut cells = vec![0_u8; self.cells.len()];
        for y in 0..self.height {
            for x in 0..self.width {
                let index = y as usize * self.width as usize + x as usize;
                let cut = self.diagonal_cut(x, y).is_some();
                cells[index] =
                    self.convex_bevels(x, y).bits() | if cut { ClipSummary::CUT } else { 0 };
            }
        }
        self.clip_summary = Some(ClipSummary { cells });
        self
    }

    /// Whether cell `(x, y)` is proved to have neither a diagonal cut nor a convex bevel (plan
    /// `2026-12-02-diagonal-cliff-walkability` D-9, Amendment 3 D-1′): `true` from construction
    /// for an unclipped cell, until the first mutable access to the map's cells. `false` decides
    /// nothing. Read by the unit tests of the summary.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn proved_unclipped(&self, x: u32, y: u32) -> bool {
        self.clip_summary.is_some() && !self.may_be_clipped(x, y)
    }

    /// The summary byte of cell `(x, y)`, on the map, if the map holds a summary.
    #[inline]
    fn clip_byte(&self, x: u32, y: u32) -> Option<u8> {
        let summary = self.clip_summary.as_ref()?;
        summary
            .cells
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }

    /// Whether cell `(x, y)`, on the map, may have a diagonal cut or a convex bevel: `false` only
    /// when the summary built with the map proves it has neither.
    #[must_use]
    #[inline]
    pub(crate) fn may_be_clipped(&self, x: u32, y: u32) -> bool {
        self.clip_byte(x, y).is_none_or(|byte| byte != 0)
    }

    /// Whether cell `(x, y)`, on the map, may have a diagonal cut: `false` only when the summary
    /// proves it has none.
    #[must_use]
    #[inline]
    pub(crate) fn may_be_cut(&self, x: u32, y: u32) -> bool {
        self.clip_byte(x, y)
            .is_none_or(|byte| byte & ClipSummary::CUT != 0)
    }

    /// The bevel bits of cell `(x, y)`, on the map, from the summary; `None` without one.
    #[must_use]
    #[inline]
    pub(crate) fn summarised_bevels(&self, x: u32, y: u32) -> Option<u8> {
        self.clip_byte(x, y).map(|byte| byte & 0b1111)
    }

    /// Changes whenever cells may have been edited, so derived data knows to rebuild. Placing a
    /// structure or a resource node is no such edit: see [`Self::footprint_revision`].
    #[must_use]
    pub fn cell_revision(&self) -> u64 {
        self.cell_revision
    }

    /// Changes whenever the footprint of a structure or a resource node is placed, removed or
    /// opened, so data derived from what stands on the map knows to rebuild.
    #[must_use]
    pub const fn footprint_revision(&self) -> u64 {
        self.footprint_revision
    }

    /// Counts one footprint change ([`Self::footprint_revision`]).
    const fn footprints_changed(&mut self) {
        self.footprint_revision = self.footprint_revision.wrapping_add(1);
    }

    /// Whether this map has the size and the terrain of `other`, whatever stands on either: every
    /// cell has the same level, ramp, kind and flags, but for the flags a footprint changes.
    /// Of those only whether the ground is usable counts, as
    /// [`Self::terrain_step_is_connected`] reads it.
    #[must_use]
    pub(crate) fn has_terrain_of(&self, other: &Self) -> bool {
        let terrain = |cell: &MapCell| {
            let footprint = CellFlags::BUILDABLE
                | CellFlags::GROUND_PATHABLE
                | CellFlags::OCCUPIED_BY_STRUCTURE
                | CellFlags::OCCUPIED_BY_RESOURCE;
            (
                cell.cliff_level,
                cell.ramp,
                cell.terrain_kind,
                cell.flags.difference(footprint),
                cell.flags.is_usable_ground(),
            )
        };
        (self.width, self.height) == (other.width, other.height)
            && self
                .cells
                .iter()
                .zip(&other.cells)
                .all(|(mine, theirs)| terrain(mine) == terrain(theirs))
    }

    /// Returns a reference to all placed structures on the map.
    #[must_use]
    #[inline]
    pub fn structures(&self) -> &BTreeMap<EntityId, PlacedStructure> {
        &self.structures
    }

    /// Returns a slice of natural resource nodes.
    #[must_use]
    #[inline]
    pub fn resources(&self) -> &[ResourceNode] {
        &self.resources
    }

    /// Returns a mutable slice of natural resource nodes.
    #[must_use]
    #[inline]
    pub fn resources_mut(&mut self) -> &mut [ResourceNode] {
        &mut self.resources
    }

    /// Returns a slice of watchtowers.
    #[must_use]
    #[inline]
    pub fn watchtowers(&self) -> &[Watchtower] {
        &self.watchtowers
    }

    /// Returns a mutable slice of watchtowers.
    #[must_use]
    #[inline]
    pub fn watchtowers_mut(&mut self) -> &mut [Watchtower] {
        &mut self.watchtowers
    }

    /// Tests whether discrete grid coordinates `(x, y)` reside within map boundaries.
    #[must_use]
    #[inline]
    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        u32::try_from(x).is_ok_and(|x| x < self.width)
            && u32::try_from(y).is_ok_and(|y| y < self.height)
    }

    /// Returns the cell at a signed offset from `cell`, or `None` if that leaves the map.
    #[must_use]
    #[inline]
    pub fn offset_cell(&self, cell: (u32, u32), offset: (i32, i32)) -> Option<(u32, u32)> {
        let x = cell.0.checked_add_signed(offset.0)?;
        let y = cell.1.checked_add_signed(offset.1)?;
        (x < self.width && y < self.height).then_some((x, y))
    }

    fn out_of_bounds(&self, x: u32, y: u32) -> MapError {
        MapError::OutOfBounds {
            x: i32::try_from(x).unwrap_or(i32::MAX),
            y: i32::try_from(y).unwrap_or(i32::MAX),
            width: self.width,
            height: self.height,
        }
    }

    /// Retrieves an immutable reference to the cell at discrete grid coordinates `(x, y)`.
    ///
    /// # Errors
    /// Returns `Err(MapError::OutOfBounds)` if coordinates fall outside the map.
    pub fn cell(&self, x: u32, y: u32) -> Result<&MapCell> {
        if x >= self.width || y >= self.height {
            return Err(self.out_of_bounds(x, y));
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        Ok(&self.cells[idx])
    }

    /// Retrieves a mutable reference to the cell at discrete grid coordinates `(x, y)`.
    ///
    /// # Errors
    /// Returns `Err(MapError::OutOfBounds)` if coordinates fall outside the map.
    pub fn cell_mut(&mut self, x: u32, y: u32) -> Result<&mut MapCell> {
        if x >= self.width || y >= self.height {
            return Err(self.out_of_bounds(x, y));
        }
        self.cell_revision = self.cell_revision.wrapping_add(1);
        self.clip_summary = None;
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        Ok(&mut self.cells[idx])
    }

    /// Converts continuous 2D world coordinates into discrete 1x1 grid cell coordinates.
    ///
    /// # Errors
    /// Returns `Err(MapError::OutOfBounds)` if `pos` lies outside map bounds.
    pub fn world_to_cell(&self, pos: SimVec2) -> Result<(u32, u32)> {
        if pos.x < SimScalar::ZERO || pos.y < SimScalar::ZERO {
            return Err(MapError::OutOfBounds {
                x: -1,
                y: -1,
                width: self.width,
                height: self.height,
            });
        }
        // Both coordinates are nonnegative here, so this conversion is a plain floor.
        let cx = pos.x.saturating_to_u32();
        let cy = pos.y.saturating_to_u32();
        if cx >= self.width || cy >= self.height {
            return Err(self.out_of_bounds(cx, cy));
        }
        Ok((cx, cy))
    }

    /// The cliff levels the ground at `pos` belongs to: the level stored in the cell under
    /// `pos` for a flat cell, and that level and the one above it for a ramp cell (owner answer
    /// Q0099 1(c)). A ramp cell stores its lower landing, and map validation requires the upper
    /// landing to be one level higher (`RampUpperLandingMismatch`), so the span is exactly the
    /// two landings; on an unvalidated map a ramp stored at [`CliffLevel::MAX`] spans that level
    /// only. Diagonal legacy ramps span the same way. A position off the map takes the span of
    /// the nearest cell on the map, so every position has one. The span reads the terrain
    /// alone, not what stands there: combat decides how an air unit or an air blast reads it
    /// (plan `2026-11-24-owner-answers-cliff-and-vision` D-2).
    ///
    /// `pos` is in world units; a coordinate is floored to its cell after a clamp to
    /// `[0, width)` × `[0, height)`, so a whole-number coordinate lies in the cell that starts
    /// there. Area damage reads it to keep a search to its centre's level (plan
    /// `2026-11-23-splash-cliff-levels` D-2, `StarCraft` II's `SameCliff`).
    #[must_use]
    pub fn cliff_span_at(&self, pos: SimVec2) -> CliffSpan {
        // `saturating_to_u32` floors and turns a negative coordinate into 0; `min` keeps a
        // coordinate at or past the far edge on the last cell. `new` and `from_cells` refuse a
        // zero size, so the subtraction cannot wrap. Both constructors also make `cells` cover
        // the size; only a map deserialized with fewer cells than its size could miss, and it
        // reads the lowest level there rather than panicking in the simulation.
        let x = pos.x.saturating_to_u32().min(self.width.saturating_sub(1));
        let y = pos.y.saturating_to_u32().min(self.height.saturating_sub(1));
        let index = (y as usize) * (self.width as usize) + (x as usize);
        self.cells
            .get(index)
            .map_or(CliffSpan::single(CliffLevel::MIN), |cell| {
                let low = cell.cliff_level;
                if cell.ramp.is_some() {
                    CliffSpan {
                        low,
                        high: CliffLevel(low.0.saturating_add(1).min(CliffLevel::MAX.0)),
                    }
                } else {
                    CliffSpan::single(low)
                }
            })
    }

    /// Converts discrete grid cell coordinates into the continuous world center position `(x + 0.5, y + 0.5)`.
    ///
    /// # Errors
    /// Returns `Err(MapError::OutOfBounds)` if cell coordinates are outside map bounds.
    pub fn cell_to_world_center(&self, x: u32, y: u32) -> Result<SimVec2> {
        if x >= self.width || y >= self.height {
            return Err(self.out_of_bounds(x, y));
        }
        Ok(SimVec2::new(
            SimScalar::from_num(x) + SimScalar::HALF,
            SimScalar::from_num(y) + SimScalar::HALF,
        ))
    }

    /// Returns the ramp profile of cell `(x, y)`, or `None` if it is not a ramp.
    #[must_use]
    pub fn ramp_profile(&self, x: u32, y: u32) -> Option<RampProfile> {
        let cell = self.cell(x, y).ok()?;
        let dir = cell.ramp?;

        let (dx, dy) = match dir {
            RampDir::North => (0i32, 1i32),
            RampDir::South => (0i32, -1i32),
            RampDir::East => (1i32, 0i32),
            RampDir::West => (-1i32, 0i32),
            RampDir::NorthEast | RampDir::NorthWest | RampDir::SouthEast | RampDir::SouthWest => {
                // Legacy behaviour for diagonal ramps (index = 0, run_len = 1)
                return Some(RampProfile {
                    dir,
                    low_level: cell.cliff_level,
                    index: 0,
                    run_len: 1,
                });
            }
        };

        // Walk in -s (descending direction)
        let continues_run = |candidate: Option<(u32, u32)>| {
            candidate.filter(|&(cx, cy)| {
                self.cell(cx, cy).is_ok_and(|neighbor| {
                    neighbor.ramp == Some(dir) && neighbor.cliff_level == cell.cliff_level
                })
            })
        };

        let mut index = 0u8;
        let mut at = (x, y);
        while index < MAX_RAMP_RUN_CELLS - 1 {
            let Some(next) = continues_run(self.offset_cell(at, (-dx, -dy))) else {
                break;
            };
            at = next;
            index += 1;
        }

        // Walk in +s (ascending direction)
        let mut after = 0u8;
        at = (x, y);
        while after < MAX_RAMP_RUN_CELLS - 1 {
            let Some(next) = continues_run(self.offset_cell(at, (dx, dy))) else {
                break;
            };
            at = next;
            after += 1;
        }

        let run_len = index + 1 + after;
        Some(RampProfile {
            dir,
            low_level: cell.cliff_level,
            index,
            run_len,
        })
    }

    /// Computes deterministic fixed-point terrain altitude at continuous world position `pos`.
    ///
    /// If `pos` falls on a flat plateau, returns `cliff_level.height_scalar()`.
    /// If on a ramp cell, performs deterministic linear interpolation along the ramp axis using `RampProfile`.
    #[must_use]
    pub fn terrain_altitude_scalar(&self, pos: SimVec2) -> SimScalar {
        let Ok((cx, cy)) = self.world_to_cell(pos) else {
            return SimScalar::ZERO;
        };
        let Ok(cell) = self.cell(cx, cy) else {
            return SimScalar::ZERO;
        };
        let Some(profile) = self.ramp_profile(cx, cy) else {
            return cell.cliff_level.height_scalar();
        };

        let fx = pos.x - SimScalar::from_num(cx);
        let fy = pos.y - SimScalar::from_num(cy);
        profile.height_at(fx, fy)
    }

    /// Computes smooth visual floating-point altitude for client rendering interpolation.
    #[must_use]
    pub fn terrain_altitude_at(&self, pos: SimVec2) -> f32 {
        self.terrain_altitude_scalar(pos).to_f32()
    }

    /// Validates whether a building footprint of dimensions `w x h` can be placed at `(cell_x, cell_y)`.
    ///
    /// # Errors
    /// Returns `Err(MapError::InvalidFootprintDimensions)` if `w == 0` or `h == 0`.
    /// Returns `Err(MapError::PlacementBlocked)` if:
    /// - Footprint extends outside map bounds.
    /// - Any cell is not walkable ground (plan `2026-11-18-contour-footprints` D-5), is marked
    ///   unbuildable, or overlaps a ramp.
    /// - Any cell has a diagonal cut (plan `2026-12-02-diagonal-cliff-walkability` D-6): its
    ///   outer triangle is no ground, and a footprint there would cross the cut's foot.
    /// - Any cell is already occupied by another structure.
    /// - Cells in the footprint straddle multiple cliff elevation plateaus.
    pub fn can_place_building(&self, cell_x: u32, cell_y: u32, w: u8, h: u8) -> Result<()> {
        self.can_place_building_where(cell_x, cell_y, w, h, |_, _, _| true)
    }

    /// As [`Self::can_place_building`], with `occupied` deciding whether a structure on a cell
    /// counts against the site.
    ///
    /// This is how a caller asks about a site by what one player knows rather than by the
    /// truth. Terrain is public, so the predicate can never excuse it. `occupied` receives the
    /// cell coordinates and the occupant, and is called only for cells holding a structure.
    /// A cell whose structure it ignores is judged as the bare ground the structure was placed
    /// on, which [`Self::place_structure`] proved buildable.
    ///
    /// # Errors
    /// As [`Self::can_place_building`].
    pub fn can_place_building_where(
        &self,
        cell_x: u32,
        cell_y: u32,
        w: u8,
        h: u8,
        occupied: impl Fn(u32, u32, EntityId) -> bool,
    ) -> Result<()> {
        if w == 0 || h == 0 {
            return Err(MapError::InvalidFootprintDimensions {
                width: w,
                height: h,
            });
        }

        let mut expected_cliff: Option<CliffLevel> = None;

        for dy in 0..h {
            for dx in 0..w {
                let cx = cell_x + u32::from(dx);
                let cy = cell_y + u32::from(dy);

                if cx >= self.width || cy >= self.height {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::OutOfBounds,
                    });
                }

                let cell = self.cell(cx, cy)?;

                // Resource nodes are public map data (plan `2026-11-20-resource-footprints` D-9):
                // no knowledge predicate excuses one.
                if let Some(node) = cell.occupying_resource {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::OccupiedByResource(node),
                    });
                }

                if cell.flags.contains(CellFlags::RAMP) {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::OverlapsRamp,
                    });
                }

                if self.diagonal_cut(cx, cy).is_some() {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::DiagonalCliff,
                    });
                }

                let has_structure = cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE)
                    || cell.occupying_structure.is_some();
                if has_structure {
                    let occ_id = cell.occupying_structure.unwrap_or(EntityId(0));
                    if occupied(cx, cy, occ_id) {
                        return Err(MapError::PlacementBlocked {
                            cell_x,
                            cell_y,
                            reason: PlacementFailureReason::OccupiedByStructure(occ_id),
                        });
                    }
                }

                // `place_structure` clears BUILDABLE and GROUND_PATHABLE, so the flags say nothing
                // under a structure; the ground it was placed on passed both checks.
                if !has_structure && !cell.flags.contains(CellFlags::GROUND_PATHABLE) {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::UnpathableTerrain,
                    });
                }
                if !has_structure && !cell.flags.contains(CellFlags::BUILDABLE) {
                    return Err(MapError::PlacementBlocked {
                        cell_x,
                        cell_y,
                        reason: PlacementFailureReason::UnbuildableTerrain,
                    });
                }

                match expected_cliff {
                    None => expected_cliff = Some(cell.cliff_level),
                    Some(expected) if expected == cell.cliff_level => {}
                    Some(_) => {
                        return Err(MapError::PlacementBlocked {
                            cell_x,
                            cell_y,
                            reason: PlacementFailureReason::CliffLevelMismatch,
                        });
                    }
                }
            }
        }

        Ok(())
    }

    /// Places a building foundation dome on the map with its footprint cells at `cell` (the
    /// minimum cell) and its pathing shape, updating passability and occupancy flags.
    ///
    /// # Errors
    /// Returns `Err(MapError::InvalidFootprintShape)` if the shape does not lie in its cells, and
    /// `Err(MapError::PlacementBlocked)` if the footprint cannot be placed.
    pub fn place_structure(
        &mut self,
        id: EntityId,
        cell: (u32, u32),
        footprint: StructureFootprint,
    ) -> Result<()> {
        let ((cell_x, cell_y), w, h) = (cell, footprint.width, footprint.height);
        footprint.validate()?;
        self.can_place_building(cell_x, cell_y, w, h)?;
        // An outline may cover a bevelled cell but not cross its toe (plan
        // `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-6′ item 2, Lemma L-4).
        if self.outline_crosses_a_toe(&PlacedFootprint::new(cell, footprint)) {
            return Err(MapError::PlacementBlocked {
                cell_x,
                cell_y,
                reason: PlacementFailureReason::DiagonalCliff,
            });
        }

        self.footprints_changed();
        let mut prior_flags = Vec::with_capacity(usize::from(w) * usize::from(h));
        for dy in 0..h {
            for dx in 0..w {
                let cx = cell_x + u32::from(dx);
                let cy = cell_y + u32::from(dy);
                let idx = (cy as usize) * (self.width as usize) + (cx as usize);
                let cell = &mut self.cells[idx];
                prior_flags.push(cell.flags);
                cell.flags.insert(CellFlags::OCCUPIED_BY_STRUCTURE);
                cell.flags
                    .remove(CellFlags::BUILDABLE | CellFlags::GROUND_PATHABLE);
                cell.occupying_structure = Some(id);
            }
        }

        self.structures.insert(
            id,
            PlacedStructure {
                id,
                top_left: (cell_x, cell_y),
                width: w,
                height: h,
                prior_flags,
                shape: footprint.shape,
                ground_open: false,
            },
        );

        Ok(())
    }

    /// Removes a building foundation dome, restoring exactly the cell flags found at placement.
    ///
    /// A cell that was buildable but not walkable stays unwalkable after the building is gone.
    ///
    /// # Errors
    /// Returns `Err(MapError::StructureNotFound)` if `id` is not registered on the map.
    pub fn remove_structure(&mut self, id: EntityId) -> Result<PlacedStructure> {
        let placed = self
            .structures
            .remove(&id)
            .ok_or(MapError::StructureNotFound(id))?;

        let mut prior_flags = placed.prior_flags.iter();
        self.footprints_changed();
        for dy in 0..placed.height {
            for dx in 0..placed.width {
                let cx = placed.top_left.0 + u32::from(dx);
                let cy = placed.top_left.1 + u32::from(dy);
                let idx = (cy as usize) * (self.width as usize) + (cx as usize);
                let cell = &mut self.cells[idx];
                if let Some(flags) = prior_flags.next() {
                    cell.flags = *flags;
                }
                cell.occupying_structure = None;
            }
        }

        Ok(placed)
    }

    /// Opens structure `id`'s footprint to ground movement (plan `2026-12-15-swarm-playable`
    /// D-8): each cell gets back the `GROUND_PATHABLE` of its prior flags (a cell that was not
    /// walkable before placement stays unwalkable) and keeps `OCCUPIED_BY_STRUCTURE`, its
    /// occupant and its cleared `BUILDABLE`, and the structure is marked
    /// [`PlacedStructure::ground_open`]. [`Self::remove_structure`] restores the prior flags as
    /// for any structure. Returns whether the footprint was closed before; opening an open one
    /// changes nothing. The caller rebuilds the pathfinder's mesh and clearance.
    ///
    /// # Errors
    /// Returns `Err(MapError::StructureNotFound)` if `id` is not registered on the map.
    pub fn open_structure_footprint(&mut self, id: EntityId) -> Result<bool> {
        let width = self.width as usize;
        let placed = self
            .structures
            .get_mut(&id)
            .ok_or(MapError::StructureNotFound(id))?;
        if placed.ground_open {
            return Ok(false);
        }
        placed.ground_open = true;
        self.footprint_revision = self.footprint_revision.wrapping_add(1);
        let mut prior_flags = placed.prior_flags.iter();
        for dy in 0..placed.height {
            for dx in 0..placed.width {
                let cx = placed.top_left.0 as usize + usize::from(dx);
                let cy = placed.top_left.1 as usize + usize::from(dy);
                let walkable = prior_flags
                    .next()
                    .is_some_and(|flags| flags.contains(CellFlags::GROUND_PATHABLE));
                if walkable {
                    self.cells[cy * width + cx]
                        .flags
                        .insert(CellFlags::GROUND_PATHABLE);
                }
            }
        }
        Ok(true)
    }

    /// Whether a structure on `cell` blocks ground movement there: the cell's registered occupant
    /// is a structure whose footprint is not open ([`PlacedStructure::blocks_ground`]). A cell
    /// with no registered occupant blocks no ground movement as a structure, whatever its flags:
    /// it reads as an open footprint does (P-11 of plan `2026-12-15-swarm-playable`). The
    /// cell-flag form of [`Self::ground_blocking_structures`] for readers that test cells; on a
    /// map built by placement it agrees with `OCCUPIED_BY_STRUCTURE` but for open footprints.
    #[must_use]
    pub fn structure_blocks_cell(&self, cell: &MapCell) -> bool {
        cell.occupying_structure
            .and_then(|id| self.structures.get(&id))
            .is_some_and(PlacedStructure::blocks_ground)
    }

    /// The placed structures that block ground movement, in ID order: every one but those
    /// whose footprint is open ([`PlacedStructure::blocks_ground`]).
    pub fn ground_blocking_structures(&self) -> impl Iterator<Item = &PlacedStructure> {
        self.structures
            .values()
            .filter(|placed| placed.blocks_ground())
    }

    /// Places every resource node's footprint, in node order, by the footprint of its kind in
    /// `table` (plan `2026-11-20-resource-footprints` D-4, D-5): each footprint cell gains
    /// `OCCUPIED_BY_RESOURCE` and the node as its occupant and loses `BUILDABLE` and
    /// `GROUND_PATHABLE`, the prior flags are kept for removal, and the node's position becomes
    /// the centre of its footprint. Placement stops at the first node that cannot be placed;
    /// nodes before it stay placed.
    ///
    /// # Errors
    /// [`MapError::ResourceFootprint`] naming the node: its kind has no footprint or an invalid
    /// shape, a cell lies beyond the map, overlaps another node or a structure, is not walkable,
    /// buildable, non-ramp ground or is on another cliff level than the anchor, or the node is
    /// already placed.
    pub fn place_resource_footprints(&mut self, table: &ResourceFootprints) -> Result<()> {
        for index in 0..self.resources.len() {
            let node = ResourceNodeId(u32::try_from(index).unwrap_or(u32::MAX));
            self.place_one_resource_footprint(node, table)?;
        }
        Ok(())
    }

    /// Places one resource node's footprint by `table`, as
    /// [`Self::place_resource_footprints`] places each: a node removed from the map, or moved
    /// while not placed, can stand again.
    ///
    /// # Errors
    /// As [`Self::place_resource_footprints`] for this node; a node index beyond the map's
    /// nodes is [`ResourceFootprintFailure::NotPlaced`].
    pub fn place_one_resource_footprint(
        &mut self,
        node: ResourceNodeId,
        table: &ResourceFootprints,
    ) -> Result<()> {
        let index = node.0 as usize;
        if index >= self.resources.len() {
            return Err(MapError::ResourceFootprint {
                node,
                reason: ResourceFootprintFailure::NotPlaced,
            });
        }
        self.place_resource_footprint(node, index, table)
            .map_err(|reason| MapError::ResourceFootprint { node, reason })
    }

    /// Places node `index` (identified as `node`) by `table`; on failure nothing changes.
    pub(crate) fn place_resource_footprint(
        &mut self,
        node: ResourceNodeId,
        index: usize,
        table: &ResourceFootprints,
    ) -> std::result::Result<(), ResourceFootprintFailure> {
        let resource = &self.resources[index];
        if resource.placed.is_some() {
            return Err(ResourceFootprintFailure::AlreadyPlaced);
        }
        let row = table
            .get(resource.kind)
            .ok_or(ResourceFootprintFailure::NoFootprint)?;
        let footprint = row.footprint();
        footprint
            .validate()
            .map_err(|_| ResourceFootprintFailure::InvalidShape)?;
        let (left, bottom) = self.resource_cells_origin(resource.cell, row.cells)?;
        let anchor_level = self
            .cell(resource.cell.0, resource.cell.1)
            .map_err(|_| ResourceFootprintFailure::OutOfBounds)?
            .cliff_level;
        let cells = Self::rectangle(left, bottom, footprint.width, footprint.height);
        for (x, y) in cells.clone() {
            let cell = &self.cells[self.index_of(x, y)];
            if let Some(other) = cell.occupying_resource {
                return Err(ResourceFootprintFailure::OverlapsNode(other));
            }
            if let Some(structure) = cell.occupying_structure {
                return Err(ResourceFootprintFailure::OverlapsStructure(structure));
            }
            let open = cell
                .flags
                .contains(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE)
                && !cell.flags.contains(CellFlags::RAMP)
                && cell.ramp.is_none();
            if !open {
                return Err(ResourceFootprintFailure::NotOpenGround { x, y });
            }
            if self.diagonal_cut(x, y).is_some() {
                return Err(ResourceFootprintFailure::DiagonalCliff { x, y });
            }
            if cell.cliff_level != anchor_level {
                return Err(ResourceFootprintFailure::CliffLevelMismatch { x, y });
            }
        }
        // A node may cover a bevelled cell but its outline may not cross the toe (plan
        // `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-6′ item 2, Lemma L-4); the
        // failure names the footprint's first cell.
        let placed = PlacedFootprint::new((left, bottom), footprint);
        if self.outline_crosses_a_toe(&placed) {
            return Err(ResourceFootprintFailure::DiagonalCliff { x: left, y: bottom });
        }
        self.footprints_changed();
        let mut prior_flags = [CellFlags::empty(); 16];
        for (slot, (x, y)) in prior_flags.iter_mut().zip(cells) {
            let at = self.index_of(x, y);
            let cell = &mut self.cells[at];
            *slot = cell.flags;
            cell.flags.insert(CellFlags::OCCUPIED_BY_RESOURCE);
            cell.flags
                .remove(CellFlags::BUILDABLE | CellFlags::GROUND_PATHABLE);
            cell.occupying_resource = Some(node);
        }
        let resource = &mut self.resources[index];
        resource.pos = placed.centre().to_sim();
        resource.placed = Some(PlacedResource {
            footprint: placed,
            prior_flags,
        });
        Ok(())
    }

    /// The bottom-left cell of a footprint whose cells are `(dx, dy, width, height)` from
    /// `anchor`, if the whole rectangle lies on the map.
    fn resource_cells_origin(
        &self,
        anchor: (u32, u32),
        (dx, dy, width, height): (i8, i8, u8, u8),
    ) -> std::result::Result<(u32, u32), ResourceFootprintFailure> {
        let left = i64::from(anchor.0) + i64::from(dx);
        let bottom = i64::from(anchor.1) + i64::from(dy);
        let fits = left >= 0
            && bottom >= 0
            && left + i64::from(width) <= i64::from(self.width)
            && bottom + i64::from(height) <= i64::from(self.height);
        match (u32::try_from(left), u32::try_from(bottom)) {
            (Ok(left), Ok(bottom)) if fits => Ok((left, bottom)),
            _ => Err(ResourceFootprintFailure::OutOfBounds),
        }
    }

    /// The cells of a `width` by `height` rectangle from `(left, bottom)`, row by row.
    fn rectangle(
        left: u32,
        bottom: u32,
        width: u8,
        height: u8,
    ) -> impl Iterator<Item = (u32, u32)> + Clone {
        (0..u32::from(height))
            .flat_map(move |dy| (0..u32::from(width)).map(move |dx| (left + dx, bottom + dy)))
    }

    /// The row-major index of an in-bounds cell.
    fn index_of(&self, x: u32, y: u32) -> usize {
        (y as usize) * (self.width as usize) + (x as usize)
    }

    /// Removes a standing resource node from the map (plan `2026-11-20-resource-footprints`
    /// D-8): its cells get back their prior flags and lose it as their occupant, and it is no
    /// longer placed. The node itself stays in [`Self::resources`].
    ///
    /// # Errors
    /// [`MapError::ResourceFootprint`] with [`ResourceFootprintFailure::NotPlaced`] for a node
    /// that does not stand (or does not exist), and
    /// [`ResourceFootprintFailure::UnderStructure`] while a structure stands on it.
    pub fn remove_resource_footprint(&mut self, node: ResourceNodeId) -> Result<()> {
        let fail = |reason| MapError::ResourceFootprint { node, reason };
        let placed = self
            .resources
            .get(node.0 as usize)
            .and_then(|resource| resource.placed)
            .ok_or(fail(ResourceFootprintFailure::NotPlaced))?;
        let cells = Self::rectangle(
            placed.footprint.top_left.0,
            placed.footprint.top_left.1,
            placed.footprint.width,
            placed.footprint.height,
        );
        if cells.clone().any(|(x, y)| {
            self.cells[self.index_of(x, y)]
                .occupying_structure
                .is_some()
        }) {
            return Err(fail(ResourceFootprintFailure::UnderStructure));
        }
        self.footprints_changed();
        for (flags, (x, y)) in placed.prior_flags.iter().zip(cells) {
            let at = self.index_of(x, y);
            let cell = &mut self.cells[at];
            cell.flags = *flags;
            cell.occupying_resource = None;
        }
        if let Some(resource) = self.resources.get_mut(node.0 as usize) {
            resource.placed = None;
        }
        Ok(())
    }

    /// Places structure `id` exactly over the standing resource node `node` (plan
    /// `2026-11-20-resource-footprints` D-6: an extractor over a geyser). The cells then hold
    /// both occupants: they gain `OCCUPIED_BY_STRUCTURE` and the structure, keep the node, and
    /// the structure's prior flags are the node-occupied ones, so removing the structure leaves
    /// the node standing.
    ///
    /// # Errors
    /// [`MapError::InvalidFootprintShape`] for a shape outside its cells;
    /// [`MapError::NotOverResource`] unless the node stands and `footprint` has exactly its
    /// cells; [`MapError::PlacementBlocked`] with
    /// [`PlacementFailureReason::OccupiedByStructure`] when a structure already stands there.
    pub fn place_structure_over_resource(
        &mut self,
        id: EntityId,
        node: ResourceNodeId,
        footprint: StructureFootprint,
    ) -> Result<()> {
        footprint.validate()?;
        let not_over = MapError::NotOverResource {
            structure: id,
            node,
        };
        let placed = self
            .resources
            .get(node.0 as usize)
            .and_then(|resource| resource.placed)
            .ok_or(not_over.clone())?
            .footprint;
        if (placed.width, placed.height) != (footprint.width, footprint.height) {
            return Err(not_over);
        }
        let (left, bottom) = placed.top_left;
        // As `place_structure`: the shape may not cross a convex bevel's toe (plan
        // `2026-12-02-diagonal-cliff-walkability` Amendment 3, D-6′ item 2).
        if self.outline_crosses_a_toe(&PlacedFootprint::new((left, bottom), footprint)) {
            return Err(MapError::PlacementBlocked {
                cell_x: left,
                cell_y: bottom,
                reason: PlacementFailureReason::DiagonalCliff,
            });
        }
        let cells = Self::rectangle(left, bottom, footprint.width, footprint.height);
        for (x, y) in cells.clone() {
            if let Some(other) = self.cells[self.index_of(x, y)].occupying_structure {
                return Err(MapError::PlacementBlocked {
                    cell_x: left,
                    cell_y: bottom,
                    reason: PlacementFailureReason::OccupiedByStructure(other),
                });
            }
        }
        self.footprints_changed();
        let mut prior_flags =
            Vec::with_capacity(usize::from(footprint.width) * usize::from(footprint.height));
        for (x, y) in cells {
            let at = self.index_of(x, y);
            let cell = &mut self.cells[at];
            prior_flags.push(cell.flags);
            cell.flags.insert(CellFlags::OCCUPIED_BY_STRUCTURE);
            cell.occupying_structure = Some(id);
        }
        self.structures.insert(
            id,
            PlacedStructure {
                id,
                top_left: (left, bottom),
                width: footprint.width,
                height: footprint.height,
                prior_flags,
                shape: footprint.shape,
                ground_open: false,
            },
        );
        Ok(())
    }

    /// Updates ownership of neutral watchtowers from the ground units currently near them.
    ///
    /// `units` lists each eligible unit's owner and world position. A tower belongs to the only
    /// player with a unit inside its capture radius. It becomes neutral when two players contest
    /// it or when it is vacated, so holding a tower's vision requires staying on it.
    pub fn update_watchtower_capture(&mut self, units: &[(PlayerId, SimVec2)]) {
        for tower in &mut self.watchtowers {
            let mut occupying_player = None;
            let mut contested = false;

            for (player, unit_pos) in units {
                if tower.pos.distance_sq(*unit_pos) <= tower.capture_radius * tower.capture_radius {
                    match occupying_player {
                        None => occupying_player = Some(*player),
                        Some(p) if p == *player => {}
                        Some(_) => {
                            contested = true;
                            break;
                        }
                    }
                }
            }

            tower.controlling_player = if contested { None } else { occupying_player };
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a map that cannot be built or a cell outside it is a broken test, stopped loudly"
)]
mod tests {
    use super::{CliffLevel, CliffSpan, GameMap, MapCell, RampDir};
    use sim_types::{SimScalar, SimVec2};

    const WIDTH: u32 = 6;
    const HEIGHT: u32 = 5;

    /// The level stored in cell `(x, y)` of [`checkerboard`]: every two neighbouring cells,
    /// side or diagonal, differ, so a position read in the wrong cell fails.
    fn level_of(x: u32, y: u32) -> CliffLevel {
        CliffLevel(u8::try_from((x + 2 * y) % 4).unwrap_or(0))
    }

    /// The span of a flat cell `(x, y)` of [`checkerboard`]: its one level.
    fn span_of(x: u32, y: u32) -> CliffSpan {
        CliffSpan::single(level_of(x, y))
    }

    /// A `WIDTH` × `HEIGHT` map whose cell `(x, y)` stores [`level_of`]`(x, y)`.
    fn checkerboard() -> GameMap {
        let mut map = GameMap::new(WIDTH, HEIGHT, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a nonzero size");
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                map.cell_mut(x, y)
                    .expect("invariant: inside the map")
                    .cliff_level = level_of(x, y);
            }
        }
        map
    }

    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// Plan `2026-11-23-splash-cliff-levels` P-4, as a span (plan
    /// `2026-11-24-owner-answers-cliff-and-vision` P-1): a position on a flat cell spans the one
    /// level of the cell it lies in, at the cell's centre and anywhere inside it.
    #[test]
    fn a_position_has_the_level_of_its_cell() {
        let map = checkerboard();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                for (fx, fy) in [(0.5, 0.5), (0.0, 0.0), (0.999, 0.001), (0.25, 0.75)] {
                    assert_eq!(
                        map.cliff_span_at(at(f64::from(x) + fx, f64::from(y) + fy)),
                        span_of(x, y),
                        "cell ({x}, {y}) at ({fx}, {fy})"
                    );
                }
            }
        }
    }

    /// P-4: on a cell boundary the floor decides: a coordinate equal to a whole number lies in
    /// the cell that starts there, and one 2⁻³² below it in the cell before.
    #[test]
    fn a_cell_boundary_belongs_to_the_cell_the_floor_gives() {
        let map = checkerboard();
        let below = SimScalar::EPSILON;
        for x in 1..WIDTH {
            let edge = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(2.5));
            assert_eq!(map.cliff_span_at(edge), span_of(x, 2), "x = {x}");
            let before = SimVec2::new(edge.x - below, edge.y);
            assert_eq!(map.cliff_span_at(before), span_of(x - 1, 2), "x = {x}⁻");
        }
        for y in 1..HEIGHT {
            let edge = SimVec2::new(SimScalar::from_num(3.5), SimScalar::from_num(y));
            assert_eq!(map.cliff_span_at(edge), span_of(3, y), "y = {y}");
            let before = SimVec2::new(edge.x, edge.y - below);
            assert_eq!(map.cliff_span_at(before), span_of(3, y - 1), "y = {y}⁻");
        }
    }

    /// P-4: a position off the map takes the level of the nearest border cell, on each of the
    /// four sides and beyond each of the four corners, however far off and from 2⁻³² off.
    #[test]
    fn a_position_off_the_map_takes_the_nearest_border_cell() {
        let map = checkerboard();
        let (w, h) = (f64::from(WIDTH), f64::from(HEIGHT));
        let (last_x, last_y) = (WIDTH - 1, HEIGHT - 1);
        for far in [1e-9, 0.5, 3.0, 1.0e6] {
            // The four sides, beside cell column 2 or row 1.
            assert_eq!(
                map.cliff_span_at(at(-far, 1.5)),
                span_of(0, 1),
                "west {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(w + far, 1.5)),
                span_of(last_x, 1),
                "east {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(2.5, -far)),
                span_of(2, 0),
                "south {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(2.5, h + far)),
                span_of(2, last_y),
                "north {far}"
            );
            // The four corners.
            assert_eq!(
                map.cliff_span_at(at(-far, -far)),
                span_of(0, 0),
                "south-west {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(w + far, -far)),
                span_of(last_x, 0),
                "south-east {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(-far, h + far)),
                span_of(0, last_y),
                "north-west {far}"
            );
            assert_eq!(
                map.cliff_span_at(at(w + far, h + far)),
                span_of(last_x, last_y),
                "north-east {far}"
            );
        }
        // Exactly on the far edges: the coordinate equal to the width or height lies past the
        // last cell, which it takes.
        assert_eq!(
            map.cliff_span_at(at(w, 1.5)),
            span_of(last_x, 1),
            "x = width"
        );
        assert_eq!(
            map.cliff_span_at(at(2.5, h)),
            span_of(2, last_y),
            "y = height"
        );
        let extreme = SimVec2::new(SimScalar::MIN, SimScalar::MAX);
        assert_eq!(
            map.cliff_span_at(extreme),
            span_of(0, last_y),
            "the scalar bounds"
        );
    }

    /// P-4: the span depends on the terrain alone; a structure placed over cells, as any unit
    /// standing there, leaves it unchanged. (What stands there, an air unit for one, is
    /// combat's reading: plan `2026-11-24-owner-answers-cliff-and-vision` D-2.)
    #[test]
    fn the_span_reads_the_terrain_only() {
        let mut map = GameMap::new(8, 8, MapCell::default_ground(CliffLevel(2)))
            .expect("invariant: a nonzero size");
        let before = map.cliff_span_at(at(3.5, 3.5));
        map.place_structure(
            sim_types::EntityId(7),
            (3, 3),
            crate::footprint::StructureFootprint::square(2, 2),
        )
        .expect("invariant: open buildable ground");
        assert_eq!(map.cliff_span_at(at(3.5, 3.5)), before);
        assert_eq!(map.cliff_span_at(at(4.5, 4.5)), before);
        assert_eq!(before, CliffSpan::single(CliffLevel(2)));
    }

    /// Plan `2026-11-24-owner-answers-cliff-and-vision` P-1: a ramp cell spans its stored
    /// (lower) level and the level above it, anywhere in the cell, for every ramp direction,
    /// diagonal legacy ramps included; a ramp stored at the top level spans that level only.
    #[test]
    fn a_ramp_cell_spans_its_landing_and_the_level_above() {
        let dirs = [
            RampDir::North,
            RampDir::South,
            RampDir::East,
            RampDir::West,
            RampDir::NorthEast,
            RampDir::NorthWest,
            RampDir::SouthEast,
            RampDir::SouthWest,
        ];
        for low in 0..=CliffLevel::MAX.0 {
            for dir in dirs {
                let mut map = GameMap::new(WIDTH, HEIGHT, MapCell::default_ground(CliffLevel(low)))
                    .expect("invariant: a nonzero size");
                map.cell_mut(2, 2).expect("invariant: inside the map").ramp = Some(dir);
                let expected = CliffSpan {
                    low: CliffLevel(low),
                    high: CliffLevel((low + 1).min(CliffLevel::MAX.0)),
                };
                for (fx, fy) in [(0.5, 0.5), (0.0, 0.0), (0.999, 0.001)] {
                    assert_eq!(
                        map.cliff_span_at(at(2.0 + fx, 2.0 + fy)),
                        expected,
                        "{dir:?} at level {low}, ({fx}, {fy})"
                    );
                }
                assert_eq!(
                    map.cliff_span_at(at(3.5, 2.5)),
                    CliffSpan::single(CliffLevel(low)),
                    "the flat cell beside it"
                );
            }
        }
    }

    /// Every span with `low <= high` between [`CliffLevel::MIN`] and [`CliffLevel::MAX`].
    fn every_span() -> Vec<CliffSpan> {
        let mut spans = Vec::new();
        for low in CliffLevel::MIN.0..=CliffLevel::MAX.0 {
            for high in low..=CliffLevel::MAX.0 {
                spans.push(CliffSpan {
                    low: CliffLevel(low),
                    high: CliffLevel(high),
                });
            }
        }
        spans
    }

    /// P-1: overlap is reflexive and symmetric; two single levels overlap exactly when they are
    /// equal; [`CliffSpan::ALL`] overlaps every span.
    #[test]
    fn overlap_is_reflexive_symmetric_and_all_overlaps_everything() {
        let spans = every_span();
        for &a in &spans {
            assert!(a.overlaps(a), "{a:?} reflexive");
            assert!(CliffSpan::ALL.overlaps(a), "ALL and {a:?}");
            assert!(a.overlaps(CliffSpan::ALL), "{a:?} and ALL");
            for &b in &spans {
                assert_eq!(a.overlaps(b), b.overlaps(a), "{a:?}, {b:?} symmetric");
                let shared =
                    (a.low.0..=a.high.0).any(|level| (b.low.0..=b.high.0).contains(&level));
                assert_eq!(a.overlaps(b), shared, "{a:?}, {b:?}: a level in common");
            }
        }
        for a in CliffLevel::MIN.0..=CliffLevel::MAX.0 {
            for b in CliffLevel::MIN.0..=CliffLevel::MAX.0 {
                assert_eq!(
                    CliffSpan::single(CliffLevel(a)).overlaps(CliffSpan::single(CliffLevel(b))),
                    a == b,
                    "single {a} and {b}"
                );
            }
        }
        assert_eq!(CliffSpan::ALL.low, CliffLevel::MIN);
        assert_eq!(CliffSpan::ALL.high, CliffLevel::MAX);
    }

    /// P-1: a ramp's span overlaps both its landings and neither the level below its lower
    /// landing nor the level above its upper one; overlap is not transitive, so the two
    /// landings stay apart.
    #[test]
    fn a_ramp_span_overlaps_both_landings_and_no_third_level() {
        let ramp = CliffSpan {
            low: CliffLevel(1),
            high: CliffLevel(2),
        };
        let level = |l| CliffSpan::single(CliffLevel(l));
        assert!(ramp.overlaps(level(1)), "the lower landing");
        assert!(ramp.overlaps(level(2)), "the upper landing");
        assert!(!ramp.overlaps(level(0)), "below the lower landing");
        assert!(!ramp.overlaps(level(3)), "above the upper landing");
        assert!(!level(1).overlaps(level(2)), "the landings stay apart");
    }
}
