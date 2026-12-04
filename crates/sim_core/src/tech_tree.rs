//! # Tech Tree Prerequisite Validation
//!
//! Validates whether a player possesses required prerequisite structures
//! to construct buildings, train units, or research upgrades.
//!
//! ## Invariants Maintained
//! 1. 100% deterministic queries over active completed structures in [`SimWorld`].
//! 2. Zero hardcoded slugs in validation engine; all requirements query data catalogs.

use crate::error::{SimCoreError, SimResult};
use crate::world::SimWorld;
use sim_types::{PlayerId, UnitTypeId};
use std::collections::BTreeSet;

/// Authoritative validator for building placement, unit production, and upgrade research.
pub struct TechTreeValidator;

impl TechTreeValidator {
    /// Validates whether a player possesses all prerequisite structures to construct a building.
    ///
    /// # Errors
    /// Returns [`SimCoreError::InvalidUnitType`] if structure slug does not exist,
    /// or [`SimCoreError::MissingPrerequisiteStructure`] if a requirement is unfulfilled.
    pub fn can_construct_structure(
        world: &SimWorld,
        player_id: PlayerId,
        structure_slug: &str,
    ) -> SimResult<()> {
        let structure_arch = world
            .catalog
            .get_by_slug(structure_slug)
            .ok_or_else(|| SimCoreError::InvalidUnitType(structure_slug.to_string()))?;

        match Self::first_unmet(world, player_id, &structure_arch.requires_structures) {
            Some(required) => Err(SimCoreError::MissingPrerequisiteStructure {
                target: structure_slug.to_string(),
                required: required.clone(),
            }),
            None => Ok(()),
        }
    }

    /// Validates whether a player possesses prerequisites to research an upgrade.
    ///
    /// # Errors
    /// Returns [`SimCoreError::UnknownUpgrade`] if upgrade slug is unknown,
    /// [`SimCoreError::UpgradeAlreadyResearched`] if already complete,
    /// or [`SimCoreError::MissingPrerequisiteStructure`] if requirements are missing.
    pub fn can_research_upgrade(
        world: &SimWorld,
        player_id: PlayerId,
        upgrade_slug: &str,
    ) -> SimResult<()> {
        let upgrade = world
            .upgrade_catalog
            .get_by_slug(upgrade_slug)
            .ok_or_else(|| SimCoreError::UnknownUpgrade(upgrade_slug.to_string()))?;

        let player_state = SimWorld::upgrades_of(&world.player_upgrades, player_id);
        if player_state.completed_upgrade_slugs.contains(upgrade_slug) {
            return Err(SimCoreError::UpgradeAlreadyResearched(
                upgrade_slug.to_string(),
            ));
        }

        match Self::first_unmet(world, player_id, &upgrade.requires_structures) {
            Some(required) => Err(SimCoreError::MissingPrerequisiteStructure {
                target: upgrade_slug.to_string(),
                required: required.clone(),
            }),
            None => Ok(()),
        }
    }

    /// The first of `requirements` that no completed, unloaded entity of `player_id` meets. An
    /// entity meets a requirement of its own type and of every type that morphs into it
    /// ([`crate::UnitCatalog::meets_requirement`], 5.0.14 tech aliases); a slug the catalog
    /// does not know is unmet.
    fn first_unmet<'a>(
        world: &SimWorld,
        player_id: PlayerId,
        requirements: &'a [String],
    ) -> Option<&'a String> {
        let completed: BTreeSet<UnitTypeId> = world
            .entities
            .values()
            .filter(|e| e.owner == player_id && e.is_completed && !e.is_loaded_in_transport())
            .map(|e| e.unit_type_id)
            .collect();
        requirements.iter().find(|slug| {
            world.catalog.get_by_slug(slug).is_none_or(|required| {
                !completed.iter().any(|&owned| {
                    world
                        .catalog
                        .meets_requirement(owned, required.unit_type_id)
                })
            })
        })
    }
}
