//! The cast pipeline of targeted effect abilities (plan `2026-11-10-spellcaster-mechanics` D-6,
//! D-7): edge-based range, approach, target vision and filter, origin placement, the single
//! caster of a group command, the after-cast lock, and the order-level admission the client
//! shares with the tick.
//!
//! # Responsibility
//! Answers, without mutation, the questions a cast of an [`AbilityEffectSpec::Effect`] ability
//! asks: may this unit take the order ([`SimWorld::would_accept_cast_order`]), is the target in
//! range from the caster's edge, which point does the approach walk to, where does the origin
//! fall, and which unit of a group casts. Also counts down `Entity::cast_lock_ticks`.
//!
//! # How it fits
//! `abilities.rs` admits and commits a cast; it calls the range, target and origin checks
//! here, so a cast now and an order for later apply one rule. Phase 1 (`commands.rs`) orders
//! the cast and picks the single caster; movement walks a caster whose target is out of range
//! ([`SimWorld::cast_approach_goal`]) and casts once it is in range. Other abilities (mode
//! toggles, Blink) keep their immediate path: none of this applies to them, save
//! the lock, whose length is 0 unless authored.
//!
//! # Invariants
//! - Nothing here writes, except [`SimWorld::count_down_cast_locks`].
//! - A unit's order is accepted only if a cast could follow once the unit stands in range and
//!   is free to act: admission adds only range, origin placement and the unit's freedom to act.
//! - The single-caster pick depends only on fixed-point distances, energy and `EntityId`s.

use crate::catalog::UnitArchetype;
use crate::effects::filter::{passes_filter, unit_target};
use crate::entity::Entity;
use crate::production::construction::Knowledge;
use crate::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySource, AbilitySpec, AbilityTargetKind, EffectContext, EffectTarget,
    EntityId, PlayerCommand, PlayerId, SimScalar, SimVec2,
};

impl SimWorld {
    /// Whether `entity_id` could take an order to cast the ability at `ability_index` of its
    /// archetype at `target_pos` (world units) or on `target_entity`: alive, completed and not
    /// hidden (5.0.14 `CasterIsNotHidden`), the ability unlocked and off cooldown, the energy at hand, and the target
    /// valid, visible to the caster's owner and admitted by the ability's target filter (plan
    /// D-7.2).
    ///
    /// Range is not asked, because the caster walks into range; nor is the caster's freedom to
    /// act now (a channel, a stun or the after-cast lock), because the order waits for it. The
    /// client asks this before it submits a cast, and phase 1 asks it again before it gives
    /// the order. For an ability that is not an effect tree this is [`Self::would_admit_cast`].
    #[must_use]
    pub fn would_accept_cast_order(
        &self,
        entity_id: EntityId,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> bool {
        let Some((entity, arch, ability)) = self.cast_parts(entity_id, ability_index) else {
            return false;
        };
        if !ability.is_targeted_cast() {
            return self.would_admit_cast(entity_id, ability_index, target_pos, target_entity);
        }
        let targets = (target_pos, target_entity);
        entity.is_alive()
            && entity.is_completed
            && !entity.is_hidden()
            && !ability.usage.automatic
            && self.is_ability_unlocked(arch, entity.owner, &ability.name)
            && entity.ability_ready(arch, ability_index)
            && ability.energy_cost >= SimScalar::ZERO
            && entity.energy >= ability.energy_cost
            && self.effect_target_admitted(entity, &ability.effect, target_pos)
            && self.cast_target_admitted(entity, ability, ability_index, targets)
            // A caster that cannot walk casts now, from where it stands and with its power, or
            // not at all.
            && (!arch.is_immobile_by_default()
                || (self.cast_in_range(entity, ability, targets) == Some(true)
                    && !self.is_unpowered(entity_id)))
    }

    /// The effect's own part of an order's admission: an effect tree's root exists; a placed
    /// structure's site suits it as far as the caster's owner knows (plan `2026-12-02-creep`
    /// D-10). `false` for every effect outside the targeted cast pipeline.
    fn effect_target_admitted(
        &self,
        caster: &Entity,
        effect: &AbilityEffectSpec,
        target_pos: Option<SimVec2>,
    ) -> bool {
        match effect {
            AbilityEffectSpec::Effect(key) => self.catalog.spells().effect_id(key).is_some(),
            // A healer's target is judged by `cast_target_admitted` (plan
            // `2026-12-16-heal-and-repair` D-1).
            AbilityEffectSpec::Healer(_) => true,
            AbilityEffectSpec::PlaceStructure(spec) => {
                match (self.placed_structure(spec), target_pos) {
                    (Some(structure), Some(point)) => self
                        .check_placed_site(caster.owner, structure, spec, point, Knowledge::Player)
                        .is_ok(),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The caster, its archetype and the ability at `ability_index`, if all exist.
    fn cast_parts(
        &self,
        entity_id: EntityId,
        ability_index: u8,
    ) -> Option<(&Entity, &UnitArchetype, &AbilitySpec)> {
        let entity = self.entities.get(&entity_id)?;
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let ability = arch.abilities.get(usize::from(ability_index))?;
        Some((entity, arch, ability))
    }

    /// Whether the ability at `ability_index` of `entity_id`'s archetype is a targeted cast (an
    /// effect tree or a placed structure), the abilities this pipeline governs.
    pub(super) fn is_targeted_cast_ability(&self, entity_id: EntityId, ability_index: u8) -> bool {
        self.cast_parts(entity_id, ability_index)
            .is_some_and(|(_, _, ability)| ability.is_targeted_cast())
    }

    /// Whether `entity_id`'s archetype cannot walk (a structure, or a unit without speed), so a
    /// targeted cast of it is cast at once or not at all.
    pub(super) fn is_immobile_caster(&self, entity_id: EntityId) -> bool {
        self.entities
            .get(&entity_id)
            .and_then(|entity| self.catalog.get(entity.unit_type_id).ok())
            .is_some_and(UnitArchetype::is_immobile_by_default)
    }

    /// Whether the cast's target suits the ability (plan D-7.7): a point for a point ability;
    /// for a unit ability a unit that lives in the world, passes the ability's `target_filter`
    /// for the caster, and is the caster's owner's own or seen by that owner (a visible cell,
    /// and detected if concealed) ([`Self::unit_target_admitted`]); for a healer, also a unit
    /// the healer can restore ([`Self::healer_admits_target`], plan
    /// `2026-12-16-heal-and-repair` V-3).
    pub(super) fn cast_target_admitted(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        ability_index: u8,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) -> bool {
        match ability.target_kind {
            AbilityTargetKind::TargetPosition => target_pos.is_some(),
            AbilityTargetKind::TargetEntity => target_entity.is_some_and(|id| {
                self.unit_target_admitted(caster, ability, ability_index, id)
                    && self
                        .entities
                        .get(&id)
                        .is_some_and(|target| self.healer_admits_target(ability, target))
            }),
            AbilityTargetKind::InstantSelf | AbilityTargetKind::ToggleMode => false,
        }
    }

    /// Whether the unit `target_entity` suits a unit ability of `caster` (plan D-7.7): it lives
    /// in the world, is targetable, passes the ability's `target_filter` for the caster, and is
    /// the caster's owner's own or seen by that owner. The healing pass asks it every tick
    /// (plan `2026-12-16-heal-and-repair` D-4).
    pub(super) fn unit_target_admitted(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        ability_index: u8,
        target_entity: EntityId,
    ) -> bool {
        // No ability admits an untargetable unit (plan
        // `2026-12-15-hellbat-archon-battlecruiser` D-8).
        let Some(target) = unit_target(&self.entities, target_entity)
            .filter(|target| !target.status_modifiers().untargetable)
        else {
            return false;
        };
        let filtered = ability.target_filter.as_ref().is_none_or(|filter| {
            self.catalog
                .spells()
                .resolve_filter(filter)
                .is_some_and(|resolved| {
                    let context = cast_context(caster, ability_index, target.id);
                    passes_filter(
                        resolved,
                        &context,
                        target,
                        (&self.catalog, &self.effects, &self.entities),
                    )
                })
        });
        filtered && (target.owner == caster.owner || self.is_seen_by(caster.owner, target))
    }

    /// Whether `viewer` sees `target` well enough to aim a spell at it: its cell is visible to
    /// `viewer` (where `viewer` has a vision map) and, if concealed, detected.
    pub(super) fn is_seen_by(&self, viewer: PlayerId, target: &Entity) -> bool {
        Self::sees_enemy(&self.map, &self.vision_maps, viewer, target)
            && Self::is_entity_targetable(target, &self.map, &self.vision_maps, viewer)
    }

    /// Whether `caster` stands in range of the cast's target (plan D-7.1, `StarCraft` II
    /// `RangeUseCasterRadius`): a point within `cast_range` of the caster's edge, a unit's edge
    /// within `cast_range` of the caster's edge, a placed structure's site within `cast_range`
    /// of the caster's edge, the site measured as a disc of its shape's inscribed half extent
    /// (plan `2026-12-02-creep` D-10). `None` when the target is missing or gone.
    pub(super) fn cast_in_range(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        (target_pos, target_entity): (Option<SimVec2>, Option<EntityId>),
    ) -> Option<bool> {
        let (point, target_radius) = self.cast_target_body(ability, target_pos, target_entity)?;
        let reach = self.cast_reach(caster, ability, target_radius);
        Some(crate::movement::math::within_distance(
            caster.position,
            point,
            i128::from(reach.raw()),
        ))
    }

    /// The greatest distance between `caster`'s centre and its target's centre at which the cast
    /// is in range, world units: the ability's cast range with the caster's owner's research
    /// ([`Self::effective_cast_range`], plan `2026-12-10-weapon-and-ability-range-upgrades`
    /// D-4) plus the caster's radius plus the
    /// target body's `target_radius` (`RangeUseCasterRadius`, plan D-7.1). [`Self::cast_in_range`]
    /// tests it, and a cast's approach brakes into it (plan
    /// `2026-12-07-ability-no-deceleration` D-2), so both measure the same reach.
    pub(super) fn cast_reach(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        target_radius: SimScalar,
    ) -> SimScalar {
        self.effective_cast_range(caster, ability)
            .saturating_add(self.radius_of(caster))
            .saturating_add(target_radius)
    }

    /// The target's centre and radius in world units: a unit's if one is given; for a placed
    /// structure, its site's centre and its shape's inscribed half extent; else the point.
    fn cast_target_body(
        &self,
        ability: &AbilitySpec,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> Option<(SimVec2, SimScalar)> {
        if let (AbilityEffectSpec::PlaceStructure(spec), Some(point)) =
            (&ability.effect, target_pos)
        {
            let structure = self.placed_structure(spec)?;
            let site = self.placed_site(structure, point).ok()?;
            return Some((site.centre(), structure.drawn_radius()));
        }
        match target_entity {
            Some(id) => {
                let target = unit_target(&self.entities, id)?;
                Some((target.position, self.radius_of(target)))
            }
            None => target_pos.map(|point| (point, SimScalar::ZERO)),
        }
    }

    /// The collision radius of `entity`'s archetype, 0 if it has none.
    fn radius_of(&self, entity: &Entity) -> SimScalar {
        self.catalog
            .get(entity.unit_type_id)
            .map_or(SimScalar::ZERO, |arch| arch.collision_radius)
    }

    /// The point a caster whose front order is this cast walks to, with the reach it brakes into
    /// ([`Self::cast_reach`], world units between centres), or `None` when it should try the cast
    /// now: the ability is not an effect tree, the target is gone (the cast is then refused and
    /// the order dropped), or the caster stands in range (plan D-7.1). A unit target is
    /// followed: the goal is its position this tick.
    pub(crate) fn cast_approach_goal(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> Option<(SimVec2, SimScalar)> {
        if !ability.is_targeted_cast() {
            return None;
        }
        let targets = (target_pos, target_entity);
        if self.cast_in_range(caster, ability, targets)? {
            return None;
        }
        self.cast_target_body(ability, target_pos, target_entity)
            .map(|(point, radius)| (point, self.cast_reach(caster, ability, radius)))
    }

    /// The point a unit whose front order is a switch into a zoned mode walks to, with the reach
    /// it brakes into (world units between centres: the switch's `cast_range` plus the unit's
    /// radius, plan `2026-12-08-liberator-defender-viking-landing` D-3), or `None` when it stands
    /// in reach and should try the switch now.
    pub(crate) fn switch_approach_goal(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        point: SimVec2,
    ) -> Option<(SimVec2, SimScalar)> {
        let reach = self.cast_reach(caster, ability, SimScalar::ZERO);
        (!crate::movement::math::within_distance(caster.position, point, i128::from(reach.raw())))
            .then_some((point, reach))
    }

    /// The ability at `ability_index` of `caster`'s archetype, if both exist.
    pub(crate) fn cast_ability(&self, caster: &Entity, ability_index: u8) -> Option<&AbilitySpec> {
        self.cast_parts(caster.id, ability_index)
            .map(|(_, _, ability)| ability)
    }

    /// The origin of a cast's effect tree (plan D-6, D-8): without `origin` placement the
    /// caster's position; with it, the first point valid for the placed unit's movement layer
    /// (the target unit, or the caster for a point cast) among the start, `forward_offset` ahead
    /// of the caster along its heading, and the rings around it within `search_range`. `None`
    /// when no point is valid: the cast is refused.
    pub(super) fn place_cast_origin(
        &self,
        caster: &Entity,
        ability: &AbilitySpec,
        target_entity: Option<EntityId>,
    ) -> Option<SimVec2> {
        let Some(placement) = ability.origin else {
            return Some(caster.position);
        };
        let ahead = SimVec2::new(caster.heading.cos(), caster.heading.sin());
        let start = caster.position + ahead * placement.forward_offset;
        let placed = target_entity.unwrap_or(caster.id);
        self.first_valid_placement(placed, start, placement.search_range)
    }

    /// The one unit of `cmd` that casts a non-queued single-caster effect ability (plan D-7.6,
    /// `StarCraft` II `BestUnit`): among the commanded units of the player whose ability at
    /// `ability_index` is such an ability and that would accept the order, the one whose edge is
    /// nearest the target's, then the one with more energy, then the lowest `EntityId`. An effect
    /// tree run on its caster has no target, so energy decides among the units that would cast it
    /// now.
    pub(super) fn pick_single_caster(
        &self,
        cmd: &PlayerCommand,
        ability_index: u8,
        target_pos: Option<SimVec2>,
        target_entity: Option<EntityId>,
    ) -> Option<EntityId> {
        cmd.entities
            .iter()
            .filter_map(|&id| {
                let (entity, _, ability) = self.cast_parts(id, ability_index)?;
                if ability.is_self_effect() {
                    return (entity.owner == cmd.player_id
                        && ability.single_caster
                        && self.would_admit_cast(id, ability_index, None, None))
                    .then_some((SimScalar::ZERO, std::cmp::Reverse(entity.energy), id));
                }
                let (point, target_radius) =
                    self.cast_target_body(ability, target_pos, target_entity)?;
                let single = entity.owner == cmd.player_id
                    && ability.single_caster
                    && ability.is_targeted_cast()
                    && self.would_accept_cast_order(id, ability_index, target_pos, target_entity);
                single.then(|| {
                    let edge = entity
                        .position
                        .distance(point)
                        .saturating_sub(self.radius_of(entity))
                        .saturating_sub(target_radius);
                    (edge, std::cmp::Reverse(entity.energy), id)
                })
            })
            .min()
            .map(|(_, _, id)| id)
    }

    /// Counts down every unit's after-cast lock by one tick (plan D-7.4). Runs after the weapon
    /// phase, so a lock of `n` set on tick `t` holds the unit on ticks `t` to `t + n − 1`,
    /// whether the cast ran in phase 1 or in movement.
    pub(crate) fn count_down_cast_locks(&mut self) {
        for entity in self.entities.values_mut() {
            entity.cast_lock_ticks = entity.cast_lock_ticks.saturating_sub(1);
            // A cast's finish hold counts down in the same walk (plan
            // `2026-12-15-hellbat-archon-battlecruiser` D-8).
            entity.count_down_finish();
        }
    }
}

/// The context a target filter is checked with at admission: the caster's, aimed at `target`.
fn cast_context(caster: &Entity, ability_index: u8, target: EntityId) -> EffectContext {
    EffectContext {
        owner: caster.owner,
        caster: Some(caster.id),
        ability: AbilitySource {
            unit_type: caster.unit_type_id,
            ability: ability_index,
        },
        origin: caster.position,
        source_point: caster.position,
        target: EffectTarget::Unit(target),
        cast_point: None,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use crate::SimWorld;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        AbilityEffectSpec, AbilityTargetKind, PlayerId, ShapeKind, SimScalar, SimVec2,
    };

    /// P-11 (plan `2026-12-07-ability-no-deceleration` §6): the reach a cast's approach brakes
    /// into ([`SimWorld::cast_reach`]) is the reach the range check tests, for a point, a unit and
    /// a placed structure: a caster whose centre is that far from the target body's centre is in
    /// range, and one 2⁻¹⁶ further is not.
    #[test]
    fn the_braking_reach_is_the_reach_the_range_check_tests() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world: SimWorld = crate::test_support::world(map, 0x0B_283);
        let pick = |world: &SimWorld, accept: &dyn Fn(&sim_types::AbilitySpec) -> bool| {
            world
                .catalog
                .archetypes()
                .find_map(|arch| {
                    let ability = arch.abilities.iter().find(|a| accept(a))?;
                    Some((arch.unit_type_id, ability.clone()))
                })
                .expect("the shipped catalog has such an ability")
        };
        let point = pick(&world, &|a| {
            a.target_kind == AbilityTargetKind::TargetPosition
                && matches!(a.effect, AbilityEffectSpec::Effect(_))
        });
        let mut unit = pick(&world, &|a| {
            a.target_kind == AbilityTargetKind::TargetEntity
                && matches!(a.effect, AbilityEffectSpec::Effect(_))
        });
        unit.1.target_filter = None;
        let placed = pick(&world, &|a| {
            matches!(a.effect, AbilityEffectSpec::PlaceStructure(_))
        });
        let target_kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion.max_speed > SimScalar::ZERO
                    && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                    && arch.collision_radius > SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .expect("a mobile unit");
        let target = world
            .spawn_unit(target_kind, PlayerId(1), SimVec2::from_i32(30, 24))
            .expect("open ground");
        let site = SimVec2::new(SimScalar::from_num(30.5), SimScalar::from_num(24.5));
        let epsilon = SimScalar::from_raw(1 << 16);
        let cases = [
            (point, (Some(SimVec2::from_i32(30, 24)), None)),
            (unit, (None, Some(target))),
            (placed, (Some(site), None)),
        ];
        for (row, ((caster_kind, ability), targets)) in (8..).step_by(4).zip(cases) {
            let caster = world
                .spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(8, row))
                .expect("open ground");
            let (centre, radius) = world
                .cast_target_body(&ability, targets.0, targets.1)
                .expect("the target body");
            let reach = world.cast_reach(&world.entities[&caster], &ability, radius);
            for (offset, expected) in [(SimScalar::ZERO, true), (epsilon, false)] {
                let at = SimVec2::new(centre.x - reach - offset, centre.y);
                world.entities.get_mut(&caster).expect("spawned").position = at;
                assert_eq!(
                    world.cast_in_range(&world.entities[&caster], &ability, targets),
                    Some(expected),
                    "{}: offset {offset:?}",
                    ability.name
                );
            }
            world.entities.get_mut(&caster).expect("spawned").position = SimVec2::from_i32(8, row);
        }
    }

    /// R-10 (plan `2026-11-18-structure-radius` §3 A8): a unit-target cast reaches a structure
    /// when the edges are within its cast range, the structure's edge at its radius. No shipped
    /// unit-target effect may target a structure (the only one's filter excludes them), so the
    /// range is asked of a scratch copy of it without its filter: in range at `cast range + r +
    /// R − 2⁻¹⁶` from a 3×3 at `R` = 1.8125, out of range at `+ 2⁻¹⁶`, and out at the first
    /// distance when `R` is 1.5.
    #[test]
    fn a_cast_on_a_structure_is_in_range_at_its_radius() {
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world: SimWorld = crate::test_support::world(map, 0x0B_135);
        let (caster_kind, caster_radius, mut ability) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                let ability = arch.abilities.iter().find(|ability| {
                    ability.target_kind == AbilityTargetKind::TargetEntity
                        && matches!(ability.effect, AbilityEffectSpec::Effect(_))
                })?;
                Some((arch.unit_type_id, arch.collision_radius, ability.clone()))
            })
            .expect("the shipped catalog has a unit-target effect ability");
        ability.target_filter = None;
        let dome = world
            .catalog
            .archetypes()
            .find(|arch| {
                matches!(
                    arch.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 3,
                        footprint_h: 3,
                        ..
                    }
                )
            })
            .map(|arch| arch.unit_type_id)
            .expect("the shipped catalog has a 3x3 structure");
        // Cells 30 to 33: the centre is (31.5, 31.5).
        let structure = world
            .spawn_structure(dome, PlayerId(1), 30, 30)
            .expect("open ground");
        let epsilon = SimScalar::from_raw(1 << 16);
        let caster = world
            .spawn_unit(caster_kind, PlayerId(0), SimVec2::from_i32(8, 8))
            .expect("open ground");
        let in_range = |world: &mut SimWorld, radius: f64, offset: SimScalar| {
            world
                .catalog
                .get_mut(dome)
                .expect("the dome's archetype")
                .collision_radius = SimScalar::from_num(radius);
            let distance =
                ability.cast_range + caster_radius + SimScalar::from_num(1.8125) + offset;
            let at = SimVec2::new(
                SimScalar::from_num(31.5) - distance,
                SimScalar::from_num(31.5),
            );
            world.entities.get_mut(&caster).expect("spawned").position = at;
            world.cast_in_range(&world.entities[&caster], &ability, (None, Some(structure)))
        };
        assert_eq!(in_range(&mut world, 1.8125, -epsilon), Some(true));
        assert_eq!(in_range(&mut world, 1.8125, epsilon), Some(false));
        assert_eq!(in_range(&mut world, 1.5, -epsilon), Some(false));
    }
}
