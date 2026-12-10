//! Unit predicates of the effect engine: which unit a unit-targeted node may act on, and the
//! resolved [`ResolvedFilter`] of searches and validators (plan D-1, D-15).
//!
//! A unit is a valid target while it exists, lives (`hp > 0`) and is not hidden, the editor's
//! default `Dead` and `Hidden` exclusions. Two kinds of unit are hidden: cargo in a transport,
//! and a gatherer inside a structure that hides its harvesters (plan
//! `2026-11-24-hidden-harvesters` D-4; `Entity::is_hidden`). Filters additionally
//! exclude invulnerable units and narrow by owner, plane, structure, garrison, attribute and
//! status.
//!
//! The one exception to the hidden exclusion is a passenger reached through an
//! `EnumPassengers` node (plan `2026-12-09-bunker-garrison` D-8, 5.0.14 `CEffectEnumTransport`):
//! for that node's child alone, [`cargo_target`] and [`passes_filter_on_cargo`] admit a live
//! passenger; every other rule applies.

use super::state::EffectWorld;
use crate::catalog::{ResolvedFilter, UnitCatalog};
use crate::entity::Entity;
use sim_types::{
    EffectContext, EntityId, FilterAlliance, GarrisonRule, MoverType, ShapeKind, StructureRule,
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

/// Whether `entity` is in the air plane now: its stance's locomotion (`Entity::locomotion`, plan
/// `2026-12-08-liberator-defender-viking-landing` D-7).
pub(crate) fn is_air(entity: &Entity, catalog: &UnitCatalog) -> bool {
    let Ok(arch) = catalog.get(entity.unit_type_id) else {
        return false;
    };
    entity.locomotion(arch).mover_type == MoverType::Air
}

/// Whether `entity` is a structure (a dome footprint).
pub(crate) fn is_structure(entity: &Entity, catalog: &UnitCatalog) -> bool {
    catalog
        .get(entity.unit_type_id)
        .is_ok_and(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
}

/// Whether `entity` passes `filter` for a node running with `context`.
pub(crate) fn passes_filter(
    filter: ResolvedFilter,
    context: &EffectContext,
    entity: &Entity,
    catalog: &UnitCatalog,
    effects: &EffectWorld,
) -> bool {
    !entity.is_hidden() && passes_filter_on_cargo(filter, context, entity, catalog, effects)
}

/// Whether `entity` passes `filter` for a node running with `context`, a hidden unit included:
/// the validator of an `EnumPassengers` node's child, whose target is a passenger (plan
/// `2026-12-09-bunker-garrison` D-8). Every other caller uses [`passes_filter`].
pub(crate) fn passes_filter_on_cargo(
    filter: ResolvedFilter,
    context: &EffectContext,
    entity: &Entity,
    catalog: &UnitCatalog,
    effects: &EffectWorld,
) -> bool {
    if !entity.is_alive() || entity.is_invulnerable {
        return false;
    }
    let alliance = match filter.alliance {
        FilterAlliance::Any => true,
        FilterAlliance::AnyButSelf => context.caster != Some(entity.id),
        FilterAlliance::Enemy => entity.owner != context.owner,
        FilterAlliance::Friendly => entity.owner == context.owner,
    };
    if !alliance {
        return false;
    }
    let plane = if is_air(entity, catalog) {
        filter.air
    } else {
        filter.ground
    };
    if !plane {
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
    // A larva spawner must be one by capability and completed (plan
    // `2026-12-02-morphs-larva-warpin-power` D-10).
    let spawner = !filter.spawns_larva
        || (entity.is_completed
            && catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| arch.capabilities.larva.is_some()));
    let garrison = match filter.garrison {
        GarrisonRule::Include => true,
        GarrisonRule::Exclude => !is_garrison(entity, catalog),
        GarrisonRule::Only => is_garrison(entity, catalog),
    };
    structures
        && garrison
        && attributes
        && spawner
        && filter
            .without_status
            .is_none_or(|status| !effects.has_status(entity.id, status))
}
