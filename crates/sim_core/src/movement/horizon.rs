//! Analytical 1D polar horizon steering (`MovementPipeline::Horizon`, plan
//! `docs/plans/2026-11-28-unified-crowd-horizon.md` WP3).
//!
//! # Responsibility
//! Computes a mover's per-tick desired displacement vector by projecting nearby blocking terrain
//! edges and non-yielding neighbour bodies onto the 1D circle of bearings `S^1` (`SimAngle`),
//! subtracting their shadows via [`FreeArcList`], and selecting the lowest-cost unobstructed
//! bearing with lateral hysteresis (`MovementMemory::side_pref`) and right-hand rotary counterflow
//! bias (`S06`, `S07`, `S08`, `S11`, `S12`, `S13`, `S17`).
//!
//! # How it fits
//! Invoked from `locomotion::step_toward` whenever `contact.pipeline.runs_horizon()`. All body
//! positions, velocities, priorities, and engagement states are read strictly from the tick-start
//! snapshot, keeping Phase 5 completely independent of entity visitation order (`PermDiff == 0`).
//! Downstream terrain settlement (`slide_along_wall`, `settle_on_terrain`) and hull-turn gating
//! (`gate_step_by_facing` for `turn_before_move` archetypes) run unchanged on the returned step.
//!
//! # Invariants
//! - Zero floating-point arithmetic (`SimScalar`, `SimVec2`, `SimAngle` only).
//! - Zero per-tick heap allocations once [`HorizonScratch`] reaches steady-state capacity.
//! - Friendly `HoldPosition` / immobile bodies cast hard shadows even on higher-`push_priority`
//!   movers, whereas lower-priority non-holding allies cast zero shadow and trigger a `1/2`
//!   parting throttle on contact.

use super::concave::{decay_side_pref, ArcInterval, FreeArcList};
use super::contact::{contact_request, probe_permits};
use super::frontier::{is_unpushable_by_obstacle, obstacle_holds_ground};
use super::math::{
    asin_half_angle, checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction,
    distance,
};
use super::ring::angle_from;
use super::{AttackBand, MotionPolicy, MovementLayer, MovementMathError};
use crate::steering::{ContactBody, SteeringObstacle};
use sim_map::{Pathfinder, SimMap, WallSegment};
use sim_types::{EntityId, SimAngle, SimScalar, SimVec2};

/// Reusable scratch buffers for [`horizon_step`], stored inside `MovementWorkspace`.
#[derive(Default)]
pub(crate) struct HorizonScratch {
    /// Nearby blocking `NavMesh` wall segments for ground horizon projection.
    pub wall_segments: Vec<WallSegment>,
    /// Blocked angular intervals collected around the mover this tick.
    pub intervals: Vec<ArcInterval>,
    /// Overflow linear-segment buffer for [`FreeArcList::subtract_intervals`].
    pub arc_scratch: Vec<(u32, u32)>,
}

/// Immutable per-step inputs to [`horizon_step`].
pub(crate) struct HorizonInput<'a> {
    /// Authoritative map.
    pub map: &'a SimMap,
    /// Mover's collision and terrain policy.
    pub policy: MotionPolicy,
    /// Mover's identity, owner, priority, tick-start position, and collision radius.
    pub body: ContactBody,
    /// Mover's effective top speed in world units per tick.
    pub top_speed: SimScalar,
    /// Accelerated and braked step budget for this tick, in world units.
    pub step_budget: SimScalar,
    /// Active steering waypoint or destination, in world units.
    pub goal: SimVec2,
    /// Euclidean distance from `body.pos` to `goal`, in world units.
    pub gap: SimScalar,
    /// Optional target entity (chase or follow) exempted from horizon body shadows.
    pub ignored: Option<EntityId>,
    /// Whether `ignored` is exempted at all distances (`true` for straight pursuit and `Follow`;
    /// `false` when wrapping around `ignored` toward an open ring gap).
    pub ignore_far: bool,
    /// Whether `D-δ` tangential melee ring nudging is active for this pursuit.
    pub melee_nudge: bool,
    /// Nearby tick-start obstacles in `policy.class`.
    pub neighbours: &'a [SteeringObstacle],
    /// Sorted tick-start attacking units (`(id, band)`).
    pub attacking_at_start: &'a [(EntityId, AttackBand)],
    /// Current Q10 lateral turn preference (`[-1024, 1024]`).
    pub side_pref: i16,
}

#[derive(Clone, Copy, Default)]
struct BodyScanModifiers {
    parting_throttle: bool,
    right_bias: i32,
}

/// Casts angular wall shadows from nearby `NavMesh` blocking edges onto `intervals` (ground only).
fn cast_wall_shadows(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    lookahead: SimScalar,
    wall_segments: &mut Vec<WallSegment>,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    if input.policy.layer != MovementLayer::Ground {
        return Ok(());
    }
    let origin = input.body.pos;
    let terrain_r = input.policy.terrain_radius();
    let max_reach = lookahead.saturating_add(terrain_r);
    let req = contact_request(origin, max_reach);
    pathfinder.blocking_segments_within(input.map, &req, origin, wall_segments);

    for seg in wall_segments.iter() {
        let foot = seg.contact.point;
        let d_foot = distance(foot, origin)?;
        let phi_foot = if d_foot <= SimScalar::EPSILON {
            angle_from(SimVec2::ZERO, -seg.contact.normal)
        } else {
            angle_from(origin, foot)
        };
        let half_foot = if d_foot <= terrain_r {
            15_800_u16
        } else {
            asin_half_angle(terrain_r, d_foot).min(15_800)
        };
        intervals.push(ArcInterval {
            centre: phi_foot,
            half: half_foot,
        });

        let edge_len = distance(seg.start, seg.end)?;
        if edge_len <= SimScalar::from_i32(9) / SimScalar::from_i32(20) {
            continue;
        }
        let edge_dir = direction(seg.end, seg.start)?;
        let foot_t = checked_dot(checked_vec_sub(foot, seg.start)?, edge_dir)?
            .clamp(SimScalar::ZERO, edge_len);
        let t_lo = (foot_t - max_reach).max(SimScalar::ZERO);
        let t_hi = (foot_t + max_reach).min(edge_len);
        let span = t_hi - t_lo;
        if span <= SimScalar::ONE / 5 {
            continue;
        }
        let steps = 8_i32;
        for k in 0..=steps {
            let t = t_lo + span * SimScalar::from_i32(k) / SimScalar::from_i32(steps);
            let sample = checked_vec_add(seg.start, checked_vec_scale(edge_dir, t)?)?;
            let ds = distance(sample, origin)?;
            if ds > SimScalar::EPSILON && ds <= max_reach {
                let half = if ds <= terrain_r {
                    15_800_u16
                } else {
                    asin_half_angle(terrain_r, ds).min(15_800)
                };
                intervals.push(ArcInterval {
                    centre: angle_from(origin, sample),
                    half,
                });
            }
        }
    }
    Ok(())
}

/// Casts angular shadow (or rotary counterflow / parting modifier) for one neighbour `other`.
fn cast_single_body_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    lookahead: SimScalar,
    desired_dir: SimVec2,
    desired_angle: SimAngle,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let body = input.body;
    let origin = body.pos;
    let d = distance(other.pos, origin)?;
    if d <= SimScalar::EPSILON || d > lookahead.saturating_add(other.radius) {
        return Ok(());
    }
    let r_base = body.radius.saturating_add(other.radius);
    if input.ignored == Some(other.id)
        && (input.ignore_far
            || d <= r_base.saturating_add(SimScalar::from_i32(3) / SimScalar::from_i32(4)))
    {
        return Ok(());
    }
    if other.owner == body.owner
        && body.push_priority > other.push_priority
        && !obstacle_holds_ground(other, input.attacking_at_start)
    {
        let rel = checked_vec_sub(other.pos, origin)?;
        if d < r_base * SimScalar::from_i32(23) / SimScalar::from_i32(20)
            && checked_dot(rel, desired_dir)? > SimScalar::ZERO
        {
            modifiers.parting_throttle = true;
        }
        return Ok(());
    }

    let phi = angle_from(origin, other.pos);
    let comb_r = r_base.saturating_add(SimScalar::ONE / 200);
    if is_unpushable_by_obstacle(
        other,
        input.attacking_at_start,
        body.owner,
        body.push_priority,
    ) {
        let heavy_approaching = other.owner == body.owner
            && other.push_priority > body.push_priority
            && !other.is_standing();
        let nudges_same_target = input.melee_nudge
            && other.owner == body.owner
            && other.push_priority == body.push_priority
            && !obstacle_holds_ground(other, input.attacking_at_start)
            && input.ignored.is_some_and(|tgt| {
                input
                    .attacking_at_start
                    .binary_search_by_key(&other.id, |&(id, _)| id)
                    .is_ok_and(|idx| input.attacking_at_start[idx].1.target == tgt)
            });
        let eff_r = if heavy_approaching {
            r_base * SimScalar::from_i32(23) / SimScalar::from_i32(20)
        } else if nudges_same_target {
            r_base * SimScalar::from_i32(11) / SimScalar::from_i32(20)
        } else {
            comb_r
        };
        let half = if d <= eff_r {
            16_384_u16
        } else {
            asin_half_angle(eff_r, d)
        };
        intervals.push(ArcInterval {
            centre: phi,
            half: half.min(16_384),
        });
        return Ok(());
    }

    let other_idle = other.idle || other.settled_on.is_some() || other.resting_on.is_some();
    if other_idle {
        return Ok(());
    }
    cast_moving_ally_shadow(
        input,
        other,
        d,
        phi,
        r_base,
        comb_r,
        desired_dir,
        desired_angle,
        modifiers,
        intervals,
    )
}

/// Casts asymmetric right-hand rotary shadow for oncoming/crossing equal-priority peers (`D-4`).
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper sharing precomputed geometry from cast_single_body_shadow"
)]
fn cast_moving_ally_shadow(
    input: &HorizonInput<'_>,
    other: &SteeringObstacle,
    d: SimScalar,
    phi: SimAngle,
    r_base: SimScalar,
    comb_r: SimScalar,
    desired_dir: SimVec2,
    desired_angle: SimAngle,
    modifiers: &mut BodyScanModifiers,
    intervals: &mut Vec<ArcInterval>,
) -> Result<(), MovementMathError> {
    let ospd = distance(other.velocity, SimVec2::ZERO)?;
    if ospd > input.top_speed / SimScalar::from_i32(5) {
        let odir = direction(other.velocity, SimVec2::ZERO)?;
        let cos_align = checked_dot(odir, desired_dir)?;
        if cos_align > SimScalar::from_i32(7) / SimScalar::from_i32(20) {
            return Ok(());
        }
        if cos_align < SimScalar::from_i32(3) / SimScalar::from_i32(20)
            && d < r_base * SimScalar::from_i32(16) / SimScalar::from_i32(5)
            && desired_angle.diff(phi).unsigned_abs() < 10_200
        {
            let raw_hw = asin_half_angle(
                comb_r * SimScalar::from_i32(17) / SimScalar::from_i32(20),
                d.max(comb_r),
            );
            let shift = u16::try_from(u32::from(raw_hw) * 7 / 20).unwrap_or(0);
            let half = u16::try_from((u32::from(raw_hw) * 3 / 4).min(13_762)).unwrap_or(13_762);
            intervals.push(ArcInterval {
                centre: SimAngle::from_raw(phi.raw().wrapping_add(shift)),
                half,
            });
            modifiers.right_bias = -1_872 * 1_024;
        }
    } else if input.ignored.is_some()
        && !input.ignore_far
        && d < comb_r.saturating_add(SimScalar::from_i32(11) / SimScalar::from_i32(20))
    {
        let half = asin_half_angle(
            comb_r * SimScalar::from_i32(19) / SimScalar::from_i32(25),
            d.max(comb_r),
        );
        intervals.push(ArcInterval {
            centre: phi,
            half: half.min(14_000),
        });
    }
    Ok(())
}

/// Computes `(velocity, updated_side_pref)` for one mover using the 1D polar horizon.
pub(crate) fn horizon_step(
    input: &HorizonInput<'_>,
    pathfinder: &mut Pathfinder,
    scratch: &mut HorizonScratch,
    mut admits: impl FnMut(&SteeringObstacle) -> bool,
) -> Result<(SimVec2, i16), MovementMathError> {
    if input.gap <= SimScalar::EPSILON || input.step_budget <= SimScalar::ZERO {
        return Ok((SimVec2::ZERO, decay_side_pref(input.side_pref)));
    }
    let desired_dir = direction(input.goal, input.body.pos)?;
    if desired_dir == SimVec2::ZERO {
        return Ok((SimVec2::ZERO, decay_side_pref(input.side_pref)));
    }
    let desired_angle = angle_from(input.body.pos, input.goal);
    let wall_horizon = (input.top_speed * SimScalar::from_i32(18))
        .max(input.policy.radius * SimScalar::from_i32(7) / SimScalar::from_i32(2))
        .max(SimScalar::from_i32(17) / SimScalar::from_i32(10));
    let body_horizon = wall_horizon.max(SimScalar::from_i32(18) / SimScalar::from_i32(5));
    let wall_lookahead = wall_horizon.min(input.gap.saturating_add(SimScalar::ONE / 4));
    let body_lookahead = body_horizon.min(input.gap.saturating_add(SimScalar::ONE / 4));

    scratch.intervals.clear();
    let mut modifiers = BodyScanModifiers::default();
    for other in input.neighbours {
        if other.id != input.body.id && admits(other) {
            cast_single_body_shadow(
                input,
                other,
                body_lookahead,
                desired_dir,
                desired_angle,
                &mut modifiers,
                &mut scratch.intervals,
            )?;
        }
    }
    let direct_step = checked_vec_add(
        input.body.pos,
        checked_vec_scale(desired_dir, input.step_budget.min(input.gap))?,
    )?;
    if !scratch.intervals.is_empty()
        || (input.policy.layer == MovementLayer::Ground
            && !probe_permits(
                input.map,
                pathfinder,
                input.policy,
                input.body.pos,
                direct_step,
            ))
    {
        cast_wall_shadows(
            input,
            pathfinder,
            wall_lookahead,
            &mut scratch.wall_segments,
            &mut scratch.intervals,
        )?;
    }

    let free_arcs = FreeArcList::subtract_intervals(&scratch.intervals, &mut scratch.arc_scratch);
    let mut budget = input.step_budget.min(input.gap);
    if modifiers.parting_throttle {
        budget *= SimScalar::HALF;
    }
    let Some((chosen_angle, next_pref)) = free_arcs.closest_angle_with_margin(
        desired_angle,
        522,
        input.side_pref,
        modifiers.right_bias,
    ) else {
        let boxed = input.step_budget * SimScalar::from_i32(9) / SimScalar::from_i32(50);
        let damped = budget.min(boxed);
        return Ok((
            checked_vec_scale(desired_dir, damped)?,
            decay_side_pref(input.side_pref),
        ));
    };

    let turn_abs = i32::from(desired_angle.diff(chosen_angle).unsigned_abs());
    let turn_drop =
        SimScalar::from_i32(turn_abs) * SimScalar::from_i32(9) / SimScalar::from_i32(25 * 32_768);
    let cos_scale =
        (SimScalar::ONE - turn_drop).max(SimScalar::from_i32(11) / SimScalar::from_i32(20));
    let final_speed = (budget * cos_scale).min(input.gap);
    let chosen_dir = SimVec2::new(chosen_angle.cos(), chosen_angle.sin());
    Ok((checked_vec_scale(chosen_dir, final_speed)?, next_pref))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::{CollisionClass, PlayerId};

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn pt(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    fn test_policy(r: SimScalar) -> MotionPolicy {
        MotionPolicy {
            layer: MovementLayer::Ground,
            radius: r,
            terrain: r,
            class: CollisionClass::GROUND,
        }
    }

    #[test]
    fn head_on_equal_priority_movers_both_choose_clockwise_right_hand_pass(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(3, 8);
        let spd = s(1, 8);

        let a_obs = SteeringObstacle {
            id: EntityId(1),
            pos: pt(10, 1, 12, 1),
            radius: r,
            velocity: pt(1, 8, 0, 1),
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let b_obs = SteeringObstacle {
            id: EntityId(2),
            pos: pt(12, 1, 12, 1),
            velocity: pt(-1, 8, 0, 1),
            ..a_obs
        };

        let (vel_a, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: a_obs.id,
                    owner: a_obs.owner,
                    push_priority: 10,
                    pos: a_obs.pos,
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(18, 1, 12, 1),
                gap: s(8, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                neighbours: &[b_obs],
                attacking_at_start: &[],
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        let (vel_b, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: b_obs.id,
                    owner: b_obs.owner,
                    push_priority: 10,
                    pos: b_obs.pos,
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(4, 1, 12, 1),
                gap: s(8, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                neighbours: &[a_obs],
                attacking_at_start: &[],
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        // Eastbound A turns south (-y, CW); westbound B turns north (+y, CW): clean separation!
        assert!(
            vel_a.y < SimScalar::ZERO,
            "eastbound turns south: {vel_a:?}"
        );
        assert!(
            vel_b.y > SimScalar::ZERO,
            "westbound turns north: {vel_b:?}"
        );
        Ok(())
    }

    #[test]
    fn idle_ally_casts_zero_shadow_while_hold_position_blocks_even_heavy_mover(
    ) -> Result<(), MovementMathError> {
        let map = sim_map::GameMap::new(
            24,
            24,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(1)),
        )
        .map_err(|_| MovementMathError::Unrepresentable)?;
        let mut pathfinder = Pathfinder::new(&map);
        let mut scratch = HorizonScratch::default();
        let r = s(1, 2);
        let spd = s(1, 8);
        let idle_ally = SteeringObstacle {
            id: EntityId(2),
            pos: pt(11, 1, 12, 1),
            radius: r,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: false,
            idle: true,
            settled_on: None,
            resting_on: None,
        };
        let (vel_into_idle, _) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: EntityId(1),
                    owner: PlayerId(0),
                    push_priority: 10,
                    pos: pt(10, 1, 12, 1),
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(16, 1, 12, 1),
                gap: s(6, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                neighbours: &[idle_ally],
                attacking_at_start: &[],
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_eq!(vel_into_idle.y, SimScalar::ZERO);
        assert!(vel_into_idle.x > SimScalar::ZERO);

        // HoldPosition ally (`anchored: true` and not in `attacking_at_start`) deflects `prio: 20`!
        let hold_ally = SteeringObstacle {
            anchored: true,
            idle: false,
            ..idle_ally
        };
        let (vel_into_hold, pref) = horizon_step(
            &HorizonInput {
                map: &map,
                policy: test_policy(r),
                body: ContactBody {
                    id: EntityId(1),
                    owner: PlayerId(0),
                    push_priority: 20,
                    pos: pt(10, 1, 12, 1),
                    radius: r,
                },
                top_speed: spd,
                step_budget: spd,
                goal: pt(16, 1, 12, 1),
                gap: s(6, 1),
                ignored: None,
                ignore_far: false,
                melee_nudge: false,
                neighbours: &[hold_ally],
                attacking_at_start: &[],
                side_pref: 0,
            },
            &mut pathfinder,
            &mut scratch,
            |_| true,
        )?;
        assert_ne!(vel_into_hold.y, SimScalar::ZERO);
        assert_ne!(pref, 0);
        Ok(())
    }
}
