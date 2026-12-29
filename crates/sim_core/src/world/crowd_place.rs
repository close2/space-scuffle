//! A place for a created unit beyond a crowd: the nearest free one it can be walked to.
//!
//! # Responsibility
//! Owns [`SimWorld::place_past_crowd`], the wide search of an egg whose ring search
//! (`SimWorld::spawn_place_from`) found nothing because units stand on every point of it. The
//! rings have eight directions and ask nothing about the way, which is right within a few world
//! units and wrong further out: there they miss most of the room and could put a unit over a
//! cliff.
//!
//! # How it works
//! The places are a lattice of half world units through the egg. They are tried nearest first,
//! as the crow flies, and the first one that is free of units and terrain and that the unit's
//! body can walk to is taken. The walk is a flood over the same lattice with the footprint test
//! of movement and spawns, so a cliff, a wall of buildings and a mineral line stop it. It never
//! leaves the search's range, so a place whose way round is long is not found. Other units do not
//! stop the walk: they step aside for one that moves.
//!
//! # Invariants
//! - The answer is a function of the world and the arguments; nothing is kept between searches.
//! - Turning the world and `side` by half a turn turns the answer by half a turn, bit for bit:
//!   the lattice is laid through the egg and ties are broken in the frame of `side`.
//! - A gap less than half a world unit wider than the body may lie between two lattice points;
//!   it then counts as closed. The search errs towards waiting, never towards a cut-off place.

use super::spawns::{discs_overlap, SpawnOccupancy, RING_STEP};
use crate::base_side::BaseSide;
use crate::entity::Entity;
use crate::movement::geometry::ground_footprint_connected;
use crate::movement::{MotionPolicy, MovementLayer};
use crate::production::ProductionInvariant;
use crate::world::SimWorld;
use sim_map::GameMap;
use sim_types::{SimScalar, SimVec2};

/// A lattice point: steps of [`RING_STEP`] from the centre, in the frame of the search's side.
type Node = (i32, i32);

/// The lattice points a body has been found to reach from the centre, grown on demand.
struct Walk<'a> {
    map: &'a GameMap,
    policy: MotionPolicy,
    side: BaseSide,
    centre: SimVec2,
    /// The search's range in lattice steps.
    steps: i32,
    /// One flag per point of the square of `2 * steps + 1` points round the centre.
    reached: Vec<bool>,
    /// Points reached whose neighbours have not been looked at.
    open: Vec<Node>,
}

impl<'a> Walk<'a> {
    /// A walk that starts at `centre`. A body that does not fit there, between a hall and a cliff
    /// for instance, starts at the points where it fits up to twice its terrain radius away, if
    /// its centre has a clear line to them.
    fn new(
        map: &'a GameMap,
        policy: MotionPolicy,
        side: BaseSide,
        centre: SimVec2,
        steps: i32,
    ) -> Self {
        let width = usize::try_from(2 * steps + 1).unwrap_or(0);
        let mut walk = Self {
            map,
            policy,
            side,
            centre,
            steps,
            reached: vec![false; width * width],
            open: Vec::new(),
        };
        if walk.passes(centre, centre) {
            walk.reach((0, 0));
            return walk;
        }
        let leave = lattice_floor(policy.terrain_radius() * 2).min(steps);
        for node in disc(leave) {
            let point = walk.point(node);
            if policy.permits_segment(map, centre, point) && walk.passes(point, point) {
                walk.reach(node);
            }
        }
        walk
    }

    /// The world position of `node`.
    fn point(&self, (x, y): Node) -> SimVec2 {
        let offset = SimVec2::from_i32(x, y) * RING_STEP;
        self.centre + self.side.turn(offset)
    }

    /// Whether the body can go straight from `start` to `end` as far as terrain, structures,
    /// resource nodes and the map edge are concerned.
    fn passes(&self, start: SimVec2, end: SimVec2) -> bool {
        self.policy.contains(self.map, end)
            && (self.policy.layer != MovementLayer::Ground
                || ground_footprint_connected(
                    self.map,
                    self.policy.step_class,
                    start,
                    end,
                    self.policy.terrain_radius(),
                    None,
                ))
    }

    /// The flag of `node`; `None` beyond the range.
    fn index(&self, (x, y): Node) -> Option<usize> {
        if x * x + y * y > self.steps * self.steps {
            return None;
        }
        usize::try_from((y + self.steps) * (2 * self.steps + 1) + x + self.steps).ok()
    }

    fn is_reached(&self, node: Node) -> bool {
        self.index(node).is_some_and(|index| self.reached[index])
    }

    fn reach(&mut self, node: Node) {
        if let Some(index) = self.index(node) {
            if !self.reached[index] {
                self.reached[index] = true;
                self.open.push(node);
            }
        }
    }

    /// Whether every point the body can walk to has been reached.
    fn is_over(&self) -> bool {
        self.open.is_empty()
    }

    /// One flag per lattice point, as in `reached`: whether a disc of `radius` there would overlap
    /// one of `bodies` (centre and collision radius).
    // PERFORMANCE RATIONALE:
    // Why: The range holds some two thousand points and an army of hundreds; testing each point
    // against each body took two thirds of a search that finds no room.
    // What: Each body marks the few points near it.
    // Trade-off: The bodies are turned back into the lattice's frame to find those points.
    fn taken(&self, bodies: &[(SimVec2, SimScalar)], radius: SimScalar) -> Vec<bool> {
        let mut taken = vec![false; self.reached.len()];
        for &(at, other) in bodies {
            let offset = self.side.turn_back(at - self.centre);
            let reach = radius + other;
            let first = |middle: SimScalar| lattice_floor(middle - reach);
            let last = |middle: SimScalar| lattice_floor(middle + reach);
            for y in first(offset.y)..=last(offset.y) {
                for x in first(offset.x)..=last(offset.x) {
                    if let Some(index) = self.index((x, y)) {
                        taken[index] |= discs_overlap(self.point((x, y)), radius, at, other);
                    }
                }
            }
        }
        taken
    }

    /// Whether the body can walk to `node` without leaving the range.
    // PERFORMANCE RATIONALE:
    // Why: A flood of the whole range tests several thousand footprints, 1.5 to 2.5 ms in all, and
    // the place asked for can nearly always be reached.
    // What: The flood goes on from the reached point nearest to the place, stops when it is there
    // and resumes for the next one. The order never changes which points can be reached.
    // Trade-off: The open points are searched for the nearest at every step. There are a few
    // dozen, and a footprint test costs more.
    fn leads_to(&mut self, node: Node) -> bool {
        while !self.is_reached(node) {
            let nearest = (0..self.open.len()).min_by_key(|&at| {
                let (x, y) = (self.open[at].0 - node.0, self.open[at].1 - node.1);
                x * x + y * y
            });
            let Some(nearest) = nearest else {
                return false;
            };
            let (x, y) = self.open.swap_remove(nearest);
            let from = self.point((x, y));
            for next in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                if self.index(next).is_some()
                    && !self.is_reached(next)
                    && self.passes(from, self.point(next))
                {
                    self.reach(next);
                }
            }
        }
        true
    }
}

/// The last lattice step at or below `distance` world units along an axis.
fn lattice_floor(distance: SimScalar) -> i32 {
    // Half world units: the raw value has 32 fraction bits.
    const _: () = assert!(RING_STEP.raw() == 1 << 31);
    i32::try_from(distance.raw() >> 31).unwrap_or(i32::MAX)
}

/// The lattice points within `steps` steps of the centre, row by row.
fn disc(steps: i32) -> impl Iterator<Item = Node> {
    (-steps..=steps)
        .flat_map(move |y| (-steps..=steps).map(move |x| (x, y)))
        .filter(move |&(x, y)| x * x + y * y <= steps * steps)
}

impl SimWorld {
    /// The free place nearest to `centre` that the not yet committed `unit` can walk to from
    /// there without going further than `range` world units from it (module docs); `None` when
    /// there is none. Free means what it means for [`Self::spawn_place`], and `occupancy` is read
    /// and rebuilt as there. Of places equally near, the one furthest towards `side` is taken.
    ///
    /// # Errors
    /// Those of [`Self::spawn_place`].
    pub(crate) fn place_past_crowd(
        &mut self,
        side: BaseSide,
        occupancy: &mut SpawnOccupancy,
        unit: &Entity,
        centre: SimVec2,
        range: SimScalar,
    ) -> Result<Option<SimVec2>, ProductionInvariant> {
        let Ok(policy) =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), unit)
        else {
            return Ok(None);
        };
        let body = self.placed_body(&policy, unit)?;
        self.list_bodies(occupancy, body, centre, range)?;
        let map_steps = 2 * self.map.width().max(self.map.height());
        let steps = lattice_floor(range).min(i32::try_from(map_steps).unwrap_or(i32::MAX));
        let mut walk = Walk::new(&self.map, policy, side, centre, steps);
        let taken = walk.taken(occupancy.bodies(), body.0);
        let mut places: Vec<Node> = disc(steps)
            .filter(|&node| walk.index(node).is_some_and(|index| !taken[index]))
            .collect();
        places.sort_unstable_by_key(|&(x, y)| (x * x + y * y, y, x));
        for node in places {
            let point = walk.point(node);
            if (walk.is_reached(node) || !walk.is_over())
                && walk.passes(point, point)
                && walk.leads_to(node)
            {
                return Ok(Some(point));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    //! What stops the walk and what does not, by the place taken past a crowd that fills the near
    //! side of a map: open ground, a cliff, a wall of buildings, a wall with an end.
    use super::*;
    use crate::test_support::world;
    use sim_map::{CliffLevel, MapCell};
    use sim_types::{MoverType, PlayerId, ShapeKind, Supply, UnitTypeId};

    const SIZE: u32 = 48;
    const RANGE: i32 = 12;
    /// Where the egg stands.
    const EGG: SimVec2 = SimVec2::from_i32(20, 20);
    /// The first column of what separates the crowd's side from the empty one.
    const WALL: u32 = 25;

    fn cells(x: u32) -> SimScalar {
        SimScalar::from_num(x)
    }

    /// A flat world in which the cells `raised` names lie one cliff level higher.
    fn terrain(raised: impl Fn(u32, u32) -> bool) -> SimWorld {
        let mut map =
            GameMap::new(SIZE, SIZE, MapCell::default_ground(CliffLevel(0))).expect("a map");
        for y in 0..SIZE {
            for x in 0..SIZE {
                if raised(x, y) {
                    *map.cell_mut(x, y).expect("a cell") = MapCell::default_ground(CliffLevel(1));
                }
            }
        }
        world(map, 1)
    }

    /// The first plain unit, by id, that moves as `mover`.
    fn mover(world: &SimWorld, mover: MoverType) -> UnitTypeId {
        world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == mover
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.collision_class.is_none()
                    && a.capabilities.cliff_traversal.is_none()
            })
            .map(|a| a.unit_type_id)
            .min()
            .expect("a unit")
    }

    /// A unit in the middle of every cell from `low` up to but without `high`, `turned` by half a
    /// turn about the map's centre if asked: too close for another between them.
    fn crowd(world: &mut SimWorld, low: (i32, i32), high: (i32, i32), turned: bool) {
        let kind = mover(world, MoverType::Ground);
        let middle = SimVec2::new(SimScalar::HALF, SimScalar::HALF);
        for (x, y) in (low.0..high.0).flat_map(|x| (low.1..high.1).map(move |y| (x, y))) {
            let at = turn(SimVec2::from_i32(x, y) + middle, turned);
            world.spawn_unit(kind, PlayerId(0), at).expect("a unit");
        }
    }

    fn turn(point: SimVec2, turned: bool) -> SimVec2 {
        if turned {
            SimVec2::new(cells(SIZE) - point.x, cells(SIZE) - point.y)
        } else {
            point
        }
    }

    fn place(world: &mut SimWorld, by: MoverType, egg: SimVec2, side: BaseSide) -> Option<SimVec2> {
        let unit = mover(world, by);
        let probe = world
            .prepare_spawn(unit, PlayerId(0), egg, Supply::ZERO)
            .expect("a spawn")
            .entity;
        let mut batch = SpawnOccupancy::default();
        world
            .place_past_crowd(side, &mut batch, &probe, egg, SimScalar::from_i32(RANGE))
            .expect("a search")
    }

    /// The crowd of these tests: everything west of the wall within the range but for the far
    /// south, so the empty side beyond the wall is nearest.
    fn crowd_west(world: &mut SimWorld) {
        crowd(world, (7, 10), (25, 34), false);
    }

    /// On open ground the empty side is taken, right behind the crowd.
    #[test]
    fn the_nearest_room_past_a_crowd_is_taken() {
        let mut world = terrain(|_, _| false);
        crowd_west(&mut world);
        let at = place(&mut world, MoverType::Ground, EGG, BaseSide::South).expect("room");
        assert!(at.x > cells(WALL), "{at:?}");
        assert!(at.distance(EGG) < SimScalar::from_i32(6), "{at:?}");
    }

    /// Behind a cliff the same room is no room for a walker, who appears further off on the egg's
    /// own ground; a flyer is not stopped.
    #[test]
    fn a_cliff_stops_a_walker_and_no_flyer() {
        let mut world = terrain(|x, _| x >= WALL);
        crowd_west(&mut world);
        let at = place(&mut world, MoverType::Ground, EGG, BaseSide::South).expect("room");
        assert!(
            at.x < cells(WALL) && at.y < SimScalar::from_i32(10),
            "{at:?}"
        );
        assert_eq!(
            place(&mut world, MoverType::Air, EGG, BaseSide::South),
            Some(EGG)
        );
    }

    /// A closed row of buildings stops the walk like a cliff.
    #[test]
    fn a_wall_of_buildings_is_not_crossed() {
        let mut world = terrain(|_, _| false);
        let (width, dome) = world
            .catalog
            .archetypes()
            .filter_map(|a| match a.shape {
                ShapeKind::BuildingDome { footprint_w, .. } => Some((footprint_w, a.unit_type_id)),
                ShapeKind::UnitSphere => None,
            })
            .filter(|&(width, _)| width > 1)
            .min()
            .expect("a building");
        // The row closes itself: a building over the one before it is refused.
        let placed = (0..SIZE)
            .filter(|&y| world.spawn_structure(dome, PlayerId(0), WALL, y).is_ok())
            .count();
        assert!(placed > 5, "{placed} buildings");
        crowd_west(&mut world);
        let at = place(&mut world, MoverType::Ground, EGG, BaseSide::South).expect("room");
        assert!(at.x < cells(WALL + u32::from(width) / 2), "{at:?}");
    }

    /// A wall with an end near by is walked round; when the way round leaves the range, the room
    /// behind it does not count.
    #[test]
    fn a_wall_is_walked_round_only_within_the_range() {
        for (end, reached) in [(24, true), (40, false)] {
            let mut world = terrain(|x, y| x == WALL && y < end);
            crowd(&mut world, (7, 7), (25, 34), false);
            let at = place(&mut world, MoverType::Ground, EGG, BaseSide::South);
            assert_eq!(at.is_some(), reached, "a wall up to {end}: {at:?}");
            assert!(at.is_none_or(|at| at.x > cells(WALL)), "{at:?}");
        }
    }

    /// The base in the other corner gets the turned place, ties included.
    #[test]
    fn the_turned_base_gets_the_turned_place() {
        for cliff in [false, true] {
            let places = [false, true].map(|turned| {
                let mut world =
                    terrain(|x, _| cliff && if turned { x < SIZE - WALL } else { x >= WALL });
                crowd(&mut world, (16, 16), (25, 25), turned);
                let side = if turned {
                    BaseSide::North
                } else {
                    BaseSide::South
                };
                let at = place(&mut world, MoverType::Ground, turn(EGG, turned), side);
                turn(at.expect("room"), turned)
            });
            assert_ne!(places[0], EGG);
            assert_eq!(places[0], places[1], "cliff: {cliff}");
        }
    }
}
