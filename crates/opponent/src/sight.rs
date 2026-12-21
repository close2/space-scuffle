//! Everything an opponent may look at.
//!
//! # Responsibility
//! [`Sight`] is the one door between the world and the brain: the viewer-scoped views of one
//! player, the rules and terrain every player knows, and the placement ghost's answer for a site.
//!
//! # How it fits
//! `Opponent::decide` receives a `&SimWorld`, opens a `Sight` on it and passes only that on (plan
//! `2026-12-21-scripted-opponent` D-2). No other module of this crate names `SimWorld`.
//!
//! # Invariants
//! - The world is private: a hidden enemy cannot be reached from any method.
//! - A node counts as standing until the viewer has seen it spent (`PlayerView::visible_nodes`);
//!   what it holds out of sight is never told. Places and kinds are public.

use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CellFlags, TerrainKind};
use sim_types::{
    ForceView, OwnUnitView, PlayerId, PlayerView, ResourceKind, ResourceNodeId, ShapeKind,
    SimScalar, SimVec2, UnitTypeId, VisibilityState,
};
use std::collections::BTreeSet;

/// The reused buffers behind a [`Sight`], and the nodes the player has seen spent.
#[derive(Debug, Default, Clone)]
pub(crate) struct SightBuffers {
    spent: BTreeSet<ResourceNodeId>,
    view: PlayerView,
    forces: ForceView,
}

/// What one player knows at one tick.
#[derive(Clone, Copy)]
pub(crate) struct Sight<'a> {
    world: &'a SimWorld,
    player: PlayerId,
    spent: &'a BTreeSet<ResourceNodeId>,
    /// The interface half: bank, queues, options and fog.
    pub view: &'a PlayerView,
    /// The battlefield half: own units and seen enemies.
    pub forces: &'a ForceView,
}

impl<'a> Sight<'a> {
    /// Looks at `world` as `player`, refilling `buffers`.
    pub fn open(world: &'a SimWorld, player: PlayerId, buffers: &'a mut SightBuffers) -> Self {
        world.write_player_view(player, &mut buffers.view);
        world.write_force_view(player, &mut buffers.forces);
        let seen = buffers.view.visible_nodes.iter();
        buffers
            .spent
            .extend(seen.filter(|node| node.remaining == 0).map(|node| node.id));
        Self {
            world,
            player,
            spent: &buffers.spent,
            view: &buffers.view,
            forces: &buffers.forces,
        }
    }

    /// The public rules: what every type is and can do.
    pub fn catalog(self) -> &'a UnitCatalog {
        &self.world.catalog
    }

    /// The archetype of `unit_type`, if the catalog holds it.
    pub fn archetype(self, unit_type: UnitTypeId) -> Option<&'a UnitArchetype> {
        self.catalog().get(unit_type).ok()
    }

    /// Slug of the upgrade with this catalog ID.
    pub fn upgrade_slug(self, upgrade: u32) -> Option<&'a str> {
        self.world
            .upgrade_catalog
            .get_by_id(upgrade)
            .map(|definition| definition.slug.as_str())
    }

    /// Every resource node of the map with its kind and centre, world units. Public knowledge;
    /// whether it still stands is not told.
    pub fn nodes(self) -> impl Iterator<Item = (ResourceNodeId, ResourceKind, SimVec2)> + 'a {
        (0_u32..)
            .zip(self.world.map.resources())
            .map(|(index, node)| (ResourceNodeId(index), node.kind, node.pos))
    }

    /// The nodes the player has not seen spent, with kind and centre.
    pub fn standing_nodes(
        self,
    ) -> impl Iterator<Item = (ResourceNodeId, ResourceKind, SimVec2)> + 'a {
        self.nodes()
            .filter(move |(id, _, _)| !self.spent.contains(id))
    }

    /// Whether the player has not seen `node` spent.
    pub fn stands(self, node: ResourceNodeId) -> bool {
        !self.spent.contains(&node)
    }

    /// Whether the placement ghost would let the player raise `structure` with its minimum corner
    /// at this cell.
    pub fn site_is_free(self, structure: UnitTypeId, corner: (u32, u32)) -> bool {
        self.world
            .preview_site(self.player, structure, corner.0, corner.1)
            .is_ok()
    }

    /// Whether this cell is ground a unit could stand on, by the terrain alone: structures and
    /// nodes are not judged, so the answer tells nothing about them.
    pub fn is_ground(self, cell: (u32, u32)) -> bool {
        self.world.map.cell(cell.0, cell.1).is_ok_and(|terrain| {
            terrain.terrain_kind != TerrainKind::Abyss
                && !terrain.flags.contains(CellFlags::UNPASSABLE_CLIFF)
        })
    }

    /// Whether a walker could step from `from` to a cell beside it, by the terrain alone; of a cell
    /// with itself, whether it is ground at all.
    pub fn is_joined(self, from: (u32, u32), to: (u32, u32)) -> bool {
        self.world.map.terrain_step_is_connected(from, to)
    }

    /// Whether two cells lie on the same cliff level.
    pub fn same_level(self, a: (u32, u32), b: (u32, u32)) -> bool {
        match (self.world.map.cell(a.0, a.1), self.world.map.cell(b.0, b.1)) {
            (Ok(a), Ok(b)) => a.cliff_level == b.cliff_level,
            _ => false,
        }
    }

    /// Whether the player sees this cell now.
    pub fn is_visible(self, cell: (u32, u32)) -> bool {
        let index = u64::from(cell.1) * u64::from(self.view.map_width) + u64::from(cell.0);
        usize::try_from(index)
            .ok()
            .and_then(|index| self.view.visibility.get(index))
            .is_some_and(|state| *state == VisibilityState::Visible)
    }

    /// Map size in cells.
    pub fn map_size(self) -> (u32, u32) {
        (self.view.map_width, self.view.map_height)
    }

    /// The player's own units with their archetypes.
    pub fn own(self) -> impl Iterator<Item = (&'a OwnUnitView, &'a UnitArchetype)> + 'a {
        self.forces
            .own
            .iter()
            .filter_map(move |unit| Some((unit, self.archetype(unit.unit_type)?)))
    }
}

/// The footprint of a structure in cells, or `None` for a unit.
pub(crate) fn footprint(archetype: &UnitArchetype) -> Option<(u32, u32)> {
    match archetype.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => Some((u32::from(footprint_w), u32::from(footprint_h))),
        ShapeKind::UnitSphere => None,
    }
}

/// The minimum corner, in cells, of a `size` footprint centred at `centre`; `None` off the map's
/// low edges.
pub(crate) fn corner_of(centre: SimVec2, size: (u32, u32)) -> Option<(u32, u32)> {
    let corner = |centre: SimScalar, cells: u32| {
        let low = centre - SimScalar::from_num(cells) / SimScalar::from_i32(2);
        (low >= SimScalar::ZERO).then(|| cell_index(low))
    };
    Some((corner(centre.x, size.0)?, corner(centre.y, size.1)?))
}

/// The centre, world units, of a `size` footprint with its minimum corner at `corner`.
pub(crate) fn centre_of(corner: (u32, u32), size: (u32, u32)) -> SimVec2 {
    let centre = |low: u32, cells: u32| {
        SimScalar::from_num(low) + SimScalar::from_num(cells) / SimScalar::from_i32(2)
    };
    SimVec2::new(centre(corner.0, size.0), centre(corner.1, size.1))
}

/// The cell a point lies in; points off the low edges count as the edge cells.
pub(crate) fn cell_of(point: SimVec2) -> (u32, u32) {
    (cell_index(point.x), cell_index(point.y))
}

fn cell_index(coordinate: SimScalar) -> u32 {
    coordinate.max(SimScalar::ZERO).saturating_to_u32()
}
