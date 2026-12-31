//! Free places round a commanded point that friends already hold: where the units sent there stop.
//!
//! # Responsibility
//! [`free_points`] finds the places a group takes when the places its order would give it are
//! held ([`is_held`]) by friends that rest there or are on their way to a place of their own. The
//! places are points of the hexagonal lattice fixed to the commanded point, the lattice the group
//! spots of [`super::orders`] use. A point is free when it is clear of walls and a body on it
//! would touch no holder's body. A unit walks straight to its place, and an idle friend in its
//! way would have to step aside for it; so the free points that lie in the shadow of a holder, as
//! seen from where the group comes from, are given out only when no other is left: a gap that
//! friends wall in stays empty, and nobody is sent round to the back of the crowd. The others are
//! taken in the order of `|p - target| - (p - target) · toward / 2`: the nearest first, those
//! towards the group before those beside the crowd, so that the crowd grows on the side the group
//! comes from about as far as it grows wide. (Prototype `tools/prototypes/free-places/places.js`.)
//!
//! # How it fits
//! Pure geometry over the true walls; [`super::orders`] decides who holds a place and which units
//! need one, and calls this once for a group when it comes near its goal.
//!
//! # Units
//! World units; wall distances and clearances in 1/64 world units.
//!
//! # Invariants
//! - Integer only; the points come in an order that depends on their coordinates alone.
//! - The work is bounded: at most `(2 * MAX_SPAN + 1)²` lattice points, each visited a fixed
//!   number of times, a sort of the holders and a heap of the free points.

use std::collections::BinaryHeap;

use sim_map::fields::{sphere_trace, Trace, WallDistanceField};
use sim_types::{SimScalar, SimVec2};

use super::fixed::{length, milli, mul_toward_zero, shorter_than, CleanroomMathError};
use super::give_way::CLEAR_MARGIN;

/// The farthest the lattice is searched from the commanded point, in lattice steps: a crowd of
/// about 5,000 bodies. A larger crowd is met as before, by walking into it.
pub const MAX_SPAN: i32 = 48;

/// Lattice steps searched beyond the crowd's edge and the room the group itself needs.
const MARGIN: i32 = 3;

/// A place a friend holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    /// Where it stands or will stand, world units.
    pub at: SimVec2,
    /// Its body radius, world units.
    pub radius: SimScalar,
}

/// What the units that need places ask for.
#[derive(Debug, Clone, Copy)]
pub struct Search<'a> {
    /// The commanded point, world units: the lattice is fixed to it.
    pub target: SimVec2,
    /// The distance between two lattice points, world units.
    pub spacing: SimScalar,
    /// The body radius of the units, world units: one size a search, so that its places lie on
    /// the lattice of that size.
    pub radius: SimScalar,
    /// The unit vector from the commanded point towards the units, or zero when they stand on it.
    pub toward: SimVec2,
    /// The true walls and the largest terrain clearance among the units (1/64 world units);
    /// `None` for air bodies, whose places take no wall test.
    pub walls: Option<(&'a WallDistanceField, i32)>,
}

/// Whether a body of `radius` on `point` would touch the body of one of `holders`. World units.
#[must_use]
pub fn is_held(point: SimVec2, radius: SimScalar, holders: &[Holder]) -> bool {
    holders
        .iter()
        .any(|h| shorter_than(point - h.at, h.radius + radius))
}

/// The lattice patch round the commanded point.
struct Patch {
    target: SimVec2,
    spacing: SimScalar,
    row: SimScalar,
    span: i32,
}

impl Patch {
    fn side(&self) -> usize {
        usize::try_from(2 * self.span + 1).unwrap_or(1)
    }

    /// The index of lattice point (`i`, `j`), `None` outside the patch.
    fn index(&self, i: i32, j: i32) -> Option<usize> {
        let inside = |k: i32| (-self.span..=self.span).contains(&k);
        if !inside(i) || !inside(j) {
            return None;
        }
        let column = usize::try_from(i + self.span).ok()?;
        let line = usize::try_from(j + self.span).ok()?;
        Some(line * self.side() + column)
    }

    /// Lattice point (`i`, `j`), world units: odd rows are shifted by half a step.
    fn point(&self, i: i32, j: i32) -> Result<SimVec2, CleanroomMathError> {
        let shift = if j & 1 == 1 {
            SimScalar::HALF
        } else {
            SimScalar::ZERO
        };
        Ok(SimVec2::new(
            self.target.x + mul_toward_zero(SimScalar::from_i32(i) + shift, self.spacing)?,
            self.target.y + mul_toward_zero(SimScalar::from_i32(j), self.row)?,
        ))
    }

    /// The lattice indices along one axis, `step` apart, that lie within `reach` of `offset`,
    /// one more on each side, clamped to the patch.
    fn range(&self, offset: SimScalar, reach: SimScalar, step: SimScalar) -> (i32, i32) {
        let index = |raw: i64| {
            let steps = raw.div_euclid(step.raw().max(1));
            i32::try_from(steps.clamp(-i64::from(self.span) - 1, i64::from(self.span) + 1))
                .unwrap_or(0)
        };
        (
            (index((offset - reach).raw()) - 1).max(-self.span),
            (index((offset + reach).raw()) + 1).min(self.span),
        )
    }
}

/// The holders that make up the crowd round `target`, and how far out it reaches (world units):
/// the holders that follow one another outwards with less than two lattice steps between them.
fn crowd(holders: &[Holder], target: SimVec2, spacing: SimScalar) -> (Vec<Holder>, SimScalar) {
    let mut by_distance: Vec<(SimScalar, SimScalar, SimScalar, Holder)> = holders
        .iter()
        .map(|h| (length(h.at - target), h.at.x, h.at.y, *h))
        .collect();
    by_distance.sort_unstable_by_key(|&(d, x, y, _)| (d, x, y));
    let mut reach = SimScalar::ZERO;
    let mut near = Vec::new();
    for (distance, _, _, holder) in by_distance {
        if distance - holder.radius - reach > spacing + spacing {
            break;
        }
        reach = reach.max(distance + holder.radius);
        near.push(holder);
    }
    (near, reach)
}

/// Marks the lattice points of `patch` that the bodies of `near` leave no room on.
fn held_points(
    patch: &Patch,
    search: &Search<'_>,
    near: &[Holder],
) -> Result<Vec<bool>, CleanroomMathError> {
    let mut blocked = vec![false; patch.side() * patch.side()];
    for holder in near {
        let reach = holder.radius + search.radius;
        let offset = holder.at - patch.target;
        let (j0, j1) = patch.range(offset.y, reach, patch.row);
        let (i0, i1) = patch.range(offset.x, reach, patch.spacing);
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(k) = patch.index(i, j) {
                    blocked[k] |= shorter_than(patch.point(i, j)? - holder.at, reach);
                }
            }
        }
    }
    Ok(blocked)
}

/// The width of a strip of the shadow table, world units: below [`CLEAR_MARGIN`], so that a
/// shadow is at most that much wider than the body that casts it.
const STRIP: SimScalar = SimScalar::from_raw(SimScalar::ONE.raw() / 64);

/// The shadows the holders cast away from where the group comes from: the ground is cut into
/// strips along `toward`, and each strip remembers how far towards the group the foremost holder
/// that reaches into it stands.
struct Shadows {
    toward: SimVec2,
    target: SimVec2,
    /// Per strip, the foremost holder's place along `toward`, world units from the target.
    foremost: Vec<Option<SimScalar>>,
    /// The strip of the target.
    middle: i64,
}

impl Shadows {
    /// The shadows of `near` over `patch` for bodies of `search`.
    fn cast(patch: &Patch, search: &Search<'_>, near: &[Holder]) -> Self {
        let strips = |width: SimScalar| width.raw().div_euclid(STRIP.raw());
        let middle = if search.toward == SimVec2::ZERO {
            0
        } else {
            // The patch reaches less than two lattice steps a row or column beyond its span.
            strips(patch.spacing) * (2 * i64::from(patch.span) + 4)
        };
        let mut shadows = Self {
            toward: search.toward,
            target: search.target,
            foremost: vec![None; usize::try_from(2 * middle + 1).unwrap_or(1)],
            middle,
        };
        if search.toward == SimVec2::ZERO {
            return shadows;
        }
        for holder in near {
            let reach = holder.radius + search.radius + CLEAR_MARGIN;
            let (aside, along) = shadows.frame(holder.at);
            for strip in strips(aside - reach)..=strips(aside + reach) {
                let Some(slot) = shadows.slot(strip) else {
                    continue;
                };
                if shadows.foremost[slot].is_none_or(|foremost| along > foremost) {
                    shadows.foremost[slot] = Some(along);
                }
            }
        }
        shadows
    }

    /// `point` as (how far to the side of the line from the target to the group, how far along
    /// it), world units.
    fn frame(&self, point: SimVec2) -> (SimScalar, SimScalar) {
        let from = point - self.target;
        (self.toward.cross_2d(from), from.dot(self.toward))
    }

    fn slot(&self, strip: i64) -> Option<usize> {
        usize::try_from(strip + self.middle)
            .ok()
            .filter(|&slot| slot < self.foremost.len())
    }

    /// Whether a body that walks straight to `point` from where the group comes from would have
    /// to pass through a holder, or so close that the holder makes way for it.
    fn covers(&self, point: SimVec2) -> bool {
        let (aside, along) = self.frame(point);
        self.slot(aside.raw().div_euclid(STRIP.raw()))
            .and_then(|slot| self.foremost[slot])
            .is_some_and(|foremost| along < foremost)
    }
}

/// `⌈√n⌉` for a count.
fn root_up(n: usize) -> i32 {
    let mut r = 0usize;
    while r * r < n {
        r += 1;
    }
    i32::try_from(r).unwrap_or(i32::MAX)
}

/// At most `count` free places for `search` among `holders`, the best first (module
/// documentation); fewer when the patch holds no more. A place in a holder's shadow is given
/// only when no other is left. Each place is reachable from the commanded point by a disc of the
/// units' clearance.
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range.
pub fn free_points(
    search: &Search<'_>,
    holders: &[Holder],
    count: usize,
) -> Result<Vec<SimVec2>, CleanroomMathError> {
    let row = mul_toward_zero(search.spacing, milli(866))?;
    let (near, reach) = crowd(holders, search.target, search.spacing);
    let rows = reach.raw() / row.raw().max(1) + 1;
    let span = i32::try_from(rows)
        .unwrap_or(MAX_SPAN)
        .saturating_add(root_up(count) + MARGIN)
        .min(MAX_SPAN);
    let patch = Patch {
        target: search.target,
        spacing: search.spacing,
        row,
        span,
    };
    let held = held_points(&patch, search, &near)?;
    let shadows = Shadows::cast(&patch, search, &near);
    let reachable = |&point: &SimVec2| {
        search.walls.is_none_or(|(walls, clearance)| {
            sphere_trace(walls, search.target, point, clearance) == Trace::Clear
        })
    };
    let (best, whole) = ranked(&patch, search, &held, &shadows, count)?;
    let places: Vec<SimVec2> = best
        .iter()
        .map(Candidate::point)
        .filter(reachable)
        .collect();
    if whole || places.len() == best.len() {
        return Ok(places);
    }
    // One of the best cannot be reached: the next best take its place, so rank them all.
    let (all, _) = ranked(&patch, search, &held, &shadows, usize::MAX)?;
    let places = all.iter().map(Candidate::point).filter(reachable);
    Ok(places.take(count).collect())
}

/// A free lattice point as it is ranked: whether it lies in a holder's shadow, its key (module
/// documentation), then its x and y; the smallest is the best place. World units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate(bool, SimScalar, SimScalar, SimScalar);

impl Candidate {
    fn point(&self) -> SimVec2 {
        SimVec2::new(self.2, self.3)
    }
}

/// The lattice indices of one axis of a patch of `span`, from the middle outwards.
fn outwards(span: i32) -> impl Iterator<Item = i32> {
    std::iter::once(0).chain((1..=span).flat_map(|d| [d, -d]))
}

/// The `keep` best free points of `patch`, the best first: the points that neither `held` (a
/// holder's body, [`held_points`]) nor a wall leaves no room on, reachable or not. With them,
/// whether these are all the free points there are; if not, every free point left out ranks
/// after every one returned.
// PERFORMANCE RATIONALE:
// Why: nearly every search asks for one place; a wall sample, a root and a sort over the whole
// patch (up to 9,409 points) for it was 7.8 % of a late step of a 400-unit match.
// What: a heap holds the `keep` best. Once it is full and its worst lies in no shadow, a point
// with a larger key is dropped before its wall sample, root and shadow test: `key > worst` is
// `length(out) >= worst + half + EPSILON`, which `shorter_than` decides exactly without a root.
// Trade-off: only the head of the ranking is known; when one of its points cannot be reached,
// `free_points` ranks the patch again in full. The tests compare with a sort of the whole patch.
// The points are visited from the middle outwards: the heap fills with near points and the
// test bites early.
fn ranked(
    patch: &Patch,
    search: &Search<'_>,
    held: &[bool],
    shadows: &Shadows,
    keep: usize,
) -> Result<(Vec<Candidate>, bool), CleanroomMathError> {
    let mut best: BinaryHeap<Candidate> = BinaryHeap::new();
    let mut whole = true;
    for j in outwards(patch.span) {
        for i in outwards(patch.span) {
            if patch.index(i, j).is_none_or(|k| held[k]) {
                continue;
            }
            let point = patch.point(i, j)?;
            let out = point - search.target;
            let half = SimScalar::from_raw(out.dot(search.toward).raw() / 2);
            let full = best.len() >= keep;
            let worst = best.peek().copied().filter(|_| full);
            if full && worst.is_none() {
                return Ok((Vec::new(), false));
            }
            if worst.is_some_and(|Candidate(shadow, key, ..)| {
                !shadow && !shorter_than(out, key + half + SimScalar::EPSILON)
            }) {
                whole = false;
                continue;
            }
            if search
                .walls
                .is_some_and(|(walls, clearance)| walls.sample(point) <= clearance + 6)
            {
                continue;
            }
            let candidate = Candidate(shadows.covers(point), length(out) - half, point.x, point.y);
            if worst.is_some_and(|worst| candidate >= worst) {
                whole = false;
            } else {
                if full {
                    whole = false;
                    best.pop();
                }
                best.push(candidate);
            }
        }
    }
    Ok((best.into_sorted_vec(), whole))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> SimVec2 {
        SimVec2::new(milli_signed(x), milli_signed(y))
    }

    fn milli_signed(thousandths: i32) -> SimScalar {
        let magnitude = milli(thousandths.unsigned_abs());
        if thousandths < 0 {
            -magnitude
        } else {
            magnitude
        }
    }

    fn holder(x: i32, y: i32) -> Holder {
        Holder {
            at: at(x, y),
            radius: milli(375),
        }
    }

    /// Bodies of radius 0.375 that come from the west to the origin, on open ground.
    fn search() -> Search<'static> {
        Search {
            target: SimVec2::ZERO,
            spacing: milli(825),
            radius: milli(375),
            toward: SimVec2::new(-SimScalar::ONE, SimScalar::ZERO),
            walls: None,
        }
    }

    /// A block of `side` x `side` holders, 0.85 apart, centred on the origin.
    fn block(side: i32) -> Vec<Holder> {
        let mut out = Vec::new();
        for a in 0..side {
            for b in 0..side {
                out.push(holder(
                    a * 850 - (side - 1) * 425,
                    b * 850 - (side - 1) * 425,
                ));
            }
        }
        out
    }

    /// The places as they were first written: every free point of the patch ranked by one sort.
    fn by_sorting_the_patch(
        search: &Search<'_>,
        holders: &[Holder],
        count: usize,
    ) -> Result<(Vec<SimVec2>, usize), CleanroomMathError> {
        let row = mul_toward_zero(search.spacing, milli(866))?;
        let (near, reach) = crowd(holders, search.target, search.spacing);
        let rows = i32::try_from(reach.raw() / row.raw().max(1) + 1).unwrap_or(MAX_SPAN);
        let span = rows.saturating_add(root_up(count) + MARGIN).min(MAX_SPAN);
        let patch = Patch {
            target: search.target,
            spacing: search.spacing,
            row,
            span,
        };
        let held = held_points(&patch, search, &near)?;
        let shadows = Shadows::cast(&patch, search, &near);
        let mut candidates = Vec::new();
        for j in -span..=span {
            for i in -span..=span {
                let point = patch.point(i, j)?;
                let walled = search
                    .walls
                    .is_some_and(|(walls, clearance)| walls.sample(point) <= clearance + 6);
                if walled || patch.index(i, j).is_none_or(|k| held[k]) {
                    continue;
                }
                let out = point - search.target;
                let key = length(out) - SimScalar::from_raw(out.dot(search.toward).raw() / 2);
                candidates.push((shadows.covers(point), key, point.x, point.y));
            }
        }
        candidates.sort_unstable();
        let (mut places, mut refused) = (Vec::new(), 0);
        for (_, _, x, y) in candidates {
            if places.len() >= count {
                break;
            }
            let point = SimVec2::new(x, y);
            if search.walls.is_none_or(|(walls, clearance)| {
                sphere_trace(walls, search.target, point, clearance) == Trace::Clear
            }) {
                places.push(point);
            } else {
                refused += 1;
            }
        }
        Ok((places, refused))
    }

    /// An 81 x 81 point field (20 x 20 world units) with a wall two points thick along
    /// x = 11.5 world units, from the north edge down to y = 12.
    fn walled() -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        let lattice = sim_map::fields::FineLattice::with_points(81, 81)?;
        let mut mask = sim_map::fields::WallMask::open(lattice);
        for y in 0..48 {
            for x in 46..48 {
                mask.set(y * 81 + x);
            }
        }
        Ok(WallDistanceField::build(&mask))
    }

    #[test]
    fn the_best_few_are_the_head_of_the_sorted_patch() -> Result<(), Box<dyn std::error::Error>> {
        let walls = walled()?;
        let towards = [
            SimVec2::ZERO,
            SimVec2::new(-SimScalar::ONE, SimScalar::ZERO),
            SimVec2::new(SimScalar::ONE, SimScalar::ZERO),
            SimVec2::new(milli(600), milli_signed(-800)),
            SimVec2::new(SimScalar::ZERO, SimScalar::ONE),
        ];
        let mut refusals = 0;
        for side in [0, 1, 3, 6] {
            for (target, walls) in [(SimVec2::ZERO, None), (at(10_000, 10_000), Some(&walls))] {
                let holders: Vec<Holder> = block(side)
                    .into_iter()
                    .map(|h| Holder {
                        at: h.at + target,
                        radius: h.radius,
                    })
                    .collect();
                for toward in towards {
                    let search = Search {
                        target,
                        toward,
                        walls: walls.map(|walls| (walls, 24)),
                        ..search()
                    };
                    for count in [0, 1, 2, 7, 40, 10_000] {
                        let (expected, refused) = by_sorting_the_patch(&search, &holders, count)?;
                        let places = free_points(&search, &holders, count)?;
                        assert_eq!(places, expected, "{side} {toward:?} {count}");
                        refusals += usize::from(refused > 0 && count < 100);
                    }
                }
            }
        }
        // Without this the comparison would never meet a best point that cannot be reached.
        assert!(refusals > 10, "{refusals}");
        Ok(())
    }

    #[test]
    fn equal_keys_fall_as_in_the_sorted_patch() -> Result<(), CleanroomMathError> {
        // Units that stand on the commanded point: the six points round it have one key.
        let search = Search {
            toward: SimVec2::ZERO,
            ..search()
        };
        for count in 1..=7 {
            let expected = by_sorting_the_patch(&search, &[holder(0, 0)], count)?.0;
            assert_eq!(free_points(&search, &[holder(0, 0)], count)?, expected);
        }
        Ok(())
    }

    #[test]
    fn with_no_holder_the_point_itself_is_the_first_place() -> Result<(), CleanroomMathError> {
        let places = free_points(&search(), &[], 3)?;
        assert_eq!(places.len(), 3);
        assert_eq!(places[0], SimVec2::ZERO);
        // The next two lie one step off, the one on the side the units come from first.
        assert_eq!(places[1], at(-825, 0));
        assert!(shorter_than(places[2], milli(826)));
        Ok(())
    }

    #[test]
    fn places_touch_no_holder_and_lie_on_the_side_the_group_comes_from(
    ) -> Result<(), CleanroomMathError> {
        let holders = block(6);
        let places = free_points(&search(), &holders, 8)?;
        assert_eq!(places.len(), 8);
        for &place in &places {
            assert!(!is_held(place, milli(375), &holders), "{place:?}");
            // The block reaches 2.5 to each side: every place is west of it, none far out.
            assert!(place.x < milli_signed(-2500), "{place:?}");
            assert!(shorter_than(place, milli(4500)), "{place:?}");
        }
        for (k, a) in places.iter().enumerate() {
            for b in &places[k + 1..] {
                assert!(!shorter_than(*a - *b, milli(750)), "{a:?} {b:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_place_in_the_shadow_of_a_friend_is_given_last() -> Result<(), CleanroomMathError> {
        // A block with its middle left out: the hole holds a body, but the way there is shut.
        let holders: Vec<Holder> = block(8)
            .into_iter()
            .filter(|h| !shorter_than(h.at, milli(1300)))
            .collect();
        assert!(!is_held(SimVec2::ZERO, milli(375), &holders));
        let places = free_points(&search(), &holders, 3)?;
        assert_eq!(places.len(), 3);
        for &place in &places {
            assert!(place.x < milli_signed(-3300), "{place:?}");
        }
        // Asked for every place of the patch, those that lie open to the west come first; the hole
        // and the places behind the block, east of it, come after all of them.
        let all = free_points(&search(), &holders, 10_000)?;
        let in_shadow =
            |p: SimVec2| p == SimVec2::ZERO || (p.x > milli(3300) && p.y.abs() < milli(2000));
        let first = all.iter().position(|&p| in_shadow(p)).unwrap_or(all.len());
        assert!(first > 100, "{first}");
        assert!(all[first..].contains(&SimVec2::ZERO));
        assert!(all[first..]
            .iter()
            .all(|&p| p == SimVec2::ZERO || p.x > milli_signed(-3300)));
        Ok(())
    }

    #[test]
    fn a_holder_far_from_the_crowd_does_not_widen_the_search() -> Result<(), CleanroomMathError> {
        let mut holders = vec![holder(0, 0)];
        let alone = free_points(&search(), &holders, 10_000)?.len();
        holders.push(holder(30_000, 0));
        assert_eq!(free_points(&search(), &holders, 10_000)?.len(), alone);
        // The search is bounded however large the crowd is.
        let side = usize::try_from(2 * MAX_SPAN + 1).unwrap_or(0);
        assert!(free_points(&search(), &block(80), 10_000)?.len() <= side * side);
        Ok(())
    }

    #[test]
    fn the_same_question_gets_the_same_places_whatever_the_order_of_the_holders(
    ) -> Result<(), CleanroomMathError> {
        let holders = block(5);
        let mut reversed = holders.clone();
        reversed.reverse();
        assert_eq!(
            free_points(&search(), &holders, 12)?,
            free_points(&search(), &reversed, 12)?
        );
        Ok(())
    }
}
