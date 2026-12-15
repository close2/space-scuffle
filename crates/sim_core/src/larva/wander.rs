//! The larva's own life: death off creep and the leashed wander (plan
//! `2026-12-02-morphs-larva-warpin-power` D-14, §11; 5.0.14 `LarvaWander`, `DeathOffCreep`,
//! `Mover Creep`).
//!
//! # Responsibility
//! Every larva body (a unit whose archetype has a [`sim_types::LarvaBodySpec`] and a
//! [`super::LarvaLink`]), in `EntityId` order:
//! - with `requires_creep`, dies on a tick when no creep cell lies within its collision radius
//!   plus the body's radius bonus of its centre (`NotNearCreep` `RadiusBonus 0.365`; 5.0.14's
//!   `Suicide`, a death credited to no one);
//! - counts its wander accumulator down; at zero or below it adds the delay back and, when it
//!   is idle, draws a point: a direction uniform over the binary angle and a distance uniform in
//!   `0..=range` (raw fixed point), from where it stands; a point farther than the leash from
//!   the larva's anchor is pulled onto the leash's circle towards it. With `requires_creep` a
//!   point is not taken (the larva waits for its next draw) when it has no creep or when the
//!   straight walk to it would pass a point farther than the larva's reach (its collision radius
//!   plus the radius bonus, the death test's) from every creep cell ([`walk_stays_on_creep`];
//!   B-282, 5.0.14 `Mover Creep`). The larva then walks there under an ordinary `Move` order.
//!
//! # How it fits
//! Run by [`SimWorld::update_larva`] after the spawners. The walk is admitted through movement
//! admission like any other move, so movement and steering need no larva rule; the larva's
//! collision class (authored data, `larva`) keeps its body out of every other unit's contact. The
//! draws use the world's seeded generator, two per draw, so the generator's position is a
//! function of the larva and their timers alone.
//!
//! # Invariants
//! - A larva that is morphing (an egg) or dead takes no step; a larva whose spawner died keeps
//!   wandering on its own leash (plan D-8).
//! - A drawn point never lies farther than the leash from the anchor.
//! - With `requires_creep`, every point of the straight segment from where a larva stands to the
//!   point it walks to lies within its reach of creep, so its own walk never takes it off creep.
//! - A contact correction (a fellow larva's push) is held to creep too: the contact phase cuts it
//!   back with [`hold_to_creep`], reading only the body's `MotionPolicy::creep_reach` (plan
//!   `2026-12-15-swarm-playable` D-9). A forced displacement (Abduct) and receding creep are not
//!   held: the larva dies off creep, as in 5.0.14.

use super::LarvaLink;
use crate::creep::CreepField;
use crate::SimWorld;
use rand::Rng;
use sim_types::{EntityId, LarvaBodySpec, SimAngle, SimScalar, SimVec2, UnitOrder};

impl SimWorld {
    // PERFORMANCE RATIONALE:
    // Why: A body's step may admit a move, which needs the whole world, so the walk cannot hold
    //      the entity map borrowed.
    // What: The body ids are gathered into a retained list in one pass, then stepped by id.
    // Trade-off: One pass over the entity map per tick and a list that grows to its high-water
    //            mark, instead of a registry every spawn and death would keep.
    pub(super) fn step_larva_bodies(&mut self) {
        let mut bodies = std::mem::take(&mut self.larva_scratch.bodies);
        bodies.clear();
        bodies.extend(
            self.entities
                .values()
                .filter(|e| e.larva_of.is_some() && e.is_alive() && !e.is_morphing())
                .map(|e| e.id),
        );
        for &id in &bodies {
            self.step_larva_body(id);
        }
        self.larva_scratch.stats.bodies = u32::try_from(bodies.len()).unwrap_or(u32::MAX);
        self.larva_scratch.bodies = bodies;
    }

    /// One larva body's tick: its creep test, then its wander.
    fn step_larva_body(&mut self, id: EntityId) {
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        let Ok(arch) = self.catalog.get(entity.unit_type_id) else {
            return;
        };
        let Some(body) = arch.capabilities.larva_body else {
            return;
        };
        let reach = arch.collision_radius + body.creep_radius_bonus;
        if body.requires_creep && !self.creep.field().has_creep_near(entity.position, reach) {
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.hp = SimScalar::ZERO;
                entity.shields = SimScalar::ZERO;
            }
            self.larva_scratch.stats.died_off_creep += 1;
            return;
        }
        let (owner, position, idle) = (entity.owner, entity.position, entity.is_idle());
        let Some(link) = self.entities.get_mut(&id).and_then(|e| e.larva_of.as_mut()) else {
            return;
        };
        link.wander_remaining -= SimScalar::ONE;
        if link.wander_remaining > SimScalar::ZERO {
            return;
        }
        link.wander_remaining += body.wander_delay_ticks;
        let link = *link;
        if !idle {
            return;
        }
        let target = self.draw_wander_point(&body, link, position);
        if body.requires_creep
            && !(self.creep.field().has_creep_at(target)
                && walk_stays_on_creep(self.creep.field(), position, target, reach))
        {
            return;
        }
        let order = UnitOrder::Move { target };
        // A refused walk (a stunned larva) leaves it standing until its next draw; movement
        // admission reports its own invariant failures as diagnostics.
        if self
            .issue_movement_prevalidated(owner, &[id], &order, false)
            .is_ok()
        {
            self.larva_scratch.stats.walked += 1;
        }
    }

    /// A wander point for a larva standing at `position` with `link`: drawn within the body's
    /// range of `position`, then pulled onto the leash's circle when it lies beyond the leash.
    fn draw_wander_point(
        &mut self,
        body: &LarvaBodySpec,
        link: LarvaLink,
        position: SimVec2,
    ) -> SimVec2 {
        let angle = SimAngle::from_raw(self.rng.gen::<u16>());
        let distance =
            SimScalar::from_raw(self.rng.gen_range::<i64, _>(0..=body.wander_range.raw()));
        let drawn = position + SimVec2::new(angle.cos(), angle.sin()) * distance;
        leash_point(drawn, link.anchor, body.wander_leash)
    }
}

/// The longest step between two consecutive samples of [`walk_stays_on_creep`], world units
/// (1/32, exact in fixed point). Each sample is tested half a step stricter than the larva's
/// reach, so a smaller step makes the test tighter (a larva may walk from closer to the edge of
/// its reach) at the price of more samples: a walk within the shipped wander range of 0.6 takes
/// at most 20.
const WALK_SAMPLE_STEP: SimScalar = SimScalar::from_raw(1 << 27);

/// Whether every point of the straight segment from `from` to `to` lies within `reach` world
/// units of a creep cell of `field` (the larva's death test, [`CreepField::has_creep_near`]).
///
/// The segment is cut into `n` equal steps of at most `step` = min([`WALK_SAMPLE_STEP`],
/// `reach`), and each of its `n + 1` samples must have creep within `reach - step / 2`. Every
/// point of the segment lies within `step / 2` of a sample, so by the triangle inequality it
/// lies within `reach` of creep: the test never accepts a segment the death test would reject
/// at some point (up to the rounding of a sample's position, a few raw units). It may refuse a
/// segment that just stays within reach, including any walk from a point less than `step / 2`
/// inside the edge of the reach; the larva then waits for its next draw. With no reach (no
/// shipped body) the samples are tested at radius zero, every [`WALK_SAMPLE_STEP`].
///
/// Deterministic: fixed-point arithmetic only, samples in order from `from`.
fn walk_stays_on_creep(field: &CreepField, from: SimVec2, to: SimVec2, reach: SimScalar) -> bool {
    let Some((radius, steps)) = creep_samples(from, to, reach) else {
        return false;
    };
    let delta = to - from;
    (0..=steps).all(|k| field.has_creep_near(from + delta * k / steps, radius))
}

/// The sampling of [`walk_stays_on_creep`] for a segment from `from` to `to`: the radius each
/// sample is tested at (`reach` less half a step) and the number of equal steps; `None` when
/// the count does not fit an `i32`.
fn creep_samples(from: SimVec2, to: SimVec2, reach: SimScalar) -> Option<(SimScalar, i32)> {
    let step = if reach > SimScalar::ZERO {
        WALK_SAMPLE_STEP.min(reach)
    } else {
        WALK_SAMPLE_STEP
    };
    let radius = (reach - step / 2).max(SimScalar::ZERO);
    let steps = ((to - from).length() / step)
        .saturating_ceil()
        .saturating_to_u32();
    i32::try_from(steps.max(1))
        .ok()
        .map(|steps| (radius, steps))
}

/// Where a contact correction of a creep-bound body from `from` to `to` may end (plan
/// `2026-12-15-swarm-playable` D-9, B-282; 5.0.14 `Mover Creep`, whose pathing layer is creep):
/// `to` when every sample of the segment after `from` keeps creep within `reach`, otherwise the
/// last sample before the first that does not, or `None` (the correction is dropped and the body
/// stays at `from`) when the first one does not.
///
/// The samples are [`walk_stays_on_creep`]'s, so an end it returns passes the larva's death test
/// ([`CreepField::has_creep_near`] at `reach`). `from` itself is not tested: a body near the
/// edge of its reach may still be pushed deeper onto creep. A forced displacement and receding
/// creep are not clamped here; they kill the larva as before. Deterministic: fixed-point
/// arithmetic only, samples in order from `from`.
#[must_use]
pub(crate) fn hold_to_creep(
    field: &CreepField,
    from: SimVec2,
    to: SimVec2,
    reach: SimScalar,
) -> Option<SimVec2> {
    if from == to {
        return Some(to);
    }
    let (radius, steps) = creep_samples(from, to, reach)?;
    let delta = to - from;
    let mut held = None;
    for k in 1..=steps {
        let sample = if k == steps {
            to
        } else {
            from + delta * k / steps
        };
        if !field.has_creep_near(sample, radius) {
            break;
        }
        held = Some(sample);
    }
    held
}

/// `point`, or, when it lies farther than `leash` from `anchor`, the point of the leash's
/// circle on the way from `anchor` to it.
fn leash_point(point: SimVec2, anchor: SimVec2, leash: SimScalar) -> SimVec2 {
    let away = point - anchor;
    if away.length() <= leash {
        point
    } else {
        anchor + away.normalize_or_zero() * leash
    }
}

#[cfg(test)]
mod tests {
    use super::{hold_to_creep, leash_point, walk_stays_on_creep};
    use crate::creep::CreepField;
    use sim_types::{SimScalar, SimVec2};

    /// A 12 × 3 field with creep on every column but `gap`.
    fn strip(gap: &[u32]) -> CreepField {
        let mut field = CreepField::new(12, 3);
        for y in 0..3 {
            for x in (0..12).filter(|x| !gap.contains(x)) {
                let index = y * 12 + x;
                field.cells[(index / 64) as usize] |= 1 << (index % 64);
            }
        }
        field
    }

    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// The shipped larva's reach: radius 0.125 plus the bonus 0.365.
    fn reach() -> SimScalar {
        SimScalar::from_num(0.49)
    }

    /// Plan `2026-12-15-swarm-playable` D-9: a correction that stays within reach of creep is
    /// kept whole; one that crosses out of reach is cut back to its last sample within reach,
    /// which passes the death test; one whose first sample is out of reach is dropped; a still
    /// body keeps its place.
    #[test]
    fn a_correction_is_cut_back_to_the_last_sample_within_reach_of_creep() {
        // Columns 5 and 6 have no creep: x in [5, 7) lies out of creep, and 5 + 0.49 out of
        // reach.
        let gap = strip(&[5, 6]);
        assert_eq!(
            hold_to_creep(&gap, at(3.0, 1.5), at(4.2, 1.5), reach()),
            Some(at(4.2, 1.5))
        );
        let held = hold_to_creep(&gap, at(4.0, 1.5), at(6.0, 1.5), reach());
        assert!(
            held.is_some_and(|end| end.x > SimScalar::from_num(4.0)
                && end.x < SimScalar::from_num(5.49)
                && end.y == SimScalar::from_num(1.5)
                && gap.has_creep_near(end, reach())),
            "cut back before the gap, passing the death test: {held:?}"
        );
        // From the very edge of the reach, the first sample outwards is already out of it.
        assert_eq!(
            hold_to_creep(&gap, at(5.47, 1.5), at(6.0, 1.5), reach()),
            None
        );
        // Inwards from there it is kept: the start itself is not tested.
        assert_eq!(
            hold_to_creep(&gap, at(5.47, 1.5), at(4.5, 1.5), reach()),
            Some(at(4.5, 1.5))
        );
        assert_eq!(
            hold_to_creep(&gap, at(6.0, 1.5), at(6.0, 1.5), reach()),
            Some(at(6.0, 1.5))
        );
    }

    /// A walk on creep is taken; one whose middle lies farther than the reach from creep is not,
    /// even when both ends have creep; a start within the reach's last half sample step is not.
    #[test]
    fn a_walk_is_taken_only_when_it_stays_within_reach_of_creep() {
        let solid = strip(&[]);
        assert!(walk_stays_on_creep(
            &solid,
            at(1.2, 1.5),
            at(10.8, 1.5),
            reach()
        ));
        assert!(walk_stays_on_creep(
            &solid,
            at(5.0, 1.5),
            at(5.0, 1.5),
            reach()
        ));
        let two = strip(&[5, 6]);
        assert!(!walk_stays_on_creep(
            &two,
            at(6.6, 1.5),
            at(4.9, 1.5),
            reach()
        ));
        assert!(walk_stays_on_creep(
            &two,
            at(5.4, 1.5),
            at(4.2, 1.5),
            reach()
        ));
        // One empty column: its centre lies 0.5 from creep, past the reach of 0.49.
        let one = strip(&[5]);
        assert!(!walk_stays_on_creep(
            &one,
            at(4.9, 1.5),
            at(6.1, 1.5),
            reach()
        ));
        assert!(walk_stays_on_creep(
            &one,
            at(4.9, 1.5),
            at(5.4, 1.5),
            reach()
        ));
        assert!(!walk_stays_on_creep(
            &one,
            at(5.48, 1.5),
            at(4.5, 1.5),
            reach()
        ));
        // With a reach of 0.6 the column is crossed.
        let wide = SimScalar::from_num(0.6);
        assert!(walk_stays_on_creep(&one, at(4.9, 1.5), at(6.1, 1.5), wide));
    }

    /// Soundness: every walk the test takes stays within the reach at every point, checked at
    /// 1/1024 of a unit, over a fan of walks across one and two empty columns.
    #[test]
    fn every_taken_walk_stays_within_reach_at_every_point() {
        let mut taken = 0;
        for field in [strip(&[5]), strip(&[5, 6]), strip(&[3, 6, 7])] {
            for from in 0..24 {
                for to in 0..24 {
                    let from = at(2.0 + f64::from(from) * 0.3, 0.4 + f64::from(from % 5) * 0.5);
                    let to = at(2.1 + f64::from(to) * 0.3, 2.6 - f64::from(to % 4) * 0.5);
                    if !walk_stays_on_creep(&field, from, to, reach()) {
                        continue;
                    }
                    taken += 1;
                    let delta = to - from;
                    for k in 0..=1024 {
                        let point = from + delta * k / 1024;
                        assert!(
                            field.has_creep_near(point, reach()),
                            "{from} to {to}: {point} is off creep"
                        );
                    }
                }
            }
        }
        assert!(taken > 300, "many walks are taken: {taken}");
    }

    /// A point within the leash is kept; one beyond is pulled onto the circle towards it.
    #[test]
    fn a_point_beyond_the_leash_is_pulled_onto_its_circle() {
        let anchor = SimVec2::from_i32(10, 10);
        let near = SimVec2::new(SimScalar::from_num(10.5), SimScalar::from_i32(10));
        assert_eq!(leash_point(near, anchor, SimScalar::ONE), near);
        let far = SimVec2::from_i32(13, 10);
        assert_eq!(
            leash_point(far, anchor, SimScalar::ONE),
            SimVec2::from_i32(11, 10)
        );
        let edge = SimVec2::from_i32(11, 10);
        assert_eq!(leash_point(edge, anchor, SimScalar::ONE), edge);
        let diagonal = leash_point(SimVec2::from_i32(13, 14), anchor, SimScalar::ONE);
        assert!((diagonal - anchor).length() <= SimScalar::ONE + SimScalar::from_raw(16));
    }
}
