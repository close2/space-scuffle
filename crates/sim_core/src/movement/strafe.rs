//! Strafe passes: how a unit whose weapon carries a strafe flies at its attack target (plan
//! `2026-12-03-movement-work-on-solver` D-S2, B-229; `StarCraft` II's `CWeaponStrafe`).
//!
//! # Responsibility
//! Chooses the goal of one strafing pursuer for one tick and keeps the one hashed point a pass
//! needs, [`MovementMemory::strafe_exit`]. A strafing unit never stands in range to aim, as
//! every other pursuer does: it flies at the target until its edge separation falls to the
//! weapon's `loiter_inner_radius`, fixes an exit point `loiter_radius` beyond the target (edge to
//! edge, along its approach), flies on through the target to the exit, and turns back.
//!
//! # How it fits
//! The pursuit stage of [`super::locomotion`] asks [`SimWorld::strafe_goal`] before its range
//! check. When the weapon against the target has a strafe, the answer replaces the check: the
//! chase then flies at the goal like any other air walk (the same steering, contact and hull
//! rules), at top speed, with no band to stand on. The turn back is the hull's turn at its
//! authored rate through the existing facing gate; no banked arc is flown (plan §3.3, survey
//! option (a); the inner radius's role as the approach trigger is the minor deviation recorded
//! with B-229, plan Amendment 1 item 1).
//!
//! # Invariants
//! - The exit is fixed only from tick-start positions: the pursuer's and its target's
//!   tick-start position ([`SimWorld::pursued_motion`] under the solver pipeline), so the goal
//!   does not depend on the order actors move in.
//! - A pass ends on the tick its exit lies within the tick's step; the next tick aims at the
//!   target again. A new order clears the exit with the rest of the order's memory
//!   ([`MovementMemory::restart`]), as does the end of an attack whose target is gone or no
//!   longer valid.
//! - Each change of goal starts the progress measure afresh, so the stall rule judges the pass's
//!   own leg, never the distance to a goal the unit has just left behind.
//! - The exit lies inside the pursuer's domain: a point beyond the map edge is clamped into it.

use super::math::{checked_vec_add, checked_vec_scale, direction, distance};
use super::{MotionPolicy, MovementInvariant, MovementMathError};
use crate::entity::{Entity, MovementMemory};
use crate::SimWorld;
use sim_types::{EntityId, SimAngle, SimScalar, SimVec2, StrafeSpec};

/// One strafing pursuer's facts for one tick, all from the tick-start snapshot, world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StrafeTick {
    /// The pursuer's position.
    pub(crate) position: SimVec2,
    /// The pursuer's hull heading: the approach direction when its centre coincides with the
    /// target's.
    pub(crate) heading: SimAngle,
    /// The pursuer's collision radius.
    pub(crate) radius: SimScalar,
    /// The target's position as the pursuer sees it.
    pub(crate) target_at: SimVec2,
    /// The target's collision radius.
    pub(crate) target_radius: SimScalar,
    /// The pursuer's own-motion budget this tick, world units per tick.
    pub(crate) step: SimScalar,
}

/// The goal of a strafing pursuer this tick (D-S2), updating `memory`'s exit and progress
/// measure; `clamp` moves a point into the pursuer's domain.
///
/// - With an exit set, the goal is the exit; when the exit lies within this tick's step the pass
///   ends and the exit is cleared, so the next tick aims at the target again.
/// - Without one, the goal is the target, until the edge separation is at most
///   `loiter_inner_radius`: then the exit is fixed at
///   `target + u · (loiter_radius + radius + target_radius)`, `u` the unit direction from the
///   pursuer to the target (its heading when the centres coincide), and becomes the goal.
///
/// # Errors
/// A distance or point that fixed point cannot represent.
pub(crate) fn strafe_goal(
    spec: StrafeSpec,
    tick: StrafeTick,
    memory: &mut MovementMemory,
    clamp: impl Fn(SimVec2) -> SimVec2,
) -> Result<SimVec2, MovementMathError> {
    if let Some(exit) = memory.strafe_exit {
        if distance(tick.position, exit)? <= tick.step {
            memory.strafe_exit = None;
            restart_progress(memory);
        }
        return Ok(exit);
    }
    let radii = tick
        .radius
        .checked_add(tick.target_radius)
        .ok_or(MovementMathError::Unrepresentable)?;
    let edge = distance(tick.position, tick.target_at)?.saturating_sub(radii);
    if edge > spec.loiter_inner_radius {
        return Ok(tick.target_at);
    }
    let mut approach = direction(tick.target_at, tick.position)?;
    if approach == SimVec2::ZERO {
        approach = SimVec2::new(tick.heading.cos(), tick.heading.sin());
    }
    let reach = spec
        .loiter_radius
        .checked_add(radii)
        .ok_or(MovementMathError::Unrepresentable)?;
    let exit = clamp(checked_vec_add(
        tick.target_at,
        checked_vec_scale(approach, reach)?,
    )?);
    memory.strafe_exit = Some(exit);
    restart_progress(memory);
    Ok(exit)
}

/// Starts the progress measure afresh for a new goal.
fn restart_progress(memory: &mut MovementMemory) {
    memory.progress_best = None;
    memory.stalled_ticks = 0;
}

impl SimWorld {
    /// The strafe of the weapon `actor` (entity `id`) attacks `target` with, and the target's
    /// collision radius in world units; `None` when that weapon has no strafe or the actor has
    /// no weapon against the target. The weapon is chosen as the pursuit's range band chooses it:
    /// against the target's plane, a sieged unit's siege weapon first.
    ///
    /// # Errors
    /// A missing archetype or a target whose policy cannot be resolved.
    pub(crate) fn strafe_against(
        &self,
        id: EntityId,
        actor: &Entity,
        target: &Entity,
    ) -> Result<Option<(StrafeSpec, SimScalar)>, MovementInvariant> {
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(id))?;
        let target_arch = self
            .catalog
            .get(target.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(target.id))?;
        let strafe = arch
            .weapon_against(
                target_arch.mover_type,
                actor
                    .is_sieged
                    .then_some(actor.siege_weapon.as_deref())
                    .flatten(),
            )
            .and_then(|weapon| weapon.strafe);
        let Some(strafe) = strafe else {
            return Ok(None);
        };
        let target_policy = MotionPolicy::resolve(&self.catalog, &self.map, target)?;
        Ok(Some((strafe, target_policy.radius)))
    }
}

#[cfg(test)]
mod tests {
    //! D-S2's pass on its own: the approach, the exit's place, the pass's end, the coincident
    //! centres and the domain clamp.
    use super::{strafe_goal, StrafeTick};
    use crate::entity::MovementMemory;
    use sim_types::{SimAngle, SimScalar, SimVec2, StrafeSpec};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SPEC: StrafeSpec = StrafeSpec {
        loiter_radius: SimScalar::from_i32(4),
        loiter_inner_radius: SimScalar::from_i32(2),
    };

    fn v(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// A pursuer of radius 0.25 at `(x, 0)` heading +x, with a target of radius 0.75 at the
    /// origin and a step of 0.5.
    fn at(x: f64) -> StrafeTick {
        StrafeTick {
            position: v(x, 0.0),
            heading: SimAngle::ZERO,
            radius: SimScalar::from_num(0.25),
            target_at: SimVec2::ZERO,
            target_radius: SimScalar::from_num(0.75),
            step: SimScalar::HALF,
        }
    }

    fn keep(point: SimVec2) -> SimVec2 {
        point
    }

    /// Out of the inner radius the goal is the target and no exit is fixed.
    #[test]
    fn an_approach_beyond_the_inner_radius_aims_at_the_target() -> TestResult {
        let mut memory = MovementMemory::default();
        // Edge separation 3.01 - 1 = 2.01 > 2.
        let goal = strafe_goal(SPEC, at(-3.01), &mut memory, keep)?;
        assert_eq!((goal, memory.strafe_exit), (SimVec2::ZERO, None));
        Ok(())
    }

    /// At the inner radius the exit is fixed `loiter_radius` beyond the target, edge to edge,
    /// along the approach, and becomes the goal; the progress measure starts afresh.
    #[test]
    fn the_inner_radius_fixes_the_exit_beyond_the_target() -> TestResult {
        let mut memory = MovementMemory {
            progress_best: Some(SimScalar::ONE),
            stalled_ticks: 7,
            ..MovementMemory::default()
        };
        let goal = strafe_goal(SPEC, at(-3.0), &mut memory, keep)?;
        // 4 + 0.25 + 0.75 = 5 beyond the target's centre, on the far side.
        assert_eq!(goal, v(5.0, 0.0));
        assert_eq!(memory.strafe_exit, Some(goal));
        assert_eq!((memory.progress_best, memory.stalled_ticks), (None, 0));
        Ok(())
    }

    /// With an exit set, the goal stays the exit wherever the target is, until the exit lies
    /// within the step: that tick still flies to it and clears it.
    #[test]
    fn a_pass_flies_to_its_exit_and_ends_within_one_step_of_it() -> TestResult {
        let exit = v(5.0, 0.0);
        let mut memory = MovementMemory {
            strafe_exit: Some(exit),
            ..MovementMemory::default()
        };
        assert_eq!(strafe_goal(SPEC, at(0.0), &mut memory, keep)?, exit);
        assert_eq!(memory.strafe_exit, Some(exit));
        assert_eq!(strafe_goal(SPEC, at(4.5), &mut memory, keep)?, exit);
        assert_eq!(memory.strafe_exit, None);
        // Next tick: 5 - 1 = 4 > 2, so the goal is the target again.
        assert_eq!(
            strafe_goal(SPEC, at(5.0), &mut memory, keep)?,
            SimVec2::ZERO
        );
        Ok(())
    }

    /// Coincident centres take the heading as the approach.
    #[test]
    fn coincident_centres_leave_along_the_heading() -> TestResult {
        let mut memory = MovementMemory::default();
        let tick = StrafeTick {
            heading: SimAngle::DEG_90,
            ..at(0.0)
        };
        let goal = strafe_goal(SPEC, tick, &mut memory, keep)?;
        assert!(goal.x.abs() < SimScalar::from_num(0.001), "{goal:?}");
        assert!(
            (goal.y - SimScalar::from_i32(5)).abs() < SimScalar::from_num(0.001),
            "{goal:?}"
        );
        Ok(())
    }

    /// The exit is clamped into the domain the caller names.
    #[test]
    fn the_exit_is_clamped_into_the_domain() -> TestResult {
        let mut memory = MovementMemory::default();
        let wall = SimScalar::from_i32(3);
        let goal = strafe_goal(SPEC, at(-3.0), &mut memory, |p| {
            SimVec2::new(p.x.min(wall), p.y)
        })?;
        assert_eq!(goal, v(3.0, 0.0));
        assert_eq!(memory.strafe_exit, Some(goal));
        Ok(())
    }
}
