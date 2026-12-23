//! One player's belief about where ground units can go (plan `2026-12-20-cleanroom-movement`
//! §2.2 "Fog belief", §4.2 hard part 3; design CR-§3.1).
//!
//! # Responsibility
//! [`BeliefPassability`] holds the three inputs of a player's belief grid: the static terrain
//! (fully known), the structures that player has seen, and the bodies on Hold Position, which
//! are routed around like temporary structures. It composes them into a [`WallMask`] and counts
//! a **belief version** that changes exactly when the composed mask can change, so the route
//! layer's field cache, keyed by version, is invalidated by a reveal and by nothing else.
//!
//! # How it fits
//! The clean-room route layer (`sim_core`, WP-C4) owns one per player and feeds it from the
//! simulation's existing knowledge (`update_known_structures`, which today fills
//! `known_blocked_cells`) and from Hold Position changes. Steering and the terrain clamp never
//! read it: they use the true walls ([`WallMask::from_map`]).
//!
//! # Invariants
//! - **Order independence (T-F3):** structures are kept by id and holders sorted by id, and the
//!   mask is composed terrain, then structures in id order, then holders in id order. Walls only
//!   ever add bits, so the mask (and every field built from it) is the same whatever order the
//!   reveals arrived in.
//! - The version increases by one on every call that changes the inputs and never otherwise.

use std::collections::BTreeMap;

use sim_types::{EntityId, SimScalar, SimVec2};

use super::lattice::WallMask;
use super::FieldError;
use crate::footprint::PlacedFootprint;

/// A body on Hold Position, stamped into the belief of every player that knows it as a disc
/// ([`WallMask::stamp_disc`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HolderStamp {
    /// The holding unit.
    pub id: EntityId,
    /// Its position, world units.
    pub centre: SimVec2,
    /// The radius to wall, world units: the body's collision radius (B-441). The mask walls the
    /// points strictly inside it, and [`super::WallDistanceField::build_with_holders`] measures
    /// the exact distance to the disc, so the believed gap between two holders is never wider
    /// than the gap their bodies leave. (The prototype stamped the radius less 0.04 into point
    /// distances, which let the route believe in gaps the bodies close.)
    pub radius: SimScalar,
}

/// One player's belief inputs and their version (module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BeliefPassability {
    terrain: WallMask,
    structures: BTreeMap<EntityId, PlacedFootprint>,
    holders: Vec<HolderStamp>,
    version: u64,
}

impl BeliefPassability {
    /// A belief that knows only `terrain` ([`WallMask::terrain`]), at version 0.
    #[must_use]
    pub const fn new(terrain: WallMask) -> Self {
        Self {
            terrain,
            structures: BTreeMap::new(),
            holders: Vec::new(),
            version: 0,
        }
    }

    /// Replaces the terrain walls (a mined-out resource node opens the ground it stood on).
    /// Returns whether the belief changed.
    pub fn set_terrain(&mut self, terrain: &WallMask) -> bool {
        if self.terrain == *terrain {
            return false;
        }
        self.terrain = terrain.clone();
        self.version += 1;
        true
    }

    /// The belief version: bumped by every change of the inputs.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Records that the player has seen structure `id` with shape `footprint`. Returns whether
    /// the belief changed (a new structure, or a known one with another shape).
    pub fn reveal_structure(&mut self, id: EntityId, footprint: PlacedFootprint) -> bool {
        if self.structures.get(&id) == Some(&footprint) {
            return false;
        }
        self.structures.insert(id, footprint);
        self.version += 1;
        true
    }

    /// Records that the player knows structure `id` is gone. Returns whether the belief changed.
    pub fn forget_structure(&mut self, id: EntityId) -> bool {
        if self.structures.remove(&id).is_none() {
            return false;
        }
        self.version += 1;
        true
    }

    /// The structures the player believes in, by id.
    pub fn structures(&self) -> impl Iterator<Item = (EntityId, &PlacedFootprint)> + '_ {
        self.structures
            .iter()
            .map(|(&id, footprint)| (id, footprint))
    }

    /// Replaces the set of bodies on Hold Position the player knows, its own and others'. The input order does not
    /// matter (they are sorted by id, then position and radius). Returns whether the belief
    /// changed.
    pub fn set_holders(&mut self, holders: impl IntoIterator<Item = HolderStamp>) -> bool {
        let mut sorted: Vec<HolderStamp> = holders.into_iter().collect();
        sorted.sort_unstable_by_key(|h| (h.id, h.centre.x.raw(), h.centre.y.raw(), h.radius.raw()));
        sorted.dedup();
        if sorted == self.holders {
            return false;
        }
        self.holders = sorted;
        self.version += 1;
        true
    }

    /// The holders, sorted by id.
    #[must_use]
    pub fn holders(&self) -> &[HolderStamp] {
        &self.holders
    }

    /// Composes the belief into `out`: terrain, then structures in id order, then holders.
    ///
    /// # Errors
    /// [`FieldError::LatticeMismatch`] when `out` covers another lattice.
    pub fn compose_into(&self, out: &mut WallMask) -> Result<(), FieldError> {
        out.copy_from(&self.terrain)?;
        self.stamp_onto(out);
        Ok(())
    }

    /// The composed belief as a new mask ([`Self::compose_into`]).
    #[must_use]
    pub fn wall_mask(&self) -> WallMask {
        let mut out = self.terrain.clone();
        self.stamp_onto(&mut out);
        out
    }

    /// Stamps the structures in id order, then the holders in id order.
    fn stamp_onto(&self, out: &mut WallMask) {
        for footprint in self.structures.values() {
            out.stamp_footprint(footprint);
        }
        for holder in &self.holders {
            out.stamp_disc(holder.centre, holder.radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::lattice::FineLattice;
    use crate::footprint::StructureFootprint;

    fn terrain() -> Result<WallMask, FieldError> {
        Ok(WallMask::open(FineLattice::with_points(41, 41)?))
    }

    fn holder(id: u32, x: i32, y: i32) -> HolderStamp {
        HolderStamp {
            id: EntityId(id),
            centre: SimVec2::from_i32(x, y),
            radius: SimScalar::HALF,
        }
    }

    #[test]
    fn the_version_moves_only_when_the_inputs_change() -> Result<(), FieldError> {
        let mut belief = BeliefPassability::new(terrain()?);
        let shape = PlacedFootprint::new((2, 2), StructureFootprint::square(2, 2));
        assert!(belief.reveal_structure(EntityId(7), shape));
        assert_eq!(belief.version(), 1);
        assert!(!belief.reveal_structure(EntityId(7), shape));
        assert_eq!(belief.version(), 1);
        assert!(belief.set_holders([holder(3, 5, 5)]));
        assert!(!belief.set_holders([holder(3, 5, 5)]));
        assert_eq!(belief.version(), 2);
        assert!(belief.forget_structure(EntityId(7)));
        assert!(!belief.forget_structure(EntityId(7)));
        assert_eq!(belief.version(), 3);
        assert!(belief.set_holders([]));
        assert_eq!(belief.version(), 4);
        Ok(())
    }

    #[test]
    fn composition_adds_structures_and_holders_to_terrain() -> Result<(), FieldError> {
        let mut belief = BeliefPassability::new(terrain()?);
        let empty = belief.wall_mask().wall_count();
        belief.reveal_structure(
            EntityId(1),
            PlacedFootprint::new((1, 1), StructureFootprint::square(1, 1)),
        );
        // A full 1x1 box marks its 25 points.
        assert_eq!(belief.wall_mask().wall_count(), empty + 25);
        belief.set_holders([holder(2, 7, 7)]);
        let composed = belief.wall_mask();
        let lattice = composed.lattice();
        assert!(composed.is_wall(lattice.nearest_point(SimVec2::from_i32(7, 7))));
        let mut out = terrain()?;
        assert_eq!(belief.compose_into(&mut out), Ok(()));
        assert_eq!(out, composed);
        Ok(())
    }
}
