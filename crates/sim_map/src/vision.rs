//! High-Ground Fog of War, Line-of-Sight Raycasting, and Watchtowers.
//!
//! This module implements `StarCraft` II-parity Fog of War visibility.
//! It enforces high-ground line-of-sight occlusion, low-ground spotter mechanics,
//! tall grass / smoke vent blockers, and neutral capturable watchtowers.
//!
//! A sight blocker hides all of itself from ground sources outside it: units outside a blocker
//! see none of it (Blizzard, *Game Guide: Map Elements*), while a unit inside sees its blocker
//! and out of it.
//!
//! Ground sight follows surface height. On flat terrain that reduces to comparing cliff levels.
//! On a ramp the observer's and target's heights vary continuously, so a unit at the foot of a
//! ramp cannot see its top, and one cresting it can see the plateau ahead.
//!
//! Detection is a plain circle of its own radius, which no terrain stops (owner answer Q0101
//! 2(b), plan `2026-11-24-owner-answers-cliff-and-vision` D-3): a source detects every cell whose
//! whole-cell offset from its own cell lies within its detection radius, up cliffs and into sight
//! blockers, whether or not the cell lies within its sight radius. A detected cell gives no
//! sight, so a concealed unit there is a target only where its player also sees it.
//!
//! # Invariants
//! Sight and detection radii above [`MAX_SIGHT_RADIUS_CELLS`] are rejected when maps and
//! catalogs load, so the clamp in [`PlayerVisionMap::apply_vision_source`] never shortens
//! authored data.

use crate::grid::{CellFlags, GameMap, Watchtower};
use sim_types::{MoverType, PlayerId, SimScalar, SimVec2, VisibilityState};
use std::sync::OnceLock;

// PERFORMANCE RATIONALE:
// Why: In a 400-unit battle, computing dynamic raycasts per unit every tick (25 Hz)
// generates over 100,000 ray queries per second, leading to high CPU usage and heap churn.
// What:
// 1. We precompute circular Bresenham ray offset tables indexed by integer sight radius, up to
//    `MAX_SIGHT_RADIUS_CELLS`. The table is built once, on first use.
// 2. Each PlayerVisionMap uses flat pre-allocated Vec<u16> sight counters and Vec<u8> state buffers.
// 3. Incrementing/decrementing sight counters avoids any heap allocations during simulation ticks.
// Trade-off: A static table of a few hundred kilobytes and a per-player map of three flat buffers,
// in exchange for deterministic, cache-friendly O(1) tile updates and zero per-tick heap allocations.

/// Largest sight radius in whole cells that vision can honour.
///
/// Long-range structures author sight above the common unit range, so this must stay at or above
/// the largest shipped value. Larger authored values are rejected at load, never shortened.
pub const MAX_SIGHT_RADIUS_CELLS: u32 = 32;
const MAX_PRECOMPUTED_RADIUS: usize = MAX_SIGHT_RADIUS_CELLS as usize;

/// Highest surface a ground observer can see above its own, in world units: half a cliff.
///
/// A plateau one cliff up stays hidden from level ground, while a ramp reveals itself and the
/// ground beyond as the observer climbs past its midpoint.
const MAX_UPHILL_SIGHT: SimScalar = SimScalar::from_raw(3 << 31);

/// Precomputed Bresenham rays for all integer radii up to `MAX_PRECOMPUTED_RADIUS`.
struct RayTable {
    /// Indexed by radius `R` (0..=`MAX_PRECOMPUTED_RADIUS`), each contains a list of rays.
    /// Each ray is a list of relative `(dx, dy)` cell offsets from origin.
    rays_by_radius: Vec<Vec<Vec<(i8, i8)>>>,
}

impl RayTable {
    fn new() -> Self {
        let mut rays_by_radius = Vec::with_capacity(MAX_PRECOMPUTED_RADIUS + 1);
        rays_by_radius.push(Vec::new()); // R = 0

        for r in 1..=MAX_SIGHT_RADIUS_CELLS {
            let r_i32 = i32::try_from(r).unwrap_or(i32::MAX);
            let max_r_sq = r_i32 * r_i32;
            let mut rays = Vec::new();

            // Perimeter points along the square [-r, r] x [-r, r]
            for x in -r_i32..=r_i32 {
                for y in -r_i32..=r_i32 {
                    if x.abs() == r_i32 || y.abs() == r_i32 {
                        let ray = Self::generate_bresenham_ray(x, y, max_r_sq);
                        if !ray.is_empty() {
                            rays.push(ray);
                        }
                    }
                }
            }

            rays_by_radius.push(rays);
        }

        Self { rays_by_radius }
    }

    fn generate_bresenham_ray(target_x: i32, target_y: i32, max_r_sq: i32) -> Vec<(i8, i8)> {
        let mut points = Vec::new();
        let dx = target_x.abs();
        let dy = target_y.abs();
        let sx = if target_x >= 0 { 1 } else { -1 };
        let sy = if target_y >= 0 { 1 } else { -1 };
        let mut err = dx - dy;
        let mut x = 0;
        let mut y = 0;

        loop {
            if x * x + y * y <= max_r_sq {
                // Offsets never exceed MAX_SIGHT_RADIUS_CELLS, which is far below i8::MAX.
                if let (Ok(step_x), Ok(step_y)) = (i8::try_from(x), i8::try_from(y)) {
                    points.push((step_x, step_y));
                }
            } else {
                break;
            }

            if x == target_x && y == target_y {
                break;
            }

            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                x += sx;
            }
            if e2 < dx {
                err += dx;
                y += sy;
            }
        }

        points
    }
}

static GLOBAL_RAY_TABLE: OnceLock<RayTable> = OnceLock::new();

fn get_ray_table() -> &'static RayTable {
    GLOBAL_RAY_TABLE.get_or_init(RayTable::new)
}

/// How one cast changes a vision map.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SightChange {
    /// Counts the source only; [`PlayerVisionMap::end_tick_update`] settles visibility afterward.
    Tally,
    /// Adds the source and settles each cell at once.
    Add,
    /// Takes the source back out and settles each cell at once.
    Remove,
}

/// Which counters one source raises on one cell.
#[derive(Clone, Copy)]
struct Reach {
    /// The cell lies within the source's sight circle.
    sees: bool,
    /// The cell lies within the source's detection circle.
    detects: bool,
}

/// Slots of a [`SightCache`]: a power of two, [`SIGHT_CACHE_BITS`] bits of a key's mix.
const SIGHT_CACHE_SLOTS: usize = 1 << SIGHT_CACHE_BITS;
const SIGHT_CACHE_BITS: u32 = 13;

/// All a sight cast reads besides the map's cells: two sources with one key see the same cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SightKey {
    /// The source's cell.
    center: (u32, u32),
    /// Whether the source looks over cliffs and into blockers.
    air: bool,
    /// The sight radius, world units.
    radius: SimScalar,
    /// The highest surface the source sees, world units: only a source on a ramp varies it
    /// inside one cell.
    ceiling: SimScalar,
}

impl SightKey {
    /// The key's slot, below [`SIGHT_CACHE_SLOTS`]. Which slot a key takes decides only what is
    /// remembered, never what is seen.
    fn slot(self) -> usize {
        const MIX: u64 = 0x9E37_79B9_7F4A_7C15;
        let cell = (u64::from(self.center.1) << 32) | u64::from(self.center.0);
        let mut mixed = (cell ^ u64::from(self.air)).wrapping_mul(MIX);
        for part in [self.radius.raw(), self.ceiling.raw()] {
            mixed = (mixed.rotate_left(29) ^ part.cast_unsigned()).wrapping_mul(MIX);
        }
        usize::try_from(mixed >> (u64::BITS - SIGHT_CACHE_BITS)).unwrap_or(0)
    }
}

/// One remembered cast: the indices of the cells it saw, each once.
#[derive(Debug, Clone, Default)]
struct SightSlot {
    key: Option<SightKey>,
    cells: Vec<u32>,
}

/// The map a [`SightCache`]'s casts were walked on, and the width their cell indices count by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CastOn {
    cell_revision: u64,
    map_size: (u32, u32),
    vision_width: u32,
}

/// The cells recent sight casts saw, so that an equal cast marks them without walking its rays
/// ([`PlayerVisionMap::add_vision_source_remembered`]).
///
/// One cache serves the vision maps of every player on one [`GameMap`]. It forgets everything
/// when the map's [`GameMap::cell_revision`] or size changes, and a cast it does not remember is
/// walked as before, so it never changes what a source sees. It must not be shared between two
/// maps: they may hold different cells under one revision.
// PERFORMANCE RATIONALE:
// Why: A source that changes its cell is cast twice, out of the old cell and into the new, and
//      each cast walked every ray: about 460 ray steps for 200 cells seen, 136 casts a tick in a
//      400-unit battle (15 % of the step). The removal repeats the walk that added the source,
//      and half the additions repeat one that another unit of the same cell made before.
// What: A table of 8192 slots, each the cell list of the last cast whose key mixed to it; a cast
//      whose key is in its slot marks the list instead of walking.
// Trade-off: Up to a list of cells a slot stays allocated (some megabytes in a long match), and
//      the lists are only as good as the key: `SightKey` must name everything a cast reads that
//      is not a cell of the map, and every edit of a cell must change the cell revision.
#[derive(Debug, Clone, Default)]
pub struct SightCache {
    cast_on: Option<CastOn>,
    slots: Vec<SightSlot>,
    remembered: u64,
    walked: u64,
}

impl SightCache {
    /// How many casts marked a remembered list and how many walked their rays, since the cache
    /// was made: `(remembered, walked)`.
    #[must_use]
    pub const fn casts(&self) -> (u64, u64) {
        (self.remembered, self.walked)
    }

    /// The slot of `key` for casts on `on`, after forgetting every cast walked on anything else.
    fn slot(&mut self, on: CastOn, key: SightKey) -> Option<&mut SightSlot> {
        if self.cast_on != Some(on) {
            self.cast_on = Some(on);
            for slot in &mut self.slots {
                slot.key = None;
            }
        }
        if self.slots.is_empty() {
            self.slots
                .resize_with(SIGHT_CACHE_SLOTS, SightSlot::default);
        }
        self.slots.get_mut(key.slot())
    }
}

/// Vision source query parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisionSource {
    /// World position of the observing unit.
    pub pos: SimVec2,
    /// Locomotion classification (Ground vs Air vs `CliffWalker`).
    pub mover_type: MoverType,
    /// Maximum sight radius in world units.
    pub sight_radius: SimScalar,
    /// Detection radius in world units, `ZERO` for a source that detects nothing. Detection is
    /// a plain circle of this radius, which no cliff or sight blocker stops, and it may be
    /// larger or smaller than the sight circle (5.0.14's `Detector11`-style `Detect`, plan
    /// `2026-11-23-vision-and-detection` D-2; owner answer Q0101 2(b)). A detected cell gives
    /// no sight: a concealed unit there is a target only where its player also sees it.
    pub detection_radius: SimScalar,
}

/// Whether `source` looks down on the ground: no cliff or sight blocker stops its rays.
const fn sees_from_above(source: &VisionSource) -> bool {
    matches!(source.mover_type, MoverType::Air | MoverType::CliffWalker)
}

/// The highest surface `source` sees from where it stands, world units.
fn sight_ceiling(map: &GameMap, source: &VisionSource) -> SimScalar {
    map.terrain_altitude_scalar(source.pos) + MAX_UPHILL_SIGHT
}

/// The sight a watchtower gives its controlling player.
#[must_use]
pub fn watchtower_source(tower: &Watchtower) -> VisionSource {
    VisionSource {
        pos: tower.pos,
        mover_type: MoverType::Air, // Elevated observation platform overlooks cliffs
        sight_radius: tower.reveal_radius,
        detection_radius: SimScalar::ZERO,
    }
}

/// Authoritative Fog of War map for a single player.
#[derive(Debug, Clone)]
pub struct PlayerVisionMap {
    width: u32,
    height: u32,
    /// Current visibility state per cell.
    states: Vec<VisibilityState>,
    /// Number of active allied vision sources currently seeing each cell.
    visible_counter: Vec<u16>,
    /// Number of active allied detectors currently revealing each cell.
    detector_counter: Vec<u16>,
    /// Generation counter to prevent multiple increments per single vision source.
    visited_in_source: Vec<u32>,
    /// Monotonically increasing generation ID for per-source deduplication.
    current_source_gen: u32,
    /// Counts full recounts, so an incremental owner can tell it no longer knows the contents.
    recount_revision: u64,
}

impl PlayerVisionMap {
    /// Creates a new Fog of War visibility map initialized to `VisibilityState::Unexplored`.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let size = (width as usize) * (height as usize);
        Self {
            width,
            height,
            states: vec![VisibilityState::Unexplored; size],
            visible_counter: vec![0; size],
            detector_counter: vec![0; size],
            visited_in_source: vec![0; size],
            current_source_gen: 0,
            recount_revision: 0,
        }
    }

    /// Changes whenever a full recount begins or fog is reset. Sources added incrementally before
    /// that are no longer accounted for.
    #[must_use]
    pub fn recount_revision(&self) -> u64 {
        self.recount_revision
    }

    /// Sets all cells on the map to `VisibilityState::Fogged` (competitive SC2 melee map terrain knowledge).
    pub fn set_all_fogged(&mut self) {
        self.recount_revision = self.recount_revision.wrapping_add(1);
        self.states.fill(VisibilityState::Fogged);
    }

    /// Width of the visibility map in 1x1 cells.
    #[must_use]
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height of the visibility map in 1x1 cells.
    #[must_use]
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Resets active tick sight counters before re-evaluating allied units.
    pub fn begin_tick_update(&mut self) {
        self.recount_revision = self.recount_revision.wrapping_add(1);
        self.visible_counter.fill(0);
        self.detector_counter.fill(0);
    }

    /// Evaluates line-of-sight for a single vision source and marks visible cells.
    ///
    /// Enforces:
    /// - High-ground occlusion for ground observers.
    /// - Height-based ramp visibility for ground observers: a surface is visible up to half a
    ///   cliff above the observer's own surface height.
    /// - `LoS` blocker smoke-vent occlusion.
    /// - Air observer elevation bypassing cliff occlusion.
    pub fn apply_vision_source(&mut self, map: &GameMap, source: &VisionSource) {
        self.cast(map, source, SightChange::Tally);
    }

    /// Adds a source outside the tick update, settling every cell it touches immediately.
    ///
    /// Together with [`Self::remove_vision_source`] this leaves the map exactly as a full recount
    /// would, provided the terrain has not changed since the removed source was added.
    pub fn add_vision_source(&mut self, map: &GameMap, source: &VisionSource) {
        self.cast(map, source, SightChange::Add);
    }

    /// Removes a source added earlier, settling every cell it touched immediately.
    pub fn remove_vision_source(&mut self, map: &GameMap, source: &VisionSource) {
        self.cast(map, source, SightChange::Remove);
    }

    /// [`Self::add_vision_source`], marking the cells `cache` remembers for an equal cast, or
    /// walking the rays and remembering what they saw. The map is left exactly as
    /// [`Self::add_vision_source`] leaves it.
    pub fn add_vision_source_remembered(
        &mut self,
        map: &GameMap,
        source: &VisionSource,
        cache: &mut SightCache,
    ) {
        self.cast_remembered(map, source, SightChange::Add, cache);
    }

    /// [`Self::remove_vision_source`] through `cache`, as
    /// [`Self::add_vision_source_remembered`].
    pub fn remove_vision_source_remembered(
        &mut self,
        map: &GameMap,
        source: &VisionSource,
        cache: &mut SightCache,
    ) {
        self.cast_remembered(map, source, SightChange::Remove, cache);
    }

    /// [`Self::cast`] with the sight pass taken from `cache` when it remembers the source's key.
    fn cast_remembered(
        &mut self,
        map: &GameMap,
        source: &VisionSource,
        change: SightChange,
        cache: &mut SightCache,
    ) {
        let Ok(center) = map.world_to_cell(source.pos) else {
            return;
        };
        let key = SightKey {
            center,
            air: sees_from_above(source),
            radius: source.sight_radius,
            ceiling: sight_ceiling(map, source),
        };
        let on = CastOn {
            cell_revision: map.cell_revision(),
            map_size: (map.width(), map.height()),
            vision_width: self.width,
        };
        match cache.slot(on, key) {
            Some(slot) if slot.key == Some(key) => {
                let sees = Reach {
                    sees: true,
                    detects: false,
                };
                for &cell in &slot.cells {
                    self.mark(cell as usize, sees, change);
                }
                cache.remembered += 1;
            }
            Some(slot) => {
                slot.key = None;
                slot.cells.clear();
                self.cast_sight(map, source, center, change, Some(&mut slot.cells));
                slot.key = Some(key);
                cache.walked += 1;
            }
            None => self.cast_sight(map, source, center, change, None),
        }
        self.cast_detection(map, center, source.detection_radius, change);
    }

    /// Records one source seeing the cell at `index` when `sees`, and detecting it when
    /// `detects`. `Remove` takes back exactly what `Add` or `Tally` counted with the same flags.
    #[inline]
    fn mark(&mut self, index: usize, reach: Reach, change: SightChange) {
        if change == SightChange::Remove {
            if reach.detects {
                self.detector_counter[index] = self.detector_counter[index].saturating_sub(1);
            }
            if reach.sees {
                self.visible_counter[index] = self.visible_counter[index].saturating_sub(1);
                if self.visible_counter[index] == 0
                    && self.states[index] == VisibilityState::Visible
                {
                    self.states[index] = VisibilityState::Fogged;
                }
            }
            return;
        }
        if reach.detects {
            self.detector_counter[index] = self.detector_counter[index].saturating_add(1);
        }
        if reach.sees {
            self.visible_counter[index] = self.visible_counter[index].saturating_add(1);
            if change == SightChange::Add {
                self.states[index] = VisibilityState::Visible;
            }
        }
    }

    /// Casts `source` in two passes, both depending only on its cell, radii and mover type:
    /// sight along the rays to the sight radius, under every cliff, ramp and blocker rule, and
    /// detection on the disc of the detection radius, which reads no terrain (owner answer Q0101
    /// 2(b), plan `2026-11-24-owner-answers-cliff-and-vision` D-3). `Remove` therefore takes back
    /// exactly what `Add` or `Tally` counted for the same source.
    fn cast(&mut self, map: &GameMap, source: &VisionSource, change: SightChange) {
        let Ok(center) = map.world_to_cell(source.pos) else {
            return;
        };
        self.cast_sight(map, source, center, change, None);
        self.cast_detection(map, center, source.detection_radius, change);
    }

    /// Marks detection on every map cell whose whole-cell offset from `center` lies within
    /// `radius` (world units), `center` included; nothing when `radius` is not positive. No
    /// terrain is read, and each offset is visited once, so no generation stamp is needed.
    fn cast_detection(
        &mut self,
        map: &GameMap,
        center: (u32, u32),
        radius: SimScalar,
        change: SightChange,
    ) {
        if radius <= SimScalar::ZERO {
            return;
        }
        // Radii above the table's are rejected at load (module invariants), so the clamp never
        // shortens authored data.
        let r = i32::try_from(
            radius
                .saturating_ceil()
                .saturating_to_u32()
                .min(MAX_SIGHT_RADIUS_CELLS),
        )
        .unwrap_or(0);
        let detect_sq = radius * radius;
        let detects = Reach {
            sees: false,
            detects: true,
        };
        for dy in -r..=r {
            for dx in -r..=r {
                // Whole cells, as the sight rays measure them.
                let dist_sq = i64::from(dx * dx + dy * dy);
                if (dist_sq << 32) > detect_sq.raw() {
                    continue;
                }
                if let Some((tx, ty)) = map.offset_cell(center, (dx, dy)) {
                    let index = (ty as usize) * (self.width as usize) + (tx as usize);
                    self.mark(index, detects, change);
                }
            }
        }
    }

    /// Walks `source`'s sight rays from cell `center` to its sight radius and marks the cells
    /// they reach as seen, stopping each ray at a cliff, ramp crest or sight blocker it may not
    /// see past. The index of each cell marked is pushed to `seen`, if given. Which cells are
    /// seen depends on the map's cells and on the source's [`SightKey`] alone.
    fn cast_sight(
        &mut self,
        map: &GameMap,
        source: &VisionSource,
        (center_x, center_y): (u32, u32),
        change: SightChange,
        mut seen: Option<&mut Vec<u32>>,
    ) {
        let Ok(center_cell) = map.cell(center_x, center_y) else {
            return;
        };

        let source_cliff = center_cell.cliff_level;
        let source_on_ramp = center_cell.ramp.is_some();
        let sight_ceiling = sight_ceiling(map, source);
        let is_air = sees_from_above(source);
        let source_in_blocker = center_cell.flags.contains(CellFlags::LOS_BLOCKER);

        let reach = source.sight_radius;
        let r_int =
            (reach.saturating_ceil().saturating_to_u32() as usize).min(MAX_PRECOMPUTED_RADIUS);
        let r_sq = reach * reach;
        let sees = Reach {
            sees: true,
            detects: false,
        };

        self.current_source_gen = self.current_source_gen.wrapping_add(1);
        if self.current_source_gen == 0 {
            self.visited_in_source.fill(0);
            self.current_source_gen = 1;
        }

        // Always reveal observer's own cell
        let center_idx = (center_y as usize) * (self.width as usize) + (center_x as usize);
        self.visited_in_source[center_idx] = self.current_source_gen;
        self.mark(center_idx, sees, change);
        if let Some(seen) = seen.as_deref_mut() {
            seen.push(center_y * self.width + center_x);
        }

        if r_int == 0 {
            return;
        }

        let table = get_ray_table();
        let rays = &table.rays_by_radius[r_int];

        for ray in rays {
            let mut in_blocker = source_in_blocker;

            for &(dx, dy) in ray {
                if dx == 0 && dy == 0 {
                    continue;
                }

                let Some((tx, ty)) =
                    map.offset_cell((center_x, center_y), (i32::from(dx), i32::from(dy)))
                else {
                    break;
                };

                // Whole cells, so this is exact, and far cheaper than scalar products per step.
                let dist_sq =
                    i64::from(i32::from(dx) * i32::from(dx) + i32::from(dy) * i32::from(dy));
                if (dist_sq << 32) > r_sq.raw() {
                    break;
                }

                let Ok(target_cell) = map.cell(tx, ty) else {
                    break;
                };

                // High-ground check. Between flat cells this is a cliff level comparison;
                // heights are only computed when the observer or target stands on a ramp.
                if !is_air {
                    let occluded = if target_cell.ramp.is_some() {
                        let surface = map
                            .cell_to_world_center(tx, ty)
                            .map(|center| map.terrain_altitude_scalar(center));
                        surface.map_or(true, |height| height > sight_ceiling)
                    } else if source_on_ramp {
                        target_cell.cliff_level.height_scalar() > sight_ceiling
                    } else {
                        target_cell.cliff_level > source_cliff
                    };
                    if occluded {
                        break;
                    }
                }

                // Line-of-sight blocker check: smoke vents and tall grass block ground vision.
                // "Units inside obstructing terrain can't be seen by units or structures on the
                // outside" (Blizzard, Game Guide: Map Elements), so a ground ray entering a
                // blocker from outside stops before its first cell (plan
                // `2026-11-23-vision-and-detection` D-3). A source inside sees its blocker and
                // out of it; a ray that has left the blocker stops at the next one. Air sources
                // and watchtowers see into blockers (owner answer Q0101 part 1, answered (a)).
                let target_is_blocker = target_cell.flags.contains(CellFlags::LOS_BLOCKER);
                if !is_air && !in_blocker && target_is_blocker {
                    break;
                }

                in_blocker = target_is_blocker;

                // Normal visible cell
                let t_idx = (ty as usize) * (self.width as usize) + (tx as usize);
                if self.visited_in_source[t_idx] != self.current_source_gen {
                    self.visited_in_source[t_idx] = self.current_source_gen;
                    self.mark(t_idx, sees, change);
                    if let Some(seen) = seen.as_deref_mut() {
                        seen.push(ty * self.width + tx);
                    }
                }
            }
        }
    }

    /// Evaluates vision for all neutral watchtowers controlled by `player`.
    pub fn apply_watchtowers(&mut self, map: &GameMap, player: PlayerId) {
        for tower in map.watchtowers() {
            if tower.controlling_player == Some(player) {
                self.apply_vision_source(map, &watchtower_source(tower));
            }
        }
    }

    /// Finalizes the tick vision update, transitioning visibility states.
    ///
    /// Cells with `visible_counter > 0` become `VisibilityState::Visible`.
    /// Cells previously `Visible` that drop to 0 transition to `VisibilityState::Fogged`.
    /// Cells previously `Unexplored` that were not seen remain `Unexplored`.
    pub fn end_tick_update(&mut self) {
        for (i, &count) in self.visible_counter.iter().enumerate() {
            if count > 0 {
                self.states[i] = VisibilityState::Visible;
            } else if self.states[i] == VisibilityState::Visible {
                self.states[i] = VisibilityState::Fogged;
            }
        }
    }

    /// Returns the current visibility state of cell `(cell_x, cell_y)`.
    #[must_use]
    pub fn visibility_at(&self, cell_x: u32, cell_y: u32) -> VisibilityState {
        if cell_x >= self.width || cell_y >= self.height {
            return VisibilityState::Unexplored;
        }
        let idx = (cell_y as usize) * (self.width as usize) + (cell_x as usize);
        self.states[idx]
    }

    /// Checks whether cell `(cell_x, cell_y)` is currently covered by detection.
    #[must_use]
    pub fn is_detected(&self, cell_x: u32, cell_y: u32) -> bool {
        if cell_x >= self.width || cell_y >= self.height {
            return false;
        }
        let idx = (cell_y as usize) * (self.width as usize) + (cell_x as usize);
        self.detector_counter[idx] > 0
    }

    /// Returns an immutable slice of all visibility states.
    #[must_use]
    pub fn states(&self) -> &[VisibilityState] {
        &self.states
    }

    /// Returns an immutable slice of active vision source counters.
    #[must_use]
    pub fn visible_counter(&self) -> &[u16] {
        &self.visible_counter
    }

    /// Returns an immutable slice of active detector counters.
    #[must_use]
    pub fn detector_counter(&self) -> &[u16] {
        &self.detector_counter
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::*;
    use crate::grid::{CliffLevel, MapCell};
    use crate::RampDir;

    fn source(x: i32, y: i32, is_detector: bool) -> VisionSource {
        VisionSource {
            pos: SimVec2::from_i32(x, y),
            mover_type: MoverType::Ground,
            sight_radius: SimScalar::from_i32(6),
            detection_radius: if is_detector {
                SimScalar::from_i32(6)
            } else {
                SimScalar::ZERO
            },
        }
    }

    fn terrain() -> crate::Result<GameMap> {
        let flat = MapCell::default_ground(CliffLevel(0));
        let mut map = GameMap::new(24, 24, flat)?;
        for x in 0..24 {
            map.cell_mut(x, 12)?.cliff_level = CliffLevel(1);
        }
        for y in 8..11 {
            let cell = map.cell_mut(9, y)?;
            cell.ramp = Some(RampDir::North);
            cell.flags |= CellFlags::RAMP;
        }
        Ok(map)
    }

    fn recount(map: &GameMap, sources: &[VisionSource]) -> PlayerVisionMap {
        let mut vision = PlayerVisionMap::new(map.width(), map.height());
        vision.set_all_fogged();
        vision.begin_tick_update();
        for source in sources {
            vision.apply_vision_source(map, source);
        }
        vision.end_tick_update();
        vision
    }

    #[test]
    fn moving_a_source_matches_a_full_recount() -> crate::Result<()> {
        let map = terrain()?;
        let (fixed, before, after) = (
            source(4, 4, true),
            source(9, 9, false),
            source(16, 18, true),
        );
        let mut incremental = recount(&map, &[fixed, before]);
        incremental.remove_vision_source(&map, &before);
        incremental.add_vision_source(&map, &after);

        // A recount that first saw `before` carries the same fog memory, then moves on.
        let mut full = recount(&map, &[fixed, before]);
        full.begin_tick_update();
        full.apply_vision_source(&map, &fixed);
        full.apply_vision_source(&map, &after);
        full.end_tick_update();

        assert_eq!(incremental.states(), full.states());
        assert_eq!(incremental.visible_counter(), full.visible_counter());
        assert_eq!(incremental.detector_counter(), full.detector_counter());
        Ok(())
    }

    /// The map with `source` added the plain way, and through `cache`.
    fn added(
        map: &GameMap,
        source: &VisionSource,
        cache: &mut SightCache,
    ) -> (PlayerVisionMap, PlayerVisionMap) {
        let mut walked = recount(map, &[]);
        walked.add_vision_source(map, source);
        let mut remembered = recount(map, &[]);
        remembered.add_vision_source_remembered(map, source, cache);
        (walked, remembered)
    }

    fn assert_same(walked: &PlayerVisionMap, remembered: &PlayerVisionMap, what: &str) {
        assert_eq!(remembered.states(), walked.states(), "{what}");
        assert_eq!(
            remembered.visible_counter(),
            walked.visible_counter(),
            "{what}"
        );
        assert_eq!(
            remembered.detector_counter(),
            walked.detector_counter(),
            "{what}"
        );
    }

    /// Every cell of the map, at more sight radii than the cache has slots for, cast twice: a
    /// remembered cast, one that pushed another out of its slot and one walked afresh all leave
    /// the map as the plain cast does, and taking a source out leaves it as it was.
    #[test]
    fn remembered_casts_leave_the_map_as_walked_ones() -> crate::Result<()> {
        let map = terrain()?;
        let mut cache = SightCache::default();
        let empty = recount(&map, &[]);
        let mut keys = 0;
        for round in 0..2 {
            for quarter in 4..20 {
                for cell in 0..24 * 24 {
                    let mut source = source(cell % 24, cell / 24, quarter % 3 == 0);
                    source.sight_radius = SimScalar::from_i32(quarter) / 4;
                    if quarter % 2 == 0 {
                        source.mover_type = MoverType::Air;
                    }
                    let what = format!("round {round}, radius {quarter}/4, cell {cell}");
                    let (walked, mut remembered) = added(&map, &source, &mut cache);
                    assert_same(&walked, &remembered, &what);
                    remembered.remove_vision_source_remembered(&map, &source, &mut cache);
                    assert_eq!(remembered.visible_counter(), empty.visible_counter());
                    assert_eq!(remembered.detector_counter(), empty.detector_counter());
                    keys += 1;
                }
            }
        }
        let (remembered, walked) = cache.casts();
        assert_eq!(remembered + walked, 2 * keys);
        assert!(keys / 2 > SIGHT_CACHE_SLOTS as u64, "slots are fought over");
        assert!(walked > keys / 2, "a key pushed out is walked again");
        assert!(remembered >= keys, "each removal follows its addition");
        Ok(())
    }

    /// The cache trusted blindly would see through a cliff raised after the cast it remembers.
    #[test]
    fn an_edited_map_forgets_its_remembered_casts() -> crate::Result<()> {
        let mut map = terrain()?;
        let watcher = source(4, 4, false);
        let mut cache = SightCache::default();
        let (before, _) = added(&map, &watcher, &mut cache);
        assert_eq!(cache.casts(), (0, 1));
        map.cell_mut(4, 6)?.cliff_level = CliffLevel(1);
        let (walked, remembered) = added(&map, &watcher, &mut cache);
        assert_ne!(
            walked.visible_counter(),
            before.visible_counter(),
            "the cliff hides cells"
        );
        assert_same(&walked, &remembered, "after the edit");
        assert_eq!(
            cache.casts(),
            (0, 2),
            "the cast before the edit is forgotten"
        );
        let (_, again) = added(&map, &watcher, &mut cache);
        assert_same(&walked, &again, "remembered after the edit");
        assert_eq!(cache.casts(), (1, 2));
        Ok(())
    }

    /// Two sources in one ramp cell at different heights see different cells, and the cache
    /// keeps them apart; so it does a ground and an air source of one cell.
    #[test]
    fn remembered_casts_tell_height_and_mover_apart() -> crate::Result<()> {
        let map = terrain()?;
        let at = |y_sixteenths: i32| VisionSource {
            pos: SimVec2::new(
                SimScalar::from_i32(9) + SimScalar::HALF,
                SimScalar::from_i32(y_sixteenths) / 16,
            ),
            ..source(9, 0, false)
        };
        let mut cache = SightCache::default();
        let mut differing = 0;
        for y in 8 * 16..11 * 16 - 1 {
            let (low, high) = (at(y), at(y + 1));
            let (walked_low, remembered_low) = added(&map, &low, &mut cache);
            let (walked_high, remembered_high) = added(&map, &high, &mut cache);
            assert_same(&walked_low, &remembered_low, "the lower source");
            assert_same(&walked_high, &remembered_high, "the higher source");
            let same_cell = map.world_to_cell(low.pos)? == map.world_to_cell(high.pos)?;
            if same_cell && walked_low.visible_counter() != walked_high.visible_counter() {
                differing += 1;
            }
        }
        assert!(differing > 0, "a step up a ramp cell shows more");
        let ground = source(4, 10, false);
        let air = VisionSource {
            mover_type: MoverType::Air,
            ..ground
        };
        let (walked_ground, remembered_ground) = added(&map, &ground, &mut cache);
        let (walked_air, remembered_air) = added(&map, &air, &mut cache);
        assert_ne!(
            walked_ground.visible_counter(),
            walked_air.visible_counter()
        );
        assert_same(&walked_ground, &remembered_ground, "ground");
        assert_same(&walked_air, &remembered_air, "air");
        Ok(())
    }

    #[test]
    fn a_recount_is_visible_to_an_incremental_owner() {
        let mut vision = PlayerVisionMap::new(8, 8);
        let start = vision.recount_revision();
        vision.begin_tick_update();
        assert_ne!(vision.recount_revision(), start);
    }
}
