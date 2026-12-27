//! Starting a heal or a repair by itself: the healer autocast (plan `2026-12-16-heal-and-repair`
//! D-6; 5.0.14 `MedivacHeal`'s `AutoCast`/`AutoCastOn`, `AutoCastRange 6`, `healCasterMinEnergy`
//! and `TargetSorts`, `Repair`'s `AutoCast`, `AutoCastRange 7`, and the Shield
//! Battery's Recharge, `voidmulti` AbilData:881-918).
//!
//! # Responsibility
//! A unit whose archetype names a healer ability in an [`AutocastSource::Ability`] autocast, and
//! whose switch for it is on, looks for a target by itself when it is free to: completed,
//! visible, not channelling, not locked after a cast, not unpowered, holding no healing, holding
//! at least the rule's minimum energy, and idle, holding position, attack-moving or scan-moving (Q0232 U-70
//! (a)). It searches the spatial grid for a unit within the rule's range of its edge (within the
//! ability's cast range while it holds position or when it cannot walk, since it never walks out)
//! that the
//! ability admits ([`SimWorld::unit_target_admitted`] and [`SimWorld::healer_admits_target`]: the
//! filter, damaged, seen, not loaded), ranks them by the rule's sorts and then by `EntityId`, and
//! puts the cast at the front of its orders, ahead of the order it keeps: an attack-move resumes
//! once the target is full. A healer that cannot walk commits the cast at once
//! ([`SimWorld::heal_in_place`]).
//!
//! # How it fits
//! `SimWorld::step_into` calls [`SimWorld::start_healer_autocasts`] right after acquisition,
//! whose phase rebuilds the spatial grid from this tick's positions, and before movement, which
//! approaches the target and commits the cast through the targeted cast pipeline.
//!
//! # Invariants
//! - Units are visited in ascending `EntityId`, and the candidates of a search are ranked by a
//!   total order ending in the `EntityId`, so the visit order of the grid is moot.
//! - Each unit searches once every [`AUTOCAST_SCAN_PERIOD_TICKS`] ticks, on the ticks where
//!   `tick % period == id % period`; a target that stays admissible is found within that many
//!   ticks of becoming so.
//! - The scan allocates nothing in steady state: its lists are retained scratch.
//! - No code names a unit or an ability: the switch, the rule and the ability are data (charter
//!   §3.3).

use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::world::healing::healed_vital;
use crate::SimWorld;
use sim_types::{
    AbilitySpec, AutocastSource, EntityId, FollowKind, HealSort, HealerAutocast, ShapeKind,
    SimScalar, UnitOrder,
};

// PERFORMANCE RATIONALE:
// Why: A grid search per healer per tick is the costliest part of the autocast, and a support
//      unit gains nothing from finding a target a few ticks sooner.
// What: Each unit searches once every 8 ticks, staggered by its id, so a world's searches are
//      spread evenly over the ticks.
// Trade-off: A target is found up to 7 ticks (0.28 s) later than a per-tick search would find
//      it; the test `a_staggered_scan_finds_within_the_period` proves the bound.
/// How often, in ticks, one unit runs its healer autocast search (plan D-6).
pub const AUTOCAST_SCAN_PERIOD_TICKS: u32 = 8;

/// Whether `id` searches on `tick` (its stagger slot).
fn scans_on(tick: u32, id: EntityId) -> bool {
    tick % AUTOCAST_SCAN_PERIOD_TICKS == id.0 % AUTOCAST_SCAN_PERIOD_TICKS
}

/// Whether `entity` is free to start a healer by itself (module docs, Q0232 U-70 (a)), and
/// whether it holds position.
fn free_to_autocast(entity: &Entity) -> Option<bool> {
    let free = entity.is_alive()
        && entity.is_completed
        && !entity.is_hidden()
        && entity.channeling_remaining_ticks == 0
        && !entity.is_action_locked()
        && entity.healing.is_none()
        && !entity.status_modifiers().stun;
    if !free {
        return None;
    }
    match entity.order_queue.front() {
        None
        | Some(
            UnitOrder::Idle
            | UnitOrder::AttackMove { .. }
            | UnitOrder::Follow {
                kind: FollowKind::AcquireMove,
                ..
            },
        ) => Some(false),
        Some(UnitOrder::HoldPosition) => Some(true),
        Some(_) => None,
    }
}

/// The first healer autocast of `arch` switched on for `entity`, as its ability index, the
/// ability and its rule, if any.
fn switched_on_healer<'a>(
    entity: &Entity,
    arch: &'a UnitArchetype,
) -> Option<(u8, &'a AbilitySpec, &'a HealerAutocast)> {
    arch.capabilities
        .autocasts
        .iter()
        .enumerate()
        .filter(|(bit, _)| entity.autocast().is_on(*bit))
        .find_map(|(_, spec)| {
            let AutocastSource::Ability(name) = &spec.source else {
                return None;
            };
            let index = arch.abilities.iter().position(|a| a.name == *name)?;
            let ability = arch.abilities.get(index)?;
            let rule = ability.effect.healer()?.autocast.as_ref()?;
            Some((u8::try_from(index).ok()?, ability, rule))
        })
}

impl Entity {
    /// Puts the order to cast the ability at `ability_index` on `target` at the front of this
    /// unit's queue, ahead of the orders it keeps (plan D-6): the healer autocast's order. A cast
    /// order is no route order, so the route ordinals stay exact. A loaded unit or one inside a
    /// foundation is left as it was.
    pub(crate) fn issue_unit_cast_at_front(&mut self, ability_index: u8, target: EntityId) -> bool {
        if self.is_loaded_in_transport() || self.is_inside_foundation() {
            return false;
        }
        self.order_queue.push_front(UnitOrder::CastAbility {
            ability_index,
            target_pos: None,
            target_entity: Some(target),
        });
        true
    }
}

impl SimWorld {
    /// Runs this tick's healer autocast searches, in ascending id (module docs).
    pub(crate) fn start_healer_autocasts(&mut self) {
        let mut scans = std::mem::take(&mut self.effect_scratch.heal_scans);
        scans.clear();
        let tick = self.current_tick;
        for entity in self.entities.values() {
            if !scans_on(tick, entity.id)
                || free_to_autocast(entity).is_none()
                || self.is_unpowered(entity.id)
            {
                continue;
            }
            let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
                continue;
            };
            if let Some((index, _, rule)) = switched_on_healer(entity, arch) {
                if entity.energy >= rule.min_caster_energy {
                    scans.push((entity.id, index));
                }
            }
        }
        if scans.is_empty() {
            self.effect_scratch.heal_scans = scans;
            return;
        }
        // The catalog's largest radius bounds how far beyond the range a candidate's centre lies.
        let largest = self
            .catalog
            .archetypes()
            .fold(SimScalar::ZERO, |largest, arch| {
                largest.max(arch.collision_radius)
            });
        let mut neighbors = std::mem::take(&mut self.effect_scratch.heal_neighbors);
        for &(caster, index) in &scans {
            if let Some(target) = self.heal_autocast_target(caster, index, largest, &mut neighbors)
            {
                let issued = self
                    .entities
                    .get_mut(&caster)
                    .is_some_and(|entity| entity.issue_unit_cast_at_front(index, target));
                if issued && self.is_immobile_caster(caster) {
                    self.heal_in_place(caster, index, target);
                }
            }
        }
        self.effect_scratch.heal_neighbors = neighbors;
        self.effect_scratch.heal_scans = scans;
    }

    /// The target `caster`'s healer at `index` starts on, if any: the best-ranked unit within
    /// the rule's range (the cast range while holding position or unable to walk) that the
    /// ability admits.
    fn heal_autocast_target(
        &self,
        caster: EntityId,
        index: u8,
        largest: SimScalar,
        neighbors: &mut Vec<EntityId>,
    ) -> Option<EntityId> {
        let entity = self.entities.get(&caster)?;
        let stays = free_to_autocast(entity)? || self.is_immobile_caster(caster);
        let arch = self.catalog.get(entity.unit_type_id).ok()?;
        let ability = arch.abilities.get(usize::from(index))?;
        let spec = ability.effect.healer()?;
        let rule = spec.autocast.as_ref()?;
        let range = if stays {
            self.effective_cast_range(entity, ability)
        } else {
            rule.range
        };
        let radius = range
            .saturating_add(arch.collision_radius)
            .saturating_add(largest);
        self.spatial_hash
            .query_radius_unordered(entity.position, radius, neighbors);
        neighbors
            .iter()
            .filter_map(|&id| {
                // A target the unit just gave up, out of every reach, is left alone for a while.
                if entity.movement.abandoned_target == Some(id) {
                    return None;
                }
                let target = self.entities.get(&id)?;
                let target_arch = self.catalog.get(target.unit_type_id).ok()?;
                let edge = entity
                    .position
                    .distance(target.position)
                    .saturating_sub(arch.collision_radius)
                    .saturating_sub(target_arch.collision_radius);
                let admitted = edge <= range
                    && !(rule.skips_unarmed_structures && is_unarmed_structure(target_arch))
                    && self.unit_target_admitted(entity, ability, index, id)
                    && self.healer_admits_target(ability, target);
                admitted.then(|| {
                    (
                        rank(rule, healed_vital(spec, target, target_arch), edge),
                        id,
                    )
                })
            })
            .min()
            .map(|(_, id)| id)
    }
}

/// Whether `arch` is a structure that can hold no weapon.
fn is_unarmed_structure(arch: &UnitArchetype) -> bool {
    matches!(arch.shape, ShapeKind::BuildingDome { .. }) && !arch.can_ever_be_armed()
}

/// The ranking key of a candidate at `edge` world units with `current` of `max` points of the
/// healed vital for `rule` (5.0.14 `TargetSorts`): the
/// rule's first two sorts in order, the vital's fraction and edge distance, each
/// lowest first; unused keys are zero, so the `EntityId` that follows decides.
fn rank(
    rule: &HealerAutocast,
    (current, max): (SimScalar, SimScalar),
    edge: SimScalar,
) -> [SimScalar; 2] {
    let mut key = [SimScalar::ZERO; 2];
    for (slot, sort) in key.iter_mut().zip(&rule.sorts) {
        *slot = match sort {
            HealSort::VitalFraction => current.checked_div(max).unwrap_or(SimScalar::ONE),
            HealSort::Distance => edge,
        };
    }
    key
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{PlayerId, SimVec2, Tick, TickBundle};

    /// Plan §7.1 test 11: the healing pass and the autocast scan allocate nothing in steady
    /// state. Ten shuttles with Heal on, each beside a damaged Biological unit kept damaged,
    /// search and heal for 200 ticks after a warm-up; the retained scratch lists of both keep
    /// their capacity, so none of them grew (the passes allocate in no other place).
    #[test]
    fn the_scan_and_the_pass_keep_their_scratch_in_steady_state() {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))
            .expect("invariant: a flat map");
        let mut world = crate::test_support::world(map, 0x0B_38B);
        let healer = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.capabilities.autocasts.iter().any(|spec| {
                    matches!(spec.source, AutocastSource::Ability(_)) && spec.on_at_creation
                })
            })
            .map(|arch| arch.unit_type_id)
            .expect("a shipped healer whose autocast is on at creation");
        let patient = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.attributes
                    .contains(sim_types::AttributeFlags::BIOLOGICAL)
                    && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                    && arch.max_hp > SimScalar::from_i32(40)
            })
            .map(|arch| arch.unit_type_id)
            .expect("a Biological unit");
        let mut patients = Vec::new();
        for row in 0..10 {
            let y = 6 + row * 5;
            let shuttle = world
                .spawn_unit(healer, PlayerId(0), SimVec2::from_i32(20, y))
                .expect("open ground");
            world.entities.get_mut(&shuttle).expect("spawned").energy = SimScalar::from_i32(200);
            patients.push(
                world
                    .spawn_unit(patient, PlayerId(0), SimVec2::from_i32(22, y))
                    .expect("open ground"),
            );
        }
        let run = |world: &mut SimWorld| {
            for &id in &patients {
                world.entities.get_mut(&id).expect("spawned").hp = SimScalar::from_i32(10);
            }
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            assert!(world.diagnostics().is_empty(), "{:?}", world.diagnostics());
        };
        for _ in 0..40 {
            run(&mut world);
        }
        let capacities = |world: &SimWorld| {
            let scratch = &world.effect_scratch;
            [
                scratch.heal_scans.capacity(),
                scratch.heal_neighbors.capacity(),
                scratch.healers.capacity(),
                scratch.heal_ends.capacity(),
            ]
        };
        let warm = capacities(&world);
        assert!(warm[2] >= 10, "the shuttles heal: {warm:?}");
        for _ in 0..200 {
            run(&mut world);
            assert_eq!(capacities(&world), warm);
        }
    }

    /// D-6: each id searches on exactly one tick of every period, the one its stagger names, so
    /// a target admissible from tick `t` on is searched for by tick `t + 7` at the latest.
    #[test]
    fn a_staggered_scan_finds_within_the_period() {
        for id in 0..32_u32 {
            let slots: Vec<u32> = (100..100 + AUTOCAST_SCAN_PERIOD_TICKS)
                .filter(|&tick| scans_on(tick, EntityId(id)))
                .collect();
            assert_eq!(slots.len(), 1, "id {id} searches once per period");
            for start in 0..64_u32 {
                let found = (start..start + AUTOCAST_SCAN_PERIOD_TICKS)
                    .any(|tick| scans_on(tick, EntityId(id)));
                assert!(found, "id {id} from tick {start}");
            }
        }
    }
}
