//! Unit predicates of the effect engine: which unit a unit-targeted node may act on, and the
//! resolved [`ResolvedFilter`] of searches and validators (plan D-1, D-15).
//!
//! A unit is a valid target while it exists, lives (`hp > 0`) and is not hidden, the editor's
//! default `Dead` and `Hidden` exclusions. Two kinds of unit are hidden: cargo in a transport,
//! and a gatherer inside a structure that hides its harvesters (plan
//! `2026-11-24-hidden-harvesters` D-4; `Entity::is_hidden`). Filters additionally
//! exclude invulnerable units and narrow by owner, plane, structure, attribute and status.

use super::state::EffectWorld;
use crate::catalog::{ResolvedFilter, UnitCatalog};
use crate::entity::Entity;
use sim_types::{EffectContext, EntityId, FilterAlliance, MoverType, ShapeKind, StructureRule};
use std::collections::BTreeMap;

/// The unit `id` if a unit-targeted node may act on it now.
pub(crate) fn unit_target(entities: &BTreeMap<EntityId, Entity>, id: EntityId) -> Option<&Entity> {
    entities
        .get(&id)
        .filter(|entity| entity.is_alive() && !entity.is_hidden())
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

/// Whether `entity` is a structure (a dome footprint).
pub(crate) fn is_structure(entity: &Entity, catalog: &UnitCatalog) -> bool {
    catalog
        .get(entity.unit_type_id)
        .is_ok_and(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }))
}

/// Whether the unit `carrier` carries passengers (5.0.14 `HasNoCargo` refuses it).
// PERFORMANCE RATIONALE:
// Why: A passenger knows its carrier (`Entity::transport_carrier`), but a carrier keeps no list
// of its passengers; the transport subsystem asks the same inverse question the same way.
// What: One scan of the entity map in id order, run only for a filter that sets
// `without_cargo`, which only single-target validators do.
// Trade-off: O(N) per such test instead of a carrier-side count that every load and unload
// would have to keep in step.
fn carries_passengers(entities: &BTreeMap<EntityId, Entity>, carrier: EntityId) -> bool {
    entities
        .values()
        .any(|unit| unit.transport_carrier() == Some(carrier))
}

/// Whether `entity`, one of `entities`, passes `filter` for a node running with `context`.
pub(crate) fn passes_filter(
    filter: ResolvedFilter,
    context: &EffectContext,
    entity: &Entity,
    (catalog, effects, entities): (&UnitCatalog, &EffectWorld, &BTreeMap<EntityId, Entity>),
) -> bool {
    if !entity.is_alive() || entity.is_hidden() || entity.is_invulnerable {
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
    // 5.0.14's `NotWarpingIn` and `HasNoCargo` (plan `2026-12-08-control-spells` D-2).
    let warping = filter.not_warping && entity.is_warping();
    let cargo = filter.without_cargo && carries_passengers(entities, entity.id);
    structures
        && attributes
        && spawner
        && !warping
        && !cargo
        && filter
            .without_status
            .is_none_or(|status| !effects.has_status(entity.id, status))
}
