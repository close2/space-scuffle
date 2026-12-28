//! Unit predicates of the effect engine: which unit a unit-targeted node may act on, and the
//! resolved [`ResolvedFilter`] of searches and validators (plan D-1, D-15).
//!
//! A unit is a valid target while it exists, lives (`hp > 0`) and is not hidden, the editor's
//! default `Dead` and `Hidden` exclusions. Two kinds of unit are hidden: cargo in a transport,
//! and a gatherer inside a structure that hides its harvesters (plan
//! `2026-11-24-hidden-harvesters` D-4; `Entity::is_hidden`). Filters additionally
//! exclude invulnerable units and narrow by owner, plane, structure, garrison, attribute and
//! status; a status an archetype carries innately counts as carried (plan
//! `2026-12-08-control-spells` D-9).
//!
//! The one exception to the hidden exclusion is a passenger reached through an
//! `EnumPassengers` node (plan `2026-12-09-bunker-garrison` D-8, 5.0.14 `CEffectEnumTransport`):
//! for that node's child alone, [`cargo_target`] and [`passes_filter_on_cargo`] admit a live
//! passenger; every other rule applies.

use super::state::EffectWorld;
use crate::catalog::{ResolvedFilter, UnitArchetype, UnitCatalog};
use crate::entity::Entity;
use sim_types::{
    EffectContext, EntityId, FilterAlliance, GarrisonRule, MoverType, ShapeKind, StatusId,
    StructureRule,
};
use std::collections::BTreeMap;

/// The unit `id` if a unit-targeted node may act on it now.
pub(crate) fn unit_target(entities: &BTreeMap<EntityId, Entity>, id: EntityId) -> Option<&Entity> {
    entities
        .get(&id)
        .filter(|entity| entity.is_alive() && !entity.is_hidden())
}

/// The passenger `id` if the child of an `EnumPassengers` node may act on it now: it exists,
/// lives and is aboard a carrier (plan `2026-12-09-bunker-garrison` D-8).
pub(crate) fn cargo_target(entities: &BTreeMap<EntityId, Entity>, id: EntityId) -> Option<&Entity> {
    entities
        .get(&id)
        .filter(|entity| entity.is_alive() && entity.is_loaded_in_transport())
}

/// Whether `entity` is a garrison carrier: its archetype's transport spec has a garrison (the
/// 5.0.14 validator `IsBunker`, by capability).
pub(crate) fn is_garrison(entity: &Entity, catalog: &UnitCatalog) -> bool {
    catalog.get(entity.unit_type_id).is_ok_and(|arch| {
        arch.capabilities
            .transport
            .as_ref()
            .is_some_and(|transport| transport.garrison.is_some())
    })
}

/// Whether `entity` is in the air plane now for searches and validators: its combat plane
/// (`Entity::combat_plane`, plan `2026-12-08-control-spells` D-5), which is its stance's
/// locomotion (plan `2026-12-08-liberator-defender-viking-landing` D-7) unless a status lifts
/// it.
pub(crate) fn is_air(entity: &Entity, catalog: &UnitCatalog) -> bool {
    let Ok(arch) = catalog.get(entity.unit_type_id) else {
        return false;
    };
    entity.combat_plane(arch) == MoverType::Air
}

/// Whether `entity` is in the air plane, alone or with the ground plane (a `CliffWalker`), as
/// 5.0.14's excluded `Air` search filter tests it (plan `2026-12-08-control-spells`
/// Amendment 5).
fn in_air_plane(entity: &Entity, catalog: &UnitCatalog) -> bool {
    catalog.get(entity.unit_type_id).is_ok_and(|arch| {
        crate::combat::shares_combat_plane(MoverType::Air, entity.combat_plane(arch))
    })
}

/// Whether `entity` is a structure (a dome footprint).
pub(crate) fn is_structure(entity: &Entity, catalog: &UnitCatalog) -> bool {
    catalog
        .get(entity.unit_type_id)
        .is_ok_and(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
}

/// Whether the unit `carrier` carries passengers, its hold's for an exit of a shared hold
/// (5.0.14 `HasNoCargo` refuses it; plan `2026-12-09-nydus-network` D-2).
// PERFORMANCE RATIONALE:
// Why: A passenger knows its carrier (`Entity::transport_carrier`), but a carrier keeps no list
// of its passengers; the transport subsystem asks the same inverse question the same way.
// What: One scan of the entity map in id order, run only for a filter that sets
// `without_cargo`, which only single-target validators do.
// Trade-off: O(N) per such test instead of a carrier-side count that every load and unload
// would have to keep in step.
fn carries_passengers(
    entities: &BTreeMap<EntityId, Entity>,
    catalog: &UnitCatalog,
    carrier: EntityId,
) -> bool {
    crate::transport::hold_passengers_in(entities, catalog, carrier)
        .next()
        .is_some()
}

/// Whether `entity`, one of `entities`, passes `filter` for a node running with `context`.
pub(crate) fn passes_filter(
    filter: ResolvedFilter,
    context: &EffectContext,
    entity: &Entity,
    (catalog, effects, entities): (&UnitCatalog, &EffectWorld, &BTreeMap<EntityId, Entity>),
) -> bool {
    !entity.is_hidden()
        && passes_filter_on_cargo(filter, context, entity, (catalog, effects, entities))
}

/// Whether `entity` passes `filter` for a node running with `context`, a hidden unit included:
/// the validator of an `EnumPassengers` node's child, whose target is a passenger (plan
/// `2026-12-09-bunker-garrison` D-8). Every other caller uses [`passes_filter`].
pub(crate) fn passes_filter_on_cargo(
    filter: ResolvedFilter,
    context: &EffectContext,
    entity: &Entity,
    (catalog, effects, entities): (&UnitCatalog, &EffectWorld, &BTreeMap<EntityId, Entity>),
) -> bool {
    // A status's invulnerability refuses it too (plan `2026-12-15-hellbat-archon-battlecruiser`
    // D-8): no validator admits the bearer.
    if !entity.is_alive() || entity.is_invulnerable || entity.status_modifiers().invulnerable {
        return false;
    }
    let alliance = match filter.alliance {
        FilterAlliance::Any => true,
        FilterAlliance::AnyButSelf => context.caster != Some(entity.id),
        FilterAlliance::Enemy => entity.owner != context.owner,
        FilterAlliance::Friendly => entity.owner == context.owner,
        FilterAlliance::FriendlyButSelf => {
            entity.owner == context.owner && context.caster != Some(entity.id)
        }
    };
    if !alliance {
        return false;
    }
    let plane = if is_air(entity, catalog) {
        filter.air
    } else {
        filter.ground
    };
    if !plane || (filter.without_air_plane && in_air_plane(entity, catalog)) {
        return false;
    }
    let structure = is_structure(entity, catalog);
    let structures = match filter.structures {
        StructureRule::Include => true,
        StructureRule::Exclude => !structure,
        StructureRule::Only => structure,
    };
    let attributes = filter.without_attributes.is_empty()
        || catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| !arch.attributes.intersects(filter.without_attributes));
    // Every required attribute (plan `2026-12-16-heal-and-repair` D-7).
    let required = filter.with_attributes.is_empty()
        || catalog
            .get(entity.unit_type_id)
            .is_ok_and(|arch| arch.attributes.contains(filter.with_attributes));
    // Repair's `UnderConstruction` exclusion (D-7).
    let completed = !filter.completed_only || entity.is_completed;
    // A larva spawner must be one by capability and completed (plan
    // `2026-12-02-morphs-larva-warpin-power` D-10).
    let spawner = !filter.spawns_larva
        || (entity.is_completed
            && catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| arch.capabilities.larva.is_some()));
    // 5.0.14's `TimeWarpViableTargets`: a producer by capability.
    let producer = !filter.produces
        || catalog
            .get(entity.unit_type_id)
            .is_ok_and(UnitArchetype::produces);
    let garrison = match filter.garrison {
        GarrisonRule::Include => true,
        GarrisonRule::Exclude => !is_garrison(entity, catalog),
        GarrisonRule::Only => is_garrison(entity, catalog),
    };
    // 5.0.14's `NotWarpingIn` and `HasNoCargo` (plan `2026-12-08-control-spells` D-2).
    let warping = filter.not_warping && entity.is_warping();
    let cargo = filter.without_cargo && carries_passengers(entities, catalog, entity.id);
    // 5.0.14's `NotInterceptor`.
    let hangar_member = filter.without_hangar_members && entity.hangar_link().is_some();
    structures
        && garrison
        && attributes
        && required
        && completed
        && spawner
        && producer
        && !warping
        && !cargo
        && !hangar_member
        && filter
            .without_statuses
            .as_slice()
            .iter()
            .all(|&status| !has_status(entity, status, catalog, effects))
}

/// Whether `entity` carries `status`, as an active instance or innate to its archetype
/// (`ArchetypeCapabilities::innate_statuses`; plan `2026-12-08-control-spells` D-9).
pub(crate) fn has_status(
    entity: &Entity,
    status: StatusId,
    catalog: &UnitCatalog,
    effects: &EffectWorld,
) -> bool {
    effects.has_status(entity.id, status)
        || catalog.get(entity.unit_type_id).is_ok_and(|arch| {
            arch.capabilities
                .innate_statuses
                .iter()
                .any(|name| catalog.spells().status_id(name) == Some(status))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::production::WarpProgress;
    use sim_types::{AbilitySource, EffectTarget, PlayerId, SimScalar, SimVec2, TargetFilter};

    /// Plan `2026-12-08-control-spells` D-2, D-9: Neural Parasite's filter refuses a unit whose
    /// archetype carries `frenzy` innately and a unit warping in, and admits the same unit
    /// otherwise; an innate status counts as carried for `has_status`.
    #[test]
    fn innate_statuses_and_warping_units_are_refused() -> Result<(), &'static str> {
        let catalogs = crate::test_support::shipped_catalogs();
        let units = &catalogs.units;
        let spells = units.spells();
        let frenzy = spells.status_id("frenzy").ok_or("the frenzy status")?;
        let filter = spells
            .resolve_filter(&TargetFilter {
                without_statuses: vec!["frenzy".into(), "neural_parasite".into()],
                not_warping: true,
                ..TargetFilter::default()
            })
            .ok_or("a resolvable filter")?;
        let frenzied = units
            .archetypes()
            .find(|arch| !arch.capabilities.innate_statuses.is_empty())
            .ok_or("an innate archetype")?;
        let plain = units
            .archetypes()
            .find(|arch| {
                arch.capabilities.innate_statuses.is_empty()
                    && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
            })
            .ok_or("a plain archetype")?;
        let effects = EffectWorld::default();
        let mut entities = BTreeMap::new();
        let ultralisk = Entity::from_archetype(EntityId(1), PlayerId(1), SimVec2::ZERO, frenzied);
        let mut warping = Entity::from_archetype(EntityId(2), PlayerId(1), SimVec2::ZERO, plain);
        let context = EffectContext {
            owner: PlayerId(0),
            caster: None,
            ability: AbilitySource {
                unit_type: plain.unit_type_id,
                ability: 0,
            },
            origin: SimVec2::ZERO,
            source_point: SimVec2::ZERO,
            target: EffectTarget::Unit(EntityId(2)),
            cast_point: None,
        };
        entities.insert(ultralisk.id, ultralisk.clone());
        let pass = |entity: &Entity, entities: &BTreeMap<EntityId, Entity>| {
            passes_filter(filter, &context, entity, (units, &effects, entities))
        };
        assert!(has_status(&ultralisk, frenzy, units, &effects));
        assert!(!pass(&ultralisk, &entities), "frenzied");
        assert!(pass(&warping, &entities), "the plain unit passes");
        warping.warp = Some(WarpProgress {
            gate: EntityId(3),
            gate_type: plain.unit_type_id,
            progress: SimScalar::ONE,
            total: SimScalar::from_i32(2),
            paid_minerals: 0,
            paid_gas: 0,
        });
        assert!(!pass(&warping, &entities), "warping in");
        Ok(())
    }
}
