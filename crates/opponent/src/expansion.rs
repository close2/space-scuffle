//! Further bases: which resource field to take next, and what becomes of one that is lost.
//!
//! # Responsibility
//! [`Expansion`] knows the fields the player holds, names the best free one for a goal with
//! `new_base`, and finds the hall's site there. A field that was lost is left alone for the
//! script's `retake_ticks`, and for good after its `attempts`.
//!
//! # How it fits
//! `building` asks here when a goal wants a base instead of a structure at home. Workers, gas and
//! defence follow by themselves, since they look at every hall and every structure.
//!
//! # Invariants
//! - A field is free as far as the player knows: neither an enemy's start nor near an enemy
//!   structure seen or remembered. A hidden enemy base there is found out by the builder.
//! - A builder that dies on the way counts as a loss, one that merely gave up does not.

use crate::building::Building;
use crate::ground::{Field, Ground};
use crate::script::{is_fighter, Goal, Strategy, Subject};
use crate::sight::{cell_of, centre_of, footprint, Sight};
use crate::turn::Turn;
use sim_types::{EntityId, SimScalar, SimVec2, UnitOrder, UnitTypeId};
use std::collections::{BTreeMap, BTreeSet};

/// Farthest cell from a field's centre, along either axis, a hall for it is looked for at.
const HALL_SEARCH_CELLS: u32 = 13;

/// How near a field's centre an enemy structure or fighter keeps the opponent from it, world units.
const HOSTILE: SimScalar = SimScalar::from_i32(16);

/// What holds a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// A hall, finished or not.
    Hall,
    /// A builder on its way to raise one.
    Builder(EntityId),
}

/// What the opponent remembers of its bases.
#[derive(Debug, Clone, Default)]
pub(crate) struct Expansion {
    /// The fields held at the last decision, by index.
    held: BTreeMap<usize, Holder>,
    /// Losses of each field, and the tick from which it may be taken again.
    lost: BTreeMap<usize, (u32, u32)>,
}

impl Expansion {
    /// Notes which fields are held now and which were lost since the last decision.
    pub fn review(&mut self, turn: &Turn<'_, '_>, ground: &Ground, strategy: &Strategy) {
        let now = turn.sight.view.tick.0;
        let mut held = BTreeMap::new();
        for (unit, _) in turn.sight.own() {
            if let Some((field, holder)) = holding(turn.sight, ground, unit.entity) {
                // A hall outranks a builder on its way to raise another beside it.
                if holder == Holder::Hall || !held.contains_key(&field) {
                    held.insert(field, holder);
                }
            }
        }
        for (field, holder) in &self.held {
            let gone = match holder {
                Holder::Hall => true,
                Holder::Builder(builder) => turn.sight.forces.own_unit(*builder).is_none(),
            };
            if gone && !held.contains_key(field) {
                let (times, until) = self.lost.entry(*field).or_default();
                *times += 1;
                *until = now.saturating_add(strategy.expansion.retake_ticks);
            }
        }
        self.held = held;
    }

    /// How many fields are held that still have minerals, as far as the player has seen.
    pub fn bases(&self, sight: Sight<'_>, ground: &Ground) -> u32 {
        let live = |field: &usize| ground.fields().get(*field).is_some_and(|f| lasts(sight, f));
        u32::try_from(self.held.keys().filter(|field| live(field)).count()).unwrap_or(u32::MAX)
    }

    /// Counts `field` as held from this decision on, by `builder` on its way.
    pub fn promise(&mut self, field: usize, builder: EntityId) {
        self.held.entry(field).or_insert(Holder::Builder(builder));
    }

    /// Leaves `field` alone for the script's `retake_ticks`, for it has no site now.
    pub fn shelve(&mut self, turn: &Turn<'_, '_>, strategy: &Strategy, field: usize) {
        let until = &mut self.lost.entry(field).or_default().1;
        let now = turn.sight.view.tick.0;
        *until = now.saturating_add(strategy.expansion.retake_ticks);
    }

    /// The fields worth taking, best first: near the own base and far from the nearest enemy
    /// start. `starts` are the other players' start locations, world units.
    pub fn free_fields(
        &self,
        turn: &Turn<'_, '_>,
        ground: &Ground,
        strategy: &Strategy,
        base: SimVec2,
        starts: &[SimVec2],
    ) -> Vec<usize> {
        let now = turn.sight.view.tick.0;
        let foreign: BTreeSet<usize> = starts
            .iter()
            .filter_map(|start| ground.field_at(*start))
            .collect();
        let hostile = hostile_places(turn.sight);
        let open = |index: usize, field: &Field| {
            let (times, until) = self.lost.get(&index).copied().unwrap_or_default();
            !self.held.contains_key(&index)
                && !foreign.contains(&index)
                && times < strategy.expansion.attempts
                && until <= now
                && lasts(turn.sight, field)
                && ground.reaches(base, field.centre)
                && !hostile
                    .iter()
                    .any(|enemy| enemy.distance(field.centre) <= HOSTILE)
        };
        let worth = |field: &Field| {
            let enemy = starts.iter().map(|start| start.distance(field.centre));
            let far = enemy.min().unwrap_or(SimScalar::ZERO);
            field.centre.distance(base) * SimScalar::from_i32(2) - far
        };
        let mut free: Vec<_> = (0..)
            .zip(ground.fields())
            .filter(|(index, field)| open(*index, field))
            .map(|(index, field)| (worth(field), index))
            .collect();
        free.sort_unstable();
        free.into_iter().map(|(_, index)| index).collect()
    }
}

/// The field `entity` holds, as a hall or as a builder on its way to raise one.
fn holding(sight: Sight<'_>, ground: &Ground, entity: EntityId) -> Option<(usize, Holder)> {
    let unit = sight.forces.own_unit(entity)?;
    let archetype = sight.archetype(unit.unit_type)?;
    if archetype.capabilities.is_resource_dropoff {
        return Some((ground.field_at(unit.position)?, Holder::Hall));
    }
    let Some(UnitOrder::Build {
        structure_type,
        cell_x,
        cell_y,
    }) = unit.order
    else {
        return None;
    };
    let hall = sight.archetype(structure_type)?;
    let place = centre_of((cell_x, cell_y), footprint(hall)?);
    hall.capabilities
        .is_resource_dropoff
        .then(|| ground.field_at(place))
        .flatten()
        .map(|field| (field, Holder::Builder(entity)))
}

/// Whether some mineral node of `field` was not seen spent.
fn lasts(sight: Sight<'_>, field: &Field) -> bool {
    field.minerals.iter().any(|(node, _)| sight.stands(*node))
}

/// Where enemy structures are known and enemy fighters are seen.
fn hostile_places(sight: Sight<'_>) -> Vec<SimVec2> {
    sight
        .forces
        .others
        .iter()
        .chain(&sight.forces.remembered)
        .filter(|unit| {
            sight
                .archetype(unit.unit_type)
                .is_some_and(|kind| footprint(kind).is_some() || is_fighter(kind))
        })
        .map(|unit| unit.position)
        .collect()
}

/// The accepted site for the hall `structure` that is nearest all of `field`'s nodes together.
pub(crate) fn hall_site(
    turn: &Turn<'_, '_>,
    building: &Building,
    field: &Field,
    structure: UnitTypeId,
    size: (u32, u32),
) -> Option<(u32, u32)> {
    let (width, height) = turn.sight.map_size();
    let (x, y) = cell_of(field.centre);
    let span = |middle: u32, limit: u32| {
        middle.saturating_sub(HALL_SEARCH_CELLS)
            ..middle.saturating_add(HALL_SEARCH_CELLS).min(limit)
    };
    let nodes = || field.minerals.iter().chain(&field.gas);
    let mut sites: Vec<_> = span(y, height)
        .flat_map(|y| span(x, width).map(move |x| (x, y)))
        .map(|corner| {
            let centre = centre_of(corner, size);
            let way = nodes().map(|(_, node)| node.distance(centre));
            let sum = way.fold(SimScalar::ZERO, SimScalar::saturating_add);
            (sum, corner)
        })
        .collect();
    sites.sort_unstable();
    sites.into_iter().map(|(_, corner)| corner).find(|&corner| {
        building.is_open((structure, corner)) && turn.sight.site_is_free(structure, corner)
    })
}

/// How much of `goal` the player has or has on the way: bases for a goal with `new_base`, else
/// entities.
pub(crate) fn progress(
    turn: &Turn<'_, '_>,
    ground: &Ground,
    expansion: &Expansion,
    goal: &Goal,
) -> u32 {
    match goal.subject {
        Subject::Type(_) if goal.new_base => expansion.bases(turn.sight, ground),
        _ => turn.count(&goal.counts),
    }
}
