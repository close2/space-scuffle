//! What a unit does this tick before any walk of its own order is considered (plan
//! `2026-12-20-cleanroom-movement` Amendment 19, A19-2 and A19-5; B-421).
//!
//! # Responsibility
//! [`SimWorld::shared_motion`] answers, for one actor and in this order:
//! 1. an action-locked unit (stun, a status that holds it, a cast's finish hold or lock, a
//!    channel) stands and keeps its orders ([`SharedMotion::Locked`]);
//! 2. a unit on hold, immobile or channelling casts its front cast or switch once it faces
//!    (`anchored_front_cast`), drops a switch its stance refuses, or stands;
//! 3. a weapon wind-up holds the unit, or lets it glide on at its deceleration
//!    (`wind_up_motion`, `glide_through_wind_up`) instead of any walk its order asks for;
//! 4. then the front order: a task leg walks to `Entity::task.goal`; an explicit attack or a
//!    follow whose enemy target is lost to fog walks to the last seen point (`last_seen_goal`,
//!    `follow_lost_goal`, B-195); a cast or a mode switch approaches its reach
//!    (`cast_approach_goal`, `switch_motion`) or starts (`start_cast`: halt, turn, glide, cast).
//!
//! Every other case is [`SharedMotion::Order`]: the movement phase answers the order by its own
//! rules (travel, pursuit, follow, stand).
//!
//! # How it fits
//! The movement phase (`movement::cleanroom::tick`) asks once per unit, walks, and runs the
//! prepared casts after every unit has decided ([`SimWorld::attempt_prepared_cast`]).
//!
//! # Invariants
//! - Reads the tick-start world only; the answer does not depend on the order actors are asked.
//! - A glide's end is a step the unit's own terrain test permits; contact and the terrain clamp
//!   run on it afterwards.

use super::{cast_facing, cast_start, clamp_into_domain, CastStart, MotionEntry, WindUp};
use crate::entity::Entity;
use crate::movement::MovementInvariant;
use crate::SimWorld;
use sim_types::{AttackOrigin, EntityId, ModeDirection, SimAngle, SimScalar, SimVec2, UnitOrder};
use std::ops::ControlFlow;

/// A cast's caster, ability index and targets.
type CastRequest = (EntityId, u8, Option<SimVec2>, Option<EntityId>);

/// A cast prepared before the walks and run after them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PreparedCast {
    request: CastRequest,
    /// The direction of a mode switch (plan `2026-12-08-liberator-defender-viking-landing`
    /// D-1); `None` for every other cast.
    switch: Option<ModeDirection>,
    /// The bearing a halting caster turns its hull towards just before the attempt, when it
    /// faces its cast only after this tick's turn (plan `2026-12-14-cast-facing` D-2); `None`
    /// when it needs no turn. A gliding caster turns with its glide instead.
    turn: Option<SimAngle>,
}

/// What the shared checks leave a unit's own walk this tick (module documentation).
pub(crate) enum SharedMotion {
    /// No check settles the unit: the movement phase answers the front order.
    Order,
    /// Action-locked: it stands with its orders and movement memory untouched.
    Locked,
    /// It stands this tick; a caster turning towards its target asks for `heading`.
    Stand {
        /// The facing the hull turns towards within its stationary budget, if any.
        heading: Option<SimAngle>,
    },
    /// It glides on along its own motion (a `Slowing` wind-up, a gliding cast start): the
    /// glide's end, settled on terrain, world units; and the facing it asks for.
    Glide {
        /// Where the glide ends this tick, world units.
        to: SimVec2,
        /// The facing the hull turns towards, if any.
        heading: Option<SimAngle>,
    },
    /// It casts its front cast or switch after every unit's decision; `glide` is where a
    /// caster that casts while gliding ends its glide, world units.
    Cast {
        /// The prepared cast, run by [`SimWorld::attempt_prepared_cast`].
        cast: PreparedCast,
        /// The end of the glide it casts in, if it glides.
        glide: Option<SimVec2>,
        /// The facing a gliding caster turns towards while it casts, if any.
        heading: Option<SimAngle>,
    },
    /// A weapon wind-up against `target` holds the unit (`glide` `None`) or lets it glide to
    /// the given end, world units (a `Slowing` weapon). It stops only a walk: the
    /// movement phase still decides the order (an attacker anchored in range keeps its anchor),
    /// then replaces any walk by the hold or the glide.
    WindUp {
        /// The swing's bound target.
        target: EntityId,
        /// Where a `Slowing` glide ends this tick, world units; `None` holds.
        glide: Option<SimVec2>,
    },
    /// Its front switch is refused by its settled stance: the order is dropped and the next
    /// order decides on the same tick.
    DropSwitch,
    /// It walks to a point the shared rules chose.
    Walk(SharedWalk),
}

/// A walk whose goal the shared rules chose (module documentation, item 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SharedWalk {
    /// The goal, world units, inside the unit's domain.
    pub(crate) point: SimVec2,
    /// World units short of `point` the walk brakes to rest: zero for a destination, a cast's
    /// reach for its approach, `None` for an approach that does not decelerate.
    pub(crate) brake_short: Option<SimScalar>,
    /// Which rule chose it.
    pub(crate) kind: SharedWalkKind,
}

/// The rule behind a [`SharedWalk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SharedWalkKind {
    /// A task leg: the economy or transport phase set `Entity::task.goal`; movement ends the
    /// leg, never the task.
    TaskLeg,
    /// An explicit attack or a follow whose enemy target is lost to fog walks to where it was
    /// last seen and ends there (B-195).
    LastSeen,
    /// A cast or mode switch walks until its target is in reach.
    CastApproach,
}

impl SharedMotion {
    /// The glide to `to` or, without one, the stand of a unit whose hull asks for `heading`.
    fn resting(to: Option<SimVec2>, heading: Option<SimAngle>) -> Self {
        to.map_or(Self::Stand { heading }, |to| Self::Glide { to, heading })
    }

    /// A cast from where the caster stands, its hull turned towards `turn` first.
    fn halted_cast(
        request: CastRequest,
        switch: Option<ModeDirection>,
        turn: Option<SimAngle>,
    ) -> Self {
        Self::Cast {
            cast: PreparedCast {
                request,
                switch,
                turn,
            },
            glide: None,
            heading: None,
        }
    }
}

impl SimWorld {
    /// What `id` does this tick by the shared checks (module documentation).
    ///
    /// # Errors
    /// A [`MovementInvariant`] of the checks (a missing archetype, an arithmetic fault, an actor
    /// outside its domain where an entry is needed).
    pub(crate) fn shared_motion(&self, id: EntityId) -> Result<SharedMotion, MovementInvariant> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "movement actor is absent",
            })?;
        if actor.is_action_locked() {
            return Ok(SharedMotion::Locked);
        }
        if actor.is_on_hold() || actor.is_immobile || actor.channeling_remaining_ticks > 0 {
            let heading = match self.anchored_front_cast(id, actor) {
                ControlFlow::Break(action) => return Ok(action),
                ControlFlow::Continue(heading) => heading,
            };
            // An anchored unit that does not cast stands, or glides to rest: one merely
            // holding, and one in a channel into a mode that glides.
            let glide = if self.stands_anchored(actor) {
                None
            } else {
                self.coast(self.motion_entry(id)?, actor)?
            };
            return Ok(SharedMotion::resting(glide, heading));
        }
        let glide = match self.wind_up_motion(actor)? {
            WindUp::Free => return self.order_motion(actor),
            WindUp::Hold => None,
            WindUp::Glide(target) => {
                self.glide_through_wind_up(self.motion_entry(id)?, actor, target)?
            }
        };
        let target = match actor.weapon_phase {
            crate::WeaponPhase::Windup { target_id, .. } => target_id,
            _ => id,
        };
        Ok(SharedMotion::WindUp { target, glide })
    }

    /// Where `id`'s own motion carries it on this tick, world units, when its order stops it (the
    /// owner's answer to Q0067): with `attacking` in its weapon's band of that target, the glide
    /// cut at the band's edges, none for a weapon that stops its unit without deceleration
    /// (`stop_to_attack`); otherwise the coast of a unit whose walk ended. `None` when it rests at
    /// once.
    ///
    /// # Errors
    /// As [`Self::shared_motion`].
    pub(crate) fn stopping_glide(
        &self,
        id: EntityId,
        attacking: Option<EntityId>,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "movement actor is absent",
            })?;
        let entry = self.motion_entry(id)?;
        match attacking.filter(|target| self.entities.contains_key(target)) {
            Some(target) => self.stop_to_attack(entry, actor, target),
            None => self.coast(entry, actor),
        }
    }

    /// Whether `id`'s front switch is dropped before any unit decides: a switch its settled stance
    /// refuses, at the front of a unit that is not action-locked, and, unless anchored, not held by
    /// a wind-up (whose gate comes first). The movement phase pops such orders first, so the unit
    /// decides on its next order on the same tick.
    pub(crate) fn drops_front_switch(&self, id: EntityId) -> bool {
        let Some(actor) = self.entities.get(&id) else {
            return false;
        };
        if actor.is_action_locked() || !self.front_switch_refused(actor) {
            return false;
        }
        let anchored = actor.is_on_hold() || actor.is_immobile;
        anchored || matches!(self.wind_up_motion(actor), Ok(WindUp::Free))
    }

    /// The cast an anchored unit (holding, immobile or channelling) makes of its front order
    /// (plan `2026-11-09-client-mode-commands` D-6b: a sieged tank told to focus and then, with
    /// Shift, to unsiege, unsieges once the target is gone): a cast or a mode switch, once no
    /// channel runs; a switch its settled stance refuses is dropped (plan
    /// `2026-12-08-liberator-defender-viking-landing` D-1). Continues when it casts nothing, with
    /// the bearing a caster that does not face its target after this tick's turn stands and turns
    /// towards (plan `2026-12-14-cast-facing` D-2).
    fn anchored_front_cast(
        &self,
        id: EntityId,
        actor: &Entity,
    ) -> ControlFlow<SharedMotion, Option<SimAngle>> {
        // A committed healer holds; it never casts its order again (plan
        // `2026-12-16-heal-and-repair` D-4, D-5).
        if actor.channeling_remaining_ticks > 0 || actor.heals_by_front_order() {
            return ControlFlow::Continue(None);
        }
        if self.front_switch_refused(actor) {
            return ControlFlow::Break(SharedMotion::DropSwitch);
        }
        let (request, switch) = match actor.order_queue.front() {
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }) => ((id, ability_index, target_pos, target_entity), None),
            Some(&UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }) => ((id, ability_index, target, None), Some(direction)),
            _ => return ControlFlow::Continue(None),
        };
        match self.turn_to_cast(actor, request, switch) {
            ControlFlow::Continue(turn) => {
                ControlFlow::Break(SharedMotion::halted_cast(request, switch, turn))
            }
            ControlFlow::Break(bearing) => ControlFlow::Continue(bearing),
        }
    }

    /// The turn of a caster that stands (plan `2026-12-14-cast-facing` D-2, §2.2 rule 6):
    /// continues when it faces its cast after this tick's turn, with the heading it turns to first,
    /// if any; breaks when it does not, with the bearing it stands and turns towards.
    fn turn_to_cast(
        &self,
        actor: &Entity,
        (_, ability_index, target_pos, target_entity): CastRequest,
        switch: Option<ModeDirection>,
    ) -> ControlFlow<Option<SimAngle>, Option<SimAngle>> {
        let cast = (ability_index, target_pos, target_entity);
        let Some(facing) = self.cast_facing_of(actor, cast, switch) else {
            return ControlFlow::Continue(None);
        };
        let (after, faces) =
            cast_facing::cast_facing(actor.heading, facing, actor.hull_turn_budget);
        if faces {
            ControlFlow::Continue((after != actor.heading).then_some(after))
        } else {
            ControlFlow::Break(facing.bearing)
        }
    }

    /// Item 4 of the module documentation: the front order's shared walk or cast.
    fn order_motion(&self, actor: &Entity) -> Result<SharedMotion, MovementInvariant> {
        let walk = |point, kind| {
            SharedMotion::Walk(SharedWalk {
                point,
                brake_short: Some(SimScalar::ZERO),
                kind,
            })
        };
        let last_seen = |goal: Option<SimVec2>| {
            goal.map_or(SharedMotion::Order, |goal| {
                walk(goal, SharedWalkKind::LastSeen)
            })
        };
        match actor.order_queue.front() {
            Some(_) if actor.has_task_order() => {
                Ok(actor.task.goal.map_or(SharedMotion::Order, |goal| {
                    walk(goal, SharedWalkKind::TaskLeg)
                }))
            }
            Some(&UnitOrder::AttackTarget { target, origin }) => {
                let lost = origin == AttackOrigin::Explicit
                    && actor.movement.lost_target_point(target).is_some();
                if !lost {
                    return Ok(SharedMotion::Order);
                }
                let entry = self.motion_entry(actor.id)?;
                Ok(last_seen(self.last_seen_goal(entry, actor, target)))
            }
            Some(&UnitOrder::Follow { target, .. }) => {
                if actor.movement.lost_target_point(target).is_none() {
                    return Ok(SharedMotion::Order);
                }
                let entry = self.motion_entry(actor.id)?;
                Ok(last_seen(self.follow_lost_goal(entry, actor, target)))
            }
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }) => {
                let request = (actor.id, ability_index, target_pos, target_entity);
                self.cast_motion(self.motion_entry(actor.id)?, actor, request)
            }
            Some(&UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }) => {
                let request = (actor.id, ability_index, target, None);
                self.switch_motion(self.motion_entry(actor.id)?, actor, request, direction)
            }
            _ => Ok(SharedMotion::Order),
        }
    }

    /// The motion of a unit whose front order is the cast `request`: a committed healer keeps its
    /// target in reach rather than casting again ([`Self::healer_motion`]); an effect ability out
    /// of range walks toward its target first (plan `2026-11-10-spellcaster-mechanics` D-7.1); a
    /// caster in range casts.
    fn cast_motion(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        request: CastRequest,
    ) -> Result<SharedMotion, MovementInvariant> {
        let (_, ability_index, target_pos, target_entity) = request;
        if actor.heals_by_front_order() {
            return self.healer_motion(entry, actor, ability_index, target_entity);
        }
        let Some(ability) = self.cast_ability(actor, ability_index) else {
            return Ok(SharedMotion::halted_cast(request, None, None));
        };
        if let Some(approach) = self.cast_approach_goal(actor, ability, target_pos, target_entity) {
            return Ok(self.approach(entry, approach, ability.stops_without_deceleration));
        }
        let start = cast_start(entry, ability).map_err(|e| super::arithmetic(actor.id, e))?;
        self.start_cast(entry, actor, (request, None), start)
    }

    /// The motion of a committed healer (plan `2026-12-16-heal-and-repair` D-5, 5.0.14
    /// `ReApproachable`): within the cast range of its target it coasts as an idle unit does
    /// (gliding on, `AllowMovement`); beyond it, it walks towards the target's position this tick.
    /// A target gone coasts too: the healing pass ends the healing next.
    fn healer_motion(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        ability_index: u8,
        target_entity: Option<EntityId>,
    ) -> Result<SharedMotion, MovementInvariant> {
        let approach = self.cast_ability(actor, ability_index).and_then(|ability| {
            self.cast_approach_goal(actor, ability, None, target_entity)
                .map(|goal| (goal, ability.stops_without_deceleration))
        });
        Ok(match approach {
            Some((goal, no_deceleration)) => self.approach(entry, goal, no_deceleration),
            None => SharedMotion::resting(self.coast(entry, actor)?, None),
        })
    }

    /// The motion of a mobile unit whose front order is the mode switch `request` in `direction`
    /// (plan `2026-12-08-liberator-defender-viking-landing` D-1, D-3): dropped when its settled
    /// stance refuses it; a switch into a zoned mode first walks until its point is in reach, as a
    /// targeted cast does; any other waits for rest and is cast where the unit stands, as a mode
    /// toggle always has.
    fn switch_motion(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        request: CastRequest,
        direction: ModeDirection,
    ) -> Result<SharedMotion, MovementInvariant> {
        if self.front_switch_refused(actor) {
            return Ok(SharedMotion::DropSwitch);
        }
        let (_, ability_index, target, _) = request;
        let Some(ability) = self.cast_ability(actor, ability_index) else {
            return Ok(SharedMotion::halted_cast(request, Some(direction), None));
        };
        let arch = self.catalog.get(actor.unit_type_id);
        let approach = target
            .filter(|_| {
                arch.as_ref().is_ok_and(|arch| {
                    crate::world::mode_switch::approaches_point(arch, ability_index, direction)
                })
            })
            .and_then(|point| self.switch_approach_goal(actor, ability, point));
        if let Some(goal) = approach {
            return Ok(self.approach(entry, goal, ability.stops_without_deceleration));
        }
        let mut start = cast_start(entry, ability).map_err(|e| super::arithmetic(actor.id, e))?;
        // A switch into a mode that glides to rest does not wait for rest (plan
        // `2026-12-12-sc2-mechanic-gaps` D-6, 5.0.14 `WaitUntilStopped 0`).
        if start == CastStart::WaitForRest
            && arch.is_ok_and(|arch| {
                crate::world::mode_switch::switch_glides(arch, ability_index, direction)
            })
        {
            start = CastStart::CastGliding;
        }
        self.start_cast(entry, actor, (request, Some(direction)), start)
    }

    /// The walk that brings a caster's target in reach: to `goal`, moved into the unit's domain,
    /// braking to rest `reach` short of it unless the ability stops it without deceleration
    /// (plan `2026-12-07-ability-no-deceleration` D-2).
    fn approach(
        &self,
        entry: MotionEntry,
        (goal, reach): (SimVec2, SimScalar),
        no_deceleration: bool,
    ) -> SharedMotion {
        SharedMotion::Walk(SharedWalk {
            point: clamp_into_domain(entry.policy, &self.map, goal),
            brake_short: (!no_deceleration).then_some(reach),
            kind: SharedWalkKind::CastApproach,
        })
    }

    /// The motion of a caster on the tick its targeted cast comes in range, by its
    /// [`CastStart`] (plan `2026-12-07-ability-no-deceleration` D-3): a halt casts with no step;
    /// a cast while gliding casts and carries the glide; a wait for rest glides and keeps the
    /// order at the front. The glide is the B-39 glide along the caster's own motion.
    fn start_cast(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        (request, switch): (CastRequest, Option<ModeDirection>),
        start: CastStart,
    ) -> Result<SharedMotion, MovementInvariant> {
        if start == CastStart::Halt {
            // A halting caster turns in place (plan `2026-12-14-cast-facing` D-2): it casts
            // once the turn brings its target within the arc, else it stands and turns.
            return Ok(match self.turn_to_cast(actor, request, switch) {
                ControlFlow::Continue(turn) => SharedMotion::halted_cast(request, switch, turn),
                ControlFlow::Break(heading) => SharedMotion::Stand { heading },
            });
        }
        let fault = |e| super::arithmetic(entry.id, e);
        let step = super::glide_step(entry).map_err(fault)?;
        let glide = super::settle_glide(&self.map, entry, actor, step).map_err(fault)?;
        // A gliding caster turns towards its target while it glides (Q0220 U-61) and casts on
        // the first tick it both may and faces (plan `2026-12-14-cast-facing` D-2).
        let (_, ability_index, target_pos, target_entity) = request;
        let cast = (ability_index, target_pos, target_entity);
        let (mut heading, mut faces) = (None, true);
        if let Some(facing) = self.cast_facing_of(actor, cast, switch) {
            let budget = cast_facing::glide_budget(entry, actor, glide);
            let (after, faced) = cast_facing::cast_facing(actor.heading, facing, budget);
            faces = faced;
            if after != actor.heading || !faces {
                heading = facing.bearing;
            }
        }
        if start == CastStart::CastGliding && faces {
            return Ok(SharedMotion::Cast {
                cast: PreparedCast {
                    request,
                    switch,
                    turn: None,
                },
                glide,
                heading,
            });
        }
        Ok(SharedMotion::resting(glide, heading))
    }

    /// Runs a prepared cast and its success edits (plan `2026-11-10-spellcaster-mechanics` D-7,
    /// `2026-12-14-cast-facing` D-2): a halting caster's turn lands first; on success the actor's
    /// tick-start position becomes `origin` (where it stood before the cast) and the order is
    /// completed (popped, unless a committed healing keeps it). A cast that breaks an invariant is
    /// reported and the order kept; one refused for an ordinary reason completes the order too,
    /// and tells its owner if it was to place a structure.
    pub(crate) fn attempt_prepared_cast(&mut self, cast: &PreparedCast, origin: SimVec2) {
        let (id, ability, pos, target) = cast.request;
        if let Some(heading) = cast.turn {
            if let Some(actor) = self.entities.get_mut(&id) {
                actor.turn_hull_towards(heading);
            }
        }
        let attempt = match cast.switch {
            Some(direction) => self.try_switch_prevalidated(id, ability, direction, pos),
            None => self.try_execute_ability_prevalidated(id, ability, pos, target),
        };
        match attempt {
            Ok(cast_now) => {
                if !cast_now {
                    // The order is dropped below; one that was to place a structure says why.
                    self.report_refused_placement(id, ability, pos);
                }
                if let Some(actor) = self.entities.get_mut(&id) {
                    actor.pos_at_tick_start = origin;
                    // A committed healing keeps its order (plan `2026-12-16-heal-and-repair`
                    // D-4).
                    actor.complete_cast_order();
                }
            }
            Err(source) => self.report_movement_invariant(source),
        }
    }
}
