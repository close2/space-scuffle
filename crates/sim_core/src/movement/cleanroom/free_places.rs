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
//!   number of times, a sort of the holders and one of the free points.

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

/// Marks the lattice points of `patch` that walls or the bodies of `near` leave no room on.
fn blocked_points(
    patch: &Patch,
    search: &Search<'_>,
    near: &[Holder],
) -> Result<Vec<bool>, CleanroomMathError> {
    let mut blocked = vec![false; patch.side() * patch.side()];
    if let Some((walls, clearance)) = search.walls {
        for j in -patch.span..=patch.span {
            for i in -patch.span..=patch.span {
                if let Some(k) = patch.index(i, j) {
                    blocked[k] = walls.sample(patch.point(i, j)?) <= clearance + 6;
                }
            }
        }
    }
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
    let blocked = blocked_points(&patch, search, &near)?;
    let shadows = Shadows::cast(&patch, search, &near);
    let mut candidates: Vec<(bool, SimScalar, SimScalar, SimScalar)> = Vec::new();
    for j in -span..=span {
        for i in -span..=span {
            if patch.index(i, j).is_none_or(|k| blocked[k]) {
                continue;
            }
            let point = patch.point(i, j)?;
            let out = point - search.target;
            let key = length(out) - SimScalar::from_raw(out.dot(search.toward).raw() / 2);
            candidates.push((shadows.covers(point), key, point.x, point.y));
        }
    }
    candidates.sort_unstable();
    let mut places = Vec::with_capacity(count);
    for (_, _, x, y) in candidates {
        if places.len() >= count {
            break;
        }
        let point = SimVec2::new(x, y);
        let reachable = search.walls.is_none_or(|(walls, clearance)| {
            sphere_trace(walls, search.target, point, clearance) == Trace::Clear
        });
        if reachable {
            places.push(point);
        }
    }
    Ok(places)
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
