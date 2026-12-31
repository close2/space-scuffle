//! Eggs: training a unit from a spawner's larva, and hatching it (plan
//! `2026-12-02-morphs-larva-warpin-power` D-9 and Amendment 1; 5.0.14 `LarvaTrain`, a
//! `CAbilTrain` with `MorphUnit Egg`, `KillOnCancel`, `KillOnFinish` and `WaitForFood 0`).
//!
//! # Responsibility
//! A larva's products are its archetype's morphs that hatch (a [`sim_types::MorphSpec`] with a
//! `hatch_range`, through the egg as cocoon). Two parts of the egg's life live here; the rest is
//! the unit morph's (`super::morph`):
//! - **Admission from the spawner** ([`SimWorld::admit_larva_product`]): `UnitOrder::Produce`
//!   given to a selection holding a spawner whose larva hatch into the product consumes the
//!   lowest-id standing larva of the first such spawner, in selection order, that has one; the
//!   larva is admitted to the morph exactly as `UnitOrder::Morph` given to that larva alone would
//!   be (a larva may also be given `UnitOrder::Morph` directly). The cost and supply are charged
//!   at once and refused, never waited for.
//! - **Hatching** ([`SimWorld::hatch_eggs`]): when an egg's morph ends, the egg leaves the world
//!   without a death and its spec's `count` products (two Zergling analogues from one egg, plan
//!   `2026-12-05-half-unit-supply` D-6) are created as new units, with consecutive ids, at the
//!   first free places within the spec's hatch range of the egg, or past a crowd at the nearest
//!   ones they can walk to within its crowd range, each avoiding those before it
//!   (the production spawn transaction, which moves the egg's supply into the units), and take
//!   the rally of the egg's spawner when that still stands. An egg short of a free place for any
//!   of them stays, creates none, and tries again on the next update.
//!
//! Cancelling an egg is the unit morph's cancel: the spec's 100 % refund and `cancel_kills`
//! (Amendment 1, D-9).
//!
//! # How it fits
//! `SimWorld::queue_production_prevalidated` asks [`SimWorld::admit_larva_product`] first, so a
//! larva product never reaches the structure queues; [`SimWorld::advance_morphs`] notes every
//! egg whose countdown ended and calls [`SimWorld::hatch_eggs`] after its walk. The larva phase
//! (`crate::larva`) owns the spawner's list of standing larva. No code names a unit (charter
//! §3.3).
//!
//! # Invariants
//! - A refusal changes nothing (the morph's admission writes nothing until every check has
//!   passed).
//! - A hatch keeps the supply ledger: the first product releases exactly what the egg held (its
//!   own captured supply plus the morph's increment), every product captures its row's supply
//!   cost, and the egg's provider contribution leaves with it.

use super::{
    PreparedSpawn, ProductionAdmissionError, ProductionInvariant, ProductionItem, ProductionJob,
    ProductionReceipt, STANDARD_SUPPLY_CAP,
};
use crate::base_side::BaseSide;
use crate::economy::GameCommandError;
use crate::entity::Entity;
use crate::world::spawns::SpawnOccupancy;
use crate::SimWorld;
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, Supply, UnitTypeId};

/// Ticks between two looks past the crowd of an egg that waits for room (0.32 s).
const CROWD_LOOK_TICKS: u32 = 8;

/// Whether an egg whose countdown stands at `remaining` ticks, zero or below, looks for room past
/// the crowd round it in this update: when it is ripe, and then every [`CROWD_LOOK_TICKS`].
// PERFORMANCE RATIONALE:
// Why: A search that finds no room costs 0.3 to 1.5 ms, and an egg may wait for minutes.
// What: The countdown, which runs on below zero, times the looks, so nothing new is stored.
// Trade-off: An egg hatches up to 0.28 s after room was made beyond its hatch range.
fn looks_past_crowd(remaining: SimScalar) -> bool {
    (SimScalar::ZERO - remaining)
        .saturating_to_u32()
        .is_multiple_of(CROWD_LOOK_TICKS)
}

impl SimWorld {
    /// Admits `UnitOrder::Produce { unit_type: product }` through larva when a recipient is a
    /// spawner whose larva hatch into `product` (D-9); `None` when none is, so the structure
    /// queues admit the command instead.
    pub(super) fn admit_larva_product(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
    ) -> Option<Result<ProductionReceipt, ProductionAdmissionError>> {
        let first = recipients
            .iter()
            .copied()
            .find(|&id| self.spawner_hatches(id, product))?;
        let result = self.admit_from_larva(player, recipients, product, first);
        if let Err(ProductionAdmissionError::Invariant(source)) = &result {
            self.report_production_failure(source.clone());
        }
        Some(result)
    }

    /// Whether `id`'s archetype spawns larva whose archetype hatches into `product`.
    fn spawner_hatches(&self, id: EntityId, product: UnitTypeId) -> bool {
        let Some(spec) = self
            .entities
            .get(&id)
            .and_then(|e| self.catalog.get(e.unit_type_id).ok())
            .and_then(|arch| arch.capabilities.larva.as_ref())
        else {
            return false;
        };
        self.catalog.get(spec.larva).is_ok_and(|larva| {
            self.catalog
                .morph_spec(larva, product)
                .is_some_and(|morph| morph.hatch_range.is_some())
        })
    }

    /// The admission behind [`Self::admit_larva_product`]: the selection is checked as for any
    /// production command; the larva is the lowest-id standing larva of the first completed,
    /// living spawner in selection order that has one; its morph is admitted alone.
    fn admit_from_larva(
        &mut self,
        player: PlayerId,
        recipients: &[EntityId],
        product: UnitTypeId,
        first: EntityId,
    ) -> Result<ProductionReceipt, ProductionAdmissionError> {
        // The selection's own refusals (missing, carried, foreign, dead), as for any producer.
        self.select_producer(player, recipients, |_| Ok(false))?;
        let larva = recipients
            .iter()
            .copied()
            .filter(|&id| {
                self.spawner_hatches(id, product)
                    && self
                        .entities
                        .get(&id)
                        .is_some_and(|e| e.is_completed && e.is_alive())
            })
            .find_map(|id| self.lowest_standing_larva(id))
            .ok_or(ProductionAdmissionError::NoLarva(first))?;
        match self.admit_morph(player, &[larva], product) {
            Ok(_) => {}
            Err(GameCommandError::Morph(refusal)) => {
                return Err(ProductionAdmissionError::Larva(refusal));
            }
            Err(GameCommandError::Invariant(source)) => return Err(source.into()),
            Err(_) => {
                return Err(ProductionInvariant::EntityState {
                    entity: larva,
                    reason: "a standing larva was refused as its own owner's recipient",
                }
                .into())
            }
        }
        let progress = self.entities.get(&larva).and_then(|egg| egg.morph).ok_or(
            ProductionInvariant::EntityState {
                entity: larva,
                reason: "an admitted larva holds no morph",
            },
        )?;
        let ticks = self
            .catalog
            .get(progress.source)
            .ok()
            .and_then(|source| self.catalog.morph_spec(source, product))
            .map_or(1, sim_types::MorphSpec::whole_ticks);
        Ok(ProductionReceipt {
            producer: larva,
            job: ProductionJob {
                item: ProductionItem::Unit(product),
                remaining_ticks: ticks,
                total_ticks: ticks,
                reserved_supply: progress.supply_delta,
                in_production: true,
                paid_minerals: progress.paid_minerals,
                paid_gas: progress.paid_gas,
            },
        })
    }

    /// Whether the morph `progress` of an egg ends by hatching (its spec has a hatch range).
    pub(super) fn hatches(catalog: &crate::UnitCatalog, progress: &super::MorphProgress) -> bool {
        catalog
            .get(progress.source)
            .ok()
            .and_then(|source| catalog.morph_spec(source, progress.target))
            .is_some_and(|spec| spec.hatch_range.is_some())
    }

    /// Hatches every egg of `eggs` (in entity order) whose morph has ended (D-9); an egg with no
    /// free place waits for the next update. Corrupt state is reported and leaves the egg.
    // PERFORMANCE RATIONALE:
    // Why: Eggs in a crowd wait for minutes and try every tick, and each try rebuilt the occupancy
    // of the whole world.
    // What: The eggs of one tick share an occupancy until one of them hatches; an egg that stays
    // changes nothing in the world, so the next one would rebuild the same.
    // Trade-off: The next egg must not see the places an egg that stayed had reserved.
    pub(super) fn hatch_eggs(&mut self, eggs: &[EntityId]) {
        let mut occupancy = SpawnOccupancy::default();
        for &egg in eggs {
            match self.hatch_egg(egg, &mut occupancy) {
                // The egg is gone, its products stand and may have orders: rebuilt when next read.
                Ok(true) => occupancy = SpawnOccupancy::default(),
                Ok(false) => occupancy.forget_reserved(),
                Err(error) => {
                    occupancy.forget_reserved();
                    self.report_production_failure(error);
                }
            }
        }
    }

    /// Where the product `unit` of an egg at `egg` may appear: the first free place of the rings
    /// within the hatch range, or past a crowd the nearest place it can walk to within the crowd
    /// range (`ranges`, world units). Both searches turn with the base, as the larva's own place
    /// does, so neither corner of a map is favoured.
    fn hatch_place(
        &mut self,
        occupancy: &mut SpawnOccupancy,
        unit: &Entity,
        egg: SimVec2,
        (range, crowd_range): (SimScalar, Option<SimScalar>),
    ) -> Result<Option<SimVec2>, ProductionInvariant> {
        let side = BaseSide::of_resources(&self.map, egg).opposite();
        let place = self.spawn_place_from(side, occupancy, unit, egg, range)?;
        match crowd_range {
            Some(wide) if place.is_none() => {
                self.place_past_crowd(side, occupancy, unit, egg, wide)
            }
            _ => Ok(place),
        }
    }

    /// Hatches `id`: creates its spec's `count` products at the free places of
    /// [`Self::hatch_place`], each avoiding the ones before it, removes the egg without a death, and gives
    /// every product its spawner's rally. Atomic (plan `2026-12-05-half-unit-supply` D-6): when a
    /// place is missing nothing changes and the egg waits. Returns whether it hatched. `occupancy`
    /// must have no reserved places; it keeps this egg's, whatever the result.
    fn hatch_egg(
        &mut self,
        id: EntityId,
        occupancy: &mut SpawnOccupancy,
    ) -> Result<bool, ProductionInvariant> {
        let state = |reason| ProductionInvariant::EntityState { entity: id, reason };
        let egg = self
            .entities
            .get(&id)
            .ok_or_else(|| state("a hatching egg disappeared"))?;
        let progress = egg
            .morph
            .ok_or_else(|| state("a hatching egg holds no morph"))?;
        // The egg's reservation is its paying owner's, so are its products (plan
        // `2026-12-08-control-spells` D-7; the owner for every uncontrolled egg).
        let (owner, position, heading) = (egg.supply_owner(), egg.position, egg.heading);
        let spawner = egg.larva_of.map(|link| link.spawner);
        let provided = egg.captured_supply_provided;
        // The first product releases the egg's whole reservation; each captures its own cost.
        let reserved = egg
            .captured_supply_used
            .checked_add(progress.supply_delta)
            .ok_or(ProductionInvariant::Arithmetic {
                operation: "hatch supply",
            })?;
        let (ranges, count) = self
            .catalog
            .get(progress.source)
            .ok()
            .and_then(|source| self.catalog.morph_spec(source, progress.target))
            .and_then(|spec| {
                let looks_past = looks_past_crowd(progress.remaining);
                let crowd_range = spec.hatch_crowd_range.filter(|_| looks_past);
                Some(((spec.hatch_range?, crowd_range), spec.count))
            })
            .ok_or(ProductionInvariant::InvalidDefinition {
                unit_type: progress.source,
                field: "morphs.hatch_range",
            })?;
        let mut products: Vec<PreparedSpawn> = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let mut prepared = if index == 0 {
                let mut first = self.prepare_spawn(progress.target, owner, position, reserved)?;
                // The egg's provider contribution leaves with it.
                first.economy.supply_provided_total = first
                    .economy
                    .supply_provided_total
                    .checked_sub(provided)
                    .ok_or(ProductionInvariant::Arithmetic {
                        operation: "hatch provider total",
                    })?;
                first.economy.supply_max =
                    first.economy.supply_provided_total.min(STANDARD_SUPPLY_CAP);
                first
            } else {
                self.prepare_spawn_after(
                    products.last(),
                    progress.target,
                    owner,
                    position,
                    Supply::ZERO,
                )?
            };
            let Some(place) = self.hatch_place(occupancy, &prepared.entity, position, ranges)?
            else {
                return Ok(false);
            };
            prepared.entity.position = place;
            prepared.entity.pos_at_tick_start = place;
            prepared.entity.heading = heading;
            self.reserve_place(occupancy, &prepared.entity, place)?;
            products.push(prepared);
        }
        // Every fallible step is done: the egg leaves without a death (D-4) and the products take
        // its place in one commit, in id order.
        self.entities.remove(&id);
        // As the reap does: no turret tracks a unit that has left the world.
        if !self.tracked_targets.is_empty() {
            let entities = &self.entities;
            self.tracked_targets
                .retain_units(|unit| entities.contains_key(&unit));
        }
        let rally_from = spawner.filter(|&spawner| {
            self.entities
                .get(&spawner)
                .is_some_and(|s| s.is_alive() && s.owner == owner)
        });
        for prepared in products {
            let child = self.commit_placed_spawn(occupancy, prepared);
            if let Some(spawner) = rally_from {
                // The new unit takes its spawner's rally in this tick (D-9).
                self.give_rally_order(spawner, child);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    //! The eggs of one tick share one unit occupancy: what one of them does must reach the next.
    use crate::production::{MorphProgress, ProductionInvariant};
    use crate::test_support::world;
    use crate::{SimWorld, SimulationDiagnostic};
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        EntityId, MorphSpec, PlayerId, PlayerSlot, SimAngle, SimScalar, SimVec2, UnitTypeId,
    };

    const OWNER: PlayerId = PlayerId(0);

    fn open_world() -> SimWorld {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0))).expect("map");
        world(map, 1)
    }

    /// A larva and its first shipped morph that hatches `count` ground units from one egg.
    fn hatching(world: &SimWorld, count: u8) -> (UnitTypeId, MorphSpec, UnitTypeId) {
        let ground = |id| {
            world.catalog.get(id).is_ok_and(|arch| {
                arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                    && arch.collision_class.is_none()
            })
        };
        let mut found: Vec<_> = world
            .catalog
            .archetypes()
            .flat_map(|source| {
                world.catalog.archetypes().filter_map(move |target| {
                    let into = target.unit_type_id;
                    let spec = world.catalog.morph_spec(source, into)?;
                    (spec.hatch_range.is_some() && spec.count == count && ground(into))
                        .then(|| (source.unit_type_id, spec.clone(), into))
                })
            })
            .collect();
        found.sort_by_key(|&(source, _, target)| (source, target));
        found.swap_remove(0)
    }

    /// A larva at `at` whose morph into `count` ground units ends now.
    fn ripe_egg(world: &mut SimWorld, count: u8, at: SimVec2) -> (EntityId, UnitTypeId) {
        let (source, spec, target) = hatching(world, count);
        let id = world.spawn_unit(source, OWNER, at).expect("a larva");
        let cost = world.catalog.get(target).expect("a product").supply_cost;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        let mut held = sim_types::Supply::ZERO;
        for _ in 0..count {
            held = held.checked_add(cost).expect("supply");
        }
        resources.supply_used = resources.supply_used.checked_add(held).expect("supply");
        world.entities.get_mut(&id).expect("the egg").morph = Some(MorphProgress {
            source,
            target,
            remaining: SimScalar::ZERO,
            total: spec.ticks,
            paid_minerals: 0,
            paid_gas: 0,
            supply_delta: held,
        });
        (id, target)
    }

    /// Units of `kind` on every point the hatch search tries round `centre`, but for `centre`
    /// itself.
    fn crowd(world: &mut SimWorld, kind: UnitTypeId, centre: SimVec2) -> Vec<EntityId> {
        let mut crowd = Vec::new();
        for direction in 0..8 {
            let angle = SimAngle::from_degrees(45 * direction);
            for halves in 2..=8 {
                let away = SimScalar::from_i32(halves) / SimScalar::from_i32(2);
                let at = centre + SimVec2::new(angle.cos(), angle.sin()) * away;
                crowd.push(world.spawn_unit(kind, OWNER, at).expect("a unit"));
            }
        }
        crowd
    }

    /// Leaves the eggs of `world` their hatch range alone, so a crowd on its few points is enough
    /// to keep them waiting.
    fn without_crowd_range(world: &mut SimWorld) {
        let kinds: Vec<_> = world.catalog.archetypes().map(|a| a.unit_type_id).collect();
        for kind in kinds {
            let row = world.catalog.get_mut(kind).expect("an archetype");
            for spec in &mut row.capabilities.morphs {
                spec.hatch_crowd_range = None;
            }
        }
    }

    /// Units shoulder to shoulder on the square of `reach` world units round `centre`.
    fn packed(world: &mut SimWorld, kind: UnitTypeId, centre: SimVec2, reach: i32) {
        let radius = world.catalog.get(kind).expect("a unit").collision_radius;
        let steps = (SimScalar::from_i32(reach) / (radius * 2)).saturating_to_u32();
        let steps = i32::try_from(steps).expect("a few steps");
        for x in -steps..=steps {
            for y in -steps..=steps {
                let at = centre + SimVec2::from_i32(x, y) * (radius * 2);
                world.spawn_unit(kind, OWNER, at).expect("a unit");
            }
        }
    }

    /// An egg in the middle of a packed army hatches at once, and so does a pair, whose places lie
    /// clear of each other and of the army.
    #[test]
    fn an_egg_in_a_crowd_hatches_past_it() {
        for count in [1, 2] {
            let mut world = open_world();
            let centre = SimVec2::from_i32(24, 24);
            let (egg, kind) = ripe_egg(&mut world, count, centre);
            packed(&mut world, kind, centre, 5);
            let first = world.next_entity_id;
            world.hatch_eggs(&[egg]);
            assert!(!world.entities.contains_key(&egg), "{count} from one egg");
            let radius = world.catalog.get(kind).expect("a unit").collision_radius;
            assert_eq!(world.next_entity_id, first + u32::from(count));
            for id in first..world.next_entity_id {
                let at = world.entities[&EntityId(id)].position;
                assert!(at.distance(centre) < SimScalar::from_i32(8), "{at:?}");
                for other in world.entities.values().filter(|e| e.id.0 != id) {
                    assert!(at.distance(other.position) >= radius * 2, "{at:?}");
                }
            }
            assert_eq!(world.diagnostics(), []);
        }
    }

    /// In a full valley the egg waits, though there is room on the plateau round it; when a unit
    /// far from the egg leaves, it hatches there.
    #[test]
    fn an_egg_without_any_room_waits_for_it() {
        let mut map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(1))).expect("map");
        for (x, y) in (18..30).flat_map(|x| (18..30).map(move |y| (x, y))) {
            *map.cell_mut(x, y).expect("a cell") = MapCell::default_ground(CliffLevel(0));
        }
        let mut world = world(map, 1);
        let centre = SimVec2::from_i32(24, 24);
        let (egg, kind) = ripe_egg(&mut world, 1, centre);
        packed(&mut world, kind, centre, 6);
        world.hatch_eggs(&[egg]);
        assert!(world.entities.contains_key(&egg), "no room at all");
        let corner = SimVec2::from_i32(28, 28);
        let gone = world
            .entities
            .values()
            .filter(|e| e.unit_type_id == kind)
            .min_by_key(|e| e.position.distance_sq(corner))
            .expect("a unit")
            .id;
        world.entities.remove(&gone);
        // It looks that far when it is ripe and every eighth tick after; between, it stays.
        for waited in 1..=8 {
            assert!(world.entities.contains_key(&egg), "after {waited} ticks");
            let egg_state = world.entities.get_mut(&egg).expect("the egg");
            egg_state.morph.as_mut().expect("a morph").remaining = SimScalar::from_i32(-waited);
            world.hatch_eggs(&[egg]);
        }
        assert!(!world.entities.contains_key(&egg), "room by a corner");
        let hatched = EntityId(world.next_entity_id - 1);
        let at = world.entities[&hatched].position;
        assert!(at.distance(corner) < SimScalar::ONE, "{at:?}");
    }

    /// Two eggs want the one free place in the same tick: the lower id takes it, the next sees
    /// it taken and waits; when room is made it hatches there.
    #[test]
    fn an_egg_that_hatches_takes_the_place_from_the_next() {
        let mut world = open_world();
        without_crowd_range(&mut world);
        let centre = SimVec2::from_i32(24, 24);
        let (first, kind) = ripe_egg(&mut world, 1, centre);
        let (second, _) = ripe_egg(&mut world, 1, centre);
        crowd(&mut world, kind, centre);
        world.hatch_eggs(&[first, second]);
        assert!(!world.entities.contains_key(&first));
        assert!(world.entities.contains_key(&second), "no second place");
        let hatched = EntityId(world.next_entity_id - 1);
        assert_eq!(world.entities[&hatched].position, centre);
        world.hatch_eggs(&[second]);
        assert!(world.entities.contains_key(&second), "still none");
        world.entities.remove(&hatched);
        world.hatch_eggs(&[second]);
        assert!(!world.entities.contains_key(&second));
        assert_eq!(world.diagnostics(), []);
    }

    /// An egg of two that finds one place only gives it up in the same tick: the next egg, of one
    /// unit, hatches there, as it would alone.
    #[test]
    fn an_egg_that_stays_gives_up_the_place_it_had_found() {
        let mut world = open_world();
        without_crowd_range(&mut world);
        let centre = SimVec2::from_i32(24, 24);
        let (pair, _) = ripe_egg(&mut world, 2, centre);
        let (single, kind) = ripe_egg(&mut world, 1, centre);
        crowd(&mut world, kind, centre);
        world.hatch_eggs(&[pair, single]);
        assert!(world.entities.contains_key(&pair), "room for one of two");
        assert!(!world.entities.contains_key(&single));
        let hatched = EntityId(world.next_entity_id - 1);
        assert_eq!(world.entities[&hatched].position, centre);
    }

    /// Every egg reports its own failure, in the order of the eggs, though they share the
    /// occupancy: the egg's own faults before the world's, and a world that cannot be listed once
    /// for each egg that needed it.
    #[test]
    fn each_egg_reports_its_own_failure_in_order() {
        let mut world = open_world();
        let (first, kind) = ripe_egg(&mut world, 1, SimVec2::from_i32(10, 10));
        let (bare, _) = ripe_egg(&mut world, 1, SimVec2::from_i32(20, 10));
        let (last, _) = ripe_egg(&mut world, 1, SimVec2::from_i32(30, 10));
        // Far from every egg, and not alone: the one with the lower id is named.
        let unknown = UnitTypeId(u16::MAX);
        let corner = SimVec2::from_i32(40, 40);
        let broken = [(); 2].map(|()| world.spawn_unit(kind, OWNER, corner).expect("a unit"));
        world.entities.get_mut(&bare).expect("an egg").morph = None;
        for id in broken {
            world.entities.get_mut(&id).expect("a unit").unit_type_id = unknown;
        }
        world.hatch_eggs(&[first, bare, last]);
        let missing = || ProductionInvariant::MissingArchetype {
            entity: broken[0],
            unit_type: unknown,
        };
        let reported: Vec<_> = world
            .tick_diagnostics
            .iter()
            .map(|diagnostic| match diagnostic {
                SimulationDiagnostic::ProductionInvariant { source, .. } => Some(source.clone()),
                _ => None,
            })
            .collect();
        let no_morph = ProductionInvariant::EntityState {
            entity: bare,
            reason: "a hatching egg holds no morph",
        };
        assert_eq!(reported, [Some(missing()), Some(no_morph), Some(missing())]);
        assert!([first, bare, last]
            .iter()
            .all(|id| world.entities.contains_key(id)));
    }
}
