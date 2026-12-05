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
//!   point without creep is not taken (the larva waits for its next draw). The larva then walks
//!   there under an ordinary `Move` order.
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

use super::LarvaLink;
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
        if body.requires_creep && !self.creep.field().has_creep_at(target) {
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
    use super::leash_point;
    use sim_types::{SimScalar, SimVec2};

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
