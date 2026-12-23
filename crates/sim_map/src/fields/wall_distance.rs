//! The signed wall-distance field of the clean-room pipeline (plan
//! `2026-12-20-cleanroom-movement` §2.2, §4.1; design CR-§3.1, §3.5, §5).
//!
//! # Responsibility
//! For every point of a [`FineLattice`], the signed Euclidean distance to the nearest wall of a
//! [`WallMask`], in 1/64 world units: positive in the open, zero on a wall's boundary, negative
//! inside (minus the depth). Layer 1 uses it for passability (a disc of radius `r` fits where the
//! value is at least `r`), the cost field's wall term and the sphere trace; layer 5 projects
//! bodies out of terrain along its gradient ([`WallDistanceField::project_out`]).
//!
//! # Integer forms (plan §4.1)
//! - **Build:** two exact squared distance transforms ([`super::edt`]), one from the walls and
//!   one from the open points. An open point stores `⌊√(256·s)⌋` for its squared distance `s` in
//!   lattice steps (16 units per step); a wall point stores `−(⌊√(256·s′)⌋ − 16)` for its squared
//!   distance `s′` to the nearest open point, so a wall point next to the open is 0. Floors make
//!   every stored distance an underestimate by less than 1/64.
//! - **Crests (B-439, plan Amendment 24 (C8c)):** the build also takes the exact distance at the
//!   midpoint of every lattice edge to the walls, counting the segment between two 4-adjacent
//!   wall points as wall ([`super::edt`]'s midpoint pass, floored as above with 8 units per half
//!   step); beside a straight wall a midpoint is then exactly as far as its two ends. An edge between two open points is a **crest** when its midpoint is
//!   farther from the walls than both ends: the medial line of a passage runs between the two
//!   points, as in every axis-aligned gap an odd number of quarter cells wide. The field keeps
//!   each crest's excess over its higher end (at most 9 units, as the distance is 1-Lipschitz
//!   and floored). A gap of `2k` and one of `2k + 1` quarter cells both store `16k` at their
//!   best point; only the crest tells the wider one apart, whose midline holds `16k + 8`.
//! - **Diagonal crests (B-445):** the medial line of a passage between two 45° walls (the
//!   chamfers of two buildings set corner to corner) runs along the diagonal of the lattice
//!   cells, through points that are only diagonal neighbours. A cell whose centre is farther from
//!   the walls than both ends of one of its diagonals is a crest across that diagonal: the medial
//!   line runs along the other one. Its height is the smaller of the centre's distance and the
//!   other diagonal's two ends, less [`DIAGONAL_CREST_MARGIN`]: beside a 45° wall the distances
//!   are to wall points, not to the wall line, and a disc wider than the passage must not fit.
//!   The two ends of the crossed diagonal then stand for the centre, which joins the medial
//!   line's points orthogonally. The field keeps the height's excess over the higher crossed end.
//! - **Slanted sides (B-445):** a chamfer or another side of a placed shape that is not
//!   axis-aligned is wall between its lattice points too. The build lowers every open point's
//!   value, and every midpoint's distance, within [`SLANT_REACH`] of such a side to the exact
//!   floored distance to it.
//! - **Holder discs (B-441, plan Amendment 24 (C8c)):** a body on Hold Position is a disc,
//!   the one wall of a belief that is not lattice-aligned. Its interior points are walls of
//!   the mask, but the distance to those points overstates the distance to the disc by up to
//!   a lattice half-diagonal, so a believed gap between two holders could exceed the gap their
//!   bodies leave. [`WallDistanceField::build_with_holders`] therefore lowers every open
//!   point's value, and every edge midpoint's distance, within a reach of the disc to
//!   `⌊64·(|p − c| − r)⌋`, the exact floored distance to the disc (0 on its boundary). Every
//!   stored distance is then still an underestimate of the distance to the true walls, holders
//!   included, so a disc fits wherever the route believes it does, less the class tolerance.
//! - **Sample:** along each axis, the value on a cell edge is the linear interpolation of its two
//!   ends, or on a crest edge the piecewise-linear one through the ends and the midpoint; the
//!   two edges of the axis are then blended linearly across the cell, and the sample is the
//!   larger of the x-edge and the y-edge blend. With no crest on the cell both are the bilinear
//!   value, bit for bit. Weights are in 1/256 of a step, each rounded half up from the
//!   position's Q32.32 fraction, and the weighted sum is divided by 65 536 rounded half away
//!   from zero. On a cell with a diagonal crest the sample is also at least the interpolation
//!   over the four triangles between the cell's sides and its centre at the crest's height.
//!   Positions off the lattice clamp to its edge.
//! - **Gradient:** central differences of the sample, [`GRADIENT_PROBE`] either side. Zero in a
//!   corner or on a ridge of the field, where the escape direction falls back to the direction
//!   towards the previous position and then to the caller's fixed direction (CR-§5 hard part 5).
//!
//! # Invariants
//! - The field is a pure function of its mask and its holder discs (in any order: each disc
//!   only lowers values to a minimum).
//! - Distances are exact for walls made of lattice-aligned axis segments and points (cells,
//!   cliff edges, the border) and of placed shapes. Beside a 45° terrain wall (a diagonal cut or
//!   a bevel) the
//!   nearest wall *point* can be farther than the wall line, by at most `1/4 − 1/(4√2)` ≈ 0.073
//!   world units (under 5/64); `fields_tests.rs` pins that bound.
//! - Values saturate at ±[`WALL_DISTANCE_CAP`], beyond every distance a reader compares one with.
//!   A changed wall therefore changes the field only that far around it, which is what lets
//!   [`WallDistanceField::rebuild_changed`] equal a whole build.
//! - The sample equals the stored value at every lattice point and is continuous; on the midline
//!   of an axis-aligned gap it is the exact half width, between lattice points or not.

use std::collections::{BTreeMap, BTreeSet};

use sim_types::{SimScalar, SimVec2};

use super::belief::HolderStamp;
use super::edt::EdtScratch;
use super::lattice::{FineLattice, Slant, WallMask};
use super::{div_round_half_away, FieldError, WALL_UNITS_PER_STEP};

/// Half the central-difference baseline of the gradient: 1/8 world unit (half a lattice step),
/// as a raw Q32.32 offset. Long enough that the 1/64 quantisation of the sample rarely zeroes a
/// real slope, short enough to stay inside one or two lattice cells.
pub const GRADIENT_PROBE: SimScalar = SimScalar::from_raw(1 << 29);

/// The largest distance the field stores, 1/64 world units: 4 world units. Every reader compares
/// a value with a clearance, plus the cost field's wall fade and some slack, all well below it;
/// the sphere trace steps by it, and crosses the largest map in its bound of samples.
pub const WALL_DISTANCE_CAP: i32 = 4 * 64;

/// Lattice steps around a changed wall within which the field can change: the cap, and one step
/// for the crests, which a point shares with its neighbour.
const CHANGE_REACH: i64 = (WALL_DISTANCE_CAP / WALL_UNITS_PER_STEP) as i64 + 1;

/// Raw Q32.32 value of 1/64 world unit.
const WALL_UNIT_RAW: i64 = 1 << 26;

/// Raw Q32.32 value of half a lattice step: 1/8 world unit.
const HALF_STEP_RAW: i64 = 1 << 29;

/// Which rule produced an escape direction ([`WallDistanceField::escape_direction`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EscapeSource {
    /// The field's gradient was non-zero.
    Gradient,
    /// The gradient was zero; the direction points towards the previous position.
    TowardPrevious,
    /// The gradient was zero and the previous position coincides; the caller's fixed direction
    /// (plan §4.1: `SimAngle(id · 40503 mod 65536)`) was used.
    Fallback,
}

/// A unit direction out of terrain and the rule that chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EscapeDirection {
    /// Unit vector, world units.
    pub direction: SimVec2,
    /// The rule that produced it.
    pub source: EscapeSource,
}

/// The result of [`WallDistanceField::project_out`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Projection {
    /// Where the body ends, world units.
    pub position: SimVec2,
    /// Projection steps taken.
    pub steps: u32,
    /// Whether the end position has at least the requested clearance.
    pub cleared: bool,
}

/// Signed distance to the nearest wall at every lattice point, in 1/64 world units.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WallDistanceField {
    lattice: FineLattice,
    values: Vec<i16>,
    /// Crest excesses (module documentation, "Crests"), in 1/64 world units, 0 where the edge
    /// is no crest: the low nibble for the edge to the east neighbour, the high nibble for the
    /// edge to the north neighbour.
    // PERFORMANCE RATIONALE:
    // Why: The field is rebuilt whole on every belief change and kept per belief, on lattices
    // of up to a million points.
    // What: An excess is at most 9 units, so the two edges a point owns share one byte (four
    // bits each) instead of two `i16` midpoint distances.
    // Trade-off: A midpoint value is rebuilt from its ends and the nibble on every read.
    crests: Vec<u8>,
    /// Diagonal crest excesses in the same form, per cell by its low corner: the low nibble for
    /// the diagonal from the low to the high corner, the high nibble for the other one.
    diagonal_crests: Vec<u8>,
}

/// How far from a slanted side of a placed shape its exact distance replaces the distance to its
/// lattice points, 1/64 world units: 2 world units, beyond every clearance the field is compared
/// with. The two differ by at most `1/4 − 1/(4√2)` ≈ 0.073 world units.
const SLANT_REACH: i64 = 2 * 64;

/// How far a diagonal crest's height is kept below the distances it is read from, 1/64 world
/// units: less than [`super::components::CLEARANCE_TOLERANCE`], so an exact fit passes, and
/// enough that the shipped 0.375 radius does not fit the 1/√2 passage between two chamfers.
pub const DIAGONAL_CREST_MARGIN: i64 = 2;

/// The largest crest excess a nibble stores, 1/64 world units.
const CREST_NIBBLE_MAX: i64 = 15;

/// The points of `holder`'s disc and at most one step beside it.
fn disc_rect(holder: &HolderStamp) -> PointRect {
    let radius = i128::from(holder.radius.raw().max(0));
    let span = |c: i64| {
        let step = |raw: i128| i64::try_from((raw * 4) >> 32).unwrap_or(0);
        (
            step(i128::from(c) - radius),
            step(i128::from(c) + radius) + 1,
        )
    };
    let ((x0, x1), (y0, y1)) = (span(holder.centre.x.raw()), span(holder.centre.y.raw()));
    PointRect { x0, y0, x1, y1 }
}

/// The rectangles of everything that differs between `old` and `new`: wall points (one rectangle
/// per run of rows and columns of 16), slanted sides and holder discs.
fn changed_rects(
    old: (&WallMask, &[HolderStamp]),
    new: (&WallMask, &[HolderStamp]),
) -> Result<Vec<PointRect>, FieldError> {
    let lattice = new.0.lattice();
    let mut blocks: BTreeMap<(u32, u32), PointRect> = BTreeMap::new();
    old.0.for_each_changed_point(new.0, |index| {
        let (x, y) = lattice.coords(index);
        let point =
            PointRect::of_points((i64::from(x), i64::from(y)), (i64::from(x), i64::from(y)));
        blocks
            .entry((y / 16, x / 16))
            .and_modify(|rect| *rect = rect.union(point))
            .or_insert(point);
    })?;
    let mut rects: Vec<PointRect> = blocks.into_values().collect();
    let slants = |of: &WallMask| of.slants().iter().copied().collect::<BTreeSet<Slant>>();
    let (old_slants, new_slants) = (slants(old.0), slants(new.0));
    rects.extend(
        old_slants
            .symmetric_difference(&new_slants)
            .map(|&(a, b)| PointRect::of_points(a, b)),
    );
    let differs = |h: &&HolderStamp, others: &[HolderStamp]| !others.contains(h);
    rects.extend(old.1.iter().filter(|h| differs(h, new.1)).map(disc_rect));
    rects.extend(new.1.iter().filter(|h| differs(h, old.1)).map(disc_rect));
    Ok(rects)
}

/// A closed rectangle of lattice points (whole steps; it may reach off the lattice).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PointRect {
    pub(super) x0: i64,
    pub(super) y0: i64,
    pub(super) x1: i64,
    pub(super) y1: i64,
}

impl PointRect {
    fn of_points(a: (i64, i64), b: (i64, i64)) -> Self {
        Self {
            x0: a.0.min(b.0),
            y0: a.1.min(b.1),
            x1: a.0.max(b.0),
            y1: a.1.max(b.1),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    const fn grown(self, by: i64) -> Self {
        Self {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    fn clipped(self, last: (i64, i64)) -> Self {
        Self {
            x0: self.x0.clamp(0, last.0),
            y0: self.y0.clamp(0, last.1),
            x1: self.x1.clamp(0, last.0),
            y1: self.y1.clamp(0, last.1),
        }
    }

    const fn touches(self, other: Self) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    fn len(&self) -> usize {
        let side = |lo: i64, hi: i64| usize::try_from(hi - lo + 1).unwrap_or(0);
        side(self.x0, self.x1) * side(self.y0, self.y1)
    }

    /// `rects` with every two whose rebuild windows overlap much joined: joining pays while the
    /// joint window is no larger than the two.
    fn merged(mut rects: Vec<Self>) -> Vec<Self> {
        let cost = |rect: Self| rect.grown(2 * CHANGE_REACH).len();
        rects.sort_unstable();
        let mut out: Vec<Self> = Vec::new();
        for mut rect in rects {
            while let Some(at) = out
                .iter()
                .position(|&o| cost(o.union(rect)) <= cost(o) + cost(rect))
            {
                rect = rect.union(out.swap_remove(at));
            }
            out.push(rect);
        }
        out
    }
}

/// The arrays a holder disc or a slanted side lowers while the field is built
/// ([`WallDistanceField::lower`]).
struct LoweredOutputs<'a> {
    values: &'a mut [i16],
    east: &'a mut [u32],
    north: &'a mut [u32],
    centre: &'a mut [u32],
}

impl WallDistanceField {
    /// Builds the field of `mask` (module documentation, "Build").
    #[must_use]
    pub fn build(mask: &WallMask) -> Self {
        Self::build_with_holders(mask, &[], 0)
    }

    /// Builds the field of `mask` with the exact distance to each holder's disc (module
    /// documentation, "Holder discs", B-441) at every point and edge midpoint within `reach`
    /// (1/64 world units) of the disc. `mask` must already wall each holder's interior
    /// ([`WallMask::stamp_disc`] with the same radius), as [`super::BeliefPassability`]
    /// composes it. Pass as `reach` the largest distance any reader of the field compares a
    /// value with; beyond it the lattice distance to the stamped points stays.
    #[must_use]
    pub fn build_with_holders(mask: &WallMask, holders: &[HolderStamp], reach: i32) -> Self {
        let lattice = mask.lattice();
        let (columns, rows) = (lattice.width() as usize, lattice.height() as usize);
        let mut scratch = EdtScratch::new(columns, rows);
        let index = |p: usize| u32::try_from(p).unwrap_or(u32::MAX);
        let mut to_wall = vec![0_u32; lattice.len()];
        scratch.run(|p| mask.is_wall(index(p)), &mut to_wall);
        let empty = || vec![0_u32; lattice.len()];
        let (mut east, mut north, mut centre) = (empty(), empty(), empty());
        scratch.run_midpoints(
            |p| mask.is_wall(index(p)),
            &mut east,
            &mut north,
            &mut centre,
        );
        let mut to_open = vec![0_u32; lattice.len()];
        scratch.run(|p| !mask.is_wall(index(p)), &mut to_open);
        let step = u64::from(WALL_UNITS_PER_STEP.unsigned_abs());
        let (unreached, unreached_midpoint) =
            (scratch.unreached_square(), scratch.unreached_half_square());
        let cap = u64::from(WALL_DISTANCE_CAP.unsigned_abs());
        // `⌊√squared⌋` steps of `step` units, at most `limit`. Squares are compared first: most
        // points of an open map lie beyond the cap and need no root.
        let units = |squared: u32, unreached: u32, step: u64, limit: u64| {
            let square = u64::from(squared) * step * step;
            if squared >= unreached || square >= limit * limit {
                limit
            } else {
                square.isqrt()
            }
        };
        let stored = |units: u64| i16::try_from(units).unwrap_or(i16::MAX);
        let mut values: Vec<i16> = (0..lattice.len())
            .map(|p| {
                if mask.is_wall(index(p)) {
                    let depth = units(to_open[p], unreached, step, cap + step);
                    -stored(depth.saturating_sub(step))
                } else {
                    stored(units(to_wall[p], unreached, step, cap))
                }
            })
            .collect();
        let half = u64::from((WALL_UNITS_PER_STEP / 2).unsigned_abs());
        for squared in east
            .iter_mut()
            .chain(north.iter_mut())
            .chain(centre.iter_mut())
        {
            let distance = units(*squared, unreached_midpoint, half, cap);
            *squared = u32::try_from(distance).unwrap_or(u32::MAX);
        }
        let (mut east_units, mut north_units, mut centre_units) = (east, north, centre);
        let mut out = LoweredOutputs {
            values: &mut values,
            east: &mut east_units,
            north: &mut north_units,
            centre: &mut centre_units,
        };
        for &slant in mask.slants() {
            Self::apply_slant(mask, slant, &mut out);
        }
        for holder in holders {
            Self::apply_holder(mask, holder, reach, &mut out);
        }
        let crests = Self::crests(lattice, &values, &east_units, &north_units);
        let diagonal_crests = Self::diagonal_crests(lattice, &values, &centre_units);
        Self {
            lattice,
            values,
            crests,
            diagonal_crests,
        }
    }

    /// Brings this field, which is [`Self::build_with_holders`] of `old`, up to `new`, rebuilding
    /// only what the walls and holders that differ can change: the result equals
    /// [`Self::build_with_holders`] of `new`. `reach` is the one of both builds, at most
    /// [`WALL_DISTANCE_CAP`].
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when a mask covers another lattice.
    // PERFORMANCE RATIONALE:
    // Why: a belief changes with every building and every unit that starts, ends or dies on Hold
    // Position, once per player and route layer, and a whole build of a 96-cell map takes tens
    // of milliseconds.
    // What: no value is above the cap, so a changed wall changes nothing farther away than that.
    // Each group of near changes is rebuilt in a window twice as wide around it, by the whole
    // build itself on that part of the mask, and the inner half is copied back.
    // Trade-off: the window arithmetic here, and a cap that every reader must stay below.
    pub fn rebuild_changed(
        &mut self,
        old: (&WallMask, &[HolderStamp]),
        new: (&WallMask, &[HolderStamp]),
        reach: i32,
    ) -> Result<(), FieldError> {
        if self.lattice != new.0.lattice() {
            return Err(FieldError::LatticeMismatch);
        }
        let changes = PointRect::merged(changed_rects(old, new)?);
        let last = (
            i64::from(self.lattice.width()) - 1,
            i64::from(self.lattice.height()) - 1,
        );
        let windows: Vec<PointRect> = changes
            .iter()
            .map(|change| change.grown(2 * CHANGE_REACH).clipped(last))
            .collect();
        if windows.iter().map(PointRect::len).sum::<usize>() >= self.lattice.len() {
            *self = Self::build_with_holders(new.0, new.1, reach);
            return Ok(());
        }
        for (change, window) in changes.iter().zip(windows) {
            let mask = new.0.window(window)?;
            let offset = SimVec2::new(
                SimScalar::from_raw(window.x0 << 30),
                SimScalar::from_raw(window.y0 << 30),
            );
            let near = window.grown(i64::from(reach / WALL_UNITS_PER_STEP) + 1);
            let holders: Vec<HolderStamp> = new
                .1
                .iter()
                .filter(|h| disc_rect(h).touches(near))
                .map(|h| HolderStamp {
                    centre: h.centre - offset,
                    ..*h
                })
                .collect();
            let part = Self::build_with_holders(&mask, &holders, reach);
            self.copy_part(&part, window, change.grown(CHANGE_REACH).clipped(last));
        }
        Ok(())
    }

    /// Copies the points of `inner` from `part`, the field of the points of `window`.
    fn copy_part(&mut self, part: &Self, window: PointRect, inner: PointRect) {
        let at = |v: i64| usize::try_from(v).unwrap_or(0);
        let (width, part_width) = (self.lattice.width() as usize, part.lattice.width() as usize);
        let count = at(inner.x1 - inner.x0 + 1);
        for y in inner.y0..=inner.y1 {
            let to = at(y) * width + at(inner.x0);
            let from = at(y - window.y0) * part_width + at(inner.x0 - window.x0);
            let (to, from) = (to..to + count, from..from + count);
            self.values[to.clone()].copy_from_slice(&part.values[from.clone()]);
            self.crests[to.clone()].copy_from_slice(&part.crests[from.clone()]);
            self.diagonal_crests[to].copy_from_slice(&part.diagonal_crests[from]);
        }
    }

    /// Lowers the values and midpoint distances within `reach` of `holder`'s disc to the exact
    /// distance to the disc (module documentation, "Holder discs").
    fn apply_holder(
        mask: &WallMask,
        holder: &HolderStamp,
        reach: i32,
        out: &mut LoweredOutputs<'_>,
    ) {
        let lattice = mask.lattice();
        let (width, height) = (i128::from(lattice.width()), i128::from(lattice.height()));
        let radius = i128::from(holder.radius.raw().max(0));
        let reach_raw = i128::from(reach.max(0)) << 26;
        // Half-step coordinates: point (x, y) is (2x, 2y), the east edge's midpoint (2x + 1, 2y).
        let span = |c: i64, points: i128| {
            let lo = ((i128::from(c) - radius - reach_raw) * 8) >> 32;
            let hi = (((i128::from(c) + radius + reach_raw) * 8) >> 32) + 1;
            (lo.max(0), hi.min(2 * (points - 1)))
        };
        let (cx, cy) = (holder.centre.x.raw(), holder.centre.y.raw());
        let ((x0, x1), (y0, y1)) = (span(cx, width), span(cy, height));
        for hy in y0..=y1 {
            for hx in x0..=x1 {
                let (dx, dy) = ((hx << 29) - i128::from(cx), (hy << 29) - i128::from(cy));
                let squared = u128::try_from(dx * dx + dy * dy).unwrap_or(u128::MAX);
                let distance = i128::try_from(squared.isqrt()).unwrap_or(i128::MAX);
                let units = (distance - radius) >> 26;
                if units > i128::from(reach) {
                    continue;
                }
                let units = u32::try_from(units.max(0)).unwrap_or(0);
                let half = |h: i128| i64::try_from(h).unwrap_or(0);
                Self::lower(mask, out, (half(hx), half(hy)), units);
            }
        }
    }

    /// Lowers the value or midpoint distance at half-step coordinates `(hx, hy)` (on the
    /// lattice) to at most `units`, 1/64 world units. Wall points of `mask` keep their depth.
    fn lower(mask: &WallMask, out: &mut LoweredOutputs<'_>, (hx, hy): (i64, i64), units: u32) {
        let width = i64::from(mask.lattice().width());
        let Ok(p) = usize::try_from((hy / 2) * width + hx / 2) else {
            return;
        };
        match (hx % 2, hy % 2) {
            (0, 0) => {
                if !mask.is_wall(u32::try_from(p).unwrap_or(u32::MAX)) {
                    let lowered = i16::try_from(units).unwrap_or(i16::MAX);
                    out.values[p] = out.values[p].min(lowered);
                }
            }
            (1, 1) => out.centre[p] = out.centre[p].min(units),
            (1, _) => out.east[p] = out.east[p].min(units),
            _ => out.north[p] = out.north[p].min(units),
        }
    }

    /// Lowers the values and midpoint distances within [`SLANT_REACH`] of the slanted side
    /// `slant` to the exact distance to it (module documentation, "Slanted sides").
    fn apply_slant(mask: &WallMask, (a, b): Slant, out: &mut LoweredOutputs<'_>) {
        let lattice = mask.lattice();
        // Half-step coordinates, eight distance units each.
        let half_unit = i64::from(WALL_UNITS_PER_STEP / 2);
        let reach = SLANT_REACH / half_unit;
        let ((ax, ay), (bx, by)) = ((2 * a.0, 2 * a.1), (2 * b.0, 2 * b.1));
        let span = |p: i64, q: i64, points: u32| {
            let last = 2 * (i64::from(points) - 1);
            (p.min(q) - reach).max(0)..=(p.max(q) + reach).min(last)
        };
        let (dx, dy) = (bx - ax, by - ay);
        let length_squared = dx * dx + dy * dy;
        for hy in span(ay, by, lattice.height()) {
            for hx in span(ax, bx, lattice.width()) {
                let (px, py) = (hx - ax, hy - ay);
                let along = px * dx + py * dy;
                // The squared distance times 64 units² per half step².
                let scale = half_unit * half_unit;
                let squared = if along <= 0 {
                    scale * (px * px + py * py)
                } else if along >= length_squared {
                    scale * ((hx - bx).pow(2) + (hy - by).pow(2))
                } else {
                    scale * (px * dy - py * dx).pow(2) / length_squared
                };
                let units = squared.isqrt();
                if units <= SLANT_REACH {
                    Self::lower(mask, out, (hx, hy), u32::try_from(units).unwrap_or(0));
                }
            }
        }
    }

    /// The crest byte of every point (module documentation, "Crests") from the stored values
    /// and the floored midpoint distances (1/64 world units, capped as the values are) of every
    /// point's east and north edge.
    fn crests(lattice: FineLattice, values: &[i16], east: &[u32], north: &[u32]) -> Vec<u8> {
        let (width, height) = (lattice.width() as usize, lattice.height() as usize);
        let excess = |p: usize, q: usize, midpoint: u32| -> u8 {
            let (a, b) = (i64::from(values[p]), i64::from(values[q]));
            if a <= 0 || b <= 0 {
                return 0;
            }
            let midpoint = i64::from(midpoint);
            u8::try_from((midpoint - a.max(b)).clamp(0, CREST_NIBBLE_MAX)).unwrap_or(0)
        };
        (0..values.len())
            .map(|p| {
                let (x, y) = (p % width, p / width);
                let e = if x + 1 < width {
                    excess(p, p + 1, east[p])
                } else {
                    0
                };
                let n = if y + 1 < height {
                    excess(p, p + width, north[p])
                } else {
                    0
                };
                e | (n << 4)
            })
            .collect()
    }

    /// The diagonal crest byte of every cell (module documentation, "Diagonal crests") from the
    /// stored values and the floored distance of every cell's centre (1/64 world units, capped as
    /// the values are).
    fn diagonal_crests(lattice: FineLattice, values: &[i16], centre: &[u32]) -> Vec<u8> {
        let (width, height) = (lattice.width() as usize, lattice.height() as usize);
        let excess = |crossed: (usize, usize), along: (usize, usize), centre: u32| -> u8 {
            let value = |p: usize| i64::from(values[p]);
            let corners = [crossed.0, crossed.1, along.0, along.1];
            if corners.iter().any(|&p| value(p) <= 0) {
                return 0;
            }
            let height = i64::from(centre).min(value(along.0)).min(value(along.1));
            let above = height - DIAGONAL_CREST_MARGIN - value(crossed.0).max(value(crossed.1));
            u8::try_from(above.clamp(0, CREST_NIBBLE_MAX)).unwrap_or(0)
        };
        (0..values.len())
            .map(|p| {
                let (x, y) = (p % width, p / width);
                if x + 1 >= width || y + 1 >= height {
                    return 0;
                }
                let rising = (p, p + width + 1);
                let falling = (p + 1, p + width);
                excess(rising, falling, centre[p]) | (excess(falling, rising, centre[p]) << 4)
            })
            .collect()
    }

    /// The crest excess of a diagonal of the cell whose low corner is `index`: the one from the
    /// low to the high corner, or the `falling` one, 1/64 world units; 0 where it is no crest.
    fn diagonal_crest(&self, index: u32, falling: bool) -> i64 {
        let byte = self
            .diagonal_crests
            .get(index as usize)
            .copied()
            .unwrap_or(0);
        i64::from(if falling { byte >> 4 } else { byte & 0x0F })
    }

    /// The crest excess of the edge from `index` to its east (`north == false`) or north
    /// neighbour, 1/64 world units; 0 off the lattice or where the edge is no crest.
    fn crest(&self, index: u32, north: bool) -> i64 {
        let byte = self.crests.get(index as usize).copied().unwrap_or(0);
        i64::from(if north { byte >> 4 } else { byte & 0x0F })
    }

    /// The crest edge or crossed cell diagonal ending at point `index` with the largest midpoint
    /// value: that value (1/64 world units) and its direction from the point in lattice steps.
    /// `None` where none ends at the point. Ties keep the first of east, west, north, south, then
    /// north-east, north-west, south-east, south-west.
    fn best_crest(&self, index: u32) -> Option<(i64, (i64, i64))> {
        let w = self.lattice.width();
        let (x, y) = (index % w, index / w);
        let mut best: Option<(i64, (i64, i64))> = None;
        let mut edge = |from: u32, to: u32, excess: i64, direction: (i64, i64)| {
            if excess > 0 {
                let middle = i64::from(self.value(from)).max(i64::from(self.value(to))) + excess;
                if best.is_none_or(|(value, _)| middle > value) {
                    best = Some((middle, direction));
                }
            }
        };
        if x + 1 < w {
            edge(index, index + 1, self.crest(index, false), (1, 0));
        }
        if x > 0 {
            edge(index - 1, index, self.crest(index - 1, false), (-1, 0));
        }
        let up = y + 1 < self.lattice.height();
        if up {
            edge(index, index + w, self.crest(index, true), (0, 1));
        }
        if y > 0 {
            edge(index - w, index, self.crest(index - w, true), (0, -1));
        }
        if up && x + 1 < w {
            let excess = self.diagonal_crest(index, false);
            edge(index, index + w + 1, excess, (1, 1));
        }
        if up && x > 0 {
            let excess = self.diagonal_crest(index - 1, true);
            edge(index, index + w - 1, excess, (-1, 1));
        }
        if y > 0 && x + 1 < w {
            let excess = self.diagonal_crest(index - w, true);
            edge(index, index - w + 1, excess, (1, -1));
        }
        if y > 0 && x > 0 {
            let excess = self.diagonal_crest(index - w - 1, false);
            edge(index, index - w - 1, excess, (-1, -1));
        }
        best
    }

    /// The largest exact wall distance at point `index` or at the midpoint of a crest edge that
    /// ends there (module documentation, "Crests"), 1/64 world units: the stored value where no
    /// crest edge ends at the point. Passability reads it ([`super::RadiusClass::passable`]): a
    /// disc fits on the midline of an odd-width gap, between the two points that flank it.
    #[must_use]
    pub fn passage_value(&self, index: u32) -> i32 {
        let here = i64::from(self.value(index));
        let best = self
            .best_crest(index)
            .map_or(here, |(middle, _)| middle.max(here));
        i32::try_from(best).unwrap_or(i32::MAX)
    }

    /// Where a body routed through point `index` stands, world units: the point itself when its
    /// stored value is at least `clearance` (1/64 world units) or no crest edge ending there is
    /// higher, else the midpoint of its highest crest edge. A point that lacks the clearance but
    /// borders a crest ([`Self::passage_value`]) stands for that midpoint: the route aims there,
    /// on the midline where the disc fits, not at the point an eighth of a unit beside it.
    #[must_use]
    pub fn passage_position(&self, index: u32, clearance: i32) -> SimVec2 {
        let at = self.lattice.position(index);
        let here = i64::from(self.value(index));
        if here >= i64::from(clearance) {
            return at;
        }
        match self.best_crest(index) {
            Some((middle, (dx, dy))) if middle > here => {
                let half = HALF_STEP_RAW;
                at + SimVec2::new(
                    SimScalar::from_raw(dx * half),
                    SimScalar::from_raw(dy * half),
                )
            }
            _ => at,
        }
    }

    /// The lattice the field covers.
    #[must_use]
    pub const fn lattice(&self) -> FineLattice {
        self.lattice
    }

    /// The stored value at point `index`, 1/64 world units; a point off the lattice reads as
    /// deep inside a wall (`i16::MIN`).
    #[must_use]
    pub fn value(&self, index: u32) -> i16 {
        self.values.get(index as usize).copied().unwrap_or(i16::MIN)
    }

    /// Bilinear signed wall distance at world position `pos`, in 1/64 world units (module
    /// documentation, "Sample").
    #[must_use]
    pub fn sample(&self, pos: SimVec2) -> i32 {
        let (x0, wx) = Self::axis(pos.x.raw(), self.lattice.width());
        let (y0, wy) = Self::axis(pos.y.raw(), self.lattice.height());
        let w = self.lattice.width();
        let index = |x: u32, y: u32| y * w + x;
        let at = |x: u32, y: u32| i64::from(self.value(index(x, y)));
        let (v00, v10, v01, v11) = (
            at(x0, y0),
            at(x0 + 1, y0),
            at(x0, y0 + 1),
            at(x0 + 1, y0 + 1),
        );
        let lower = Self::edge(v00, v10, self.crest(index(x0, y0), false), wx);
        let upper = Self::edge(v01, v11, self.crest(index(x0, y0 + 1), false), wx);
        let along_x = lower * (256 - wy) + upper * wy;
        let left = Self::edge(v00, v01, self.crest(index(x0, y0), true), wy);
        let right = Self::edge(v10, v11, self.crest(index(x0 + 1, y0), true), wy);
        let along_y = left * (256 - wx) + right * wx;
        let mut best = along_x.max(along_y);
        let cell = index(x0, y0);
        for (falling, a, b) in [(false, v00, v11), (true, v10, v01)] {
            let excess = self.diagonal_crest(cell, falling);
            if excess > 0 {
                let tent = Self::tent([v00, v10, v01, v11], a.max(b) + excess, (wx, wy));
                best = best.max(tent);
            }
        }
        i32::try_from(div_round_half_away(best, 65_536)).unwrap_or(i32::MIN)
    }

    /// The interpolation over a cell's four triangles at weights `(u, v)` (1/256 along x and y),
    /// times 65 536: `centre` at the cell's middle, `[v00, v10, v01, v11]` at its corners.
    fn tent([v00, v10, v01, v11]: [i64; 4], centre: i64, (u, v): (i64, i64)) -> i64 {
        // The triangle is that of the nearest side; `d` is the distance from it and `s` runs
        // along it from corner `a` to corner `b`.
        let sides = [
            (v, u, v00, v10),
            (256 - v, u, v01, v11),
            (u, v, v00, v01),
            (256 - u, v, v10, v11),
        ];
        sides
            .into_iter()
            .min_by_key(|&(d, ..)| d)
            .map_or(0, |(d, s, a, b)| {
                256 * (centre * 2 * d + a * (256 - s - d) + b * (s - d))
            })
    }

    /// The value at weight `t` (1/256) along an edge from `a` to `b`, times 256: linear, or on a
    /// crest of `excess` units piecewise linear through the midpoint `max(a, b) + excess`.
    const fn edge(a: i64, b: i64, excess: i64, t: i64) -> i64 {
        if excess == 0 {
            return a * (256 - t) + b * t;
        }
        let middle = if a > b { a } else { b } + excess;
        if t <= 128 {
            2 * (a * (128 - t) + middle * t)
        } else {
            2 * (middle * (256 - t) + b * (t - 128))
        }
    }

    /// The cell `x0` of one axis (`0 ≤ x0 ≤ side − 2`) and the weight of `x0 + 1` in 1/256.
    fn axis(raw: i64, side: u32) -> (u32, i64) {
        let last = i128::from(side - 1) << 32;
        let g = (i128::from(raw) * 4).clamp(0, last);
        let cell = u32::try_from(g >> 32).unwrap_or(0);
        if cell >= side - 1 {
            return (side - 2, 256);
        }
        let fraction = i64::try_from(g & 0xFFFF_FFFF).unwrap_or(0);
        (cell, (fraction + (1 << 23)) >> 24)
    }

    /// Central differences of [`Self::sample`] at `pos`, [`GRADIENT_PROBE`] either side: the
    /// change in 1/64 world units over 1/4 world unit along x and along y. Points away from walls.
    #[must_use]
    pub fn gradient(&self, pos: SimVec2) -> (i32, i32) {
        let (dx, dy) = (
            SimVec2::new(GRADIENT_PROBE, SimScalar::ZERO),
            SimVec2::new(SimScalar::ZERO, GRADIENT_PROBE),
        );
        (
            self.sample(pos + dx) - self.sample(pos - dx),
            self.sample(pos + dy) - self.sample(pos - dy),
        )
    }

    /// The unit direction in which a body at `pos` leaves terrain: the gradient if non-zero,
    /// else towards `previous` (the body's previous position) if it differs from `pos`, else
    /// `fallback` (the id-derived direction of plan §4.1; [`SimVec2::X_AXIS`] if it is zero).
    #[must_use]
    pub fn escape_direction(
        &self,
        pos: SimVec2,
        previous: SimVec2,
        fallback: SimVec2,
    ) -> EscapeDirection {
        let (gx, gy) = self.gradient(pos);
        if let Ok(direction) = SimVec2::from_i32(gx, gy).normalize() {
            return EscapeDirection {
                direction,
                source: EscapeSource::Gradient,
            };
        }
        if let Ok(direction) = (previous - pos).normalize() {
            return EscapeDirection {
                direction,
                source: EscapeSource::TowardPrevious,
            };
        }
        EscapeDirection {
            direction: fallback.normalize().unwrap_or(SimVec2::X_AXIS),
            source: EscapeSource::Fallback,
        }
    }

    /// Projects a body at `pos` out of terrain until the sampled distance is at least
    /// `clearance` (1/64 world units; the body's terrain radius, or 0 for "not inside"). Each
    /// step moves along [`Self::escape_direction`] by the remaining deficit (at least 1/64), for
    /// at most `max_steps` steps; `cleared` reports whether the end position has the clearance.
    #[must_use]
    pub fn project_out(
        &self,
        pos: SimVec2,
        clearance: i32,
        previous: SimVec2,
        fallback: SimVec2,
        max_steps: u32,
    ) -> Projection {
        let mut position = pos;
        for steps in 0..max_steps {
            let have = self.sample(position);
            if have >= clearance {
                return Projection {
                    position,
                    steps,
                    cleared: true,
                };
            }
            let escape = self.escape_direction(position, previous, fallback);
            let deficit = i64::from(clearance - have).max(1);
            position += escape.direction * SimScalar::from_raw(deficit * WALL_UNIT_RAW);
        }
        Projection {
            position,
            steps: max_steps,
            cleared: self.sample(position) >= clearance,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), FieldError>;

    fn lattice(w: u32, h: u32) -> Result<FineLattice, FieldError> {
        FineLattice::with_points(w, h)
    }

    fn at(x: i64, y: i64) -> SimVec2 {
        // Lattice coordinates to world: a quarter unit per step.
        SimVec2::new(SimScalar::from_raw(x << 30), SimScalar::from_raw(y << 30))
    }

    #[test]
    fn open_points_store_floor_distance_and_walls_store_negative_depth() -> TestResult {
        let lat = lattice(9, 9)?;
        let mut mask = WallMask::open(lat);
        for y in 0..9 {
            mask.set(y * 9);
        }
        let field = WallDistanceField::build(&mask);
        // Column 0 is the wall; column x is x steps away: 16·x units.
        for x in 0..9 {
            assert_eq!(field.value(4 * 9 + x), i16::try_from(16 * x).unwrap_or(0));
        }
        let mut thick = WallMask::open(lat);
        for y in 0..9 {
            for x in 0..3 {
                thick.set(y * 9 + x);
            }
        }
        let field = WallDistanceField::build(&thick);
        assert_eq!(field.value(4 * 9 + 2), 0, "boundary wall point");
        assert_eq!(field.value(4 * 9 + 1), -16, "one step inside");
        assert_eq!(field.value(4 * 9), -32, "two steps inside");
        // Diagonal: √2 steps = ⌊√512⌋ = 22.
        let mut dot = WallMask::open(lat);
        dot.set(4 * 9 + 4);
        let field = WallDistanceField::build(&dot);
        assert_eq!(field.value(5 * 9 + 5), 22);
        Ok(())
    }

    /// Walls at columns 0 and `right` of a 9×9 lattice: a gap of `right` quarter cells.
    fn two_walls(right: u32) -> Result<WallDistanceField, FieldError> {
        let mut mask = WallMask::open(lattice(9, 9)?);
        for y in 0..9 {
            mask.set(y * 9);
            mask.set(y * 9 + right);
        }
        Ok(WallDistanceField::build(&mask))
    }

    #[test]
    fn an_odd_gap_keeps_its_midline_crest_and_samples_it_exactly() -> TestResult {
        // Five quarter cells: points 2 and 3 store 32, the midline 2.5 is 40 from both walls.
        let odd = two_walls(5)?;
        let row = 4 * 9;
        assert_eq!((odd.value(row + 2), odd.value(row + 3)), (32, 32));
        assert_eq!(
            (odd.passage_value(row + 2), odd.passage_value(row + 3)),
            (40, 40)
        );
        assert_eq!(odd.passage_value(row + 1), 16, "a slope is no crest");
        let half = SimVec2::new(SimScalar::from_raw(1 << 29), SimScalar::ZERO);
        let eighth_on = SimVec2::new(SimScalar::from_raw(1 << 28), SimScalar::ZERO);
        assert_eq!(odd.sample(at(2, 4) + half), 40, "the midline");
        assert_eq!(
            odd.sample(at(2, 4) + eighth_on),
            36,
            "the tent, not the bilinear 32"
        );
        assert_eq!(odd.sample(at(1, 4) + half), 24, "off the crest: bilinear");
        // A body at a flanking point stands on the midline; with the clearance it stays put.
        assert_eq!(odd.passage_position(row + 2, 40), at(2, 4) + half);
        assert_eq!(odd.passage_position(row + 3, 40), at(3, 4) - half);
        assert_eq!(odd.passage_position(row + 2, 32), at(2, 4));
        // Four quarter cells: the midline is the lattice point 2; no crest, values unchanged.
        let even = two_walls(4)?;
        assert_eq!(even.passage_value(row + 2), 32);
        assert_eq!(even.passage_value(row + 1), 16);
        assert_eq!(even.sample(at(1, 4) + half), 24);
        assert_eq!(even.passage_position(row + 2, 40), at(2, 4));
        Ok(())
    }

    #[test]
    fn a_mask_without_walls_or_without_open_points_saturates() -> TestResult {
        let lat = lattice(4, 4)?;
        let field = WallDistanceField::build(&WallMask::open(lat));
        assert_eq!(i32::from(field.value(5)), WALL_DISTANCE_CAP);
        let mut full = WallMask::open(lat);
        for i in 0..16 {
            full.set(i);
        }
        let field = WallDistanceField::build(&full);
        assert_eq!(i32::from(field.value(5)), -WALL_DISTANCE_CAP);
        assert_eq!(field.value(99), i16::MIN, "off the lattice");
        Ok(())
    }

    #[test]
    fn sampling_is_exact_on_points_and_interpolates_between_them() -> TestResult {
        let lat = lattice(9, 9)?;
        let mut mask = WallMask::open(lat);
        for y in 0..9 {
            mask.set(y * 9);
        }
        let field = WallDistanceField::build(&mask);
        assert_eq!(field.sample(at(3, 4)), 48);
        // Halfway between columns 3 and 4: (48 + 64) / 2.
        let half = at(3, 4) + SimVec2::new(SimScalar::from_raw(1 << 29), SimScalar::ZERO);
        assert_eq!(field.sample(half), 56);
        // Off the lattice clamps to the edge.
        assert_eq!(field.sample(at(-5, 4)), 0);
        assert_eq!(field.sample(at(50, 4)), 128);
        assert_eq!(
            field.sample(at(8, 8)),
            128,
            "the last point uses the upper weight"
        );
        Ok(())
    }

    #[test]
    fn rounding_of_the_sample_is_half_away_from_zero() -> TestResult {
        let lat = lattice(3, 2)?;
        let mut mask = WallMask::open(lat);
        mask.set(0);
        mask.set(3);
        let field = WallDistanceField::build(&mask);
        // Values 0, 16, 32 along x. A weight of 1/256 between 0 and 16 is 1/16 → rounds to 0;
        // 8/256 is 0.5 → 1.
        let p = |raw: i64| SimVec2::new(SimScalar::from_raw(raw), SimScalar::ZERO);
        assert_eq!(field.sample(p(1 << 22)), 0);
        assert_eq!(field.sample(p(8 << 22)), 1);
        Ok(())
    }

    #[test]
    fn the_gradient_points_away_from_the_wall() -> TestResult {
        let lat = lattice(17, 17)?;
        let mut mask = WallMask::open(lat);
        for y in 0..17 {
            mask.set(y * 17);
        }
        let field = WallDistanceField::build(&mask);
        let (gx, gy) = field.gradient(at(6, 8));
        assert_eq!((gx, gy), (16, 0));
        let escape = field.escape_direction(at(6, 8), at(6, 8), SimVec2::Y_AXIS);
        assert_eq!(escape.source, EscapeSource::Gradient);
        assert_eq!(escape.direction, SimVec2::X_AXIS);
        Ok(())
    }

    #[test]
    fn a_zero_gradient_falls_back_to_previous_then_to_the_fixed_direction() -> TestResult {
        // Two walls at columns 0 and 8: the centre column 4 is a ridge with zero x slope, and
        // the field is constant along y.
        let lat = lattice(9, 9)?;
        let mut mask = WallMask::open(lat);
        for y in 0..9 {
            mask.set(y * 9);
            mask.set(y * 9 + 8);
        }
        let field = WallDistanceField::build(&mask);
        let centre = at(4, 4);
        assert_eq!(field.gradient(centre), (0, 0));
        let toward = field.escape_direction(centre, at(4, 6), SimVec2::X_AXIS);
        assert_eq!(toward.source, EscapeSource::TowardPrevious);
        assert_eq!(toward.direction, SimVec2::Y_AXIS);
        let fixed = field.escape_direction(centre, centre, -SimVec2::Y_AXIS);
        assert_eq!(fixed.source, EscapeSource::Fallback);
        assert_eq!(fixed.direction, -SimVec2::Y_AXIS);
        let zero = field.escape_direction(centre, centre, SimVec2::ZERO);
        assert_eq!(zero.direction, SimVec2::X_AXIS);
        Ok(())
    }

    #[test]
    fn projection_leaves_a_wall_and_reports_bounded_failure() -> TestResult {
        let lat = lattice(17, 17)?;
        let mut mask = WallMask::open(lat);
        for y in 0..17 {
            for x in 0..4 {
                mask.set(y * 17 + x);
            }
        }
        let field = WallDistanceField::build(&mask);
        let inside = at(1, 8);
        let out = field.project_out(inside, 32, at(10, 8), SimVec2::X_AXIS, 16);
        assert!(out.cleared, "{out:?}");
        assert!(field.sample(out.position) >= 32);
        let stuck = field.project_out(inside, 32, at(10, 8), SimVec2::X_AXIS, 0);
        assert!(!stuck.cleared);
        assert_eq!(stuck.position, inside);
        Ok(())
    }
}
