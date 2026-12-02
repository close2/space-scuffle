//! Hierarchical push-priority Jacobi relaxation, lateral lane-parting, and `C'`-coupled band &
//! enemy-contact solve (`MovementPipeline::Horizon`, plan
//! `docs/plans/2026-11-28-unified-crowd-horizon.md` WP4, WP6 & WP7).
//!
//! # Responsibility
//! Implements [`ContactSolver::solve_horizon`], resolving body-body and body-terrain contacts in
//! deterministic, order-independent passes:
//! - **Application 0 (`place_committed`):** bounds Phase 5 committed walks against tick-start
//!   enemies (`E-2`) before friendly relaxation begins.
//! - **Sub-Pass A (Averaged Jacobi + C-3' Crowd Extension):** canonical `(low_id, high_id)`
//!   relaxation in wide `i128` accumulators implementing the SC1 + SC2 push-priority matrix
//!   (`D-4`), engaged `(50, 50)` separation (`F-1'`/`F-2'`), perpendicular lateral lane-parting
//!   (`yielder.id` parity), held/enemy/pin/backed `0 / 100` share transfer (`B-220`, `A-2`;
//!   `held` is `D-H7l`'s judgement; `backed` is `D-H7m′`'s, judged from the previous iteration
//!   and latched for the rest of the solve), and two-stage weapon-band-preserving step
//!   application (`H-1b`).
//! - **Sub-Pass B + `restore_bands`:** single end-of-solve CSR unilateral anti-tunneling clamp
//!   (`S07`, `S13`) followed by `restore_bands` against end-of-tick target positions (`H-1b == 0`).
//!
//! # How it fits
//! Invoked by `SimWorld::solve_contacts` whenever `contact.pipeline.runs_horizon()`, leaving the
//! `Solver` path in [`super`] completely unchanged.
//!
//! # Invariants
//! - Exact permutation invariance (`PermDiff == 0`): pair visitation is sorted by canonical
//!   `(EntityId, EntityId)` and CSR neighbour clamps visit neighbours in ascending `EntityId`.
//! - `HoldPosition` and fixed bodies receive zero displacement (`0` raw units) in every pass.
//! - Zero floating-point arithmetic and zero per-tick heap allocations in steady state.

use super::horizon_primitives::{enemy_weights, l1_raw, refused_by_terrain, EnemyPair, Walk};
use super::{
    approach_shares, BodyStep, ContactSolver, MovementInvariant, MovementMathError, Pair,
    SolveReport, SolverBody, SolverSettings, PAIR_SLACK,
};
use crate::movement::math::{
    checked_dot, checked_vec_scale, checked_vec_sub, direction, distance, within_distance,
};
use crate::movement::tuning::{
    SOLVER_CROWD_FLAT_ITERATIONS, SOLVER_HEAVY_PUSHER_SHARE, SOLVER_HELD_BY_ENEMY_MAX_L1,
    SOLVER_HORIZON_CROWD_ITERATIONS, SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS,
    SOLVER_IDLE_YIELDER_SHARE, SOLVER_JACOBI_FLOOR, SOLVER_JACOBI_NUM, SOLVER_JACOBI_PER_CONTACT,
    SOLVER_LATERAL_IMPULSE_CAP, SOLVER_LATERAL_MIN_SPEED_DIV, SOLVER_LATERAL_MIN_SPEED_FLOOR,
    SOLVER_LATERAL_OVERLAP_GAIN, SOLVER_LATERAL_PARTING_ITERATIONS, SOLVER_LATERAL_PINCH_CONE,
    SOLVER_LATERAL_TIE_EPS, SOLVER_LIGHT_YIELDER_SHARE, SOLVER_MOVER_IDLE_SHARE,
    SOLVER_MOVING_EXCESS_SHARE_DEN, SOLVER_MOVING_EXCESS_SHARE_NUM, SOLVER_PINCHED_EXCESS_DROP_DIV,
    SOLVER_PINCHED_FLAT_ITERATIONS, SOLVER_PINCH_MIN_BODIES, SOLVER_PINCH_MIN_WALL_HELD,
    SOLVER_STEP_RADIUS_CAP, SOLVER_UNRECORDED_TOP_SPEED,
};
use sim_types::{EntityId, SimScalar, SimVec2};

/// Cached pure-radial contribution of a [`HorizonPair`] once lateral parting ends (`K-1`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CachedHorizonPair {
    dx_a: i128,
    dy_a: i128,
    dx_b: i128,
    dy_b: i128,
    /// Length (raw units) of `a`'s share of the correction, before Jacobi scaling (`D-H7m`).
    ask_a: i128,
    /// Length (raw units) of `b`'s share of the correction, before Jacobi scaling (`D-H7m`).
    ask_b: i128,
    pair_excess: i128,
    flags: u8,
}

const FLAG_ACTIVE: u8 = 1 << 0;
const FLAG_HAS_A: u8 = 1 << 1;
const FLAG_HAS_B: u8 = 1 << 2;
const FLAG_ENEMY: u8 = 1 << 3;
/// The pair is two friends, not both holding, at least one moving, overlapping by more than the
/// catalog's `moving_overlap_permille` of their radius sum: the crowd contract's tolerance
/// (`D-H7j`).
const FLAG_UNTOLERATED: u8 = 1 << 4;

/// What the C-3' crowd extension knows of the crowd after an accumulation, beyond its summed
/// excess.
#[derive(Debug, Clone, Copy)]
struct CrowdPass {
    /// The crowd has at least [`SOLVER_PINCH_MIN_BODIES`] bodies and at least
    /// [`SOLVER_PINCH_MIN_WALL_HELD`] held by walls or structures (`held_by_terrain`, not `D-H7l`'s
    /// `held`: a pinch is geometry the crowd cannot leave).
    terrain_pinched: bool,
    /// Some friend pair with a moving body overlaps by more than the catalog's
    /// `moving_overlap_permille` of its radius sum ([`FLAG_UNTOLERATED`]).
    untolerated: bool,
}

/// Whether the C-3' crowd extension runs another iteration past the catalog's fixed `iterations`
/// (`iteration` counts from 1), given the friends' summed excess `excess` of this accumulation,
/// the best excess so far and the iterations since it last fell, both updated here.
///
/// The catalog states the contract (`movement_rules.ron`, `crowd_iterations`): the pass keeps
/// iterating while a friend pair overlaps by more than `moving_overlap_permille` and the summed
/// excess still falls, up to [`SOLVER_HORIZON_CROWD_ITERATIONS`]. A terrain-pinched crowd must
/// fall by [`SOLVER_PINCHED_EXCESS_DROP_DIV`]'s 1/64 of its best excess an iteration, or it
/// stops after one flat iteration: slower progress is a pinch the terrain holds.
///
/// Rule `D-H7j` (plan `2026-11-28-unified-crowd-horizon` §14.4, B-271, mechanism M6): past
/// [`SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS`] a pinched crowd stops at once (the cost cap of
/// Amendment 6) unless some pair is still beyond the contract's tolerance; then the plateau test
/// alone decides. Why it is right in general: a hard cap at a fixed count stops a crowd that is
/// still converging, so the pressure of a column of walkers carries into the next tick and
/// accumulates tick after tick instead of being relaxed. The pass's own convergence, under the
/// catalog's stated tolerance, decides when to stop; the plateau test still stops the pinches
/// the terrain genuinely holds. No constant is added: the cap stays as the point after which the
/// pass must justify continuing.
fn crowd_extension_continues(
    pass: CrowdPass,
    iteration: u16,
    excess: i128,
    best_excess: &mut Option<i128>,
    flat_iters: &mut u8,
) -> bool {
    let capped = pass.terrain_pinched
        && !pass.untolerated
        && iteration > SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS;
    if excess <= 0 || capped {
        return false;
    }
    let min_drop = if pass.terrain_pinched {
        best_excess.map_or(1, |b| (b / SOLVER_PINCHED_EXCESS_DROP_DIV).max(1))
    } else {
        1
    };
    if best_excess.is_none_or(|best| excess + min_drop <= best) {
        *best_excess = Some(excess);
        *flat_iters = 0;
        true
    } else {
        *flat_iters += 1;
        let flat_cap = if pass.terrain_pinched {
            SOLVER_PINCHED_FLAT_ITERATIONS
        } else {
            SOLVER_CROWD_FLAT_ITERATIONS
        };
        *flat_iters <= flat_cap
    }
}

/// Canonical pair of body indices where `bodies[a].id < bodies[b].id`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HorizonPair {
    pub(super) a: u32,
    pub(super) b: u32,
    pub(super) id_key: (EntityId, EntityId),
    pub(super) cached_at: (u32, u32),
    pub(super) cached_held: (bool, bool),
    pub(super) cached: Option<CachedHorizonPair>,
}

/// Exact wide accumulator per body slot within one Jacobi iteration.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WideAccum {
    pub(super) dx: i128,
    pub(super) dy: i128,
    pub(super) count: u32,
}

/// Retained buffers for [`ContactSolver::solve_horizon`].
// PERFORMANCE RATIONALE:
// Why: `solve_horizon` runs up to 21–64 Jacobi iterations over 400 bodies and ~1,500 contact pairs
//      per tick; per-tick heap allocations or per-body neighbour sorts would violate steady-state
//      zero-allocation and the >= 55 TPS Callgrind floor.
// What: Store canonical `(id_a, id_b)` pairs, wide `i128` accumulators (order-independent integer
//      addition without intermediate clamping), and flat CSR slices (`csr_offsets`, `csr_nbrs`) in
//      retained `Vec`s inside `ContactSolver`.
// Trade-off: Retains high-water capacity across ticks (~48 KiB at 400 units) for zero steady-state
//      allocations and O(pairs) linear scans.
#[derive(Debug, Default)]
pub(crate) struct HorizonSolverScratch {
    /// Each body's effective top speed in world units per tick, parallel to `ContactSolver::bodies`.
    pub top_speeds: Vec<SimScalar>,
    /// Optional `Follow` leader entity per body slot, parallel to `ContactSolver::bodies`.
    pub follows: Vec<Option<EntityId>>,
    /// Previous tick's achieved displacement per body slot (`T1` contact oscillation guard).
    pub prev_velocities: Vec<SimVec2>,
    /// Whether each body's order continued from last tick without a fresh player command.
    pub order_continuing: Vec<bool>,
    /// Whether the latest accumulation met a pair flagged [`FLAG_UNTOLERATED`] (`D-H7j`).
    pub(super) untolerated: bool,
    /// Committed Phase 5 step `committed - from` per body slot.
    pub(super) committed_steps: Vec<SimVec2>,
    /// Per body: whether `E-2` blocked its previous step at contact with an enemy (`A-2`).
    pub(super) held_by_enemy: Vec<bool>,
    /// Planned steps snapshot prior to `bound_enemy_steps` for computing `held_by_enemy`.
    pub(super) pre_e2: Vec<SimVec2>,
    /// Per body: whether it is backed (`D-H7m′`, read by `A-2` with `held`); latched for the rest
    /// of the solve once set, cleared at the start of each solve.
    pub(super) backed: Vec<bool>,
    /// Per body: whether the latest accumulation met it in an active contact with a body that is
    /// fixed, holding, or held, held by an enemy, pinned or backed (`D-H7m`'s grounding).
    pub(super) grounded: Vec<bool>,
    /// Per body: the longest single-pair share of a correction (raw units, before Jacobi scaling)
    /// the latest accumulation asked of it (`D-H7m`).
    pub(super) largest_ask: Vec<i128>,
    /// Per body: its position when the latest accumulation began (`D-H7m`).
    pub(super) iteration_start: Vec<SimVec2>,
    /// Canonical pairs within `r_a + r_b + PAIR_SLACK + extra`, sorted by `(id_a, id_b)`.
    pub(super) pairs: Vec<HorizonPair>,
    /// Wide `i128` total correction accumulators per body slot.
    pub(super) accum: Vec<WideAccum>,
    /// Wide `(dx, dy)` enemy-only correction accumulators per body slot (`H-2` probe).
    pub(super) enemy_accum: Vec<(i128, i128)>,
    /// Frozen positions at the start of Sub-Pass B.
    pub(super) pre_pos: Vec<SimVec2>,
    /// CSR row offsets (`len = n + 1`) built from `pairs` for Sub-Pass B.
    pub(super) csr_offsets: Vec<u32>,
    /// CSR write cursors (`len = n`) for populating `csr_nbrs`.
    pub(super) csr_write: Vec<u32>,
    /// CSR flat neighbour slot indices (`len = 2 * pairs.len()`), in ascending `EntityId` per row.
    pub(super) csr_nbrs: Vec<u32>,
}

/// Pairwise share decision `(w_a, w_b)` in parts of `100`, plus whether either body parts the other.
#[derive(Clone, Copy)]
struct PairAction {
    w_a: i128,
    w_b: i128,
    a_parts_b: bool,
    b_parts_a: bool,
}

const fn plain_action(w_a: i128, w_b: i128) -> PairAction {
    PairAction {
        w_a,
        w_b,
        a_parts_b: false,
        b_parts_a: false,
    }
}

/// Shares `(w_a, w_b)` in parts of `100` for an enemy pair `(a, b)` (`H-2`).
fn enemy_pair_action(
    a: &SolverBody,
    b: &SolverBody,
    (step_a, step_b): (SimVec2, SimVec2),
) -> Result<PairAction, MovementMathError> {
    let a_immov = a.party.fixed || a.party.holding;
    let b_immov = b.party.fixed || b.party.holding;
    match (a_immov, b_immov) {
        (true, true) => return Ok(plain_action(0, 0)),
        (true, false) => return Ok(plain_action(0, 100)),
        (false, true) => return Ok(plain_action(100, 0)),
        (false, false) => {}
    }
    if a.party.engaged && b.party.engaged {
        let min_r = i128::from(a.policy.radius.saturating_add(b.policy.radius).raw()) - 1;
        let spawned_overlapping = within_distance(a.start, b.start, min_r);
        return Ok(if spawned_overlapping {
            plain_action(50, 50)
        } else {
            plain_action(0, 0)
        });
    }
    if a.party.engaged {
        return Ok(plain_action(0, 100));
    }
    if b.party.engaged {
        return Ok(plain_action(100, 0));
    }
    let mut toward_b = direction(b.start, a.start)?;
    if toward_b == SimVec2::ZERO {
        toward_b = SimVec2::X_AXIS;
    }
    let closing_a = checked_dot(step_a, toward_b)?.max(SimScalar::ZERO);
    let closing_b = (-checked_dot(step_b, toward_b)?).max(SimScalar::ZERO);
    let sum = closing_a.saturating_add(closing_b);
    if sum > SimScalar::EPSILON {
        let w_a = (i128::from(closing_a.raw()) * 100 / i128::from(sum.raw())).clamp(0, 100);
        return Ok(plain_action(w_a, 100 - w_a));
    }
    match (a.position != a.start, b.position != b.start) {
        (true, false) => Ok(plain_action(100, 0)),
        (false, true) => Ok(plain_action(0, 100)),
        _ => Ok(plain_action(50, 50)),
    }
}

/// Computes `D-4` + `WP6` shares `(w_a, w_b)` in parts of `100` and lateral-parting flags.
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
    match (
        a.party.fixed || a.party.holding,
        b.party.fixed || b.party.holding,
    ) {
        (true, true) => return Ok(plain_action(0, 0)),
        (true, false) => return Ok(plain_action(0, 100)),
        (false, true) => return Ok(plain_action(100, 0)),
        (false, false) => {}
    }
    if follows_a == Some(b.id) && !b.party.moving {
        return Ok(plain_action(100, 0));
    }
    if follows_b == Some(a.id) && !a.party.moving {
        return Ok(plain_action(0, 100));
    }
    if a.party.push_priority > b.party.push_priority {
        let shares = if held_b && !held_a {
            (50, 50)
        } else {
            (SOLVER_HEAVY_PUSHER_SHARE, SOLVER_LIGHT_YIELDER_SHARE)
        };
        return Ok(PairAction {
            a_parts_b: true,
            ..plain_action(shares.0, shares.1)
        });
    }
    if b.party.push_priority > a.party.push_priority {
        let shares = if held_a && !held_b {
            (50, 50)
        } else {
            (SOLVER_LIGHT_YIELDER_SHARE, SOLVER_HEAVY_PUSHER_SHARE)
        };
        return Ok(PairAction {
            b_parts_a: true,
            ..plain_action(shares.0, shares.1)
        });
    }
    match (held_a, held_b) {
        (true, false) => return Ok(plain_action(0, 100)),
        (false, true) => return Ok(plain_action(100, 0)),
        (true, true) | (false, false) => {}
    }
    if a.party.engaged && b.party.engaged {
        return Ok(plain_action(50, 50));
    }
    if a.party.engaged && a.party.nudge.is_none() {
        return Ok(plain_action(0, 100));
    }
    if b.party.engaged && b.party.nudge.is_none() {
        return Ok(plain_action(100, 0));
    }
    if a.party.engaged || b.party.engaged {
        return Ok(plain_action(50, 50));
    }
    if a.party.idle_standing() && b.party.moving {
        return Ok(PairAction {
            b_parts_a: true,
            ..plain_action(SOLVER_IDLE_YIELDER_SHARE, SOLVER_MOVER_IDLE_SHARE)
        });
    }
    if b.party.idle_standing() && a.party.moving {
        return Ok(PairAction {
            a_parts_b: true,
            ..plain_action(SOLVER_MOVER_IDLE_SHARE, SOLVER_IDLE_YIELDER_SHARE)
        });
    }
    if a.party.moving && b.party.moving && !moving_friends_push {
        let normal = direction(a.position, b.position)?;
        let (sa, _) = approach_shares(normal, step_a, step_b)?;
        let w_a = (i128::from(sa.raw()) * 100 / (1_i128 << 32)).clamp(0, 100);
        return Ok(plain_action(w_a, 100 - w_a));
    }
    Ok(plain_action(50, 50))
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
    let min_spd = (mover_top_speed / SimScalar::from_i32(SOLVER_LATERAL_MIN_SPEED_DIV))
        .max(SOLVER_LATERAL_MIN_SPEED_FLOOR);
    if spd <= min_spd {
        return Ok(SimVec2::ZERO);
    }
    let v_hat = direction(mover_step, SimVec2::ZERO)?;
    let mut perp = SimVec2::new(-v_hat.y, v_hat.x);
    let rel_dir = match direction(yielder.start, mover.start) {
        Ok(dir) => dir,
        Err(_) => direction(yielder.position, mover.position)?,
    };
    let side = checked_dot(rel_dir, perp)?;
    // Unidirectional tie-break on `yielder.id` alone (`WP6` `T1` fix & `WP9` anti-pinch cone):
    // consecutive or straddling movers approaching an idle ally from behind (`dot(rel_dir, v_hat) > 0`)
    // part it consistently to one side instead of cancelling `±y` impulses to zero.
    let tie_cone = if checked_dot(rel_dir, v_hat)? > SimScalar::ZERO {
        SOLVER_LATERAL_PINCH_CONE
    } else {
        SOLVER_LATERAL_TIE_EPS
    };
    let flip = if side < -tie_cone {
        true
    } else if side <= tie_cone {
        yielder.id.0 & 1 == 1
    } else {
        false
    };
    if flip {
        perp = -perp;
    }
    let mag = (overlap * SOLVER_LATERAL_OVERLAP_GAIN).min(SOLVER_LATERAL_IMPULSE_CAP);
    checked_vec_scale(perp, mag)
}

/// Converts wide `(acc, enemy_acc)` sums into a strictly convergent damped Jacobi
/// (`SOLVER_JACOBI_NUM / max(SOLVER_JACOBI_PER_CONTACT * count, SOLVER_JACOBI_FLOOR)`, that is
/// `125 / max(95 * count, 100)`) `(step, enemy_step)` pair capped at `SOLVER_STEP_RADIUS_CAP * radius`.
/// The Jacobi damping `(numer, denom)` that scales a body's summed correction into its step, for
/// a body in `count` active contacts (an air body, `air`, takes the plain average halved).
fn jacobi_scale(count: u32, air: bool) -> (i128, i128) {
    let c = i128::from(count.max(1));
    if air {
        (1_i128, 2 * c)
    } else {
        let d = (SOLVER_JACOBI_PER_CONTACT * c).max(SOLVER_JACOBI_FLOOR);
        (SOLVER_JACOBI_NUM.min(d), d)
    }
}

/// Whether a body that moved from `from` to `to` in one iteration fell short of half of the
/// longest single-pair ask `ask` (raw units, before scaling) once scaled by its Jacobi damping
/// for `count` contacts: `refused_by_terrain`'s half-step test on lengths (`D-H7m`'s
/// "cancelled").
fn fell_short_of_half_its_ask(
    (from, to): (SimVec2, SimVec2),
    ask: i128,
    count: u32,
    air: bool,
) -> bool {
    if ask <= 0 {
        return false;
    }
    let (numer, denom) = jacobi_scale(count, air);
    let scaled = ask.saturating_mul(numer) / denom;
    let x = i128::from(to.x.raw()) - i128::from(from.x.raw());
    let y = i128::from(to.y.raw()) - i128::from(from.y.raw());
    let moved = x.saturating_mul(x).saturating_add(y.saturating_mul(y));
    moved.saturating_mul(4) < scaled.saturating_mul(scaled)
}

pub(super) fn clamped_body_step_and_enemy(
    acc: WideAccum,
    enemy_acc: (i128, i128),
    radius: SimScalar,
    air: bool,
) -> Result<(SimVec2, SimVec2), MovementMathError> {
    let (numer, denom) = jacobi_scale(acc.count, air);
    let to_i64 = |val: i128| -> Result<i64, MovementMathError> {
        let scaled = val * numer;
        if let (Ok(s64), Ok(d64)) = (i64::try_from(scaled), i64::try_from(denom)) {
            return Ok(s64 / d64);
        }
        let clamped = (scaled / denom).clamp(i128::from(i64::MIN), i128::from(i64::MAX));
        i64::try_from(clamped).map_err(|_| MovementMathError::Unrepresentable)
    };
    let raw_step = SimVec2::new(
        SimScalar::from_raw(to_i64(acc.dx)?),
        SimScalar::from_raw(to_i64(acc.dy)?),
    );
    let raw_enemy = SimVec2::new(
        SimScalar::from_raw(to_i64(enemy_acc.0)?),
        SimScalar::from_raw(to_i64(enemy_acc.1)?),
    );
    let max_step = radius * SOLVER_STEP_RADIUS_CAP;
    if within_distance(raw_step, SimVec2::ZERO, i128::from(max_step.raw())) {
        return Ok((raw_step, raw_enemy));
    }
    let len = distance(raw_step, SimVec2::ZERO)?;
    if len <= max_step || len <= SimScalar::EPSILON {
        return Ok((raw_step, raw_enemy));
    }
    let scale = max_step / len;
    let dir = direction(raw_step, SimVec2::ZERO)?;
    let capped = checked_vec_scale(dir, max_step)?;
    let capped_enemy = SimVec2::new(
        raw_enemy.x.saturating_mul(scale),
        raw_enemy.y.saturating_mul(scale),
    );
    Ok((capped, capped_enemy))
}

/// Whether two bodies at `a` and `b` stand farther apart than their radius sum `min_d` (world
/// units) by more than one raw unit, so neither the dead band (never negative) nor any other
/// rule makes them an active contact pair.
fn beyond_radius_sum(a: SimVec2, b: SimVec2, min_d: SimScalar) -> bool {
    !within_distance(a, b, i128::from(min_d.raw()) + 1)
}

const fn res_is_active(c: CachedHorizonPair) -> bool {
    c.flags & FLAG_ACTIVE != 0
}

/// The overlap the horizon pass lets two moving friends keep, world units: the share
/// `SOLVER_MOVING_EXCESS_SHARE_NUM / SOLVER_MOVING_EXCESS_SHARE_DEN` (4/5) of the catalog's
/// `moving_overlap_permille` of their radius sum `min_d`. Overlap beyond it is pair excess the
/// pass works off; the engagement frontier's pocket rule (`D-H7h`) reads `min_d` less this bound
/// as the closest a walker passes a settled friend.
pub(crate) fn friend_moving_bound(min_d: SimScalar, moving_overlap_permille: u16) -> SimScalar {
    let target_permille = i32::from(moving_overlap_permille) * SOLVER_MOVING_EXCESS_SHARE_NUM
        / SOLVER_MOVING_EXCESS_SHARE_DEN;
    min_d * SimScalar::from_i32(target_permille) / SimScalar::from_i32(1_000)
}

fn div_100_fast(val: i128) -> i128 {
    if let Ok(v64) = i64::try_from(val) {
        i128::from(v64 / 100)
    } else {
        val / 100
    }
}

fn build_cached_pair_contrib(
    n: SimVec2,
    overlap: SimScalar,
    friends: bool,
    pair_excess: i128,
    action: PairAction,
) -> CachedHorizonPair {
    let ov_raw = i128::from(overlap.raw());
    let nx = i128::from(n.x.raw()) * ov_raw / (1_i128 << 32);
    let ny = i128::from(n.y.raw()) * ov_raw / (1_i128 << 32);
    let (dx_a, dy_a) = (
        div_100_fast(-nx * action.w_a),
        div_100_fast(-ny * action.w_a),
    );
    let (dx_b, dy_b) = (div_100_fast(nx * action.w_b), div_100_fast(ny * action.w_b));
    let (ask_a, ask_b) = (
        div_100_fast(ov_raw * action.w_a),
        div_100_fast(ov_raw * action.w_b),
    );
    let mut flags = 0_u8;
    if action.w_a > 0 || action.w_b > 0 {
        flags |= FLAG_ACTIVE;
    }
    if action.w_a > 0 {
        flags |= FLAG_HAS_A;
    }
    if action.w_b > 0 {
        flags |= FLAG_HAS_B;
    }
    if !friends {
        flags |= FLAG_ENEMY;
    }
    CachedHorizonPair {
        dx_a,
        dy_a,
        dx_b,
        dy_b,
        ask_a,
        ask_b,
        pair_excess,
        flags,
    }
}

impl ContactSolver {
    /// Resolves contacts under `MovementPipeline::Horizon` (`place_committed` + Sub-Pass A +
    /// Sub-Pass B + `restore_bands`).
    pub(crate) fn solve_horizon(
        &mut self,
        (settings, map_size): (SolverSettings, (u32, u32)),
        mut connected: impl FnMut(&SolverBody, &SolverBody) -> bool,
        mut terrain: impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> SolveReport {
        let n = self.bodies.len();
        self.start_horizon();
        if n == 0 {
            return SolveReport::default();
        }
        self.prepare_horizon_state(n, report);
        self.place_committed((map_size, settings), &mut connected, &mut terrain, report);
        self.record_initial_enemy_holds(report);

        let mut done = SolveReport::default();
        self.rebuild_horizon_pairs(
            (map_size, settings),
            SimScalar::ZERO,
            false,
            &mut connected,
            report,
        );

        let fixed = u16::from(settings.iterations);
        let max_iters = if settings.crowd_iterations > fixed {
            settings.crowd_iterations
        } else if fixed >= 16 {
            SOLVER_HORIZON_CROWD_ITERATIONS
        } else {
            fixed
        };
        let mut best_excess: Option<i128> = None;
        let mut flat_iters = 0_u8;

        for iteration in 1..=max_iters {
            let allow_lateral = iteration <= SOLVER_LATERAL_PARTING_ITERATIONS;
            if iteration > 1 {
                self.judge_backed();
            }
            let (any_active, excess) = self.accumulate_horizon(settings, allow_lateral, report);
            if !any_active {
                break;
            }
            if !self.should_continue_crowd_extension(
                iteration,
                fixed,
                excess,
                &mut best_excess,
                &mut flat_iters,
            ) {
                break;
            }
            done.iterations += 1;
            let moved = self.apply_horizon_iteration(
                (map_size, settings, &mut done),
                (&mut connected, &mut terrain),
                report,
            );
            if !moved {
                break;
            }
            if self.horizon_list_is_stale() {
                self.rebuild_horizon_pairs(
                    (map_size, settings),
                    SimScalar::ZERO,
                    false,
                    &mut connected,
                    report,
                );
                done.rebuilds = done.rebuilds.saturating_add(1);
            }
        }

        if self.horizon_list_is_stale() {
            self.rebuild_horizon_pairs(
                (map_size, settings),
                SimScalar::ZERO,
                false,
                &mut connected,
                report,
            );
            done.rebuilds = done.rebuilds.saturating_add(1);
        }
        self.run_horizon_subpass_b(
            (map_size, settings, &mut done),
            &mut connected,
            &mut terrain,
            report,
        );
        self.restore_bands(
            (map_size, settings, &mut done),
            (&mut connected, &mut terrain),
            report,
        );
        done.pairs = self.horizon.pairs.len();
        done
    }

    fn should_continue_crowd_extension(
        &self,
        iteration: u16,
        fixed: u16,
        excess: i128,
        best_excess: &mut Option<i128>,
        flat_iters: &mut u8,
    ) -> bool {
        if iteration <= fixed {
            *best_excess = Some(excess);
            return true;
        }
        let pass = CrowdPass {
            terrain_pinched: self.terrain_pinched(),
            untolerated: self.horizon.untolerated,
        };
        crowd_extension_continues(pass, iteration, excess, best_excess, flat_iters)
    }

    /// Whether the crowd is terrain-pinched ([`CrowdPass::terrain_pinched`]): at least
    /// [`SOLVER_PINCH_MIN_BODIES`] bodies, of which at least [`SOLVER_PINCH_MIN_WALL_HELD`] were
    /// refused by a wall or structure on their latest correction. It counts `held_by_terrain`, not
    /// `held`: bodies held by an enemy limit or a band are not pressed against geometry, and
    /// `D-H7j`'s plateau argument concerns pressure the terrain holds.
    fn terrain_pinched(&self) -> bool {
        let held_walls = self.held_by_terrain.iter().filter(|&&h| h).count();
        self.bodies.len() >= SOLVER_PINCH_MIN_BODIES && held_walls >= SOLVER_PINCH_MIN_WALL_HELD
    }

    fn prepare_horizon_state(&mut self, n: usize, report: &mut impl FnMut(MovementInvariant)) {
        self.steps.clear();
        self.steps.resize(n, BodyStep::default());
        self.sums.clear();
        self.sums.resize(
            n,
            super::Accumulator {
                sum: SimVec2::ZERO,
                count: 1,
            },
        );
        self.enemy_sums.clear();
        self.enemy_sums.resize(n, SimVec2::ZERO);
        self.horizon.held_by_enemy.clear();
        self.horizon.held_by_enemy.resize(n, false);
        self.horizon.backed.clear();
        self.horizon.backed.resize(n, false);
        self.horizon.grounded.clear();
        self.horizon.grounded.resize(n, false);
        self.horizon.largest_ask.clear();
        self.horizon.largest_ask.resize(n, 0);
        self.horizon.iteration_start.clear();
        self.horizon
            .iteration_start
            .extend(self.bodies.iter().map(|b| b.position));
        self.horizon
            .top_speeds
            .resize(n, SOLVER_UNRECORDED_TOP_SPEED);
        self.horizon.follows.resize(n, None);
        self.horizon.prev_velocities.resize(n, SimVec2::ZERO);
        self.horizon.order_continuing.resize(n, false);
        if self.walks.len() != n {
            self.walks.clear();
            for body in &self.bodies {
                self.walks.push(Walk {
                    committed: body.position,
                    from: body.position,
                });
            }
        }
        if self.rings.len() != n {
            self.rings.clear();
            self.rings.resize(n, None);
        }
        self.horizon.committed_steps.clear();
        for (slot, walk) in self.walks.iter().enumerate() {
            match walk.step() {
                Ok(step) => self.horizon.committed_steps.push(step),
                Err(source) => {
                    report(MovementInvariant::Arithmetic {
                        entity: self.bodies[slot].id,
                        operation: "horizon committed walk",
                        source,
                    });
                    self.horizon.committed_steps.push(SimVec2::ZERO);
                }
            }
        }
    }

    /// Marks every body whose committed walk the enemy bound of `place_committed` cut to almost
    /// nothing as held by an enemy; an unrepresentable walk is reported to `report`.
    fn record_initial_enemy_holds(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        for (slot, (body, walk)) in self.bodies.iter().zip(&self.walks).enumerate() {
            let full = self.horizon.committed_steps[slot];
            if full == SimVec2::ZERO {
                continue;
            }
            match checked_vec_sub(body.position, walk.from) {
                Ok(taken) => {
                    if refused_by_terrain(SimVec2::ZERO, Some(full), Some(taken))
                        && l1_raw(taken) <= SOLVER_HELD_BY_ENEMY_MAX_L1
                    {
                        self.horizon.held_by_enemy[slot] = true;
                    }
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "horizon enemy hold record",
                    source,
                }),
            }
        }
    }

    /// Rebuilds canonical `self.horizon.pairs` and `E-2`'s `self.pairs` / `self.enemy_pairs` index.
    pub(super) fn rebuild_horizon_pairs(
        &mut self,
        (map_size, _settings): ((u32, u32), SolverSettings),
        extra: SimScalar,
        enemies_only: bool,
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
        report: &mut impl FnMut(MovementInvariant),
    ) {
        self.horizon.pairs.clear();
        self.pairs.clear();
        self.enemy_pairs.clear();
        self.list_extra = extra;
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
        let slack = PAIR_SLACK.saturating_add(extra);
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
                .saturating_add(slack);
            near.clear();
            self.grid.for_each_near(a.position, reach, |idx_b| {
                let b = self.bodies[idx_b];
                if !b.ghost
                    && (!enemies_only || a.party.owner != b.party.owner)
                    && class.touches(b.policy.class)
                    && a.id < b.id
                {
                    let limit = i128::from(a.policy.radius.raw())
                        + i128::from(b.policy.radius.raw())
                        + i128::from(slack.raw());
                    if within_distance(a.position, b.position, limit) {
                        near.push(idx_b);
                    }
                }
            });
            for &idx_b in &near {
                let b = self.bodies[idx_b];
                if !connected(&a, &b) {
                    continue;
                }
                let (Ok(ua), Ok(ub)) = (u32::try_from(idx_a), u32::try_from(idx_b)) else {
                    report(MovementInvariant::Arithmetic {
                        entity: a.id,
                        operation: "horizon pair index",
                        source: MovementMathError::Unrepresentable,
                    });
                    continue;
                };
                self.horizon.pairs.push(HorizonPair {
                    a: ua,
                    b: ub,
                    id_key: (a.id, b.id),
                    cached_at: (u32::MAX, u32::MAX),
                    cached_held: (false, false),
                    cached: None,
                });
            }
        }
        self.near = near;
        self.horizon.pairs.sort_unstable_by_key(|p| p.id_key);
        self.populate_horizon_enemy_pairs(report);
    }

    fn populate_horizon_enemy_pairs(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        for &pair in &self.horizon.pairs {
            let (ia, ib) = (pair.a as usize, pair.b as usize);
            let (a, b) = (&self.bodies[ia], &self.bodies[ib]);
            if a.party.owner == b.party.owner {
                continue;
            }
            let a_immov = a.party.fixed || a.party.holding;
            let b_immov = b.party.fixed || b.party.holding;
            if a_immov && b_immov {
                continue;
            }
            let base_shares = match (a_immov, b_immov) {
                (true, false) => (SimScalar::ZERO, SimScalar::ONE),
                (false, true) => (SimScalar::ONE, SimScalar::ZERO),
                _ => (SimScalar::HALF, SimScalar::HALF),
            };
            let res =
                (|| -> Result<(SimScalar, (SimScalar, SimScalar), u32), MovementMathError> {
                    let radius_sum = a
                        .policy
                        .radius
                        .checked_add(b.policy.radius)
                        .ok_or(MovementMathError::Unrepresentable)?;
                    let gap_shares = enemy_weights((self.walks[ia], self.walks[ib]), base_shares)?;
                    let p_idx = u32::try_from(self.pairs.len())
                        .map_err(|_| MovementMathError::Unrepresentable)?;
                    Ok((radius_sum, gap_shares, p_idx))
                })();
            match res {
                Ok((radius_sum, gap_shares, p_idx)) => {
                    self.enemy_pairs.push(EnemyPair {
                        pair: p_idx,
                        gap_shares,
                    });
                    self.pairs.push(Pair {
                        a: pair.a,
                        b: pair.b,
                        share_a: base_shares.0,
                        share_b: base_shares.1,
                        hard: true,
                        last: true,
                        nudge_a: None,
                        nudge_b: None,
                        radius_sum,
                        dead_band: SimScalar::ZERO,
                        moving_bound: None,
                        cached: None,
                        cached_at: (0, 0),
                    });
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: a.id,
                    operation: "horizon enemy pair",
                    source,
                }),
            }
        }
    }

    /// Rule `D-H7m′` (plan `2026-11-28-unified-crowd-horizon` §16.3 and §17.3, B-275, mechanism
    /// M9): judges each body *backed* for the coming iteration from the previous iteration's
    /// buffers alone, so visiting order does not matter. A body is backed when it was backed in
    /// that iteration, or when both held in it:
    /// - **cancelled:** its net displacement fell short of half of the longest single-pair ask on
    ///   it, after its Jacobi scaling (`refused_by_terrain`'s half-step test);
    /// - **grounded:** it was in an active contact with a body that is fixed or holding, or was
    ///   held, held by an enemy, pinned or backed.
    ///
    /// Why: `A-2` exists so that a body that cannot move does not take the separation; a body
    /// whose every yield is undone by a body that cannot move cannot move either, so "refused by
    /// a wall" passes through a chain of friends, one body per iteration. Both conditions are
    /// needed: a sandwiched idle friend (`cross`, B-220) is cancelled but not grounded, and a
    /// grounded body that can slide sideways is not cancelled.
    ///
    /// **The latch (§17.1, §17.2).** Once backed, a body stays backed until the solve ends and is
    /// never re-judged within it. Both inputs are measured on the share the body is asked to
    /// take, and `A-2` sets that share to zero once the body is backed, so a judgement made
    /// afresh each iteration negates its own evidence the iteration after it acts: the first form
    /// of the rule released the body, which yielded again and was backed again a few iterations
    /// later, a limit cycle of the Jacobi iteration rather than a fixed point. The backed set
    /// only grows, as in shock propagation (Guendelman, Bridson and Fedkiw, SIGGRAPH 2003):
    /// bodies resting on what cannot move are treated as immovable for the rest of the step, so
    /// the judgement changes at most once per body per solve and cannot cycle. `backed` is
    /// cleared in `prepare_horizon_state`, so it is not carried across ticks. Only `A-2` reads
    /// `backed`. No constant is added.
    fn judge_backed(&mut self) {
        for slot in 0..self.bodies.len() {
            if self.horizon.backed[slot] {
                continue;
            }
            let body = &self.bodies[slot];
            self.horizon.backed[slot] = self.horizon.grounded[slot]
                && fell_short_of_half_its_ask(
                    (self.horizon.iteration_start[slot], body.position),
                    self.horizon.largest_ask[slot],
                    self.horizon.accum[slot].count,
                    body.policy.layer != crate::movement::MovementLayer::Ground,
                );
        }
    }

    fn accumulate_horizon(
        &mut self,
        settings: SolverSettings,
        allow_lateral: bool,
        report: &mut impl FnMut(MovementInvariant),
    ) -> (bool, i128) {
        let n = self.bodies.len();
        self.horizon.accum.clear();
        self.horizon.accum.resize(n, WideAccum::default());
        self.horizon.enemy_accum.clear();
        self.horizon.enemy_accum.resize(n, (0, 0));
        self.horizon.grounded.clear();
        self.horizon.grounded.resize(n, false);
        self.horizon.largest_ask.clear();
        self.horizon.largest_ask.resize(n, 0);
        self.horizon.iteration_start.clear();
        self.horizon
            .iteration_start
            .extend(self.bodies.iter().map(|b| b.position));

        let mut any_active = false;
        let mut excess = 0_i128;
        self.horizon.untolerated = false;
        for p_idx in 0..self.horizon.pairs.len() {
            match self.accumulate_horizon_pair(p_idx, settings, allow_lateral) {
                Ok((pair_active, pair_excess)) => {
                    any_active |= pair_active;
                    excess += pair_excess;
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: self.horizon.pairs[p_idx].id_key.0,
                    operation: "horizon contact pair",
                    source,
                }),
            }
        }
        (any_active, excess)
    }

    /// Adds a pair's cached contribution `c` to both bodies' accumulators and records `D-H7m`'s
    /// inputs: each body's longest ask, and its grounding by a partner that is immovable or
    /// whose `A-2` flag in `held` (held, held by an enemy, pinned or backed) is set.
    fn apply_cached_horizon_pair(
        &mut self,
        (ia, ib): (usize, usize),
        c: CachedHorizonPair,
        held: (bool, bool),
    ) -> (bool, i128) {
        if c.flags & FLAG_UNTOLERATED != 0 {
            self.horizon.untolerated = true;
        }
        if c.flags & FLAG_ACTIVE == 0 {
            return (false, c.pair_excess);
        }
        let immovable = |b: &SolverBody| b.party.fixed || b.party.holding;
        self.horizon.grounded[ia] |= held.1 || immovable(&self.bodies[ib]);
        self.horizon.grounded[ib] |= held.0 || immovable(&self.bodies[ia]);
        let enemy = c.flags & FLAG_ENEMY != 0;
        if c.flags & FLAG_HAS_A != 0 {
            self.horizon.largest_ask[ia] = self.horizon.largest_ask[ia].max(c.ask_a);
            self.horizon.accum[ia].dx += c.dx_a;
            self.horizon.accum[ia].dy += c.dy_a;
            self.horizon.accum[ia].count += 1;
            if enemy {
                self.horizon.enemy_accum[ia].0 += c.dx_a;
                self.horizon.enemy_accum[ia].1 += c.dy_a;
            }
        }
        if c.flags & FLAG_HAS_B != 0 {
            self.horizon.largest_ask[ib] = self.horizon.largest_ask[ib].max(c.ask_b);
            self.horizon.accum[ib].dx += c.dx_b;
            self.horizon.accum[ib].dy += c.dy_b;
            self.horizon.accum[ib].count += 1;
            if enemy {
                self.horizon.enemy_accum[ib].0 += c.dx_b;
                self.horizon.enemy_accum[ib].1 += c.dy_b;
            }
        }
        (true, c.pair_excess)
    }

    // PERFORMANCE RATIONALE:
    // Why: Across 21–56 Jacobi iterations, most pairs either stay outside `min_d - dead_band` in
    //      the Verlet shell or connect bodies whose positions did not move in the previous step.
    // What: Reject non-overlapping Verlet pairs via `within_distance` before `isqrt`, and cache
    //      each pair's exact `i128` contributions keyed by `(moves_a, moves_b)` and `held` (`K-1`)
    //      once `allow_lateral` ends.
    // Trade-off: One `CachedHorizonPair` record per Verlet pair for zero redundant `isqrt` and
    //      128-bit normalizations, bit-identical to recomputing.
    // PERFORMANCE RATIONALE:
    // Why: `D-H7j` (`WP21`, plan §14.4) adds about 28 iterations a tick on `showcase_canyon`, and
    //      most uncached pairs there do not touch, yet paid two `SolverBody` copies and a division.
    // What: Reject a pair farther apart than its radius sum `min_d` from positions and radii
    //      alone; the dead band is never negative, so the full test rejects it too, with the
    //      same cache record (`reject_horizon_pair`).
    // Trade-off: One extra `within_distance` for the few pairs inside `min_d + 1`; bit-identical
    //      (`the_early_pair_rejection_agrees_with_the_dead_band_test`,
    //      `the_extension_speed_up_is_bit_identical`).
    fn accumulate_horizon_pair(
        &mut self,
        p_idx: usize,
        settings: SolverSettings,
        allow_lateral: bool,
    ) -> Result<(bool, i128), MovementMathError> {
        let pair = self.horizon.pairs[p_idx];
        let (ia, ib) = (pair.a as usize, pair.b as usize);
        // `A-2`'s share transfer reads `held` (`D-H7l`): whether the body ended short of half its
        // step whatever refused it, since the question is whether a yielder actually yielded;
        // and `backed` (`D-H7m`): whether its yield was cancelled by a body that cannot move.
        let refused = |slot: usize| {
            self.held[slot]
                || self.horizon.held_by_enemy[slot]
                || self.pinned[slot]
                || self.horizon.backed[slot]
        };
        let held = (refused(ia), refused(ib));
        let moves = (self.steps[ia].moves, self.steps[ib].moves);
        if !allow_lateral && pair.cached_at == moves && pair.cached_held == held {
            if let Some(cached) = pair.cached {
                return Ok(self.apply_cached_horizon_pair((ia, ib), cached, held));
            }
        }
        let (body_a, body_b) = (&self.bodies[ia], &self.bodies[ib]);
        let min_d = body_a.policy.radius.saturating_add(body_b.policy.radius);
        if beyond_radius_sum(body_a.position, body_b.position, min_d) {
            return Ok(self.reject_horizon_pair(p_idx, allow_lateral, moves, held));
        }
        let (a, b) = (*body_a, *body_b);
        let friends = a.party.owner == b.party.owner;
        let hard_pair =
            !friends || a.party.holding || b.party.holding || a.party.fixed || b.party.fixed;
        let dead_band = if hard_pair {
            SimScalar::ZERO
        } else {
            min_d * SimScalar::from_i32(i32::from(settings.dead_band_permille))
                / SimScalar::from_i32(1_000)
        };
        let active_thresh = min_d.saturating_sub(dead_band);
        if !within_distance(a.position, b.position, i128::from(active_thresh.raw()) + 1) {
            return Ok(self.reject_horizon_pair(p_idx, allow_lateral, moves, held));
        }
        let dist = distance(a.position, b.position)?;
        if dist >= active_thresh {
            return Ok(self.reject_horizon_pair(p_idx, allow_lateral, moves, held));
        }
        let overlap = min_d - dist;
        let n = self.pair_separation_normal((ia, &a), (ib, &b), (min_d, dist))?;
        let action = horizon_pair_action(
            &a,
            &b,
            (
                self.horizon.committed_steps[ia],
                self.horizon.committed_steps[ib],
            ),
            held,
            (self.horizon.follows[ia], self.horizon.follows[ib]),
            settings.moving_friends_push,
        )?;
        let pair_excess = if friends && !(a.party.holding && b.party.holding) {
            let mov_bound = friend_moving_bound(min_d, settings.moving_overlap_permille);
            i128::from((overlap - mov_bound).max(SimScalar::ZERO).raw())
        } else {
            0
        };
        let mut contrib = build_cached_pair_contrib(n, overlap, friends, pair_excess, action);
        if friends
            && !(a.party.holding && b.party.holding)
            && (a.party.moving || b.party.moving)
            && overlap * SimScalar::from_i32(1_000)
                > min_d * SimScalar::from_i32(i32::from(settings.moving_overlap_permille))
        {
            contrib.flags |= FLAG_UNTOLERATED;
        }
        if !allow_lateral {
            self.horizon.pairs[p_idx].cached_at = moves;
            self.horizon.pairs[p_idx].cached_held = held;
            self.horizon.pairs[p_idx].cached = Some(contrib);
        }
        if !res_is_active(contrib) {
            return Ok(self.apply_cached_horizon_pair((ia, ib), contrib, held));
        }
        let res = self.apply_cached_horizon_pair((ia, ib), contrib, held);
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
        Ok(res)
    }

    /// Records a pair that does not touch beyond its dead band as contributing nothing, keyed
    /// like every cached pair (`K-1`) once lateral parting ends; returns the pair's
    /// `(active, excess)`, which is `(false, 0)`.
    fn reject_horizon_pair(
        &mut self,
        p_idx: usize,
        allow_lateral: bool,
        moves: (u32, u32),
        held: (bool, bool),
    ) -> (bool, i128) {
        if !allow_lateral {
            let pair = &mut self.horizon.pairs[p_idx];
            pair.cached_at = moves;
            pair.cached_held = held;
            pair.cached = Some(CachedHorizonPair::default());
        }
        (false, 0)
    }

    /// Computes the unit separation normal from `a` toward `b`, peeling deeply stacked engaged
    /// allies onto the ring tangent and head-on continuing combat allies onto the perpendicular.
    fn pair_separation_normal(
        &self,
        (ia, a): (usize, &SolverBody),
        (_ib, b): (usize, &SolverBody),
        (min_d, dist): (SimScalar, SimScalar),
    ) -> Result<SimVec2, MovementMathError> {
        let mut n = if dist > min_d / SimScalar::from_i32(4) {
            direction(b.position, a.position)?
        } else {
            let snap_n = match direction(b.start, a.start) {
                Ok(dir) => dir,
                Err(_) => direction(b.position, a.position)?,
            };
            if snap_n == SimVec2::ZERO {
                SimVec2::X_AXIS
            } else {
                snap_n
            }
        };
        if a.party.owner == b.party.owner
            && a.party.engaged
            && b.party.engaged
            && dist <= min_d * SimScalar::from_i32(3) / SimScalar::from_i32(4)
        {
            if let Some(ring_a) = self.rings.get(ia).copied().flatten() {
                let centre = self.bodies[ring_a.target as usize].position;
                let rad = direction(a.position, centre)?;
                if rad != SimVec2::ZERO {
                    let tang = SimVec2::new(-rad.y, rad.x);
                    if checked_dot(n, tang)?.abs() < SimScalar::ONE / SimScalar::from_i32(4) {
                        n = tang;
                    }
                }
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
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

    fn test_settings() -> SolverSettings {
        SolverSettings {
            iterations: 12,
            crowd_iterations: 12,
            dead_band_permille: 10,
            moving_overlap_permille: 50,
            moving_friends_push: true,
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

    /// Amendment 7 `WP17` item 1: a walk whose step is not representable in Q32.32 is reported as
    /// `horizon enemy hold record` by `record_initial_enemy_holds`, not skipped silently.
    #[test]
    fn an_unrepresentable_walk_is_reported_by_the_enemy_hold_record() {
        let mut solver = ContactSolver::default();
        let far = SimVec2::new(SimScalar::from_raw(i64::MAX), SimScalar::ZERO);
        let near = SimVec2::new(SimScalar::from_raw(i64::MIN + 1), SimScalar::ZERO);
        solver.bodies.push(make_body(
            (1, 0, 10),
            (false, false, false),
            (near, far),
            s(1, 2),
        ));
        solver.walks = vec![Walk {
            from: near,
            committed: far,
        }];
        solver.horizon.committed_steps = vec![pt(1, 4, 0, 1)];
        solver.horizon.held_by_enemy = vec![false];
        let mut faults = Vec::new();
        solver.record_initial_enemy_holds(&mut |f| faults.push(f));
        assert!(
            faults.iter().any(|f| matches!(
                f,
                MovementInvariant::Arithmetic {
                    operation: "horizon enemy hold record",
                    ..
                }
            )),
            "{faults:?}"
        );
        assert!(!solver.horizon.held_by_enemy[0]);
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
        assert_eq!(canonical[2].1, pt(10, 1, 11, 1));

        // A backed chain (`D-H7m`): idle friends grounded by a wall-held front, two walkers
        // pressing in, in a corridor; `backed` is judged from the previous iteration's buffers.
        let chain: Vec<SolverBody> = (0..4_i32)
            .map(|i| {
                let at = SimVec2::new(s(20 + 9 * i, 10), s(5, 1));
                let id = u32::try_from(i + 1).unwrap_or(0);
                make_body((id, 0, 10), (false, false, true), (at, at), s(1, 2))
            })
            .chain([
                make_body(
                    (5, 0, 10),
                    (false, false, false),
                    (pt(54, 10, 5, 1), pt(50, 10, 5, 1)),
                    s(1, 2),
                ),
                make_body(
                    (6, 0, 10),
                    (false, false, false),
                    (pt(63, 10, 5, 1), pt(59, 10, 5, 1)),
                    s(1, 2),
                ),
            ])
            .collect();
        let chain_order = |order: &[usize]| -> Vec<(EntityId, SimVec2)> {
            let solver = solve_in_corridor(order.iter().map(|&idx| chain[idx]).collect());
            let mut out: Vec<_> = solver.bodies.iter().map(|b| (b.id, b.position)).collect();
            out.sort_by_key(|&(id, _)| id);
            out
        };
        let canonical = chain_order(&[0, 1, 2, 3, 4, 5]);
        assert_eq!(canonical, chain_order(&[5, 4, 3, 2, 1, 0]));
        assert_eq!(canonical, chain_order(&[3, 0, 5, 1, 4, 2]));
        assert_eq!(canonical, chain_order(&[2, 5, 0, 4, 3, 1]));
    }

    #[test]
    fn twenty_four_body_crush_cannot_breach_hold_position_plug() -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
        let plug_pos = pt(12, 1, 12, 1);
        solver.bodies.push(make_body(
            (100, 1, 10),
            (true, false, false),
            (plug_pos, plug_pos),
            s(1, 2),
        ));
        for row in 0..6_u32 {
            for col in 0..4_u32 {
                let id = row * 4 + col + 1;
                let rx = i32::try_from(row).map_err(|_| MovementMathError::Unrepresentable)?;
                let cy = i32::try_from(col).map_err(|_| MovementMathError::Unrepresentable)?;
                let start = SimVec2::new(s(110 - rx * 7, 10), s(114 + cy * 4, 10));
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
        for _ in 0..40 {
            solver.walks.clear();
            for b in &mut solver.bodies {
                if b.id == EntityId(100) {
                    solver.walks.push(Walk {
                        committed: b.position,
                        from: b.start,
                    });
                } else {
                    b.start = b.position;
                    b.position = SimVec2::new(b.position.x + s(6, 100), b.position.y);
                    b.party.moving = true;
                    solver.walks.push(Walk {
                        committed: b.position,
                        from: b.start,
                    });
                }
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
            let d = distance(b.position, plug_pos)?;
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
        Ok(())
    }

    #[test]
    fn terrain_held_friend_transfers_full_share_to_partner() -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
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
        assert!(solver.held_by_terrain[0], "body 0 held by terrain");
        let sep = distance(solver.bodies[0].position, solver.bodies[1].position)?;
        assert!(sep >= s(99, 100), "full separation achieved: {sep:?}");
        Ok(())
    }

    #[test]
    fn stacked_engaged_friends_peel_apart_along_ring_without_leaving_band(
    ) -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
        let target_pos = pt(10, 1, 10, 1);
        solver.bodies.push(make_body(
            (1, 1, 10),
            (true, false, false),
            (target_pos, target_pos),
            s(1, 2),
        ));
        let mut a = make_body(
            (2, 0, 10),
            (false, true, false),
            (pt(89, 10, 10, 1), pt(89, 10, 10, 1)),
            s(1, 2),
        );
        let mut b = make_body(
            (3, 0, 10),
            (false, true, false),
            (pt(891, 100, 10, 1), pt(891, 100, 10, 1)),
            s(1, 2),
        );
        a.party.nudge = Some(-SimVec2::X_AXIS);
        b.party.nudge = Some(-SimVec2::X_AXIS);
        solver.bodies.push(a);
        solver.bodies.push(b);
        let ring = Ring {
            target: 0,
            min: SimScalar::ZERO,
            max: s(12, 10),
        };
        solver.rings = vec![None, Some(ring), Some(ring)];
        solver.horizon.top_speeds = vec![s(1, 8); 3];
        let mut settings = test_settings();
        settings.iterations = 21;
        settings.crowd_iterations = 21;
        let mut faults = Vec::new();
        solver.solve_horizon(
            (settings, (24, 24)),
            |_, _| true,
            |_, target| Ok(Some(target)),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "{faults:?}");
        let sep = distance(solver.bodies[1].position, solver.bodies[2].position)?;
        assert!(
            sep >= s(95, 100),
            "stacked engaged allies peeled apart: {sep:?}"
        );
        for idx in [1, 2] {
            let d_tgt = distance(solver.bodies[idx].position, solver.bodies[0].position)?;
            assert!(d_tgt <= ring.max, "stayed inside weapon band: {d_tgt:?}");
        }
        Ok(())
    }

    #[test]
    fn straddling_movers_part_idle_ally_unidirectionally_via_rear_pinch_cone(
    ) -> Result<(), MovementMathError> {
        // Two straddling eastbound movers at `(9.0, 9.65)` and `(9.0, 10.35)` (`±0.35` off
        // `y = 10.0`, within `SOLVER_LATERAL_PINCH_CONE = 0.50`) nudge `yielder` consistently to
        // the same side (`yielder.id` parity) instead of cancelling `±y` to zero.
        let yielder_even = make_body(
            (10, 0, 10),
            (false, false, true),
            (pt(10, 1, 10, 1), pt(10, 1, 10, 1)),
            s(5, 8),
        );
        let yielder_odd = make_body(
            (11, 0, 10),
            (false, false, true),
            (pt(10, 1, 10, 1), pt(10, 1, 10, 1)),
            s(5, 8),
        );
        let mover_south = make_body(
            (2, 0, 10),
            (false, false, false),
            (pt(90, 10, 965, 100), pt(92, 10, 965, 100)),
            s(3, 8),
        );
        let mover_north = make_body(
            (3, 0, 10),
            (false, false, false),
            (pt(90, 10, 1035, 100), pt(92, 10, 1035, 100)),
            s(3, 8),
        );
        let step = pt(2, 10, 0, 1);
        let imp_s_even =
            lateral_parting_impulse(&mover_south, &yielder_even, step, s(2, 10), s(1, 5))?;
        let imp_n_even =
            lateral_parting_impulse(&mover_north, &yielder_even, step, s(2, 10), s(1, 5))?;
        assert!(imp_s_even.y > SimScalar::ZERO && imp_n_even.y > SimScalar::ZERO);

        let imp_s_odd =
            lateral_parting_impulse(&mover_south, &yielder_odd, step, s(2, 10), s(1, 5))?;
        let imp_n_odd =
            lateral_parting_impulse(&mover_north, &yielder_odd, step, s(2, 10), s(1, 5))?;
        assert!(imp_s_odd.y < SimScalar::ZERO && imp_n_odd.y < SimScalar::ZERO);
        Ok(())
    }
    /// Plays the extension's decisions for a crowd whose summed excess runs through `excesses`
    /// from iteration 22 on, after a best excess of `start` at the fixed iterations; returns the
    /// iterations it continues.
    fn continued(pass: CrowdPass, start: i128, excesses: &[i128]) -> Vec<u16> {
        let (mut best, mut flat) = (Some(start), 0_u8);
        let mut out = Vec::new();
        for (iteration, &excess) in (SOLVER_HORIZON_TERRAIN_PINCH_ITERATIONS..).zip(excesses) {
            if !crowd_extension_continues(pass, iteration, excess, &mut best, &mut flat) {
                break;
            }
            out.push(iteration);
        }
        out
    }

    /// `D-H7j` (§14.10 test 5.7, the plateau half): a terrain-pinched crowd with a pair beyond
    /// the catalog's tolerance continues past the pinch cap of 22 iterations while its summed
    /// excess falls by the pinch test's 1/64 an iteration; without such a pair it stops at the
    /// cap as before.
    #[test]
    fn a_pinched_crowd_continues_past_the_cap_only_while_it_converges_beyond_tolerance() {
        let falling: Vec<i128> = (0..10).map(|k| 6_400 - 200 * k).collect();
        let beyond = CrowdPass {
            terrain_pinched: true,
            untolerated: true,
        };
        let within = CrowdPass {
            untolerated: false,
            ..beyond
        };
        assert_eq!(
            continued(beyond, 6_500, &falling),
            (22..32).collect::<Vec<u16>>()
        );
        assert_eq!(continued(within, 6_500, &falling), vec![22]);
    }

    /// `D-H7j` (§14.10 test 5.7, green before and after): a pinch the terrain holds still stops
    /// at the plateau. An excess not below the best by 1/64 of it is flat, and the pinched
    /// crowd stops after one flat iteration, beyond tolerance or not; an excess of zero stops at
    /// once.
    #[test]
    fn a_pinch_the_terrain_holds_stops_at_the_plateau() {
        let pass = CrowdPass {
            terrain_pinched: true,
            untolerated: true,
        };
        // 6,400 / 64 = 100: an excess within 100 of the best is flat.
        let plateau: Vec<i128> = (1..10).map(|k| 6_400 - 5 * k).collect();
        assert_eq!(continued(pass, 6_400, &plateau), vec![22]);
        assert_eq!(continued(pass, 6_400, &[0, 0]), Vec::<u16>::new());
    }
    /// `WP21`'s exact speed-up (§14.10 test 5.8, the predicate's half): a pair rejected early
    /// because its centres stand beyond the radius sum is rejected by the full dead-band test
    /// too, for every dead band the catalog may set (validated `0 < dead_band_permille < 1000`),
    /// over a sweep of radius sums and offsets that straddle the boundary by single raw units.
    #[test]
    fn the_early_pair_rejection_agrees_with_the_dead_band_test() {
        let origin = SimVec2::ZERO;
        for min_d in [s(3, 4), s(1, 1), s(5, 4), s(2, 1), s(15, 4)] {
            for permille in [1_i32, 10, 50, 500, 999] {
                let dead_band = min_d * SimScalar::from_i32(permille) / SimScalar::from_i32(1_000);
                let active_thresh = min_d.saturating_sub(dead_band);
                for extra in [-3_i64, -1, 0, 1, 2, 3, 1 << 20, 1 << 32] {
                    for (dx, dy, hypot) in [(1, 0, 1), (0, 1, 1), (3, 4, 5), (5, 12, 13)] {
                        let r = SimScalar::from_raw(min_d.raw().saturating_add(extra));
                        let k = SimScalar::ONE / SimScalar::from_i32(hypot);
                        let at = SimVec2::new(
                            r * k * SimScalar::from_i32(dx),
                            r * k * SimScalar::from_i32(dy),
                        );
                        if beyond_radius_sum(origin, at, min_d) {
                            assert!(
                                !within_distance(origin, at, i128::from(active_thresh.raw()) + 1),
                                "min_d {min_d:?} permille {permille} at {at:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Two idle friends overlapping at `(2, 5)` and `(2.8, 5)`, ready for one direct call of
    /// `accumulate_horizon_pair`.
    fn a2_pair() -> ContactSolver {
        let (pa, pb) = (pt(2, 1, 5, 1), pt(28, 10, 5, 1));
        let mut solver = ContactSolver {
            bodies: vec![
                make_body((1, 0, 10), (false, false, false), (pa, pa), s(1, 2)),
                make_body((2, 0, 10), (false, false, false), (pb, pb), s(1, 2)),
            ],
            steps: vec![BodyStep::default(); 2],
            pinned: vec![false; 2],
            ..ContactSolver::default()
        };
        solver.horizon.held_by_enemy = vec![false; 2];
        solver.horizon.backed = vec![false; 2];
        solver.horizon.grounded = vec![false; 2];
        solver.horizon.largest_ask = vec![0; 2];
        solver.horizon.committed_steps = vec![SimVec2::ZERO; 2];
        solver.horizon.follows = vec![None; 2];
        solver.horizon.top_speeds = vec![s(1, 8); 2];
        solver.horizon.accum = vec![WideAccum::default(); 2];
        solver.horizon.enemy_accum = vec![(0, 0); 2];
        solver.horizon.pairs = vec![HorizonPair {
            a: 0,
            b: 1,
            id_key: (EntityId(1), EntityId(2)),
            cached_at: (0, 0),
            cached_held: (false, false),
            cached: None,
        }];
        solver
    }

    /// The accumulators after one direct `accumulate_horizon_pair` on `solver`'s only pair.
    fn a2_accum(solver: &mut ContactSolver) -> (i128, i128, i128, i128) {
        let res = solver.accumulate_horizon_pair(0, test_settings(), false);
        assert!(matches!(res, Ok((true, _))), "{res:?}");
        let acc = &solver.horizon.accum;
        (acc[0].dx, acc[0].dy, acc[1].dx, acc[1].dy)
    }

    /// Plan §15.1 item 1: `A-2`'s share transfer (`accumulate_horizon_pair`) reads `held`
    /// (`D-H7l`: the body ended short of half its step, whatever refused it), not
    /// `held_by_terrain`.
    #[test]
    fn a2_share_transfer_reads_held_not_terrain() {
        let outcomes = flag_readers::outcomes(&[0], a2_pair, a2_accum);
        flag_readers::assert_reads_held(&outcomes);
    }

    /// Plan §16.7 item 6 (`D-H7m`): `A-2`'s share transfer also reads `backed`, exactly as it
    /// reads `held`; the wall readers' tests assert through `flag_readers` that they do not.
    #[test]
    fn a2_share_transfer_reads_backed() {
        let outcomes = flag_readers::outcomes(&[0], a2_pair, a2_accum);
        flag_readers::assert_reads_backed(&outcomes);
    }

    /// The terrain probe of a test scene.
    type TestTerrain = fn(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>;

    /// A wall at `x = 2` (centres keep `x >= 2`), as the terrain probe answers.
    const WALL_AT_TWO: TestTerrain =
        |_, target| Ok(Some(SimVec2::new(target.x.max(s(2, 1)), target.y)));

    /// A one-wide corridor along `y = 5` closed by a wall at `x = 2`: centres of radius-`1/2`
    /// bodies keep `y = 5` and `x >= 2`, so a chain cannot step aside.
    const CORRIDOR_AT_FIVE: TestTerrain =
        |_, target| Ok(Some(SimVec2::new(target.x.max(s(2, 1)), s(5, 1))));

    /// One `solve_horizon` of `bodies` with weapon `rings` against `terrain`, each body's walk
    /// running from its `start` to its `position`; returns the solver.
    fn solve_scene(
        bodies: Vec<SolverBody>,
        rings: Vec<Option<Ring>>,
        terrain: TestTerrain,
    ) -> ContactSolver {
        solve_scene_with(bodies, rings, terrain, test_settings())
    }

    /// [`solve_scene`] under `settings` instead of [`test_settings`].
    fn solve_scene_with(
        bodies: Vec<SolverBody>,
        rings: Vec<Option<Ring>>,
        terrain: TestTerrain,
        settings: SolverSettings,
    ) -> ContactSolver {
        let n = bodies.len();
        let mut solver = ContactSolver {
            walks: bodies
                .iter()
                .map(|b| Walk {
                    committed: b.position,
                    from: b.start,
                })
                .collect(),
            bodies,
            rings,
            ..ContactSolver::default()
        };
        solver.horizon.top_speeds = vec![s(1, 8); n];
        let mut faults = Vec::new();
        solver.solve_horizon((settings, (32, 32)), |_, _| true, terrain, &mut |f| {
            faults.push(f);
        });
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
        solver
    }

    /// [`solve_scene`] against [`WALL_AT_TWO`], without weapon rings.
    fn solve_against_wall(bodies: Vec<SolverBody>) -> ContactSolver {
        let n = bodies.len();
        solve_scene(bodies, vec![None; n], WALL_AT_TWO)
    }

    /// [`solve_scene`] in [`CORRIDOR_AT_FIVE`], without weapon rings.
    fn solve_in_corridor(bodies: Vec<SolverBody>) -> ContactSolver {
        let n = bodies.len();
        solve_scene(bodies, vec![None; n], CORRIDOR_AT_FIVE)
    }

    /// Overlap of bodies `i` and `j` of `solver` (world units, at least zero).
    fn overlap(solver: &ContactSolver, i: usize, j: usize) -> Result<SimScalar, MovementMathError> {
        let (a, b) = (&solver.bodies[i], &solver.bodies[j]);
        let min_d = a.policy.radius.saturating_add(b.policy.radius);
        Ok((min_d - distance(a.position, b.position)?).max(SimScalar::ZERO))
    }

    /// Runs the first `iterations` of Sub-Pass A of `solve_horizon` on `bodies` with weapon `rings`
    /// in [`CORRIDOR_AT_FIVE`] (the solve's own steps, in its order), and returns which bodies
    /// were judged backed in any of them.
    fn ever_backed(
        bodies: Vec<SolverBody>,
        rings: Vec<Option<Ring>>,
        iterations: u16,
    ) -> Vec<bool> {
        let n = bodies.len();
        let mut solver = ContactSolver {
            walks: bodies
                .iter()
                .map(|b| Walk {
                    committed: b.position,
                    from: b.start,
                })
                .collect(),
            bodies,
            rings,
            ..ContactSolver::default()
        };
        solver.horizon.top_speeds = vec![s(1, 8); n];
        let (map, settings) = ((32, 32), test_settings());
        let (mut connected, mut terrain) =
            (|_: &SolverBody, _: &SolverBody| true, CORRIDOR_AT_FIVE);
        let mut faults = Vec::new();
        let mut report = |f| faults.push(f);
        let mut done = SolveReport::default();
        solver.start_horizon();
        solver.prepare_horizon_state(n, &mut report);
        solver.place_committed((map, settings), &mut connected, &mut terrain, &mut report);
        solver.record_initial_enemy_holds(&mut report);
        solver.rebuild_horizon_pairs(
            (map, settings),
            SimScalar::ZERO,
            false,
            &mut connected,
            &mut report,
        );
        let mut seen = vec![false; n];
        for iteration in 1..=iterations {
            if iteration > 1 {
                solver.judge_backed();
                for (seen, &backed) in seen.iter_mut().zip(&solver.horizon.backed) {
                    *seen |= backed;
                }
            }
            solver.accumulate_horizon(
                settings,
                iteration <= SOLVER_LATERAL_PARTING_ITERATIONS,
                &mut report,
            );
            solver.apply_horizon_iteration(
                (map, settings, &mut done),
                (&mut connected, &mut terrain),
                &mut report,
            );
        }
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
        seen
    }

    /// An idle friend (id 2) at `(x, 5)` and a walker (id 3) that walked `0.4` along `-x` to
    /// `(x + 0.7, 5)`, overlapping it by `0.3`; radii `1/2`.
    fn idle_and_walker(x: SimScalar) -> [SolverBody; 2] {
        let at = SimVec2::new(x, s(5, 1));
        let walked = SimVec2::new(x + s(7, 10), s(5, 1));
        let from = SimVec2::new(x + s(11, 10), s(5, 1));
        [
            make_body((2, 0, 10), (false, false, true), (at, at), s(1, 2)),
            make_body((3, 0, 10), (false, false, false), (from, walked), s(1, 2)),
        ]
    }

    /// Plan §16.7 item 1 (`D-H7m`, B-275): an idle friend pressed between a walker and an idle
    /// friend the wall holds cannot yield, so the walker takes the separation (`A-2`) instead of
    /// the 2/98 an idle yielder gives a mover.
    #[test]
    fn a_body_backed_by_a_wall_held_chain_hands_the_push_to_its_partner(
    ) -> Result<(), MovementMathError> {
        let front = pt(2, 1, 5, 1);
        let [backed, walker] = idle_and_walker(s(29, 10));
        let solver = solve_against_wall(vec![
            make_body((1, 0, 10), (false, false, true), (front, front), s(1, 2)),
            backed,
            walker,
        ]);
        let (backed_x, walker_x) = (solver.bodies[1].position.x, solver.bodies[2].position.x);
        assert!(
            backed_x >= s(289, 100),
            "the backed friend is not pressed toward the wall: x = {backed_x:?}"
        );
        assert!(
            walker_x >= s(375, 100),
            "the walker takes the separation: x = {walker_x:?}"
        );
        assert!(overlap(&solver, 1, 2)? <= s(2, 100));
        Ok(())
    }

    /// Plan §16.7 item 2 (`cross`, B-220 guard): an idle friend sandwiched between two walkers is
    /// cancelled but grounded by nothing that cannot move, so it is never backed and is still
    /// parted (2/98 from each walker).
    #[test]
    fn a_sandwiched_idle_friend_is_still_parted() -> Result<(), MovementMathError> {
        let idle = pt(5, 1, 5, 1);
        let solver = solve_against_wall(vec![
            make_body(
                (1, 0, 10),
                (false, false, false),
                (pt(36, 10, 5, 1), pt(42, 10, 5, 1)),
                s(1, 2),
            ),
            make_body((2, 0, 10), (false, false, true), (idle, idle), s(1, 2)),
            make_body(
                (3, 0, 10),
                (false, false, false),
                (pt(64, 10, 51, 10), pt(58, 10, 51, 10)),
                s(1, 2),
            ),
        ]);
        assert!(!solver.horizon.backed.contains(&true), "no body is backed");
        let parted = distance(solver.bodies[1].position, idle)?;
        assert!(parted >= s(1, 10), "the idle friend is parted: {parted:?}");
        Ok(())
    }

    /// Plan §16.7 item 3: an idle friend touching a Hold Position friend is grounded, but a walker
    /// pressing it obliquely lets it slide sideways, so it is not cancelled and still yields.
    #[test]
    fn a_grounded_body_that_can_slide_still_yields() -> Result<(), MovementMathError> {
        let hold = pt(5, 1, 5, 1);
        let idle = pt(595, 100, 5, 1);
        let solver = solve_against_wall(vec![
            make_body((1, 0, 10), (true, false, false), (hold, hold), s(1, 2)),
            make_body((2, 0, 10), (false, false, true), (idle, idle), s(1, 2)),
            make_body(
                (3, 0, 10),
                (false, false, false),
                (pt(66, 10, 58, 10), pt(62, 10, 54, 10)),
                s(1, 2),
            ),
        ]);
        assert!(
            !solver.horizon.backed[1],
            "the sliding friend is not backed"
        );
        let yielded = distance(solver.bodies[1].position, idle)?;
        assert!(yielded >= s(1, 10), "the friend slid aside: {yielded:?}");
        assert_eq!(solver.bodies[0].position, hold, "Hold Position never moves");
        Ok(())
    }

    /// The walker–chain overlap left after the solve must not exceed the `0.3` it walked in with.
    fn walker_not_crushed(
        solver: &ContactSolver,
        chain: usize,
        walker: usize,
    ) -> Result<(), MovementMathError> {
        let left = overlap(solver, chain, walker)?;
        assert!(left < s(3, 10), "the walker eased off the chain: {left:?}");
        Ok(())
    }

    /// Plan §16.7 item 5 (owner rule: Hold Position never moves): a Hold Position friend grounds
    /// the idle friend a walker presses into it, and the holder does not move.
    #[test]
    fn a_hold_position_friend_grounds_a_chain_and_never_moves() -> Result<(), MovementMathError> {
        let hold = pt(25, 10, 5, 1);
        let [idle, walker] = idle_and_walker(s(34, 10));
        let chain = vec![
            make_body((1, 0, 10), (true, false, false), (hold, hold), s(1, 2)),
            idle,
            walker,
        ];
        let backed = ever_backed(chain.clone(), vec![None; 3], 12);
        assert_eq!(
            backed,
            [false, true, false],
            "the holder grounds the idle friend"
        );
        let solver = solve_in_corridor(chain);
        assert_eq!(solver.bodies[0].position, hold, "Hold Position never moves");
        walker_not_crushed(&solver, 1, 2)
    }

    /// Plan §16.7 item 5 (owner rule: allies nudge an attacker only within its weapon band): an
    /// attacker at the edge of its band, refused by the band, grounds the idle friend a walker
    /// presses into it, and it moves only inside its band; its enemy target does not move.
    #[test]
    fn an_attacker_at_its_band_edge_grounds_a_chain_and_moves_only_in_band(
    ) -> Result<(), MovementMathError> {
        // The target stands off the corridor ahead of the attacker, so the chain's push along
        // `-x` would carry the attacker out of its band.
        let target = pt(45, 10, 7, 1);
        let attacker_at = pt(25, 10, 5, 1);
        let ring = Ring {
            target: 0,
            min: SimScalar::ZERO,
            max: distance(attacker_at, target)?,
        };
        let mut attacker = make_body(
            (4, 0, 10),
            (false, true, false),
            (attacker_at, attacker_at),
            s(1, 2),
        );
        attacker.party.nudge = Some(-SimVec2::X_AXIS);
        let [idle, walker] = idle_and_walker(s(34, 10));
        let chain = vec![
            make_body((1, 1, 10), (true, false, false), (target, target), s(1, 2)),
            attacker,
            idle,
            walker,
        ];
        let rings = vec![None, Some(ring), None, None];
        let backed = ever_backed(chain.clone(), rings.clone(), 12);
        assert!(
            backed[2],
            "the attacker at its band edge grounds the idle friend"
        );
        let solver = solve_scene(chain, rings, CORRIDOR_AT_FIVE);
        assert_eq!(solver.bodies[0].position, target, "the enemy does not move");
        let reach = distance(solver.bodies[1].position, target)?;
        assert!(
            reach <= ring.max,
            "the attacker stays in its band: {reach:?}"
        );
        walker_not_crushed(&solver, 2, 3)
    }

    /// Plan §16.7 item 5 (owner rule: enemies never push): a friend whose walk into an idle enemy
    /// `E-2` limits grounds the idle friend a walker presses into it, and the enemy does not move.
    #[test]
    fn an_enemy_limited_body_grounds_a_chain_and_no_enemy_moves() -> Result<(), MovementMathError> {
        let enemy = pt(25, 10, 5, 1);
        let [idle, walker] = idle_and_walker(s(43, 10));
        let chain = vec![
            make_body((1, 1, 10), (false, false, true), (enemy, enemy), s(1, 2)),
            make_body(
                (4, 0, 10),
                (false, false, false),
                (pt(36, 10, 5, 1), pt(34, 10, 5, 1)),
                s(1, 2),
            ),
            idle,
            walker,
        ];
        let backed = ever_backed(chain.clone(), vec![None; 4], 12);
        assert!(
            backed[2],
            "the enemy-limited friend grounds the idle friend"
        );
        let solver = solve_in_corridor(chain);
        assert_eq!(solver.bodies[0].position, enemy, "the enemy does not move");
        walker_not_crushed(&solver, 2, 3)
    }

    /// Plan §16.7 item 4 (`D-H7m`): `backed` is judged from the previous iteration's buffers and
    /// reaches one more body of a chain each iteration, outward from a held body.
    #[test]
    fn backed_reaches_one_more_body_each_iteration_from_the_previous_iteration() {
        let bodies: Vec<SolverBody> = (0..5_i32)
            .map(|i| {
                let at = SimVec2::new(s(20 + 9 * i, 10), s(5, 1));
                let id = u32::try_from(i + 1).unwrap_or(0);
                make_body((id, 0, 10), (false, false, true), (at, at), s(1, 2))
            })
            .collect();
        let n = bodies.len();
        let mut solver = ContactSolver {
            bodies,
            ..ContactSolver::default()
        };
        let mut faults = Vec::new();
        let mut report = |f| faults.push(f);
        solver.start_horizon();
        solver.prepare_horizon_state(n, &mut report);
        solver.rebuild_horizon_pairs(
            ((32, 32), test_settings()),
            SimScalar::ZERO,
            false,
            &mut |_, _| true,
            &mut report,
        );
        solver.held[0] = true;
        for reach in 1..n {
            solver.accumulate_horizon(test_settings(), false, &mut report);
            solver.judge_backed();
            // The held front body is itself backed once its partner is: refused anyway.
            let expected: Vec<bool> = (0..n)
                .map(|slot| (1..=reach).contains(&slot) || (slot == 0 && reach >= 2))
                .collect();
            assert_eq!(
                solver.horizon.backed, expected,
                "after {reach} judgement(s)"
            );
        }
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
    }

    /// The roles of the traced tick (plan §17.1, built directly): an idle front body the wall at
    /// `x = 2` holds, two touching idle friends behind it, and two walkers pressing in along
    /// `-x`, the nearer one overlapping the second idle friend by `0.3`; radii `1/2`.
    fn wall_held_chain_with_walkers() -> Vec<SolverBody> {
        let idle = |id: u32, x: i32| {
            let at = pt(x, 10, 5, 1);
            make_body((id, 0, 10), (false, false, true), (at, at), s(1, 2))
        };
        let walker = |id: u32, from: i32, to: i32, y: i32| {
            make_body(
                (id, 0, 10),
                (false, false, false),
                (pt(from, 10, y, 10), pt(to, 10, y, 10)),
                s(1, 2),
            )
        };
        vec![
            idle(1, 20),
            idle(2, 30),
            idle(3, 40),
            walker(4, 51, 47, 52),
            walker(5, 59, 55, 47),
        ]
    }

    /// Settings whose Sub-Pass A runs its two fixed iterations and then at most `cap` in all.
    fn capped_settings(cap: u16) -> SolverSettings {
        SolverSettings {
            iterations: 2,
            crowd_iterations: cap,
            ..test_settings()
        }
    }

    /// Plan §17.5 item 1 (`D-H7m′`, §17.1): a backed body stays backed for the rest of the solve.
    /// Every capped solve shares the iterations of a shorter one, so a body backed when the solve
    /// ends at cap *k* is backed when it ends at any larger cap; the first form released a backed
    /// body the iteration after `A-2` took its share, since its ask was then zero.
    #[test]
    fn a_backed_body_stays_backed_for_the_rest_of_the_solve() {
        let backed_at: Vec<Vec<bool>> = (2..=24)
            .map(|cap| {
                let solver = solve_scene_with(
                    wall_held_chain_with_walkers(),
                    vec![None; 5],
                    WALL_AT_TWO,
                    capped_settings(cap),
                );
                solver.horizon.backed
            })
            .collect();
        assert!(
            backed_at.iter().any(|b| b.contains(&true)),
            "the scene backs a body at some cap"
        );
        for (k, earlier) in backed_at.iter().enumerate() {
            for (later_k, later) in backed_at.iter().enumerate().skip(k + 1) {
                for slot in 0..earlier.len() {
                    assert!(
                        !earlier[slot] || later[slot],
                        "body {slot} backed at cap {} is released at cap {}",
                        k + 2,
                        later_k + 2
                    );
                }
            }
        }
    }

    /// Plan §17.5 item 2 (`D-H7m′`): a backed body whose ask `A-2` has emptied, and which is no
    /// longer grounded, is not released by `judge_backed`.
    #[test]
    fn a_backed_body_with_no_ask_left_is_not_released() {
        let at = pt(3, 1, 5, 1);
        let mut solver = ContactSolver {
            bodies: vec![make_body(
                (1, 0, 10),
                (false, false, true),
                (at, at),
                s(1, 2),
            )],
            ..ContactSolver::default()
        };
        solver.horizon.backed = vec![true];
        solver.horizon.grounded = vec![false];
        solver.horizon.largest_ask = vec![0];
        solver.horizon.iteration_start = vec![at];
        solver.horizon.accum = vec![WideAccum::default()];
        solver.judge_backed();
        assert_eq!(
            solver.horizon.backed,
            [true],
            "the backed body stays backed"
        );
    }

    /// Plan §17.5 item 3 (`D-H7m′`): `backed` is cleared at the start of each solve. A solve with
    /// walkers backs part of the chain; the next solve of the same solver, with the walkers
    /// removed, starts and ends with no body backed.
    #[test]
    fn backed_is_cleared_at_the_start_of_each_solve() {
        let mut solver = solve_against_wall(wall_held_chain_with_walkers());
        assert!(
            solver.horizon.backed.contains(&true),
            "the first solve backs a body"
        );
        solver.bodies.truncate(3);
        for body in &mut solver.bodies {
            body.start = body.position;
        }
        solver.walks = solver
            .bodies
            .iter()
            .map(|b| Walk {
                committed: b.position,
                from: b.start,
            })
            .collect();
        solver.rings = vec![None; 3];
        let mut faults = Vec::new();
        solver.prepare_horizon_state(3, &mut |f| faults.push(f));
        assert_eq!(
            solver.horizon.backed, [false; 3],
            "the solve starts unbacked"
        );
        solver.solve_horizon(
            (test_settings(), (32, 32)),
            |_, _| true,
            WALL_AT_TWO,
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "unexpected faults: {faults:?}");
        assert_eq!(solver.horizon.backed, [false; 3], "the solve ends unbacked");
    }

    /// Plan §15.1 item 1: the C-3' crowd extension's pinch test counts bodies held by walls
    /// (`held_by_terrain`), not `D-H7l`'s `held`, and needs [`SOLVER_PINCH_MIN_WALL_HELD`] of
    /// them in a crowd of at least [`SOLVER_PINCH_MIN_BODIES`].
    #[test]
    fn terrain_pinch_counts_held_by_terrain_not_held() {
        let crowd = || {
            let bodies = (0..SOLVER_PINCH_MIN_BODIES)
                .map(|i| {
                    let x = SimScalar::from_i32(i32::try_from(i).unwrap_or(0));
                    let at = SimVec2::new(x, SimScalar::ZERO);
                    let id = u32::try_from(i).unwrap_or(0) + 1;
                    make_body((id, 0, 10), (false, false, false), (at, at), s(1, 4))
                })
                .collect();
            ContactSolver {
                bodies,
                ..ContactSolver::default()
            }
        };
        let walls: Vec<usize> = (0..SOLVER_PINCH_MIN_WALL_HELD).collect();
        let outcomes = flag_readers::outcomes(&walls, crowd, |solver| solver.terrain_pinched());
        flag_readers::assert_reads_terrain(&outcomes);
        assert!(outcomes[2], "four bodies held by walls pinch a crowd of 64");
        let fewer = flag_readers::outcomes(&walls[1..], crowd, |solver| solver.terrain_pinched());
        assert_eq!(fewer, [false; 5], "three bodies held by walls do not");
        let small = || {
            let mut solver = crowd();
            solver.bodies.pop();
            solver
        };
        let smaller = flag_readers::outcomes(&walls, small, |solver| solver.terrain_pinched());
        assert_eq!(smaller, [false; 5], "a crowd of 63 is never pinched");
    }
}
