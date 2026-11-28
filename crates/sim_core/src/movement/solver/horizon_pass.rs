//! Hierarchical push-priority Jacobi relaxation, lateral lane-parting, and pure-Jacobi unilateral
//! anti-tunneling clamp (`MovementPipeline::Horizon`, plan
//! `docs/plans/2026-11-28-unified-crowd-horizon.md` WP4).
//!
//! # Responsibility
//! Implements [`ContactSolver::solve_horizon`], resolving body-body and body-terrain contacts in
//! two deterministic, order-independent sub-passes:
//! - **Sub-Pass A:** Canonical `(low_id, high_id)` Jacobi relaxation in wide `i128` accumulators
//!   implementing the full SC1 + SC2 push-priority matrix (`D-4`), perpendicular lateral
//!   lane-parting on lower-priority and idle friendly bodies (`it < 6`), and `B-220` terrain-held
//!   share transfer.
//! - **Sub-Pass B:** Pure-Jacobi unilateral hard clamp reading strictly from a frozen `pre_pos`
//!   snapshot with `EntityId`-sorted neighbours and tick-start `start` orientation guard (`S13`),
//!   followed by `terrain_step` (`settle_on_terrain`).
//!
//! # How it fits
//! Invoked by `SimWorld::solve_contacts` whenever `contact.pipeline.runs_horizon()`, leaving the
//! historical `Solver` and `Gated` paths in [`super`] completely unchanged.
//!
//! # Invariants
//! - Exact permutation invariance (`PermDiff == 0`): pair visitation is sorted by canonical
//!   `(EntityId, EntityId)` and neighbour clamps sort by `EntityId` over `pre_pos`.
//! - `HoldPosition` and fixed bodies receive zero displacement (`0` raw units) in both sub-passes,
//!   regardless of the pusher's `push_priority`.
//! - Zero floating-point arithmetic and zero per-tick heap allocations in steady state.

use super::{
    ContactSolver, MovementInvariant, MovementMathError, SolveReport, SolverBody, SolverSettings,
    PAIR_SLACK,
};
use crate::movement::math::{
    checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction, distance,
    within_distance,
};
use sim_types::{EntityId, SimScalar, SimVec2};

/// Number of outer Jacobi relaxation iterations in `solve_horizon`.
const HORIZON_JACOBI_ITERATIONS: u8 = 12;

/// Number of initial iterations applying perpendicular lateral lane-parting impulses.
const LATERAL_PARTING_ITERATIONS: u8 = 6;

/// Canonical pair of body indices where `bodies[a].id < bodies[b].id`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HorizonPair {
    a: u32,
    b: u32,
    id_key: (EntityId, EntityId),
}

/// Exact wide accumulator per body slot within one Jacobi iteration.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WideAccum {
    dx: i128,
    dy: i128,
    count: u32,
}

/// Retained buffers for [`ContactSolver::solve_horizon`].
#[derive(Debug, Default)]
pub(crate) struct HorizonSolverScratch {
    /// Each body's effective top speed in world units per tick, parallel to `ContactSolver::bodies`.
    pub top_speeds: Vec<SimScalar>,
    /// Optional `Follow` leader entity per body slot, parallel to `ContactSolver::bodies`.
    pub follows: Vec<Option<EntityId>>,
    /// Optional `(target_pos, max_reach)` for `D-δ` melee attackers nudged along their ring.
    pub melee_rings: Vec<Option<(SimVec2, SimScalar)>>,
    /// Committed Phase 5 step `position - start` per body slot.
    committed_steps: Vec<SimVec2>,
    /// Canonical pairs within `r_a + r_b + PAIR_SLACK`, sorted by `(id_a, id_b)`.
    pairs: Vec<HorizonPair>,
    /// Wide `i128` accumulators per body slot.
    accum: Vec<WideAccum>,
    /// Frozen positions at the start of a Sub-Pass B unilateral clamp.
    pre_pos: Vec<SimVec2>,
    /// Candidate neighbour slots for one body in Sub-Pass B, sorted by `EntityId`.
    sorted_nbrs: Vec<usize>,
}

/// Pairwise share decision `(w_a, w_b)` in parts of `100`, plus whether either body parts the other.
#[derive(Clone, Copy)]
struct PairAction {
    w_a: i128,
    w_b: i128,
    a_parts_b: bool,
    b_parts_a: bool,
    transferred: bool,
}

/// Shares `(w_a, w_b)` in parts of `100` for an enemy pair `(a, b)`.
fn enemy_pair_action(
    a: &SolverBody,
    b: &SolverBody,
    (step_a, step_b): (SimVec2, SimVec2),
) -> Result<PairAction, MovementMathError> {
    let plain = |w_a, w_b| PairAction {
        w_a,
        w_b,
        a_parts_b: false,
        b_parts_a: false,
        transferred: false,
    };
    let a_immov = a.party.fixed || a.party.holding;
    let b_immov = b.party.fixed || b.party.holding;
    if a_immov && b_immov {
        return Ok(plain(0, 0));
    }
    if a_immov {
        return Ok(plain(0, 100));
    }
    if b_immov {
        return Ok(plain(100, 0));
    }
    if a.party.engaged && b.party.engaged {
        return Ok(plain(50, 50));
    }
    if a.party.engaged {
        return Ok(plain(0, 100));
    }
    if b.party.engaged {
        return Ok(plain(100, 0));
    }
    let spd_a = distance(step_a, SimVec2::ZERO)?;
    let spd_b = distance(step_b, SimVec2::ZERO)?;
    let sum = spd_a.saturating_add(spd_b);
    if sum <= SimScalar::EPSILON {
        return Ok(plain(50, 50));
    }
    let w_a = (i128::from(spd_a.raw()) * 100 / i128::from(sum.raw())).clamp(0, 100);
    Ok(plain(w_a, 100 - w_a))
}

/// Computes `D-4` shares `(w_a, w_b)` in parts of `100` and lateral-parting flags for `(a, b)`.
fn horizon_pair_action(
    a: &SolverBody,
    b: &SolverBody,
    (step_a, step_b): (SimVec2, SimVec2),
    (held_a, held_b): (bool, bool),
    (follows_a, follows_b): (Option<EntityId>, Option<EntityId>),
    moving_friends_push: bool,
) -> Result<PairAction, MovementMathError> {
    if a.party.owner != b.party.owner {
        return enemy_pair_action(a, b, (step_a, step_b));
    }
    let a_immov = a.party.fixed || a.party.holding;
    let b_immov = b.party.fixed || b.party.holding;
    let plain = |w_a, w_b| PairAction {
        w_a,
        w_b,
        a_parts_b: false,
        b_parts_a: false,
        transferred: false,
    };
    if a_immov && b_immov {
        return Ok(plain(0, 0));
    }
    if a_immov {
        return Ok(plain(0, 100));
    }
    if b_immov {
        return Ok(plain(100, 0));
    }
    if held_a && !held_b {
        return Ok(PairAction {
            transferred: true,
            ..plain(0, 100)
        });
    }
    if held_b && !held_a {
        return Ok(PairAction {
            transferred: true,
            ..plain(100, 0)
        });
    }
    if follows_a == Some(b.id) && !b.party.moving {
        return Ok(plain(100, 0));
    }
    if follows_b == Some(a.id) && !a.party.moving {
        return Ok(plain(0, 100));
    }
    if a.party.push_priority > b.party.push_priority {
        return Ok(PairAction {
            a_parts_b: true,
            ..plain(8, 92)
        });
    }
    if b.party.push_priority > a.party.push_priority {
        return Ok(PairAction {
            b_parts_a: true,
            ..plain(92, 8)
        });
    }
    if a.party.engaged && b.party.engaged {
        return Ok(plain(0, 0));
    }
    let a_firm = a.party.engaged && a.party.nudge.is_none();
    let b_firm = b.party.engaged && b.party.nudge.is_none();
    if a_firm {
        return Ok(plain(0, 100));
    }
    if b_firm {
        return Ok(plain(100, 0));
    }
    if a.party.nudge.is_some() || b.party.nudge.is_some() {
        return Ok(plain(50, 50));
    }
    if a.party.idle && b.party.moving {
        return Ok(PairAction {
            b_parts_a: true,
            ..plain(88, 12)
        });
    }
    if b.party.idle && a.party.moving {
        return Ok(PairAction {
            a_parts_b: true,
            ..plain(12, 88)
        });
    }
    if a.party.moving && b.party.moving && !moving_friends_push {
        let normal = direction(a.position, b.position)?;
        let (sa, _) = super::approach_shares(normal, step_a, step_b)?;
        let w_a = (i128::from(sa.raw()) * 100 / (1_i128 << 32)).clamp(0, 100);
        return Ok(plain(w_a, 100 - w_a));
    }
    Ok(plain(50, 50))
}

/// Computes the perpendicular lateral lane-parting impulse placed on `yielder` by `mover`.
fn lateral_parting_impulse(
    mover: &SolverBody,
    yielder: &SolverBody,
    mover_step: SimVec2,
    mover_top_speed: SimScalar,
    overlap: SimScalar,
) -> Result<SimVec2, MovementMathError> {
    let spd = distance(mover_step, SimVec2::ZERO)?;
    let min_spd = (mover_top_speed / SimScalar::from_i32(10)).max(SimScalar::ONE / 64);
    if spd <= min_spd {
        return Ok(SimVec2::ZERO);
    }
    let v_hat = direction(mover_step, SimVec2::ZERO)?;
    let mut perp = SimVec2::new(-v_hat.y, v_hat.x);
    let rel_dir = direction(yielder.start, mover.start)?;
    let side = checked_dot(rel_dir, perp)?;
    let eps = SimScalar::ONE / SimScalar::from_i32(1_000);
    let flip = if side < -eps {
        true
    } else if side <= eps {
        (mover.id.0.wrapping_add(yielder.id.0)) & 1 == 1
    } else {
        false
    };
    if flip {
        perp = -perp;
    }
    let cap = SimScalar::from_i32(11) / SimScalar::from_i32(200);
    let mag = (overlap * SimScalar::from_i32(19) / SimScalar::from_i32(20)).min(cap);
    checked_vec_scale(perp, mag)
}

/// Converts a damped `(dx_raw, dy_raw)` correction into a `SimVec2` capped at `0.45 * radius`.
fn clamped_body_step(acc: WideAccum, radius: SimScalar) -> Result<SimVec2, MovementMathError> {
    let c = i128::from(acc.count);
    let denom = (75 * c).max(100);
    let numer = 135_i128.min(denom);
    let dx =
        i64::try_from((acc.dx * numer / denom).clamp(i128::from(i64::MIN), i128::from(i64::MAX)))
            .unwrap_or(0);
    let dy =
        i64::try_from((acc.dy * numer / denom).clamp(i128::from(i64::MIN), i128::from(i64::MAX)))
            .unwrap_or(0);
    let raw_step = SimVec2::new(SimScalar::from_raw(dx), SimScalar::from_raw(dy));
    let len = distance(raw_step, SimVec2::ZERO)?;
    let max_step = radius * SimScalar::from_i32(9) / SimScalar::from_i32(20);
    if len <= max_step || len <= SimScalar::EPSILON {
        return Ok(raw_step);
    }
    let dir = direction(raw_step, SimVec2::ZERO)?;
    checked_vec_scale(dir, max_step)
}

impl ContactSolver {
    /// Resolves contacts under `MovementPipeline::Horizon` (Sub-Pass A + Sub-Pass B).
    pub(crate) fn solve_horizon(
        &mut self,
        (settings, map_size): (SolverSettings, (u32, u32)),
        mut connected: impl FnMut(&SolverBody, &SolverBody) -> bool,
        mut terrain: impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> SolveReport {
        let n = self.bodies.len();
        self.transfers = 0;
        if n == 0 {
            return SolveReport::default();
        }
        self.prepare_horizon_state(n);
        let mut rebuilds = 0_u8;
        self.rebuild_horizon_pairs(map_size, &mut connected);

        let mut ran = 0_u16;
        for it in 0..HORIZON_JACOBI_ITERATIONS {
            if it > 0 && self.horizon_needs_rebuild() {
                self.rebuild_horizon_pairs(map_size, &mut connected);
                rebuilds = rebuilds.saturating_add(1);
            }
            let moved_a = self.run_horizon_subpass_a(
                settings,
                it < LATERAL_PARTING_ITERATIONS,
                &mut terrain,
                report,
            );
            let run_hard = it % 3 == 2 || it + 1 == HORIZON_JACOBI_ITERATIONS;
            let moved_b = if run_hard {
                self.run_horizon_subpass_b(map_size, &mut connected, &mut terrain, report)
            } else {
                false
            };
            ran += 1;
            if !moved_a && !moved_b && it >= 2 {
                break;
            }
        }
        SolveReport {
            iterations: ran,
            pairs: self.horizon.pairs.len(),
            rebuilds,
        }
    }

    fn prepare_horizon_state(&mut self, n: usize) {
        self.held_by_terrain.clear();
        self.held_by_terrain.resize(n, false);
        self.horizon.top_speeds.resize(n, SimScalar::ONE / 8);
        self.horizon.follows.resize(n, None);
        self.horizon.melee_rings.resize(n, None);
        self.horizon.committed_steps.clear();
        for body in &self.bodies {
            let step = checked_vec_sub(body.position, body.start).unwrap_or(SimVec2::ZERO);
            self.horizon.committed_steps.push(step);
        }
    }

    fn horizon_needs_rebuild(&self) -> bool {
        let half_slack = i128::from((PAIR_SLACK * SimScalar::HALF).raw());
        self.bodies
            .iter()
            .zip(&self.anchors)
            .any(|(body, &anchor)| !within_distance(body.position, anchor, half_slack))
    }

    fn rebuild_horizon_pairs(
        &mut self,
        map_size: (u32, u32),
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
    ) {
        self.horizon.pairs.clear();
        self.anchors.clear();
        self.anchors.extend(self.bodies.iter().map(|b| b.position));
        crate::movement::largest_by_class(
            &mut self.largest,
            self.bodies
                .iter()
                .map(|b| (b.policy.class, b.policy.radius)),
        );
        self.grid.rebuild(
            map_size.0,
            map_size.1,
            self.bodies.iter().map(|b| b.position),
        );
        let mut near = std::mem::take(&mut self.near);
        for idx_a in 0..self.bodies.len() {
            let a = self.bodies[idx_a];
            if a.ghost {
                continue;
            }
            let class = a.policy.class;
            let reach = a
                .policy
                .radius
                .saturating_add(self.largest[class.index()])
                .saturating_add(PAIR_SLACK);
            near.clear();
            self.grid.for_each_near(a.position, reach, |idx_b| {
                let b = self.bodies[idx_b];
                if !b.ghost && class.touches(b.policy.class) && a.id < b.id {
                    let limit = i128::from(a.policy.radius.raw())
                        + i128::from(b.policy.radius.raw())
                        + i128::from(PAIR_SLACK.raw());
                    if within_distance(a.position, b.position, limit) {
                        near.push(idx_b);
                    }
                }
            });
            for &idx_b in &near {
                let b = self.bodies[idx_b];
                if connected(&a, &b) {
                    self.horizon.pairs.push(HorizonPair {
                        a: u32::try_from(idx_a).unwrap_or(0),
                        b: u32::try_from(idx_b).unwrap_or(0),
                        id_key: (a.id, b.id),
                    });
                }
            }
        }
        self.near = near;
        self.horizon.pairs.sort_unstable_by_key(|p| p.id_key);
    }

    fn accumulate_horizon_pair(
        &mut self,
        pair: HorizonPair,
        settings: SolverSettings,
        allow_lateral: bool,
    ) -> Result<(), MovementMathError> {
        let (ia, ib) = (pair.a as usize, pair.b as usize);
        let (a, b) = (self.bodies[ia], self.bodies[ib]);
        let min_d = a.policy.radius.saturating_add(b.policy.radius);
        let dist = distance(a.position, b.position)?;
        let hard_pair = a.party.owner != b.party.owner
            || a.party.holding
            || b.party.holding
            || a.party.fixed
            || b.party.fixed;
        let dead_band = if hard_pair {
            SimScalar::ZERO
        } else {
            min_d * SimScalar::from_i32(i32::from(settings.dead_band_permille))
                / SimScalar::from_i32(1_000)
        };
        if dist.saturating_add(dead_band) >= min_d {
            return Ok(());
        }
        let overlap = min_d - dist;
        let n = if dist > min_d * SimScalar::ONE / SimScalar::from_i32(4) {
            direction(b.position, a.position)?
        } else {
            let snap_n = direction(b.start, a.start)?;
            if snap_n == SimVec2::ZERO {
                SimVec2::X_AXIS
            } else {
                snap_n
            }
        };
        let action = horizon_pair_action(
            &a,
            &b,
            (
                self.horizon.committed_steps[ia],
                self.horizon.committed_steps[ib],
            ),
            (self.held_by_terrain[ia], self.held_by_terrain[ib]),
            (self.horizon.follows[ia], self.horizon.follows[ib]),
            settings.moving_friends_push,
        )?;
        if action.transferred {
            self.transfers = self.transfers.saturating_add(1);
        }
        if action.w_a == 0 && action.w_b == 0 {
            return Ok(());
        }
        let ov_raw = i128::from(overlap.raw());
        let nx = i128::from(n.x.raw()) * ov_raw / (1_i128 << 32);
        let ny = i128::from(n.y.raw()) * ov_raw / (1_i128 << 32);
        if action.w_a > 0 {
            let (mut dx, mut dy) = (-nx * action.w_a / 100, -ny * action.w_a / 100);
            if a.party.owner == b.party.owner {
                if let Some(rad) = a.party.nudge {
                    (dx, dy) = project_ring_tangent(dx, dy, rad);
                }
            }
            self.horizon.accum[ia].dx += dx;
            self.horizon.accum[ia].dy += dy;
            self.horizon.accum[ia].count += 1;
        }
        if action.w_b > 0 {
            let (mut dx, mut dy) = (nx * action.w_b / 100, ny * action.w_b / 100);
            if a.party.owner == b.party.owner {
                if let Some(rad) = b.party.nudge {
                    (dx, dy) = project_ring_tangent(dx, dy, rad);
                }
            }
            self.horizon.accum[ib].dx += dx;
            self.horizon.accum[ib].dy += dy;
            self.horizon.accum[ib].count += 1;
        }
        if allow_lateral && action.a_parts_b && !action.b_parts_a {
            let lat = lateral_parting_impulse(
                &a,
                &b,
                self.horizon.committed_steps[ia],
                self.horizon.top_speeds[ia],
                overlap,
            )?;
            self.horizon.accum[ib].dx += i128::from(lat.x.raw());
            self.horizon.accum[ib].dy += i128::from(lat.y.raw());
        } else if allow_lateral && action.b_parts_a && !action.a_parts_b {
            let lat = lateral_parting_impulse(
                &b,
                &a,
                self.horizon.committed_steps[ib],
                self.horizon.top_speeds[ib],
                overlap,
            )?;
            self.horizon.accum[ia].dx += i128::from(lat.x.raw());
            self.horizon.accum[ia].dy += i128::from(lat.y.raw());
        }
        Ok(())
    }

    fn run_horizon_subpass_a(
        &mut self,
        settings: SolverSettings,
        allow_lateral: bool,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let n = self.bodies.len();
        self.horizon.accum.clear();
        self.horizon.accum.resize(n, WideAccum::default());
        for p_idx in 0..self.horizon.pairs.len() {
            let pair = self.horizon.pairs[p_idx];
            if let Err(source) = self.accumulate_horizon_pair(pair, settings, allow_lateral) {
                report(MovementInvariant::Arithmetic {
                    entity: pair.id_key.0,
                    operation: "horizon contact pair",
                    source,
                });
            }
        }
        let mut any_moved = false;
        for slot in 0..n {
            let body = self.bodies[slot];
            let acc = self.horizon.accum[slot];
            if body.party.fixed || body.party.holding || acc.count == 0 {
                continue;
            }
            let step = match clamped_body_step(acc, body.policy.radius) {
                Ok(s) => s,
                Err(source) => {
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "horizon contact step",
                        source,
                    });
                    continue;
                }
            };
            if step == SimVec2::ZERO {
                continue;
            }
            let Ok(mut wanted) = checked_vec_add(body.position, step) else {
                continue;
            };
            if let Some((tgt_pos, max_r)) = self.horizon.melee_rings[slot] {
                if let Ok(d_tgt) = distance(wanted, tgt_pos) {
                    if d_tgt > max_r {
                        if let Ok(rad) = direction(wanted, tgt_pos) {
                            if let Ok(pulled) = checked_vec_add(
                                tgt_pos,
                                checked_vec_scale(rad, max_r).unwrap_or(SimVec2::ZERO),
                            ) {
                                wanted = pulled;
                            }
                        }
                    }
                }
            }
            let step_len = distance(step, SimVec2::ZERO).unwrap_or(SimScalar::ZERO);
            match terrain(&body, wanted) {
                Ok(Some(admitted)) => {
                    let actual = distance(admitted, body.position).unwrap_or(SimScalar::ZERO);
                    self.held_by_terrain[slot] =
                        admitted != wanted && actual < step_len * SimScalar::HALF;
                    if admitted != body.position {
                        self.bodies[slot].position = admitted;
                        any_moved = true;
                    }
                }
                Ok(None) => {
                    self.held_by_terrain[slot] = true;
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "horizon terrain step",
                    source,
                }),
            }
        }
        any_moved
    }

    fn run_horizon_subpass_b(
        &mut self,
        map_size: (u32, u32),
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let n = self.bodies.len();
        self.horizon.pre_pos.clear();
        self.horizon
            .pre_pos
            .extend(self.bodies.iter().map(|b| b.position));
        self.grid
            .rebuild(map_size.0, map_size.1, self.horizon.pre_pos.iter().copied());
        let mut sorted_nbrs = std::mem::take(&mut self.horizon.sorted_nbrs);
        let mut any_moved = false;

        for slot_i in 0..n {
            let body_i = self.bodies[slot_i];
            if body_i.ghost || body_i.party.fixed || body_i.party.holding {
                continue;
            }
            let mut cur_i = self.horizon.pre_pos[slot_i];
            let class = body_i.policy.class;
            let reach = body_i
                .policy
                .radius
                .saturating_add(self.largest[class.index()])
                .saturating_add(PAIR_SLACK);
            sorted_nbrs.clear();
            self.grid.for_each_near(cur_i, reach, |slot_j| {
                if slot_j != slot_i {
                    let body_j = self.bodies[slot_j];
                    if !body_j.ghost && class.touches(body_j.policy.class) {
                        sorted_nbrs.push(slot_j);
                    }
                }
            });
            sorted_nbrs.sort_unstable_by_key(|&slot_j| self.bodies[slot_j].id);

            for &slot_j in &sorted_nbrs {
                let body_j = self.bodies[slot_j];
                if !connected(&body_i, &body_j) {
                    continue;
                }
                let leader_i = self.horizon.follows[slot_i];
                match clamp_against_neighbour(
                    &body_i,
                    leader_i,
                    cur_i,
                    &body_j,
                    self.horizon.pre_pos[slot_j],
                ) {
                    Ok(next_i) => cur_i = next_i,
                    Err(source) => report(MovementInvariant::Arithmetic {
                        entity: body_i.id,
                        operation: "horizon hard clamp",
                        source,
                    }),
                }
            }
            if cur_i == self.horizon.pre_pos[slot_i] {
                continue;
            }
            match terrain(&body_i, cur_i) {
                Ok(Some(mut settled)) => {
                    if settled != cur_i {
                        if let Ok(unpinched) = self.resolve_wall_body_pinch(
                            (&body_i, self.horizon.follows[slot_i]),
                            cur_i,
                            settled,
                            &sorted_nbrs,
                            connected,
                            terrain,
                        ) {
                            settled = unpinched;
                        }
                    }
                    if settled != body_i.position {
                        self.bodies[slot_i].position = settled;
                        any_moved = true;
                    }
                }
                Ok(None) => {}
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body_i.id,
                    operation: "horizon hard clamp terrain",
                    source,
                }),
            }
        }
        self.horizon.sorted_nbrs = sorted_nbrs;
        any_moved
    }

    /// Slides `settled` along the wall tangent when a wall-clamp cancelled the inward component of
    /// an unpushable body's hard clamp (`S13` plug-plus-wall pinch).
    fn resolve_wall_body_pinch(
        &self,
        (body_i, follows_i): (&SolverBody, Option<EntityId>),
        clamped: SimVec2,
        mut settled: SimVec2,
        sorted_nbrs: &[usize],
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
    ) -> Result<SimVec2, MovementMathError> {
        let wall_n = direction(settled, clamped)?;
        if wall_n == SimVec2::ZERO {
            return Ok(settled);
        }
        for &slot_j in sorted_nbrs {
            let body_j = self.bodies[slot_j];
            if !is_unilaterally_hard(body_i, follows_i, &body_j) || !connected(body_i, &body_j) {
                continue;
            }
            let pos_j = self.horizon.pre_pos[slot_j];
            let min_d = body_i.policy.radius.saturating_add(body_j.policy.radius);
            let d = distance(settled, pos_j)?;
            if d >= min_d {
                continue;
            }
            let mut tang = SimVec2::new(-wall_n.y, wall_n.x);
            let snap_dir = direction(body_i.start, body_j.start)?;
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
                .saturating_add(SimScalar::from_raw(64));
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

/// Projects `(dx, dy)` onto the tangent perpendicular to unit vector `radial` (`D-δ`).
fn project_ring_tangent(dx: i128, dy: i128, radial: SimVec2) -> (i128, i128) {
    let tx = -i128::from(radial.y.raw());
    let ty = i128::from(radial.x.raw());
    let proj = (dx * tx + dy * ty) >> 32;
    ((proj * tx) >> 32, (proj * ty) >> 32)
}

/// Whether `body_j` unilaterally blocks `body_i` in Sub-Pass B.
fn is_unilaterally_hard(
    body_i: &SolverBody,
    follows_i: Option<EntityId>,
    body_j: &SolverBody,
) -> bool {
    let j_immov = body_j.party.fixed || body_j.party.holding;
    if j_immov {
        return true;
    }
    if body_j.party.owner == body_i.party.owner {
        (follows_i == Some(body_j.id) && !body_j.party.moving)
            || (!body_i.party.engaged
                && body_j.party.engaged
                && body_j.party.push_priority >= body_i.party.push_priority)
            || (body_j.party.push_priority > body_i.party.push_priority && !body_j.party.moving)
    } else {
        !body_i.party.engaged && (body_j.party.engaged || !body_j.party.moving)
    }
}

/// Applies one unilateral or symmetric-enemy anti-tunneling clamp on `cur_i` against `pos_j`.
fn clamp_against_neighbour(
    body_i: &SolverBody,
    follows_i: Option<EntityId>,
    cur_i: SimVec2,
    body_j: &SolverBody,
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
        if body_i.party.engaged {
            (false, body_j.party.engaged)
        } else if body_j.party.engaged || !body_j.party.moving {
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
    let snap_n = direction(body_i.start, body_j.start)?;
    let use_cur = d > min_d * SimScalar::from_i32(7) / SimScalar::from_i32(20)
        && checked_dot(cur_diff, snap_n)? >= SimScalar::ZERO;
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
    use super::*;
    use crate::movement::solver::ContactParty;
    use crate::movement::{MotionPolicy, MovementLayer};
    use sim_types::{CollisionClass, PlayerId};

    fn s(num: i32, den: i32) -> SimScalar {
        SimScalar::from_i32(num) / SimScalar::from_i32(den)
    }

    fn pt(x_num: i32, x_den: i32, y_num: i32, y_den: i32) -> SimVec2 {
        SimVec2::new(s(x_num, x_den), s(y_num, y_den))
    }

    fn test_settings() -> SolverSettings {
        SolverSettings {
            iterations: 12,
            crowd_iterations: 12,
            dead_band_permille: 10,
            moving_overlap_permille: 50,
            moving_friends_push: true,
            gated: false,
        }
    }

    fn make_body(
        (id, owner, prio): (u32, u8, u8),
        (holding, engaged, idle): (bool, bool, bool),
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
                idle,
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
    fn solve_horizon_is_bit_identical_across_body_permutations() {
        let base_bodies = [
            make_body(
                (1, 0, 20),
                (false, false, false),
                (pt(8, 1, 10, 1), pt(9, 1, 10, 1)),
                s(3, 4),
            ),
            make_body(
                (2, 0, 10),
                (false, true, false),
                (pt(9, 1, 10, 1), pt(9, 1, 10, 1)),
                s(1, 2),
            ),
            make_body(
                (3, 0, 10),
                (true, false, false),
                (pt(10, 1, 11, 1), pt(10, 1, 11, 1)),
                s(1, 2),
            ),
            make_body(
                (4, 0, 10),
                (false, false, true),
                (pt(9, 1, 11, 2), pt(9, 1, 11, 2)),
                s(3, 8),
            ),
            make_body(
                (5, 1, 10),
                (false, true, false),
                (pt(11, 1, 10, 1), pt(11, 1, 10, 1)),
                s(1, 2),
            ),
            make_body(
                (6, 0, 10),
                (false, false, false),
                (pt(8, 1, 9, 1), pt(9, 1, 10, 1)),
                s(3, 8),
            ),
        ];
        let solve_order = |order: &[usize]| -> Vec<(EntityId, SimVec2)> {
            let mut solver = ContactSolver {
                bodies: order.iter().map(|&idx| base_bodies[idx]).collect(),
                ..Default::default()
            };
            solver.horizon.top_speeds = vec![s(1, 8); solver.bodies.len()];
            let mut faults = Vec::new();
            solver.solve_horizon(
                (test_settings(), (32, 32)),
                |_, _| true,
                |_, target| Ok(Some(target)),
                &mut |f| faults.push(f),
            );
            assert!(faults.is_empty(), "unexpected faults: {faults:?}");
            let mut out: Vec<_> = solver.bodies.iter().map(|b| (b.id, b.position)).collect();
            out.sort_by_key(|&(id, _)| id);
            out
        };
        let canonical = solve_order(&[0, 1, 2, 3, 4, 5]);
        assert_eq!(canonical, solve_order(&[5, 4, 3, 2, 1, 0]));
        assert_eq!(canonical, solve_order(&[3, 0, 5, 1, 4, 2]));
        assert_eq!(canonical, solve_order(&[2, 5, 0, 4, 3, 1]));
        // HoldPosition body 3 moved by literally 0 raw units!
        assert_eq!(canonical[2].1, pt(10, 1, 11, 1));
    }

    #[test]
    fn twenty_four_body_crush_cannot_breach_hold_position_plug() {
        let mut solver = ContactSolver::default();
        let plug_pos = pt(12, 1, 12, 1);
        solver.bodies.push(make_body(
            (100, 1, 10),
            (true, false, false),
            (plug_pos, plug_pos),
            s(1, 2),
        ));
        for row in 0..6_i32 {
            for col in 0..4_i32 {
                let id = u32::try_from(row * 4 + col + 1).unwrap_or(1);
                let start = SimVec2::new(s(110 - row * 7, 10), s(114 + col * 4, 10));
                solver.bodies.push(make_body(
                    (id, 0, 10),
                    (false, false, false),
                    (start, start),
                    s(3, 8),
                ));
            }
        }
        solver.horizon.top_speeds = vec![s(3, 10); solver.bodies.len()];
        let mut faults = Vec::new();
        // Run 40 consecutive ticks of all 24 movers pressing east into the sealed 2.0-wide choke
        // (`y` walls at `11.0` and `13.0`, disc radius `0.375` -> centre clamped to `[11.375, 12.625]`).
        for _ in 0..40 {
            for b in &mut solver.bodies[1..] {
                b.start = b.position;
                b.position = SimVec2::new(b.position.x + s(6, 100), b.position.y);
                b.party.moving = true;
            }
            solver.solve_horizon(
                (test_settings(), (32, 32)),
                |_, _| true,
                |body, target| {
                    let y = target
                        .y
                        .clamp(s(11, 1) + body.policy.radius, s(13, 1) - body.policy.radius);
                    Ok(Some(SimVec2::new(target.x, y)))
                },
                &mut |f| faults.push(f),
            );
        }
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
        assert_eq!(solver.bodies[0].position, plug_pos, "zero holder drift");
        for b in &solver.bodies[1..] {
            let d = distance(b.position, plug_pos).unwrap_or(SimScalar::ZERO);
            assert!(
                d >= s(7, 8) - SimScalar::from_raw(32),
                "no overlap with plug: {d:?}"
            );
            assert!(
                b.position.x < plug_pos.x,
                "zero breaches past plug: {:?}",
                b.position
            );
        }
    }

    #[test]
    fn terrain_held_friend_transfers_full_share_to_partner() {
        let mut solver = ContactSolver::default();
        // Body 1 is against a west wall at x = 2.0; body 2 overlaps it at x = 2.4.
        solver.bodies.push(make_body(
            (1, 0, 10),
            (false, false, false),
            (pt(2, 1, 5, 1), pt(2, 1, 5, 1)),
            s(1, 2),
        ));
        solver.bodies.push(make_body(
            (2, 0, 10),
            (false, false, false),
            (pt(24, 10, 5, 1), pt(24, 10, 5, 1)),
            s(1, 2),
        ));
        solver.horizon.top_speeds = vec![s(1, 8); 2];
        let mut faults = Vec::new();
        solver.solve_horizon(
            (test_settings(), (16, 16)),
            |_, _| true,
            |_, target| Ok(Some(SimVec2::new(target.x.max(s(2, 1)), target.y))),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
        assert!(solver.transfers >= 1, "terrain transfer fired");
        let sep = distance(solver.bodies[0].position, solver.bodies[1].position)
            .unwrap_or(SimScalar::ZERO);
        assert!(sep >= s(99, 100), "full separation achieved: {sep:?}");
    }
}
