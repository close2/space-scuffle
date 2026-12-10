//! Cliff traversal validation and terrain classes (plan `2026-12-10-cliff-walkers-and-jumpers`
//! D-1, D-3 and Amendment 1 C-1, C-5).
//!
//! # Responsibility
//! A cliff walker or cliff jumper carries a [`CliffTraversalSpec`]
//! ([`sim_types::ArchetypeCapabilities::cliff_traversal`]). This module refuses, with a typed
//! [`CatalogError::InvalidCliffTraversal`] naming the row, every spec the simulation cannot run:
//! - a default stance that is a `CliffWalker` or `CliffJumper` without a spec, or a spec on any
//!   other default stance (5.0.14's `PathMode Scaler` and `Jumper` belong to those movers);
//! - a jump on a `CliffWalker`, or a `CliffJumper` without one (C6: the jump behaviour's
//!   `Mover CliffJumper`);
//! - a step outside [`sim_types::cliff::MIN_LEVEL_STEP`]`..=`[`sim_types::cliff::MAX_LEVEL_STEP`];
//! - a jump whose initiate ranges, span or flight speed are not positive, whose span does not
//!   cover both initiate ranges, whose land adjustments or apex clearance are negative, or whose
//!   pre-launch or post-land pause is shorter than one tick;
//! - a mode whose locomotion is a cliff mover: the spec belongs to the default stance, so a
//!   stance switch into a cliff mover would have no traversal to read.
//!
//! It also derives the catalog's terrain classes, [`UnitCatalog::terrain_classes`], which the
//! world hands to `sim_map::Pathfinder::with_classes` so one navigation mesh exists per class.
//!
//! # How it fits
//! [`UnitCatalog::validate_production_references`] runs [`UnitCatalog::validate_cliff_traversal`]
//! over the complete catalog, derived rows included, beside the other capability checks.
//! Movement reads only validated specs, and never a unit identity or a `MoverType`, for terrain.
//!
//! # Invariants
//! On a loaded catalog a unit has a spec exactly when its default stance is a cliff mover, and
//! every spec satisfies the rules above, so readers may rely on a positive flight speed and on
//! `1 ≤ max_level_step ≤ 3`.

use super::spells::CatalogError;
use super::{UnitArchetype, UnitCatalog};
use crate::error::SimResult;
use sim_map::TerrainClass;
use sim_types::cliff::{MAX_LEVEL_STEP, MIN_LEVEL_STEP};
use sim_types::{CliffJumpSpec, CliffTraversalSpec, MoverType, SimScalar};
use thiserror::Error;

/// The rule an archetype's cliff traversal breaks (plan `2026-12-10-cliff-walkers-and-jumpers`
/// D-1), carried by [`CatalogError::InvalidCliffTraversal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CliffTraversalRefusal {
    /// The default stance is a `CliffWalker` or `CliffJumper` and no spec is authored.
    #[error("a CliffWalker or CliffJumper needs capabilities.cliff_traversal")]
    MissingSpec,
    /// A spec is authored on a default stance that is neither `CliffWalker` nor `CliffJumper`.
    #[error("cliff_traversal belongs only to a CliffWalker or CliffJumper")]
    NotACliffMover,
    /// A `CliffWalker` authors a jump.
    #[error("a CliffWalker steps across cliffs and authors no jump")]
    JumpOnWalker,
    /// A `CliffJumper` authors no jump.
    #[error("a CliffJumper needs cliff_traversal.jump")]
    MissingJump,
    /// `max_level_step` lies outside 1 to 3.
    #[error("max_level_step must be at least 1 and at most 3")]
    StepOutOfRange,
    /// An initiate range is zero or negative.
    #[error("initiate_range_up and initiate_range_down must be positive")]
    NonPositiveInitiateRange,
    /// `max_span` is below the sum of the initiate ranges.
    #[error("max_span must be at least initiate_range_up + initiate_range_down")]
    SpanTooShort,
    /// `flight_speed` is zero or negative.
    #[error("flight_speed must be positive")]
    NonPositiveFlightSpeed,
    /// A land adjustment or the apex clearance is negative.
    #[error("land_adjustment_up, land_adjustment_down and apex_clearance must not be negative")]
    NegativeDistance,
    /// `pre_launch_ticks` or `post_land_ticks` is zero.
    #[error("pre_launch_ticks and post_land_ticks must be at least 1")]
    PauseTooShort,
    /// A mode's locomotion is a `CliffWalker` or `CliffJumper`.
    #[error("a mode's locomotion may not be a CliffWalker or CliffJumper")]
    CliffMoverMode,
}

impl UnitCatalog {
    /// Checks every archetype's cliff traversal (see the module docs).
    ///
    /// # Errors
    /// [`CatalogError::InvalidCliffTraversal`] naming the first row, in catalog order, that
    /// breaks a rule.
    pub(super) fn validate_cliff_traversal(&self) -> SimResult<()> {
        for archetype in self.archetypes() {
            if let Some(refusal) = cliff_traversal_refusal(archetype) {
                return Err(CatalogError::InvalidCliffTraversal {
                    definition: archetype.slug.clone(),
                    refusal,
                }
                .into());
            }
        }
        Ok(())
    }

    /// The terrain class of every distinct cliff step in the catalog, ascending, without
    /// [`TerrainClass::GROUND`] (plan `2026-12-10-cliff-walkers-and-jumpers` D-3): the classes
    /// the world builds a navigation mesh for beside the ground mesh.
    #[must_use]
    pub fn terrain_classes(&self) -> Vec<TerrainClass> {
        let mut classes: Vec<TerrainClass> = self
            .archetypes()
            .filter_map(|archetype| archetype.capabilities.cliff_traversal)
            .map(|spec| TerrainClass::with_step(spec.max_level_step))
            .collect();
        classes.sort_unstable();
        classes.dedup();
        classes
    }
}

/// Why `archetype`'s cliff traversal is invalid, if it is: the first rule broken, in the order
/// the module docs list them.
fn cliff_traversal_refusal(archetype: &UnitArchetype) -> Option<CliffTraversalRefusal> {
    let mover = archetype.default_locomotion().mover_type;
    let cliff_mover = matches!(mover, MoverType::CliffWalker | MoverType::CliffJumper);
    let refusal = match (&archetype.capabilities.cliff_traversal, cliff_mover) {
        (None, true) => Some(CliffTraversalRefusal::MissingSpec),
        (Some(_), false) => Some(CliffTraversalRefusal::NotACliffMover),
        (None, false) => None,
        (Some(spec), true) => spec_refusal(spec, mover),
    };
    refusal.or_else(|| {
        archetype
            .modes
            .iter()
            .chain(&archetype.capabilities.modes)
            .filter_map(|mode| mode.locomotion.as_ref())
            .any(|motion| {
                matches!(
                    motion.mover_type,
                    MoverType::CliffWalker | MoverType::CliffJumper
                )
            })
            .then_some(CliffTraversalRefusal::CliffMoverMode)
    })
}

/// The first rule `spec`, authored on a default stance of cliff mover `mover`, breaks.
fn spec_refusal(spec: &CliffTraversalSpec, mover: MoverType) -> Option<CliffTraversalRefusal> {
    match (mover, &spec.jump) {
        (MoverType::CliffWalker, Some(_)) => return Some(CliffTraversalRefusal::JumpOnWalker),
        (MoverType::CliffJumper, None) => return Some(CliffTraversalRefusal::MissingJump),
        _ => {}
    }
    if !(MIN_LEVEL_STEP..=MAX_LEVEL_STEP).contains(&spec.max_level_step) {
        return Some(CliffTraversalRefusal::StepOutOfRange);
    }
    spec.jump.as_ref().and_then(jump_refusal)
}

/// The first rule `jump` breaks.
fn jump_refusal(jump: &CliffJumpSpec) -> Option<CliffTraversalRefusal> {
    let rules = [
        (
            jump.initiate_range_up > SimScalar::ZERO && jump.initiate_range_down > SimScalar::ZERO,
            CliffTraversalRefusal::NonPositiveInitiateRange,
        ),
        (
            jump.max_span
                >= jump
                    .initiate_range_up
                    .saturating_add(jump.initiate_range_down),
            CliffTraversalRefusal::SpanTooShort,
        ),
        (
            jump.flight_speed > SimScalar::ZERO,
            CliffTraversalRefusal::NonPositiveFlightSpeed,
        ),
        (
            [
                jump.land_adjustment_up,
                jump.land_adjustment_down,
                jump.apex_clearance,
            ]
            .into_iter()
            .all(|distance| distance >= SimScalar::ZERO),
            CliffTraversalRefusal::NegativeDistance,
        ),
        (
            jump.pre_launch_ticks >= 1 && jump.post_land_ticks >= 1,
            CliffTraversalRefusal::PauseTooShort,
        ),
    ];
    rules
        .into_iter()
        .find(|(holds, _)| !holds)
        .map(|(_, refusal)| refusal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::SimCoreError;
    use sim_map::CliffLevel;
    use sim_types::UnitTypeId;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The refusal of a validation, or the outcome as text.
    fn refused(catalog: &UnitCatalog) -> String {
        match catalog.validate_cliff_traversal() {
            Err(SimCoreError::SpellCatalog(CatalogError::InvalidCliffTraversal {
                refusal,
                ..
            })) => format!("{refusal:?}"),
            Err(other) => format!("other error: {other}"),
            Ok(()) => "loaded".to_owned(),
        }
    }

    /// The shipped unit whose spec has (`true`) or lacks (`false`) a jump, found by capability.
    fn mover(
        catalog: &UnitCatalog,
        jumper: bool,
    ) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|a| {
                a.capabilities
                    .cliff_traversal
                    .is_some_and(|spec| spec.is_jumper() == jumper)
            })
            .ok_or("the shipped catalog has a cliff walker and a cliff jumper")?
            .unit_type_id)
    }

    /// A shipped ground unit with no spec, found by its mover.
    fn ground(catalog: &UnitCatalog) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
        Ok(catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion().mover_type == MoverType::Ground
                    && a.capabilities.cliff_traversal.is_none()
            })
            .ok_or("the shipped catalog has a ground unit")?
            .unit_type_id)
    }

    #[test]
    fn the_step_bounds_are_the_maps_level_range() {
        assert_eq!(MIN_LEVEL_STEP, 1);
        assert_eq!(MAX_LEVEL_STEP, CliffLevel::MAX.0 - CliffLevel::MIN.0);
    }

    /// Plan D-1: each bound of a jump is refused with its typed refusal; the shipped specs load.
    #[test]
    fn each_jump_bound_is_refused_with_its_typed_refusal() -> TestResult {
        type Edit = fn(&mut CliffJumpSpec);
        let mut units = crate::test_support::shipped_catalogs().units;
        assert_eq!(refused(&units), "loaded");
        let id = mover(&units, true)?;
        let cases: [(Edit, &str); 9] = [
            (
                |j| j.initiate_range_up = SimScalar::ZERO,
                "NonPositiveInitiateRange",
            ),
            (
                |j| j.initiate_range_down = SimScalar::from_num(-1),
                "NonPositiveInitiateRange",
            ),
            (|j| j.max_span = SimScalar::ONE, "SpanTooShort"),
            (
                |j| j.flight_speed = SimScalar::ZERO,
                "NonPositiveFlightSpeed",
            ),
            (
                |j| j.land_adjustment_up = SimScalar::from_num(-1),
                "NegativeDistance",
            ),
            (
                |j| j.land_adjustment_down = SimScalar::from_num(-1),
                "NegativeDistance",
            ),
            (
                |j| j.apex_clearance = SimScalar::from_num(-1),
                "NegativeDistance",
            ),
            (|j| j.pre_launch_ticks = 0, "PauseTooShort"),
            (|j| j.post_land_ticks = 0, "PauseTooShort"),
        ];
        for (edit, expected) in cases {
            let saved = units.get(id)?.clone();
            let jump = units
                .get_mut(id)?
                .capabilities
                .cliff_traversal
                .as_mut()
                .and_then(|spec| spec.jump.as_mut())
                .ok_or("a jump")?;
            edit(jump);
            assert_eq!(refused(&units), expected);
            *units.get_mut(id)? = saved;
        }
        // A zero move-out and zero land adjustments are legal (5.0.14 leaves
        // `LandAdjustmentUp` unset), and a span of exactly both initiate ranges is the bound.
        let jump = units
            .get_mut(id)?
            .capabilities
            .cliff_traversal
            .as_mut()
            .and_then(|spec| spec.jump.as_mut())
            .ok_or("a jump")?;
        jump.move_out_ticks = 0;
        jump.land_adjustment_up = SimScalar::ZERO;
        jump.land_adjustment_down = SimScalar::ZERO;
        jump.max_span = jump.initiate_range_up + jump.initiate_range_down;
        assert_eq!(refused(&units), "loaded");
        Ok(())
    }

    /// An edit of a row, the row it edits and the refusal expected.
    type Case = (fn(&mut UnitArchetype, CliffJumpSpec), Which, &'static str);

    /// Which shipped row a [`Case`] edits.
    #[derive(Clone, Copy)]
    enum Which {
        Walker,
        Jumper,
        Plain,
        Moded,
    }

    /// The mismatch cases of `the_spec_must_match_the_mover`.
    fn mover_cases() -> [Case; 9] {
        [
            (
                |a, _| a.capabilities.cliff_traversal = None,
                Which::Walker,
                "MissingSpec",
            ),
            (
                |a, _| a.capabilities.cliff_traversal = None,
                Which::Jumper,
                "MissingSpec",
            ),
            (
                |a, _| {
                    a.capabilities.cliff_traversal = Some(CliffTraversalSpec {
                        max_level_step: 1,
                        jump: None,
                    });
                },
                Which::Plain,
                "NotACliffMover",
            ),
            (
                |a, _| {
                    a.default_locomotion.mover_type = MoverType::Air;
                },
                Which::Walker,
                "NotACliffMover",
            ),
            (
                |a, jump| {
                    if let Some(spec) = a.capabilities.cliff_traversal.as_mut() {
                        spec.jump = Some(jump);
                    }
                },
                Which::Walker,
                "JumpOnWalker",
            ),
            (
                |a, _| {
                    if let Some(spec) = a.capabilities.cliff_traversal.as_mut() {
                        spec.jump = None;
                    }
                },
                Which::Jumper,
                "MissingJump",
            ),
            (
                |a, _| {
                    if let Some(spec) = a.capabilities.cliff_traversal.as_mut() {
                        spec.max_level_step = 0;
                    }
                },
                Which::Walker,
                "StepOutOfRange",
            ),
            (
                |a, _| {
                    if let Some(spec) = a.capabilities.cliff_traversal.as_mut() {
                        spec.max_level_step = 4;
                    }
                },
                Which::Jumper,
                "StepOutOfRange",
            ),
            (
                |a, _| {
                    for motion in a
                        .modes
                        .iter_mut()
                        .chain(&mut a.capabilities.modes)
                        .filter_map(|mode| mode.locomotion.as_mut())
                    {
                        motion.mover_type = MoverType::CliffWalker;
                    }
                },
                Which::Moded,
                "CliffMoverMode",
            ),
        ]
    }

    /// Plan D-1 and P-13: the spec matches the mover; the step lies in 1 to 3.
    #[test]
    fn the_spec_must_match_the_mover() -> TestResult {
        let shipped = crate::test_support::shipped_catalogs().units;
        let walker = mover(&shipped, false)?;
        let jumper = mover(&shipped, true)?;
        let plain = ground(&shipped)?;
        let moded = shipped
            .archetypes()
            .find(|a| {
                a.modes
                    .iter()
                    .chain(&a.capabilities.modes)
                    .any(|mode| mode.locomotion.is_some())
            })
            .ok_or("the shipped catalog has a mode with its own locomotion")?
            .unit_type_id;
        let jump = shipped
            .get(jumper)?
            .capabilities
            .cliff_traversal
            .and_then(|spec| spec.jump)
            .ok_or("a jump")?;
        for (edit, which, expected) in mover_cases() {
            let mut units = shipped.clone();
            let id = match which {
                Which::Walker => walker,
                Which::Jumper => jumper,
                Which::Plain => plain,
                Which::Moded => moded,
            };
            edit(units.get_mut(id)?, jump);
            assert_eq!(refused(&units), expected, "case {expected}");
        }
        Ok(())
    }

    /// Plan D-3: one class per distinct step, ascending, ground excluded.
    #[test]
    fn terrain_classes_are_the_distinct_steps_ascending() -> TestResult {
        let mut units = crate::test_support::shipped_catalogs().units;
        let mut steps: Vec<u8> = units
            .archetypes()
            .filter_map(|a| a.capabilities.cliff_traversal)
            .map(|spec| spec.max_level_step)
            .collect();
        steps.sort_unstable();
        steps.dedup();
        let expected: Vec<TerrainClass> = steps.into_iter().map(TerrainClass::with_step).collect();
        assert_eq!(units.terrain_classes(), expected);
        assert!(!units.terrain_classes().contains(&TerrainClass::GROUND));
        // A second unit of an existing step adds no class.
        let walker = mover(&units, false)?;
        let step = units
            .get(walker)?
            .capabilities
            .cliff_traversal
            .ok_or("a spec")?
            .max_level_step;
        let plain = ground(&units)?;
        let row = units.get_mut(plain)?;
        row.default_locomotion.mover_type = MoverType::CliffWalker;
        row.capabilities.cliff_traversal = Some(CliffTraversalSpec {
            max_level_step: step,
            jump: None,
        });
        assert_eq!(units.terrain_classes(), expected);
        assert_eq!(refused(&units), "loaded");
        Ok(())
    }
}
