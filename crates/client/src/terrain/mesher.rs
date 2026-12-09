//! Pure CPU terrain mesher implementing dual-grid marching squares cliffs,
//! ramp quads with sim-matching heights, canonical wall profile rows with
//! deterministic jitter, and vertex ambient occlusion.
//!
//! # Architectural Responsibilities
//! - **Dual-Grid Marching Squares:** Evaluates cell centers as dual vertices and edge
//!   midpoints as contour crossings, producing exact cell-aligned cliff lines with 45° cuts at
//!   convex corners and square, mitred corners at concave ones, and straight chamfers along 45°
//!   staircases (see **Diagonals**).
//! - **Watertight Chunk Boundaries:** Boundary edges depend strictly on local cell corner
//!   levels, guaranteeing bit-identical vertex positions and normals on shared chunk seams.
//! - **Simulation Height Matching:** Ramp quads sample authoritative heights directly from
//!   `RampProfile::height_at`, ensuring the visual terrain surface equals the simulation altitude.
//! - **Zero Per-Frame Heap Allocations:** Steady-state mesh updates reuse [`MesherScratch`]
//!   and update `Mesh` vertex buffers in-place.
//!
//! # Ramp Invariants
//! A ramp cell spans a whole cliff level, so the dual grid cannot draw it; the ramp pass owns it
//! (plan `docs/plans/2026-11-09-ramp-geometry.md`, tested by `tests/ramp_geometry_tests.rs`):
//! - **R1 (footprint):** the surface over a ramp cell's footprint is its ramp quad alone; the
//!   dual grid emits no floor inside it and no wall inside it or on its edges.
//! - **R2 (edges):** the ramp cell closes every height step on its edges, one half-edge at a
//!   time: a side wall where its edge is higher than the surface beside it, a flank wall where
//!   that surface is higher, and between two ramps one wall, from the higher of the two.
//! - **R3 (agreement):** the surface beside a half-edge is [`dual_floor_level_beside`], built on
//!   the same corner classification as the dual grid, so both passes agree by construction.
//! - **R4 (classification):** [`dual_corner_levels`] classifies a ramp corner from its non-ramp
//!   neighbours, never from its height, so no marching contour enters a ramp quadrant.
//! - **R5 (clipping):** a dual cell with a ramp corner clips its floors to its non-ramp
//!   quadrants without allocating; a dual cell without one is emitted unchanged.
//! - **R6 (walls and rims):** a straight contour is split at the dual cell's centre and its half
//!   on a ramp edge dropped; a contour midpoint on a ramp edge gets no rim, foot, jitter or
//!   setback (W1's setback is 0 there).
//!
//! # Walkable Columns (W1)
//! The simulation's boundary between two plateaus is the cell edge, and both sides are walkable
//! (plan `docs/plans/2026-11-30-terrain-and-air-indicators.md`, tested by
//! `tests/cliff_boundary_tests.rs` and `tests/cliff_contact_gpu_tests.rs`):
//! - **W1:** inside the footprint of a walkable cell (a non-abyss plateau or a ramp), no terrain
//!   triangle rises above the cell's simulation surface, except a ramp's guard rail within
//!   [`RAIL_WIDTH`] of its side edge and [`RAIL_HEIGHT`] above the surface. Rims and convex 45°
//!   cuts remove solid below a plateau's floor and are allowed.
//! - **Corners:** a concave corner of a plateau (a dual cell whose one corner is below a threshold
//!   its two edge neighbours reach) runs its contour through the dual cell's centre, the cells'
//!   shared corner, so the low cell keeps its whole quadrant; the centre's wall profile is mitred,
//!   each row's offset applied along both edges' directions. Saddles resolve low-connected: two
//!   convex cuts, each in its own high cell. Convex corners keep the 45° cut, which removes solid
//!   from the high cell only (plan D-3, owner question Q0136). A concave corner whose low cell is
//!   void, in a dual cell without a ramp corner, keeps the 45° cut through its two edge midpoints
//!   instead: no walkable cell lies beside it, so the abyss canyons stay straight (plan
//!   `docs/plans/2026-12-01-straight-diagonal-cliffs.md` D-6). Along a 45° staircase whose low
//!   side is ground, a convex corner backed by plateau is cut along its cell's anti-diagonal
//!   instead (the full cut of **Diagonals**), and the concave corners on that line join the
//!   chamfer; an isolated concave corner stays square, and rectangle corners, ridges one or two
//!   cells wide and corners within a cell of a ramp keep the 45° half cut.
//! - **Setback:** on an edge whose low corner is ground, every wall profile is moved the cliff
//!   shape's ground setback ([`CliffShape`], at most [`FOOT_WIDTH`]) into the high cell and its
//!   toe is the edge midpoint itself, so the foot ends on the edge and the jitter (at most the
//!   setback) stays behind it. The setback follows the smallest ground body of the unit catalog,
//!   so every body the simulation admits beside a brink stands on the rim or the plateau (plan
//!   `docs/plans/2026-12-01-straight-diagonal-cliffs.md` Amendment 4, D-A1; B-299). The high
//!   floor polygon stops at the top row of its run's wall. The setback depends only on the
//!   shape, the edge's two corner levels and its ramp flag, which both dual cells sharing the
//!   edge compute alike, so chunk seams and stacked runs stay watertight. An edge whose low side
//!   is void (the abyss or the map's border) is set back by the jitter only, so no wall row of
//!   any edge lies on its low side.
//!
//! # Runs and Columns (plan `docs/plans/2026-12-01-straight-diagonal-cliffs.md` Amendment 4)
//! - **D-A2:** an edge's wall is one profile, the whole edge's (rim at its high corner's level,
//!   foot at its low corner's), and a dual cell's threshold run draws the rows of that profile
//!   within its heights. Every level height inside the edge is a canonical row, so a run that
//!   stops below the edge's top ends on that row and a run that starts above its bottom starts on
//!   one, and the two dual cells that share an edge put the same vertices on its column whatever
//!   their run splits. The high floor meets the wall at its run's top row, bit for bit.
//! - **D-A3:** a straight contour whose two ends differ in rim (one high corner at the run's top,
//!   the other above it) is drawn as two strips meeting at a junction column at the dual cell's
//!   centre, with the rimmed end's levels, so the rimmed half is a plain straight wall inside its
//!   own cell; the high floor becomes a 5-gon through the junction's rim top.
//!
//! # Diagonals
//! A 45° staircase cliff whose low side is ground draws as one straight chamfer whose foot runs
//! through the low cells' corners, wholly on the high side (plan
//! `docs/plans/2026-12-01-straight-diagonal-cliffs.md`, owner question Q0136, answer (c); tested
//! by `tests/diagonal_cliff_tests.rs`; module `diagonal`):
//! - **The predicate ([`full_cut`], D-1)** is `sim_map::diagonal`'s, the one rule the simulation
//!   reads too (plan `docs/plans/2026-12-02-diagonal-cliff-walkability.md` D-1). It reads the 3x3
//!   block of cells around a cell `X`: `X` is convex at its corner `C`, the three cells behind the
//!   opposite corner `O` are high, at least one of `C`'s neighbouring corners is a concave corner
//!   with ground below, and no cell of the block is a ramp. A cell has at most one cut, over a run
//!   of thresholds.
//! - **The 4x4 block:** a dual cell without a ramp corner reads the 4x4 block of cells around it
//!   once and learns its corner cells' cuts. It is a cut's `C` (the cut cell's bit is cleared), an
//!   end `P` of its foot (the chamfer runs through the dual cell's centre to a mitred junction), or
//!   its `O` (the floor stops at the rim top, and the wall between the two rim-top crossings of
//!   the dual edges is emitted there, once). Its threshold runs group by the effective case: the
//!   marching case together with the cuts that hold (D-5).
//! - **Shared functions:** the cut cell's centre column, the rim-top crossings of the dual edges
//!   and their columns, the columns' toes and the rim-top anchors are pure functions of the cut,
//!   so chunk seams and stacked runs stay watertight, and every floor vertex on a rim-top line or
//!   a foot is a wall vertex bit for bit. [`chamfer_mitre`] serves every junction: the square
//!   nook, the straight chamfer, a chamfer meeting an axis wall, and two chamfers at a 90° apex.
//!
//! # Coordinate Conventions
//! - Simulation X maps to Bevy X.
//! - Simulation Y maps to Bevy Z.
//! - Simulation altitude maps to Bevy Y.

mod diagonal;

pub use diagonal::full_cut;
use diagonal::{DualCuts, RunKey};

use bevy::prelude::*;
use bevy::render::mesh::{MeshVertexAttribute, VertexAttributeValues};
use bevy::render::render_resource::VertexFormat;
use sim_map::grid::{GameMap, RampDir, RampProfile, TerrainKind, CLIFF_LEVEL_HEIGHT};
use sim_types::SimScalar;

/// Secondary UV channel attribute storing baked ambient occlusion and emissive mask:
/// `[ao, emissive_mask]`.
///
/// We use `ATTRIBUTE_UV_1` rather than vertex colors (`ATTRIBUTE_COLOR`) because Bevy's
/// `pbr_fragment.wgsl` unconditionally multiplies `base_color` by vertex color under `VERTEX_COLORS`.
pub const ATTRIBUTE_UV_1: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_Uv1", 3, VertexFormat::Float32x2);

/// Number of dual cells per chunk dimension (16x16 dual cells per chunk).
pub const CHUNK_DUAL_CELLS: u32 = 16;

/// Horizontal inward bevel width at cliff rim tops in world units.
pub const RIM_WIDTH: f32 = 0.15;

/// Vertical drop from cliff plateau height to rim bottom in world units.
pub const RIM_DROP: f32 = 0.20;

/// Horizontal spread of the foot at a cliff base, world units. It is also the setback of every
/// wall profile on an edge whose low side is ground: the profile is moved this far into the high
/// cell, so the foot's toe lies on the edge (invariant W1, plan
/// `docs/plans/2026-11-30-terrain-and-air-indicators.md` D-1).
pub const FOOT_WIDTH: f32 = 0.22;

/// Vertical rise from lower plateau height to foot top in world units.
pub const FOOT_RISE: f32 = 0.28;

/// Vertical spacing between canonical wall profile rows in world units.
pub const WALL_ROW_SPACING: f32 = 0.75;

/// World altitude of abyss chasm wall bottoms.
pub const ABYSS_WALL_BOTTOM_Y: f32 = -6.0;

/// Horizontal displacement amplitude for canonical wall row pseudo-random jitter, world units. At
/// most [`FOOT_WIDTH`], so a jittered row of a set-back profile stays behind its edge (W1).
pub const WALL_JITTER_AMPLITUDE: f32 = 0.06;

/// How far below the nook's limit the ground setback is kept, world units (plan
/// `2026-12-01-straight-diagonal-cliffs` Amendment 4, D-A1). A body of radius `r` whose centre
/// is `r` from a square concave corner stands exactly on the rim bottom of the corner's mitred
/// profile when the setback is `r/√2`, where `f32` mesh rounding and the simulation's fixed-point
/// admission may decide either way; the margin keeps that centre on the rim chamfer, within the
/// brink limit. Measured in that plan's Amendment 4 WP2 (evidence file): T-K′'s brink samples
/// for radius 0.125 hold at every margin swept from 0 to `1/256` (worst drop 0.1998 at 0), so
/// the margin only guards rounding: two of the simulation's fixed-point steps (`2⁻¹²`), small
/// enough that every radius of at least 0.3125 keeps the terrain plan's [`FOOT_WIDTH`].
pub const SETBACK_MARGIN: f32 = 1.0 / 2048.0;

/// The cliff shape the mesher draws for a catalog's bodies (plan
/// `2026-12-01-straight-diagonal-cliffs` Amendment 4, D-A1; B-299): the ground setback (how far
/// every wall profile on an edge whose low side is ground stands behind its edge, the foot's
/// spread) and the jitter amplitude of its canonical rows, both in world units.
///
/// A body of terrain radius `r` that the simulation admits at a square concave corner can stand
/// `r` from the corner, where the nook's mitre puts the rim bottom `√2·s` away; it stands on the
/// rim or the plateau, within the brink limit, only if `s <= r/√2`. The shape is derived from the
/// smallest ground radius of the catalog ([`Self::for_units`]), so a smaller body needs no code
/// change; [`FOOT_WIDTH`] and [`WALL_JITTER_AMPLITUDE`] are the largest values, the terrain
/// plan's look.
///
/// # Invariants
/// - `0 <= jitter <= ground_setback <= FOOT_WIDTH`, so every jittered row stays behind its edge
///   (W1).
/// - The void setback is the jitter, as before: no row of any edge lies on a void edge's low
///   side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CliffShape {
    ground_setback: f32,
    jitter: f32,
}

impl Default for CliffShape {
    fn default() -> Self {
        Self::WIDEST
    }
}

impl CliffShape {
    /// The terrain plan's shape, for bodies of radius at least `√2·(FOOT_WIDTH +
    /// SETBACK_MARGIN)`: setback [`FOOT_WIDTH`], jitter [`WALL_JITTER_AMPLITUDE`].
    pub const WIDEST: Self = Self {
        ground_setback: FOOT_WIDTH,
        jitter: WALL_JITTER_AMPLITUDE,
    };

    /// The shape for ground bodies whose smallest terrain radius is `r_min` world units:
    /// `ground_setback = min(FOOT_WIDTH, r_min/√2 − SETBACK_MARGIN)` (at least 0) and
    /// `jitter = min(WALL_JITTER_AMPLITUDE, ground_setback)`. A non-finite or non-positive
    /// radius gives setback 0.
    #[must_use]
    pub fn for_bodies(r_min: f32) -> Self {
        let limit = r_min * std::f32::consts::FRAC_1_SQRT_2 - SETBACK_MARGIN;
        let ground_setback = if limit.is_finite() {
            limit.clamp(0.0, FOOT_WIDTH)
        } else {
            0.0
        };
        Self {
            ground_setback,
            jitter: WALL_JITTER_AMPLITUDE.min(ground_setback),
        }
    }

    /// The shape for every ground body of `catalog` (charter §3.3: read by property, never by
    /// name): the smallest terrain radius over the archetypes that are not air movers and are
    /// drawn as unit spheres (structures' domes are not bodies that walk to a brink). A catalog
    /// without such an archetype gets [`Self::WIDEST`]. Owner question Q0183, default (a): the
    /// whole catalog decides, so every match draws one look.
    #[must_use]
    pub fn for_units(catalog: &sim_core::catalog::UnitCatalog) -> Self {
        catalog
            .archetypes()
            .filter(|archetype| {
                archetype.default_locomotion().mover_type != sim_types::MoverType::Air
                    && matches!(archetype.shape, sim_types::ShapeKind::UnitSphere)
            })
            .map(|archetype| archetype.default_locomotion().terrain_radius.to_f32())
            .reduce(f32::min)
            .map_or(Self::WIDEST, Self::for_bodies)
    }

    /// The setback on an edge whose low side is ground, world units.
    #[must_use]
    pub fn ground_setback(&self) -> f32 {
        self.ground_setback
    }

    /// The canonical rows' jitter amplitude, world units; also the void setback.
    #[must_use]
    pub fn jitter(&self) -> f32 {
        self.jitter
    }

    /// The setback of a wall profile, world units: the ground setback on an edge whose low
    /// corner (level `level_b`) is ground, the jitter where it is void, and 0 on a ramp's edge
    /// (`suppressed`, rule R6), whose rows carry no jitter.
    ///
    /// A void edge is set back by the jitter so that no wall row of any edge lies on its low
    /// side: a straight contour whose two low corners differ (one void, one ground) runs one
    /// wall strip between a void-side profile and a ground-side one, and a void-side row
    /// jittered onto the low side would carry the strip into the ground cell's quadrant.
    #[must_use]
    pub fn setback(&self, level_b: i32, suppressed: bool) -> f32 {
        if suppressed {
            0.0
        } else if level_b >= 0 {
            self.ground_setback
        } else {
            self.jitter
        }
    }
}

/// Vertical height of ramp guard rails in world units.
pub const RAIL_HEIGHT: f32 = 0.30;

/// Horizontal width of ramp guard rails in world units.
pub const RAIL_WIDTH: f32 = 0.08;

/// Search radius in simulation cells for floor vertex ambient occlusion gathering.
pub const AO_RADIUS_CELLS: f32 = 1.5;

/// Maximum darkening strength applied by ambient occlusion.
pub const AO_STRENGTH: f32 = 0.45;

/// Ambient occlusion value applied at cliff wall feet.
pub const WALL_FOOT_AO: f32 = 0.55;

/// Maximum number of dirty terrain chunk meshes rebuilt per frame.
pub const MAX_CHUNK_REBUILDS_PER_FRAME: usize = 8;

/// Statistics gathered during chunk mesh generation for validation and test assertions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MeshStats {
    /// Number of floor vertices generated.
    pub floor_vertices: usize,
    /// Number of floor indices generated.
    pub floor_indices: usize,
    /// Number of wall segments generated.
    pub wall_segments: usize,
    /// Number of wall vertices generated.
    pub wall_vertices: usize,
    /// Number of wall indices generated.
    pub wall_indices: usize,
    /// Number of ramp surface vertices generated.
    pub ramp_vertices: usize,
    /// Number of guard rail vertices generated.
    pub rail_vertices: usize,
}

/// Reusable CPU buffer scratchpad for building terrain chunk meshes without allocations.
#[derive(Debug, Default, Clone, Resource)]
pub struct MesherScratch {
    /// World positions `[x, y, z]`.
    pub positions: Vec<[f32; 3]>,
    /// Vertex normals `[nx, ny, nz]`.
    pub normals: Vec<[f32; 3]>,
    /// Primary UV coordinates `[u, v]` (world xz).
    pub uv0: Vec<[f32; 2]>,
    /// Secondary UV channel `[ao, emissive_mask]`.
    pub uv1: Vec<[f32; 2]>,
    /// Triangle index buffer.
    pub indices: Vec<u32>,
}

impl MesherScratch {
    /// Clears all internal vertex and index buffers while retaining allocated capacity.
    pub fn clear(&mut self) {
        self.positions.clear();
        self.normals.clear();
        self.uv0.clear();
        self.uv1.clear();
        self.indices.clear();
    }
}

/// Surface classification of a cell for terrain mesh generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfaceClass {
    /// Unpathable bottomless abyss or out-of-bounds void (numeric level -1).
    Void,
    /// Contiguous sloped ramp cell with its simulation profile.
    Ramp(RampProfile),
    /// Flat plateau cell at a discrete cliff level (0..=3).
    Plateau(i32),
}

impl SurfaceClass {}

/// Evaluates the surface classification of simulation cell `(cx, cy)`.
#[must_use]
pub fn surface_class(map: &GameMap, cx: i32, cy: i32) -> SurfaceClass {
    let Ok(ux) = u32::try_from(cx) else {
        return SurfaceClass::Void;
    };
    let Ok(uy) = u32::try_from(cy) else {
        return SurfaceClass::Void;
    };
    let Ok(cell) = map.cell(ux, uy) else {
        return SurfaceClass::Void;
    };
    if cell.terrain_kind == TerrainKind::Abyss {
        return SurfaceClass::Void;
    }
    if let Some(profile) = map.ramp_profile(ux, uy) {
        return SurfaceClass::Ramp(profile);
    }
    SurfaceClass::Plateau(i32::from(cell.cliff_level.0))
}

/// Marching levels of the four corner cells of dual cell `(di, dj)`, in corner order
/// bottom-left, bottom-right, top-right, top-left, and the corners that are ramp cells as a mask
/// in the marching-case bit order (bottom-left = 1, bottom-right = 2, top-right = 4,
/// top-left = 8).
///
/// A plateau corner has its cliff level and a void corner (abyss or off the map) has level -1.
/// A ramp corner spans a whole cliff level, so no level of its own is right; it takes its level
/// from its non-ramp neighbours in the dual cell (rule R4 of the module documentation): the
/// lowest of its non-ramp edge-adjacent corners, else its diagonal corner when that is not a
/// ramp, else -1 (a dual cell of four ramp corners emits nothing). At every threshold a ramp
/// corner so classifies like one of its edge-adjacent corners, and no marching contour crosses
/// the inside of a ramp quadrant.
#[must_use]
pub fn dual_corner_levels(map: &GameMap, di: u32, dj: u32) -> ([i32; 4], u8) {
    let cells = dual_corner_cells(di, dj);
    let mut base = [-1; 4];
    let mut ramp_mask = 0_u8;
    for (k, &(cx, cy)) in cells.iter().enumerate() {
        match surface_class(map, cx, cy) {
            SurfaceClass::Void => {}
            SurfaceClass::Plateau(level) => base[k] = level,
            SurfaceClass::Ramp(_) => ramp_mask |= 1 << k,
        }
    }
    let is_ramp = |k: usize| ramp_mask & (1 << k) != 0;
    let mut levels = base;
    for (k, level) in levels.iter_mut().enumerate() {
        if !is_ramp(k) {
            continue;
        }
        let lowest_adjacent = [(k + 1) % 4, (k + 3) % 4]
            .into_iter()
            .filter(|&a| !is_ramp(a))
            .map(|a| base[a])
            .min();
        let diagonal = (k + 2) % 4;
        *level = match lowest_adjacent {
            Some(adjacent) => adjacent,
            None if !is_ramp(diagonal) => base[diagonal],
            None => -1,
        };
    }
    (levels, ramp_mask)
}

/// Marching level of the floor that the dual grid draws in corner `corner` (0..4, bottom-left,
/// bottom-right, top-right, top-left) of dual cell `(di, dj)` next to the dual cell's centre:
/// the corner's level, capped by the higher of its two edge-adjacent corners' levels (rule R3).
///
/// Marching squares cut a corner's quadrant only where the corner is a lone high corner, above
/// both edge-adjacent corners; the part of the quadrant at the dual cell's centre then belongs
/// to the region of the higher of them. A lone low corner keeps its whole quadrant (a concave
/// corner's square nook), and so does a saddle's low corner. The ramp pass compares a ramp cell's
/// edges with this level, so the dual grid and the ramp pass agree on every height step by
/// construction. Level -1 is the void.
#[must_use]
pub fn dual_floor_level_beside(map: &GameMap, di: u32, dj: u32, corner: usize) -> i32 {
    let (levels, _) = dual_corner_levels(map, di, dj);
    let neighbours = levels[(corner + 1) % 4].max(levels[(corner + 3) % 4]);
    levels[corner % 4].min(neighbours)
}

/// The mitre of a wall junction whose two walls have the unit low-side normals `n1` and `n2`
/// (world XZ, `n1·n2 > -1`): the vector a profile row's signed offset is taken along, so that a
/// row at offset `k` lies exactly `-k` behind both walls' lines (plan
/// `2026-12-01-straight-diagonal-cliffs` D-3):
///
/// `m(n₁, n₂) = (n₁ + n₂) / (1 + n₁·n₂)`, so `m·n₁ = m·n₂ = 1`.
///
/// It is `n` itself for a straight chamfer (`n₁ = n₂`, returned unchanged, bit for bit), the sum
/// `d₁ + d₂` bit for bit for a square nook of two perpendicular axis normals (`n₁·n₂ = 0`
/// exactly), and `(n_axis + n)/(1 + 1/√2)` where a chamfer meets an axis wall.
#[must_use]
pub fn chamfer_mitre(n1: Vec2, n2: Vec2) -> Vec2 {
    if n1 == n2 {
        n1
    } else {
        (n1 + n2) / (1.0 + n1.dot(n2))
    }
}

/// Cells `(x, y)` at the corners of dual cell `(di, dj)`, in corner order bottom-left,
/// bottom-right, top-right, top-left. Dual cell `(di, dj)` is centred on the shared corner
/// `(di, dj)` of these four cells.
fn dual_corner_cells(di: u32, dj: u32) -> [(i32, i32); 4] {
    let di_i = i32::try_from(di).unwrap_or(0);
    let dj_i = i32::try_from(dj).unwrap_or(0);
    [
        (di_i - 1, dj_i - 1),
        (di_i, dj_i - 1),
        (di_i, dj_i),
        (di_i - 1, dj_i),
    ]
}

/// Returns the world altitude `H(level)` for a given discrete cliff level.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn cliff_level_height(level: i32) -> f32 {
    if level < 0 {
        ABYSS_WALL_BOTTOM_Y
    } else {
        level as f32 * CLIFF_LEVEL_HEIGHT as f32
    }
}

/// Integer hash function based on Jarzynski & Olano 2020 (`pcg2d`).
#[must_use]
pub fn pcg2d(v: (u32, u32)) -> (u32, u32) {
    let mut qx = v.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut qy = v.1.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    qx = qx.wrapping_add(qy.wrapping_mul(1_664_525));
    qy = qy.wrapping_add(qx.wrapping_mul(1_664_525));
    qx ^= qx >> 16;
    qy ^= qy >> 16;
    qx = qx.wrapping_add(qy.wrapping_mul(1_664_525));
    qy = qy.wrapping_add(qx.wrapping_mul(1_664_525));
    (qx ^ (qx >> 16), qy ^ (qy >> 16))
}

/// Computes a pseudo-random floating point value in `[0.0, 1.0]` for 3D integer coordinates.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn hash_i32_3(qx: i32, qz: i32, qy: i32) -> f32 {
    let (h1, _) = pcg2d((qx as u32, qz as u32));
    let (h2, _) = pcg2d((h1, qy as u32));
    h2 as f32 / 4_294_967_295.0
}

/// Edge midpoint crossings on a dual cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeMidpoint {
    /// Bottom edge midpoint between BL and BR: `(0.0, -0.5)`.
    Bottom,
    /// Right edge midpoint between BR and TR: `(+0.5, 0.0)`.
    Right,
    /// Top edge midpoint between TL and TR: `(0.0, +0.5)`.
    Top,
    /// Left edge midpoint between BL and TL: `(-0.5, 0.0)`.
    Left,
}

/// Dual cell corner identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualCorner {
    /// Bottom-Left corner: `[-0.5, -0.5]`.
    BottomLeft,
    /// Bottom-Right corner: `[+0.5, -0.5]`.
    BottomRight,
    /// Top-Right corner: `[+0.5, +0.5]`.
    TopRight,
    /// Top-Left corner: `[-0.5, +0.5]`.
    TopLeft,
}

/// Vertex reference in a dual cell marching squares region polygon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DualVertexRef {
    /// Dual cell corner vertex (never receives rim inset).
    Corner(DualCorner),
    /// Dual cell edge midpoint crossing (contour vertex; receives rim inset if rim present).
    Midpoint(EdgeMidpoint),
    /// The dual cell's centre, the shared corner of its four cells: the inner vertex of a
    /// concave corner's square nook (receives the mitred inset of the corner's wall).
    Centre,
}

/// Directed contour wall segment between two edge midpoints on a dual cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContourSegment {
    /// Starting edge midpoint crossing.
    pub start: EdgeMidpoint,
    /// Ending edge midpoint crossing.
    pub end: EdgeMidpoint,
    /// Whether the contour bends at the dual cell's centre: the two walls of a concave corner's
    /// square nook, meeting at a mitred corner.
    pub through_centre: bool,
}

/// Marching squares case definition: the region of the corners at or above the threshold and
/// the region of the others, each as convex parts, and the directed contour wall segments.
#[derive(Debug, Clone, Copy)]
pub struct MarchingCase {
    /// The high region (corners set in the case index) as polygons, vertices in CCW order seen
    /// from +Y: convex, except a concave corner's L, which is star-shaped from its first vertex.
    /// A saddle's high region is two parts.
    pub regions: &'static [&'static [DualVertexRef]],
    /// The low region (corners clear in the case index), as convex polygons, CCW seen from +Y.
    /// It is the high region's complement: a lone low corner keeps its whole quadrant, and a
    /// saddle's two low corners are joined.
    pub low_regions: &'static [&'static [DualVertexRef]],
    /// Directed contour segments producing cliff wall quad strips.
    pub segments: &'static [ContourSegment],
}

// 16-entry lookup table for marching squares on cell centers with edge-midpoint crossings.
// Corner bit flags: BL = 1, BR = 2, TR = 4, TL = 8.
// Region polygons are oriented CCW seen from +Y and convex, except a concave corner's L, which is
// star-shaped from its first vertex. A lone high corner (1, 2, 4, 8) is cut at 45° through its two
// edge midpoints: the cut removes solid from the high cell only. A lone low corner (7, 11, 13, 14)
// keeps its whole quadrant: the contour bends at the centre, and the high region is the L of the
// other three quadrants, listed from the corner diagonal to the nook, which sees the whole L (the
// mitre moves the centre towards it), so the floor's triangle fan from that corner covers the L
// with every vertex once and chunk seams meet vertex for vertex; a void lone low corner draws
// `VOID_NOOK_CASES` instead. A dual cell that a full cut touches overrides an entry (module
// documentation, Diagonals): at the cut's corner C the cut cell's bit is cleared, and at an end P
// of its foot the cut's edge midpoint is replaced by the chamfer through the centre (any of the
// cases 3, 6, 7, 9, 11, 12, 13, 14). Saddles 5 and 10 resolve low-connected: two
// lone-high cuts, so the drawn plateaus meet only at the centre, as the simulation's cells do
// (plan `2026-11-30-terrain-and-air-indicators` D-3).
const MARCHING_CASES: [MarchingCase; 16] = {
    use DualCorner::{BottomLeft as BL, BottomRight as BR, TopLeft as TL, TopRight as TR};
    use DualVertexRef::{Centre as C, Corner, Midpoint};
    use EdgeMidpoint::{Bottom, Left, Right, Top};
    const B: DualVertexRef = Midpoint(Bottom);
    const R: DualVertexRef = Midpoint(Right);
    const T: DualVertexRef = Midpoint(Top);
    const L: DualVertexRef = Midpoint(Left);
    const CBL: DualVertexRef = Corner(BL);
    const CBR: DualVertexRef = Corner(BR);
    const CTR: DualVertexRef = Corner(TR);
    const CTL: DualVertexRef = Corner(TL);
    const fn seg(start: EdgeMidpoint, end: EdgeMidpoint) -> ContourSegment {
        ContourSegment {
            start,
            end,
            through_centre: false,
        }
    }
    const fn nook(start: EdgeMidpoint, end: EdgeMidpoint) -> ContourSegment {
        ContourSegment {
            start,
            end,
            through_centre: true,
        }
    }
    // Convex regions shared by several cases.
    const QUAD: &[DualVertexRef] = &[CBL, CBR, CTR, CTL];
    const CUT_BL: &[DualVertexRef] = &[CBL, B, L];
    const CUT_BR: &[DualVertexRef] = &[CBR, R, B];
    const CUT_TR: &[DualVertexRef] = &[CTR, T, R];
    const CUT_TL: &[DualVertexRef] = &[CTL, L, T];
    // The complement of a 45° cut: the other three corners and the cut line.
    const NOT_BL: &[DualVertexRef] = &[L, B, CBR, CTR, CTL];
    const NOT_BR: &[DualVertexRef] = &[CBL, B, R, CTR, CTL];
    const NOT_TR: &[DualVertexRef] = &[CBL, CBR, R, T, CTL];
    const NOT_TL: &[DualVertexRef] = &[CBL, CBR, CTR, T, L];
    // Half quads.
    const BOTTOM: &[DualVertexRef] = &[CBL, CBR, R, L];
    const TOP: &[DualVertexRef] = &[L, R, CTR, CTL];
    const LEFT: &[DualVertexRef] = &[CBL, B, T, CTL];
    const RIGHT: &[DualVertexRef] = &[CBR, CTR, T, B];
    // Joined saddle regions: the two corners named and the centre between them.
    const JOIN_BR_TL: &[DualVertexRef] = &[CBR, R, T, CTL, L, B];
    const JOIN_BL_TR: &[DualVertexRef] = &[CBL, B, R, CTR, T, L];
    [
        // Case 0: none high.
        MarchingCase {
            regions: &[],
            low_regions: &[QUAD],
            segments: &[],
        },
        // Case 1: BL high (convex corner).
        MarchingCase {
            regions: &[CUT_BL],
            low_regions: &[NOT_BL],
            segments: &[seg(Bottom, Left)],
        },
        // Case 2: BR high (convex corner).
        MarchingCase {
            regions: &[CUT_BR],
            low_regions: &[NOT_BR],
            segments: &[seg(Right, Bottom)],
        },
        // Case 3: BL and BR high (horizontal half quad).
        MarchingCase {
            regions: &[BOTTOM],
            low_regions: &[TOP],
            segments: &[seg(Right, Left)],
        },
        // Case 4: TR high (convex corner).
        MarchingCase {
            regions: &[CUT_TR],
            low_regions: &[NOT_TR],
            segments: &[seg(Top, Right)],
        },
        // Case 5: BL and TR high (saddle, low-connected: two convex corners).
        MarchingCase {
            regions: &[CUT_BL, CUT_TR],
            low_regions: &[JOIN_BR_TL],
            segments: &[seg(Bottom, Left), seg(Top, Right)],
        },
        // Case 6: BR and TR high (vertical half quad).
        MarchingCase {
            regions: &[RIGHT],
            low_regions: &[LEFT],
            segments: &[seg(Top, Bottom)],
        },
        // Case 7: BL, BR, TR high (concave corner, TL low).
        MarchingCase {
            regions: &[&[CBR, CTR, T, C, L, CBL]],
            low_regions: &[&[CTL, L, C, T]],
            segments: &[nook(Top, Left)],
        },
        // Case 8: TL high (convex corner).
        MarchingCase {
            regions: &[CUT_TL],
            low_regions: &[NOT_TL],
            segments: &[seg(Left, Top)],
        },
        // Case 9: BL and TL high (vertical half quad).
        MarchingCase {
            regions: &[LEFT],
            low_regions: &[RIGHT],
            segments: &[seg(Bottom, Top)],
        },
        // Case 10: BR and TL high (saddle, low-connected: two convex corners).
        MarchingCase {
            regions: &[CUT_BR, CUT_TL],
            low_regions: &[JOIN_BL_TR],
            segments: &[seg(Right, Bottom), seg(Left, Top)],
        },
        // Case 11: BL, BR, TL high (concave corner, TR low).
        MarchingCase {
            regions: &[&[CBL, CBR, R, C, T, CTL]],
            low_regions: &[&[CTR, T, C, R]],
            segments: &[nook(Right, Top)],
        },
        // Case 12: TR and TL high (horizontal half quad).
        MarchingCase {
            regions: &[TOP],
            low_regions: &[BOTTOM],
            segments: &[seg(Left, Right)],
        },
        // Case 13: BL, TR, TL high (concave corner, BR low).
        MarchingCase {
            regions: &[&[CTL, CBL, B, C, R, CTR]],
            low_regions: &[&[CBR, R, C, B]],
            segments: &[nook(Bottom, Right)],
        },
        // Case 14: BR, TR, TL high (concave corner, BL low).
        MarchingCase {
            regions: &[&[CTR, CTL, L, C, B, CBR]],
            low_regions: &[&[CBL, B, C, L]],
            segments: &[nook(Left, Bottom)],
        },
        // Case 15: all high (full quad).
        MarchingCase {
            regions: &[QUAD],
            low_regions: &[],
            segments: &[],
        },
    ]
};

// The lone-low cases whose lone low corner is void, in a dual cell with no ramp corner and no full
// cut through its centre (plan `2026-12-01-straight-diagonal-cliffs` D-6): the 45° cut through the
// two edge midpoints of the low corner, as plan 21b drew every concave corner. The nook it gives
// to the high side lies in the void cell, which no unit walks (W1 constrains walkable cells only),
// so the abyss canyons keep their straight look. Indexed by the lone low corner (bottom-left,
// bottom-right, top-right, top-left): cases 14, 13, 11 and 7. The regions are convex, CCW seen
// from +Y; each segment runs in the direction of the square nook it replaces.
const VOID_NOOK_CASES: [MarchingCase; 4] = {
    use DualCorner::{BottomLeft as BL, BottomRight as BR, TopLeft as TL, TopRight as TR};
    use DualVertexRef::{Corner, Midpoint};
    use EdgeMidpoint::{Bottom, Left, Right, Top};
    const B: DualVertexRef = Midpoint(Bottom);
    const R: DualVertexRef = Midpoint(Right);
    const T: DualVertexRef = Midpoint(Top);
    const L: DualVertexRef = Midpoint(Left);
    const CBL: DualVertexRef = Corner(BL);
    const CBR: DualVertexRef = Corner(BR);
    const CTR: DualVertexRef = Corner(TR);
    const CTL: DualVertexRef = Corner(TL);
    const fn seg(start: EdgeMidpoint, end: EdgeMidpoint) -> ContourSegment {
        ContourSegment {
            start,
            end,
            through_centre: false,
        }
    }
    [
        // Case 14: BR, TR, TL high, BL void.
        MarchingCase {
            regions: &[&[L, B, CBR, CTR, CTL]],
            low_regions: &[&[CBL, B, L]],
            segments: &[seg(Left, Bottom)],
        },
        // Case 13: BL, TR, TL high, BR void.
        MarchingCase {
            regions: &[&[CBL, B, R, CTR, CTL]],
            low_regions: &[&[CBR, R, B]],
            segments: &[seg(Bottom, Right)],
        },
        // Case 11: BL, BR, TL high, TR void.
        MarchingCase {
            regions: &[&[CBL, CBR, R, T, CTL]],
            low_regions: &[&[CTR, T, R]],
            segments: &[seg(Right, Top)],
        },
        // Case 7: BL, BR, TR high, TL void.
        MarchingCase {
            regions: &[&[CBL, CBR, CTR, T, L]],
            low_regions: &[&[CTL, L, T]],
            segments: &[seg(Top, Left)],
        },
    ]
};

/// Evaluates ambient occlusion at a floor or ramp vertex.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
pub fn compute_floor_ao(map: &GameMap, vx: f32, vy: f32, vz: f32) -> f32 {
    let min_cx = (vx - AO_RADIUS_CELLS).floor().max(0.0) as u32;
    let max_cx = (vx + AO_RADIUS_CELLS).ceil().min((map.width() - 1) as f32) as u32;
    let min_cy = (vz - AO_RADIUS_CELLS).floor().max(0.0) as u32;
    let max_cy = (vz + AO_RADIUS_CELLS).ceil().min((map.height() - 1) as f32) as u32;

    let rad_sq = AO_RADIUS_CELLS * AO_RADIUS_CELLS;
    let mut total = 0;
    let mut occluding = 0;

    for cy in min_cy..=max_cy {
        for cx in min_cx..=max_cx {
            let center_x = cx as f32 + 0.5;
            let center_z = cy as f32 + 0.5;
            let d_sq = (center_x - vx) * (center_x - vx) + (center_z - vz) * (center_z - vz);
            if d_sq <= rad_sq {
                let Ok(cx_i) = i32::try_from(cx) else {
                    continue;
                };
                let Ok(cy_i) = i32::try_from(cy) else {
                    continue;
                };
                total += 1;
                let cell_h = match surface_class(map, cx_i, cy_i) {
                    SurfaceClass::Void => ABYSS_WALL_BOTTOM_Y,
                    SurfaceClass::Plateau(lvl) => cliff_level_height(lvl),
                    SurfaceClass::Ramp(prof) => {
                        prof.height_at(SimScalar::HALF, SimScalar::HALF).to_f32()
                    }
                };
                if cell_h > vy + 0.5 {
                    occluding += 1;
                }
            }
        }
    }

    if total == 0 {
        1.0
    } else {
        1.0 - AO_STRENGTH * (occluding as f32 / total as f32)
    }
}

/// A single row entry in a wall vertex profile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallProfileRow {
    /// World altitude Y.
    pub y: f32,
    /// World XZ position.
    pub xz: Vec2,
    /// Vertex surface normal.
    pub normal: Vec3,
    /// Ambient occlusion factor.
    pub ao: f32,
}

/// Generates the wall profile rows of a threshold run `ta..=tb` at edge midpoint `p` (world XZ),
/// top to bottom, for an edge whose high corner has level `level_a` and low corner `level_b`;
/// `d` is the axis unit vector from the high side to the low side. `suppressed` marks a ramp's
/// edge (rule R6).
///
/// Every row lies at `p + d·k` with `k <= 0`: the profile is set back by
/// [`CliffShape::setback`], at least the shape's jitter, and the foot's toe is `p` itself (invariant W1).
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "a profile is its point, direction, shape, two levels, run and ramp flag"
)]
pub fn generate_wall_profile(
    p: Vec2,
    d: Vec2,
    shape: CliffShape,
    level_a: i32,
    level_b: i32,
    ta: i32,
    tb: i32,
    suppressed: bool,
) -> Vec<WallProfileRow> {
    wall_profile_rows(
        ProfileFrame {
            p,
            offset: d,
            facing: d,
        },
        shape,
        level_a,
        level_b,
        ta,
        tb,
        suppressed,
    )
}

/// Where a wall profile stands: its point on the contour, the direction its rows' signed offsets
/// are taken along, and the horizontal unit vector its faces turn to, all in world XZ.
#[derive(Debug, Clone, Copy)]
struct ProfileFrame {
    /// The contour point: an edge midpoint, or the centre of a mitred corner.
    p: Vec2,
    /// A row at signed offset `k` lies at `p + offset·k`: the edge's `d`, or for a mitred corner
    /// the sum of its two edges' `d`, so the offset applies along both.
    offset: Vec2,
    /// Unit vector from the high side to the low side, for the rows' normals.
    facing: Vec2,
}

/// The signed offset along `d`, world units, of the canonical row at altitude `y` of a profile
/// whose contour point is `p` and whose setback is `setback`: the row's jitter, keyed by the
/// point and the altitude (so every dual cell that draws the point draws the same row), less the
/// setback. A row lies at `p + d·k`; `k <= 0` lies behind the edge.
#[expect(
    clippy::cast_possible_truncation,
    reason = "map cell coordinates and altitudes stay far below the range of i32"
)]
fn canonical_offset(p: Vec2, y: f32, setback: f32, jitter: f32) -> f32 {
    let qx = (p.x * 64.0).round() as i32;
    let qz = (p.y * 64.0).round() as i32;
    let qy = (y * 64.0).round() as i32;
    let h = hash_i32_3(qx, qz, qy);
    let disp = jitter * (2.0 * h - 1.0);
    disp - setback
}

/// The signed offset along `d` of the top row of the run `ta..=tb` of a profile at `p` for an
/// edge of levels `level_a` over `level_b` (plan `2026-12-01-straight-diagonal-cliffs`
/// Amendment 4, D-A2): the rim top where the run reaches the edge's top (`level_a == tb`), else
/// the whole edge's canonical row at `H(tb)`; 0 on a ramp's edge (`suppressed`). The high floor's
/// vertex at the run's top is `p + d·k` with this `k`, the same expression as the row's, so the
/// floor and the wall share it bit for bit.
fn top_row_offset(
    shape: CliffShape,
    p: Vec2,
    level_a: i32,
    level_b: i32,
    tb: i32,
    suppressed: bool,
) -> f32 {
    let setback = shape.setback(level_b, suppressed);
    if level_a != tb {
        canonical_offset(p, cliff_level_height(tb), setback, shape.jitter)
    } else if suppressed {
        -setback
    } else {
        -(setback + RIM_WIDTH)
    }
}

/// The rows of [`generate_wall_profile`] in `frame`: the rows of the whole edge's profile (its
/// threshold run `level_b + 1 ..= level_a`) within the heights `H(ta − 1) ..= H(tb)` of the run
/// (plan `2026-12-01-straight-diagonal-cliffs` Amendment 4, D-A2).
///
/// The whole profile is a property of the edge: rim at its top (`level_a`), foot at its bottom
/// (`level_b`), and a canonical row at every multiple of [`WALL_ROW_SPACING`] between them,
/// jittered by a hash of the contour point and the altitude. Every level height strictly inside
/// the edge's run is such a row, because `CLIFF_LEVEL_HEIGHT` is four row spacings; so a run that
/// ends below the edge's top or starts above its bottom ends on the whole profile's canonical row
/// there, bit for bit, and every dual cell that shares the edge emits the same vertices at the
/// same heights whatever its run split (B-302). Only a ramp's edge (`suppressed`), which has no
/// rim, gets an explicit top row at `H(tb)` when the run reaches the edge's top.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
fn wall_profile_rows(
    frame: ProfileFrame,
    shape: CliffShape,
    level_a: i32,
    level_b: i32,
    ta: i32,
    tb: i32,
    suppressed: bool,
) -> Vec<WallProfileRow> {
    let ProfileFrame {
        p,
        offset: d,
        facing,
    } = frame;
    let mut rows = Vec::with_capacity(16);

    let y_top = cliff_level_height(tb);
    let y_bottom = cliff_level_height(ta - 1);
    // The whole edge's altitudes, which the canonical rows' bounds and shading follow.
    let y_edge_top = cliff_level_height(level_a);
    let y_edge_bottom = cliff_level_height(level_b);

    let rim_present = level_a == tb && !suppressed;
    let foot_present = level_b == ta - 1 && ta > 0 && !suppressed;

    let d3 = Vec3::new(facing.x, 0.0, facing.y);

    let norm_rim = (d3 * RIM_DROP + Vec3::Y * RIM_WIDTH).normalize();
    let norm_foot = (d3 * FOOT_RISE + Vec3::Y * shape.ground_setback).normalize();

    // A row at signed offset `k` along `d` from the edge; `k <= 0` lies behind the edge. Each
    // offset is formed as one scalar first, so `k <= 0` in exact arithmetic stays `<= 0` in `f32`.
    let setback = shape.setback(level_b, suppressed);
    let at = |k: f32| p + d * k;

    // 1. Rim top, or a ramp edge's top
    if rim_present {
        rows.push(WallProfileRow {
            y: y_top,
            xz: at(top_row_offset(shape, p, level_a, level_b, tb, suppressed)),
            normal: norm_rim,
            ao: 1.0,
        });
        // 2. Rim bottom
        rows.push(WallProfileRow {
            y: y_top - RIM_DROP,
            xz: at(-setback),
            normal: (norm_rim + d3).normalize(),
            ao: 1.0,
        });
    } else if suppressed && level_a == tb {
        rows.push(WallProfileRow {
            y: y_top,
            xz: at(-setback),
            normal: d3,
            ao: 1.0,
        });
    }

    // The whole edge's bounds for canonical rows: below its rim and above its foot.
    let top_bound = if suppressed {
        y_edge_top
    } else {
        y_edge_top - RIM_DROP
    };
    let bot_bound = if level_b >= 0 && !suppressed {
        y_edge_bottom + FOOT_RISE
    } else {
        y_edge_bottom
    };

    // 3. Canonical rows of the whole edge, within the run's heights (both ends included).
    let max_k = ((y_top + 1e-4) / WALL_ROW_SPACING).floor() as i32;
    let min_k = ((y_bottom - 1e-4) / WALL_ROW_SPACING).ceil() as i32;

    for k in (min_k..=max_k).rev() {
        let y_k = k as f32 * WALL_ROW_SPACING;
        if y_k < top_bound - 1e-4 && y_k > bot_bound + 1e-4 {
            let t = ((y_k - y_edge_bottom) / (y_edge_top - y_edge_bottom)).clamp(0.0, 1.0);
            let ao = WALL_FOOT_AO + (1.0 - WALL_FOOT_AO) * t;

            rows.push(WallProfileRow {
                y: y_k,
                xz: at(canonical_offset(p, y_k, setback, shape.jitter)),
                normal: d3,
                ao,
            });
        }
    }

    // 4. Foot top & bottom, or the wall bottom where the run reaches the edge's bottom
    if foot_present {
        let t_ft =
            ((y_bottom + FOOT_RISE - y_bottom) / (y_edge_top - y_edge_bottom)).clamp(0.0, 1.0);
        let ao_ft = WALL_FOOT_AO + (1.0 - WALL_FOOT_AO) * t_ft;
        rows.push(WallProfileRow {
            y: y_bottom + FOOT_RISE,
            xz: at(-setback),
            normal: (norm_foot + d3).normalize(),
            ao: ao_ft,
        });
        // The toe is the edge midpoint itself, bit for bit (W1).
        rows.push(WallProfileRow {
            y: y_bottom,
            xz: p,
            normal: norm_foot,
            ao: WALL_FOOT_AO,
        });
    } else if level_b == ta - 1 {
        rows.push(WallProfileRow {
            y: y_bottom,
            xz: at(-setback),
            normal: d3,
            ao: WALL_FOOT_AO,
        });
    }

    rows
}

/// Evaluates an interpolated wall profile row at a given height `target_y`.
fn sample_profile_at_height(profile: &[WallProfileRow], target_y: f32) -> WallProfileRow {
    if profile.is_empty() {
        return WallProfileRow {
            y: target_y,
            xz: Vec2::ZERO,
            normal: Vec3::Y,
            ao: 1.0,
        };
    }
    if target_y >= profile[0].y {
        return profile[0];
    }
    if target_y <= profile[profile.len() - 1].y {
        return profile[profile.len() - 1];
    }

    for i in 0..profile.len() - 1 {
        let r_top = profile[i];
        let r_bot = profile[i + 1];
        if target_y <= r_top.y && target_y >= r_bot.y {
            let span = r_top.y - r_bot.y;
            let t = if span.abs() < 1e-5 {
                0.0
            } else {
                (target_y - r_bot.y) / span
            };
            return WallProfileRow {
                y: target_y,
                xz: r_bot.xz.lerp(r_top.xz, t),
                normal: (r_bot.normal.lerp(r_top.normal, t)).normalize(),
                ao: r_bot.ao + (r_top.ao - r_bot.ao) * t,
            };
        }
    }

    profile[profile.len() - 1]
}

#[inline]
fn push_quad_oriented(
    positions: &[[f32; 3]],
    indices: &mut Vec<u32>,
    base: u32,
    expected_dir: Vec3,
) -> usize {
    let mut added = 0;
    let mut push_tri = |i0: u32, i1: u32, i2: u32| {
        let p0 = Vec3::from(positions[i0 as usize]);
        let p1 = Vec3::from(positions[i1 as usize]);
        let p2 = Vec3::from(positions[i2 as usize]);
        let cross = (p1 - p0).cross(p2 - p0);
        if cross.length_squared() > 1e-10 {
            if cross.dot(expected_dir) >= 0.0 {
                indices.push(i0);
                indices.push(i1);
                indices.push(i2);
            } else {
                indices.push(i0);
                indices.push(i2);
                indices.push(i1);
            }
            added += 3;
        }
    };

    push_tri(base, base + 1, base + 2);
    push_tri(base, base + 2, base + 3);
    added
}

/// Generates a chunk mesh for chunk `(chunk_x, chunk_y)` into the provided scratchpad, its
/// cliffs drawn in `shape` ([`CliffShape::for_units`] of the match's catalog).
///
/// The chunk covers dual cells `[chunk * CHUNK_DUAL_CELLS, (chunk + 1) * CHUNK_DUAL_CELLS)` on
/// each axis (clamped to the `(width + 1) x (height + 1)` dual grid) and the simulation cells of
/// the same index range (clamped to the map). Geometry is emitted in two ordered sections, and the
/// order is part of the output contract (index order, and so the mesh bytes, depend on it):
///
/// 1. `emit_dual_cell` for every dual cell, row by row: cliff plateaus, cliff walls and the
///    low floor of each dual cell.
/// 2. `emit_ramp_cell` for every ramp cell, row by row: the ramp surface, its side walls and
///    its guard rails.
///
/// Returns statistical metrics [`MeshStats`] for test verification.
pub fn build_chunk_mesh(
    map: &GameMap,
    shape: CliffShape,
    chunk_x: u32,
    chunk_y: u32,
    scratch: &mut MesherScratch,
) -> MeshStats {
    scratch.clear();
    let mut stats = MeshStats::default();

    let width = map.width();
    let height = map.height();

    // 1. Dual grid marching squares
    let dual_x_start = chunk_x * CHUNK_DUAL_CELLS;
    let dual_x_end = ((chunk_x + 1) * CHUNK_DUAL_CELLS).min(width + 1);
    let dual_y_start = chunk_y * CHUNK_DUAL_CELLS;
    let dual_y_end = ((chunk_y + 1) * CHUNK_DUAL_CELLS).min(height + 1);
    for dj in dual_y_start..dual_y_end {
        for di in dual_x_start..dual_x_end {
            emit_dual_cell(map, shape, di, dj, scratch, &mut stats);
        }
    }

    // 2. Ramp surface quads, side walls, and guard rails
    let cell_x_start = chunk_x * CHUNK_DUAL_CELLS;
    let cell_x_end = ((chunk_x + 1) * CHUNK_DUAL_CELLS).min(width);
    let cell_y_start = chunk_y * CHUNK_DUAL_CELLS;
    let cell_y_end = ((chunk_y + 1) * CHUNK_DUAL_CELLS).min(height);
    for cy in cell_y_start..cell_y_end {
        for cx in cell_x_start..cell_x_end {
            if let Some(profile) = map.ramp_profile(cx, cy) {
                emit_ramp_cell(map, cx, cy, profile, scratch, &mut stats);
            }
        }
    }

    stats
}

/// Marching levels, geometry and wall suppression of one dual cell.
///
/// Dual cell `(di, dj)` is centred on the shared corner of simulation cells
/// `(di - 1, dj - 1)` (bottom-left), `(di, dj - 1)` (bottom-right), `(di, dj)` (top-right) and
/// `(di - 1, dj)` (top-left). Positions are world XZ in world units.
#[derive(Debug, Clone, Copy)]
struct DualCell {
    /// Marching level of the bottom-left, bottom-right, top-right and top-left corner cells
    /// ([`dual_corner_levels`]).
    l_bl: i32,
    l_br: i32,
    l_tr: i32,
    l_tl: i32,
    /// Lowest and highest of the four corner levels.
    lo: i32,
    hi: i32,
    /// Corner positions.
    p_bl: Vec2,
    p_br: Vec2,
    p_tr: Vec2,
    p_tl: Vec2,
    /// Edge midpoint positions.
    p_b: Vec2,
    p_r: Vec2,
    p_t: Vec2,
    p_l: Vec2,
    /// Centre of the dual cell: the shared corner of its four cells.
    centre: Vec2,
    /// Corners that are ramp cells, in the marching-case bit order.
    ramp_mask: u8,
    /// Whether each edge, in bottom, right, top, left order, lies on a ramp cell's edge: one of
    /// its two corner cells is a ramp. A contour midpoint there gets no rim, foot or jitter, and
    /// a wall along it belongs to the ramp (rules R1, R2 and R6).
    suppressed: [bool; 4],
    /// The cliff shape every profile of the dual cell is drawn in (D-A1).
    shape: CliffShape,
}

/// Samples the four corner cells of dual cell `(di, dj)` and lays out its geometry.
#[expect(
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32 and i32"
)]
fn dual_cell_corners(map: &GameMap, shape: CliffShape, di: u32, dj: u32) -> DualCell {
    let ([l_bl, l_br, l_tr, l_tl], ramp_mask) = dual_corner_levels(map, di, dj);
    let is_ramp = |k: u8| ramp_mask & (1 << k) != 0;

    let center_x = di as f32;
    let center_z = dj as f32;

    DualCell {
        l_bl,
        l_br,
        l_tr,
        l_tl,
        lo: l_bl.min(l_br).min(l_tr).min(l_tl),
        hi: l_bl.max(l_br).max(l_tr).max(l_tl),
        p_bl: Vec2::new(center_x - 0.5, center_z - 0.5),
        p_br: Vec2::new(center_x + 0.5, center_z - 0.5),
        p_tr: Vec2::new(center_x + 0.5, center_z + 0.5),
        p_tl: Vec2::new(center_x - 0.5, center_z + 0.5),
        p_b: Vec2::new(center_x, center_z - 0.5),
        p_r: Vec2::new(center_x + 0.5, center_z),
        p_t: Vec2::new(center_x, center_z + 0.5),
        p_l: Vec2::new(center_x - 0.5, center_z),
        centre: Vec2::new(center_x, center_z),
        ramp_mask,
        suppressed: [
            is_ramp(0) || is_ramp(1),
            is_ramp(1) || is_ramp(2),
            is_ramp(2) || is_ramp(3),
            is_ramp(3) || is_ramp(0),
        ],
        shape,
    }
}

impl DualCell {
    /// The marching case this dual cell draws for case index `case`: the table entry, except a
    /// lone-low case whose low corner is void in a dual cell without a ramp corner, which draws
    /// the 45° cut through the midpoints of [`VOID_NOOK_CASES`] (plan
    /// `2026-12-01-straight-diagonal-cliffs` D-6; a dual cell with a ramp corner keeps the square
    /// nook rule R3 expects).
    fn marching_case(&self, case: usize) -> &'static MarchingCase {
        let lone_low = match case {
            14 => Some(0),
            13 => Some(1),
            11 => Some(2),
            7 => Some(3),
            _ => None,
        };
        let levels = [self.l_bl, self.l_br, self.l_tr, self.l_tl];
        match lone_low {
            Some(k) if self.ramp_mask == 0 && levels[k] < 0 => &VOID_NOOK_CASES[k],
            _ => &MARCHING_CASES[case],
        }
    }

    fn corner_coord(&self, c: DualCorner) -> Vec2 {
        match c {
            DualCorner::BottomLeft => self.p_bl,
            DualCorner::BottomRight => self.p_br,
            DualCorner::TopRight => self.p_tr,
            DualCorner::TopLeft => self.p_tl,
        }
    }

    fn midpoint_suppressed(&self, m: EdgeMidpoint) -> bool {
        match m {
            EdgeMidpoint::Bottom => self.suppressed[0],
            EdgeMidpoint::Right => self.suppressed[1],
            EdgeMidpoint::Top => self.suppressed[2],
            EdgeMidpoint::Left => self.suppressed[3],
        }
    }

    fn midpoint_coord(&self, m: EdgeMidpoint) -> Vec2 {
        match m {
            EdgeMidpoint::Bottom => self.p_b,
            EdgeMidpoint::Right => self.p_r,
            EdgeMidpoint::Top => self.p_t,
            EdgeMidpoint::Left => self.p_l,
        }
    }

    /// Edge outward axis unit vector `d = unit(B - A)` at threshold `t`, pointing from the high
    /// side `A` of the edge to its low side `B`.
    fn midpoint_d(&self, m: EdgeMidpoint, t: i32) -> Vec2 {
        match m {
            EdgeMidpoint::Bottom => {
                if self.l_bl >= t {
                    Vec2::new(1.0, 0.0)
                } else {
                    Vec2::new(-1.0, 0.0)
                }
            }
            EdgeMidpoint::Right => {
                if self.l_br >= t {
                    Vec2::new(0.0, 1.0)
                } else {
                    Vec2::new(0.0, -1.0)
                }
            }
            EdgeMidpoint::Top => {
                if self.l_tl >= t {
                    Vec2::new(1.0, 0.0)
                } else {
                    Vec2::new(-1.0, 0.0)
                }
            }
            EdgeMidpoint::Left => {
                if self.l_bl >= t {
                    Vec2::new(0.0, 1.0)
                } else {
                    Vec2::new(0.0, -1.0)
                }
            }
        }
    }

    /// Levels `(a, b)` of the two corners of an edge at threshold `t`: `a` on the high side.
    fn midpoint_levels(&self, m: EdgeMidpoint, t: i32) -> (i32, i32) {
        let (first, second) = match m {
            EdgeMidpoint::Bottom => (self.l_bl, self.l_br),
            EdgeMidpoint::Right => (self.l_br, self.l_tr),
            EdgeMidpoint::Top => (self.l_tl, self.l_tr),
            EdgeMidpoint::Left => (self.l_bl, self.l_tl),
        };
        if first >= t {
            (first, second)
        } else {
            (second, first)
        }
    }

    /// Marching squares case index at threshold `t` (bit set where the corner level is `>= t`).
    fn case_for_t(&self, t: i32) -> usize {
        let mut idx = 0;
        if self.l_bl >= t {
            idx |= 1;
        }
        if self.l_br >= t {
            idx |= 2;
        }
        if self.l_tr >= t {
            idx |= 4;
        }
        if self.l_tl >= t {
            idx |= 8;
        }
        idx
    }

    /// Where the high floor at threshold `tb` meets midpoint `m`'s wall, world XZ: the top row
    /// of the wall's run ([`top_row_offset`]), the rim top where the wall has a rim and the whole
    /// edge's canonical row at `H(tb)` where the edge rises above `tb` (D-A2), so the floor and
    /// the wall share the vertex bit for bit.
    fn floor_point(&self, m: EdgeMidpoint, tb: i32) -> Vec2 {
        let (la, lb) = self.midpoint_levels(m, tb);
        let p = self.midpoint_coord(m);
        if self.midpoint_suppressed(m) {
            // A ramp edge's rows all stand on the edge (rule R6).
            return p;
        }
        p + self.midpoint_d(m, tb) * top_row_offset(self.shape, p, la, lb, tb, false)
    }

    /// The levels of a concave corner's mitred wall at threshold `tb`, whose two edges end at
    /// midpoints `m1` and `m2` and share the lone low corner: the lower of the two high corners'
    /// levels (so the corner has a rim when either edge has one), the low corner's level, and
    /// whether either edge is a ramp's.
    fn corner_levels(&self, m1: EdgeMidpoint, m2: EdgeMidpoint, tb: i32) -> (i32, i32, bool) {
        let (la1, lb) = self.midpoint_levels(m1, tb);
        let (la2, _) = self.midpoint_levels(m2, tb);
        let suppressed = self.midpoint_suppressed(m1) || self.midpoint_suppressed(m2);
        (la1.min(la2), lb, suppressed)
    }

    /// The direction a concave corner's mitre takes its offsets along, for walls ending at
    /// midpoints `m1` and `m2` at threshold `tb`: [`chamfer_mitre`] of both edges' `d`, their
    /// sum, which points into
    /// the quadrant diagonal to the lone low corner. When that quadrant is a ramp's (the only
    /// corner of such a dual cell that can be a ramp), the corner stands at the centre unmitred,
    /// as rule R6's centre profile does, because the ramp's footprint is its own (R1).
    fn mitre(&self, m1: EdgeMidpoint, m2: EdgeMidpoint, tb: i32) -> Vec2 {
        if self.ramp_mask == 0 {
            chamfer_mitre(self.midpoint_d(m1, tb), self.midpoint_d(m2, tb))
        } else {
            Vec2::ZERO
        }
    }

    /// Where the high floor's corner vertex of a concave corner lies (plan D-3): the top row of
    /// the corner's mitred profile, the centre moved along the mitre by that row's offset
    /// ([`top_row_offset`]), so the floor meets the corner's rim top, or its canonical row where
    /// the corner rises above `tb`, exactly.
    fn mitred_centre(&self, m1: EdgeMidpoint, m2: EdgeMidpoint, tb: i32) -> Vec2 {
        let (la, lb, suppressed) = self.corner_levels(m1, m2, tb);
        self.centre
            + self.mitre(m1, m2, tb)
                * top_row_offset(self.shape, self.centre, la, lb, tb, suppressed)
    }

    /// The mitred wall profile at the centre of a concave corner whose walls end at midpoints
    /// `m1` and `m2`, for the run `ta..=tb`: every row's offset applied along both edges' `d`
    /// ([`Self::mitre`]), faces turned along their diagonal, jitter keyed by the centre, which no
    /// other dual cell uses. Every row stays behind both edges and the toe is the centre itself
    /// (W1).
    fn mitred_corner_profile(
        &self,
        m1: EdgeMidpoint,
        m2: EdgeMidpoint,
        ta: i32,
        tb: i32,
    ) -> Vec<WallProfileRow> {
        let (la, lb, suppressed) = self.corner_levels(m1, m2, tb);
        let frame = ProfileFrame {
            p: self.centre,
            offset: self.mitre(m1, m2, tb),
            facing: (self.midpoint_d(m1, tb) + self.midpoint_d(m2, tb)).normalize(),
        };
        wall_profile_rows(frame, self.shape, la, lb, ta, tb, suppressed)
    }

    /// The wall profile of a contour midpoint for the threshold run `ta..=tb`. A midpoint on a
    /// ramp edge has neither rim nor foot, and no jitter, so that the wall ends exactly on the
    /// ramp edge (rule R6).
    fn midpoint_profile(&self, m: EdgeMidpoint, ta: i32, tb: i32) -> Vec<WallProfileRow> {
        let (la, lb) = self.midpoint_levels(m, tb);
        let p = self.midpoint_coord(m);
        let suppressed = self.midpoint_suppressed(m);
        let d = self.midpoint_d(m, tb);
        let mut rows = generate_wall_profile(p, d, self.shape, la, lb, ta, tb, suppressed);
        if suppressed {
            for row in &mut rows {
                row.xz = p;
            }
        }
        rows
    }

    /// The ends of `seg` at the run's top `tb` when the straight contour is split at the dual
    /// cell's centre (plan `2026-12-01-straight-diagonal-cliffs` Amendment 4, D-A3): in a dual
    /// cell without a ramp corner, a straight segment exactly one of whose ends has a rim
    /// (its high corner at `tb`), as `(rimmed, rimless)`. Ends that differ only in their low
    /// corner are not split.
    fn split_ends(&self, seg: ContourSegment, tb: i32) -> Option<(EdgeMidpoint, EdgeMidpoint)> {
        if self.ramp_mask != 0 || seg.through_centre || !are_opposite(seg.start, seg.end) {
            return None;
        }
        let rimmed = |m| self.midpoint_levels(m, tb).0 == tb;
        match (rimmed(seg.start), rimmed(seg.end)) {
            (true, false) => Some((seg.start, seg.end)),
            (false, true) => Some((seg.end, seg.start)),
            _ => None,
        }
    }

    /// The frame and levels of the junction column of a split straight contour whose rimmed
    /// end is `rimmed` (D-A3): at the dual cell's centre, offset and facing along the shared
    /// `d`, with the rimmed end's levels (`tb` over its low corner), jitter keyed by the centre,
    /// which no other dual cell uses.
    fn junction_frame(&self, rimmed: EdgeMidpoint, tb: i32) -> (ProfileFrame, i32) {
        let d = self.midpoint_d(rimmed, tb);
        let (_, lb) = self.midpoint_levels(rimmed, tb);
        (
            ProfileFrame {
                p: self.centre,
                offset: d,
                facing: d,
            },
            lb,
        )
    }

    /// The junction column of a split straight contour for the run `ta..=tb` (D-A3).
    fn junction_profile(&self, rimmed: EdgeMidpoint, ta: i32, tb: i32) -> Vec<WallProfileRow> {
        let (frame, lb) = self.junction_frame(rimmed, tb);
        wall_profile_rows(frame, self.shape, tb, lb, ta, tb, false)
    }

    /// The junction column's rim-top vertex (D-A3), the high floor's vertex there: the same
    /// expression as the column's top row.
    fn junction_point(&self, rimmed: EdgeMidpoint, tb: i32) -> Vec2 {
        let (frame, lb) = self.junction_frame(rimmed, tb);
        frame.p + frame.offset * top_row_offset(self.shape, frame.p, tb, lb, tb, false)
    }

    /// The wall profile at the dual cell's centre for the half of a straight contour that ends
    /// at `kept`: the profile of `kept` without rim, foot or jitter (rule R6).
    fn centre_profile(&self, kept: EdgeMidpoint, ta: i32, tb: i32) -> Vec<WallProfileRow> {
        let (la, lb) = self.midpoint_levels(kept, tb);
        let mut rows = generate_wall_profile(
            self.centre,
            self.midpoint_d(kept, tb),
            self.shape,
            la,
            lb,
            ta,
            tb,
            true,
        );
        for row in &mut rows {
            row.xz = self.centre;
        }
        rows
    }
}

/// Section 1 of [`build_chunk_mesh`] for one dual cell: for every run of thresholds that share
/// an effective case (the marching case, with the cuts that touch the dual cell, plan
/// `2026-12-01-straight-diagonal-cliffs` D-5), the raised plateau polygon at the run's top level
/// and its cliff walls; then the low floor polygon at the cell's lowest level.
///
/// A dual cell with a ramp corner classifies that corner from its neighbours
/// ([`dual_corner_levels`]), clips its floors to its non-ramp quadrants and leaves the ramp's
/// edges to the ramp pass (rules R1, R4 to R6); one with four ramp corners emits nothing. A dual
/// cell without a ramp corner is emitted exactly as before those rules existed. A dual cell that
/// no full cut touches is emitted exactly as before the diagonal plan, except a void concave
/// corner's 45° cut (D-6).
fn emit_dual_cell(
    map: &GameMap,
    shape: CliffShape,
    di: u32,
    dj: u32,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    let cell = dual_cell_corners(map, shape, di, dj);
    if cell.ramp_mask == 0x0F {
        return;
    }
    let cuts = DualCuts::read(map, &cell, di, dj);
    let (lo, hi) = (cell.lo, cell.hi);

    // Evaluate threshold runs for t in (lo + 1)..=hi
    let mut t = lo + 1;
    while t <= hi {
        let key = cuts.key(&cell, t);
        let ta = t;
        let mut tb = t;
        while tb < hi && cuts.key(&cell, tb + 1) == key {
            tb += 1;
        }
        if key.side != 0 {
            diagonal::emit_cut_run(map, &cell, &cuts, key, ta, tb, scratch, stats);
        } else if key.case != 0 && key.case != 15 {
            emit_marching_run(map, &cell, key.case, ta, tb, scratch, stats);
        }
        t = tb + 1;
    }
    diagonal::emit_cut_chains(&cuts, scratch, stats);

    // PERFORMANCE RATIONALE:
    // Why: Emitting a full floor quad at every level of a cliff cell would draw low ground hidden
    // under the higher plateau, overdraw that grows with the number of cliff cells on screen.
    // What: A flat dual cell (hi == lo) emits its full quad (case 0's low region); a cliff cell
    // (hi > lo) emits only the low region of its first threshold's case, at H(lo).
    // Trade-off: A case lookup per cliff cell instead of one quad, in exchange for no hidden
    // fragments and watertight chunk boundaries.
    if lo >= 0 {
        let key = if hi > lo {
            cuts.key(&cell, lo + 1)
        } else {
            RunKey::FLAT
        };
        if key.side != 0 || cuts.clips_floor_at(lo) {
            diagonal::emit_cut_low_floor(map, &cell, &cuts, key, lo, scratch, stats);
        } else {
            for part in cell.marching_case(key.case).low_regions {
                let polygon = region_polygon(&cell, part, |vref| match vref {
                    DualVertexRef::Corner(c) => cell.corner_coord(c),
                    DualVertexRef::Midpoint(m) => cell.midpoint_coord(m),
                    DualVertexRef::Centre => cell.centre,
                });
                emit_dual_floor(map, &cell, &polygon, cliff_level_height(lo), scratch, stats);
            }
        }
    }
}

/// One threshold run `ta..=tb` of marching case `case` of a dual cell that no chamfer runs
/// through: the region's parts as floor at `H(tb)`, contour vertices inset by the wall's setback
/// and, where the rim is, the rim (W1), a concave corner's centre mitred along both its edges;
/// then the cliff walls.
fn emit_marching_run(
    map: &GameMap,
    cell: &DualCell,
    case: usize,
    ta: i32,
    tb: i32,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    let mcase = cell.marching_case(case);
    let nook = mcase.segments.iter().find(|seg| seg.through_centre);
    let split = mcase
        .segments
        .iter()
        .find_map(|&seg| cell.split_ends(seg, tb));
    for part in mcase.regions {
        let mut polygon = region_polygon(cell, part, |vref| match vref {
            DualVertexRef::Corner(c) => cell.corner_coord(c),
            DualVertexRef::Midpoint(m) => cell.floor_point(m, tb),
            DualVertexRef::Centre => nook.map_or(cell.centre, |seg| {
                cell.mitred_centre(seg.start, seg.end, tb)
            }),
        });
        if let Some((rimmed, rimless)) = split {
            insert_junction(
                &mut polygon,
                part,
                (rimmed, rimless),
                cell.junction_point(rimmed, tb),
            );
        }
        emit_dual_floor(map, cell, &polygon, cliff_level_height(tb), scratch, stats);
    }
    emit_cliff_walls(cell, mcase.segments, ta, tb, scratch, stats);
}

/// Inserts the junction column's rim-top vertex `point` of a split straight contour (D-A3)
/// between its two midpoints in the high floor polygon laid out from region `part` (one vertex
/// per region vertex: the dual cell has no ramp corner), and starts the polygon at the corner
/// beside the rimless end.
///
/// The polygon becomes a 5-gon, reflex at `point`: the floor edge recedes from the rimless end's
/// top row to the junction's rim top and runs straight on to the rimmed end's. The corner beside
/// the rimless end sees the whole polygon for every setback below half a cell (its side of the
/// receding edge holds the whole quadrant behind it), so the floor's fan from it turns no
/// triangle over; the corner beside the rimmed end does not, once the rim top lies deeper than
/// `0.25 + s'/2` for the rimless end's row depth `s'` (unit test
/// `junction_floor_fans_from_the_rimless_corner`).
fn insert_junction(
    polygon: &mut FloorPolygon,
    part: &[DualVertexRef],
    (rimmed, rimless): (EdgeMidpoint, EdgeMidpoint),
    point: Vec2,
) {
    let n = part.len();
    for i in 0..n {
        let (DualVertexRef::Midpoint(a), DualVertexRef::Midpoint(b)) = (part[i], part[(i + 1) % n])
        else {
            continue;
        };
        if !((a == rimmed && b == rimless) || (a == rimless && b == rimmed)) {
            continue;
        }
        polygon.insert(i + 1, point);
        // The corner beside the rimless end, in the region's indices, then in the polygon's.
        let corner = if a == rimless {
            (i + n - 1) % n
        } else {
            (i + 2) % n
        };
        let start = if corner > i { corner + 1 } else { corner };
        polygon.rotate_left(start);
        return;
    }
}

/// Most vertices a floor polygon of one dual cell can have: a marching region has at most six,
/// a ramp-aware cell adds the centre once, and each of at most two clipping half-planes adds one.
const FLOOR_POLYGON_CAPACITY: usize = 12;

/// A floor polygon in world XZ, counter-clockwise seen from +Y: convex, or star-shaped from its
/// first vertex (a concave corner's L, see the marching table).
// PERFORMANCE RATIONALE:
// Why: Floors are built and clipped for every dual cell of every rebuilt chunk; a `Vec` per
// polygon would allocate in the terrain rebuild path.
// What: A fixed-capacity array on the stack, sized by the bound in `FLOOR_POLYGON_CAPACITY`.
// Trade-off: A hard vertex bound that the marching table and the clipping rules must respect,
// in exchange for no heap allocation per polygon.
#[derive(Debug, Clone, Copy)]
struct FloorPolygon {
    points: [Vec2; FLOOR_POLYGON_CAPACITY],
    len: usize,
}

impl FloorPolygon {
    const EMPTY: Self = Self {
        points: [Vec2::ZERO; FLOOR_POLYGON_CAPACITY],
        len: 0,
    };

    fn push(&mut self, p: Vec2) {
        debug_assert!(
            self.len < FLOOR_POLYGON_CAPACITY,
            "invariant: a dual-cell floor polygon has at most {FLOOR_POLYGON_CAPACITY} vertices"
        );
        if self.len < FLOOR_POLYGON_CAPACITY {
            self.points[self.len] = p;
            self.len += 1;
        }
    }

    fn points(&self) -> &[Vec2] {
        &self.points[..self.len]
    }

    /// Rotates the vertices so that the one at `start` comes first (the fan's apex).
    fn rotate_left(&mut self, start: usize) {
        if start < self.len {
            self.points[..self.len].rotate_left(start);
        }
    }

    /// Inserts `p` before the vertex at `index` (at the end for `index == len`).
    fn insert(&mut self, index: usize, p: Vec2) {
        debug_assert!(
            self.len < FLOOR_POLYGON_CAPACITY && index <= self.len,
            "invariant: a dual-cell floor polygon has at most {FLOOR_POLYGON_CAPACITY} vertices"
        );
        if self.len < FLOOR_POLYGON_CAPACITY && index <= self.len {
            self.points.copy_within(index..self.len, index + 1);
            self.points[index] = p;
            self.len += 1;
        }
    }

    /// Sutherland–Hodgman clip against the half-plane `normal · (p - origin) <= 0`. `normal` has
    /// components in `{-1, 0, 1}`. A new vertex on an axis-aligned line is snapped onto it, and
    /// each edge is cut from its own start, so two clips of one polygon against opposite
    /// half-planes produce bit-identical vertices on the shared line.
    fn clip(&self, normal: Vec2, origin: Vec2) -> Self {
        let side = |p: Vec2| normal.x * (p.x - origin.x) + normal.y * (p.y - origin.y);
        let mut out = Self::EMPTY;
        for i in 0..self.len {
            let prev = self.points[(i + self.len - 1) % self.len];
            let cur = self.points[i];
            let (s_prev, s_cur) = (side(prev), side(cur));
            if (s_prev < 0.0 && s_cur > 0.0) || (s_prev > 0.0 && s_cur < 0.0) {
                let mut q = prev + (cur - prev) * (s_prev / (s_prev - s_cur));
                if normal.x.abs() < 0.5 {
                    q.y = origin.y;
                }
                if normal.y.abs() < 0.5 {
                    q.x = origin.x;
                }
                out.push(q);
            }
            if s_cur <= 0.0 {
                out.push(cur);
            }
        }
        out
    }
}

/// Lays out a marching region polygon with `position` mapping each region vertex to world XZ.
/// In a dual cell with a ramp corner, the centre is inserted between two opposite midpoints, so
/// that a straight contour whose two halves differ (one on a ramp edge, rule R6) bends there.
fn region_polygon(
    cell: &DualCell,
    region: &[DualVertexRef],
    position: impl Fn(DualVertexRef) -> Vec2,
) -> FloorPolygon {
    let mut polygon = FloorPolygon::EMPTY;
    for (k, &vref) in region.iter().enumerate() {
        polygon.push(position(vref));
        let next = region[(k + 1) % region.len()];
        if cell.ramp_mask != 0 {
            if let (DualVertexRef::Midpoint(a), DualVertexRef::Midpoint(b)) = (vref, next) {
                if are_opposite(a, b) {
                    polygon.push(cell.centre);
                }
            }
        }
    }
    polygon
}

/// Whether two edge midpoints lie on opposite edges of a dual cell (a straight contour).
fn are_opposite(a: EdgeMidpoint, b: EdgeMidpoint) -> bool {
    matches!(
        (a, b),
        (EdgeMidpoint::Bottom, EdgeMidpoint::Top)
            | (EdgeMidpoint::Top, EdgeMidpoint::Bottom)
            | (EdgeMidpoint::Left, EdgeMidpoint::Right)
            | (EdgeMidpoint::Right, EdgeMidpoint::Left)
    )
}

/// Direction from a dual cell's centre to its corner `k` (bottom-left, bottom-right, top-right,
/// top-left), with components `±1`.
fn corner_direction(k: usize) -> Vec2 {
    match k % 4 {
        0 => Vec2::new(-1.0, -1.0),
        1 => Vec2::new(1.0, -1.0),
        2 => Vec2::new(1.0, 1.0),
        _ => Vec2::new(-1.0, 1.0),
    }
}

/// Emits a floor polygon of a dual cell at altitude `floor_y`: whole in a dual cell without a
/// ramp corner, else clipped to the union of the non-ramp quadrants (rule R5).
///
/// The union is cut into convex pieces whose outer edges are whole dual-cell edges wherever
/// both corners of the edge are non-ramp, so the pieces add no vertex on an edge that a
/// neighbouring dual cell meshes without one: one quadrant, a half of two adjacent quadrants,
/// two diagonal quadrants, or (three quadrants) two halves split along the diagonal through the
/// ramp corner.
fn emit_dual_floor(
    map: &GameMap,
    cell: &DualCell,
    polygon: &FloorPolygon,
    floor_y: f32,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    if cell.ramp_mask == 0 {
        emit_floor_points(map, polygon.points(), floor_y, scratch, stats);
        return;
    }
    let centre = cell.centre;
    let is_ramp = |k: usize| cell.ramp_mask & (1 << (k % 4)) != 0;
    // Half-plane normals keeping quadrant `k` (two of them) or the half of quadrants `k, k + 1`.
    let quadrant = |k: usize| {
        let o = corner_direction(k);
        [Vec2::new(-o.x, 0.0), Vec2::new(0.0, -o.y)]
    };
    let half = |k: usize| -(corner_direction(k) + corner_direction(k + 1)) * 0.5;
    let mut emit = |piece: FloorPolygon| {
        emit_floor_points(map, piece.points(), floor_y, scratch, stats);
    };
    match cell.ramp_mask.count_ones() {
        1 => {
            // Quadrants `first`, `opposite` and `last` follow the ramp corner counter-clockwise;
            // the split runs along the diagonal through the ramp corner and `opposite`.
            let ramp = (0..4).find(|&k| is_ramp(k)).unwrap_or(0);
            let (first, opposite) = (ramp + 1, ramp + 2);
            let diagonal = corner_direction(opposite);
            let normal = Vec2::new(diagonal.y, -diagonal.x);
            let toward_first = if normal.dot(corner_direction(first)) < 0.0 {
                normal
            } else {
                -normal
            };
            emit(polygon.clip(toward_first, centre).clip(half(first), centre));
            emit(
                polygon
                    .clip(-toward_first, centre)
                    .clip(half(opposite), centre),
            );
        }
        2 => {
            if let Some(k) = (0..4).find(|&k| !is_ramp(k) && !is_ramp(k + 1)) {
                emit(polygon.clip(half(k), centre));
            } else {
                for k in (0..4).filter(|&k| !is_ramp(k)) {
                    let [n1, n2] = quadrant(k);
                    emit(polygon.clip(n1, centre).clip(n2, centre));
                }
            }
        }
        _ => {
            for k in (0..4).filter(|&k| !is_ramp(k)) {
                let [n1, n2] = quadrant(k);
                emit(polygon.clip(n1, centre).clip(n2, centre));
            }
        }
    }
}

/// Emits a CCW (seen from +Y) floor polygon, convex or star-shaped from its first vertex, at
/// altitude `floor_y` as an upward-facing triangle fan from that vertex, with per-vertex ambient
/// occlusion. Polygons with fewer than three vertices emit nothing, and fan triangles of (near)
/// zero area, which clipping can leave, are skipped.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk holds far fewer than u32::MAX vertices"
)]
fn emit_floor_points(
    map: &GameMap,
    points: &[Vec2],
    floor_y: f32,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    if points.len() < 3 {
        return;
    }
    let base_idx = scratch.positions.len() as u32;
    for &pos2 in points {
        let ao = compute_floor_ao(map, pos2.x, floor_y, pos2.y);
        scratch.positions.push([pos2.x, floor_y, pos2.y]);
        scratch.normals.push([0.0, 1.0, 0.0]);
        scratch.uv0.push([pos2.x, pos2.y]);
        scratch.uv1.push([ao, 0.0]);
    }
    stats.floor_vertices += points.len();

    for k in 1..points.len() - 1 {
        let doubled_area = (points[k] - points[0]).perp_dot(points[k + 1] - points[0]);
        if doubled_area.abs() < MIN_FLOOR_TRIANGLE_DOUBLED_AREA {
            continue;
        }
        scratch.indices.push(base_idx);
        scratch.indices.push(base_idx + (k + 1) as u32);
        scratch.indices.push(base_idx + k as u32);
        stats.floor_indices += 3;
    }
}

/// Twice the smallest area of an emitted floor triangle, in square world units. Marching
/// regions never come near it; clipped pieces can leave slivers below it.
const MIN_FLOOR_TRIANGLE_DOUBLED_AREA: f32 = 1e-6;

/// Emits the cliff walls of one threshold run `ta..=tb` of a dual cell: one quad strip per contour
/// segment, from the wall profiles at the segment's two edge midpoints; two strips meeting at the
/// mitred centre profile for a concave corner's segment.
///
/// In a dual cell with a ramp corner, a straight segment (through the centre) is split there:
/// a half on a ramp edge is dropped, because the ramp cell owns that edge (rule R2), and the
/// other half runs from its midpoint to the centre (rule R6).
fn emit_cliff_walls(
    cell: &DualCell,
    segments: &[ContourSegment],
    ta: i32,
    tb: i32,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    for &seg in segments {
        if let Some((rimmed, _)) = cell.split_ends(seg, tb) {
            // A straight contour whose ends differ in rim: two strips meeting at the junction
            // column at the centre (D-A3), in the segment's direction.
            let junction = cell.junction_profile(rimmed, ta, tb);
            let start = cell.midpoint_profile(seg.start, ta, tb);
            let end = cell.midpoint_profile(seg.end, ta, tb);
            emit_wall_strip(&start, &junction, scratch, stats);
            emit_wall_strip(&junction, &end, scratch, stats);
            continue;
        }
        if seg.through_centre {
            // A concave corner: two walls meeting at the mitred centre (plan D-3).
            let prof0 = cell.midpoint_profile(seg.start, ta, tb);
            let corner = cell.mitred_corner_profile(seg.start, seg.end, ta, tb);
            let prof1 = cell.midpoint_profile(seg.end, ta, tb);
            emit_wall_strip(&prof0, &corner, scratch, stats);
            emit_wall_strip(&corner, &prof1, scratch, stats);
            continue;
        }
        if cell.ramp_mask == 0 || !are_opposite(seg.start, seg.end) {
            let prof0 = cell.midpoint_profile(seg.start, ta, tb);
            let prof1 = cell.midpoint_profile(seg.end, ta, tb);
            emit_wall_strip(&prof0, &prof1, scratch, stats);
            continue;
        }
        let on_ramp = |m| cell.midpoint_suppressed(m);
        match (on_ramp(seg.start), on_ramp(seg.end)) {
            (true, true) => {}
            (true, false) => {
                let prof0 = cell.centre_profile(seg.end, ta, tb);
                let prof1 = cell.midpoint_profile(seg.end, ta, tb);
                emit_wall_strip(&prof0, &prof1, scratch, stats);
            }
            (false, true) => {
                let prof0 = cell.midpoint_profile(seg.start, ta, tb);
                let prof1 = cell.centre_profile(seg.start, ta, tb);
                emit_wall_strip(&prof0, &prof1, scratch, stats);
            }
            // A straight contour borders every quadrant, so a ramp corner puts one of its
            // halves on a ramp edge; whole is still the right wall if it ever does not.
            (false, false) => {
                let prof0 = cell.midpoint_profile(seg.start, ta, tb);
                let prof1 = cell.midpoint_profile(seg.end, ta, tb);
                emit_wall_strip(&prof0, &prof1, scratch, stats);
            }
        }
    }
}

/// Emits a wall quad strip between two wall profiles, with one vertex pair per distinct row height
/// of either profile (heights within `1e-4` merge), top to bottom. Degenerate triangles are
/// dropped. A strip needs at least two distinct heights.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk holds far fewer than u32::MAX vertices"
)]
fn emit_wall_strip(
    prof0: &[WallProfileRow],
    prof1: &[WallProfileRow],
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    // Collect descending unique row heights
    let mut heights: Vec<f32> = Vec::with_capacity(prof0.len() + prof1.len());
    for r in prof0.iter().chain(prof1) {
        if !heights.iter().any(|&h| (h - r.y).abs() < 1e-4) {
            heights.push(r.y);
        }
    }
    heights.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));

    if heights.len() < 2 {
        return;
    }
    stats.wall_segments += 1;
    let strip_base = scratch.positions.len() as u32;

    for &y_row in &heights {
        for row in [
            sample_profile_at_height(prof0, y_row),
            sample_profile_at_height(prof1, y_row),
        ] {
            scratch.positions.push([row.xz.x, row.y, row.xz.y]);
            scratch
                .normals
                .push([row.normal.x, row.normal.y, row.normal.z]);
            scratch.uv0.push([row.xz.x, row.xz.y]);
            scratch.uv1.push([row.ao, 0.0]);
        }
        stats.wall_vertices += 2;
    }

    for k in 0..heights.len() - 1 {
        let v0 = strip_base + (k * 2) as u32;
        let v1 = strip_base + (k * 2 + 1) as u32;
        let v2 = strip_base + ((k + 1) * 2 + 1) as u32;
        let v3 = strip_base + ((k + 1) * 2) as u32;

        let p0 = Vec3::from(scratch.positions[v0 as usize]);
        let p1 = Vec3::from(scratch.positions[v1 as usize]);
        let p2 = Vec3::from(scratch.positions[v2 as usize]);
        let p3 = Vec3::from(scratch.positions[v3 as usize]);

        let cross1 = (p1 - p0).cross(p2 - p0);
        if cross1.length_squared() > 1e-10 {
            scratch.indices.push(v0);
            scratch.indices.push(v1);
            scratch.indices.push(v2);
            stats.wall_indices += 3;
        }

        let cross2 = (p2 - p0).cross(p3 - p0);
        if cross2.length_squared() > 1e-10 {
            scratch.indices.push(v0);
            scratch.indices.push(v2);
            scratch.indices.push(v3);
            stats.wall_indices += 3;
        }
    }
}

/// A straight stretch of a ramp cell's edge on the ramp surface: a side edge carrying a guard
/// rail, or a half-edge carrying a wall.
#[derive(Debug, Clone, Copy)]
struct RampSide {
    /// Edge start on the ramp surface (world space).
    start: Vec3,
    /// Edge end on the ramp surface (world space).
    end: Vec3,
    /// Unit vector pointing out of the ramp across this edge.
    outward: Vec3,
    /// Unit vector pointing into the ramp across this edge.
    inward: Vec3,
}

/// Height difference in world units below which a ramp edge and the surface beside it count as
/// level, and no wall closes them.
const RAMP_STEP_EPSILON: f32 = 1e-4;

/// One half of an edge of a ramp cell (rule R2), in cell-local half-cell units: it runs from the
/// cell corner `corner` to the edge midpoint `mid`, and borders the cell at `neighbour_offset`.
/// Each half lies in the one dual cell centred on `corner`.
#[derive(Debug, Clone, Copy)]
struct RampHalfEdge {
    corner: (u8, u8),
    mid: (u8, u8),
    neighbour_offset: (i32, i32),
}

/// The eight half-edges of a ramp cell: south, east, north and west edge, two halves each.
const RAMP_HALF_EDGES: [RampHalfEdge; 8] = [
    RampHalfEdge {
        corner: (0, 0),
        mid: (1, 0),
        neighbour_offset: (0, -1),
    },
    RampHalfEdge {
        corner: (2, 0),
        mid: (1, 0),
        neighbour_offset: (0, -1),
    },
    RampHalfEdge {
        corner: (2, 0),
        mid: (2, 1),
        neighbour_offset: (1, 0),
    },
    RampHalfEdge {
        corner: (2, 2),
        mid: (2, 1),
        neighbour_offset: (1, 0),
    },
    RampHalfEdge {
        corner: (2, 2),
        mid: (1, 2),
        neighbour_offset: (0, 1),
    },
    RampHalfEdge {
        corner: (0, 2),
        mid: (1, 2),
        neighbour_offset: (0, 1),
    },
    RampHalfEdge {
        corner: (0, 2),
        mid: (0, 1),
        neighbour_offset: (-1, 0),
    },
    RampHalfEdge {
        corner: (0, 0),
        mid: (0, 1),
        neighbour_offset: (-1, 0),
    },
];

/// Section 2 of [`build_chunk_mesh`] for one ramp cell `(cx, cy)`: the sloped surface quad, the
/// walls on its half-edges (rule R2), then, on a cardinal ramp, a guard rail on each side edge
/// not shared with the same ramp run.
fn emit_ramp_cell(
    map: &GameMap,
    cx: u32,
    cy: u32,
    profile: RampProfile,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    let [p_bl, p_br, p_tr, p_tl] = emit_ramp_surface(map, cx, cy, profile, scratch, stats);
    let (Ok(cx_i), Ok(cy_i)) = (i32::try_from(cx), i32::try_from(cy)) else {
        return;
    };
    for half in RAMP_HALF_EDGES {
        emit_ramp_half_edge_wall(map, (cx_i, cy_i), profile, half, scratch, stats);
    }

    // Ramp side edges are parallel to the run's direction
    let (side1, side2) = match profile.dir {
        RampDir::North | RampDir::South => (
            // West edge (p_bl -> p_tl) facing -X
            (p_bl, p_tl, (-1, 0), Vec3::new(-1.0, 0.0, 0.0)),
            // East edge (p_br -> p_tr) facing +X
            (p_br, p_tr, (1, 0), Vec3::new(1.0, 0.0, 0.0)),
        ),
        RampDir::East | RampDir::West => (
            // South edge (p_bl -> p_br) facing -Z
            (p_bl, p_br, (0, -1), Vec3::new(0.0, 0.0, -1.0)),
            // North edge (p_tl -> p_tr) facing +Z
            (p_tl, p_tr, (0, 1), Vec3::new(0.0, 0.0, 1.0)),
        ),
        _ => return,
    };
    for (start, end, offset, outward) in [side1, side2] {
        let neighbour_same_run = match surface_class(map, cx_i + offset.0, cy_i + offset.1) {
            SurfaceClass::Ramp(n_prof) => {
                n_prof.dir == profile.dir
                    && n_prof.low_level == profile.low_level
                    && n_prof.index == profile.index
            }
            _ => false,
        };
        if !neighbour_same_run {
            let side = RampSide {
                start,
                end,
                outward,
                inward: -outward,
            };
            emit_guard_rail(&side, scratch, stats);
        }
    }
}

/// Emits the wall on one half-edge of ramp cell `cell` (rule R2) where the ramp's edge and the
/// surface beside it differ in height: a side wall facing out of the ramp where the edge is
/// higher, a flank wall facing into it where the neighbour is higher.
///
/// The surface beside a non-ramp neighbour is the dual grid's floor in the neighbour's quadrant
/// of the half-edge's dual cell ([`dual_floor_level_beside`], rule R3), so this wall and the
/// dual grid's floor meet exactly. Beside another ramp it is that ramp's own edge, and of the
/// two cells only the one whose half-edge midpoint is higher emits the wall between them.
#[expect(
    clippy::cast_precision_loss,
    reason = "map cell coordinates stay far below the range of f32"
)]
fn emit_ramp_half_edge_wall(
    map: &GameMap,
    cell: (i32, i32),
    profile: RampProfile,
    half: RampHalfEdge,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    let (dx, dy) = half.neighbour_offset;
    let neighbour = (cell.0 + dx, cell.1 + dy);
    let local = |h: i32| match h {
        0 => SimScalar::ZERO,
        1 => SimScalar::HALF,
        _ => SimScalar::ONE,
    };
    let edge_point = |(hx, hy): (u8, u8)| {
        let (hx, hy) = (i32::from(hx), i32::from(hy));
        Vec3::new(
            cell.0 as f32 + hx as f32 * 0.5,
            profile.height_at(local(hx), local(hy)).to_f32(),
            cell.1 as f32 + hy as f32 * 0.5,
        )
    };
    let start = edge_point(half.corner);
    let end = edge_point(half.mid);

    let beside = if let SurfaceClass::Ramp(other) = surface_class(map, neighbour.0, neighbour.1) {
        // The neighbour's edge at the same points, in its own cell-local coordinates.
        let other_at = |(hx, hy): (u8, u8)| {
            let (hx, hy) = (i32::from(hx) - 2 * dx, i32::from(hy) - 2 * dy);
            other.height_at(local(hx), local(hy)).to_f32()
        };
        let (other_start, other_end) = (other_at(half.corner), other_at(half.mid));
        if start.y + end.y <= other_start + other_end + 2.0 * RAMP_STEP_EPSILON {
            return;
        }
        (other_start, other_end)
    } else {
        // The dual cell centred on the half-edge's cell corner, and the neighbour's corner in it.
        let di = cell.0 + i32::from(half.corner.0 / 2);
        let dj = cell.1 + i32::from(half.corner.1 / 2);
        let (Ok(di_u), Ok(dj_u)) = (u32::try_from(di), u32::try_from(dj)) else {
            return;
        };
        let corner = match (neighbour.0 - (di - 1), neighbour.1 - (dj - 1)) {
            (0, 0) => 0,
            (1, 0) => 1,
            (1, 1) => 2,
            _ => 3,
        };
        let floor = cliff_level_height(dual_floor_level_beside(map, di_u, dj_u, corner));
        (floor, floor)
    };
    let outward = Vec3::new(dx as f32, 0.0, dy as f32);
    emit_ramp_step_wall([start, end], beside, outward, scratch, stats);
}

/// Emits the vertical wall between a ramp half-edge `edge` (start and end on the ramp surface)
/// and the surface beside it, at altitudes `beside` under the same two points: at each end from
/// the higher of the two down to the lower. It faces out of the ramp (`outward`) where the ramp
/// edge is the higher side and into the ramp where the neighbour is, and is skipped where the
/// two differ by no more than [`RAMP_STEP_EPSILON`].
#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk holds far fewer than u32::MAX vertices"
)]
fn emit_ramp_step_wall(
    edge: [Vec3; 2],
    beside: (f32, f32),
    outward: Vec3,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) {
    let [start, end] = edge;
    let step = (start.y - beside.0).abs().max((end.y - beside.1).abs());
    if step <= RAMP_STEP_EPSILON {
        return;
    }
    let facing = if start.y + end.y >= beside.0 + beside.1 {
        outward
    } else {
        -outward
    };
    let at = |p: Vec3, y: f32| Vec3::new(p.x, y, p.z);
    let top_start = at(start, start.y.max(beside.0));
    let top_end = at(end, end.y.max(beside.1));
    let bot_start = at(start, start.y.min(beside.0));
    let bot_end = at(end, end.y.min(beside.1));

    let wall_base = scratch.positions.len() as u32;
    push_side_vertex(scratch, top_start, facing, 1.0, 0.0);
    push_side_vertex(scratch, top_end, facing, 1.0, 0.0);
    push_side_vertex(scratch, bot_end, facing, WALL_FOOT_AO, 0.0);
    push_side_vertex(scratch, bot_start, facing, WALL_FOOT_AO, 0.0);

    // Orient wall triangles toward the lower side, emitting only non-degenerate triangles
    stats.wall_indices +=
        push_quad_oriented(&scratch.positions, &mut scratch.indices, wall_base, facing);

    stats.wall_vertices += 4;
}
/// Emits the sloped surface quad of ramp cell `(cx, cy)` at the simulation's authoritative corner
/// altitudes, and returns its corners `[bottom-left, bottom-right, top-right, top-left]` in world
/// space.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "map cell coordinates and chunk vertex counts stay far below the range of f32 and u32"
)]
fn emit_ramp_surface(
    map: &GameMap,
    cx: u32,
    cy: u32,
    profile: RampProfile,
    scratch: &mut MesherScratch,
    stats: &mut MeshStats,
) -> [Vec3; 4] {
    // Authoritative simulation surface altitudes at the 4 cell corners
    let h_bl = profile.height_at(SimScalar::ZERO, SimScalar::ZERO).to_f32();
    let h_br = profile.height_at(SimScalar::ONE, SimScalar::ZERO).to_f32();
    let h_tr = profile.height_at(SimScalar::ONE, SimScalar::ONE).to_f32();
    let h_tl = profile.height_at(SimScalar::ZERO, SimScalar::ONE).to_f32();

    let p_bl = Vec3::new(cx as f32, h_bl, cy as f32);
    let p_br = Vec3::new(cx as f32 + 1.0, h_br, cy as f32);
    let p_tr = Vec3::new(cx as f32 + 1.0, h_tr, cy as f32 + 1.0);
    let p_tl = Vec3::new(cx as f32, h_tl, cy as f32 + 1.0);

    let norm = ((p_tl - p_bl).cross(p_br - p_bl)).normalize();

    let corners = [p_bl, p_br, p_tr, p_tl];
    let base_idx = scratch.positions.len() as u32;
    for p in corners {
        let ao = compute_floor_ao(map, p.x, p.y, p.z);
        scratch.positions.push([p.x, p.y, p.z]);
        scratch.normals.push([norm.x, norm.y, norm.z]);
        scratch.uv0.push([p.x, p.z]);
        scratch.uv1.push([ao, 0.0]);
    }

    scratch.indices.push(base_idx);
    scratch.indices.push(base_idx + 2);
    scratch.indices.push(base_idx + 1);

    scratch.indices.push(base_idx);
    scratch.indices.push(base_idx + 3);
    scratch.indices.push(base_idx + 2);

    stats.ramp_vertices += 4;
    corners
}

/// Pushes one vertex with a horizontal normal `outward` (its Y component is dropped).
fn push_side_vertex(scratch: &mut MesherScratch, p: Vec3, outward: Vec3, ao: f32, emissive: f32) {
    scratch.positions.push([p.x, p.y, p.z]);
    scratch.normals.push([outward.x, 0.0, outward.z]);
    scratch.uv0.push([p.x, p.z]);
    scratch.uv1.push([ao, emissive]);
}

/// Emits a guard rail riding on a ramp side edge: an emissive top face (`uv1.y = 1`) inset by
/// [`RAIL_WIDTH`] toward the ramp at [`RAIL_HEIGHT`] above the edge, and an outer side face.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk holds far fewer than u32::MAX vertices"
)]
fn emit_guard_rail(side: &RampSide, scratch: &mut MesherScratch, stats: &mut MeshStats) {
    let (v_start, v_end, perp_dir) = (side.start, side.end, side.outward);
    let rail_base = scratch.positions.len() as u32;
    let in_offset = side.inward * RAIL_WIDTH;
    let up_offset = Vec3::Y * RAIL_HEIGHT;

    let p0 = v_start;
    let p1 = v_end;
    let p0_in = v_start + in_offset;
    let p1_in = v_end + in_offset;

    let t0 = p0 + up_offset;
    let t1 = p1 + up_offset;
    let t0_in = p0_in + up_offset;
    let t1_in = p1_in + up_offset;

    // Top face: flagged emissive with uv1.y = 1.0
    for p in [t0, t1, t1_in, t0_in] {
        scratch.positions.push([p.x, p.y, p.z]);
        scratch.normals.push([0.0, 1.0, 0.0]);
        scratch.uv0.push([p.x, p.z]);
        scratch.uv1.push([1.0, 1.0]);
    }
    push_quad_oriented(&scratch.positions, &mut scratch.indices, rail_base, Vec3::Y);

    // Outer side face: facing perp_dir
    let out_base = scratch.positions.len() as u32;
    for p in [t0, p0, p1, t1] {
        push_side_vertex(scratch, p, perp_dir, 1.0, 0.0);
    }
    push_quad_oriented(&scratch.positions, &mut scratch.indices, out_base, perp_dir);

    stats.rail_vertices += 8;
}

/// Updates a Bevy [`Mesh`] in place using data buffered inside [`MesherScratch`].
///
/// # Invariants
/// - Does not allocate new heap memory once the mesh attribute buffers have grown to capacity.
// PERFORMANCE RATIONALE:
// Why: Allocating new vertex vectors on every terrain edit induces memory fragmentation and GC pressure.
// What: We mutate existing `Float32x3` and `Float32x2` vertex attribute buffers in place via `attribute_mut`.
// Trade-off: None. Reusing existing vector capacities is zero-allocation steady-state.
pub fn apply_scratch_to_mesh(scratch: &MesherScratch, mesh: &mut Mesh) {
    if let Some(VertexAttributeValues::Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        v.clear();
        v.extend_from_slice(&scratch.positions);
    } else {
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, scratch.positions.clone());
    }

    if let Some(VertexAttributeValues::Float32x3(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL) {
        v.clear();
        v.extend_from_slice(&scratch.normals);
    } else {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, scratch.normals.clone());
    }

    if let Some(VertexAttributeValues::Float32x2(v)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        v.clear();
        v.extend_from_slice(&scratch.uv0);
    } else {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, scratch.uv0.clone());
    }

    if let Some(VertexAttributeValues::Float32x2(v)) = mesh.attribute_mut(ATTRIBUTE_UV_1) {
        v.clear();
        v.extend_from_slice(&scratch.uv1);
    } else {
        mesh.insert_attribute(ATTRIBUTE_UV_1, scratch.uv1.clone());
    }

    mesh.insert_indices(bevy::render::mesh::Indices::U32(scratch.indices.clone()));
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a failed test is a panic; each message states the invariant it relies on"
)]
mod tests {
    use super::*;
    use sim_map::grid::{CliffLevel, MapCell};

    /// A 4x4 map at `level`, with the cells of `ramps` turned into north-ascending ramp cells.
    fn map_with(level: u8, ramps: &[(u32, u32)]) -> GameMap {
        let mut map = GameMap::new(4, 4, MapCell::default_ground(CliffLevel(level)))
            .expect("invariant: 4x4 is a valid map size");
        for &(x, y) in ramps {
            let cell = map
                .cell_mut(x, y)
                .expect("invariant: the cell lies on the 4x4 map");
            cell.ramp = Some(RampDir::North);
        }
        map
    }

    fn set_level(map: &mut GameMap, x: u32, y: u32, level: u8) {
        map.cell_mut(x, y)
            .expect("invariant: the cell lies on the 4x4 map")
            .cliff_level = CliffLevel(level);
    }

    #[test]
    fn ramp_corner_takes_the_lowest_non_ramp_edge_neighbour() {
        // Dual cell (2, 2): corners (1,1) BL, (2,1) BR, (2,2) TR, (1,2) TL; TR is the ramp.
        let mut map = map_with(1, &[(2, 2)]);
        set_level(&mut map, 2, 1, 1);
        set_level(&mut map, 1, 2, 2);
        set_level(&mut map, 1, 1, 2);
        let (levels, ramp_mask) = dual_corner_levels(&map, 2, 2);
        assert_eq!(ramp_mask, 0b0100);
        assert_eq!(levels, [2, 1, 1, 2]);
    }

    #[test]
    fn ramp_corner_between_two_ramps_takes_its_diagonal() {
        // BR, TR and TL are ramps; TR's edge neighbours are ramps, so it takes BL's level.
        let mut map = map_with(1, &[(2, 1), (2, 2), (1, 2)]);
        set_level(&mut map, 1, 1, 3);
        let (levels, ramp_mask) = dual_corner_levels(&map, 2, 2);
        assert_eq!(ramp_mask, 0b1110);
        assert_eq!(levels, [3, 3, 3, 3]);
    }

    #[test]
    fn four_ramp_corners_classify_as_void() {
        let map = map_with(1, &[(1, 1), (2, 1), (2, 2), (1, 2)]);
        assert_eq!(dual_corner_levels(&map, 2, 2), ([-1; 4], 0b1111));
    }

    #[test]
    fn floor_beside_a_lone_corner_follows_its_neighbours() {
        // BL = 2 is lone against BR = 1 and TL = 1: the centre side of its quadrant is level 1.
        let mut map = map_with(1, &[]);
        set_level(&mut map, 1, 1, 2);
        assert_eq!(dual_floor_level_beside(&map, 2, 2, 0), 1);
        // With TL raised to 2 as well, BL is no longer lone: its quadrant is level 2 throughout.
        set_level(&mut map, 1, 2, 2);
        assert_eq!(dual_floor_level_beside(&map, 2, 2, 0), 2);
    }

    fn square() -> FloorPolygon {
        let mut polygon = FloorPolygon::EMPTY;
        for p in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            polygon.push(Vec2::new(p.0, p.1));
        }
        polygon
    }

    #[test]
    fn clip_keeps_the_inner_half_and_snaps_onto_the_line() {
        let half = square().clip(Vec2::new(1.0, 0.0), Vec2::ZERO);
        assert_eq!(
            half.points(),
            &[
                Vec2::new(-0.5, -0.5),
                Vec2::new(0.0, -0.5),
                Vec2::new(0.0, 0.5),
                Vec2::new(-0.5, 0.5),
            ]
        );
    }

    #[test]
    fn opposite_diagonal_clips_share_their_cut_vertices_bit_for_bit() {
        let mut polygon = FloorPolygon::EMPTY;
        for p in [(-0.5, -0.3), (0.4, -0.5), (0.5, 0.35), (-0.15, 0.5)] {
            polygon.push(Vec2::new(p.0, p.1));
        }
        let normal = Vec2::new(1.0, -1.0);
        let origin = Vec2::new(0.1, 0.0);
        let a = polygon.clip(normal, origin);
        let b = polygon.clip(-normal, origin);
        let on_line = |p: &&Vec2| ((p.x - origin.x) - (p.y - origin.y)).abs() < 1e-6;
        let mut cut_a: Vec<[u32; 2]> = a
            .points()
            .iter()
            .filter(on_line)
            .map(|p| [p.x.to_bits(), p.y.to_bits()])
            .collect();
        let mut cut_b: Vec<[u32; 2]> = b
            .points()
            .iter()
            .filter(on_line)
            .map(|p| [p.x.to_bits(), p.y.to_bits()])
            .collect();
        cut_a.sort_unstable();
        cut_b.sort_unstable();
        assert_eq!(cut_a.len(), 2);
        assert_eq!(cut_a, cut_b);
    }

    /// The cliff shapes the sweeps cover: the terrain plan's, the shipped catalog's (radius
    /// 0.125), and two smaller catalogs' (radii 0.085 and 0.06, the jitter capped by the
    /// setback).
    fn shapes() -> [CliffShape; 4] {
        [
            CliffShape::WIDEST,
            CliffShape::for_bodies(0.125),
            CliffShape::for_bodies(0.085),
            CliffShape::for_bodies(0.06),
        ]
    }

    /// Every pair of a shape of [`shapes`] and a point of `points`.
    fn with_shapes(points: impl Iterator<Item = Vec2>) -> Vec<(CliffShape, Vec2)> {
        let points: Vec<Vec2> = points.collect();
        shapes()
            .into_iter()
            .flat_map(|shape| points.iter().map(move |&p| (shape, p)))
            .collect()
    }

    /// The four axis directions a contour's `d` (high side to low side) can take.
    const AXIS_DIRECTIONS: [Vec2; 4] = [
        Vec2::new(1.0, 0.0),
        Vec2::new(-1.0, 0.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(0.0, -1.0),
    ];

    /// 64 edge midpoints for an edge whose low side is `d`: the coordinate along `d` is a cell
    /// edge (an integer), the other a cell centre (a half-integer), over an 8 x 8 grid, so the
    /// jitter hash takes 64 different keys.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the grid indices are below 8 and exact in f32"
    )]
    fn midpoints_across(d: Vec2) -> impl Iterator<Item = Vec2> {
        (0..64_u32).map(move |k| {
            let (i, j) = ((k % 8) as f32 * 3.0 + 1.0, (k / 8) as f32 * 5.0 + 2.0);
            if d.x == 0.0 {
                Vec2::new(i + 0.5, j)
            } else {
                Vec2::new(i, j + 0.5)
            }
        })
    }

    /// T-A (plan `2026-11-30-terrain-and-air-indicators` §5.1): on an edge whose low side is
    /// ground, no wall profile row lies on the low side of the edge, and the foot's toe is the
    /// edge midpoint bit for bit. The sweep covers void low corners too (`level_b = -1`), which
    /// are set back by the jitter's amplitude.
    ///
    /// Tolerance 0, derived: every row is `p + d·k` with `k <= 0` in exact arithmetic
    /// (`k = disp − setback`, `disp <= jitter <= ground setback`, every shape of [`shapes`]), and
    /// `f32` rounding
    /// is monotone, so `p.x + k <= p.x` for `d.x = 1` and `p.x − k >= p.x` for `d.x = −1`.
    #[test]
    fn wall_rows_never_cross_an_edge_towards_ground() {
        let mut failures = Vec::new();
        let mut checked = 0_usize;
        for level_a in 0..=4 {
            for level_b in -1..level_a {
                for ta in (level_b + 1)..=level_a {
                    for tb in ta..=level_a {
                        for d in AXIS_DIRECTIONS {
                            for (shape, p) in with_shapes(midpoints_across(d)) {
                                let rows = generate_wall_profile(
                                    p, d, shape, level_a, level_b, ta, tb, false,
                                );
                                for row in &rows {
                                    checked += 1;
                                    let across = (row.xz.x - p.x) * d.x + (row.xz.y - p.y) * d.y;
                                    if across > 0.0 {
                                        failures.push(format!(
                                            "levels {level_a}/{level_b} run {ta}..={tb} d {d} \
                                             p {p}: row at y {} lies {across} on the low side",
                                            row.y
                                        ));
                                    }
                                }
                                let foot = level_b >= 0 && level_b == ta - 1;
                                let toe = rows.last().map(|row| row.xz);
                                if foot
                                    && toe.map(|t| (t.x.to_bits(), t.y.to_bits()))
                                        != Some((p.x.to_bits(), p.y.to_bits()))
                                {
                                    failures.push(format!(
                                        "levels {level_a}/{level_b} run {ta}..={tb} d {d} p {p}: \
                                         toe at {toe:?}, not on the edge"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "the sweep checked no row");
        assert!(
            failures.is_empty(),
            "{} of {checked} rows or toes cross towards walkable ground, e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    /// T-A2: the jitter fits behind the setback, the premise of T-A and of plan
    /// `2026-11-30-terrain-and-air-indicators` D-1, for the widest shape and for every shape a
    /// catalog can give (Amendment 4, D-A1).
    #[test]
    fn jitter_amplitude_fits_behind_the_setback() {
        const { assert!(WALL_JITTER_AMPLITUDE <= FOOT_WIDTH) };
        for k in 1_u16..=400 {
            let r = f32::from(k) / 256.0;
            let shape = CliffShape::for_bodies(r);
            assert!(
                0.0 <= shape.jitter()
                    && shape.jitter() <= shape.ground_setback()
                    && shape.ground_setback() <= FOOT_WIDTH,
                "radius {r}: {shape:?}"
            );
        }
    }

    /// D-A1: the setback follows `min(FOOT_WIDTH, r/√2 − SETBACK_MARGIN)`, the jitter
    /// `min(WALL_JITTER_AMPLITUDE, setback)`; a body large enough keeps the terrain plan's
    /// constants bit for bit, and a catalog's shape comes from its smallest ground radius.
    #[test]
    fn cliff_shape_follows_the_smallest_body() {
        let larva = CliffShape::for_bodies(0.125);
        let expected = 0.125 * std::f32::consts::FRAC_1_SQRT_2 - SETBACK_MARGIN;
        assert_eq!(larva.ground_setback().to_bits(), expected.to_bits());
        assert_eq!(larva.jitter().to_bits(), WALL_JITTER_AMPLITUDE.to_bits());
        assert!((larva.ground_setback() - 0.0879).abs() < 1e-4);
        assert_eq!(CliffShape::for_bodies(0.3125), CliffShape::WIDEST);
        let small = CliffShape::for_bodies(0.06);
        assert_eq!(small.jitter().to_bits(), small.ground_setback().to_bits());
        // Just above `√2·(FOOT_WIDTH + SETBACK_MARGIN)`, past the rounding of the product.
        let wide = std::f32::consts::SQRT_2 * (FOOT_WIDTH + SETBACK_MARGIN) + 1e-5;
        for r in [wide, 0.32, 0.5, 2.0] {
            assert_eq!(CliffShape::for_bodies(r), CliffShape::WIDEST, "radius {r}");
        }
        assert_eq!(CliffShape::for_bodies(0.0).ground_setback(), 0.0);
        assert_eq!(CliffShape::for_bodies(f32::NAN).ground_setback(), 0.0);
        assert_eq!(CliffShape::default(), CliffShape::WIDEST);
    }

    // T-S2's table of 3x3 blocks moved with the predicate to `sim_map::diagonal` (unit test
    // `the_cut_follows_its_block`, plan `2026-12-02-diagonal-cliff-walkability` T-D1); the
    // fixture half stays in `tests/diagonal_cliff_tests.rs`.

    /// The four diagonal unit normals `(±1, ±1)/√2`.
    fn diagonal_normals() -> [Vec2; 4] {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        [
            Vec2::new(h, h),
            Vec2::new(-h, h),
            Vec2::new(-h, -h),
            Vec2::new(h, -h),
        ]
    }

    /// The pairs of low-side normals a junction can join (plan `2026-12-01-straight-diagonal-
    /// cliffs` D-3), named: a straight chamfer `(n, n)`, the 135° and 225° junctions of a chamfer
    /// and an axis wall (both orders), the 90° apex of two chamfers, and the square nook of two
    /// axis walls.
    fn junction_pairs() -> Vec<(&'static str, Vec2, Vec2)> {
        let mut pairs = Vec::new();
        for n in diagonal_normals() {
            pairs.push(("straight chamfer", n, n));
            for axis in [Vec2::new(n.x.signum(), 0.0), Vec2::new(0.0, n.y.signum())] {
                pairs.push(("chamfer to axis", n, axis));
                pairs.push(("axis to chamfer", axis, n));
            }
            pairs.push(("90° apex", n, n.perp()));
        }
        for d in AXIS_DIRECTIONS {
            pairs.push(("square nook", d, d.perp()));
        }
        pairs
    }

    /// 64 junction points: 32 dual-cell centres (integer coordinates) and 32 cell centres (half
    /// integers), so the jitter hash takes 64 different keys.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the grid indices are below 8 and exact in f32"
    )]
    fn junction_points() -> impl Iterator<Item = Vec2> {
        (0..64_u32).map(|k| {
            let base = Vec2::new((k % 8) as f32 * 3.0 + 1.0, (k / 8) as f32 * 5.0 + 2.0);
            if k % 2 == 0 {
                base
            } else {
                base + Vec2::splat(0.5)
            }
        })
    }

    /// T-A3 (plan `2026-12-01-straight-diagonal-cliffs` §4.1): every row of a junction's profile
    /// stays behind both of its walls' lines, rows other than the toe on a ground side by
    /// the shape's setback less its jitter; the toe is the junction point bit for bit; the mitre
    /// meets both normals at exactly 1, so a row's depth behind each line is its offset; and the
    /// square nook's mitre is `d₁ + d₂` bit for bit, so the terrain plan's corners do not move.
    ///
    /// Tolerances, derived. A row `p + m·k` is one multiply and one add per component on values
    /// below `M`, at most `2·ulp(M)` per component, and its projection onto a unit normal adds at
    /// most `√2` times that: `4·ulp(M)`. The mitre `(n₁ + n₂)/(1 + n₁·n₂)` is at most five
    /// roundings of values up to 2 per component, and its dot with a unit normal at most
    /// `8·ulp(2)`.
    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the largest coordinate's exponent is a small integer"
    )]
    fn junction_rows_stay_behind_both_lines() {
        let m_extent = junction_points()
            .map(|p| p.x.max(p.y))
            .fold(0.0_f32, f32::max);
        let ulp = |v: f32| 2.0_f64.powi(v.log2().floor() as i32 - 23);
        let row_tolerance = 4.0 * ulp(m_extent);
        let mitre_tolerance = 8.0 * ulp(2.0);

        let mut failures = Vec::new();
        let mut checked = 0_usize;
        for (name, n1, n2) in junction_pairs() {
            let m = chamfer_mitre(n1, n2);
            for n in [n1, n2] {
                let meet = f64::from(m.x) * f64::from(n.x) + f64::from(m.y) * f64::from(n.y);
                if (meet - 1.0).abs() > mitre_tolerance {
                    failures.push(format!("{name} {n1} {n2}: mitre {m} meets {n} at {meet}"));
                }
            }
            if name == "square nook"
                && (m.x.to_bits(), m.y.to_bits()) != ((n1 + n2).x.to_bits(), (n1 + n2).y.to_bits())
            {
                failures.push(format!("square nook {n1} {n2}: mitre {m} is not d1 + d2"));
            }
            let facing = (n1 + n2).normalize();
            for level_a in 0..=4 {
                for level_b in -1..level_a {
                    for ta in (level_b + 1)..=level_a {
                        for tb in ta..=level_a {
                            for (shape, p) in with_shapes(junction_points()) {
                                let behind = f64::from(shape.ground_setback() - shape.jitter());
                                let frame = ProfileFrame {
                                    p,
                                    offset: m,
                                    facing,
                                };
                                let rows = wall_profile_rows(
                                    frame, shape, level_a, level_b, ta, tb, false,
                                );
                                let foot = level_b >= 0 && level_b == ta - 1;
                                for (k, row) in rows.iter().enumerate() {
                                    checked += 1;
                                    let is_toe = foot && k + 1 == rows.len();
                                    let limit = if level_b >= 0 && !is_toe {
                                        -behind
                                    } else {
                                        0.0
                                    } + row_tolerance;
                                    for n in [n1, n2] {
                                        let depth = f64::from(n.x)
                                            * (f64::from(row.xz.x) - f64::from(p.x))
                                            + f64::from(n.y)
                                                * (f64::from(row.xz.y) - f64::from(p.y));
                                        if depth > limit {
                                            failures.push(format!(
                                                "{name} {n1} {n2} levels {level_a}/{level_b} run {ta}..={tb} p {p}: \
                                                 row {k} at y {} lies {depth} along {n} (limit {limit})",
                                                row.y
                                            ));
                                        }
                                    }
                                }
                                let toe = rows
                                    .last()
                                    .map(|row| (row.xz.x.to_bits(), row.xz.y.to_bits()));
                                if foot && toe != Some((p.x.to_bits(), p.y.to_bits())) {
                                    failures.push(format!(
                                        "{name} {n1} {n2} p {p}: toe is not the junction point"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "the sweep checked no row");
        assert!(
            failures.is_empty(),
            "{} of {checked} rows, toes or mitres fail, e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    /// D-A2 (Amendment 4, B-302): the rows of every threshold run of an edge are the whole
    /// edge's rows within the run's heights, bit for bit, and every run has a row at its top and
    /// at its bottom, so two dual cells that split the edge's run differently draw the same
    /// column.
    #[test]
    fn split_run_rows_are_the_whole_edge_profile_within_the_run() {
        let mut failures = Vec::new();
        let mut checked = 0_usize;
        for level_a in 0..=4 {
            for level_b in -1..level_a {
                for suppressed in [false, true] {
                    for d in AXIS_DIRECTIONS {
                        for (shape, p) in with_shapes(midpoints_across(d).take(16)) {
                            let frame = ProfileFrame {
                                p,
                                offset: d,
                                facing: d,
                            };
                            let whole = wall_profile_rows(
                                frame,
                                shape,
                                level_a,
                                level_b,
                                level_b + 1,
                                level_a,
                                suppressed,
                            );
                            for ta in (level_b + 1)..=level_a {
                                for tb in ta..=level_a {
                                    checked += 1;
                                    let (bottom, top) =
                                        (cliff_level_height(ta - 1), cliff_level_height(tb));
                                    let rows = wall_profile_rows(
                                        frame, shape, level_a, level_b, ta, tb, suppressed,
                                    );
                                    let expected: Vec<WallProfileRow> = whole
                                        .iter()
                                        .copied()
                                        .filter(|r| r.y >= bottom - 1e-4 && r.y <= top + 1e-4)
                                        .collect();
                                    let name = format!(
                                        "levels {level_a}/{level_b} run {ta}..={tb} \
                                         suppressed {suppressed} p {p}"
                                    );
                                    if rows != expected {
                                        failures.push(format!("{name}: rows differ"));
                                    }
                                    if rows.first().map(|r| r.y) != Some(top)
                                        || rows.last().map(|r| r.y) != Some(bottom)
                                    {
                                        failures.push(format!("{name}: no row at an end"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "the sweep checked no run");
        assert!(
            failures.is_empty(),
            "{} of {checked} runs fail, e.g.:\n{}",
            failures.len(),
            failures
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    /// The top row of a run and the floor vertex there share one expression
    /// ([`top_row_offset`]): rim top at the edge's top, the whole edge's canonical row below it,
    /// the edge itself on a ramp's edge.
    #[test]
    fn floor_vertex_is_the_top_row_of_its_run() {
        for level_a in 1..=4 {
            for level_b in -1..level_a {
                for suppressed in [false, true] {
                    for d in AXIS_DIRECTIONS {
                        for (shape, p) in with_shapes(midpoints_across(d).take(8)) {
                            for tb in (level_b + 1)..=level_a {
                                let frame = ProfileFrame {
                                    p,
                                    offset: d,
                                    facing: d,
                                };
                                let rows = wall_profile_rows(
                                    frame, shape, level_a, level_b, tb, tb, suppressed,
                                );
                                let k = top_row_offset(shape, p, level_a, level_b, tb, suppressed);
                                let top = rows.first().map(|r| r.xz);
                                assert_eq!(
                                    top.map(|v| (v.x.to_bits(), v.y.to_bits())),
                                    Some(((p + d * k).x.to_bits(), (p + d * k).y.to_bits())),
                                    "levels {level_a}/{level_b} tb {tb} suppressed {suppressed} p {p}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// A map whose dual cell `(2 + 4i, 2)` has corner levels `levels` (bottom-left,
    /// bottom-right, top-right, top-left) for each `i < copies`, everything else at level 0.
    fn map_of_dual_cells(levels: [u8; 4], copies: u32) -> GameMap {
        let mut map = GameMap::new(4 * copies + 4, 4, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: the size is a valid map size");
        for i in 0..copies {
            let x = 4 * i;
            for (k, (dx, dy)) in [(1, 1), (2, 1), (2, 2), (1, 2)].into_iter().enumerate() {
                set_level(&mut map, x + dx, dy, levels[k]);
            }
        }
        map
    }

    /// D-A3 (Amendment 4): a straight contour whose two high corners differ splits at a junction
    /// column at the dual cell's centre; the high floor is the 5-gon through its rim top, and its
    /// fan turns no triangle over, for every orientation, either rimmed end and every jitter the
    /// sweep's positions give.
    #[test]
    fn junction_floor_fans_from_the_rimless_corner() {
        let copies = 24;
        let mut checked = 0_usize;
        for rotation in 0..4 {
            for base in [[1, 2, 0, 0], [2, 1, 0, 0]] {
                let mut levels = base;
                levels.rotate_right(rotation);
                let map = map_of_dual_cells(levels, copies);
                for (shape, i) in shapes()
                    .into_iter()
                    .flat_map(|shape| (0..copies).map(move |i| (shape, i)))
                {
                    let mut scratch = MesherScratch::default();
                    let mut stats = MeshStats::default();
                    emit_dual_cell(&map, shape, 2 + 4 * i, 2, &mut scratch, &mut stats);
                    let floor_y = cliff_level_height(1);
                    let mut signed = 0.0_f32;
                    let mut total = 0.0_f32;
                    let mut on_level = 0_usize;
                    for t in scratch.indices.as_chunks::<3>().0 {
                        let [a, b, c] = t.map(|i| Vec3::from(scratch.positions[i as usize]));
                        if [a, b, c].iter().any(|v| v.y.to_bits() != floor_y.to_bits()) {
                            continue;
                        }
                        on_level += 1;
                        let area = (b - a).cross(c - a).y * 0.5;
                        signed += area;
                        total += area.abs();
                    }
                    checked += 1;
                    assert_eq!(
                        on_level, 3,
                        "levels {levels:?}: the 5-gon fans into 3 triangles"
                    );
                    assert!(
                        (total - signed.abs()).abs() < 1e-6,
                        "levels {levels:?} copy {i}: a fan triangle is turned over ({signed} of \
                         {total})"
                    );
                }
            }
        }
        assert_eq!(checked, 8 * 4 * copies as usize);
    }

    #[test]
    fn clipping_away_everything_leaves_an_empty_polygon() {
        let outside = square().clip(Vec2::new(-1.0, 0.0), Vec2::new(0.5, 0.0));
        assert!(outside.points().len() < 3);
    }
}
