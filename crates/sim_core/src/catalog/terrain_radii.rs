//! The terrain radii of the catalog's ground bodies, and what routing asks of them.
//!
//! # Responsibility
//! The clean-room route layer labels the map and keeps a graph once per distinct terrain radius,
//! and reads distances to walls up to a cap. [`UnitCatalog::ground_terrain_radii`] lists the radii
//! it needs; the load refuses a catalog with more of them than the layer has classes for
//! ([`MAX_RADIUS_CLASSES`]), or with one too large for the distance field, since in a match no
//! unit could be routed.
//!
//! # Invariants
//! - A validated catalog's radii always make a [`sim_map::fields::RadiusClasses`].

use super::spells::CatalogError;
use super::UnitCatalog;
use crate::error::SimResult;
use crate::movement::MovementLayer;
use sim_map::fields::{RadiusClass, FIELD_WALL_FADE, MAX_RADIUS_CLASSES, WALL_DISTANCE_CAP};
use sim_types::SimScalar;

impl UnitCatalog {
    /// Every terrain radius, world units, a moving ground body can have in any stance, in catalog
    /// order and with repeats.
    pub(crate) fn ground_terrain_radii(&self) -> Vec<SimScalar> {
        let mut radii = Vec::new();
        for arch in self.archetypes() {
            let stances = std::iter::once(arch.default_locomotion())
                .chain(arch.modes.iter().filter_map(|m| m.locomotion.as_ref()));
            for loco in stances {
                let ground = MovementLayer::from_mover(loco.mover_type) == MovementLayer::Ground;
                if ground && loco.max_speed > SimScalar::ZERO {
                    radii.push(loco.terrain_radius);
                }
            }
        }
        radii
    }

    /// Checks that the ground bodies' radii fit the route layer (module documentation).
    ///
    /// # Errors
    /// [`CatalogError::TerrainRadii`] with the number of distinct radii and the largest.
    pub(super) fn validate_terrain_radii(&self) -> SimResult<()> {
        let mut radii = self.ground_terrain_radii();
        radii.sort_unstable();
        radii.dedup();
        let largest = radii.last().copied().unwrap_or(SimScalar::ZERO);
        let fits = RadiusClass::from_terrain_radius(largest)
            .is_ok_and(|class| class.clearance() <= WALL_DISTANCE_CAP - FIELD_WALL_FADE);
        if radii.len() <= MAX_RADIUS_CLASSES && fits {
            return Ok(());
        }
        Err(CatalogError::TerrainRadii {
            distinct: radii.len(),
            largest,
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;

    /// Why the shipped catalog is refused once the terrain radius of each unit's default stance is
    /// what `radius` gives for its place in the catalog, 1/64 world units.
    fn refusal(radius: impl Fn(i64) -> i64) -> Option<(usize, SimScalar)> {
        let mut catalog = crate::test_support::shipped_catalogs().units;
        let kinds: Vec<_> = catalog.archetypes().map(|a| a.unit_type_id).collect();
        for (index, kind) in (0..).zip(kinds) {
            if let Ok(arch) = catalog.get_mut(kind) {
                arch.default_locomotion.terrain_radius = SimScalar::from_raw(radius(index) << 26);
            }
        }
        match catalog.validate_terrain_radii() {
            Err(SimCoreError::SpellCatalog(CatalogError::TerrainRadii { distinct, largest })) => {
                Some((distinct, largest))
            }
            _ => None,
        }
    }

    #[test]
    fn a_catalog_the_route_layer_cannot_serve_is_refused() {
        assert_eq!(refusal(|_| 24), None);
        assert!(refusal(|index| 16 + index).is_some_and(|(distinct, _)| distinct > 16));
        let four = SimScalar::from_i32(4);
        assert!(refusal(|_| 4 * 64).is_some_and(|(_, largest)| largest == four));
    }
}
