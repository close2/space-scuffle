//! Validation of the stance motion researches (plan `2026-12-08-zerg-burrow` D-4).
//!
//! # Responsibility
//! An upgrade may change how a unit moves in one stance ([`UpgradeEffect::ModifyModeMotion`],
//! 5.0.14's Tunneling Claws on `RoachBurrowed`). This module refuses, with a typed
//! [`SimCoreError::CatalogInvalidValue`] naming the upgrade and the field, every such effect the
//! simulation could not apply:
//! - a target that names no archetype, or a mode the target does not have;
//! - a mode that authors no locomotion (the change has no stance motion to add to);
//! - a negative speed or acceleration delta;
//! - a class name the unit catalog does not author, or one it authors for the other plane;
//! - a second effect that sets the class of the same (archetype, mode);
//! - deltas whose sum over every such upgrade would carry the stance's speed, acceleration or
//!   deceleration past what [`SimScalar`] represents.
//!
//! # How it fits
//! [`UnitCatalog::validate_upgrade_references`] runs [`UnitCatalog::validate_mode_motions`]
//! after the other upgrade checks; the stance's motion (`SimWorld::stance_motion`) reads only
//! effects that passed it.
//!
//! # Invariants
//! On a loaded catalog every stance motion research adds non-negative, representable deltas to
//! a mode with a locomotion, and at most one of them names the stance's class, which is a class
//! of the stance's own plane.

use super::{UnitCatalog, UpgradeCatalog};
use crate::error::{SimCoreError, SimResult};
use crate::movement::MovementLayer;
use sim_types::{CollisionClass, SimScalar, UpgradeEffect};
use std::collections::BTreeMap;

/// The sums the stance motion researches of one (archetype, mode) reach, from its locomotion.
struct Reach<'a> {
    speed: SimScalar,
    acceleration: SimScalar,
    deceleration: SimScalar,
    /// The upgrade that sets the stance's class, if one does.
    class_set_by: Option<&'a str>,
}

impl UnitCatalog {
    /// Checks every [`UpgradeEffect::ModifyModeMotion`] of `upgrades` against this catalog, by
    /// the rules of the module documentation.
    ///
    /// # Errors
    /// [`SimCoreError::CatalogInvalidValue`] naming the first upgrade and field that break a
    /// rule, in upgrade-id then effect order.
    pub(super) fn validate_mode_motions(&self, upgrades: &UpgradeCatalog) -> SimResult<()> {
        let mut reach: BTreeMap<(&str, &str), Reach<'_>> = BTreeMap::new();
        for upgrade in upgrades.upgrades() {
            for effect in &upgrade.effects {
                let UpgradeEffect::ModifyModeMotion {
                    target_slug,
                    mode_name,
                    max_speed_delta,
                    acceleration_delta,
                    collision_class,
                } = effect
                else {
                    continue;
                };
                let invalid = |field: &str, reason| SimCoreError::CatalogInvalidValue {
                    definition: upgrade.slug.clone(),
                    field: format!("ModifyModeMotion.{field}"),
                    reason,
                };
                let target = self.get_by_slug(target_slug).ok_or_else(|| {
                    invalid(
                        "target_slug",
                        "must reference an archetype in the unit catalog",
                    )
                })?;
                let mode = target.get_mode(mode_name).ok_or_else(|| {
                    invalid("mode_name", "must name a mode the target archetype has")
                })?;
                let motion = mode.locomotion.as_ref().ok_or_else(|| {
                    invalid(
                        "mode_name",
                        "must name a mode that authors a locomotion: the change adds to it",
                    )
                })?;
                if *max_speed_delta < SimScalar::ZERO {
                    return Err(invalid("max_speed_delta", "must not be negative"));
                }
                if *acceleration_delta < SimScalar::ZERO {
                    return Err(invalid("acceleration_delta", "must not be negative"));
                }
                let entry = reach
                    .entry((target_slug.as_str(), mode_name.as_str()))
                    .or_insert(Reach {
                        speed: motion.max_speed,
                        acceleration: motion.acceleration,
                        deceleration: motion.deceleration,
                        class_set_by: None,
                    });
                if let Some(name) = collision_class {
                    let layer = MovementLayer::from_mover(motion.mover_type);
                    let class = self.collision_class_named(name).ok_or_else(|| {
                        invalid(
                            "collision_class",
                            "must name a collision class the unit catalog authors",
                        )
                    })?;
                    if self.class_layers(class).any(|other| other != layer) {
                        return Err(invalid(
                            "collision_class",
                            "must name a class of the stance's own plane",
                        ));
                    }
                    if entry.class_set_by.replace(&upgrade.slug).is_some() {
                        return Err(invalid(
                            "collision_class",
                            "at most one upgrade sets the class of a stance",
                        ));
                    }
                }
                let sums = (
                    entry.speed.checked_add(*max_speed_delta),
                    entry.acceleration.checked_add(*acceleration_delta),
                    entry.deceleration.checked_add(*acceleration_delta),
                );
                let (Some(speed), Some(acceleration), Some(deceleration)) = sums else {
                    return Err(invalid(
                        "max_speed_delta",
                        "the deltas must keep the stance's motion representable",
                    ));
                };
                entry.speed = speed;
                entry.acceleration = acceleration;
                entry.deceleration = deceleration;
            }
        }
        Ok(())
    }

    /// The movement layers of the stances of this catalog that author `class`: archetypes in
    /// their default stance and modes, each by the plane of its locomotion.
    fn class_layers(&self, class: CollisionClass) -> impl Iterator<Item = MovementLayer> + '_ {
        self.archetypes().flat_map(move |arch| {
            let default = (arch.collision_class == Some(class))
                .then(|| MovementLayer::from_mover(arch.default_locomotion().mover_type));
            let modes = arch
                .modes
                .iter()
                .filter(move |mode| mode.collision_class == Some(class))
                .map(move |mode| {
                    MovementLayer::from_mover(arch.locomotion_in(Some(mode)).mover_type)
                });
            default.into_iter().chain(modes)
        })
    }
}
