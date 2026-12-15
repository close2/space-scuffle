//! Exact fixed-point weapon-band, ring-projection, and `E-2` enemy gap-closing primitives for
//! `MovementPipeline::Horizon` (plan `docs/plans/2026-11-28-unified-crowd-horizon.md` WP6 &
//! Amendment 5).
//!
//! # Responsibility
//! Provides the self-contained fixed-point contact primitives invoked by [`super::horizon_pass`]
//! and [`super::horizon_band`]:
//! - [`Walk`], [`EnemyPair`], [`Limit`], and [`Ring`]: per-body and per-enemy-pair geometry records
//!   kept alongside [`ContactSolver::bodies`] under `Horizon`;
//! - [`ContactSolver::place_committed`] & [`ContactSolver::bound_enemy_steps`]: `E-2` unilateral
//!   enemy gap-closing bounds (both on Phase 5 committed walks and on each Jacobi/clamp step);
//! - [`ring_step`], [`band_admits`], [`in_band`], [`ContactSolver::keep_bands`],
//!   [`ContactSolver::move_planned`], and [`ContactSolver::restore_bands`]: exact Q32.32 weapon
//!   band projection, bisection scaling, two-stage body application, and end-of-tick band restore.
//!
//! # How it fits
//! Submodule of [`super`] (`solver.rs`) isolating `Horizon`'s band and `E-2` geometry so
//! `MovementPipeline::Solver` carries zero unused state or code paths after `Q0150` (a).
//!
//! # Invariants
//! - 100% platform-independent Q32.32 / `i128` integer arithmetic (zero floats, zero `unwrap_or`
//!   math fallbacks).
//! - Order-independent (`PermDiff == 0`): enemy projections sum in exact Q32.32 and guard scales
//!   take exact minima over canonical `(id_a, id_b)` enemy pairs; `move_planned` steps non-ringed
//!   bodies before snapshotting target centres and stepping ringed bodies.

use super::{
    step_scale, ContactSolver, MovementInvariant, MovementMathError, Pair, SolveReport, SolverBody,
    SolverSettings, PAIR_SLACK,
};
use crate::movement::math::{
    checked_dot, checked_vec_add, checked_vec_neg, checked_vec_scale, checked_vec_sub,
    unit_components, within_distance,
};
use crate::movement::{checked_distance, integer_sqrt};
use sim_types::{SimScalar, SimVec2};

/// Extra closing (`8` raw units of Q32.32) removed by `E-2`'s projection beyond each excess so
/// truncated unit-vector components never leave a projected step above its allowance.
const PROJECTION_SLACK: SimScalar = SimScalar::from_raw(8);

/// Maximum Verlet rebuild rounds within one `Horizon` application (`apply_horizon_iteration`).
pub(super) const REACH_ROUNDS: usize = 4;

/// Maximum rounds of [`ContactSolver::restore_bands`] at the end of a `Horizon` solve.
const RESTORE_ROUNDS: usize = 4;

/// Bisection steps of [`band_scale`] and [`restore_step`] (`2^-16` scale precision).
const BAND_BISECTIONS: u32 = 16;

/// Rounding slack (`2^-24` world units squared in raw `Q32.32^2`) allowed by [`contracts`].
const CONTRACTION_SLACK: i128 = 1 << 40;

/// One body's committed walk this tick (`E-2`, `Horizon` only), parallel to [`ContactSolver::bodies`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Walk {
    /// Committed Phase 5 proposal position, world units: where the body enters the solve.
    pub committed: SimVec2,
    /// Start of the body's committed walk this tick (`body.start` when Phase 5 recorded a step,
    /// otherwise `committed` for teleports/spawns).
    pub from: SimVec2,
}

impl Walk {
    /// The walk vector `committed - from`, world units.
    pub(super) fn step(self) -> Result<SimVec2, MovementMathError> {
        checked_vec_sub(self.committed, self.from)
    }
}

/// An enemy pair indexed in [`ContactSolver::pairs`] together with `E-2`'s frozen gap shares.
#[derive(Debug, Clone, Copy)]
pub(super) struct EnemyPair {
    pub(super) pair: u32,
    pub(super) gap_shares: (SimScalar, SimScalar),
}

/// One enemy pair examined by `E-2` in the current application, with each body's gap allowance.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limit {
    pub(super) a: u32,
    pub(super) b: u32,
    pub(super) toward_b: SimVec2,
    pub(super) allow_a: SimScalar,
    pub(super) allow_b: SimScalar,
}

/// An attacking unit's weapon-band constraint (`Horizon` `WP6`): its target slot in
/// [`ContactSolver::bodies`] and centre-to-centre `[min, max]` weapon band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ring {
    /// Slot of the unit's attack target in [`ContactSolver::bodies`].
    pub target: u32,
    /// Nearest centre distance the weapon reaches, world units (`0` when no minimum range).
    pub min: SimScalar,
    /// Farthest centre distance the weapon reaches, world units.
    pub max: SimScalar,
}

/// A body's planned step in the current application (`None` when stationary/fixed).
pub(super) type Planned = Option<Result<SimVec2, MovementMathError>>;

/// Clamps `2 * longest` raw units into a non-negative `SimScalar` extra reach.
fn clamped_extra_reach(longest: i128) -> SimScalar {
    match i64::try_from(2 * longest) {
        Ok(raw) => SimScalar::from_raw(raw),
        Err(_) => SimScalar::MAX,
    }
}

impl ContactSolver {
    /// Resets per-solve `Horizon` hold, terrain-hold, pin, and extra-reach buffers.
    pub(super) fn start_horizon(&mut self) {
        self.list_extra = SimScalar::ZERO;
        self.held.clear();
        self.held.resize(self.bodies.len(), false);
        self.held_by_terrain.clear();
        self.held_by_terrain.resize(self.bodies.len(), false);
        self.pinned.clear();
        self.pinned.resize(self.bodies.len(), false);
    }

    /// Whether any body has moved by more than half of `PAIR_SLACK + self.list_extra` since the
    /// last `Horizon` pair rebuild.
    pub(super) fn horizon_list_is_stale(&self) -> bool {
        let slack = i128::from(PAIR_SLACK.raw()) + i128::from(self.list_extra.raw());
        let half = slack / 2;
        self.bodies
            .iter()
            .zip(&self.anchors)
            .any(|(body, &anchor)| !within_distance(body.position, anchor, half))
    }

    /// Whether the current pair list may miss an enemy pair that steps of up to `longest` raw L1
    /// units could bring into contact.
    pub(super) fn reach_is_short(&self, longest: i128) -> bool {
        let slack = i128::from(PAIR_SLACK.raw()) + i128::from(self.list_extra.raw());
        let margin = slack / 2 - longest;
        margin < 0
            || self
                .bodies
                .iter()
                .zip(&self.anchors)
                .any(|(body, &anchor)| !within_distance(body.position, anchor, margin))
    }

    /// `E-2` Application 0 (`Horizon`): bounds Phase 5 committed walks from `Walk::from` against
    /// tick-start enemies before friendly Jacobi relaxation begins.
    // PERFORMANCE RATIONALE:
    // Why: Phase 5 walks must be bounded against tick-start enemies before friendly relaxation,
    //      requiring an enemy pair scan with reach `2 * longest_walk` when enemies move.
    // What: Skip completely when fewer than two owners or zero walk length exist; otherwise build
    //       only enemy pairs (`enemies_only = true`) using L1 reach without square roots.
    // Trade-off: One enemy-only spatial-hash pass per active combat tick in exchange for exact
    //            unilateral `E-2` gap-closing bounds (`H-2`).
    pub(super) fn place_committed(
        &mut self,
        (map_size, settings): ((u32, u32), SolverSettings),
        connected: &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) {
        self.limits.clear();
        let mut longest = 0_i128;
        for (b, walk) in self.bodies.iter().zip(&self.walks) {
            if !b.ghost && !b.party.fixed {
                match walk.step() {
                    Ok(step) => longest = longest.max(l1_raw(step)),
                    Err(source) => report(MovementInvariant::Arithmetic {
                        entity: b.id,
                        operation: "contact solver committed walk",
                        source,
                    }),
                }
            }
        }
        let mut owners = self
            .bodies
            .iter()
            .filter(|b| !b.ghost)
            .map(|b| b.party.owner);
        let first = owners.next();
        if longest == 0 || owners.all(|owner| Some(owner) == first) {
            return;
        }
        let extra = clamped_extra_reach(longest);
        for (body, walk) in self.bodies.iter_mut().zip(&self.walks) {
            if !body.party.fixed {
                body.position = walk.from;
            }
        }
        self.rebuild_horizon_pairs((map_size, settings), extra, true, connected, report);
        self.planned.clear();
        for (body, walk) in self.bodies.iter().zip(&self.walks) {
            let step = match walk.step() {
                Ok(step) => step,
                Err(source) => {
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "horizon committed walk",
                        source,
                    });
                    self.planned.push(None);
                    continue;
                }
            };
            let active = !body.ghost && !body.party.fixed && step != SimVec2::ZERO;
            self.planned.push(active.then_some(Ok(step)));
        }
        if !self.enemy_pairs.is_empty() {
            self.bound_enemy_steps(report);
        }
        let limits = &self.limits[..];
        for (slot, ((body, planned), walk)) in self
            .bodies
            .iter_mut()
            .zip(&self.planned)
            .zip(&self.walks)
            .enumerate()
        {
            // A step the enemy bound left as planned keeps the committed position.
            let bounded = match (*planned, walk.step()) {
                (Some(Ok(step)), Ok(full)) if full != step => step,
                (_, Err(source)) => {
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "horizon committed walk",
                        source,
                    });
                    body.position = walk.committed;
                    continue;
                }
                _ => {
                    body.position = walk.committed;
                    continue;
                }
            };
            let step_res = checked_vec_add(walk.from, bounded).and_then(|target| {
                let next = terrain(body, target)?;
                let over = match next {
                    Some(pos) if pos != target => closes_too_far(limits, slot, body.position, pos)?,
                    _ => false,
                };
                Ok(next.filter(|_| !over))
            });
            match step_res {
                Ok(Some(next)) => body.position = next,
                Ok(None) => {}
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "contact solver committed walk",
                    source,
                }),
            }
        }
    }

    /// `E-2` (`B-193`): bounds every planned step so no body closes on an enemy by more than its
    /// frozen share of their current gap.
    // PERFORMANCE RATIONALE:
    // Why: `bound_enemy_steps` runs every iteration, while most contact pairs are friendly.
    // What: Scan only `self.enemy_pairs`, skip stationary pairs, and apply an L1 reach filter
    //       before taking `integer_sqrt`.
    // Trade-off: Retains `enemy_pairs`, `adjust`, and `limits` buffers so enemy bounding scales
    //            only with active enemy contacts.
    pub(super) fn bound_enemy_steps(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        let fault = |entity, source| MovementInvariant::Arithmetic {
            entity,
            operation: "contact solver enemy bound",
            source,
        };
        self.adjust.clear();
        self.adjust.resize(self.bodies.len(), SimVec2::ZERO);
        self.limits.clear();
        for enemy in &self.enemy_pairs {
            let pair = &self.pairs[enemy.pair as usize];
            let (ia, ib) = (pair.a as usize, pair.b as usize);
            let steps = (
                planned_step(self.planned[ia]),
                planned_step(self.planned[ib]),
            );
            if steps == (SimVec2::ZERO, SimVec2::ZERO) {
                continue;
            }
            let (a, b) = (&self.bodies[ia], &self.bodies[ib]);
            let projected = enemy_limit(pair, enemy.gap_shares, (a, b), steps).and_then(|limit| {
                let Some(limit) = limit else {
                    return Ok(());
                };
                let away = checked_vec_neg(limit.toward_b)?;
                let excess_a = excess(steps.0, limit.toward_b, limit.allow_a)?;
                let excess_b = excess(steps.1, away, limit.allow_b)?;
                self.adjust[ia] = checked_vec_add(self.adjust[ia], excess_a)?;
                self.adjust[ib] = checked_vec_add(self.adjust[ib], excess_b)?;
                self.limits.push(limit);
                Ok(())
            });
            if let Err(source) = projected {
                report(fault(a.id, source));
            }
        }
        for ((planned, &adjust), body) in
            self.planned.iter_mut().zip(&self.adjust).zip(&self.bodies)
        {
            if adjust == SimVec2::ZERO {
                continue;
            }
            if let Some(Ok(step)) = *planned {
                match checked_vec_sub(step, adjust) {
                    Ok(projected) if !contracts(step, projected) => {}
                    projected => {
                        if let Err(source) = projected {
                            report(fault(body.id, source));
                        }
                        *planned = Some(projected);
                    }
                }
            }
        }
        self.guard_enemy_steps(report);
    }

    /// Scales each projected step by the smallest factor in `[0, 1]` that respects every examined
    /// enemy's gap allowance simultaneously.
    fn guard_enemy_steps(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        self.scales.clear();
        self.scales.resize(self.bodies.len(), SimScalar::ONE);
        for limit in &self.limits {
            let (ia, ib) = (limit.a as usize, limit.b as usize);
            let scales = checked_vec_neg(limit.toward_b).and_then(|away| {
                Ok((
                    step_scale(
                        planned_step(self.planned[ia]),
                        limit.toward_b,
                        limit.allow_a,
                    )?,
                    step_scale(planned_step(self.planned[ib]), away, limit.allow_b)?,
                ))
            });
            match scales {
                Ok((scale_a, scale_b)) => {
                    self.scales[ia] = self.scales[ia].min(scale_a);
                    self.scales[ib] = self.scales[ib].min(scale_b);
                }
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: self.bodies[ia].id,
                    operation: "contact solver enemy guard",
                    source,
                }),
            }
        }
        for (planned, &scale) in self.planned.iter_mut().zip(&self.scales) {
            if let Some(Ok(step)) = planned {
                if scale < SimScalar::ONE {
                    *step =
                        SimVec2::new(step.x.saturating_mul(scale), step.y.saturating_mul(scale));
                }
            }
        }
    }

    /// Shortens each ringed attacker's bounded step so it stays inside `[ring.min, ring.max]`
    /// round every candidate end-of-tick position of its target (`H-1b`).
    pub(super) fn keep_bands(&mut self, report: &mut impl FnMut(MovementInvariant)) {
        self.scales.clear();
        self.scales.resize(self.bodies.len(), SimScalar::ONE);
        for (slot, ring) in self.rings.iter().enumerate() {
            let (Some(ring), Some(Ok(step))) = (ring, self.planned[slot]) else {
                continue;
            };
            let (body, target) = (&self.bodies[slot], ring.target as usize);
            let at = self.bodies[target].position;
            let ahead = checked_vec_add(at, planned_step(self.planned[target]));
            let walk = self.walks.get(target).copied();
            let centres = ahead.map(|ahead| {
                let (from, committed) = walk.map_or((at, at), |w| (w.from, w.committed));
                [at, ahead, from, committed]
            });
            match centres.and_then(|centres| band_scale(body.position, step, &centres, *ring)) {
                Ok(scale) => self.scales[slot] = scale,
                Err(source) => {
                    self.scales[slot] = SimScalar::ZERO;
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "contact solver band",
                        source,
                    });
                }
            }
        }
        for (planned, &scale) in self.planned.iter_mut().zip(&self.scales) {
            if let Some(Ok(step)) = planned {
                if scale < SimScalar::ONE {
                    *step =
                        SimVec2::new(step.x.saturating_mul(scale), step.y.saturating_mul(scale));
                }
            }
        }
    }

    /// Two-stage body step application (`H-1b`): moves non-ringed bodies first, snapshots target
    /// centres into `self.centres`, and then moves ringed bodies while verifying `band_admits`.
    pub(super) fn move_planned(
        &mut self,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let mut moved = false;
        let ringed = |rings: &[Option<Ring>], slot: usize| rings.get(slot).copied().flatten();
        for slot in 0..self.bodies.len() {
            if ringed(&self.rings, slot).is_none() {
                moved |= self.move_body(slot, terrain, report);
            }
        }
        self.centres.clear();
        self.centres.resize(self.bodies.len(), SimVec2::ZERO);
        for slot in 0..self.bodies.len() {
            if let Some(ring) = ringed(&self.rings, slot) {
                self.centres[slot] = self.bodies[ring.target as usize].position;
            }
        }
        for slot in 0..self.bodies.len() {
            if ringed(&self.rings, slot).is_some() {
                moved |= self.move_body(slot, terrain, report);
            }
        }
        moved
    }

    /// Applies one body's planned step through `terrain`, updating `held_by_terrain` (set when
    /// the terrain probe refused more than half the step), `held` (set when the body ended up
    /// short of more than half its step, whatever refused it: `D-H7l`) and `pinned`. Returns
    /// whether the body moved or any of its flags changed.
    fn move_body(
        &mut self,
        slot: usize,
        terrain: &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        let Some(step) = self.planned[slot] else {
            return false;
        };
        let (body, last) = (&mut self.bodies[slot], &mut self.steps[slot]);
        let target = step.and_then(|step| checked_vec_add(body.position, step));
        if target.is_ok() && target.ok() == last.held {
            return false;
        }
        let (attempted, from) = (target.ok(), body.position);
        last.held = None;
        let next = match target.and_then(|target| terrain(body, target)) {
            Ok(next) => next,
            Err(source) => {
                report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "contact solver terrain step",
                    source,
                });
                return false;
            }
        };
        let mut moved = false;
        let by_terrain = refused_by_terrain(from, attempted, next);
        let ring = self.rings.get(slot).copied().flatten();
        let centres = ring.map(|ring| {
            let walk = self.walks.get(ring.target as usize).copied();
            let at = self.centres[slot];
            walk.map_or([at; 3], |w| [at, w.from, w.committed])
        });
        let too_far = match next {
            Some(pos) if Some(pos) != attempted => {
                match closes_too_far(&self.limits, slot, from, pos) {
                    Ok(v) => v,
                    Err(source) => {
                        report(MovementInvariant::Arithmetic {
                            entity: body.id,
                            operation: "contact solver terrain step",
                            source,
                        });
                        true
                    }
                }
            }
            _ => false,
        };
        let admitted = |pos: SimVec2| {
            !too_far
                && ring.zip(centres).is_none_or(|(ring, centres)| {
                    centres.iter().all(|&c| band_admits(from, pos, c, ring))
                })
        };
        match next {
            Some(next) if !admitted(next) => {}
            Some(next) if next != from => {
                body.position = next;
                last.moves = last.moves.wrapping_add(1);
                moved = true;
            }
            _ => last.held = attempted,
        }
        // Rule `D-H7l` (plan `2026-11-28-unified-crowd-horizon` §14.7, B-269, mechanism M8): the
        // body is held when it ended up short of more than half its attempted step, whatever
        // refused it: terrain, `E-2`'s enemy limit (`closes_too_far`) or its weapon band
        // (`band_admits`). The half-step test is the terrain probe's own, applied to the position
        // actually taken rather than to the probe's answer. A-2 exists so that a body that
        // cannot move does not take the separation; judged on the probe alone, a step the probe
        // slid but an enemy limit or a band then refused left the body where it was and
        // unflagged, and its partner kept pushing into it every iteration. Only A-2 reads
        // `held`; the wall rules read `held_by_terrain`, the probe's answer (§15.1).
        let held = refused_by_terrain(from, attempted, Some(body.position));
        if held != self.held[slot] || by_terrain != self.held_by_terrain[slot] {
            self.held[slot] = held;
            self.held_by_terrain[slot] = by_terrain;
            last.moves = last.moves.wrapping_add(1);
            moved = true;
        }
        let wanted = self.wanted.get(slot).copied().unwrap_or_default();
        if ring.is_some() && wanted != SimVec2::ZERO {
            let pinned = match checked_vec_add(from, wanted) {
                Ok(whole) => refused_by_terrain(from, Some(whole), Some(body.position)),
                Err(source) => {
                    report(MovementInvariant::Arithmetic {
                        entity: body.id,
                        operation: "contact solver terrain step",
                        source,
                    });
                    true
                }
            };
            if pinned != self.pinned[slot] {
                self.pinned[slot] = pinned;
                last.moves = last.moves.wrapping_add(1);
                moved = true;
            }
        }
        moved
    }

    /// End-of-tick pass (`H-1b == 0`): pulls any ringed attacker whose target moved away from its
    /// band boundary back inside `[ring.min, ring.max]` toward `Walk::committed`, subject to `E-2`
    /// and `terrain`.
    ///
    /// Each round plans one [`restore_step`] per attacker that stands outside its band while its
    /// committed point lies inside, projects the steps against `E-2` ([`Self::bound_enemy_steps`])
    /// and probes `terrain`. Rule `D-H15` (plan `2026-11-28-unified-crowd-horizon` §36.7, B-319):
    /// the attacker then takes that point only when [`band_admits`] it from where the attacker
    /// stands, round its target's position at the round's start (the centre its step was planned
    /// against); otherwise it stays where it is for that round. `E-2`'s projection can turn a step
    /// that the band construction aimed inwards into one that points out of the band (§36.2): one
    /// projection does not preserve the previous constraint, the known failure of sequential
    /// projection onto several constraint sets (Bauschke and Borwein, *SIAM Review* 38, 1996;
    /// §36.4 item 3). The remedy adopted is the feasibility re-test of the point actually taken,
    /// the test `move_body` applies in Sub-Pass A and B, rather than cyclic projection, which
    /// would need an iteration count and a tolerance. So no round moves an attacker further out of
    /// its band than it stood, or into the band's near side. A refused step is simply not taken:
    /// no holder moves and no enemy push changes.
    pub(super) fn restore_bands(
        &mut self,
        (map_size, settings, done): ((u32, u32), SolverSettings, &mut SolveReport),
        (connected, terrain): (
            &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
            &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        ),
        report: &mut impl FnMut(MovementInvariant),
    ) {
        for _ in 0..RESTORE_ROUNDS {
            let context = (map_size, settings, &mut *done);
            if !self.restore_round(context, (&mut *connected, &mut *terrain), report) {
                break;
            }
        }
    }

    /// One round of [`Self::restore_bands`].
    fn restore_round(
        &mut self,
        (map_size, settings, done): ((u32, u32), SolverSettings, &mut SolveReport),
        (connected, terrain): (
            &mut impl FnMut(&SolverBody, &SolverBody) -> bool,
            &mut impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        ),
        report: &mut impl FnMut(MovementInvariant),
    ) -> bool {
        self.planned.clear();
        self.limits.clear();
        let mut longest = 0_i128;
        for (slot, body) in self.bodies.iter().enumerate() {
            let back = self
                .rings
                .get(slot)
                .copied()
                .flatten()
                .zip(self.walks.get(slot));
            let step = back.and_then(|(ring, walk)| {
                let centre = self.bodies[ring.target as usize].position;
                let out =
                    !in_band(body.position, centre, ring) && in_band(walk.committed, centre, ring);
                out.then(|| restore_step(body.position, walk.committed, centre, ring))
            });
            if let Some(Ok(step)) = step {
                longest = longest.max(l1_raw(step));
            }
            self.planned.push(step);
        }
        if longest == 0 {
            return false;
        }
        if self.reach_is_short(longest) {
            let extra = clamped_extra_reach(longest);
            self.rebuild_horizon_pairs((map_size, settings), extra, true, connected, report);
            done.rebuilds = done.rebuilds.saturating_add(1);
        }
        if !self.enemy_pairs.is_empty() {
            self.bound_enemy_steps(report);
        }
        // `D-H15`: each ringed body's band centre at the round's start, before any body of the
        // round moves, so a target stepped earlier in the loop does not shift a later attacker's
        // test. The buffer is the one `move_planned` snapshots into; the round reuses it.
        self.centres.clear();
        self.centres.resize(self.bodies.len(), SimVec2::ZERO);
        for (slot, ring) in self.rings.iter().enumerate() {
            if let Some(ring) = ring {
                if let Some(centre) = self.centres.get_mut(slot) {
                    *centre = self.bodies[ring.target as usize].position;
                }
            }
        }
        let (limits, rings, centres) = (&self.limits[..], &self.rings[..], &self.centres[..]);
        for (slot, (body, planned)) in self.bodies.iter_mut().zip(&self.planned).enumerate() {
            let Some(step) = *planned else {
                continue;
            };
            let step_res = step.and_then(|step| {
                let target = checked_vec_add(body.position, step)?;
                let next = terrain(body, target)?;
                let over = match next {
                    Some(pos) if pos != target => closes_too_far(limits, slot, body.position, pos)?,
                    _ => false,
                };
                let banded = match (next, rings.get(slot).copied().flatten(), centres.get(slot)) {
                    (Some(pos), Some(ring), Some(&centre)) => {
                        band_admits(body.position, pos, centre, ring)
                    }
                    _ => true,
                };
                Ok(next.filter(|_| !over && banded))
            });
            match step_res {
                Ok(Some(next)) => body.position = next,
                Ok(None) => {}
                Err(source) => report(MovementInvariant::Arithmetic {
                    entity: body.id,
                    operation: "contact solver band restore",
                    source,
                }),
            }
        }
        true
    }
}

/// Whether `terrain` refused more than half of the attempted step (`4 * |next - from|^2 <
/// |target - from|^2` in exact integer raw units).
pub(super) fn refused_by_terrain(
    from: SimVec2,
    target: Option<SimVec2>,
    next: Option<SimVec2>,
) -> bool {
    let Some(target) = target else {
        return true;
    };
    if next == Some(target) {
        return false;
    }
    let squared = |to: SimVec2| {
        let x = i128::from(to.x.raw()) - i128::from(from.x.raw());
        let y = i128::from(to.y.raw()) - i128::from(from.y.raw());
        x.unsigned_abs()
            .checked_mul(x.unsigned_abs())
            .and_then(|xx| {
                y.unsigned_abs()
                    .checked_mul(y.unsigned_abs())
                    .and_then(|yy| xx.checked_add(yy))
            })
    };
    let moved = next.map_or(Some(0), squared);
    match (moved, squared(target)) {
        (Some(moved), Some(wanted)) => moved.checked_mul(4).is_none_or(|four| four < wanted),
        _ => true,
    }
}

/// Curves `step` from `from` onto the circle round `centre` of radius `|from - centre|`,
/// truncating toward `centre` so distance never grows.
pub(super) fn ring_step(
    from: SimVec2,
    step: SimVec2,
    centre: SimVec2,
) -> Result<SimVec2, MovementMathError> {
    let raw = |v: SimVec2| (i128::from(v.x.raw()), i128::from(v.y.raw()));
    let length = |(x, y): (i128, i128)| {
        x.checked_mul(x)
            .zip(y.checked_mul(y))
            .and_then(|(xx, yy)| xx.checked_add(yy))
            .and_then(|sq| u128::try_from(sq).ok())
            .and_then(|sq| i128::try_from(integer_sqrt(sq)).ok())
            .ok_or(MovementMathError::Unrepresentable)
    };
    let to = checked_vec_add(from, step)?;
    let v = raw(checked_vec_sub(to, centre)?);
    let (radius, reach) = (length(raw(checked_vec_sub(from, centre)?))?, length(v)?);
    if radius == 0 || reach == 0 {
        return Ok(step);
    }
    let scaled = |c: i128| {
        c.checked_mul(radius)
            .map(|m| m / reach)
            .and_then(|r| i64::try_from(r).ok())
            .map(SimScalar::from_raw)
            .ok_or(MovementMathError::Unrepresentable)
    };
    let end = checked_vec_add(centre, SimVec2::new(scaled(v.0)?, scaled(v.1)?))?;
    checked_vec_sub(end, from)
}

/// Whether moving from `from` to `to` stays inside `[ring.min, ring.max]` round `centre` (or no
/// farther outside if `from` already stood outside).
pub(super) fn band_admits(from: SimVec2, to: SimVec2, centre: SimVec2, ring: Ring) -> bool {
    let squared = |p: SimVec2| {
        let x = i128::from(p.x.raw()) - i128::from(centre.x.raw());
        let y = i128::from(p.y.raw()) - i128::from(centre.y.raw());
        x.checked_mul(x)
            .zip(y.checked_mul(y))
            .and_then(|(xx, yy)| xx.checked_add(yy))
    };
    let edge = |r: SimScalar| i128::from(r.raw()).checked_mul(i128::from(r.raw()));
    match (squared(from), squared(to), edge(ring.min), edge(ring.max)) {
        (Some(now), Some(then), Some(near), Some(far)) => {
            then <= far.max(now) && then >= near.min(now)
        }
        _ => false,
    }
}

/// Whether `position` lies inside `[ring.min, ring.max]` round `centre` in exact squared units.
pub(super) fn in_band(position: SimVec2, centre: SimVec2, ring: Ring) -> bool {
    let x = i128::from(position.x.raw()) - i128::from(centre.x.raw());
    let y = i128::from(position.y.raw()) - i128::from(centre.y.raw());
    let edge = |r: SimScalar| i128::from(r.raw()).checked_mul(i128::from(r.raw()));
    let squared = x
        .checked_mul(x)
        .zip(y.checked_mul(y))
        .and_then(|(xx, yy)| xx.checked_add(yy));
    match (squared, edge(ring.min), edge(ring.max)) {
        (Some(squared), Some(near), Some(far)) => squared >= near && squared <= far,
        _ => false,
    }
}

/// Smallest bisection step from `position` back toward `committed` that lands inside `ring`
/// narrowed halfway toward `|committed - centre|`.
fn restore_step(
    position: SimVec2,
    committed: SimVec2,
    centre: SimVec2,
    ring: Ring,
) -> Result<SimVec2, MovementMathError> {
    let way = checked_vec_sub(committed, position)?;
    let held = checked_distance(committed, centre).ok_or(MovementMathError::Unrepresentable)?;
    let halfway = |edge: SimScalar| SimScalar::from_raw(edge.raw() / 2 + held.raw() / 2);
    let ring = Ring {
        min: if ring.min > SimScalar::ZERO {
            halfway(ring.min).max(ring.min)
        } else {
            SimScalar::ZERO
        },
        max: halfway(ring.max).min(ring.max),
        ..ring
    };
    let scaled =
        |scale: SimScalar| SimVec2::new(way.x.saturating_mul(scale), way.y.saturating_mul(scale));
    let (mut low, mut high) = (0_i64, SimScalar::ONE.raw());
    for _ in 0..BAND_BISECTIONS {
        let middle = low + (high - low) / 2;
        let end = checked_vec_add(position, scaled(SimScalar::from_raw(middle)))?;
        if in_band(end, centre, ring) {
            high = middle;
        } else {
            low = middle;
        }
    }
    Ok(scaled(SimScalar::from_raw(high)))
}

/// Largest bisection factor in `[0, 1]` keeping `from + scale * step` inside `ring` round every
/// centre in `centres`.
fn band_scale(
    from: SimVec2,
    step: SimVec2,
    centres: &[SimVec2],
    ring: Ring,
) -> Result<SimScalar, MovementMathError> {
    let scaled =
        |scale: SimScalar| SimVec2::new(step.x.saturating_mul(scale), step.y.saturating_mul(scale));
    let admits = |scale: SimScalar| -> Result<bool, MovementMathError> {
        let to = checked_vec_add(from, scaled(scale))?;
        Ok(centres
            .iter()
            .all(|&centre| band_admits(from, to, centre, ring)))
    };
    if admits(SimScalar::ONE)? {
        return Ok(SimScalar::ONE);
    }
    let (mut low, mut high) = (0_i64, SimScalar::ONE.raw());
    for _ in 0..BAND_BISECTIONS {
        let middle = low + (high - low) / 2;
        if admits(SimScalar::from_raw(middle))? {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(SimScalar::from_raw(low))
}

/// Whether moving `slot` from `from` to `to` closes on any enemy in `limits` past its allowance.
pub(super) fn closes_too_far(
    limits: &[Limit],
    slot: usize,
    from: SimVec2,
    to: SimVec2,
) -> Result<bool, MovementMathError> {
    let step = checked_vec_sub(to, from)?;
    for limit in limits {
        let (toward, allow) = if limit.a as usize == slot {
            (limit.toward_b, limit.allow_a)
        } else if limit.b as usize == slot {
            (checked_vec_neg(limit.toward_b)?, limit.allow_b)
        } else {
            continue;
        };
        if checked_dot(step, toward)? > allow {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `projected` neither lengthens `step` nor reverses against it beyond [`CONTRACTION_SLACK`].
fn contracts(step: SimVec2, projected: SimVec2) -> bool {
    let raw = |v: SimVec2| (i128::from(v.x.raw()), i128::from(v.y.raw()));
    let ((sx, sy), (px, py)) = (raw(step), raw(projected));
    let dot = |(ax, ay): (i128, i128), (bx, by): (i128, i128)| {
        ax.checked_mul(bx)
            .zip(ay.checked_mul(by))
            .and_then(|(x, y)| x.checked_add(y))
    };
    match (
        dot((sx, sy), (sx, sy)),
        dot((px, py), (px, py)),
        dot((sx, sy), (px, py)),
    ) {
        (Some(whole), Some(length), Some(along)) => {
            length <= whole.saturating_add(CONTRACTION_SLACK) && along >= -CONTRACTION_SLACK
        }
        _ => false,
    }
}

/// Extracts `step` from `planned`, or zero.
pub(super) fn planned_step(planned: Planned) -> SimVec2 {
    match planned {
        Some(Ok(step)) => step,
        _ => SimVec2::ZERO,
    }
}

/// Exact raw Q32.32 L1 norm of `step`.
pub(super) fn l1_raw(step: SimVec2) -> i128 {
    i128::from(step.x.raw()).abs() + i128::from(step.y.raw()).abs()
}

/// Excess closing of `step` along `toward` beyond `allow` (plus [`PROJECTION_SLACK`]).
fn excess(step: SimVec2, toward: SimVec2, allow: SimScalar) -> Result<SimVec2, MovementMathError> {
    let closing = checked_dot(step, toward)?;
    if closing <= allow {
        return Ok(SimVec2::ZERO);
    }
    let amount = closing
        .checked_sub(allow)
        .and_then(|over| over.checked_add(PROJECTION_SLACK))
        .ok_or(MovementMathError::Unrepresentable)?;
    checked_vec_scale(toward, amount)
}

/// `E-2` limit for enemy pair `(a, b)` with frozen `gap_shares` and planned `steps`.
fn enemy_limit(
    pair: &Pair,
    gap_shares: (SimScalar, SimScalar),
    (a, b): (&SolverBody, &SolverBody),
    steps: (SimVec2, SimVec2),
) -> Result<Option<Limit>, MovementMathError> {
    let x = i128::from(b.position.x.raw()) - i128::from(a.position.x.raw());
    let y = i128::from(b.position.y.raw()) - i128::from(a.position.y.raw());
    let reach = i128::from(pair.radius_sum.raw()) + l1_raw(steps.0) + l1_raw(steps.1);
    let (ux, uy, reach) = (x.unsigned_abs(), y.unsigned_abs(), reach.unsigned_abs());
    let squared = ux
        .checked_mul(ux)
        .and_then(|xx| uy.checked_mul(uy).and_then(|yy| xx.checked_add(yy)))
        .ok_or(MovementMathError::Unrepresentable)?;
    if reach
        .checked_mul(reach)
        .is_some_and(|limit| squared > limit)
    {
        return Ok(None);
    }
    let norm = integer_sqrt(squared);
    let distance = i64::try_from(norm)
        .map(SimScalar::from_raw)
        .map_err(|_| MovementMathError::Unrepresentable)?;
    let gap = distance
        .saturating_sub(pair.radius_sum)
        .max(SimScalar::ZERO);
    let toward_b = match unit_components((x, y), norm)? {
        toward if toward == SimVec2::ZERO => SimVec2::new(SimScalar::ONE, SimScalar::ZERO),
        toward => toward,
    };
    Ok(Some(Limit {
        a: pair.a,
        b: pair.b,
        toward_b,
        allow_a: gap.saturating_mul(gap_shares.0),
        allow_b: gap.saturating_mul(gap_shares.1),
    }))
}

/// Frozen `E-2` gap shares for enemy walks `(walk_a, walk_b)` with base immobility shares:
/// any standing/engaged enemy with zero Phase 5 closing receives `0` gap share when the other
/// body closes (`κ_a : κ_b`).
pub(super) fn enemy_weights(
    (walk_a, walk_b): (Walk, Walk),
    (share_a, share_b): (SimScalar, SimScalar),
) -> Result<(SimScalar, SimScalar), MovementMathError> {
    let (zero, one) = (SimScalar::ZERO, SimScalar::ONE);
    if share_a == zero {
        return Ok((zero, one));
    }
    if share_b == zero {
        return Ok((one, zero));
    }
    let mut normal = (
        i128::from(walk_b.from.x.raw()) - i128::from(walk_a.from.x.raw()),
        i128::from(walk_b.from.y.raw()) - i128::from(walk_a.from.y.raw()),
    );
    if normal == (0, 0) {
        normal = (1, 0);
    }
    let along = |walk: SimVec2| -> Result<i128, MovementMathError> {
        let x = i128::from(walk.x.raw()).checked_mul(normal.0);
        let y = i128::from(walk.y.raw()).checked_mul(normal.1);
        x.zip(y)
            .and_then(|(x, y)| x.checked_add(y))
            .ok_or(MovementMathError::Unrepresentable)
    };
    let closing_a = along(walk_a.step()?)?.max(0);
    let closing_b = along(walk_b.step()?)?
        .checked_neg()
        .ok_or(MovementMathError::Unrepresentable)?
        .max(0);
    let sum = closing_a
        .checked_add(closing_b)
        .ok_or(MovementMathError::Unrepresentable)?;
    if sum == 0 {
        return Ok((SimScalar::HALF, SimScalar::HALF));
    }
    let weight_a = closing_a
        .checked_mul(1_i128 << 32)
        .map(|scaled| scaled / sum)
        .and_then(|raw| i64::try_from(raw).ok())
        .map(SimScalar::from_raw)
        .ok_or(MovementMathError::Unrepresentable)?;
    Ok((weight_a, one.saturating_sub(weight_a)))
}

/// Test support for plan `2026-11-28-unified-crowd-horizon` §15.1 item 1: each reader of
/// `held` or `held_by_terrain` is run on the four combinations of the two flags, so a test fails
/// if the reader reads the other vector.
#[cfg(test)]
pub(super) mod flag_readers {
    use super::ContactSolver;
    use std::fmt::Debug;

    /// Runs `reader` on four solvers built by `setup` whose bodies `slots` carry, in order:
    /// neither flag, `held` only, `held_by_terrain` only, and both. Every other body carries
    /// neither.
    pub(in crate::movement::solver) fn outcomes<T>(
        slots: &[usize],
        setup: impl Fn() -> ContactSolver,
        mut reader: impl FnMut(&mut ContactSolver) -> T,
    ) -> [T; 4] {
        [(false, false), (true, false), (false, true), (true, true)].map(|(held, terrain)| {
            let mut solver = setup();
            let n = solver.bodies.len();
            solver.held = vec![false; n];
            solver.held_by_terrain = vec![false; n];
            for &slot in slots {
                solver.held[slot] = held;
                solver.held_by_terrain[slot] = terrain;
            }
            reader(&mut solver)
        })
    }

    /// Asserts that the outcomes of [`outcomes`] depend on `held_by_terrain` and not on `held`.
    pub(in crate::movement::solver) fn assert_reads_terrain<T: PartialEq + Debug>(o: &[T; 4]) {
        assert_eq!(o[1], o[0], "`held` alone must not change the outcome");
        assert_eq!(o[3], o[2], "`held` must not change a terrain-held outcome");
        assert_ne!(o[2], o[0], "`held_by_terrain` must change the outcome");
    }

    /// Asserts that the outcomes of [`outcomes`] depend on `held` and not on `held_by_terrain`.
    pub(in crate::movement::solver) fn assert_reads_held<T: PartialEq + Debug>(o: &[T; 4]) {
        assert_eq!(
            o[2], o[0],
            "`held_by_terrain` alone must not change the outcome"
        );
        assert_eq!(
            o[3], o[1],
            "`held_by_terrain` must not change a held outcome"
        );
        assert_ne!(o[1], o[0], "`held` must change the outcome");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::math::distance;
    use crate::movement::solver::{BodyStep, ContactParty};
    use crate::movement::{MotionPolicy, MovementLayer};
    use sim_types::{CollisionClass, EntityId, PlayerId};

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
        (id, owner): (u32, u8),
        (holding, engaged): (bool, bool),
        (start, position): (SimVec2, SimVec2),
        radius: SimScalar,
    ) -> SolverBody {
        SolverBody {
            id: EntityId(id),
            party: ContactParty {
                owner: PlayerId(owner),
                push_priority: 10,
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
                route_class: sim_map::TerrainClass::GROUND,
                step_class: sim_map::TerrainClass::GROUND,
                jumps: false,
                creep_reach: None,
            },
            start,
            position,
            ghost: false,
        }
    }

    #[test]
    fn walk_step_and_place_committed_bound_closing_against_stationary_enemy(
    ) -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
        let walker_from = pt(35, 4, 10, 1);
        let walker_committed = pt(38, 4, 10, 1);
        let enemy_pos = pt(10, 1, 10, 1);
        let walk = Walk {
            from: walker_from,
            committed: walker_committed,
        };
        assert_eq!(walk.step()?, pt(3, 4, 0, 1));

        solver.bodies.push(make_body(
            (1, 0),
            (false, false),
            (walker_from, walker_committed),
            s(1, 2),
        ));
        solver.bodies.push(make_body(
            (2, 1),
            (false, false),
            (enemy_pos, enemy_pos),
            s(1, 2),
        ));
        solver.walks = vec![
            walk,
            Walk {
                from: enemy_pos,
                committed: enemy_pos,
            },
        ];
        solver.steps = vec![BodyStep::default(); 2];
        let mut faults = Vec::new();
        solver.place_committed(
            ((24, 24), test_settings()),
            &mut |_, _| true,
            &mut |_, target| Ok(Some(target)),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "{faults:?}");
        assert_eq!(solver.bodies[1].position, enemy_pos);
        let sep = distance(solver.bodies[0].position, enemy_pos)?;
        assert!(
            sep >= SimScalar::ONE - SimScalar::from_raw(32) && sep <= s(101, 100),
            "bounded right at contact gap: {sep:?}"
        );
        Ok(())
    }

    /// Amendment 7 `WP17` item 1: `place_committed` reports a walk whose step is not representable
    /// as `horizon committed walk` and keeps that body at its committed position.
    #[test]
    fn place_committed_reports_an_unrepresentable_walk() {
        let mut solver = ContactSolver::default();
        let far = SimVec2::new(SimScalar::from_raw(i64::MAX), SimScalar::ZERO);
        let near = SimVec2::new(SimScalar::from_raw(i64::MIN + 1), SimScalar::ZERO);
        let (walker_from, walker_to) = (pt(5, 1, 5, 1), pt(11, 2, 5, 1));
        let enemy = pt(8, 1, 5, 1);
        solver
            .bodies
            .push(make_body((1, 0), (false, false), (near, far), s(1, 2)));
        solver.bodies.push(make_body(
            (2, 0),
            (false, false),
            (walker_from, walker_to),
            s(1, 2),
        ));
        solver
            .bodies
            .push(make_body((3, 1), (false, false), (enemy, enemy), s(1, 2)));
        solver.walks = vec![
            Walk {
                from: near,
                committed: far,
            },
            Walk {
                from: walker_from,
                committed: walker_to,
            },
            Walk {
                from: enemy,
                committed: enemy,
            },
        ];
        solver.steps = vec![BodyStep::default(); 3];
        let mut faults = Vec::new();
        solver.place_committed(
            ((24, 24), test_settings()),
            &mut |_, _| true,
            &mut |_, target| Ok(Some(target)),
            &mut |f| faults.push(f),
        );
        assert!(
            faults.iter().any(|f| matches!(
                f,
                MovementInvariant::Arithmetic {
                    entity: EntityId(1),
                    operation: "horizon committed walk",
                    ..
                }
            )),
            "{faults:?}"
        );
        assert_eq!(solver.bodies[0].position, far);
    }

    #[test]
    fn bound_enemy_steps_scales_simultaneous_multi_enemy_guards() -> Result<(), MovementMathError> {
        let mut solver = ContactSolver::default();
        let start = pt(10, 1, 10, 1);
        let e1 = pt(111, 10, 106, 10);
        let e2 = pt(111, 10, 94, 10);
        solver
            .bodies
            .push(make_body((1, 0), (false, false), (start, start), s(1, 2)));
        solver
            .bodies
            .push(make_body((2, 1), (true, false), (e1, e1), s(1, 2)));
        solver
            .bodies
            .push(make_body((3, 1), (true, false), (e2, e2), s(1, 2)));
        solver.walks = vec![
            Walk {
                from: start,
                committed: pt(108, 10, 10, 1),
            },
            Walk {
                from: e1,
                committed: e1,
            },
            Walk {
                from: e2,
                committed: e2,
            },
        ];
        let mut faults = Vec::new();
        solver.rebuild_horizon_pairs(
            ((24, 24), test_settings()),
            SimScalar::ONE,
            true,
            &mut |_, _| true,
            &mut |f| faults.push(f),
        );
        solver.planned = vec![Some(Ok(pt(8, 10, 0, 1))), None, None];
        solver.bound_enemy_steps(&mut |f| faults.push(f));
        assert!(faults.is_empty(), "{faults:?}");
        let bounded = planned_step(solver.planned[0]);
        let next = checked_vec_add(start, bounded)?;
        assert!(!closes_too_far(&solver.limits, 0, start, next)?);
        Ok(())
    }

    #[test]
    fn ring_step_in_band_band_admits_and_keep_bands_preserve_weapon_ring(
    ) -> Result<(), MovementMathError> {
        let centre = pt(10, 1, 10, 1);
        let from = pt(17, 2, 10, 1);
        let curved = ring_step(from, pt(0, 1, 1, 1), centre)?;
        let end = checked_vec_add(from, curved)?;
        let r_after = distance(end, centre)?;
        assert!(r_after <= s(151, 100) && r_after >= s(149, 100));

        let ring = Ring {
            target: 0,
            min: s(1, 1),
            max: s(2, 1),
        };
        assert!(in_band(from, centre, ring));
        assert!(!in_band(pt(7, 1, 10, 1), centre, ring));
        assert!(band_admits(from, end, centre, ring));
        assert!(!band_admits(from, pt(75, 10, 10, 1), centre, ring));

        let mut solver = ContactSolver::default();
        solver
            .bodies
            .push(make_body((1, 1), (true, false), (centre, centre), s(1, 2)));
        solver
            .bodies
            .push(make_body((2, 0), (false, true), (from, from), s(1, 2)));
        solver.rings = vec![None, Some(ring)];
        solver.walks = vec![
            Walk {
                from: centre,
                committed: centre,
            },
            Walk {
                from,
                committed: from,
            },
        ];
        solver.planned = vec![None, Some(Ok(pt(-3, 4, 0, 1)))];
        let mut faults = Vec::new();
        solver.keep_bands(&mut |f| faults.push(f));
        assert!(faults.is_empty(), "{faults:?}");
        let kept = checked_vec_add(from, planned_step(solver.planned[1]))?;
        assert!(in_band(kept, centre, ring));
        Ok(())
    }

    #[test]
    fn restore_bands_pulls_displaced_attacker_back_into_band() {
        let mut solver = ContactSolver::default();
        let centre = pt(10, 1, 10, 1);
        let committed = pt(82, 10, 10, 1);
        let pushed_out = pt(75, 10, 10, 1);
        let ring = Ring {
            target: 0,
            min: SimScalar::ZERO,
            max: s(2, 1),
        };
        solver
            .bodies
            .push(make_body((1, 1), (true, false), (centre, centre), s(1, 2)));
        solver.bodies.push(make_body(
            (2, 0),
            (false, true),
            (committed, pushed_out),
            s(1, 2),
        ));
        solver.rings = vec![None, Some(ring)];
        solver.walks = vec![
            Walk {
                from: centre,
                committed: centre,
            },
            Walk {
                from: committed,
                committed,
            },
        ];
        let mut done = SolveReport::default();
        let mut faults = Vec::new();
        solver.rebuild_horizon_pairs(
            ((24, 24), test_settings()),
            SimScalar::ZERO,
            true,
            &mut |_, _| true,
            &mut |f| faults.push(f),
        );
        solver.restore_bands(
            ((24, 24), test_settings(), &mut done),
            (&mut |_, _| true, &mut |_, target| Ok(Some(target))),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "{faults:?}");
        assert!(
            in_band(solver.bodies[1].position, centre, ring),
            "restored inside weapon band: {:?}",
            solver.bodies[1].position
        );
    }

    /// Plays `restore_bands` on plan §36.8 test 8's scene and returns the attacker's distance from
    /// its target before and after, its end position and where it entered; `Err` only if a
    /// distance is unrepresentable.
    ///
    /// The target stands at `(10, 10)` with a band `[0, 1.5]` round it. The attacker entered the
    /// restore just outside the band edge, at `(11.51, 10)`, with its committed point
    /// `(11.49, 10.10)` inside. An enemy of the same radius stands `0.99` world units from the
    /// attacker along `enemy_dir` `(x, y, denominator)`, so the pair overlaps and `E-2` limits
    /// the attacker's approach to it. Every pair is connected and terrain admits every point.
    fn restore_beside_an_enemy(
        enemy_dir: (i32, i32, i32),
    ) -> Result<(SimScalar, SimScalar, SimVec2, SimVec2), MovementMathError> {
        let mut solver = ContactSolver::default();
        let centre = pt(10, 1, 10, 1);
        let committed = pt(1_149, 100, 1_010, 100);
        let entered = pt(1_151, 100, 10, 1);
        let (ex, ey, den) = enemy_dir;
        let gap = s(99, 100);
        let enemy = SimVec2::new(entered.x + gap * s(ex, den), entered.y + gap * s(ey, den));
        let ring = Ring {
            target: 0,
            min: SimScalar::ZERO,
            max: s(3, 2),
        };
        solver
            .bodies
            .push(make_body((1, 1), (true, false), (centre, centre), s(1, 2)));
        solver.bodies.push(make_body(
            (2, 0),
            (false, true),
            (committed, entered),
            s(1, 2),
        ));
        solver
            .bodies
            .push(make_body((3, 1), (false, false), (enemy, enemy), s(1, 2)));
        solver.rings = vec![None, Some(ring), None];
        solver.walks = vec![
            Walk {
                from: centre,
                committed: centre,
            },
            Walk {
                from: committed,
                committed,
            },
            Walk {
                from: enemy,
                committed: enemy,
            },
        ];
        let mut done = SolveReport::default();
        let mut faults = Vec::new();
        solver.rebuild_horizon_pairs(
            ((24, 24), test_settings()),
            SimScalar::ZERO,
            true,
            &mut |_, _| true,
            &mut |f| faults.push(f),
        );
        let before = distance(solver.bodies[1].position, centre)?;
        solver.restore_bands(
            ((24, 24), test_settings(), &mut done),
            (&mut |_, _| true, &mut |_, target| Ok(Some(target))),
            &mut |f| faults.push(f),
        );
        assert!(faults.is_empty(), "{faults:?}");
        let after = distance(solver.bodies[1].position, centre)?;
        Ok((before, after, solver.bodies[1].position, entered))
    }

    /// Plan §36.8 test 8, outward case (`D-H15`, B-319): the enemy stands up and to the left of
    /// the attacker, so `E-2`'s projection of the restore step towards the committed point leaves
    /// a step that points out of the band. Without `D-H15` the four rounds walk the attacker out
    /// (1.5100 to 1.5487); with it the attacker ends no farther from its target than it entered.
    #[test]
    fn restore_bands_never_takes_a_point_its_band_refuses() -> Result<(), MovementMathError> {
        let (before, after, _, _) = restore_beside_an_enemy((-3, 4, 5))?;
        assert!(
            after <= before,
            "the restore walked the attacker out of its band: {before:?} -> {after:?}"
        );
        Ok(())
    }

    /// Plan §36.8 test 8, inward case: with the enemy straight above the attacker, `E-2` removes
    /// only the step's upward part and the projected step still points into the band, so
    /// `D-H15` admits it and the attacker moves closer to its target.
    #[test]
    fn restore_bands_takes_an_inward_step_that_e2_projected() -> Result<(), MovementMathError> {
        let (before, after, at, entered) = restore_beside_an_enemy((0, 1, 1))?;
        assert!(
            after < before && at != entered,
            "an inward restore step was refused: {before:?} -> {after:?}"
        );
        Ok(())
    }

    /// Runs `move_body` on a mover at `(10, 10)` beside a holding enemy at `(14, 10)` and returns
    /// `(held, held_by_terrain, position)` after one planned `step` through `terrain`, with an
    /// optional weapon band round the enemy and `E-2` limits.
    fn judge_held(
        step: SimVec2,
        mut terrain: impl FnMut(&SolverBody, SimVec2) -> Result<Option<SimVec2>, MovementMathError>,
        ring: Option<Ring>,
        limits: Vec<Limit>,
    ) -> (bool, bool, SimVec2) {
        let (from, enemy) = (pt(10, 1, 10, 1), pt(14, 1, 10, 1));
        let mut solver = ContactSolver {
            bodies: vec![
                make_body((1, 0), (false, true), (from, from), s(1, 2)),
                make_body((2, 1), (true, false), (enemy, enemy), s(1, 2)),
            ],
            steps: vec![BodyStep::default(); 2],
            planned: vec![Some(Ok(step)), None],
            rings: vec![ring, None],
            centres: vec![enemy, enemy],
            limits,
            held: vec![false; 2],
            held_by_terrain: vec![false; 2],
            pinned: vec![false; 2],
            wanted: vec![SimVec2::ZERO; 2],
            ..ContactSolver::default()
        };
        let mut faults = Vec::new();
        solver.move_body(0, &mut terrain, &mut |f| faults.push(f));
        assert!(faults.is_empty(), "{faults:?}");
        (
            solver.held[0],
            solver.held_by_terrain[0],
            solver.bodies[0].position,
        )
    }

    /// Plan §15.1 items 1 and 7 (N6): `move_body` sets `held` (`D-H7l`) whenever the body ends
    /// short of half its step, whatever refused it, and `held_by_terrain` only when the terrain
    /// probe itself refused more than half of it.
    #[test]
    fn move_body_judges_held_by_the_position_taken_and_terrain_by_the_probe() {
        let from = pt(10, 1, 10, 1);
        let east = pt(1, 2, 0, 1);
        let open = |_: &SolverBody, to: SimVec2| Ok(Some(to));

        // A wall: the probe leaves the body where it is.
        let wall = judge_held(east, |_, _| Ok(Some(from)), None, Vec::new());
        assert_eq!(wall, (true, true, from), "refused by a wall");

        // `E-2`'s enemy limit: the probe slides the step (more than half of it survives) toward
        // the enemy, the limit allows no closing, so the body stays where it was.
        let limit = Limit {
            a: 0,
            b: 1,
            toward_b: SimVec2::X_AXIS,
            allow_a: SimScalar::ZERO,
            allow_b: SimScalar::ZERO,
        };
        let slide = |_: &SolverBody, _: SimVec2| Ok(Some(pt(104, 10, 101, 10)));
        let limited = judge_held(east, slide, None, vec![limit]);
        assert_eq!(limited, (true, false, from), "refused by an enemy limit");

        // The weapon band: the body is at its band's outer edge and the step would leave it.
        let ring = Ring {
            target: 1,
            min: SimScalar::ZERO,
            max: s(4, 1),
        };
        let banded = judge_held(-east, open, Some(ring), Vec::new());
        assert_eq!(banded, (true, false, from), "refused by its band");

        // Exactly half the step taken is not held, and neither is any longer share.
        let half = |_: &SolverBody, _: SimVec2| Ok(Some(pt(41, 4, 10, 1)));
        assert_eq!(
            judge_held(east, half, None, Vec::new()),
            (false, false, pt(41, 4, 10, 1)),
            "half the step taken"
        );
        let most = |_: &SolverBody, _: SimVec2| Ok(Some(pt(103, 10, 10, 1)));
        assert_eq!(
            judge_held(east, most, None, Vec::new()),
            (false, false, pt(103, 10, 10, 1)),
            "three fifths of the step taken"
        );
        let whole = judge_held(east, open, None, Vec::new());
        assert_eq!(whole, (false, false, pt(21, 2, 10, 1)), "the whole step");

        // Just short of half the step is held, by the probe and so by the position taken.
        let short = |_: &SolverBody, _: SimVec2| Ok(Some(pt(1_024, 100, 10, 1)));
        assert_eq!(
            judge_held(east, short, None, Vec::new()),
            (true, true, pt(1_024, 100, 10, 1)),
            "a quarter of a world unit less 0.01 is short of half"
        );
    }
}
