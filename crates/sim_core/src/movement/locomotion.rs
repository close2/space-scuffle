//! How a unit moves apart from its walk: its glides to rest, its weapon wind-ups, and the approach
//! and start of its casts and mode switches.
//!
//! # Responsibility
//! Owns the per-unit rules the movement phase (`movement::cleanroom::tick`) asks for before and
//! after it decides a walk:
//! - [`MotionEntry`], a unit's validated motion facts, and its effective top speed
//!   ([`SimWorld::effective_move_speed`]);
//! - the glide law: a unit with a finite deceleration loses it each tick until it rests when its
//!   order stops it without an arrival (B-39, Q0067), and a stop to attack glides only inside the
//!   weapon's band (plan `2026-12-03-slowing-and-no-deceleration`); [`braking_speed`] is the same
//!   law for a walk that brakes into its goal;
//! - what a weapon wind-up lets the unit do ([`SimWorld::wind_up_motion`]);
//! - how a caster in range spends the tick ([`CastStart`], plan
//!   `2026-12-07-ability-no-deceleration`, B-283): it halts, casts while it glides, or glides to
//!   rest first, by the ability's `NoDeceleration` and `AllowMovement`.
//!
//! # How it fits
//! The submodule [`shared_gates`] puts these rules in order and gives the movement phase its answer
//! as data ([`shared_gates::SharedMotion`]); [`cast_facing`] turns a caster to its target;
//! [`follow`] owns what a follow order reads outside the walk. Routes, steering and contact belong
//! to `movement::cleanroom`.
//!
//! # Invariants
//! - Every rule reads the tick-start world only, so its answer does not depend on the order units
//!   are asked in.
//! - Fixed-point throughout: positions in world units, speeds in world units per tick.

use super::cleanroom::orders::{weapon_band, WeaponBand};
use super::math::{
    checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, direction, distance,
};
use super::{MotionPolicy, MovementInvariant, MovementMathError};
use crate::catalog::UnitArchetype;
use crate::entity::Entity;
use crate::world::stance_motion::StanceMotion;
use crate::{SimWorld, WeaponPhase};
use sim_map::SimMap;
use sim_types::{AbilitySpec, AllowedMovement, AnimState, EntityId, MoverType, SimScalar, SimVec2};

mod cast_facing;
mod follow;
pub(crate) mod shared_gates;

/// An actor validated for this tick, with the rates it stops and turns at.
#[derive(Clone, Copy)]
pub(crate) struct MotionEntry {
    pub(crate) id: EntityId,
    pub(crate) policy: MotionPolicy,
    /// Speed lost per tick when braking, world units per tick per tick, or `None` when the
    /// archetype stops within one tick (its `deceleration` is at least its `max_speed`).
    pub(crate) deceleration: Option<SimScalar>,
    /// The actor's own motion on the tick before, world units per tick
    /// ([`Entity::own_velocity`] as the movement phase found it, before it rests every unit):
    /// what a glide carries on (plan `2026-12-03-slowing-and-no-deceleration` D-1, D-2).
    pub(crate) own_velocity: SimVec2,
    /// Hull rate in binary angle units per tick (the archetype's `turn_rate`).
    pub(crate) turn_rate: u16,
}

/// How a caster whose targeted cast has come in range spends the tick (plan
/// `2026-12-07-ability-no-deceleration` D-3, 5.0.14 `Flags NoDeceleration` and
/// `Flags AllowMovement` of a `CAbilEffect` ability).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CastStart {
    /// The caster halts and casts now: its deceleration is instant, the ability stops it without
    /// deceleration, or it is at rest by the glide law ([`glide_step`] is zero).
    Halt,
    /// The caster casts now and glides on at its deceleration (`AllowMovement`).
    CastGliding,
    /// The caster glides on at its deceleration and keeps the order; it casts on the first tick
    /// it is at rest.
    WaitForRest,
}

/// `point` moved, if need be, into the terrain-radius domain of `policy`'s body on `map`.
fn clamp_into_domain(policy: MotionPolicy, map: &SimMap, point: SimVec2) -> SimVec2 {
    let r = policy.terrain_radius();
    let clamp = |value: SimScalar, extent: u32| {
        let high = SimScalar::from_num(extent).saturating_sub(r);
        if high < r {
            SimScalar::from_num(extent).saturating_mul(SimScalar::HALF)
        } else {
            value.clamp(r, high)
        }
    };
    SimVec2::new(clamp(point.x, map.width()), clamp(point.y, map.height()))
}

fn arithmetic(id: EntityId, source: MovementMathError) -> MovementInvariant {
    MovementInvariant::Arithmetic {
        entity: id,
        operation: "prepare locomotion",
        source,
    }
}

impl SimWorld {
    /// Whether `id`, given the order to cast `ability` while it stands in range, casts at once
    /// in the command phase: whether it halts for the cast ([`CastStart::Halt`], plan
    /// `2026-12-07-ability-no-deceleration` D-3). A caster that would glide (`CastGliding`,
    /// `WaitForRest`) keeps the order for the movement phase of the same tick, which starts the
    /// cast by the same rule.
    pub(crate) fn casts_at_once(
        &self,
        id: EntityId,
        ability: &AbilitySpec,
    ) -> Result<bool, MovementInvariant> {
        let entry = self.motion_entry(id)?;
        let start = cast_start(entry, ability).map_err(|e| arithmetic(id, e))?;
        Ok(start == CastStart::Halt)
    }

    /// The top speed `actor` (of archetype `arch`, whose stance moves as `stance` with its
    /// owner's research) has this tick, world units per tick: the stance's researched speed
    /// (plan `2026-12-08-zerg-burrow` D-4) × its buffs × the creep factor where it stands (plan
    /// `2026-12-02-creep` D-7), then its statuses' slows. The one source of effective speed
    /// every movement pipeline reads ([`MotionEntry::speed`] and the clean-room snapshot, plan
    /// `2026-12-20-cleanroom-movement` Amendment 17, B-415).
    ///
    /// # Errors
    /// A negative buff multiplier or an unrepresentable product
    /// ([`Entity::speed_multiplier`]).
    pub(crate) fn effective_move_speed(
        &self,
        actor: &Entity,
        arch: &UnitArchetype,
        stance: &StanceMotion,
    ) -> Result<SimScalar, MovementMathError> {
        let creep = self.creep_speed_factor(arch, actor);
        actor
            .speed_multiplier()
            .and_then(|multiplier| {
                stance
                    .max_speed
                    .checked_mul(multiplier)
                    .and_then(|speed| speed.checked_mul(creep))
                    .ok_or(MovementMathError::Unrepresentable)
            })
            .map(|speed| actor.status_modifiers().move_speed(speed))
    }

    pub(crate) fn motion_entry(&self, id: EntityId) -> Result<MotionEntry, MovementInvariant> {
        let actor = self
            .entities
            .get(&id)
            .ok_or(MovementInvariant::InvalidState {
                entity: id,
                reason: "movement actor is absent",
            })?;
        let policy =
            MotionPolicy::resolve(&self.catalog, &self.map, self.stance_research(), actor)?;
        let foundation = self.map.structures().contains_key(&id);
        if foundation && !actor.is_immobile {
            return Err(MovementInvariant::InvalidState {
                entity: id,
                reason: "registered foundation cannot author self-motion without atomic relocation",
            });
        }
        if !policy.contains(&self.map, actor.position) {
            return Err(MovementInvariant::InvalidState {
                entity: id,
                reason: "actor is outside its current terrain-radius movement domain",
            });
        }
        if !actor.is_immobile {
            policy.validate_origin(&self.map, actor)?;
        }
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(id))?;
        let stance = self
            .stance_research()
            .entity_motion(&self.catalog, actor, arch)
            .map_err(|e| arithmetic(id, e))?;
        let deceleration =
            (stance.deceleration < stance.stance_speed).then_some(stance.deceleration);
        Ok(MotionEntry {
            id,
            policy,
            deceleration,
            own_velocity: actor.own_velocity,
            turn_rate: actor.locomotion(arch).turn_rate.raw(),
        })
    }

    /// Whether anchored `actor` stands still this tick: an immobile or channelling unit, but for
    /// a channel into a mode that glides to rest, which coasts as an idle unit does (plan
    /// `2026-12-12-sc2-mechanic-gaps` D-6). A unit merely holding coasts.
    fn stands_anchored(&self, actor: &Entity) -> bool {
        (actor.is_immobile || actor.channeling_remaining_ticks > 0)
            && !self
                .catalog
                .get(actor.unit_type_id)
                .is_ok_and(|arch| crate::world::mode_switch::mode_channel_glides(actor, arch))
    }

    /// The point a unit under its player's attack order walks to instead of pursuing `target`:
    /// where its player last saw the target, once the target is lost to fog and while pursuit
    /// would still chase it (plan `2026-11-24-weapon-validation` Amendment 2, B-195; Q0106 part
    /// 1 (a)). The point is clamped into the unit's domain, as a cast's approach is. The walk is
    /// a move order's: it stops there and the order ends ([`MotionProposal::finish`] pops it).
    /// `None` while the target is seen, never seen under the order, or gone; pursuit decides then.
    /// Acquisition writes the sighting in phase 4 ([`MovementMemory::sight`]), so the answer does
    /// not depend on the order actors move in.
    fn last_seen_goal(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: EntityId,
    ) -> Option<SimVec2> {
        let point = actor.movement.lost_target_point(target)?;
        self.is_entity_available_for_combat(actor.owner, target)
            .then(|| clamp_into_domain(entry.policy, &self.map, point))
    }

    /// How `actor`'s swing lets it move this tick (plan `2026-12-03-slowing-and-no-deceleration`
    /// D-5, B-178; plan `2026-11-23-turret-wind-up` D-6, B-90, B-45): outside a wind-up, or for a
    /// weapon that fires on the move (`Moving`), its order moves it ([`WindUp::Free`]); a
    /// `Slowing` weapon lets it glide on at its deceleration through the wind-up
    /// ([`WindUp::Glide`]); a `Stopped` or `NoDeceleration` weapon, or a swing with no weapon to
    /// resolve (the engine default), holds it ([`WindUp::Hold`]). The mount plays no part.
    ///
    /// The weapon of the swing is the one the combat phase resolves for it (plan
    /// `2026-11-23-turret-wind-up` Amendment 2): against the plane of the swing's bound target; a
    /// sieged unit's siege weapon first. A swing whose target is gone holds nothing (plan
    /// `2026-11-25-wind-up-and-hold-facing` D-2, B-207): in a full tick
    /// [`SimWorld::end_lost_swings`] has already ended it, and any other lost swing, before the
    /// movement phase; only a direct call of the movement phase can still find one. Every
    /// movement pipeline calls this through [`Self::walking_goal`], before pursuit.
    fn wind_up_motion(&self, actor: &Entity) -> Result<WindUp, MovementInvariant> {
        let WeaponPhase::Windup { target_id, .. } = actor.weapon_phase else {
            return Ok(WindUp::Free);
        };
        let Some(target) = self.entities.get(&target_id) else {
            return Ok(WindUp::Free);
        };
        let arch = self
            .catalog
            .get(actor.unit_type_id)
            .map_err(|_| MovementInvariant::MissingArchetype(actor.id))?;
        // The plane the weapon phase's target snapshot gives a target of unknown type.
        let plane = self
            .catalog
            .get(target.unit_type_id)
            .map_or(MoverType::Ground, |arch| target.combat_plane(arch));
        let Some(weapon) = arch.weapon_in_stance(plane, actor.stance_weapons(arch)) else {
            return Ok(WindUp::Hold);
        };
        Ok(match weapon.allowed_movement {
            AllowedMovement::Moving => WindUp::Free,
            AllowedMovement::Slowing if !weapon.stops_without_deceleration => {
                WindUp::Glide(target_id)
            }
            AllowedMovement::Slowing | AllowedMovement::Stopped => WindUp::Hold,
        })
    }

    /// A `Slowing` wind-up's motion (D-5): the unit's order does not walk it; it glides on along
    /// its own motion at its deceleration, cut at its band of the swing's `target` as a stop to
    /// attack is ([`Self::stop_to_attack`]), so the invariant "an engaged attacker is in its
    /// band" holds through the swing. Returns the glide's end this tick, world units; `None` for a
    /// unit that holds: its deceleration is instant, or no weapon of it reaches the target.
    fn glide_through_wind_up(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: EntityId,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        let fault = |e| arithmetic(entry.id, e);
        let step = glide_step(entry).map_err(fault)?;
        if step == SimVec2::ZERO {
            return Ok(None);
        }
        let Some((band, centre)) = self.band_against(actor, target)? else {
            return Ok(None);
        };
        let step = band_cut(actor.position, step, centre, band).map_err(fault)?;
        settle_glide(&self.map, entry, actor, step).map_err(fault)
    }

    /// Settles a unit with no walk this tick, whose order ended without arriving or which holds
    /// (B-39, the owner's answer to Q0067): a unit with a finite deceleration glides on along its
    /// own motion of the tick before ([`MotionEntry::own_velocity`]), losing its deceleration each
    /// tick until it rests; terrain that refuses the glide stops it at once. Any other unit rests
    /// now. A push is not own motion, so a pushed unit at rest does not glide (plan
    /// `2026-12-03-slowing-and-no-deceleration` D-1). Returns the glide's end this tick, world
    /// units; `None` at rest.
    ///
    /// Only a unit still walking glides: the phases that stop a unit outside movement, a task's
    /// arrival or end and a worker entering the structure it gathers in, end its walk animation,
    /// and with it its momentum (as-built note of plan `2026-12-03-slowing-and-no-deceleration`
    /// WP2). A stop to attack inside the band glides by [`Self::stop_to_attack`] instead.
    fn coast(
        &self,
        entry: MotionEntry,
        actor: &Entity,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        if actor.current_anim != AnimState::Walk {
            return Ok(None);
        }
        glide_step(entry)
            .and_then(|step| settle_glide(&self.map, entry, actor, step))
            .map_err(|e| arithmetic(entry.id, e))
    }

    /// The unit's stop inside its band of `target` (plan `2026-12-03-slowing-and-no-deceleration`
    /// D-2, D-3): it halts when its deceleration is instant, its weapon stops without deceleration,
    /// or it has no own motion; otherwise it glides along its own motion at its deceleration (the
    /// B-39 law), the glide cut so that its centre stays within the band and refused by terrain as
    /// [`Self::coast`]'s is. Returns the glide's end this tick, world units; `None` at rest.
    fn stop_to_attack(
        &self,
        entry: MotionEntry,
        actor: &Entity,
        target: EntityId,
    ) -> Result<Option<SimVec2>, MovementInvariant> {
        let fault = |e| arithmetic(entry.id, e);
        let step = glide_step(entry).map_err(fault)?;
        if step == SimVec2::ZERO {
            return Ok(None);
        }
        let Some((band, centre)) = self
            .band_against(actor, target)?
            .filter(|(band, _)| !band.stops_without_deceleration)
        else {
            return Ok(None);
        };
        let step = band_cut(actor.position, step, centre, band).map_err(fault)?;
        settle_glide(&self.map, entry, actor, step).map_err(fault)
    }

    /// The band `actor` attacks `target` from and the target's position, world units; `None` when
    /// the target is gone or no weapon of the actor reaches it.
    fn band_against(
        &self,
        actor: &Entity,
        target: EntityId,
    ) -> Result<Option<(WeaponBand, SimVec2)>, MovementInvariant> {
        let band = weapon_band(self, actor.id, target).map_err(|e| arithmetic(actor.id, e))?;
        Ok(band.zip(self.entities.get(&target).map(|e| e.position)))
    }
}

/// How a unit's swing lets it move this tick ([`SimWorld::wind_up_motion`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindUp {
    /// Not in a wind-up, or a weapon that fires on the move: the order moves the unit.
    Free,
    /// A `Slowing` wind-up against this target: the unit glides at its deceleration.
    Glide(EntityId),
    /// A wind-up that holds the unit where it stands.
    Hold,
}

/// The glide a unit's own motion carries on this tick, world units per tick: along
/// [`MotionEntry::own_velocity`], its length the own speed less the deceleration (B-39, the owner's
/// answer to Q0067). Zero for a unit that stops within one tick, has no own motion, or whose
/// glide is spent.
fn glide_step(entry: MotionEntry) -> Result<SimVec2, MovementMathError> {
    let Some(deceleration) = entry.deceleration else {
        return Ok(SimVec2::ZERO);
    };
    if entry.own_velocity == SimVec2::ZERO {
        return Ok(SimVec2::ZERO);
    }
    let speed = distance(entry.own_velocity, SimVec2::ZERO)?;
    let left = speed.saturating_sub(deceleration);
    if left <= SimScalar::ZERO {
        return Ok(SimVec2::ZERO);
    }
    checked_vec_scale(direction(entry.own_velocity, SimVec2::ZERO)?, left)
}

/// How a caster spends the tick its targeted cast comes in range (plan
/// `2026-12-07-ability-no-deceleration` D-3), in this order: it halts when its deceleration is
/// instant, when `ability` stops it without deceleration (`NoDeceleration`), or when it is at rest
/// by the glide law ([`glide_step`] zero, `combat::at_rest`'s threshold); otherwise it casts
/// gliding when `ability` allows movement (`AllowMovement`), and waits for rest when not. Both
/// flags together therefore behave as `NoDeceleration` alone (the plan's rule 4).
fn cast_start(entry: MotionEntry, ability: &AbilitySpec) -> Result<CastStart, MovementMathError> {
    if entry.deceleration.is_none()
        || ability.stops_without_deceleration
        || glide_step(entry)? == SimVec2::ZERO
    {
        return Ok(CastStart::Halt);
    }
    Ok(if ability.casts_while_moving {
        CastStart::CastGliding
    } else {
        CastStart::WaitForRest
    })
}

/// Where the glide `step` from `actor`'s position ends, world units, when terrain permits its
/// segment; `None`, at rest, for a zero or refused step.
fn settle_glide(
    map: &SimMap,
    entry: MotionEntry,
    actor: &Entity,
    step: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    if step == SimVec2::ZERO {
        return Ok(None);
    }
    let to = checked_vec_add(actor.position, step)?;
    Ok(entry
        .policy
        .permits_segment(map, actor.position, to)
        .then_some(to))
}

/// The longest prefix of the glide `step` from `from` that keeps the centre inside `band`'s centre
/// distances of `centre`, all in world units; `from` lies in the band. The line meets the outer
/// circle once ahead and, when it closes on the centre, may meet the inner circle first; the step
/// ends at the nearer meeting, a fixed-point epsilon short of it, and a step whose end still falls
/// outside the band, by rounding, is cut to zero (plan `2026-12-03-slowing-and-no-deceleration`
/// D-2).
fn band_cut(
    from: SimVec2,
    step: SimVec2,
    centre: SimVec2,
    band: WeaponBand,
) -> Result<SimVec2, MovementMathError> {
    if step == SimVec2::ZERO {
        return Ok(SimVec2::ZERO);
    }
    let length = distance(step, SimVec2::ZERO)?;
    let along = direction(step, SimVec2::ZERO)?;
    let offset = checked_vec_sub(from, centre)?;
    let b = checked_dot(offset, along)?;
    let c = checked_dot(offset, offset)?;
    let square = |s: SimScalar| s.checked_mul(s).ok_or(MovementMathError::Unrepresentable);
    let root = |s: SimScalar| {
        s.max(SimScalar::ZERO)
            .sqrt()
            .map_err(|_| MovementMathError::Unrepresentable)
    };
    // |o + s·u|² = c + 2·s·b + s²: the outer edge ahead at s = −b + √(b² − c + reach²).
    let ahead = square(b)?.saturating_sub(c);
    let mut limit = root(ahead.saturating_add(square(band.reach)?))?.saturating_sub(b);
    if band.nearest > SimScalar::ZERO && b < SimScalar::ZERO {
        let disc = ahead.saturating_add(square(band.nearest)?);
        if disc >= SimScalar::ZERO {
            limit = limit.min(
                SimScalar::ZERO
                    .saturating_sub(b)
                    .saturating_sub(root(disc)?),
            );
        }
    }
    let cut = if limit >= length {
        length
    } else {
        limit
            .saturating_sub(SimScalar::EPSILON)
            .max(SimScalar::ZERO)
    };
    let kept = checked_vec_scale(along, cut)?;
    let end = distance(checked_vec_add(from, kept)?, centre)?;
    Ok(if end > band.reach || end < band.nearest {
        SimVec2::ZERO
    } else {
        kept
    })
}

/// The highest speed from which a unit losing `deceleration` per tick still stops within
/// `remaining` world units: the root `v` of `v² ÷ (2 d) + v ÷ 2 = remaining`, the distance a
/// tick-by-tick braking run from `v` covers. It is at least `remaining` once `remaining` is at
/// most `deceleration`, so the unit always snaps onto its goal (the fixed-point root rounds
/// down, so this floor is applied explicitly).
pub(crate) fn braking_speed(
    remaining: SimScalar,
    deceleration: SimScalar,
) -> Result<SimScalar, MovementMathError> {
    let half = deceleration
        .checked_div(SimScalar::from_i32(2))
        .ok_or(MovementMathError::Unrepresentable)?;
    let root = deceleration
        .checked_mul(remaining)
        .and_then(|product| product.checked_mul(SimScalar::from_i32(2)))
        .and_then(|twice| twice.checked_add(half.checked_mul(half)?))
        .ok_or(MovementMathError::Unrepresentable)?
        .sqrt()
        .map_err(|_| MovementMathError::Unrepresentable)?;
    Ok(root.saturating_sub(half).max(remaining.min(deceleration)))
}

#[cfg(test)]
mod tests {
    use super::{band_cut, weapon_band, WeaponBand};
    use sim_types::{SimScalar, SimVec2};

    fn v(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// A ranged weapon's band between the centre distances `nearest` and `reach`, world units.
    fn band(nearest: f64, reach: f64) -> WeaponBand {
        WeaponBand {
            range: SimScalar::from_num(reach),
            reach: SimScalar::from_num(reach),
            nearest: SimScalar::from_num(nearest),
            melee: false,
            stops_without_deceleration: false,
        }
    }

    /// Plan `2026-12-03-slowing-and-no-deceleration` D-2: a glide inside the band is kept whole.
    #[test]
    fn a_glide_inside_the_band_is_kept() -> Result<(), super::MovementMathError> {
        let kept = band_cut(v(7.5, 0.0), v(0.1, 0.0), v(10.0, 0.0), band(0.0, 3.0))?;
        assert_eq!(kept, v(0.1, 0.0));
        Ok(())
    }

    /// D-2: a glide leaving the outer edge stops just inside it.
    #[test]
    fn a_glide_out_of_the_band_stops_on_its_outer_edge() -> Result<(), super::MovementMathError> {
        let centre = v(10.0, 0.0);
        let kept = band_cut(v(7.05, 0.0), v(-0.2, 0.0), centre, band(0.0, 3.0))?;
        let end = SimVec2::new(SimScalar::from_num(7.05) + kept.x, kept.y);
        let separation = end.distance(centre);
        assert!(separation <= SimScalar::from_num(3.0), "{separation}");
        assert!(kept.x < SimScalar::from_num(-0.0499), "{kept:?}");
        Ok(())
    }

    /// D-2: a tangential glide is cut where it meets the outer circle.
    #[test]
    fn a_tangential_glide_is_cut_on_the_circle() -> Result<(), super::MovementMathError> {
        let kept = band_cut(v(2.9, 0.0), v(0.0, 1.0), v(0.0, 0.0), band(0.0, 3.0))?;
        // √(3² − 2.9²) ≈ 0.7681.
        let y = f64::from(kept.y.to_f32());
        assert!((y - 0.7681).abs() < 1e-3, "{kept:?}");
        Ok(())
    }

    /// D-2: a glide closing on the centre stops on the inner edge of a band with a minimum.
    #[test]
    fn a_glide_stops_on_the_inner_edge() -> Result<(), super::MovementMathError> {
        let kept = band_cut(v(2.2, 0.0), v(-0.5, 0.0), v(0.0, 0.0), band(2.0, 6.0))?;
        let x = f64::from(kept.x.to_f32());
        assert!((x + 0.2).abs() < 1e-3, "{kept:?}");
        Ok(())
    }

    /// A zero glide stays zero.
    #[test]
    fn no_glide_is_no_step() -> Result<(), super::MovementMathError> {
        assert_eq!(
            band_cut(v(1.0, 0.0), SimVec2::ZERO, v(0.0, 0.0), band(0.0, 3.0))?,
            SimVec2::ZERO
        );
        Ok(())
    }

    /// Review F-2 (plan `2026-11-18-inner-radius` T5): a cast approach's goal outside the map is
    /// moved into the body's terrain-radius domain, so a body of radius 0.5 and terrain radius
    /// 0.3125 is clamped to 0.3125 from each edge, not 0.5.
    #[test]
    fn a_cast_goal_is_clamped_into_the_terrain_radius_domain(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{clamp_into_domain, MotionPolicy};
        use crate::movement::MovementLayer;
        let map = sim_map::GameMap::new(
            20,
            16,
            sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
        )?;
        let policy = MotionPolicy {
            layer: MovementLayer::Ground,
            radius: SimScalar::from_num(0.5),
            terrain: SimScalar::from_num(0.3125),
            class: sim_types::CollisionClass::GROUND,
            route_class: sim_map::TerrainClass::GROUND,
            step_class: sim_map::TerrainClass::GROUND,
            jumps: false,
            creep_reach: None,
        };
        assert_eq!(
            clamp_into_domain(policy, &map, v(-3.0, 0.1)),
            v(0.3125, 0.3125)
        );
        assert_eq!(
            clamp_into_domain(policy, &map, v(25.0, 30.0)),
            v(20.0 - 0.3125, 16.0 - 0.3125)
        );
        assert_eq!(clamp_into_domain(policy, &map, v(0.4, 9.0)), v(0.4, 9.0));
        Ok(())
    }

    /// D-H18: the weapon band chooses the attacker's weapon against
    /// the target's combat plane, so an attacker armed only against the air has no band against
    /// a ground target (its attack would end) and its air weapon's band once a status lifts the
    /// target into the air plane (control-spells P-11).
    #[test]
    fn the_weapon_band_reads_a_lifted_targets_combat_plane(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::{air_only_and_ground_kinds, lift_into_air};
        use sim_map::{CliffLevel, GameMap, MapCell};
        let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::test_support::world(map, 0xD_4818);
        let (air_only, ground) = air_only_and_ground_kinds(&world);
        let target = world.spawn_unit(ground, sim_types::PlayerId(1), SimVec2::from_i32(24, 24))?;
        let attacker =
            world.spawn_unit(air_only, sim_types::PlayerId(0), SimVec2::from_i32(18, 24))?;
        assert!(
            weapon_band(&world, attacker, target)?.is_none(),
            "premise: no weapon against the ground"
        );
        lift_into_air(&mut world, target);
        let lifted =
            weapon_band(&world, attacker, target)?.ok_or("a band against the lifted target")?;
        let arch = world.catalog.get(air_only)?;
        let reach = arch.air_weapon.as_ref().ok_or("an air weapon")?.max_range;
        assert!(
            lifted.reach >= reach,
            "the band is the air weapon's reach plus both radii"
        );
        Ok(())
    }

    /// The upgrades of `world`'s catalog that change a weapon range of the archetype `slug`
    /// (an archetype-wide `weapon_range_delta`, or a `ModifyWeapon` range or scan delta).
    fn range_upgrades_of(world: &crate::SimWorld, slug: &str) -> Vec<String> {
        use sim_types::UpgradeEffect;
        world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| match effect {
                    UpgradeEffect::ModifyUnitStat {
                        target_slug,
                        weapon_range_delta,
                        ..
                    } => target_slug == slug && *weapon_range_delta != SimScalar::ZERO,
                    UpgradeEffect::ModifyWeapon { target_slug, .. } => target_slug == slug,
                    _ => false,
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect()
    }

    /// Plan `2026-12-10-weapon-and-ability-range-upgrades` P-9 (D-3): for every shipped mobile
    /// archetype, in each of its stances, against a ground and an air target, in every research
    /// state of its range upgrades, acquisition (`entity_weapon_range`), the weapon step
    /// (`resolved_weapon`) and the movement phase's weapon band (`weapon_band`, whose centre
    /// distances add both radii) read the same range.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "test: one table over archetypes, stances, research states and planes"
    )]
    fn p9_acquisition_the_weapon_step_and_the_band_read_one_range(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::catalog::UnitArchetype;
        use crate::weapon_timing::AttackRate;
        use sim_map::{CliffLevel, GameMap, MapCell};
        use sim_types::{MoverType, PlayerId, ShapeKind};
        let fresh = || -> Result<crate::SimWorld, Box<dyn std::error::Error>> {
            let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
            Ok(crate::test_support::world(map, 0x0050_0009))
        };
        let probe = fresh()?;
        let mobile = |plane: MoverType| {
            probe
                .catalog
                .archetypes()
                .find(|arch| {
                    !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                        && arch.default_locomotion.mover_type == plane
                        && arch.default_locomotion.max_speed > SimScalar::ZERO
                })
                .map(|arch| arch.unit_type_id)
                .ok_or("a mobile target of each plane")
        };
        let targets = [mobile(MoverType::Ground)?, mobile(MoverType::Air)?];
        let attackers: Vec<UnitArchetype> = probe
            .catalog
            .archetypes()
            .filter(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
            .cloned()
            .collect();
        let mut compared = 0_usize;
        for arch in &attackers {
            let upgrades = range_upgrades_of(&probe, &arch.slug);
            let stances =
                std::iter::once(None).chain(arch.modes.iter().map(|mode| Some(mode.clone())));
            for stance in stances {
                for researched in 0..(1_u32 << upgrades.len()) {
                    let mut world = fresh()?;
                    for (bit, slug) in upgrades.iter().enumerate() {
                        if researched & (1 << bit) != 0 {
                            world.research_upgrade(PlayerId(0), slug)?;
                        }
                    }
                    let Ok(attacker) =
                        world.spawn_unit(arch.unit_type_id, PlayerId(0), SimVec2::from_i32(20, 32))
                    else {
                        continue;
                    };
                    if let Some(mode) = &stance {
                        let entity = world.entities.get_mut(&attacker).ok_or("spawned")?;
                        entity.active_mode = Some(mode.mode_name.clone());
                        entity.siege_weapon =
                            mode.ground_weapon_override.clone().flatten().map(Box::new);
                        entity.is_sieged = entity.siege_weapon.is_some();
                    }
                    let mut spawned = Vec::new();
                    for (row, kind) in (0..).zip(targets) {
                        let at = SimVec2::from_i32(26, 28 + 8 * row);
                        spawned.push(world.spawn_unit(kind, PlayerId(1), at)?);
                    }
                    for target in spawned {
                        let actor = &world.entities[&attacker];
                        let enemy = &world.entities[&target];
                        let enemy_arch = world.catalog.get(enemy.unit_type_id)?;
                        let plane = enemy.combat_plane(enemy_arch);
                        let Some(weapon) = arch.weapon_in_stance(plane, actor.stance_weapons(arch))
                        else {
                            continue;
                        };
                        let acquisition = world.entity_weapon_range(actor, weapon, &arch.slug);
                        let step = crate::SimWorld::resolved_weapon(
                            world.weapon_research(),
                            actor,
                            arch,
                            plane,
                            AttackRate::ONE,
                        )
                        .ok_or("the step resolves the weapon acquisition reads")?
                        .max_range;
                        let band = weapon_band(&world, attacker, target)?
                            .ok_or("a band against a target the weapon reaches")?;
                        let radii = arch.collision_radius + enemy_arch.collision_radius;
                        let context = (
                            &arch.slug,
                            stance.as_ref().map(|m| &m.mode_name),
                            researched,
                        );
                        assert_eq!(acquisition, step, "{context:?}");
                        // The scan column (Amendment 1, A1.2): the scan acquisition reads is the
                        // one rule's, never below the stance's own.
                        let (_, scan) = world.acquisition_reach(actor, arch, weapon);
                        assert_eq!(scan, world.effective_scan_range(actor, arch, weapon));
                        assert!(scan >= actor.scan_range(arch), "{context:?}");
                        assert_eq!(band.range, acquisition, "{context:?}");
                        assert_eq!(band.reach - radii, acquisition, "{context:?}");
                        compared += 1;
                    }
                }
            }
        }
        assert!(
            compared > attackers.len(),
            "every armed archetype is compared"
        );
        Ok(())
    }
}
