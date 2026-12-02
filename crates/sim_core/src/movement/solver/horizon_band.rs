//! Weapon-band preservation, `E-2` enemy gap-closing application, and CSR unilateral anti-tunneling
//! clamp for `MovementPipeline::Horizon` (plan `docs/plans/2026-11-28-unified-crowd-horizon.md`
//! WP6 & WP7).
//!
//! # Responsibility
//! Owns the ring/band projection, `E-2`-bounded step application, and single-pass CSR Sub-Pass B
//! clamp invoked by [`ContactSolver::solve_horizon`]:
//! - [`ContactSolver::keep_horizon_rings`]: curves friendly corrections round `Ring::target` for
//!   melee attackers (`D-δ`) and boundary-pinned ranged attackers while letting interior ranged
//!   attackers separate freely in 2D within `[Ring::min, Ring::max]`;
//! - [`ContactSolver::apply_horizon_iteration`]: couples `keep_horizon_rings` ->
//!   `bound_enemy_steps` (recording `held_by_enemy` for `A-2` share transfer) -> `keep_bands` ->
//!   two-stage `move_planned`;
//! - [`ContactSolver::run_horizon_subpass_b`]: enforces unilateral anti-tunneling hard clamps
//!   (`S07`, `S13`) once after the averaged loop over a zero-sort CSR built from
//!   `self.horizon.pairs`.
//!
//! # How it fits
//! Submodule of [`super`] sharing [`super::horizon_primitives`]'s exact fixed-point primitives
//! (`ring_step`, `in_band`, `band_admits`, `bound_enemy_steps`, `keep_bands`, `move_planned`,
//! `closes_too_far`) while leaving `Solver` untouched.
//!
//! # Invariants
//! - Zero floating-point arithmetic and zero steady-state heap allocations.
//! - Order-independent (`PermDiff == 0`): CSR neighbour lists inherit strict ascending `EntityId`
//!   order directly from the canonically `(id_a, id_b)`-sorted `self.horizon.pairs` list.
//! - No body at `start` with zero Phase 5 walk (outside spawn overlaps) and no `engaged` body is
//!   displaced by an enemy pair in Sub-Pass B (`H-2`).

use super::horizon_pass::{clamped_body_step_and_enemy, HorizonPair};
use super::horizon_primitives::{
    band_admits, closes_too_far, in_band, l1_raw, planned_step, refused_by_terrain, ring_step,
    REACH_ROUNDS,
};
use super::{
    ContactSolver, MovementInvariant, MovementMathError, SolveReport, SolverBody, SolverSettings,
};
use crate::movement::math::{
    checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction, distance,
    within_distance,
};
use crate::movement::tuning::{
    SOLVER_ANTITUNNEL_RATIO, SOLVER_HELD_BY_ENEMY_MAX_L1, SOLVER_M1_MIN_SPEED_DIV,
    SOLVER_REVERSE_CONE_SLOPE, SOLVER_REVERSE_SPEED_CAP, SOLVER_RING_PIN_RATIO,
    SOLVER_SETTLED_STEP_MIN_L1, SOLVER_WALL_PINCH_SLACK,
};
use sim_types::{EntityId, SimScalar, SimVec2};

/// Clamps `2 * longest` raw units into a positive `SimScalar`.
fn extra_reach_scalar(longest: i128) -> SimScalar {
    match i64::try_from(2 * longest) {
        Ok(v) => SimScalar::from_raw(v),
        Err(_) => SimScalar::MAX,
    }
}

/// Projects a friendly Jacobi step onto the `-1 / sqrt(5) ≈ -0.447` (`> -0.50`) boundary cone
/// whenever an ongoing combat order would reverse last tick's velocity past `M1`'s `v / 4`
/// threshold, preserving 100% of lateral separation on open ground and capping backward speed
/// below `v / 4` when touching a wall (`near_wall`).
fn bound_friendly_horizon_step(
    (base_pos, start_pos): (SimVec2, SimVec2),
    near_wall: bool,
    top_speed: SimScalar,
    prev_vel: SimVec2,
    continuing: bool,
    mut step: SimVec2,
) -> Result<SimVec2, MovementMathError> {
    if !continuing || top_speed <= SimScalar::ZERO {
        return Ok(step);
    }
    let min_prev = top_speed / SOLVER_M1_MIN_SPEED_DIV;
    if within_distance(
        prev_vel,
        SimVec2::ZERO,
        i128::from(min_prev.raw()).saturating_sub(1),
    ) {
        return Ok(step);
    }
    let next_pos = checked_vec_add(base_pos, step)?;
    let cur_vel = checked_vec_sub(next_pos, start_pos)?;
    let max_rev_spd = top_speed.saturating_mul(SOLVER_REVERSE_SPEED_CAP);
    if within_distance(cur_vel, SimVec2::ZERO, i128::from(max_rev_spd.raw()) + 1)
        || checked_dot(cur_vel, prev_vel)? >= SimScalar::ZERO
    {
        return Ok(step);
    }
    let p_dir = direction(prev_vel, SimVec2::ZERO)?;
    if p_dir == SimVec2::ZERO {
        return Ok(step);
    }
    let proj = checked_dot(cur_vel, p_dir)?;
    if proj >= SimScalar::ZERO {
        return Ok(step);
    }
    let perp_vec = checked_vec_sub(cur_vel, checked_vec_scale(p_dir, proj)?)?;
    let perp_len = distance(perp_vec, SimVec2::ZERO)?;
    let l1_safe = max_rev_spd.saturating_sub(perp_len);
    let cone_bound = (perp_len / SOLVER_REVERSE_CONE_SLOPE).max(l1_safe);
    let allowed_back = if near_wall {
        cone_bound.min(max_rev_spd)
    } else {
        cone_bound
    };
    if -proj > allowed_back {
        let clamped_vel = checked_vec_sub(perp_vec, checked_vec_scale(p_dir, allowed_back)?)?;
        let clamped_pos = checked_vec_add(start_pos, clamped_vel)?;
        step = checked_vec_sub(clamped_pos, base_pos)?;
    }
    Ok(step)
}

impl ContactSolver {
    /// Converts `self.horizon.accum` into damped `self.planned` steps and scaled `self.enemy_sums`.
    pub(super) fn plan_horizon_steps(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        let n = self.bodies.len();
        self.planned.clear();
        self.limits.clear();
        for slot in 0..n {
            let body = self.bodies[slot];
            let acc = self.horizon.accum[slot];
            if body.party.fixed || body.party.holding || acc.count == 0 {
                self.enemy_sums[slot] = SimVec2::ZERO;
                self.planned.push(None);
                continue;
            }
            let enemy_acc = self.horizon.enemy_accum[slot];
            let is_air = body.policy.layer != crate::movement::MovementLayer::Ground;
            let step_res = clamped_body_step_and_enemy(acc, enemy_acc, body.policy.radius, is_air)
                .and_then(|(raw_step, enemy_step)| {
                    if is_air || l1_raw(raw_step) <= SOLVER_SETTLED_STEP_MIN_L1 {
                        return Ok((raw_step, enemy_step));
                    }
                    let friend_raw = checked_vec_sub(raw_step, enemy_step)?;
                    if friend_raw == SimVec2::ZERO {
                        return Ok((raw_step, enemy_step));
                    }
                    let base_pos = checked_vec_add(body.position, enemy_step)?;
                    let bounded_friend = bound_friendly_horizon_step(
                        (base_pos, body.start),
                        self.held_by_terrain[slot],
                        self.horizon.top_speeds[slot],
                        self.horizon.prev_velocities[slot],
                        self.horizon.order_continuing[slot],
                        friend_raw,
                    )?;
                    Ok((checked_vec_add(bounded_friend, enemy_step)?, enemy_step))
                });
            match step_res {
                Ok((step, enemy_step)) => {
                    if l1_raw(step) <= SOLVER_SETTLED_STEP_MIN_L1 && enemy_step == SimVec2::ZERO {
                        self.enemy_sums[slot] = SimVec2::ZERO;
                        self.planned.push(None);
                    } else {
                        self.enemy_sums[slot] = enemy_step;
                        self.planned.push(Some(Ok(step)));
                    }
                }
                Err(source) => {
                    self.enemy_sums[slot] = SimVec2::ZERO;
                    self.planned.push(None);
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "horizon contact step",
                        source,
                    });
                }
            }
        }
    }

    /// Curves the friendly part of each ringed attacker's planned step onto its target circle when
    /// melee (`nudge.is_some()`) or when a 2D separation step would cross `[ring.min, ring.max]`.
    pub(super) fn keep_horizon_rings(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        self.wanted.clear();
        self.wanted.resize(self.bodies.len(), SimVec2::ZERO);
        for (slot, planned) in self.planned.iter_mut().enumerate() {
            let (Some(Ok(step)), Some(Some(ring))) = (*planned, self.rings.get(slot)) else {
                continue;
            };
            let (body, centre) = (&self.bodies[slot], &self.bodies[ring.target as usize]);
            let enemy = self.enemy_sums[slot];
            let kept = (|| -> Result<(SimVec2, SimVec2), MovementMathError> {
                let friend = checked_vec_sub(step, enemy)?;
                if friend == SimVec2::ZERO {
                    return Ok((friend, step));
                }
                let direct_end = checked_vec_add(body.position, friend)?;
                let same_class = body.policy.class.touches(centre.policy.class);
                let use_direct = (!same_class || body.party.nudge.is_none())
                    && in_band(direct_end, centre.position, *ring);
                let raw_adjusted = if use_direct {
                    friend
                } else {
                    ring_step(body.position, friend, centre.position)?
                };
                let base_pos = checked_vec_add(body.position, enemy)?;
                let adjusted_friend = bound_friendly_horizon_step(
                    (base_pos, body.start),
                    self.held_by_terrain[slot],
                    self.horizon.top_speeds[slot],
                    self.horizon.prev_velocities[slot],
                    self.horizon.order_continuing[slot],
                    raw_adjusted,
                )?;
                let pin_ref = if l1_raw(adjusted_friend) * SOLVER_RING_PIN_RATIO < l1_raw(friend) {
                    friend
                } else {
                    adjusted_friend
                };
                Ok((pin_ref, checked_vec_add(adjusted_friend, enemy)?))
            })();
            match kept {
                Ok((pin_ref, kept_step)) => {
                    self.wanted[slot] = pin_ref;
                    *planned = Some(Ok(kept_step));
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "horizon solver ring",
                    source,
                }),
            }
        }
    }

    /// Bounds `self.planned` by `E-2` and updates `self.horizon.held_by_enemy` (`A-2` transfer).
    fn bound_and_mark_held_by_enemy(&mut self, report: &mut impl FnMut(MovementInvariant)) -> bool {
        if self.enemy_pairs.is_empty() {
            return false;
        }
        self.horizon.pre_e2.clear();
        self.horizon
            .pre_e2
            .extend(self.planned.iter().map(|&p| planned_step(p)));
        self.bound_enemy_steps(report);
        let mut changed = false;
        for slot in 0..self.bodies.len() {
            let before = self.horizon.pre_e2[slot];
            if before == SimVec2::ZERO {
                continue;
            }
            let after = planned_step(self.planned[slot]);
            let blocked = refused_by_terrain(SimVec2::ZERO, Some(before), Some(after))
                && l1_raw(after) <= SOLVER_HELD_BY_ENEMY_MAX_L1;
            if blocked != self.horizon.held_by_enemy[slot] {
                self.horizon.held_by_enemy[slot] = blocked;
                changed = true;
            }
        }
        changed
    }

    /// Applies one averaged Jacobi iteration under `Horizon`: plans steps, curves rings, bounds
    /// enemy gap-closing (`E-2`), clamps weapon bands, rebuilds reach if short, and moves bodies.
    pub(super) fn apply_horizon_iteration(
        &mut self,
        (map_size, settings, done): ((u32, u32), SolverSettings, &mut SolveReport),
        (connected, terrain): (
            &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
            &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        ),
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let mut reached = false;
        let mut flag_changed = false;
        for _ in 0..REACH_ROUNDS {
            self.plan_horizon_steps(report);
            self.keep_horizon_rings(report);
            flag_changed |= self.bound_and_mark_held_by_enemy(report);
            self.keep_bands(report);
            let mut longest = 0_i128;
            for &p in &self.planned {
                longest = longest.max(l1_raw(planned_step(p)));
            }
            if !self.reach_is_short(longest) {
                reached = true;
                break;
            }
            self.rebuild_horizon_pairs(
                (map_size, settings),
                extra_reach_scalar(longest),
                false,
                connected,
                report,
            );
            done.rebuilds = done.rebuilds.saturating_add(1);
        }
        if !reached {
            return flag_changed;
        }
        self.clamp_wall_clipped_reversals(terrain, report);
        self.move_planned(terrain, report) || flag_changed
    }

    /// Re-bounds purely friendly diagonal steps whose sideways component would be clipped by a
    /// wall on the first contact iteration, preventing wall slides from turning into `180°`
    /// backward reversals (`corridor` `M1 == 0.00`).
    fn clamp_wall_clipped_reversals(
        &mut self,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) {
        for slot in 0..self.bodies.len() {
            if !self.horizon.order_continuing[slot]
                || self.held_by_terrain[slot]
                || self.enemy_sums[slot] != SimVec2::ZERO
            {
                continue;
            }
            let Some(Ok(step)) = self.planned[slot] else {
                continue;
            };
            let body = self.bodies[slot];
            let top_speed = self.horizon.top_speeds[slot];
            let prev_vel = self.horizon.prev_velocities[slot];
            let max_rev = top_speed.saturating_mul(SOLVER_REVERSE_SPEED_CAP);
            let res = (|| -> Result<Option<SimVec2>, MovementMathError> {
                let target = checked_vec_add(body.position, step)?;
                let cur_vel = checked_vec_sub(target, body.start)?;
                if within_distance(cur_vel, SimVec2::ZERO, i128::from(max_rev.raw()) + 1)
                    || checked_dot(cur_vel, prev_vel)? >= SimScalar::ZERO
                {
                    return Ok(None);
                }
                let p_dir = direction(prev_vel, SimVec2::ZERO)?;
                if p_dir == SimVec2::ZERO || -checked_dot(cur_vel, p_dir)? <= max_rev {
                    return Ok(None);
                }
                let Some(settled) = terrain(&body, target)? else {
                    return Ok(None);
                };
                if settled == target {
                    return Ok(None);
                }
                bound_friendly_horizon_step(
                    (body.position, body.start),
                    true,
                    top_speed,
                    prev_vel,
                    true,
                    step,
                )
                .map(Some)
            })();
            match res {
                Ok(Some(rebounded)) => {
                    self.planned[slot] = if l1_raw(rebounded) <= SOLVER_SETTLED_STEP_MIN_L1 {
                        None
                    } else {
                        Some(Ok(rebounded))
                    };
                }
                Ok(None) => {}
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "horizon wall reversal clamp",
                    source,
                }),
            }
        }
    }

    /// Builds a zero-sort CSR adjacency representation `(csr_offsets, csr_nbrs)` from
    /// `self.horizon.pairs`, returning `false` when no pair requires a Sub-Pass B clamp.
    // PERFORMANCE RATIONALE:
    // Why: Rebuilding `BodyGrid` and sorting neighbour `Vec`s for 400 bodies in Sub-Pass B cost
    //      hundreds of sorts and `connected` checks per tick even when no hard pair overlapped.
    // What: First scan `self.horizon.pairs` for any overlapping hard/enemy pair (early exit in
    //      O(pairs)); when active, build CSR slices in one forward pass over `self.horizon.pairs`.
    //      Because `pairs` is sorted lexicographically by `(id_a, id_b)` with `id_a < id_b`, a
    //      single linear scan visits every body's neighbours in strictly ascending `EntityId` order
    //      without sorting.
    // Trade-off: Two retained `Vec<u32>` slices (`csr_offsets`, `csr_nbrs`) in `HorizonSolverScratch`.
    fn build_subpass_b_csr(&mut self) -> bool {
        let n = self.bodies.len();
        let any_active = self.horizon.pairs.iter().any(|pair| {
            let (ia, ib) = (pair.a as usize, pair.b as usize);
            let (a, b) = (&self.bodies[ia], &self.bodies[ib]);
            let hard_or_enemy = a.party.owner != b.party.owner
                || a.party.fixed
                || b.party.fixed
                || a.party.holding
                || b.party.holding
                || a.party.push_priority != b.party.push_priority
                || self.horizon.follows[ia] == Some(b.id)
                || self.horizon.follows[ib] == Some(a.id);
            if !hard_or_enemy {
                return false;
            }
            let min_d = i128::from(a.policy.radius.saturating_add(b.policy.radius).raw()) - 1;
            within_distance(a.position, b.position, min_d)
        });
        if !any_active {
            return false;
        }
        self.horizon.csr_offsets.clear();
        self.horizon.csr_offsets.resize(n + 1, 0);
        for &HorizonPair { a, b, .. } in &self.horizon.pairs {
            self.horizon.csr_offsets[a as usize + 1] += 1;
            self.horizon.csr_offsets[b as usize + 1] += 1;
        }
        for i in 1..=n {
            self.horizon.csr_offsets[i] += self.horizon.csr_offsets[i - 1];
        }
        let total = self.horizon.csr_offsets[n] as usize;
        self.horizon.csr_nbrs.clear();
        self.horizon.csr_nbrs.resize(total, 0);
        self.horizon.csr_write.clear();
        self.horizon
            .csr_write
            .extend_from_slice(&self.horizon.csr_offsets[..n]);
        for &HorizonPair { a, b, .. } in &self.horizon.pairs {
            let wa = &mut self.horizon.csr_write[a as usize];
            self.horizon.csr_nbrs[*wa as usize] = b;
            *wa += 1;
            let wb = &mut self.horizon.csr_write[b as usize];
            self.horizon.csr_nbrs[*wb as usize] = a;
            *wb += 1;
        }
        true
    }

    /// Runs the single end-of-solve pure-Jacobi unilateral anti-tunneling clamp (`Sub-Pass B`).
    pub(super) fn run_horizon_subpass_b(
        &mut self,
        (map_size, settings, done): ((u32, u32), SolverSettings, &mut SolveReport),
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        if !self.build_subpass_b_csr() {
            return false;
        }
        let n = self.bodies.len();
        self.horizon.pre_pos.clear();
        self.horizon
            .pre_pos
            .extend(self.bodies.iter().map(|b| b.position));
        self.planned.clear();
        self.limits.clear();
        let mut longest = 0_i128;

        for slot_i in 0..n {
            let body_i = self.bodies[slot_i];
            if body_i.ghost || body_i.party.fixed || body_i.party.holding {
                self.planned.push(None);
                continue;
            }
            let cur_i = self.compute_body_hard_clamp(slot_i, report);
            match checked_vec_sub(cur_i, self.horizon.pre_pos[slot_i]) {
                Ok(step) if step != SimVec2::ZERO => {
                    longest = longest.max(l1_raw(step));
                    self.planned.push(Some(Ok(step)));
                }
                Ok(_) => self.planned.push(None),
                Err(source) => {
                    report(MovementInvariant::Arithmetic {
                        entity: body_i.id,
                        operation: "horizon hard clamp delta",
                        source,
                    });
                    self.planned.push(None);
                }
            }
        }
        if longest == 0 {
            return false;
        }
        if self.reach_is_short(longest) {
            self.rebuild_horizon_pairs(
                (map_size, settings),
                extra_reach_scalar(longest),
                false,
                connected,
                report,
            );
            done.rebuilds = done.rebuilds.saturating_add(1);
        }
        if !self.enemy_pairs.is_empty() {
            self.bound_enemy_steps(report);
        }
        self.apply_subpass_b_targets(terrain, report)
    }

    /// Computes one body's unclamped target position from its CSR neighbours in `pre_pos`.
    fn compute_body_hard_clamp(
        &self,
        slot_i: usize,
        report: &mut impl FnMut(MovementInvariant),
    ) -> SimVec2 {
        let body_i = self.bodies[slot_i];
        let from_i = self.horizon.pre_pos[slot_i];
        let mut cur_i = from_i;
        let mut touched_enemy = false;
        let start = self.horizon.csr_offsets[slot_i] as usize;
        let end = self.horizon.csr_offsets[slot_i + 1] as usize;
        let leader_i = self.horizon.follows[slot_i];
        let step_i = self.horizon.committed_steps[slot_i];
        for &nbr_u32 in &self.horizon.csr_nbrs[start..end] {
            let slot_j = nbr_u32 as usize;
            let body_j = self.bodies[slot_j];
            let step_j = self.horizon.committed_steps[slot_j];
            match clamp_against_neighbour(
                (&body_i, step_i, leader_i),
                cur_i,
                (&body_j, step_j),
                self.horizon.pre_pos[slot_j],
            ) {
                Ok(next_i) => {
                    if next_i != cur_i && body_i.party.owner != body_j.party.owner {
                        touched_enemy = true;
                    }
                    cur_i = next_i;
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body_i.id,
                    operation: "horizon hard clamp",
                    source,
                }),
            }
        }
        if !touched_enemy && cur_i != from_i {
            let bound_res = checked_vec_sub(cur_i, from_i)
                .and_then(|delta| {
                    bound_friendly_horizon_step(
                        (from_i, body_i.start),
                        self.held_by_terrain[slot_i],
                        self.horizon.top_speeds[slot_i],
                        self.horizon.prev_velocities[slot_i],
                        self.horizon.order_continuing[slot_i],
                        delta,
                    )
                })
                .and_then(|bounded| checked_vec_add(from_i, bounded));
            match bound_res {
                Ok(pos) => cur_i = pos,
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body_i.id,
                    operation: "horizon hard clamp bound",
                    source,
                }),
            }
        }
        cur_i
    }

    /// Settles `Sub-Pass B` bounded steps onto terrain in two order-independent passes
    /// (non-ringed bodies first, snapshotting `self.centres`, then ringed bodies), resolving `S13`
    /// wall-body pinches while enforcing `closes_too_far` (`E-2`) and `band_admits` (`H-1b`).
    fn apply_subpass_b_targets(
        &mut self,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let mut any_moved = false;
        let n = self.bodies.len();
        for slot_i in 0..n {
            if self.rings.get(slot_i).copied().flatten().is_none() {
                any_moved |= self.settle_one_subpass_b_body(slot_i, None, terrain, report);
            }
        }
        self.centres.clear();
        self.centres.resize(n, SimVec2::ZERO);
        for slot_i in 0..n {
            if let Some(ring) = self.rings.get(slot_i).copied().flatten() {
                self.centres[slot_i] = self.bodies[ring.target as usize].position;
            }
        }
        for slot_i in 0..n {
            if let Some(ring) = self.rings.get(slot_i).copied().flatten() {
                let centres = [
                    self.centres[slot_i],
                    self.horizon.pre_pos[ring.target as usize],
                ];
                any_moved |=
                    self.settle_one_subpass_b_body(slot_i, Some((ring, centres)), terrain, report);
            }
        }
        any_moved
    }

    fn settle_one_subpass_b_body(
        &mut self,
        slot_i: usize,
        ring_check: Option<(super::Ring, [SimVec2; 2])>,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let Some(Ok(step)) = self.planned[slot_i] else {
            return false;
        };
        if step == SimVec2::ZERO {
            return false;
        }
        let body_i = self.bodies[slot_i];
        let from = self.horizon.pre_pos[slot_i];
        let res = (|| -> Result<Option<SimVec2>, MovementMathError> {
            let clamped = checked_vec_add(from, step)?;
            let Some(mut settled) = terrain(&body_i, clamped)? else {
                return Ok(None);
            };
            if settled != clamped {
                settled = self.resolve_wall_body_pinch(slot_i, clamped, settled, terrain)?;
            }
            if settled != clamped && closes_too_far(&self.limits, slot_i, from, settled)? {
                return Ok(None);
            }
            if let Some((ring, centres)) = ring_check {
                if !centres.iter().all(|&c| band_admits(from, settled, c, ring)) {
                    return Ok(None);
                }
            }
            Ok(Some(settled))
        })();
        match res {
            Ok(Some(settled)) if settled != body_i.position => {
                self.bodies[slot_i].position = settled;
                true
            }
            Ok(_) => false,
            Err(source) => {
                report(MovementInvariant::Arithmetic {
                    entity: body_i.id,
                    operation: "horizon hard clamp pinch",
                    source,
                });
                false
            }
        }
    }

    /// Slides `settled` along the wall tangent when a wall-clamp cancelled the inward component of
    /// an unpushable body's hard clamp (`S13` plug-plus-wall pinch).
    fn resolve_wall_body_pinch(
        &self,
        slot_i: usize,
        clamped: SimVec2,
        mut settled: SimVec2,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
    ) -> Result<SimVec2, MovementMathError> {
        let wall_n = direction(settled, clamped)?;
        if wall_n == SimVec2::ZERO {
            return Ok(settled);
        }
        let body_i = &self.bodies[slot_i];
        let follows_i = self.horizon.follows[slot_i];
        let start = self.horizon.csr_offsets[slot_i] as usize;
        let end = self.horizon.csr_offsets[slot_i + 1] as usize;
        for &nbr_u32 in &self.horizon.csr_nbrs[start..end] {
            let slot_j = nbr_u32 as usize;
            let body_j = &self.bodies[slot_j];
            if !is_unilaterally_hard(body_i, follows_i, body_j) {
                continue;
            }
            let pos_j = self.horizon.pre_pos[slot_j];
            let min_d = body_i.policy.radius.saturating_add(body_j.policy.radius);
            let d = distance(settled, pos_j)?;
            if d >= min_d {
                continue;
            }
            let mut tang = SimVec2::new(-wall_n.y, wall_n.x);
            let snap_dir = match direction(body_i.start, body_j.start) {
                Ok(dir) => dir,
                Err(_) => direction(settled, pos_j)?,
            };
            if checked_dot(snap_dir, tang)? < SimScalar::ZERO {
                tang = -tang;
            }
            let rel = checked_vec_sub(settled, pos_j)?;
            let b_proj = checked_dot(rel, tang)?;
            let min_sq = min_d
                .checked_mul(min_d)
                .ok_or(MovementMathError::Unrepresentable)?;
            let d_sq = d.checked_mul(d).ok_or(MovementMathError::Unrepresentable)?;
            let b_sq = b_proj
                .checked_mul(b_proj)
                .ok_or(MovementMathError::Unrepresentable)?;
            let perp_sq = d_sq.saturating_sub(b_sq).max(SimScalar::ZERO);
            if perp_sq >= min_sq {
                continue;
            }
            let target_along = (min_sq - perp_sq)
                .sqrt()
                .map_err(|_| MovementMathError::Unrepresentable)?
                .saturating_add(SOLVER_WALL_PINCH_SLACK);
            let slide = target_along.saturating_sub(b_proj);
            if slide <= SimScalar::ZERO {
                continue;
            }
            let cand = checked_vec_add(settled, checked_vec_scale(tang, slide)?)?;
            if let Some(admitted) = terrain(body_i, cand)? {
                settled = admitted;
            }
        }
        Ok(settled)
    }
}

/// Whether `body_j` unilaterally blocks `body_i` in Sub-Pass B.
fn is_unilaterally_hard(
    body_i: &SolverBody,
    follows_i: Option<EntityId>,
    body_j: &SolverBody,
) -> bool {
    if body_j.party.fixed || body_j.party.holding {
        return true;
    }
    if body_j.party.owner == body_i.party.owner {
        (body_j.party.push_priority > body_i.party.push_priority || follows_i == Some(body_j.id))
            && !body_j.party.moving
    } else {
        !body_i.party.engaged
            && body_i.position != body_i.start
            && (body_j.party.engaged || body_j.position == body_j.start)
    }
}

/// Applies one unilateral or symmetric-enemy anti-tunneling clamp on `cur_i` against `pos_j`.
fn clamp_against_neighbour(
    (body_i, step_i, follows_i): (&SolverBody, SimVec2, Option<EntityId>),
    cur_i: SimVec2,
    (body_j, step_j): (&SolverBody, SimVec2),
    pos_j: SimVec2,
) -> Result<SimVec2, MovementMathError> {
    let min_d = body_i.policy.radius.saturating_add(body_j.policy.radius);
    let d = distance(cur_i, pos_j)?;
    if d >= min_d {
        return Ok(cur_i);
    }
    let j_immov = body_j.party.fixed || body_j.party.holding;
    let (unilateral, active) = if j_immov {
        (true, true)
    } else if body_j.party.owner != body_i.party.owner {
        let i_still =
            body_i.party.engaged || (body_i.position == body_i.start && step_i == SimVec2::ZERO);
        let j_still =
            body_j.party.engaged || (body_j.position == body_j.start && step_j == SimVec2::ZERO);
        if i_still {
            (false, false)
        } else if j_still {
            (true, true)
        } else {
            (false, true)
        }
    } else {
        let holds_line = is_unilaterally_hard(body_i, follows_i, body_j);
        (holds_line, holds_line)
    };
    if !active {
        return Ok(cur_i);
    }
    let cur_diff = checked_vec_sub(cur_i, pos_j)?;
    let snap_n = match direction(body_i.start, body_j.start) {
        Ok(dir) => dir,
        Err(_) => direction(cur_i, pos_j)?,
    };
    let use_cur =
        d > min_d * SOLVER_ANTITUNNEL_RATIO && checked_dot(cur_diff, snap_n)? >= SimScalar::ZERO;
    let (n, raw_pen) = if use_cur {
        (direction(cur_i, pos_j)?, min_d - d)
    } else {
        let fallback_n = if snap_n != SimVec2::ZERO {
            snap_n
        } else if body_i.id < body_j.id {
            -SimVec2::X_AXIS
        } else {
            SimVec2::X_AXIS
        };
        let proj = checked_dot(cur_diff, fallback_n)?;
        (fallback_n, (min_d - proj).max(SimScalar::ZERO))
    };
    let pen = if unilateral {
        raw_pen
    } else {
        raw_pen * SimScalar::HALF
    };
    checked_vec_add(cur_i, checked_vec_scale(n, pen)?)
}

#[cfg(test)]
mod tests {
    use super::super::horizon_pass::WideAccum;
    use super::super::horizon_primitives::flag_readers;
    use super::*;
    use crate::movement::solver::{BodyStep, ContactParty, Ring};
    use crate::movement::{MotionPolicy, MovementLayer};
    use sim_types::{CollisionClass, PlayerId};

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn pt(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    fn make_body(
        (id, owner, prio): (u32, u8, u8),
        (holding, engaged): (bool, bool),
        (start, position): (SimVec2, SimVec2),
        radius: SimScalar,
    ) -> SolverBody {
        SolverBody {
            id: EntityId(id),
            party: ContactParty {
                owner: PlayerId(owner),
                push_priority: prio,
                fixed: false,
                holding,
                engaged,
                idle: false,
                moving: position != start,
                nudge: None,
            },
            policy: MotionPolicy {
                layer: MovementLayer::Ground,
                radius,
                terrain: radius,
                class: CollisionClass::GROUND,
            },
            start,
            position,
            ghost: false,
        }
    }

    #[test]
    fn bound_friendly_horizon_step_applies_open_ground_cone_and_near_wall_cap(
    ) -> Result<(), MovementMathError> {
        let start = pt(10, 1, 10, 1);
        let top_speed = s(1, 4);
        let prev_vel = pt(1, 4, 0, 1);
        let diag_back = pt(-1, 4, 1, 4);

        let open = bound_friendly_horizon_step(
            (start, start),
            false,
            top_speed,
            prev_vel,
            true,
            diag_back,
        )?;
        // Lateral component `y = 0.25` is preserved 100%, backward `x` bounded to `-perp / 2 = -0.125`.
        assert_eq!(open.y, s(1, 4));
        assert!(open.x >= -s(126, 1000) && open.x <= -s(124, 1000));

        let near_wall = bound_friendly_horizon_step(
            (start, start),
            true,
            top_speed,
            prev_vel,
            true,
            diag_back,
        )?;
        let max_rev = top_speed.saturating_mul(SOLVER_REVERSE_SPEED_CAP);
        assert!(-near_wall.x <= max_rev + SimScalar::from_raw(4));
        Ok(())
    }

    #[test]
    fn keep_horizon_rings_curves_melee_allows_ranged_interior_and_skips_disjoint_class(
    ) -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
        let centre = pt(10, 1, 10, 1);
        let melee_pos = pt(9, 1, 10, 1);
        let ranged_pos = pt(6, 1, 10, 1);
        let tall_pos = pt(9, 1, 10, 1);

        let mut melee = make_body((2, 0, 10), (false, true), (melee_pos, melee_pos), s(3, 8));
        melee.party.nudge = Some(-SimVec2::X_AXIS);
        let ranged = make_body((3, 0, 10), (false, true), (ranged_pos, ranged_pos), s(3, 8));
        let mut tall = make_body((4, 0, 10), (false, true), (tall_pos, tall_pos), s(3, 8));
        tall.party.nudge = Some(-SimVec2::X_AXIS);
        tall.policy.class = CollisionClass::AIR;

        solver.bodies = vec![
            make_body((1, 1, 10), (true, false), (centre, centre), s(1, 2)),
            melee,
            ranged,
            tall,
        ];
        solver.rings = vec![
            None,
            Some(Ring {
                target: 0,
                min: SimScalar::ZERO,
                max: s(12, 10),
            }),
            Some(Ring {
                target: 0,
                min: SimScalar::ZERO,
                max: s(5, 1),
            }),
            Some(Ring {
                target: 0,
                min: SimScalar::ZERO,
                max: s(2, 1),
            }),
        ];
        solver.enemy_sums = vec![SimVec2::ZERO; 4];
        solver.held_by_terrain = vec![false; 4];
        solver.horizon.top_speeds = vec![s(1, 8); 4];
        solver.horizon.prev_velocities = vec![SimVec2::ZERO; 4];
        solver.horizon.order_continuing = vec![false; 4];
        let radial_in = pt(1, 5, 1, 5);
        solver.planned = vec![
            None,
            Some(Ok(radial_in)),
            Some(Ok(radial_in)),
            Some(Ok(radial_in)),
        ];
        let mut faults = Vec::new();
        solver.keep_horizon_rings(&mut |f| faults.push(f));
        assert!(faults.is_empty(), "{faults:?}");

        let melee_end = checked_vec_add(melee_pos, planned_step(solver.planned[1]))?;
        let d_melee = distance(melee_end, centre)?;
        assert!(d_melee >= s(99, 100) && d_melee <= SimScalar::ONE);
        assert_eq!(planned_step(solver.planned[2]), radial_in);
        assert_eq!(planned_step(solver.planned[3]), radial_in);
        Ok(())
    }

    #[test]
    fn clamp_wall_clipped_reversals_rebounds_diagonal_step_clipped_by_wall() {
        let mut solver = ContactSolver::default();
        let start = pt(10, 1, 10, 1);
        solver.bodies = vec![make_body(
            (1, 0, 10),
            (false, false),
            (start, start),
            s(1, 2),
        )];
        solver.held_by_terrain = vec![false];
        solver.enemy_sums = vec![SimVec2::ZERO];
        solver.horizon.top_speeds = vec![s(1, 4)];
        solver.horizon.prev_velocities = vec![pt(1, 4, 0, 1)];
        solver.horizon.order_continuing = vec![true];
        solver.planned = vec![Some(Ok(pt(-12, 100, 24, 100)))];

        let mut faults = Vec::new();
        solver.clamp_wall_clipped_reversals(
            &mut |_, target| Ok(Some(SimVec2::new(target.x, start.y))),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "{faults:?}");
        let max_rev = s(1, 4).saturating_mul(SOLVER_REVERSE_SPEED_CAP);
        let step = planned_step(solver.planned[0]);
        assert!(-step.x <= max_rev + SimScalar::from_raw(4));
    }

    #[test]
    fn build_subpass_b_csr_exits_when_inactive_and_orders_neighbours_by_entity_id() {
        let mut solver = ContactSolver::default();
        let p0 = pt(10, 1, 10, 1);
        let p1 = pt(106, 10, 10, 1);
        let p2 = pt(103, 10, 105, 10);
        // Bodies stored out of EntityId order (slot 0 = id 30, slot 1 = id 10, slot 2 = id 20).
        solver.bodies = vec![
            make_body((30, 0, 10), (false, false), (p0, p0), s(1, 2)),
            make_body((10, 0, 10), (false, false), (p1, p1), s(1, 2)),
            make_body((20, 0, 10), (false, false), (p2, p2), s(1, 2)),
        ];
        solver.horizon.follows = vec![None; 3];
        solver.horizon.pairs = vec![
            HorizonPair {
                a: 1,
                b: 2,
                id_key: (EntityId(10), EntityId(20)),
                cached_at: (0, 0),
                cached_held: (false, false),
                cached: None,
            },
            HorizonPair {
                a: 1,
                b: 0,
                id_key: (EntityId(10), EntityId(30)),
                cached_at: (0, 0),
                cached_held: (false, false),
                cached: None,
            },
            HorizonPair {
                a: 2,
                b: 0,
                id_key: (EntityId(20), EntityId(30)),
                cached_at: (0, 0),
                cached_held: (false, false),
                cached: None,
            },
        ];
        assert!(
            !solver.build_subpass_b_csr(),
            "equal-priority friendly pairs skip Sub-Pass B CSR"
        );

        solver.bodies[0].party.holding = true;
        assert!(solver.build_subpass_b_csr());
        let start = solver.horizon.csr_offsets[0] as usize;
        let end = solver.horizon.csr_offsets[1] as usize;
        let nbr_ids: Vec<EntityId> = solver.horizon.csr_nbrs[start..end]
            .iter()
            .map(|&idx| solver.bodies[idx as usize].id)
            .collect();
        assert_eq!(nbr_ids, vec![EntityId(10), EntityId(20)]);
    }

    #[test]
    fn clamp_against_neighbour_and_resolve_wall_body_pinch_slide_along_wall(
    ) -> Result<(), MovementMathError> {
        let holder_pos = pt(10, 1, 10, 1);
        let mover_start = pt(92, 10, 102, 10);
        let mover_cur = pt(96, 10, 101, 10);
        let holder = make_body((1, 0, 10), (true, false), (holder_pos, holder_pos), s(1, 2));
        let mover = make_body(
            (2, 0, 10),
            (false, false),
            (mover_start, mover_cur),
            s(1, 2),
        );
        let clamped = clamp_against_neighbour(
            (&mover, pt(4, 10, -1, 10), None),
            mover_cur,
            (&holder, SimVec2::ZERO),
            holder_pos,
        )?;
        assert!(distance(clamped, holder_pos)? >= SimScalar::ONE - SimScalar::from_raw(32));

        let mut solver = ContactSolver {
            bodies: vec![holder, mover],
            steps: vec![BodyStep::default(); 2],
            ..ContactSolver::default()
        };
        solver.horizon.follows = vec![None; 2];
        solver.horizon.pre_pos = vec![holder_pos, mover_cur];
        solver.horizon.csr_offsets = vec![0, 1, 2];
        solver.horizon.csr_nbrs = vec![1, 0];

        // Wall at `x >= 9.6` clips the `-x` push of `clamped` back to `x = 9.6`, pinching `mover`
        // between the wall and `holder`; `resolve_wall_body_pinch` slides `mover` `+y` clear of `holder`.
        let wall_clipped = SimVec2::new(s(96, 10), clamped.y);
        let unpinched =
            solver.resolve_wall_body_pinch(1, clamped, wall_clipped, &mut |_, cand| {
                Ok(Some(SimVec2::new(cand.x.max(s(96, 10)), cand.y)))
            })?;
        assert!(
            distance(unpinched, holder_pos)? >= SimScalar::ONE,
            "slid tangentially along wall out of overlap: {unpinched:?}"
        );
        Ok(())
    }

    /// A friendly step back and to the side, against last tick's velocity `(1/4, 0)`: the
    /// open-ground cone keeps more of its backward part than the near-wall cap does.
    fn diag_back_mover(start: SimVec2) -> ContactSolver {
        let mut solver = ContactSolver {
            bodies: vec![make_body(
                (1, 0, 10),
                (false, false),
                (start, start),
                s(1, 2),
            )],
            enemy_sums: vec![SimVec2::ZERO],
            ..ContactSolver::default()
        };
        solver.horizon.top_speeds = vec![s(1, 4)];
        solver.horizon.prev_velocities = vec![pt(1, 4, 0, 1)];
        solver.horizon.order_continuing = vec![true];
        solver
    }

    /// Plan §15.1 item 1: `plan_horizon_steps`'s near-wall reversal bound reads
    /// `held_by_terrain` (a wall the body cannot leave), not `D-H7l`'s `held`.
    #[test]
    fn plan_horizon_steps_bounds_reversal_by_terrain_not_by_held() {
        let outcomes = flag_readers::outcomes(
            &[0],
            || {
                let mut solver = diag_back_mover(pt(10, 1, 10, 1));
                solver.horizon.accum = vec![WideAccum {
                    dx: i128::from(s(-1, 1).raw()),
                    dy: i128::from(s(1, 1).raw()),
                    count: 1,
                }];
                solver.horizon.enemy_accum = vec![(0, 0)];
                solver
            },
            |solver| {
                let mut faults = Vec::new();
                solver.plan_horizon_steps(&mut |f| faults.push(f));
                assert!(faults.is_empty(), "{faults:?}");
                planned_step(solver.planned[0])
            },
        );
        flag_readers::assert_reads_terrain(&outcomes);
    }

    /// Plan §15.1 item 1: `keep_horizon_rings`'s near-wall reversal bound reads
    /// `held_by_terrain`, not `held`.
    #[test]
    fn keep_horizon_rings_bounds_reversal_by_terrain_not_by_held() {
        let (centre, ranged) = (pt(10, 1, 10, 1), pt(6, 1, 10, 1));
        let outcomes = flag_readers::outcomes(
            &[1],
            || {
                let mut solver = diag_back_mover(ranged);
                solver.bodies.insert(
                    0,
                    make_body((2, 1, 10), (true, false), (centre, centre), s(1, 2)),
                );
                solver.rings = vec![
                    None,
                    Some(Ring {
                        target: 0,
                        min: SimScalar::ZERO,
                        max: s(5, 1),
                    }),
                ];
                solver.enemy_sums = vec![SimVec2::ZERO; 2];
                solver.horizon.top_speeds = vec![s(1, 4); 2];
                solver.horizon.prev_velocities = vec![SimVec2::ZERO, pt(1, 4, 0, 1)];
                solver.horizon.order_continuing = vec![false, true];
                solver.planned = vec![None, Some(Ok(pt(-1, 4, 1, 4)))];
                solver
            },
            |solver| {
                let mut faults = Vec::new();
                solver.keep_horizon_rings(&mut |f| faults.push(f));
                assert!(faults.is_empty(), "{faults:?}");
                planned_step(solver.planned[1])
            },
        );
        flag_readers::assert_reads_terrain(&outcomes);
    }

    /// Plan §15.1 item 1: Sub-Pass B's near-wall reversal bound on a hard clamp
    /// (`compute_body_hard_clamp`) reads `held_by_terrain`, not `held`.
    #[test]
    fn subpass_b_bounds_reversal_by_terrain_not_by_held() {
        let (from, holder) = (pt(10, 1, 10, 1), pt(105, 10, 96, 10));
        let outcomes = flag_readers::outcomes(
            &[0],
            || {
                let mut solver = diag_back_mover(from);
                solver.bodies.push(make_body(
                    (2, 0, 10),
                    (true, false),
                    (holder, holder),
                    s(1, 2),
                ));
                solver.steps = vec![BodyStep::default(); 2];
                solver.horizon.follows = vec![None; 2];
                solver.horizon.committed_steps = vec![SimVec2::ZERO; 2];
                solver.horizon.top_speeds = vec![s(1, 4); 2];
                solver.horizon.prev_velocities = vec![pt(1, 4, 0, 1), SimVec2::ZERO];
                solver.horizon.order_continuing = vec![true, false];
                solver.horizon.pre_pos = vec![from, holder];
                solver.horizon.csr_offsets = vec![0, 1, 2];
                solver.horizon.csr_nbrs = vec![1, 0];
                solver
            },
            |solver| {
                let mut faults = Vec::new();
                let pos = solver.compute_body_hard_clamp(0, &mut |f| faults.push(f));
                assert!(faults.is_empty(), "{faults:?}");
                pos
            },
        );
        flag_readers::assert_reads_terrain(&outcomes);
    }

    /// Plan §15.1 item 1: `clamp_wall_clipped_reversals` skips a body a wall already holds
    /// (`held_by_terrain`); a body held only by an enemy limit or its band (`held`) is still
    /// re-bounded.
    #[test]
    fn clamp_wall_clipped_reversals_skips_by_terrain_not_by_held() {
        let start = pt(10, 1, 10, 1);
        let outcomes = flag_readers::outcomes(
            &[0],
            || {
                let mut solver = diag_back_mover(start);
                solver.planned = vec![Some(Ok(pt(-12, 100, 24, 100)))];
                solver
            },
            |solver| {
                let mut faults = Vec::new();
                solver.clamp_wall_clipped_reversals(
                    &mut |_, target| Ok(Some(SimVec2::new(target.x, start.y))),
                    &mut |f| faults.push(f),
                );
                assert!(faults.is_empty(), "{faults:?}");
                planned_step(solver.planned[0])
            },
        );
        flag_readers::assert_reads_terrain(&outcomes);
    }
}
