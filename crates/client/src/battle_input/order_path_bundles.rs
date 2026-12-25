//! Which selected units share one drawn order path.
//!
//! # Responsibility
//! Owns the grouping of the selected units' published order paths into bundles. A group sent
//! somewhere gets one place for each unit, side by side, so a path for each unit would lie as a
//! coloured area over the fight; the units of a bundle are drawn as one path through the means
//! of their positions and places instead.
//!
//! # How it fits
//! [`super::order_path_marker`] fills an [`OrderPathBundles`] from the selection on every frame
//! and draws the legs [`OrderPathBundles::for_each_leg`] hands out; the minimap's marks
//! ([`crate::minimap::marks`]) do the same when they are rebuilt.
//!
//! # Invariants
//! - Two units share a bundle when their paths have the same kinds in the same order and lie
//!   beside each other all the way: starts within [`START_GAP`], each pair of places within
//!   [`PLACE_GAP`]; so do units that a chain of such neighbours connects. The bundles therefore
//!   do not depend on the order of the units, and split only where a gap opens.
//! - A unit alone in its bundle keeps its own path exactly.
//! - The buffers are retained, so a steady state allocates nothing.

use bevy::math::Vec2;
use sim_types::{OrderPathKind, OrderPathView};

/// Most distance, in world units on the map plane, between two neighbours of one marching crowd.
pub const START_GAP: f32 = 5.0;

/// Most distance, in world units on the map plane, between the places two neighbours of one
/// group are sent to.
pub const PLACE_GAP: f32 = 2.5;

/// One selected unit's path: where it stands and its places in the view's list.
#[derive(Debug, Clone, Copy)]
struct UnitPath {
    /// The unit's presented position on the map plane, world units.
    start: Vec2,
    /// Index of its first place in the view's list.
    first: usize,
    /// How many places it has.
    places: usize,
}

/// One leg of a bundle's path on the map plane, world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BundleLeg {
    /// The mean position of the units for the first leg, else the place before.
    pub from: Vec2,
    /// The mean of the units' places.
    pub to: Vec2,
    /// The kind of the order the leg leads into.
    pub kind: OrderPathKind,
}

/// The selected units' paths and the retained buffers that group them.
#[derive(Debug, Default)]
pub struct OrderPathBundles {
    /// The paths not yet in a bundle.
    loose: Vec<UnitPath>,
    /// The bundle being gathered.
    bundle: Vec<UnitPath>,
}

impl OrderPathBundles {
    /// Forgets every path and keeps the buffers.
    pub fn clear(&mut self) {
        self.loose.clear();
    }

    /// Adds the unit at `start` (map plane, world units) whose places are the `places` entries
    /// of the view's list from `first` on. A unit without a place has no path.
    pub fn push(&mut self, start: Vec2, first: usize, places: usize) {
        if places > 0 {
            self.loose.push(UnitPath {
                start,
                first,
                places,
            });
        }
    }

    // PERFORMANCE RATIONALE:
    // Why: This runs every frame of a battle for the whole selection.
    // What: Each bundle is gathered in place: neighbours move from one retained list to the
    // other, and the gathered list doubles as the queue of units whose neighbours are sought.
    // Trade-off: Every pair of paths may be compared once, where a grid would compare only near
    // ones; the distance of the starts rejects most pairs at once.
    /// Hands `draw` the legs of every bundle's path, each path from its start on, and leaves no
    /// path behind. `paths` is the view's list the paths were pushed from.
    pub fn for_each_leg(&mut self, paths: &[OrderPathView], mut draw: impl FnMut(BundleLeg)) {
        while let Some(seed) = self.loose.pop() {
            self.bundle.clear();
            self.bundle.push(seed);
            let mut next = 0;
            while let Some(&member) = self.bundle.get(next) {
                next += 1;
                let mut index = 0;
                while let Some(&other) = self.loose.get(index) {
                    if side_by_side(paths, member, other) {
                        self.bundle.push(other);
                        self.loose.swap_remove(index);
                    } else {
                        index += 1;
                    }
                }
            }
            let mut from = mean(self.bundle.iter().map(|unit| unit.start));
            for (step, place) in places_of(paths, seed).iter().enumerate() {
                let to = mean(
                    self.bundle
                        .iter()
                        .filter_map(|unit| places_of(paths, *unit).get(step))
                        .map(|place| Vec2::from_array(place.point)),
                );
                draw(BundleLeg {
                    from,
                    to,
                    kind: place.kind,
                });
                from = to;
            }
        }
    }
}

/// The places of `unit` in the view's list.
fn places_of(paths: &[OrderPathView], unit: UnitPath) -> &[OrderPathView] {
    paths
        .get(unit.first..unit.first + unit.places)
        .unwrap_or_default()
}

/// Whether two units walk beside each other all the way.
fn side_by_side(paths: &[OrderPathView], a: UnitPath, b: UnitPath) -> bool {
    let near = |p: Vec2, q: Vec2, gap: f32| p.distance_squared(q) <= gap * gap;
    a.places == b.places
        && near(a.start, b.start, START_GAP)
        && places_of(paths, a)
            .iter()
            .zip(places_of(paths, b))
            .all(|(p, q)| {
                p.kind == q.kind
                    && near(
                        Vec2::from_array(p.point),
                        Vec2::from_array(q.point),
                        PLACE_GAP,
                    )
            })
}

/// The mean of `points`, or the origin for none. One point is returned exactly.
fn mean(points: impl Iterator<Item = Vec2>) -> Vec2 {
    let (sum, count) = points.fold((Vec2::ZERO, 0.0_f32), |(sum, count), point| {
        (sum + point, count + 1.0)
    });
    sum / count.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::{BundleLeg, OrderPathBundles};
    use bevy::math::Vec2;
    use sim_types::{EntityId, OrderPathKind, OrderPathView};

    /// The legs drawn for units given as a start and the places of their orders.
    fn legs(units: &[(Vec2, &[(OrderPathKind, Vec2)])]) -> Vec<BundleLeg> {
        let mut paths = Vec::new();
        let mut bundles = OrderPathBundles::default();
        for ((start, places), id) in units.iter().zip(0_u32..) {
            bundles.push(*start, paths.len(), places.len());
            for ((kind, point), index) in places.iter().zip(0_u8..) {
                paths.push(OrderPathView {
                    entity: EntityId(id),
                    index,
                    kind: *kind,
                    point: point.to_array(),
                });
            }
        }
        let mut legs = Vec::new();
        bundles.for_each_leg(&paths, |leg| legs.push(leg));
        legs
    }

    const ATTACK: OrderPathKind = OrderPathKind::Attack;
    const MOVE: OrderPathKind = OrderPathKind::Move;

    #[test]
    fn a_group_with_a_queue_is_one_chained_path() {
        // The ends of the row are farther apart than one gap: the units between connect them.
        let places: Vec<_> = [0.0, 2.0, 4.0, 6.0]
            .map(|y| [(MOVE, Vec2::new(20.0, y)), (ATTACK, Vec2::new(40.0, y))])
            .to_vec();
        let units: Vec<_> = places
            .iter()
            .zip([0.0, 4.0, 8.0, 12.0])
            .map(|(places, y)| (Vec2::new(0.0, y), places.as_slice()))
            .collect();
        assert_eq!(
            legs(&units),
            [
                BundleLeg {
                    from: Vec2::new(0.0, 6.0),
                    to: Vec2::new(20.0, 3.0),
                    kind: MOVE,
                },
                BundleLeg {
                    from: Vec2::new(20.0, 3.0),
                    to: Vec2::new(40.0, 3.0),
                    kind: ATTACK,
                },
            ]
        );
    }

    #[test]
    fn different_orders_and_distant_units_keep_their_own_paths() {
        let goal = Vec2::new(20.0, 0.0);
        let attack = [(ATTACK, goal)];
        let walk = [(MOVE, goal)];
        let elsewhere = [(ATTACK, Vec2::new(20.0, 9.0))];
        let queued = [(ATTACK, goal), (ATTACK, Vec2::new(30.0, 0.0))];
        let drawn = legs(&[
            (Vec2::ZERO, &attack),
            (Vec2::X, &walk),
            (Vec2::Y, &elsewhere),
            (Vec2::NEG_Y, &queued),
            (Vec2::new(0.0, 30.0), &attack),
            (Vec2::NEG_X, &[]),
        ]);
        assert_eq!(drawn.len(), 6, "{drawn:?}");
        for (start, to) in [
            (Vec2::ZERO, goal),
            (Vec2::X, goal),
            (Vec2::Y, Vec2::new(20.0, 9.0)),
            (Vec2::new(0.0, 30.0), goal),
        ] {
            assert!(
                drawn.iter().any(|leg| leg.from == start && leg.to == to),
                "{start} to {to}: {drawn:?}"
            );
        }
    }
}
