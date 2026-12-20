//! Radius classes and the connected components of each (plan `2026-12-20-cleanroom-movement`
//! D-5, §2.2; design CR-§3.1 route rule 1).
//!
//! # Responsibility
//! A [`RadiusClass`] is a terrain radius rounded up to the fine grid's quarter unit; a point is
//! **passable** for it when the wall distance there is at least the class's clearance, less
//! [`CLEARANCE_TOLERANCE`], and never a wall point. [`RadiusClasses`] is the set of classes a catalog needs, at most
//! [`MAX_RADIUS_CLASSES`] (plan D-5 fails loudly above). [`ComponentLabels`] labels the
//! passable points of one class by connected component and answers the route's snap: the
//! point of a component nearest to a goal, and the passable point nearest to a unit that stands
//! just off the passable set.
//!
//! # Invariants
//! - Components are 4-connected. The cost field's 8-connected steps require both orthogonal
//!   neighbours to be passable, so a diagonal step never joins two 4-components: the cost field
//!   reaches exactly the goal's component.
//! - Labels are assigned in increasing order of each component's lowest point index, starting
//!   at 1; 0 marks an impassable point. Every query breaks ties by lower point index.

use sim_types::{SimScalar, SimVec2};

use super::lattice::FineLattice;
use super::wall_distance::WallDistanceField;
use super::{FieldError, WALL_UNITS_PER_STEP};

/// The most radius classes a catalog may need (plan D-5).
pub const MAX_RADIUS_CLASSES: usize = 8;

/// Slack under a class's clearance that still counts as passable, in 1/64 world units: 3/64
/// (the prototype's 0.05). It absorbs the floor of the stored distance and the 1/64
/// quantisation, so a disc exactly as wide as a gap still fits it.
pub const CLEARANCE_TOLERANCE: i32 = 3;

/// The largest terrain radius accepted, in quarter units (64 world units).
const MAX_RADIUS_QUARTERS: i64 = 256;

/// A terrain radius rounded up to a quarter world unit (plan D-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RadiusClass {
    /// The rounded radius in 1/64 world units (a multiple of 16).
    clearance: i32,
}

impl RadiusClass {
    /// The class of a point-sized body: any open point is passable.
    pub const ZERO: Self = Self { clearance: 0 };

    /// The class of a terrain radius in world units: `⌈4·radius⌉` quarter units.
    ///
    /// # Errors
    /// [`FieldError::InvalidRadius`] for a negative radius or one above 64 world units.
    pub fn from_terrain_radius(radius: SimScalar) -> Result<Self, FieldError> {
        let raw = radius.raw();
        let invalid = FieldError::InvalidRadius { raw };
        if raw < 0 {
            return Err(invalid);
        }
        let quarters = (i128::from(raw) * 4 + 0xFFFF_FFFF) >> 32;
        let quarters = i64::try_from(quarters).map_err(|_| invalid)?;
        if quarters > MAX_RADIUS_QUARTERS {
            return Err(invalid);
        }
        let clearance = i32::try_from(quarters).map_err(|_| invalid)? * WALL_UNITS_PER_STEP;
        Ok(Self { clearance })
    }

    /// The rounded radius in 1/64 world units.
    #[must_use]
    pub const fn clearance(self) -> i32 {
        self.clearance
    }

    /// Whether point `index` of `field` is passable for this class: an open point (positive
    /// distance; a wall point stores 0 or less) whose distance is at least the clearance less
    /// [`CLEARANCE_TOLERANCE`].
    #[must_use]
    pub fn passable(self, field: &WallDistanceField, index: u32) -> bool {
        let value = i32::from(field.value(index));
        value > 0 && value >= self.clearance - CLEARANCE_TOLERANCE
    }
}

/// The distinct radius classes of a catalog, sorted, at most [`MAX_RADIUS_CLASSES`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RadiusClasses(Vec<RadiusClass>);

impl RadiusClasses {
    /// The classes of the given terrain radii, deduplicated and sorted.
    ///
    /// # Errors
    /// [`FieldError::InvalidRadius`] for an invalid radius, and
    /// [`FieldError::TooManyRadiusClasses`] when more than [`MAX_RADIUS_CLASSES`] remain.
    pub fn from_radii(radii: impl IntoIterator<Item = SimScalar>) -> Result<Self, FieldError> {
        let mut classes = radii
            .into_iter()
            .map(RadiusClass::from_terrain_radius)
            .collect::<Result<Vec<_>, _>>()?;
        classes.sort_unstable();
        classes.dedup();
        if classes.len() > MAX_RADIUS_CLASSES {
            return Err(FieldError::TooManyRadiusClasses {
                count: classes.len(),
            });
        }
        Ok(Self(classes))
    }

    /// The classes, smallest first.
    #[must_use]
    pub fn as_slice(&self) -> &[RadiusClass] {
        &self.0
    }

    /// The class a terrain radius belongs to, if it is one of the set.
    #[must_use]
    pub fn class_of(&self, radius: SimScalar) -> Option<RadiusClass> {
        let class = RadiusClass::from_terrain_radius(radius).ok()?;
        self.0.binary_search(&class).ok().map(|i| self.0[i])
    }
}

/// Connected-component labels of the passable points of one radius class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ComponentLabels {
    lattice: FineLattice,
    class: RadiusClass,
    labels: Vec<u32>,
    count: u32,
}

impl ComponentLabels {
    /// Labels `field`'s passable points for `class` (module invariants).
    #[must_use]
    pub fn build(field: &WallDistanceField, class: RadiusClass) -> Self {
        let lattice = field.lattice();
        let mut labels = vec![0_u32; lattice.len()];
        let mut count = 0_u32;
        let mut stack: Vec<u32> = Vec::new();
        let total = u32::try_from(lattice.len()).unwrap_or(u32::MAX);
        for start in 0..total {
            if labels[start as usize] != 0 || !class.passable(field, start) {
                continue;
            }
            count += 1;
            labels[start as usize] = count;
            stack.push(start);
            while let Some(point) = stack.pop() {
                let (x, y) = lattice.coords(point);
                for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                    let Some(next) = lattice.index(i64::from(x) + dx, i64::from(y) + dy) else {
                        continue;
                    };
                    if labels[next as usize] == 0 && class.passable(field, next) {
                        labels[next as usize] = count;
                        stack.push(next);
                    }
                }
            }
        }
        Self {
            lattice,
            class,
            labels,
            count,
        }
    }

    /// The class these labels are for.
    #[must_use]
    pub const fn class(&self) -> RadiusClass {
        self.class
    }

    /// Number of components.
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.count
    }

    /// The component of point `index`: 0 when it is impassable or off the lattice.
    #[must_use]
    pub fn label(&self, index: u32) -> u32 {
        self.labels.get(index as usize).copied().unwrap_or(0)
    }

    /// The point of component `label` nearest to world position `target` (squared Euclidean
    /// distance, exact on raw coordinates; ties by lower index), or `None` for no such
    /// component. This is route rule 1's snap: a goal outside the unit's component is replaced
    /// by it.
    // PERFORMANCE RATIONALE:
    // Why: A snap happens once per (goal, component) and the route layer caches it (plan D-5);
    // a bounded ring search needs a fallback for goals far from the component anyway.
    // What: One linear scan of the labels with integer distances.
    // Trade-off: O(points) per uncached snap, against a spatial index rebuilt per belief version.
    #[must_use]
    pub fn nearest_in_component(&self, label: u32, target: SimVec2) -> Option<u32> {
        if label == 0 {
            return None;
        }
        let mut best: Option<(i128, u32)> = None;
        for (index, &l) in self.labels.iter().enumerate() {
            if l != label {
                continue;
            }
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            let d = squared_raw_distance(self.lattice, index, target);
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, index));
            }
        }
        best.map(|(_, index)| index)
    }

    /// The passable point nearest to world position `pos` among the points within `reach`
    /// lattice steps (Chebyshev) of the point nearest to it, or `None` if none is passable.
    /// A unit standing just off its class's passable set (pushed against a wall) starts its
    /// route here (prototype: a ±2-cell search).
    #[must_use]
    pub fn nearest_passable_near(&self, pos: SimVec2, reach: u32) -> Option<u32> {
        let centre = self.lattice.nearest_point(pos);
        if self.label(centre) != 0 {
            return Some(centre);
        }
        let (cx, cy) = self.lattice.coords(centre);
        let reach = i64::from(reach);
        let mut best: Option<(i128, u32)> = None;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let Some(index) = self.lattice.index(i64::from(cx) + dx, i64::from(cy) + dy) else {
                    continue;
                };
                if self.label(index) == 0 {
                    continue;
                }
                let d = squared_raw_distance(self.lattice, index, pos);
                if best.is_none_or(|(b, i)| d < b || (d == b && index < i)) {
                    best = Some((d, index));
                }
            }
        }
        best.map(|(_, index)| index)
    }
}

/// Squared distance between point `index` and `target`, in squared raw Q32.32 units.
fn squared_raw_distance(lattice: FineLattice, index: u32, target: SimVec2) -> i128 {
    let p = lattice.position(index);
    let dx = i128::from(p.x.raw()) - i128::from(target.x.raw());
    let dy = i128::from(p.y.raw()) - i128::from(target.y.raw());
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::lattice::WallMask;

    fn q(quarters: i64) -> SimScalar {
        SimScalar::from_raw(quarters << 30)
    }

    #[test]
    fn radii_round_up_to_quarter_units() -> Result<(), FieldError> {
        assert_eq!(
            RadiusClass::from_terrain_radius(SimScalar::ZERO)?.clearance(),
            0
        );
        assert_eq!(RadiusClass::from_terrain_radius(q(2))?.clearance(), 32);
        let just_over = SimScalar::from_raw((2 << 30) + 1);
        assert_eq!(RadiusClass::from_terrain_radius(just_over)?.clearance(), 48);
        let three_eighths = SimScalar::from_raw(3 << 29);
        assert_eq!(
            RadiusClass::from_terrain_radius(three_eighths)?.clearance(),
            32
        );
        assert!(RadiusClass::from_terrain_radius(-SimScalar::EPSILON).is_err());
        assert!(RadiusClass::from_terrain_radius(SimScalar::from_i32(65)).is_err());
        Ok(())
    }

    #[test]
    fn more_than_eight_classes_fail_loudly() -> Result<(), FieldError> {
        let eight = RadiusClasses::from_radii((1..=8).map(q))?;
        assert_eq!(eight.as_slice().len(), 8);
        let dup = RadiusClasses::from_radii([q(1), q(1), SimScalar::from_raw(1 << 29)])?;
        assert_eq!(dup.as_slice().len(), 1, "0.125 rounds up to the 0.25 class");
        assert_eq!(
            RadiusClasses::from_radii((1..=9).map(q)),
            Err(FieldError::TooManyRadiusClasses { count: 9 })
        );
        assert_eq!(eight.class_of(q(3)).map(RadiusClass::clearance), Some(48));
        assert_eq!(eight.class_of(q(20)), None);
        Ok(())
    }

    /// A 9x9-point lattice split by a wall column at x = 4 with a gap at rows 3..=5.
    fn split(gap: bool) -> Result<WallDistanceField, FieldError> {
        let lattice = FineLattice::with_points(9, 9)?;
        let mut mask = WallMask::open(lattice);
        for y in 0..9 {
            if !(gap && (3..=5).contains(&y)) {
                mask.set(y * 9 + 4);
            }
        }
        Ok(WallDistanceField::build(&mask))
    }

    #[test]
    fn labels_follow_index_order_and_gaps() -> Result<(), FieldError> {
        let zero = RadiusClass::from_terrain_radius(SimScalar::ZERO)?;
        let closed = ComponentLabels::build(&split(false)?, zero);
        assert_eq!(closed.count(), 2);
        assert_eq!(closed.label(0), 1);
        assert_eq!(closed.label(8), 2);
        assert_eq!(closed.label(4), 0);
        let open = ComponentLabels::build(&split(true)?, zero);
        assert_eq!(open.count(), 1);
        // A quarter-unit class does not fit the gap's edge rows, but the centre row has 2 steps
        // of clearance to the wall points at rows 2 and 6.
        let quarter = RadiusClass::from_terrain_radius(q(1))?;
        assert_eq!(ComponentLabels::build(&split(true)?, quarter).count(), 1);
        let big = RadiusClass::from_terrain_radius(q(3))?;
        assert_eq!(ComponentLabels::build(&split(true)?, big).count(), 2);
        Ok(())
    }

    #[test]
    fn snaps_pick_the_nearest_point_with_ties_by_index() -> Result<(), FieldError> {
        let zero = RadiusClass::from_terrain_radius(SimScalar::ZERO)?;
        let labels = ComponentLabels::build(&split(false)?, zero);
        let lattice = FineLattice::with_points(9, 9)?;
        // A goal on the wall column snaps into component 1 at the same row, column 3.
        let goal = lattice.position(4 * 9 + 4);
        assert_eq!(labels.nearest_in_component(1, goal), Some(4 * 9 + 3));
        assert_eq!(labels.nearest_in_component(2, goal), Some(4 * 9 + 5));
        assert_eq!(labels.nearest_in_component(0, goal), None);
        assert_eq!(labels.nearest_in_component(9, goal), None);
        // Standing on the wall: both sides are one step away, the lower index wins.
        assert_eq!(labels.nearest_passable_near(goal, 2), Some(4 * 9 + 3));
        assert_eq!(labels.nearest_passable_near(goal, 0), None);
        Ok(())
    }
}
