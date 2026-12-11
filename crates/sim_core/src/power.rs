//! # Power: derived power fields and the per-tick power phase
//!
//! Plan `2026-12-02-morphs-larva-warpin-power` D-12 (WP5): `StarCraft` II 5.0.14 powers Protoss
//! structures from fields (`CBehaviorPowerSource`) and disables a user (`CBehaviorPowerUser`
//! `PowerUserQueue`) that stands in none. This module evaluates those rules from the catalog's
//! [`PowerSourceSpec`] and [`PowerUserSpec`] capabilities.
//!
//! ## Responsibility
//! - **The power phase** ([`SimWorld::update_power`]) runs first in every tick, before commands,
//!   so admission, production, construction, acquisition, vision and weapons all read the power
//!   of the state the previous tick left: a Pylon reaped at the end of tick N leaves its users
//!   unpowered from tick N + 1's first phase, before any production update.
//! - **Levels.** A point's level on a network, for one owner, is the highest level of the owner's
//!   active fields on that network that cover it (distance from the source's centre at most the
//!   radius, inclusive) and whose cliff reach admits the point's cliff level; 0 when none does.
//!   A field is active when its structure is alive and completed (or the field works under
//!   construction), and, for a field switched on by a morph, while the structure runs a morph
//!   job. A field with a requirement is active only when its own centre has the required level,
//!   evaluated in a second pass over the unconditional fields (catalog validation keeps a
//!   required network free of conditional fields, so one pass settles all).
//! - **Users.** Each user's level at its centre on its network is recorded; a completed user
//!   below its `min_level` is unpowered ([`SimWorld::is_unpowered`]).
//!
//! ## How it fits
//! Readers: production admission and countdown (`crate::production`), construction admission
//! and arrival (`check_build`), target acquisition, threat ranking, ability casts, the weapon
//! phase and detection (`world::vision`). Warp-in admission reads [`SimWorld::power_level_at`] and the
//! warp countdown `PowerWorkspace::level_at` (plan D-13).
//!
//! ## Invariants
//! - Nothing here is hashed: the workspace is a pure function of hashed state (entities, their
//!   archetypes, the map's cliff levels), rebuilt every tick, so two worlds with equal checksums
//!   derive equal power.
//! - Every list is filled in `EntityId` order and then sorted by a total key, so the derived
//!   levels are independent of anything but the state.

use crate::entity::Entity;
use crate::production::{ProductionItem, ProductionJob};
use crate::{SimWorld, UnitCatalog};
use sim_map::SimMap;
use sim_types::{
    CliffReach, EntityId, PlayerId, PowerFieldView, PowerNetworkId, PowerSourceSpec, PowerUserSpec,
    SimScalar, SimVec2,
};
use std::collections::BTreeMap;

/// One active power field of this tick, placed in the bucket index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlacedField {
    /// The bucket key: owner, network and bucket row and column (see [`bucket_key`]).
    key: u64,
    /// The level the field provides.
    level: u8,
    /// The field's radius squared, world units squared.
    radius_sq: SimScalar,
    /// The structure's centre.
    centre: SimVec2,
    /// The cliff level of the structure's cell.
    cliff: u8,
    /// The ground the field reaches.
    reach: CliffReach,
    /// The structure providing the field, for the player view.
    source: EntityId,
    /// The field's network, for the player view (the key holds it too, packed).
    network: PowerNetworkId,
    /// The field's radius, world units, for the player view.
    radius: SimScalar,
}

/// A field waiting for the second pass: its structure's owner and centre, and its spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConditionalField {
    source: EntityId,
    owner: PlayerId,
    centre: SimVec2,
    cliff: u8,
    spec: PowerSourceSpec,
}

/// The derived power of one user this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPower {
    /// The user.
    pub id: EntityId,
    /// Its centre's level on its network.
    pub level: u8,
    /// Whether it is completed and below its `min_level`.
    pub unpowered: bool,
}

// PERFORMANCE RATIONALE:
// Why: Every user asks which of its owner's fields cover it; scanning every field per user is
//      O(fields × users) per tick, and the phase runs every tick.
// What: Fields sit in a vector sorted by (owner, network, bucket row, bucket column), with buckets
//      as wide as the largest active radius, so a point's covering fields lie in the 3 × 3
//      buckets around it, found by binary search. The vectors are retained between ticks.
// Trade-off: One sort per tick and a coarser bucket than the spatial hash's cells, in exchange
//      for O((fields + users) log fields) work and no allocation in steady state.

/// The power phase's derived state: active fields, bucketed, and every user's level. Not hashed;
/// rebuilt by [`SimWorld::update_power`] every tick.
#[derive(Debug, Default)]
pub(crate) struct PowerWorkspace {
    /// Active fields, sorted by key.
    fields: Vec<PlacedField>,
    /// Fields with a requirement, waiting for the second pass.
    conditional: Vec<ConditionalField>,
    /// Conditional fields the second pass switched on, before they join `fields`.
    promoted: Vec<PlacedField>,
    /// Every power user's derived power, in `EntityId` order.
    users: Vec<UserPower>,
    /// The bucket side, world units: the largest active radius rounded up, at least 1.
    bucket: SimScalar,
}

/// The bucket of coordinate `value` for buckets `side` wide, clamped to 16 bits.
fn bucket_of(value: SimScalar, side: SimScalar) -> u16 {
    let index = value.saturating_div(side).raw() >> 32;
    u16::try_from(index.max(0)).unwrap_or(u16::MAX)
}

/// The sort key of a field of `owner` on `network` in bucket `(column, row)`.
fn bucket_key(owner: PlayerId, network: PowerNetworkId, column: u16, row: u16) -> u64 {
    (u64::from(owner.0) << 48)
        | (u64::from(network.0) << 32)
        | (u64::from(row) << 16)
        | u64::from(column)
}

/// The cliff level of the cell under `point`, or `None` off the map.
fn cliff_at(map: &SimMap, point: SimVec2) -> Option<u8> {
    let (x, y) = map.world_to_cell(point).ok()?;
    map.cell(x, y).ok().map(|cell| cell.cliff_level.0)
}

/// Whether `entity` runs a structure morph job now (its front job is a morph in production).
fn runs_morph_job(entity: &Entity) -> bool {
    matches!(
        entity.production_queue.front(),
        Some(ProductionJob {
            item: ProductionItem::Morph(_),
            in_production: true,
            ..
        })
    )
}

/// Whether `spec` of `entity` is on, apart from its requirement.
fn base_active(entity: &Entity, spec: &PowerSourceSpec) -> bool {
    entity.is_alive()
        && !entity.is_loaded_in_transport()
        && (entity.is_completed || spec.while_under_construction)
        && (!spec.only_while_morphing || runs_morph_job(entity))
}

impl PowerWorkspace {
    /// The highest level among `owner`'s fields on `network` covering `point` on cliff level
    /// `cliff`, 0 when none does.
    fn level(&self, owner: PlayerId, network: PowerNetworkId, point: SimVec2, cliff: u8) -> u8 {
        if self.fields.is_empty() {
            return 0;
        }
        let column = bucket_of(point.x, self.bucket);
        let row = bucket_of(point.y, self.bucket);
        let mut best = 0;
        for bucket_row in row.saturating_sub(1)..=row.saturating_add(1) {
            let first = bucket_key(owner, network, column.saturating_sub(1), bucket_row);
            let last = bucket_key(owner, network, column.saturating_add(1), bucket_row);
            let start = self.fields.partition_point(|field| field.key < first);
            let end = self.fields.partition_point(|field| field.key <= last);
            for field in self.fields.get(start..end).unwrap_or_default() {
                if field.level > best
                    && field.reach.reaches(field.cliff, cliff)
                    && field.centre.distance_sq(point) <= field.radius_sq
                {
                    best = field.level;
                }
            }
        }
        best
    }

    /// Places `spec` of a structure of `owner` at `centre` on cliff level `cliff` into `out`.
    fn place(
        out: &mut Vec<PlacedField>,
        bucket: SimScalar,
        (source, owner): (EntityId, PlayerId),
        (centre, cliff): (SimVec2, u8),
        spec: &PowerSourceSpec,
    ) {
        out.push(PlacedField {
            key: bucket_key(
                owner,
                spec.network,
                bucket_of(centre.x, bucket),
                bucket_of(centre.y, bucket),
            ),
            level: spec.level,
            radius_sq: spec.radius.saturating_mul(spec.radius),
            centre,
            cliff,
            reach: spec.reach,
            source,
            network: spec.network,
            radius: spec.radius,
        });
    }

    /// Every active field of `owner`, in key order (network, then bucket row and column).
    fn fields_of(&self, owner: PlayerId) -> &[PlacedField] {
        let first = u64::from(owner.0) << 48;
        let last = first | ((1_u64 << 48) - 1);
        let start = self.fields.partition_point(|field| field.key < first);
        let end = self.fields.partition_point(|field| field.key <= last);
        self.fields.get(start..end).unwrap_or_default()
    }

    /// Rebuilds every field and user from `entities` (the whole tick's work, see the module).
    fn rebuild(
        &mut self,
        entities: &BTreeMap<EntityId, Entity>,
        catalog: &UnitCatalog,
        map: &SimMap,
    ) {
        self.fields.clear();
        self.conditional.clear();
        self.promoted.clear();
        self.users.clear();
        let mut largest = SimScalar::ONE;
        for entity in entities.values() {
            let Ok(arch) = catalog.get(entity.unit_type_id) else {
                continue;
            };
            for spec in &arch.capabilities.power_sources {
                if base_active(entity, spec) {
                    largest = largest.max(spec.radius);
                }
            }
        }
        self.bucket = largest.saturating_ceil();
        for entity in entities.values() {
            let Ok(arch) = catalog.get(entity.unit_type_id) else {
                continue;
            };
            let Some(cliff) = cliff_at(map, entity.position) else {
                continue;
            };
            for spec in &arch.capabilities.power_sources {
                if !base_active(entity, spec) {
                    continue;
                }
                if spec.requires.is_some() {
                    self.conditional.push(ConditionalField {
                        source: entity.id,
                        owner: entity.owner,
                        centre: entity.position,
                        cliff,
                        spec: *spec,
                    });
                } else {
                    Self::place(
                        &mut self.fields,
                        self.bucket,
                        (entity.id, entity.owner),
                        (entity.position, cliff),
                        spec,
                    );
                }
            }
        }
        self.fields.sort_unstable_by_key(|field| field.key);
        for index in 0..self.conditional.len() {
            let Some(&field) = self.conditional.get(index) else {
                continue;
            };
            let Some(requirement) = field.spec.requires else {
                continue;
            };
            if self.level(field.owner, requirement.network, field.centre, field.cliff)
                >= requirement.level
            {
                Self::place(
                    &mut self.promoted,
                    self.bucket,
                    (field.source, field.owner),
                    (field.centre, field.cliff),
                    &field.spec,
                );
            }
        }
        if !self.promoted.is_empty() {
            self.fields.append(&mut self.promoted);
            self.fields.sort_unstable_by_key(|field| field.key);
        }
        for entity in entities.values() {
            let Some(user) = catalog
                .get(entity.unit_type_id)
                .ok()
                .and_then(|arch| arch.capabilities.power_user)
            else {
                continue;
            };
            let level = cliff_at(map, entity.position).map_or(0, |cliff| {
                self.level(entity.owner, user.network, entity.position, cliff)
            });
            self.users.push(UserPower {
                id: entity.id,
                level,
                unpowered: entity.is_completed && level < user.min_level,
            });
        }
    }

    /// `owner`'s level on `network` at `point` of `map`: the highest level of the owner's active
    /// fields covering it, 0 when none does or the point is off the map (see
    /// [`SimWorld::power_level_at`]); for phases that hold the entity map mutably.
    pub(crate) fn level_at(
        &self,
        map: &SimMap,
        owner: PlayerId,
        network: PowerNetworkId,
        point: SimVec2,
    ) -> u8 {
        cliff_at(map, point).map_or(0, |cliff| self.level(owner, network, point, cliff))
    }

    /// Whether `id` is a completed power user below its `min_level` (see
    /// [`SimWorld::is_unpowered`]); for phases that hold the entity map mutably.
    pub(crate) fn is_unpowered(&self, id: EntityId) -> bool {
        self.user(id).is_some_and(|user| user.unpowered)
    }

    /// The derived power of user `id`, if it is a power user.
    fn user(&self, id: EntityId) -> Option<&UserPower> {
        self.users
            .binary_search_by_key(&id, |user| user.id)
            .ok()
            .and_then(|index| self.users.get(index))
    }
}

impl SimWorld {
    /// The power phase (plan D-12): derives every active field and every user's level from the
    /// state the previous tick left. Runs first in [`SimWorld::step_into`]; nothing it writes
    /// is hashed.
    pub(crate) fn update_power(&mut self) {
        self.power.rebuild(&self.entities, &self.catalog, &self.map);
    }

    /// Whether `id` is a completed power user standing below its `min_level` at the latest power
    /// phase: it then trains, researches, attacks, casts and detects nothing and is no threat.
    /// `false` for every other entity.
    #[must_use]
    pub fn is_unpowered(&self, id: EntityId) -> bool {
        self.power.is_unpowered(id)
    }

    /// The derived power of power user `id` at the latest power phase; `None` for an entity that
    /// is not a power user.
    #[must_use]
    pub fn user_power(&self, id: EntityId) -> Option<UserPower> {
        self.power.user(id).copied()
    }

    /// `owner`'s level on `network` at world point `point` at the latest power phase: the
    /// highest level of the owner's active fields covering it, 0 when none does or the point is
    /// off the map.
    #[must_use]
    pub fn power_level_at(&self, owner: PlayerId, network: PowerNetworkId, point: SimVec2) -> u8 {
        self.power.level_at(&self.map, owner, network, point)
    }

    /// Appends `owner`'s active power fields at the latest power phase to `out` as player-view
    /// records (plan WP8), sorted by source, network and level. Allocates only when `out` grows.
    pub(crate) fn record_power_fields(&self, owner: PlayerId, out: &mut Vec<PowerFieldView>) {
        let first = out.len();
        out.extend(
            self.power
                .fields_of(owner)
                .iter()
                .map(|field| PowerFieldView {
                    source: field.source,
                    network: field.network,
                    level: field.level,
                    centre: field.centre.to_f32_array(),
                    radius: field.radius.to_f32(),
                }),
        );
        if let Some(added) = out.get_mut(first..) {
            added.sort_unstable_by_key(|field| (field.source, field.network, field.level));
        }
    }

    /// Whether `user` may be placed by `owner` with its centre at `centre`: its `place_level`
    /// is met there (plan D-12, 5.0.14 `PlacementMinPowerLevel`).
    pub(crate) fn placement_powered(
        &self,
        owner: PlayerId,
        user: PowerUserSpec,
        centre: SimVec2,
    ) -> bool {
        self.power_level_at(owner, user.network, centre) >= user.place_level
    }

    /// Whether `candidate` (of archetype `candidate_arch`) is a threat to `chooser` of
    /// `chooser_arch` (see [`crate::is_threat_to`]); an unpowered structure never is (5.0.14
    /// `PowerUserQueue` `SuppressThreat`). A garrison carrier whose cargo fires this tick with a
    /// weapon that can target the chooser is one too, as an armed unit is (plan
    /// `2026-12-09-bunker-garrison` Amendment 1, A1.2; the list is rebuilt at the start of each
    /// tick's target acquisition, before every reader).
    #[must_use]
    pub fn threatens(
        &self,
        candidate_arch: &crate::UnitArchetype,
        candidate: &Entity,
        (chooser_arch, chooser): (&crate::UnitArchetype, &Entity),
    ) -> bool {
        let plane = chooser.locomotion(chooser_arch).mover_type;
        !self.is_unpowered(candidate.id)
            && (crate::is_threat_to(candidate_arch, candidate, chooser_arch, plane)
                || self.cargo_threatens(candidate.id, plane, chooser_arch.attributes))
    }
}

#[cfg(test)]
mod tests {
    use super::{bucket_key, bucket_of, PlacedField, PowerWorkspace};
    use sim_types::{CliffReach, EntityId, PlayerId, PowerNetworkId, SimScalar, SimVec2};

    fn field(owner: u8, network: u8, at: (i32, i32), radius: i32, level: u8) -> PlacedField {
        let centre = SimVec2::from_i32(at.0, at.1);
        let side = SimScalar::from_num(8);
        PlacedField {
            key: bucket_key(
                PlayerId(owner),
                PowerNetworkId(network),
                bucket_of(centre.x, side),
                bucket_of(centre.y, side),
            ),
            level,
            radius_sq: SimScalar::from_num(radius * radius),
            centre,
            cliff: 1,
            reach: CliffReach::NotHigher,
            source: EntityId(u32::from(owner) * 100 + u32::from(level)),
            network: PowerNetworkId(network),
            radius: SimScalar::from_num(radius),
        }
    }

    fn workspace(mut fields: Vec<PlacedField>) -> PowerWorkspace {
        fields.sort_unstable_by_key(|f| f.key);
        PowerWorkspace {
            fields,
            bucket: SimScalar::from_num(8),
            ..PowerWorkspace::default()
        }
    }

    #[test]
    fn keys_order_owner_then_network_then_row_then_column() {
        let a = bucket_key(PlayerId(0), PowerNetworkId(1), 5, 0);
        let b = bucket_key(PlayerId(0), PowerNetworkId(1), 0, 1);
        let c = bucket_key(PlayerId(0), PowerNetworkId(2), 0, 0);
        let d = bucket_key(PlayerId(1), PowerNetworkId(0), 0, 0);
        assert!(a < b && b < c && c < d);
        assert_eq!(
            bucket_of(SimScalar::from_num(15.9), SimScalar::from_num(8)),
            1
        );
        assert_eq!(
            bucket_of(SimScalar::from_num(-3), SimScalar::from_num(8)),
            0
        );
    }

    #[test]
    fn a_level_is_the_highest_covering_field_of_the_owner_and_network() {
        let power = workspace(vec![
            field(0, 0, (20, 20), 6, 1),
            field(0, 0, (30, 20), 6, 2),
            field(1, 0, (20, 20), 6, 3),
            field(0, 1, (20, 20), 6, 4),
        ]);
        let me = PlayerId(0);
        let net = PowerNetworkId(0);
        assert_eq!(power.level(me, net, SimVec2::from_i32(20, 20), 1), 1);
        // Covered by both of mine: the higher level, across a bucket boundary.
        assert_eq!(power.level(me, net, SimVec2::from_i32(25, 20), 1), 2);
        // Exactly on the radius: inside; one unit beyond: outside.
        assert_eq!(power.level(me, net, SimVec2::from_i32(14, 20), 1), 1);
        assert_eq!(power.level(me, net, SimVec2::from_i32(13, 20), 1), 0);
        // Higher ground than the fields' cliff level 1: unreached.
        assert_eq!(power.level(me, net, SimVec2::from_i32(20, 20), 2), 0);
        assert_eq!(
            power.level(PlayerId(2), net, SimVec2::from_i32(20, 20), 1),
            0
        );
    }

    /// Plan WP8: the player view lists exactly one owner's fields, every network of them.
    #[test]
    fn fields_of_an_owner_are_exactly_that_owners() {
        let power = workspace(vec![
            field(0, 0, (20, 20), 6, 1),
            field(1, 0, (20, 20), 6, 3),
            field(0, 1, (90, 90), 7, 2),
            field(2, 0, (5, 5), 6, 1),
        ]);
        let mine: Vec<(u8, u8)> = power
            .fields_of(PlayerId(0))
            .iter()
            .map(|field| (field.network.0, field.level))
            .collect();
        assert_eq!(mine, vec![(0, 1), (1, 2)]);
        assert_eq!(power.fields_of(PlayerId(1)).len(), 1);
        assert_eq!(power.fields_of(PlayerId(3)), []);
    }

    #[test]
    fn an_empty_workspace_has_no_power_anywhere() {
        let power = PowerWorkspace::default();
        assert_eq!(
            power.level(PlayerId(0), PowerNetworkId(0), SimVec2::from_i32(1, 1), 0),
            0
        );
        assert!(power.user(EntityId(1)).is_none());
    }
}
