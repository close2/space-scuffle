//! What a follow order reads outside the walk itself (plan `2026-11-26-follow-order` D-3 to D-5;
//! `StarCraft` II 5.0.14's `move` on a unit).
//!
//! # Responsibility
//! Answers, from the tick-start world, whether a follow's target can be followed, whether the
//! follower's player ever saw it, where the follower walks once the target is lost to fog, and
//! whether a resting follower's rest still holds. Admission belongs to [`crate::movement`],
//! acquisition to [`crate::target_acquisition`], and the follower's walk, rest and end to the
//! movement phase (`movement::cleanroom::tick`).
//!
//! It also owns the follow-acquire switch (plan `2026-11-26-follow-order` §2.2 rule 7 and
//! Amendment 1, B-221; 5.0.14's `FollowAcquireRange`): before acquisition runs, a follower of an
//! enemy it can attack, by the rule an attack order's admission uses ([`Entity::can_attack`]),
//! has its follow replaced by an explicit attack on that enemy once the gap between their edges
//! is at most the movement rules' `follow_acquire_range`. The rest of its queue stays.
//!
//! # Invariants
//! - Every answer reads the tick-start world and the follower's own memory, so it does not depend
//!   on the order units are processed in.
//! - The slop and the acquire range are authored data.

use super::{clamp_into_domain, MotionEntry};
use crate::entity::Entity;
use crate::movement::math::within_distance;
use crate::movement::MotionPolicy;
use crate::SimWorld;
use sim_types::{AttackOrigin, EntityId, SimVec2, UnitOrder};

/// A follower's rest by its target (plan `2026-11-26-follow-order` D-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FollowRest {
    /// The unit followed.
    pub(crate) target: EntityId,
    /// Where the target stood when the rest began, world units: the follower walks again once
    /// the target stands more than the slop from here.
    pub(crate) anchor: SimVec2,
}

impl SimWorld {
    /// The follow-acquire switch (plan `2026-11-26-follow-order` §2.2 rule 7 and Amendment 1,
    /// B-221): every unit whose front order follows an enemy it may switch on
    /// ([`Self::follow_acquired`]) has that order replaced by an explicit `AttackTarget` on the
    /// same enemy, as 5.0.14 turns a move on a unit into an attack within `FollowAcquireRange`.
    /// The rest of its queue stays. The unit's targets are set and its walk starts afresh as
    /// acquisition's engagement does; when the attack ends, the follow does not resume.
    ///
    /// Runs once per tick before acquisition, so the new attack is acquisition's explicit order
    /// in the same tick. Every decision reads the tick-start state of the follower and its target
    /// only, and a switch changes neither position nor any other follower's decision, so the
    /// result does not depend on the order followers are visited in.
    // PERFORMANCE RATIONALE:
    // Why: The pass runs every tick over every entity, and the battle loop allocates nothing in
    //      steady state.
    // What: The switching followers are gathered into the world's reused `scratch_neighbors`
    //       buffer (idle between phases; acquisition clears it before use) instead of a fresh
    //       `Vec`, then rewritten one by one.
    // Trade-off: The pass borrows a buffer named for another phase, so it must return it before
    //            acquisition takes it, which `SimWorld::step_into`'s phase order guarantees.
    pub(crate) fn switch_follows_to_attacks(&mut self) {
        let mut switching = std::mem::take(&mut self.scratch_neighbors);
        switching.clear();
        switching.extend(
            self.entities
                .values()
                .filter(|actor| self.follow_acquired(actor).is_some())
                .map(|actor| actor.id),
        );
        for &id in &switching {
            let Some(actor) = self.entities.get_mut(&id) else {
                continue;
            };
            let Some(front) = actor.order_queue.front_mut() else {
                continue;
            };
            let &mut UnitOrder::Follow { target, .. } = front else {
                continue;
            };
            *front = UnitOrder::AttackTarget {
                target,
                origin: AttackOrigin::Explicit,
            };
            actor.current_target = Some(target);
            actor.weapon_target = None;
            actor.current_funnel_waypoints.clear();
            actor.movement.restart();
        }
        switching.clear();
        self.scratch_neighbors = switching;
    }

    /// The enemy `actor` switches to attacking this tick (B-221): its front order follows
    /// `target`, another player's unit that is followable, shown to `actor`'s player, and that
    /// `actor` can attack ([`Entity::can_attack`], the rule of an attack order's admission), and
    /// the gap between their edges, the centre distance less both collision radii in world
    /// units, is at most the movement rules' `follow_acquire_range`. `None` otherwise, among
    /// others for a follow of one's own unit, a hidden follower, or a follower whose weapons
    /// cannot target the enemy.
    fn follow_acquired(&self, actor: &Entity) -> Option<EntityId> {
        let Some(&UnitOrder::Follow { target, .. }) = actor.order_queue.front() else {
            return None;
        };
        if actor.is_hidden() || !actor.is_alive() {
            return None;
        }
        let followed = self.followable(target)?;
        if followed.owner == actor.owner
            || !Self::shown_to(&self.map, &self.vision_maps, actor.owner, followed)
        {
            return None;
        }
        let archetype = self.catalog.get(actor.unit_type_id).ok()?;
        let target_archetype = self.catalog.get(followed.unit_type_id).ok()?;
        if !actor.can_attack(archetype, followed, target_archetype) {
            return None;
        }
        let own =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor).ok()?;
        let theirs =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), followed)
                .ok()?;
        let range = self.catalog.movement_rules().follow_acquire_range();
        let reach = i128::from(range.raw())
            + i128::from(own.radius.raw())
            + i128::from(theirs.radius.raw());
        within_distance(actor.position, followed.position, reach).then_some(target)
    }

    /// The rest `actor`'s follow keeps this tick (D-4): the front
    /// order is a follow, the follower rests ([`crate::MovementMemory::follow_rest`]), and the
    /// target, still followable, stands within `follow_range_slop` of the rest's anchor. A
    /// follower whose rest ends this tick is no witness, so a whole group resumes together.
    pub(crate) fn resting_on(&self, actor: &Entity) -> Option<FollowRest> {
        let Some(&UnitOrder::Follow { target, .. }) = actor.order_queue.front() else {
            return None;
        };
        let anchor = actor.movement.follow_rest?;
        let followed = self.followable(target)?;
        let slop = self.catalog.movement_rules().follow_range_slop();
        within_distance(followed.position, anchor, i128::from(slop.raw()))
            .then_some(FollowRest { target, anchor })
    }

    /// Where a follower walks instead of following `target`, another player's unit its player has
    /// lost to fog (D-5, the B-195 rule of an attack order): the last-seen point, clamped into the
    /// follower's domain. The walk is a move's: it ends there.
    /// `None` while the target is seen, never seen under the order, gone, or one's own.
    pub(super) fn follow_lost_goal(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: EntityId,
    ) -> Option<SimVec2> {
        let point = actor.movement.lost_target_point(target)?;
        self.followable(target)?;
        Some(clamp_into_domain(entry.policy, &self.map, point))
    }

    /// Whether `actor` follows another player's `target` that its player neither shows now nor
    /// saw under the order (D-5): such a follow ends at once.
    pub(crate) fn never_seen(&self, actor: &Entity, target: &Entity) -> bool {
        target.owner != actor.owner
            && actor
                .movement
                .last_seen
                .is_none_or(|seen| seen.target != target.id)
            && !Self::shown_to(&self.map, &self.vision_maps, actor.owner, target)
    }

    /// `target` when it can be followed: alive and neither carried nor housed (D-5).
    pub(crate) fn followable(&self, target: EntityId) -> Option<&Entity> {
        self.entities
            .get(&target)
            .filter(|entity| entity.is_alive() && !entity.is_hidden())
    }
}
