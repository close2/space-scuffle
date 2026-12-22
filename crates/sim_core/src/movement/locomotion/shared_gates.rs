//! The movement phase's shared checks, as data for a pipeline that does its own walking (plan
//! `2026-12-20-cleanroom-movement` Amendment 19, A19-2 and A19-5; B-421).
//!
//! # Responsibility
//! [`SimWorld::shared_motion`] answers, for one actor, what the shipped movement phase's
//! [`SimWorld::walking_goal`] decides before any route is walked, by calling the same functions in
//! the same order:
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
//! Every other case is [`SharedMotion::Order`]: the calling pipeline answers the order by its own
//! rules (travel, pursuit, follow, stand). [`SimWorld::attempt_prepared_cast`] runs a prepared
//! cast with the shipped success edits; the shipped phase and the clean-room tick both call it.
//!
//! # How it fits
//! The shipped pipelines walk through `walking_goal` itself; the clean-room tick
//! (`movement::cleanroom::tick`) calls [`SimWorld::shared_motion`] instead of reimplementing the
//! checks, so a rule changed here changes both. The functions called are those of
//! `walking_goal`, unchanged, so no shipped golden moves.
//!
//! # Invariants
//! - Reads the tick-start world only; the answer does not depend on the order actors are asked.
//! - A glide's end is settled on the shipped terrain as the shipped phase settles it; the
//!   calling pipeline's own contact and clamp run on it afterwards.

use super::{
    cast_start, clamp_into_domain, MotionAction, MotionProposal, PreparedCast, WalkGoal, WindUp,
};
use crate::entity::Entity;
use crate::movement::{MotionPolicy, MovementInvariant, MovementLayer};
use crate::SimWorld;
use sim_types::{AttackOrigin, EntityId, SimAngle, SimScalar, SimVec2, UnitOrder};
use std::ops::ControlFlow;

/// What the shared checks leave a unit's own walk this tick (module documentation).
pub(crate) enum SharedMotion {
    /// No shared check settles the unit: its pipeline answers the front order.
    Order,
    /// Action-locked: it stands with its orders and pipeline memory untouched.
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
        /// The prepared cast, run by [`SimWorld::attempt_prepared_cast`] (boxed: it carries a
        /// whole motion proposal, the other answers a few scalars).
        cast: Box<PreparedCast>,
        /// The end of the glide it casts in, if it glides.
        glide: Option<SimVec2>,
        /// The facing a gliding caster turns towards while it casts, if any.
        heading: Option<SimAngle>,
    },
    /// A weapon wind-up against `target` holds the unit (`glide` `None`) or lets it glide to
    /// the given end, world units (a `Slowing` weapon). It stops only a walk: the calling
    /// pipeline still decides the order (an attacker anchored in range keeps its anchor), then
    /// replaces any walk by the hold or the glide.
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

impl SimWorld {
    /// The shared checks for `id` this tick (module documentation).
    ///
    /// # Errors
    /// A [`MovementInvariant`] of the shared functions (a missing archetype, an arithmetic
    /// fault, an actor outside its domain where an entry is needed).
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
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor)?;
        if actor.is_on_hold() || actor.is_immobile || actor.channeling_remaining_ticks > 0 {
            let mut proposal = MotionProposal::new(actor, policy);
            return Ok(match self.anchored_front_cast(id, actor, &mut proposal) {
                Some(MotionAction::DropSwitch) => SharedMotion::DropSwitch,
                Some(MotionAction::Cast(cast)) => SharedMotion::Cast {
                    cast: Box::new(cast),
                    glide: None,
                    heading: None,
                },
                // An anchored unit that does not cast stands, or glides to rest: one merely
                // holding, and one in a channel into a mode that glides.
                Some(_) | None => {
                    if !self.stands_anchored(actor) {
                        self.coast(self.motion_entry(id)?, actor, &mut proposal)?;
                    }
                    glide_of(actor, &proposal)
                }
            });
        }
        let glide = match self.wind_up_motion(actor)? {
            WindUp::Free => return self.order_motion(actor, policy),
            WindUp::Hold => None,
            WindUp::Glide(target) => {
                let entry = self.motion_entry(id)?;
                let mut proposal = MotionProposal::new(actor, policy);
                self.glide_through_wind_up(entry, actor, target, &mut proposal)?;
                (proposal.position != actor.position).then_some(proposal.position)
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
    /// ([`super::Pursuit::stop_to_attack`]); otherwise the coast of a unit whose walk ended.
    /// `None` when it rests at once.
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
        let mut proposal = MotionProposal::new(actor, entry.policy);
        let target = attacking.and_then(|id| self.entities.get(&id).map(|e| (id, e)));
        if let Some((target_id, target)) = target {
            let origin = AttackOrigin::Explicit;
            if let Some(band) = self.pursuit_band(entry, actor, target, target_id, origin)? {
                band.stop_to_attack(&self.map, entry, actor, target.position, &mut proposal)
                    .map_err(|e| super::arithmetic(id, e))?;
            }
        } else {
            self.coast(entry, actor, &mut proposal)?;
        }
        Ok((proposal.position != actor.position).then_some(proposal.position))
    }

    /// Whether the shipped phase would drop `id`'s front switch before it decides (its
    /// `DropSwitch` loop): a switch its settled stance refuses, at the front of a unit that is
    /// not action-locked, and, unless anchored, not held by a wind-up (whose gate comes first).
    /// The clean-room tick pops such orders before any unit decides, so "decide again" reads the
    /// next order on the same tick.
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

    /// Item 4 of the module documentation: the front order's shared walk or cast.
    fn order_motion(
        &self,
        actor: &Entity,
        policy: MotionPolicy,
    ) -> Result<SharedMotion, MovementInvariant> {
        let walk = |point, brake_short, kind| {
            SharedMotion::Walk(SharedWalk {
                point,
                brake_short,
                kind,
            })
        };
        match actor.order_queue.front() {
            Some(_) if actor.has_task_order() => {
                Ok(actor.task.goal.map_or(SharedMotion::Order, |goal| {
                    walk(goal, Some(SimScalar::ZERO), SharedWalkKind::TaskLeg)
                }))
            }
            Some(&UnitOrder::AttackTarget { target, origin }) => {
                let lost = origin == AttackOrigin::Explicit
                    && actor.movement.lost_target_point(target).is_some();
                if !lost {
                    return Ok(SharedMotion::Order);
                }
                let entry = self.motion_entry(actor.id)?;
                Ok(self
                    .last_seen_goal(entry, actor, target, origin)
                    .map_or(SharedMotion::Order, |goal| {
                        walk(goal, Some(SimScalar::ZERO), SharedWalkKind::LastSeen)
                    }))
            }
            Some(&UnitOrder::Follow { target, .. }) => {
                if actor.movement.lost_target_point(target).is_none() {
                    return Ok(SharedMotion::Order);
                }
                let entry = self.motion_entry(actor.id)?;
                Ok(self
                    .follow_lost_goal(entry, actor, target)
                    .map_or(SharedMotion::Order, |goal| {
                        walk(goal, Some(SimScalar::ZERO), SharedWalkKind::LastSeen)
                    }))
            }
            Some(UnitOrder::CastAbility { .. } | UnitOrder::SwitchMode { .. }) => {
                self.shared_cast_motion(actor, policy)
            }
            _ => Ok(SharedMotion::Order),
        }
    }

    /// A cast or switch at the front: the shipped `walking_goal` cast branch (`cast_motion`, with
    /// a committed healer's `healer_motion`, plan `2026-12-16-heal-and-repair` D-5) and
    /// `switch_motion`, their answers turned into data.
    fn shared_cast_motion(
        &self,
        actor: &Entity,
        policy: MotionPolicy,
    ) -> Result<SharedMotion, MovementInvariant> {
        let entry = self.motion_entry(actor.id)?;
        let proposal = MotionProposal::new(actor, policy);
        let flow = match actor.order_queue.front() {
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos: _,
                target_entity,
            }) if actor.heals_by_front_order() => {
                self.healer_motion(entry, actor, ability_index, target_entity, proposal)?
            }
            Some(&UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }) => {
                let request = (actor.id, ability_index, target_pos, target_entity);
                let Some(ability) = self.cast_ability(actor, ability_index) else {
                    return Ok(SharedMotion::Cast {
                        cast: Box::new(PreparedCast {
                            request,
                            switch: None,
                            glide: None,
                            turn: None,
                        }),
                        glide: None,
                        heading: None,
                    });
                };
                if let Some((goal, reach)) =
                    self.cast_approach_goal(actor, ability, target_pos, target_entity)
                {
                    ControlFlow::Continue((
                        proposal,
                        WalkGoal {
                            point: clamp_into_domain(entry.policy, &self.map, goal),
                            brake_short: (!ability.stops_without_deceleration).then_some(reach),
                        },
                    ))
                } else {
                    let start =
                        cast_start(entry, ability).map_err(|e| super::arithmetic(actor.id, e))?;
                    self.start_cast(entry, actor, (request, None), start, proposal)?
                }
            }
            Some(&UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }) => self.switch_motion(entry, actor, (ability_index, direction, target), proposal)?,
            _ => return Ok(SharedMotion::Order),
        };
        Ok(match flow {
            ControlFlow::Continue((_, goal)) => SharedMotion::Walk(SharedWalk {
                point: goal.point,
                brake_short: goal.brake_short,
                kind: SharedWalkKind::CastApproach,
            }),
            ControlFlow::Break(action) => action_motion(actor, action),
        })
    }

    /// Runs a prepared cast with the shipped success edits (plan
    /// `2026-11-10-spellcaster-mechanics` D-7, `2026-12-14-cast-facing` D-2): a halting caster's
    /// turn lands first; on success the actor's tick-start position becomes `origin` (where it
    /// stood before the cast), an air caster's funnel is cleared, and the order is completed (popped, unless a committed
    /// healing keeps it). A
    /// refused cast is reported and the order kept. `layer` is the caster's movement layer.
    pub(crate) fn attempt_prepared_cast(
        &mut self,
        cast: &PreparedCast,
        origin: SimVec2,
        layer: MovementLayer,
    ) {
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
            Ok(_) => {
                if let Some(actor) = self.entities.get_mut(&id) {
                    actor.pos_at_tick_start = origin;
                    if layer == MovementLayer::Air {
                        actor.current_funnel_waypoints.clear();
                    }
                    // A committed healing keeps its order (plan `2026-12-16-heal-and-repair`
                    // D-4).
                    actor.complete_cast_order();
                }
            }
            Err(source) => self.report_movement_invariant(source),
        }
    }
}

/// The data of a finished action of the shipped cast start: a cast (with its glide's end), a
/// glide, or a stand that turns.
fn action_motion(actor: &Entity, action: MotionAction) -> SharedMotion {
    match action {
        MotionAction::Cast(cast) => {
            let glide = cast.glide.as_ref().map(|glide| glide.position);
            let heading = cast
                .glide
                .as_ref()
                .map(|glide| glide.heading)
                .filter(|&heading| heading != actor.heading);
            SharedMotion::Cast {
                cast: Box::new(cast),
                glide,
                heading,
            }
        }
        MotionAction::DropSwitch => SharedMotion::DropSwitch,
        MotionAction::Commit(proposal) => glide_of(actor, &proposal),
        // The cast branch never pursues or follows; read as the order's own answer.
        MotionAction::Pursue(..) | MotionAction::Follow(_) => SharedMotion::Order,
    }
}

/// A committed proposal of a gate as data: a glide when it moves the unit, else a stand with
/// the facing it asks for.
fn glide_of(actor: &Entity, proposal: &MotionProposal) -> SharedMotion {
    let heading = (proposal.heading != actor.heading).then_some(proposal.heading);
    if proposal.position == actor.position {
        SharedMotion::Stand { heading }
    } else {
        SharedMotion::Glide {
            to: proposal.position,
            heading,
        }
    }
}
