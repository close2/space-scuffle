//! Helpers shared by every unit-creating mechanism: where a created unit may stand and how long a
//! timed life lasts (plan `2026-12-01-death-spawns-and-hangar-commands` D-4).
//!
//! # Responsibility
//! Owns the placement search a created unit is put through (the effect engine's ring search over
//! terrain, structures, the map edge and, with placement enabled, other units), the commit that
//! keeps a batch's unit occupancy current, and the draw of a created unit's timed life from the
//! world's seeded generator. The search and the draw were written for the broodlings plan's
//! impact spawns (its D-4, D-5) and moved here when death spawns needed them; the units were added
//! by plan `2026-11-27-missile-throws-and-escorts` Amendment 1 (Q0145 (c), B-236).
//!
//! # How it fits
//! [`crate::combat_resolution`]'s impact spawns and [`super::death_spawns`] call these while they
//! create units through the production spawn transaction, one [`SpawnOccupancy`] per batch.
//! Placement reads the movement module's motion policy, footprint test and collision classes,
//! and the unit occupancy the production exit search also reads
//! ([`SimWorld::rebuild_production_occupancy`], [`SimWorld::occupancy_overlaps`]); nothing here
//! edits movement state.
//!
//! # Invariants
//! - A search range of 0 (`CreateFlags Placement 0`: no placement check) tries the centre
//!   against terrain, structures and the map edge alone, never other units, as before Amendment 1.
//! - A search range above 0 (placement enabled) also refuses a point where the created unit's
//!   collision disc would overlap a live, shown unit whose collision class its own touches, as
//!   movement's contact sees them: touching discs are free, a burrowed body or another class
//!   never blocks, air and ground keep their own classes. Units created earlier in the same batch
//!   count, because [`SimWorld::commit_placed_spawn`] adds each to the occupancy.
//! - The occupancy is rebuilt from the live units once per batch, before the batch's first
//!   search with placement enabled; each point then reads only the occupancy's buckets near it.
//! - The rings are tried in a fixed order (the centre, then 0.5, 1.0, … world units, eight
//!   directions each, counter-clockwise from +x), so the chosen point is deterministic; a point is
//!   tested against terrain before units, and the units only decide among terrain-valid points.
//! - A warp-in's point (plan `2026-12-02-morphs-larva-warpin-power` D-13) is tested alone, with
//!   placement enabled, against an occupancy rebuilt for that test.
//! - A timed life draws exactly one integer from the world's generator when its random extra is
//!   positive, and none otherwise, so the generator's position is a function of the spawns made.

use crate::base_side::BaseSide;
use crate::entity::Entity;
use crate::movement::geometry::ground_footprint_connected;
use crate::movement::{collision_class_of, MotionPolicy, MovementLayer};
use crate::production::{PreparedSpawn, ProductionInvariant};
use crate::world::SimWorld;
use rand::Rng;
use sim_types::{CollisionClass, EntityId, SimAngle, SimScalar, SimVec2, TimedLifeSpec};

/// Step between the rings of the placement search, world units (the effect engine's ring step).
pub(crate) const RING_STEP: SimScalar = SimScalar::HALF;

/// Directions searched on each ring, counter-clockwise from +x.
pub(crate) const RING_DIRECTIONS: i32 = 8;

/// Whether one batch of created units (one tick's impact spawns, or one tick's death spawns) has
/// rebuilt the unit occupancy its placement reads (plan `2026-11-27-missile-throws-and-escorts`
/// Amendment 1). A batch starts with none and rebuilds it on its first search with placement
/// enabled; from then on every unit the batch commits is added to it.
#[derive(Debug, Default)]
pub(crate) struct SpawnOccupancy {
    /// The occupancy holds every live unit of the batch's world, the batch's own included.
    ready: bool,
    /// Places found for units of the batch that are not committed yet (a hatching pair, plan
    /// `2026-12-05-half-unit-supply` D-6): centre, collision radius and class. A later search of
    /// the batch avoids them as it avoids committed units.
    reserved: Vec<(SimVec2, SimScalar, CollisionClass)>,
}

/// Whether discs of radius `a_radius` at `a` and `b_radius` at `b` overlap; touching discs do
/// not. Exact: the axis differences and the squares are taken in 128-bit integers of the raw
/// Q32.32 values, as the production occupancy's test does.
pub(crate) fn discs_overlap(
    a: SimVec2,
    a_radius: SimScalar,
    b: SimVec2,
    b_radius: SimScalar,
) -> bool {
    let dx = (i128::from(a.x.raw()) - i128::from(b.x.raw())).unsigned_abs();
    let dy = (i128::from(a.y.raw()) - i128::from(b.y.raw())).unsigned_abs();
    let sum = (i128::from(a_radius.raw()) + i128::from(b_radius.raw())).unsigned_abs();
    dx < sum && dy < sum && dx * dx < sum * sum - dy * dy
}

impl SimWorld {
    /// The first point valid for the not yet committed `unit` among `centre`, then the eight
    /// directions (counter-clockwise from +x) at 0.5, 1.0, … up to `range` world units: the rings
    /// of the effect engine's placement search. A point is valid on the unit's movement layer
    /// against terrain, structures and the map edge, as for a displacement's landing; with a
    /// `range` above 0 (placement enabled) its collision disc must also overlap no unit it collides
    /// with (Amendment 1, Q0145 (c)), read through `occupancy`, which this rebuilds on the batch's
    /// first such search. `Ok(None)` when no point within `range` is valid (a `range` of 0 tries
    /// `centre` alone, against terrain only: `Placement 0`).
    ///
    /// # Errors
    /// A [`ProductionInvariant`] when the occupancy cannot be rebuilt or the created unit's
    /// archetype is missing; the caller reports it and creates nothing.
    pub(crate) fn spawn_place(
        &mut self,
        occupancy: &mut SpawnOccupancy,
        unit: &Entity,
        centre: SimVec2,
        range: SimScalar,
    ) -> Result<Option<SimVec2>, ProductionInvariant> {
        self.spawn_place_from(BaseSide::South, occupancy, unit, centre, range)
    }

    /// [`Self::spawn_place`] with the directions of its search turned onto `side`, for a unit
    /// placed relative to a base ([`crate::base_side`]): the turned base finds the turned point.
    ///
    /// # Errors
    /// Those of [`Self::spawn_place`].
    pub(crate) fn spawn_place_from(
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
        let body = if range > SimScalar::ZERO {
            if !occupancy.ready {
                self.rebuild_production_occupancy()?;
                occupancy.ready = true;
            }
            let arch = self.catalog.get(unit.unit_type_id).map_err(|_| {
                ProductionInvariant::MissingArchetype {
                    entity: unit.id,
                    unit_type: unit.unit_type_id,
                }
            })?;
            Some((
                arch.collision_radius,
                collision_class_of(
                    (&self.catalog, self.stance_research()),
                    unit,
                    arch,
                    policy.layer,
                ),
            ))
        } else {
            None
        };
        if self.spawn_point_free(&policy, body, &occupancy.reserved, centre)? {
            return Ok(Some(centre));
        }
        let mut distance = RING_STEP;
        while distance <= range {
            for step in 0..RING_DIRECTIONS {
                let angle = SimAngle::from_degrees(360 / RING_DIRECTIONS * step);
                let offset = SimVec2::new(angle.cos(), angle.sin()) * distance;
                let point = centre + side.turn(offset);
                if self.spawn_point_free(&policy, body, &occupancy.reserved, point)? {
                    return Ok(Some(point));
                }
            }
            distance = distance.saturating_add(RING_STEP);
        }
        Ok(None)
    }

    /// Whether the not yet committed `unit` may appear with its centre exactly at `point` (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-13, a warp-in): the test [`Self::spawn_place`]
    /// makes of each point with placement enabled (inside the layer's walkable area, a connected
    /// footprint on the ground, no overlap with a unit it collides with), at `point` alone. The
    /// occupancy is rebuilt from the live units first.
    ///
    /// # Errors
    /// A [`ProductionInvariant`] when the occupancy cannot be rebuilt or the unit's archetype is
    /// missing.
    pub(crate) fn point_takes_unit(
        &mut self,
        unit: &Entity,
        point: SimVec2,
    ) -> Result<bool, ProductionInvariant> {
        let Ok(policy) =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), unit)
        else {
            return Ok(false);
        };
        self.rebuild_production_occupancy()?;
        let arch = self.catalog.get(unit.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: unit.id,
                unit_type: unit.unit_type_id,
            }
        })?;
        let body = (
            arch.collision_radius,
            collision_class_of(
                (&self.catalog, self.stance_research()),
                unit,
                arch,
                policy.layer,
            ),
        );
        self.spawn_point_free(&policy, Some(body), &[], point)
    }

    /// Reserves `point` for the not yet committed `unit` in `occupancy`, so the batch's later
    /// searches avoid it until the batch commits (plan `2026-12-05-half-unit-supply` D-6). Has no
    /// effect on a unit without a motion policy.
    ///
    /// # Errors
    /// [`ProductionInvariant::MissingArchetype`] when the unit's archetype is missing.
    pub(crate) fn reserve_place(
        &self,
        occupancy: &mut SpawnOccupancy,
        unit: &Entity,
        point: SimVec2,
    ) -> Result<(), ProductionInvariant> {
        let Ok(policy) =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), unit)
        else {
            return Ok(());
        };
        let arch = self.catalog.get(unit.unit_type_id).map_err(|_| {
            ProductionInvariant::MissingArchetype {
                entity: unit.id,
                unit_type: unit.unit_type_id,
            }
        })?;
        occupancy.reserved.push((
            point,
            arch.collision_radius,
            collision_class_of(
                (&self.catalog, self.stance_research()),
                unit,
                arch,
                policy.layer,
            ),
        ));
        Ok(())
    }

    /// Whether `point` takes a created unit of motion `policy`: inside the layer's walkable area,
    /// with a connected footprint on the ground, and, for a `body` (collision radius and class,
    /// placement enabled), overlapping no unit of the occupancy it collides with.
    fn spawn_point_free(
        &mut self,
        policy: &MotionPolicy,
        body: Option<(SimScalar, CollisionClass)>,
        reserved: &[(SimVec2, SimScalar, CollisionClass)],
        point: SimVec2,
    ) -> Result<bool, ProductionInvariant> {
        let terrain = policy.contains(&self.map, point)
            && (policy.layer != MovementLayer::Ground
                || ground_footprint_connected(
                    &self.map,
                    policy.step_class,
                    point,
                    point,
                    policy.terrain_radius(),
                    None,
                ));
        match body {
            Some((radius, class)) if terrain => {
                Ok(!reserved.iter().any(|&(at, other, other_class)| {
                    class.touches(other_class) && discs_overlap(point, radius, at, other)
                }) && !self.occupancy_overlaps(point, radius, class)?)
            }
            _ => Ok(terrain),
        }
    }

    /// Commits `prepared` (placed by [`Self::spawn_place`]) through the production spawn
    /// transaction and, once `occupancy` is rebuilt, adds it there, so the batch's later
    /// placements see it. Returns the new unit's id.
    pub(crate) fn commit_placed_spawn(
        &mut self,
        occupancy: &SpawnOccupancy,
        prepared: PreparedSpawn,
    ) -> EntityId {
        let (owner, position) = (prepared.entity.owner, prepared.entity.position);
        let radius = prepared.radius;
        let id = self.commit_spawn(prepared);
        if occupancy.ready {
            self.production.occupancy.insert(id, owner, position);
            self.production.max_radius = self.production.max_radius.max(radius);
        }
        id
    }

    /// The ticks of life a created unit gets from `life` (plan `2026-11-28-broodlings` D-5):
    /// `ticks` plus a uniform draw of 0 to `random_extra_ticks` inclusive from the world's
    /// generator (no draw when it is 0). `None` for a unit created without a timed life.
    pub(crate) fn draw_timed_life(&mut self, life: Option<TimedLifeSpec>) -> Option<u16> {
        life.map(|life| {
            let extra = if life.random_extra_ticks == 0 {
                0
            } else {
                self.rng.gen_range::<u16, _>(0..=life.random_extra_ticks)
            };
            life.ticks.saturating_add(extra)
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    //! Plan `2026-11-28-broodlings` D-4, D-5 (moved by plan
    //! `2026-12-01-death-spawns-and-hangar-commands` D-4): the placement search and the clock draw.
    use super::{SpawnOccupancy, RING_DIRECTIONS, RING_STEP};
    use crate::movement::geometry::ground_footprint_connected;
    use crate::movement::{MotionPolicy, MovementLayer};
    use crate::test_support::world;
    use crate::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerId, SimAngle, SimScalar, SimVec2, TimedLifeSpec, UnitTypeId};

    /// The first shipped ground unit and a structure type, by id.
    fn ground_and_structure(world: &SimWorld) -> (UnitTypeId, UnitTypeId) {
        let mut ground: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|a| a.unit_type_id)
            .collect();
        ground.sort();
        let mut domes: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| matches!(a.shape, sim_types::ShapeKind::BuildingDome { .. }))
            .map(|a| a.unit_type_id)
            .collect();
        domes.sort();
        (ground[0], domes[0])
    }

    /// An open point is its own place; a point inside a structure moves to the first ring point
    /// clear of it, within the range; a range too short finds none.
    #[test]
    fn the_search_takes_the_centre_or_the_first_clear_ring_point() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0))).expect("map");
        let mut world = world(map, 1);
        let (unit, dome) = ground_and_structure(&world);
        let structure = world
            .spawn_structure(dome, PlayerId(1), 20, 20)
            .expect("a structure");
        let centre = world.entities[&structure].position;
        let probe = world
            .prepare_spawn(unit, PlayerId(0), centre, sim_types::Supply::ZERO)
            .expect("a spawn")
            .entity;
        let open = SimVec2::from_i32(5, 5);
        let mut batch = SpawnOccupancy::default();
        assert_eq!(
            world.spawn_place(&mut batch, &probe, open, SimScalar::ZERO),
            Ok(Some(open))
        );
        let place = world
            .spawn_place(&mut batch, &probe, centre, SimScalar::from_i32(5))
            .expect("a search")
            .expect("a place within 5");
        assert!(place.distance(centre) <= SimScalar::from_i32(5));
        assert_ne!(place, centre);
        assert_eq!(
            world.spawn_place(&mut batch, &probe, centre, SimScalar::ZERO),
            Ok(None)
        );
    }

    /// The search as it was before Amendment 1, terrain, structures and the map edge only: the
    /// reference a world with no units must reproduce exactly.
    fn terrain_only(
        world: &SimWorld,
        unit: &crate::Entity,
        centre: SimVec2,
        range: SimScalar,
    ) -> Option<SimVec2> {
        let policy =
            MotionPolicy::resolve(&world.catalog, &world.map, world.stance_research(), unit)
                .ok()?;
        let valid = |point: SimVec2| {
            policy.contains(&world.map, point)
                && (policy.layer != MovementLayer::Ground
                    || ground_footprint_connected(
                        &world.map,
                        policy.step_class,
                        point,
                        point,
                        policy.terrain_radius(),
                        None,
                    ))
        };
        if valid(centre) {
            return Some(centre);
        }
        let mut distance = RING_STEP;
        while distance <= range {
            for step in 0..RING_DIRECTIONS {
                let angle = SimAngle::from_degrees(360 / RING_DIRECTIONS * step);
                let point = centre + SimVec2::new(angle.cos(), angle.sin()) * distance;
                if valid(point) {
                    return Some(point);
                }
            }
            distance = distance.saturating_add(RING_STEP);
        }
        None
    }

    /// Amendment 1: with no unit on the map, the search with placement enabled chooses exactly
    /// the point the terrain-only search chose, on and around a structure and at the map edge,
    /// for every range, so a world without units nearby places byte-identically to before.
    #[test]
    fn with_no_units_the_search_is_the_terrain_search() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0))).expect("map");
        let mut world = world(map, 3);
        let (unit, dome) = ground_and_structure(&world);
        world
            .spawn_structure(dome, PlayerId(1), 20, 20)
            .expect("a structure");
        let probe = world
            .prepare_spawn(
                unit,
                PlayerId(0),
                SimVec2::from_i32(5, 5),
                sim_types::Supply::ZERO,
            )
            .expect("a spawn")
            .entity;
        let mut batch = SpawnOccupancy::default();
        for x in (0..48).step_by(3) {
            for y in (0..48).step_by(3) {
                let centre =
                    SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::ZERO);
                for range in [0, 1, 5] {
                    let range = SimScalar::from_i32(range);
                    assert_eq!(
                        world.spawn_place(&mut batch, &probe, centre, range),
                        Ok(terrain_only(&world, &probe, centre, range)),
                        "{centre:?} within {range:?}"
                    );
                }
            }
        }
    }

    /// The first two ground units (by id) sharing the ground class, and the first air unit.
    fn ground_pair_and_air(world: &SimWorld) -> (UnitTypeId, UnitTypeId, UnitTypeId) {
        let mut ground: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.collision_class.is_none()
                    && a.modes.is_empty()
                    && a.capabilities.modes.is_empty()
            })
            .map(|a| a.unit_type_id)
            .collect();
        ground.sort();
        let mut air: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Air && a.collision_class.is_none()
            })
            .map(|a| a.unit_type_id)
            .collect();
        air.sort();
        (ground[0], ground[1], air[0])
    }

    /// Amendment 1 (Q0145 (c)): with placement enabled, a unit standing on the centre moves the
    /// created unit to the first ring point clear of its disc (touching allowed), in ring order;
    /// with a range of 0 (`Placement 0`) the unit never blocks; a body of another collision class
    /// (an air unit over a ground spawn) never blocks.
    #[test]
    fn a_unit_on_the_centre_moves_the_spawn_to_the_first_clear_ring_point() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0))).expect("map");
        let mut world = world(map, 4);
        let (made, standing, flyer) = ground_pair_and_air(&world);
        let centre = SimVec2::from_i32(20, 20);
        let probe = world
            .prepare_spawn(made, PlayerId(0), centre, sim_types::Supply::ZERO)
            .expect("a spawn")
            .entity;
        world
            .spawn_unit(flyer, PlayerId(1), centre)
            .expect("an air unit");
        let range = SimScalar::from_i32(5);
        let mut batch = SpawnOccupancy::default();
        assert_eq!(
            world.spawn_place(&mut batch, &probe, centre, range),
            Ok(Some(centre)),
            "an air body does not block a ground spawn"
        );
        world
            .spawn_unit(standing, PlayerId(1), centre)
            .expect("a ground unit");
        let mut batch = SpawnOccupancy::default();
        let place = world
            .spawn_place(&mut batch, &probe, centre, range)
            .expect("a search")
            .expect("a place");
        let reach = world.catalog.get(made).expect("made").collision_radius
            + world
                .catalog
                .get(standing)
                .expect("standing")
                .collision_radius;
        assert!(
            place.distance(centre) >= reach,
            "clear of the standing disc"
        );
        assert!(
            place.distance(centre) < reach + RING_STEP,
            "on the first ring clear of it"
        );
        assert_eq!(place.y, centre.y, "the first direction of its ring, +x");
        let mut fresh = SpawnOccupancy::default();
        assert_eq!(
            world.spawn_place(&mut fresh, &probe, centre, SimScalar::ZERO),
            Ok(Some(centre)),
            "Placement 0 never reads units"
        );
    }

    /// Amendment 1: a unit committed by the batch is in its occupancy, so the next unit of the
    /// same batch does not land on it; every one of eight lands clear of the others.
    #[test]
    fn a_batch_sees_the_units_it_created() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0))).expect("map");
        let mut world = world(map, 6);
        let (made, _, _) = ground_pair_and_air(&world);
        let centre = SimVec2::from_i32(20, 20);
        let radius = world.catalog.get(made).expect("made").collision_radius;
        let mut batch = SpawnOccupancy::default();
        let mut places: Vec<SimVec2> = Vec::new();
        for _ in 0..8 {
            let mut prepared = world
                .prepare_spawn(made, PlayerId(0), centre, sim_types::Supply::ZERO)
                .expect("a spawn");
            let place = world
                .spawn_place(&mut batch, &prepared.entity, centre, SimScalar::from_i32(5))
                .expect("a search")
                .expect("a place");
            prepared.entity.position = place;
            prepared.entity.pos_at_tick_start = place;
            world.commit_placed_spawn(&batch, prepared);
            places.push(place);
        }
        assert_eq!(places[0], centre, "the first takes the free centre");
        for (i, a) in places.iter().enumerate() {
            for b in &places[i + 1..] {
                assert!(a.distance(*b) >= radius + radius, "{a:?} and {b:?} overlap");
            }
        }
    }

    /// No timed life draws nothing; a fixed one draws nothing and gives its ticks; a random
    /// extra draws once per call, within `ticks ..= ticks + extra`, the same for the same seed.
    #[test]
    fn the_clock_draws_once_per_unit_only_when_it_varies() {
        let map = || GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0))).expect("map");
        let mut first = world(map(), 9);
        let start = first.rng.get_word_pos();
        assert_eq!(first.draw_timed_life(None), None);
        let fixed = TimedLifeSpec {
            ticks: 143,
            random_extra_ticks: 0,
        };
        assert_eq!(first.draw_timed_life(Some(fixed)), Some(143));
        assert_eq!(first.rng.get_word_pos(), start, "no draw without an extra");
        let varying = TimedLifeSpec {
            ticks: 143,
            random_extra_ticks: 5,
        };
        let drawn: Vec<_> = (0..64)
            .map(|_| first.draw_timed_life(Some(varying)).expect("a clock"))
            .collect();
        assert!(drawn.iter().all(|ticks| (143..=148).contains(ticks)));
        assert_ne!(first.rng.get_word_pos(), start);
        let mut second = world(map(), 9);
        let again: Vec<_> = (0..64)
            .map(|_| second.draw_timed_life(Some(varying)).expect("a clock"))
            .collect();
        assert_eq!(drawn, again);
    }
}
