//! Structures an ability lays (plan `2026-12-02-creep` D-10): the Queen analogue's and the Creep
//! Tumor analogue's Spawn Creep Tumor, 5.0.14 `CAbilBuild` with `PeonMaintained 0`; and every
//! foundation that raises itself (plan `2026-12-10-faction-construction` D-2).
//!
//! # Responsibility
//! Owns the site such an ability lays a foundation on, its admission against the structure's
//! placement rules and the ability's own refused flags, and the foundations that raise
//! themselves with no builder: an ability's, and a released builder's (the Probe analogue's).
//!
//! # How it fits
//! The cast pipeline (`world::casts`, `world::abilities`) admits a `PlaceStructure` cast with
//! [`SimWorld::check_placed_site`] (the player's knowledge when the order is given, the truth
//! when the cast runs) and lays the foundation through `construction`'s
//! `SimWorld::place_foundation`, which pays the structure's own cost (the Creep Tumor's none,
//! the Nydus Worm's 75/75; plan `2026-12-09-nydus-network` D-7).
//! The production phase (`world::upkeep`) then advances each foundation whose record raises
//! itself one worked tick per tick ([`SimWorld::raise_unattended_foundations`]) until it
//! completes as any foundation does, and reports the completion no builder reports.
//!
//! # Invariants
//! - The site is the structure's footprint centred on the cell under the target point (for an
//!   even side, on the cell corner nearest the point), so a 1×1 structure stands on the
//!   target's cell.
//! - Admission and the cast judge the site by one rule ([`SimWorld::check_placed_site`]); only
//!   whose knowledge of structures counts differs, as for a worker's `Build`.
//! - A structure the caster's owner cannot afford is refused by that rule, so a cast never lays
//!   a foundation it cannot pay for (`place_foundation` pays without checking).
//! - No ground body may stand on the site when the foundation is laid: the cast is refused
//!   instead, so a foundation never traps a unit.
//! - A foundation whose record says `Raising::Itself` is advanced by no builder: workers cannot
//!   raise an ability's structure (`UnitArchetype::can_raise`), and `Construct` on any such
//!   foundation is refused (`GameCommandError::RaisesItself`).
//! - A cast that was to lay a structure and ends without one says why to its owner, as a
//!   dropped `Build` does: a task event naming the structure and its site.
//! - Each such foundation reports its completion once, as `TaskEventKind::StructureCompleted`
//!   on the foundation itself for its owner (plan `2026-12-10-faction-construction` D-9).

use super::construction::{BuildRejection, Knowledge};
use super::ProductionInvariant;
use crate::economy::{Footprint, TaskEventKind, TaskPlace};
use crate::{SimWorld, UnitArchetype};
use sim_types::{
    AbilityEffectSpec, EntityId, PlaceStructureSpec, PlacementFlags, PlayerId, ShapeKind,
    SimScalar, SimVec2, UnitOrder,
};

impl SimWorld {
    /// The archetype a `PlaceStructure` ability lays, if its slug resolves (catalog validation
    /// guarantees it for a loaded catalog).
    pub(crate) fn placed_structure(&self, spec: &PlaceStructureSpec) -> Option<&UnitArchetype> {
        self.catalog
            .get_by_slug(&spec.structure)
            .filter(|arch| arch.placed_by_ability)
    }

    /// The footprint `arch` takes when an ability lays it at `point` (world units): centred on
    /// the cell under the point, so its minimum corner is `⌊point − (side − 1) / 2⌋` on each
    /// axis.
    ///
    /// # Errors
    /// [`BuildRejection::NotAStructure`] for an archetype without a footprint and
    /// [`BuildRejection::OutOfBounds`] when the footprint leaves the map.
    pub(crate) fn placed_site(
        &self,
        arch: &UnitArchetype,
        point: SimVec2,
    ) -> Result<Footprint, BuildRejection> {
        let ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = arch.shape
        else {
            return Err(BuildRejection::NotAStructure(arch.unit_type_id));
        };
        let corner = |coordinate: SimScalar, side: u8| {
            let offset = SimScalar::from_i32(i32::from(side) - 1) * SimScalar::HALF;
            // Q32.32: the arithmetic shift by 32 floors to whole cells.
            u32::try_from(coordinate.saturating_sub(offset).raw() >> 32).ok()
        };
        let (Some(left), Some(bottom)) =
            (corner(point.x, footprint_w), corner(point.y, footprint_h))
        else {
            return Err(BuildRejection::OutOfBounds);
        };
        let (width, height) = (u32::from(footprint_w), u32::from(footprint_h));
        if u64::from(left) + u64::from(width) > u64::from(self.map.width())
            || u64::from(bottom) + u64::from(height) > u64::from(self.map.height())
        {
            return Err(BuildRejection::OutOfBounds);
        }
        Ok(Footprint {
            left,
            bottom,
            width,
            height,
        })
    }

    /// The site a `PlaceStructure` cast by `player` at `point` lays its structure on, judged
    /// with `knowledge` (plan `2026-12-02-creep` D-10): inside the map, the structure's
    /// prerequisites met, its cost affordable (plan `2026-12-09-nydus-network` D-7), the ground
    /// and its structures as for a worker's `Build`, no cell
    /// carrying a flag the structure or the ability refuses or lacking one the structure
    /// requires, and, judged with [`Knowledge::Full`] (the cast itself), no ground body standing
    /// on it.
    ///
    /// # Errors
    /// The [`BuildRejection`] that refuses the site.
    pub(crate) fn check_placed_site(
        &self,
        player: PlayerId,
        arch: &UnitArchetype,
        spec: &PlaceStructureSpec,
        point: SimVec2,
        knowledge: Knowledge,
    ) -> Result<Footprint, BuildRejection> {
        let site = self.placed_site(arch, point)?;
        if let Some(missing) =
            self.missing_prerequisite(player, arch.unit_type_id, &arch.requires_structures)?
        {
            return Err(BuildRejection::MissingPrerequisite(missing));
        }
        let resources = self
            .player_resources
            .get(player)
            .ok_or(ProductionInvariant::InvalidPlayer { player })?;
        Self::check_affordable(resources, arch)?;
        let extra = PlacementFlags::of(&spec.site_excludes);
        self.check_site_excluding(player, arch, site, knowledge, extra)?;
        if knowledge == Knowledge::Full
            && self
                .entities
                .values()
                .any(|body| self.stands_on(body, site))
        {
            return Err(BuildRejection::Obstructed);
        }
        Ok(site)
    }

    /// Reports that the cast of the ability at `ability_index` by `id`, aimed at `target_pos` in
    /// world units, was refused when it was to lay its structure. A cast that lays none reports
    /// nothing. It reads the caster after the refusal, which changed nothing.
    pub(crate) fn report_refused_placement(
        &mut self,
        id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
    ) {
        let order = UnitOrder::CastAbility {
            ability_index,
            target_pos,
            target_entity: None,
        };
        let Some(build) = self.planned_site(id, &order) else {
            return;
        };
        let kind = self.placement_refusal(id, ability_index, target_pos);
        self.raise_task_event(id, kind, Some(build));
    }

    /// Reports that the walk of `id` towards the cast at the front of its queue ended out of
    /// range, when that cast was to lay a structure.
    pub(crate) fn report_unreached_placement(&mut self, id: EntityId) {
        let Some(order @ UnitOrder::CastAbility { .. }) = self
            .entities
            .get(&id)
            .and_then(|actor| actor.order_queue.front())
        else {
            return;
        };
        if let Some(build) = self.planned_site(id, order) {
            self.raise_task_event(id, TaskEventKind::Unreachable(TaskPlace::Site), Some(build));
        }
    }

    /// Why a placing cast was refused, in the order the cast's admission asks: the energy it
    /// costs, then its site as it truly is, else [`TaskEventKind::CastRefused`].
    fn placement_refusal(
        &self,
        id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
    ) -> TaskEventKind {
        let cast = self.entities.get(&id).and_then(|actor| {
            let arch = self.catalog.get(actor.unit_type_id).ok()?;
            let ability = arch.abilities.get(usize::from(ability_index))?;
            Some((actor, ability))
        });
        let Some((actor, ability)) = cast else {
            return TaskEventKind::CastRefused;
        };
        if actor.energy < ability.energy_cost {
            // Whole points, rounded down: the integer part of Q32.32.
            let whole = |energy: SimScalar| u32::try_from(energy.raw() >> 32).unwrap_or(0);
            return TaskEventKind::CastEnergy {
                required: whole(ability.energy_cost),
                available: whole(actor.energy),
            };
        }
        let AbilityEffectSpec::PlaceStructure(spec) = &ability.effect else {
            return TaskEventKind::CastRefused;
        };
        let site = self
            .placed_structure(spec)
            .zip(target_pos)
            .map(|(structure, point)| {
                self.check_placed_site(actor.owner, structure, spec, point, Knowledge::Full)
            });
        match site {
            Some(Err(reason)) => TaskEventKind::BuildAbandoned(reason),
            _ => TaskEventKind::CastRefused,
        }
    }

    /// Advances each foundation of `foundations` that raises itself (its record says
    /// `Raising::Itself`: an ability laid it, plan `2026-12-02-creep` D-10, or a released or
    /// consumed builder did, plan `2026-12-10-faction-construction` D-2) by one worked tick, in
    /// the given order (entity id order, from the upkeep walk). A foundation that completes
    /// becomes a working structure as a worker's does, and, since no builder's order ends to
    /// report it, reports `TaskEventKind::StructureCompleted` on itself for its owner (D-9;
    /// 5.0.14 `CAbilBuild` `Alert BuildComplete`).
    pub(crate) fn raise_unattended_foundations(&mut self, foundations: &[EntityId]) {
        for &foundation in foundations {
            if self.work_on_foundation(foundation) {
                self.report_task_event(
                    foundation,
                    TaskEventKind::StructureCompleted { foundation },
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell};

    fn world() -> SimWorld {
        let cells = vec![MapCell::default_ground(CliffLevel(0)); 16 * 16];
        let map = GameMap::from_cells(16, 16, cells, Vec::new(), Vec::new())
            .expect("invariant: a flat 16×16 map is valid");
        crate::test_support::world(map, 1)
    }

    fn structure_of_side(world: &SimWorld, side: u8) -> UnitArchetype {
        let mut arch = world
            .catalog
            .archetypes()
            .find(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
            .cloned()
            .expect("invariant: the shipped catalog has structures");
        if let ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } = &mut arch.shape
        {
            *footprint_w = side;
            *footprint_h = side;
        }
        arch
    }

    fn point(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// An odd side centres on the cell under the point; an even side on the nearest corner.
    #[test]
    fn the_site_centres_on_the_targets_cell() {
        let world = world();
        let one = structure_of_side(&world, 1);
        let site = world.placed_site(&one, point(5.9, 7.1)).expect("inside");
        assert_eq!((site.left, site.bottom, site.width), (5, 7, 1));
        let three = structure_of_side(&world, 3);
        let site = world.placed_site(&three, point(5.5, 7.5)).expect("inside");
        assert_eq!((site.left, site.bottom), (4, 6));
        let two = structure_of_side(&world, 2);
        let site = world.placed_site(&two, point(6.2, 6.9)).expect("inside");
        assert_eq!((site.left, site.bottom), (5, 6));
    }

    /// A site that leaves the map is refused, on either side.
    #[test]
    fn a_site_off_the_map_is_out_of_bounds() {
        let world = world();
        let three = structure_of_side(&world, 3);
        assert!(matches!(
            world.placed_site(&three, point(0.5, 5.5)),
            Err(BuildRejection::OutOfBounds)
        ));
        assert!(matches!(
            world.placed_site(&three, point(15.5, 5.5)),
            Err(BuildRejection::OutOfBounds)
        ));
        let one = structure_of_side(&world, 1);
        assert!(world.placed_site(&one, point(15.5, 0.5)).is_ok());
    }

    /// Plan `2026-12-09-nydus-network` D-7: a laid structure that costs minerals and gas is
    /// refused while its owner cannot pay either, minerals first, by the order's and the cast's
    /// one rule; once both are affordable the same site is admitted.
    #[test]
    fn a_laid_structure_is_refused_until_its_owner_can_pay_for_it() {
        let mut world = world();
        let mut arch = structure_of_side(&world, 3);
        arch.placed_by_ability = true;
        arch.requires_structures.clear();
        arch.placement_requires = PlacementFlags::empty();
        arch.placement_excludes = PlacementFlags::empty();
        arch.mineral_cost = 75;
        arch.gas_cost = 75;
        let spec = PlaceStructureSpec {
            structure: arch.slug.clone(),
            site_excludes: Vec::new(),
        };
        let at = point(8.5, 8.5);
        let judge = |world: &mut SimWorld, minerals, gas| {
            let resources = world
                .player_resources
                .get_mut(PlayerId(0))
                .expect("invariant: player 0 exists");
            resources.minerals = minerals;
            resources.gas = gas;
            world.check_placed_site(PlayerId(0), &arch, &spec, at, Knowledge::Full)
        };
        assert_eq!(
            judge(&mut world, 74, 0),
            Err(BuildRejection::Minerals {
                required: 75,
                available: 74
            })
        );
        assert_eq!(
            judge(&mut world, 75, 74),
            Err(BuildRejection::Gas {
                required: 75,
                available: 74
            })
        );
        assert!(judge(&mut world, 75, 75).is_ok());
    }

    /// WP-T: a unit's spent charges are hashed state (`Entity::ability_uses`), so two worlds
    /// that differ only in a spent tumor spawn disagree.
    #[test]
    fn the_checksum_covers_spent_charges() {
        let mut world = world();
        let tumor = world
            .catalog
            .archetypes()
            .find(|arch| arch.placed_by_ability)
            .map(|arch| arch.unit_type_id)
            .expect("invariant: the shipped catalog has a row placed by an ability");
        let id = world
            .spawn_structure(tumor, PlayerId(0), 4, 4)
            .expect("invariant: a 1×1 structure fits on open ground");
        let base = world.compute_checksum();
        world
            .entities
            .get_mut(&id)
            .expect("invariant: the tumor was just spawned")
            .ability_uses[1] = 1;
        assert_ne!(world.compute_checksum(), base, "spent charges are hashed");
    }
}
