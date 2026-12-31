//! What the map itself tells every player: which ground hangs together, and where resources lie.
//!
//! # Responsibility
//! [`Ground`] answers whether a walker at one place can come near another, and groups the
//! resource nodes into [`Field`]s, each of which one base can mine.
//!
//! # How it fits
//! Read once, at an opponent's first decision, from terrain and node places, which are public. The
//! expansion chooses among the fields; the army asks whether a target can be walked to. The client
//! opens a match on the field [`field_beside`] a player's hall.
//!
//! # Invariants
//! - Structures and standing nodes are not judged, so no answer tells anything about them.
//! - Regions and fields are numbered in map order, so equal maps give equal numbers.

use crate::economy::BASE_RADIUS;
use crate::sight::{cell_of, Sight};
use sim_map::GameMap;
use sim_types::{ResourceKind, ResourceNodeId, SimScalar, SimVec2};
use std::collections::BTreeSet;

/// The widest gap between neighbouring mineral nodes of one field, world units.
const FIELD_GAP: SimScalar = SimScalar::from_i32(6);

/// How near a walker must be able to come to a place, in cells, to do anything there: a footprint's
/// half and a short weapon's range.
const REACH_CELLS: u32 = 5;

/// A group of mineral nodes and the gas nodes beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The mean place of the mineral nodes, world units.
    pub centre: SimVec2,
    /// The mineral nodes with their places.
    pub minerals: Vec<(ResourceNodeId, SimVec2)>,
    /// The gas nodes nearer this field than any other, with their places.
    pub gas: Vec<(ResourceNodeId, SimVec2)>,
}

/// The map's ground and fields.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ground {
    /// Cells per row; 0 before the first look.
    columns: u32,
    /// Row-major: the region a cell belongs to, from 1; 0 is no ground.
    regions: Vec<u32>,
    fields: Vec<Field>,
}

impl Ground {
    /// Reads the map, the first time only.
    pub fn survey(&mut self, sight: Sight<'_>) {
        if self.columns > 0 {
            return;
        }
        let (width, height) = sight.map_size();
        self.columns = width;
        self.regions = regions(width, height, |from, to| sight.is_joined(from, to));
        self.fields = fields(sight.nodes());
    }

    /// Every resource field of the map.
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// The field a hall at `place` mines: the one whose nearest mineral node is nearest, within a
    /// base's radius.
    pub fn field_at(&self, place: SimVec2) -> Option<usize> {
        nearest_field(&self.fields, place)
    }

    /// Whether a walker at `from` can come within [`REACH_CELLS`] of `place`, by terrain alone.
    pub fn reaches(&self, from: SimVec2, place: SimVec2) -> bool {
        let own = self.regions_near(from, 1);
        self.regions_near(place, REACH_CELLS)
            .iter()
            .any(|region| own.contains(region))
    }

    /// The regions with a cell at most `reach` cells from `place` along both axes.
    fn regions_near(&self, place: SimVec2, reach: u32) -> BTreeSet<u32> {
        let (x, y) = cell_of(place);
        (y.saturating_sub(reach)..=y.saturating_add(reach))
            .flat_map(|y| (x.saturating_sub(reach)..=x.saturating_add(reach)).map(move |x| (x, y)))
            .filter_map(|(x, y)| self.region((x, y)))
            .collect()
    }

    fn region(&self, (x, y): (u32, u32)) -> Option<u32> {
        let index = index_of((x, y), self.columns)?;
        self.regions
            .get(index)
            .copied()
            .filter(|region| *region > 0)
    }
}

/// The index of the field of `fields` whose nearest mineral node is nearest to `place`, within a
/// base's radius.
fn nearest_field(fields: &[Field], place: SimVec2) -> Option<usize> {
    let distance = |field: &Field| {
        let nodes = field.minerals.iter();
        nodes.map(|(_, node)| node.distance(place)).min()
    };
    fields
        .iter()
        .enumerate()
        .filter_map(|(index, field)| Some((distance(field)?, index)))
        .filter(|(distance, _)| *distance <= BASE_RADIUS)
        .min()
        .map(|(_, index)| index)
}

/// The resource field of `map` that a hall at `place` (world units) mines, `None` where no
/// mineral node is within a base's radius.
#[must_use]
pub fn field_beside(map: &GameMap, place: SimVec2) -> Option<Field> {
    let mut fields = fields(nodes(map));
    let index = nearest_field(&fields, place)?;
    Some(fields.swap_remove(index))
}

/// Every resource node of `map` with its kind and centre, world units.
pub(crate) fn nodes(
    map: &GameMap,
) -> impl Iterator<Item = (ResourceNodeId, ResourceKind, SimVec2)> + '_ {
    (0_u32..)
        .zip(map.resources())
        .map(|(index, node)| (ResourceNodeId(index), node.kind, node.pos))
}

/// The row-major index of a cell, `None` beside the map. A cell above it has an index past the
/// end.
fn index_of((x, y): (u32, u32), columns: u32) -> Option<usize> {
    (x < columns)
        .then(|| u64::from(y) * u64::from(columns) + u64::from(x))
        .and_then(|index| usize::try_from(index).ok())
}

/// Numbers the cells of each connected piece of ground from 1. `joined` says whether a walker can
/// step between two cells that share an edge, and of a cell with itself whether it is ground.
fn regions(width: u32, height: u32, joined: impl Fn((u32, u32), (u32, u32)) -> bool) -> Vec<u32> {
    let cells = usize::try_from(u64::from(width) * u64::from(height)).unwrap_or(0);
    let mut regions = vec![0; cells];
    let mut last = 0;
    let mut open = Vec::new();
    for start in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        let is_new = |regions: &[u32], cell| {
            index_of(cell, width).is_some_and(|index| regions.get(index) == Some(&0))
        };
        if !is_new(&regions, start) || !joined(start, start) {
            continue;
        }
        last += 1;
        open.push(start);
        while let Some((x, y)) = open.pop() {
            let Some(region) = index_of((x, y), width).and_then(|index| regions.get_mut(index))
            else {
                continue;
            };
            *region = last;
            let beside = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for next in beside {
                if is_new(&regions, next) && joined((x, y), next) {
                    open.push(next);
                }
            }
        }
    }
    regions
}

/// Groups mineral nodes that lie within [`FIELD_GAP`] of one another, and gives each gas node to
/// the field with the nearest mineral node, if one is within a base's radius.
fn fields(nodes: impl Iterator<Item = (ResourceNodeId, ResourceKind, SimVec2)>) -> Vec<Field> {
    let (mut minerals, gas): (Vec<_>, Vec<_>) =
        nodes.partition(|(_, kind, _)| *kind == ResourceKind::Mineral);
    let mut fields = Vec::new();
    while !minerals.is_empty() {
        let (first, _, place) = minerals.remove(0);
        let mut group = vec![(first, place)];
        let mut next = 0;
        while let Some(&(_, from)) = group.get(next) {
            minerals.retain(|&(id, _, place)| {
                let near = place.distance(from) <= FIELD_GAP;
                if near {
                    group.push((id, place));
                }
                !near
            });
            next += 1;
        }
        let sum = group
            .iter()
            .fold(SimVec2::default(), |sum, (_, place)| sum + *place);
        fields.push(Field {
            centre: sum / i32::try_from(group.len()).unwrap_or(i32::MAX),
            minerals: group,
            gas: Vec::new(),
        });
    }
    for (id, _, place) in gas {
        let nearest = fields
            .iter_mut()
            .filter_map(|field| {
                let nodes = field.minerals.iter();
                let distance = nodes.map(|(_, node)| node.distance(place)).min()?;
                (distance <= BASE_RADIUS).then_some((distance, field))
            })
            .min_by_key(|(distance, _)| *distance);
        if let Some((_, field)) = nearest {
            field.gas.push((id, place));
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_split_by_a_wall_is_two_regions_and_the_wall_is_none() {
        // Column 2 of 5 by 3 is a wall.
        let regions = regions(5, 3, |from, to| from.0 != 2 && to.0 != 2);
        assert_eq!(regions, [1, 1, 0, 2, 2, 1, 1, 0, 2, 2, 1, 1, 0, 2, 2]);
    }

    #[test]
    fn a_place_across_a_wide_gap_is_out_of_reach_and_its_edge_is_not() {
        // Columns 4 to 13 of 24 by 2 are a gulf.
        let ground = Ground {
            columns: 24,
            regions: regions(24, 2, |from, to| {
                !(4..14).contains(&from.0) && !(4..14).contains(&to.0)
            }),
            fields: Vec::new(),
        };
        let from = SimVec2::from_i32(1, 1);
        assert!(ground.reaches(from, SimVec2::from_i32(3, 0)));
        assert!(
            ground.reaches(from, SimVec2::from_i32(8, 0)),
            "from the edge"
        );
        assert!(!ground.reaches(from, SimVec2::from_i32(20, 0)));
    }

    #[test]
    fn minerals_are_grouped_by_gaps_and_gas_joins_the_nearest_group() {
        let node = |id, kind, x| (ResourceNodeId(id), kind, SimVec2::from_i32(x, 0));
        let found = fields(
            [
                node(0, ResourceKind::Mineral, 0),
                node(1, ResourceKind::Gas, 24),
                node(2, ResourceKind::Mineral, 30),
                node(3, ResourceKind::Mineral, 5),
                node(4, ResourceKind::Mineral, 10),
                node(5, ResourceKind::Gas, 90),
            ]
            .into_iter(),
        );
        let ids = |nodes: &[(ResourceNodeId, SimVec2)]| -> Vec<u32> {
            nodes.iter().map(|(id, _)| id.0).collect()
        };
        assert_eq!(found.len(), 2);
        assert_eq!(ids(&found[0].minerals), [0, 3, 4]);
        assert_eq!(found[0].centre, SimVec2::from_i32(5, 0));
        assert_eq!(ids(&found[0].gas), [0_u32; 0]);
        assert_eq!(ids(&found[1].minerals), [2]);
        assert_eq!(ids(&found[1].gas), [1], "90 is too far from any");
    }
}
