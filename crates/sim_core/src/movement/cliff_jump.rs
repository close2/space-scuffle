//! Cliff jumps: when a jumper leaves the ground, how it flies, and how it lands (plan
//! `2026-12-10-cliff-walkers-and-jumpers` D-5, D-6; Amendment 1 C-1, C-3, C-4).
//!
//! # Responsibility
//! Owns [`CliffJump`], the hashed state of a jump in progress on [`Entity::cliff_jump`], the
//! rule that starts one ([`SimWorld::try_begin_cliff_jump`], D-5) and the per-tick advance of
//! every jump ([`SimWorld::advance_cliff_jumps`], D-6). A jumper is a ground body whose
//! [`MotionPolicy::jumps`] is set (5.0.14 `PathMode Jumper` with `CBehaviorJump ReaperJump`): it
//! routes in its route class, in which a cliff it can jump is a seam, but steps as ground, so its
//! walk stops at the cliff; this module carries it across.
//!
//! # How it fits
//! The movement phase validates its actors, then advances every jump in entity order
//! ([`SimWorld::advance_cliff_jumps`]) before any actor walks, and asks each jumper that is not
//! in a jump whether its route leg begins one ([`SimWorld::try_begin_cliff_jump`]) before its
//! step. While a jump is airborne ([`CliffJump::is_airborne`]: pre-launch, flight and post-land)
//! the unit takes no part in movement or contact ([`Entity::takes_part_in_movement`]), is no
//! steering obstacle ([`Entity::passes_through_units`]), and is action-locked
//! ([`Entity::is_action_locked`]): it neither acquires, fires nor casts (U-31), and orders given
//! meanwhile wait for the landing (U-30). It stays targetable and damageable at its position.
//! Its move-out runs ordinary locomotion and only forbids a new jump (V-4). An effect that
//! cancels the unit's orders or displaces it ends the jump at once (C-4,
//! [`Entity::end_cliff_jump`]); a transport refuses to load it until it lands.
//!
//! # Invariants
//! - Fixed-point only: the jump's points and its per-tick advance are `SimVec2`/`SimScalar`.
//! - A flight lasts `ceil(|land − launch| / flight_speed)` ticks, at least one, and its last tick
//!   sets the position to `land` exactly.
//! - Jumps advance in entity-id order and read only their own unit and the catalog, so the
//!   movement order's rotation does not change them.

use super::math::{checked_vec_add, checked_vec_scale, direction, distance, MovementMathError};
use super::ring::angle_from;
use super::{geometry, MotionPolicy, MovementInvariant};
use crate::entity::Entity;
use crate::SimWorld;
use sim_map::{SimMap, TerrainClass, CORNER_SAFETY_MARGIN};
use sim_types::{CliffJumpSpec, SimScalar, SimVec2, UnitOrder};

/// Bisection steps that locate the first wall along a leg within the initiate range: each halves
/// the bracket, so 24 steps resolve a 1.5-unit range to under 1e-7 world units.
const WALL_SEARCH_STEPS: u32 = 24;

/// How far past the located wall the far cell is read, world units (1/64): beyond the bisection's
/// resolution, well inside one cell.
const FAR_SIDE_PROBE: SimScalar = SimScalar::from_raw(1 << 26);

/// The phase of a cliff jump (plan D-6; 5.0.14 `CBehaviorJump` durations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliffJumpPhase {
    /// The unit holds still before it leaves the ground (`DurationPreLaunch`).
    PreLaunch,
    /// The unit flies from launch to landing at the jump's flight speed.
    Flight,
    /// The unit holds still after it lands (`DurationPostLand`).
    PostLand,
    /// The unit walks as usual but may not begin another jump (`DurationMoveOut`).
    MoveOut,
}

impl CliffJumpPhase {
    /// The phase's tag in the checksum encoding (schema 89): 0 to 3 in declaration order.
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::PreLaunch => 0,
            Self::Flight => 1,
            Self::PostLand => 2,
            Self::MoveOut => 3,
        }
    }
}

/// A cliff jump in progress (plan `2026-12-10-cliff-walkers-and-jumpers` D-6). Hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CliffJump {
    /// The phase the jump is in.
    pub phase: CliffJumpPhase,
    /// Ticks left in [`Self::phase`], counting the tick about to be stepped; at least 1.
    pub ticks_left: u32,
    /// Where the unit left the ground, world units.
    pub launch: SimVec2,
    /// Where the unit lands, world units.
    pub land: SimVec2,
}

impl CliffJump {
    /// Whether the unit is off its feet: pre-launch, flight or post-land. An airborne jumper
    /// takes no part in movement or contact and is action-locked (D-6).
    #[must_use]
    pub const fn is_airborne(&self) -> bool {
        !matches!(self.phase, CliffJumpPhase::MoveOut)
    }

    /// The ticks the flight from `launch` to `land` takes at `speed` world units per tick:
    /// `ceil(distance / speed)`, at least 1 (D-6).
    ///
    /// # Errors
    /// A non-positive speed or an unrepresentable distance.
    pub fn flight_ticks(
        launch: SimVec2,
        land: SimVec2,
        speed: SimScalar,
    ) -> Result<u32, MovementMathError> {
        if speed <= SimScalar::ZERO {
            return Err(MovementMathError::NegativeSpeed);
        }
        let span = i128::from(distance(launch, land)?.raw());
        let speed = i128::from(speed.raw());
        let ticks = (span + speed - 1) / speed;
        u32::try_from(ticks.max(1)).map_err(|_| MovementMathError::Unrepresentable)
    }
}

/// The jump a jumper at `from` would begin along its leg to `toward` this tick, as its landing
/// point, world units (D-5 with Amendment 1 C-1); `None` when it does not jump.
///
/// In order: the first wall the ground step meets along the leg is located by bisection within
/// the larger initiate range; it must be a flat cliff whose two sides differ by 1 to the
/// route class's step, joined in the route class; the unit must stand within the initiate range
/// of its direction (up or down); the landing point lies on the leg at the wall's distance plus
/// the larger of the direction's land adjustment and the terrain radius with the corner margin,
/// clipped to the leg's end; it must lie on the far level, in the body's map domain, joined to
/// the launch in the route class, with the ground footprint of the body clear of terrain,
/// structures and resource nodes (units do not refuse it, U-32), and within `max_span`.
///
/// # Errors
/// An unrepresentable vector operation.
pub(crate) fn plan_jump(
    map: &SimMap,
    policy: MotionPolicy,
    spec: &CliffJumpSpec,
    from: SimVec2,
    toward: SimVec2,
) -> Result<Option<SimVec2>, MovementMathError> {
    if toward == from {
        return Ok(None);
    }
    let leg = distance(toward, from)?;
    let dir = direction(toward, from)?;
    let at = |t: SimScalar| -> Result<SimVec2, MovementMathError> {
        checked_vec_add(from, checked_vec_scale(dir, t)?)
    };
    let ground = |end: SimVec2| {
        map.ground_segment_is_connected_in(TerrainClass::GROUND, from, end, |_, _| true)
    };
    let reach = leg.min(spec.initiate_range_up.max(spec.initiate_range_down));
    if !ground(from) || ground(at(reach)?) {
        return Ok(None);
    }
    // `ground` holds at `lo` and fails at `hi`.
    let (mut lo, mut hi) = (SimScalar::ZERO, reach);
    for _ in 0..WALL_SEARCH_STEPS {
        let mid = SimScalar::from_raw(lo.raw() + (hi.raw() - lo.raw()) / 2);
        if ground(at(mid)?) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let level_at = |point: SimVec2| {
        map.world_to_cell(point)
            .ok()
            .and_then(|(x, y)| map.cell(x, y).ok())
            .map(|cell| cell.cliff_level.0)
    };
    let (Some(near), Some(far)) = (
        level_at(at(lo)?),
        level_at(at(hi.saturating_add(FAR_SIDE_PROBE).min(leg))?),
    ) else {
        return Ok(None);
    };
    let up = far > near;
    let rise = far.abs_diff(near);
    if rise == 0 || rise > policy.route_class.max_cliff_step || hi > spec.initiate_range(up) {
        return Ok(None);
    }
    let beyond = spec
        .land_adjustment(up)
        .max(policy.terrain_radius().saturating_add(CORNER_SAFETY_MARGIN));
    let land = at(hi.saturating_add(beyond).min(leg))?;
    let lands = level_at(land) == Some(far)
        && policy.contains(map, land)
        && map.ground_segment_is_connected_in(policy.route_class, from, land, |_, _| true)
        && geometry::ground_footprint_connected(
            map,
            TerrainClass::GROUND,
            land,
            land,
            policy.terrain_radius(),
            None,
        )
        && distance(land, from)? <= spec.max_span;
    Ok(lands.then_some(land))
}

/// How far from a cliff seam's edge the canonical crossing starts beyond the terrain radius,
/// world units (1/64): a body the ground step stops at the face touches it, within the clamp's
/// tolerance.
const SEAM_STANDOFF: SimScalar = SimScalar::from_raw(1 << 26);

/// Whether the cliff seam `seam` (map cells) lands both ways for a jumper of motion policy
/// `policy` and jump spec `spec` (plan `2026-12-20-cleanroom-movement` Amendment 22 (c),
/// B-426): from the seam's midpoint, a body standing on either side on the edge's normal, its
/// centre one terrain radius plus [`SEAM_STANDOFF`] from the edge, jumping straight across
/// along the normal, is given a landing by [`plan_jump`], the rule the jump itself uses. The
/// clean-room jumper's route layer walls a seam that fails either way, so its route never aims
/// across a cliff it could not land beyond.
///
/// # Errors
/// An unrepresentable vector operation.
pub(crate) fn seam_lands_both_ways(
    map: &SimMap,
    policy: MotionPolicy,
    spec: &CliffJumpSpec,
    seam: sim_map::fields::CliffSeam,
) -> Result<bool, MovementMathError> {
    let (x, y) = (
        SimScalar::from_num(seam.cell.0),
        SimScalar::from_num(seam.cell.1),
    );
    let half = SimScalar::HALF;
    let (mid, normal) = if seam.neighbour.0 > seam.cell.0 {
        (SimVec2::new(x + SimScalar::ONE, y + half), SimVec2::X_AXIS)
    } else {
        (SimVec2::new(x + half, y + SimScalar::ONE), SimVec2::Y_AXIS)
    };
    let back = policy.terrain_radius().saturating_add(SEAM_STANDOFF);
    for side in [normal, -normal] {
        let from = checked_vec_add(mid, checked_vec_scale(side, -back)?)?;
        let toward = checked_vec_add(from, checked_vec_scale(side, spec.max_span)?)?;
        if plan_jump(map, policy, spec, from, toward)?.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Advances `jump` of `entity` by one tick with `spec` (D-6): holds still in the pauses, flies
/// `flight_speed` toward the landing point (the last flight tick lands exactly), counts the
/// move-out down; then moves to the next phase when the current one ends. Returns the jump to
/// keep, `None` once the move-out ends.
///
/// # Errors
/// An unrepresentable step; the caller reports it and ends the jump where the unit stands.
fn step_jump(
    entity: &mut Entity,
    mut jump: CliffJump,
    spec: &CliffJumpSpec,
) -> Result<Option<CliffJump>, MovementMathError> {
    match jump.phase {
        CliffJumpPhase::PreLaunch | CliffJumpPhase::PostLand => {
            entity.velocity = SimVec2::ZERO;
            entity.own_velocity = SimVec2::ZERO;
        }
        CliffJumpPhase::Flight => {
            let from = entity.position;
            let to = if jump.ticks_left <= 1 {
                jump.land
            } else {
                let left = distance(jump.land, from)?;
                checked_vec_add(
                    from,
                    checked_vec_scale(direction(jump.land, from)?, spec.flight_speed.min(left))?,
                )?
            };
            let moved = super::math::checked_vec_sub(to, from)?;
            entity.position = to;
            entity.velocity = moved;
            entity.own_velocity = moved;
            entity.heading = angle_from(jump.launch, jump.land);
        }
        CliffJumpPhase::MoveOut => {}
    }
    jump.ticks_left = jump.ticks_left.saturating_sub(1);
    if jump.ticks_left > 0 {
        return Ok(Some(jump));
    }
    // Validation keeps the pauses at one tick or more and a flight lasts at least one, so only
    // the move-out may be authored at zero ticks; it is then skipped.
    let next = match jump.phase {
        CliffJumpPhase::PreLaunch => (
            CliffJumpPhase::Flight,
            CliffJump::flight_ticks(jump.launch, jump.land, spec.flight_speed)?,
        ),
        CliffJumpPhase::Flight => (CliffJumpPhase::PostLand, spec.post_land_ticks.max(1)),
        CliffJumpPhase::PostLand => (CliffJumpPhase::MoveOut, spec.move_out_ticks),
        CliffJumpPhase::MoveOut => return Ok(None),
    };
    Ok((next.1 > 0).then_some(CliffJump {
        phase: next.0,
        ticks_left: next.1,
        ..jump
    }))
}

/// The point the leg of `actor`'s walk heads for this tick, world units: its route's next
/// waypoint, else its front order's point or the position of the unit it attacks or follows
/// (looked up by `position_of`). `None` for a unit that holds position, is idle or has no such
/// order.
fn leg_end(
    actor: &Entity,
    position_of: impl Fn(sim_types::EntityId) -> Option<SimVec2>,
) -> Option<SimVec2> {
    if actor.is_holding_position || actor.is_idle() {
        return None;
    }
    if let Some(&next) = actor.current_funnel_waypoints.first() {
        return Some(next);
    }
    match *actor.order_queue.front()? {
        UnitOrder::Move { target } | UnitOrder::AttackMove { target } => Some(target),
        UnitOrder::AttackTarget { target, .. } | UnitOrder::Follow { target, .. } => {
            position_of(target)
        }
        _ => None,
    }
}

impl SimWorld {
    /// Advances every cliff jump by one tick, in entity-id order (D-6). Runs in the movement
    /// phase after its actors are validated and before any of them walks. A fault ends the
    /// jump where the unit stands and is reported.
    pub(crate) fn advance_cliff_jumps(&mut self) {
        let catalog = &self.catalog;
        let mut faults = std::mem::take(&mut self.movement.jump_faults);
        faults.clear();
        for entity in self.entities.values_mut() {
            let Some(jump) = entity.cliff_jump else {
                continue;
            };
            // A unit that died in its jump stays where it died (D-6).
            if !entity.is_alive() {
                continue;
            }
            let spec = catalog
                .get(entity.unit_type_id)
                .ok()
                .and_then(|arch| arch.capabilities.cliff_traversal)
                .and_then(|traversal| traversal.jump);
            let Some(spec) = spec else {
                entity.cliff_jump = None;
                faults.push(MovementInvariant::InvalidState {
                    entity: entity.id,
                    reason: "cliff jump on a unit whose archetype has no jump",
                });
                continue;
            };
            match step_jump(entity, jump, &spec) {
                Ok(next) => entity.cliff_jump = next,
                Err(source) => {
                    entity.cliff_jump = None;
                    faults.push(MovementInvariant::Arithmetic {
                        entity: entity.id,
                        operation: "cliff jump",
                        source,
                    });
                }
            }
        }
        for fault in faults.drain(..) {
            self.report_movement_invariant(fault);
        }
        self.movement.jump_faults = faults;
    }

    /// Begins a cliff jump of the actor of `entry` when its walk's leg reaches a cliff it may
    /// jump this tick (D-5), and steps the jump's first tick. Returns whether it did, in which
    /// case the actor does not walk this tick.
    ///
    /// Only a jumper ([`MotionPolicy::jumps`]) not already in a jump (its move-out included),
    /// following a leg ([`leg_end`]), and neither swinging its weapon nor standing in range of
    /// the unit it attacks, may begin one. The leg's end is handed to
    /// [`Self::try_begin_cliff_jump_toward`], which holds every other rule.
    ///
    /// # Errors
    /// An unrepresentable step of the search or the first tick.
    pub(crate) fn try_begin_cliff_jump(
        &mut self,
        entry: super::locomotion::MotionEntry,
    ) -> Result<bool, MovementInvariant> {
        if !entry.policy.jumps {
            return Ok(false);
        }
        let Some(actor) = self.entities.get(&entry.id) else {
            return Ok(false);
        };
        if self.in_range_of_live_target(entry, actor) {
            return Ok(false);
        }
        let Some(toward) = leg_end(actor, |id| self.entities.get(&id).map(|e| e.position)) else {
            return Ok(false);
        };
        self.try_begin_cliff_jump_toward(entry.id, entry.policy, toward)
    }

    /// Begins a cliff jump of `id` (its motion policy `policy`) toward `toward` (world units)
    /// when the segment there reaches a cliff it may jump this tick ([`plan_jump`], D-5), and
    /// steps the jump's first tick. Returns whether it did.
    ///
    /// Only a jumper ([`MotionPolicy::jumps`]) whose archetype carries a jump spec, not already in
    /// a jump (its move-out included), not action-locked and not swinging its weapon may begin
    /// one. The caller decides that the unit walks a leg and is not standing in range of its
    /// target: [`Self::try_begin_cliff_jump`] for the funnel pipelines, the clean-room tick from
    /// its route's look-ahead point for a travelling or pursuing jumper (plan
    /// `2026-12-20-cleanroom-movement` Amendment 18, A18-5).
    ///
    /// # Errors
    /// An unrepresentable step of the search or the first tick.
    pub(crate) fn try_begin_cliff_jump_toward(
        &mut self,
        id: sim_types::EntityId,
        policy: MotionPolicy,
        toward: SimVec2,
    ) -> Result<bool, MovementInvariant> {
        if !policy.jumps {
            return Ok(false);
        }
        let Some(actor) = self.entities.get(&id) else {
            return Ok(false);
        };
        let Some(spec) = self
            .catalog
            .get(actor.unit_type_id)
            .ok()
            .and_then(|arch| arch.capabilities.cliff_traversal)
            .and_then(|traversal| traversal.jump)
        else {
            return Ok(false);
        };
        if actor.cliff_jump.is_some()
            || actor.is_action_locked()
            || !matches!(
                actor.weapon_phase,
                crate::entity::WeaponPhase::Ready | crate::entity::WeaponPhase::Cooldown
            )
        {
            return Ok(false);
        }
        let fault = |source| MovementInvariant::Arithmetic {
            entity: id,
            operation: "cliff jump search",
            source,
        };
        let from = actor.position;
        let Some(land) = plan_jump(&self.map, policy, &spec, from, toward).map_err(fault)? else {
            return Ok(false);
        };
        let jump = CliffJump {
            phase: CliffJumpPhase::PreLaunch,
            ticks_left: spec.pre_launch_ticks.max(1),
            launch: from,
            land,
        };
        let Some(actor) = self.entities.get_mut(&id) else {
            return Ok(false);
        };
        actor.cliff_jump = Some(jump);
        let next = step_jump(actor, jump, &spec).map_err(fault)?;
        actor.cliff_jump = next;
        Ok(true)
    }

    /// Whether `id`'s live cliff jump in pre-launch, flight or post-land reserves its landing
    /// point against a structure whose footprint `meets` the disc of the jumper's terrain radius
    /// there (Amendment 1 C-3: 5.0.14's landing placeholder collides with structures only).
    /// Returns the jumper that refuses the placement, if any.
    pub(crate) fn landing_reserved_against(
        &self,
        meets: impl Fn(SimVec2, SimScalar) -> bool,
    ) -> Option<sim_types::EntityId> {
        self.entities.values().find_map(|entity| {
            let jump = entity.cliff_jump.filter(CliffJump::is_airborne)?;
            if !entity.is_alive() {
                return None;
            }
            let arch = self.catalog.get(entity.unit_type_id).ok()?;
            let radius = entity.locomotion(arch).terrain_radius;
            meets(jump.land, radius).then_some(entity.id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::CliffJumpPhase as P;
    use super::*;
    use crate::production::construction::BuildRejection;
    use crate::production::construction::Knowledge;
    use sim_map::{CliffLevel, GameMap, MapCell, PlacementFailureReason};
    use sim_types::{PlayerId, ShapeKind, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn at(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// A 24 × 24 map: level 0 below row 12, `high` from it.
    fn cliff(high: u8) -> Result<GameMap, Box<dyn std::error::Error>> {
        let mut map = GameMap::new(24, 24, MapCell::default_ground(CliffLevel(0)))?;
        for y in 12..24 {
            for x in 0..24 {
                map.cell_mut(x, y)?.cliff_level = CliffLevel(high);
            }
        }
        Ok(map)
    }

    /// The shipped jumper's row, found by its data.
    fn jumper(world: &SimWorld) -> Result<(UnitTypeId, CliffJumpSpec), Box<dyn std::error::Error>> {
        world
            .catalog
            .archetypes()
            .find_map(|a| Some((a.unit_type_id, a.capabilities.cliff_traversal?.jump?)))
            .ok_or_else(|| "a shipped jumper".into())
    }

    fn policy_of(
        world: &SimWorld,
        id: sim_types::EntityId,
    ) -> Result<MotionPolicy, Box<dyn std::error::Error>> {
        Ok(MotionPolicy::resolve(
            &world.catalog,
            &world.map,
            world.stance_research(),
            &world.entities[&id],
        )?)
    }

    /// D-6: `ceil(distance / speed)`, at least one tick; a non-positive speed is an error.
    #[test]
    fn a_flight_lasts_the_ceiling_of_its_length_over_its_speed() -> TestResult {
        let speed = SimScalar::from_num(0.5);
        assert_eq!(
            CliffJump::flight_ticks(at(0.0, 0.0), at(0.0, 2.0), speed)?,
            4
        );
        assert_eq!(
            CliffJump::flight_ticks(at(0.0, 0.0), at(0.0, 2.1), speed)?,
            5
        );
        assert_eq!(
            CliffJump::flight_ticks(at(0.0, 0.0), at(0.0, 0.0), speed)?,
            1
        );
        assert_eq!(
            CliffJump::flight_ticks(at(0.0, 0.0), at(0.0, 1.0), SimScalar::ZERO),
            Err(MovementMathError::NegativeSpeed)
        );
        Ok(())
    }

    /// D-6: the phases follow each other with their authored ticks, the flight lands exactly on
    /// its last tick, holds stop the unit, and a move-out of zero ticks is skipped.
    #[test]
    fn a_jump_steps_through_its_phases() -> TestResult {
        let mut world = crate::test_support::world(cliff(1)?, 1);
        let (kind, mut spec) = jumper(&world)?;
        spec.flight_speed = SimScalar::from_num(0.4);
        spec.move_out_ticks = 2;
        let id = world.spawn_unit(kind, PlayerId(0), at(5.5, 10.5))?;
        let entity = world.entities.get_mut(&id).ok_or("spawned")?;
        let mut jump = Some(CliffJump {
            phase: CliffJumpPhase::PreLaunch,
            ticks_left: 1,
            launch: at(5.5, 10.5),
            land: at(5.5, 11.5),
        });
        let mut phases = Vec::new();
        while let Some(now) = jump {
            phases.push((now.phase, entity.position));
            jump = step_jump(entity, now, &spec)?;
        }
        let kinds: Vec<_> = phases.iter().map(|(phase, _)| *phase).collect();
        let expected = [
            P::PreLaunch,
            P::Flight,
            P::Flight,
            P::Flight,
            P::PostLand,
            P::MoveOut,
            P::MoveOut,
        ];
        assert_eq!(kinds, expected);
        assert_eq!(
            phases[4].1,
            at(5.5, 11.5),
            "the last flight tick lands exactly"
        );
        assert_eq!(entity.velocity, SimVec2::ZERO, "the post-land pause holds");

        spec.move_out_ticks = 0;
        let landing = CliffJump {
            phase: CliffJumpPhase::PostLand,
            ticks_left: 1,
            launch: at(5.5, 10.5),
            land: at(5.5, 11.5),
        };
        assert_eq!(
            step_jump(entity, landing, &spec)?,
            None,
            "no move-out to wait"
        );
        Ok(())
    }

    /// D-5 with C-1: up within 1.5, landing beyond the edge by the radius and the margin; none
    /// beyond the initiate range, none down at more than 0.5, none on flat ground, none of more
    /// levels than the step, none past the span, none into a structure.
    #[test]
    fn a_jump_begins_only_where_every_condition_of_d5_holds() -> TestResult {
        let mut world = crate::test_support::world(cliff(1)?, 1);
        let (kind, spec) = jumper(&world)?;
        let id = world.spawn_unit(kind, PlayerId(0), at(5.5, 10.0))?;
        let policy = policy_of(&world, id)?;
        let r = policy.terrain_radius();
        let land = plan_jump(&world.map, policy, &spec, at(5.5, 10.6), at(5.5, 18.5))?
            .ok_or("a jump up from 1.4")?;
        let beyond = spec.land_adjustment(true).max(r + CORNER_SAFETY_MARGIN);
        assert!(
            (land - at(5.5, 12.0) - SimVec2::new(SimScalar::ZERO, beyond)).length()
                < SimScalar::from_num(1e-6)
        );
        assert_eq!(
            plan_jump(&world.map, policy, &spec, at(5.5, 10.4), at(5.5, 18.5))?,
            None,
            "1.6 is out of range"
        );
        assert!(
            plan_jump(&world.map, policy, &spec, at(5.5, 12.4), at(5.5, 4.5))?.is_some(),
            "down from 0.4"
        );
        assert_eq!(
            plan_jump(&world.map, policy, &spec, at(5.5, 12.6), at(5.5, 4.5))?,
            None,
            "down from 0.6"
        );
        assert_eq!(
            plan_jump(&world.map, policy, &spec, at(5.5, 4.5), at(15.5, 4.5))?,
            None,
            "no cliff"
        );
        assert_eq!(
            plan_jump(&world.map, policy, &spec, at(5.5, 10.6), at(5.5, 10.6))?,
            None,
            "no leg"
        );
        let mut short = spec;
        short.max_span = SimScalar::from_num(1.5);
        assert_eq!(
            plan_jump(&world.map, policy, &short, at(5.5, 10.6), at(5.5, 18.5))?,
            None,
            "past the span"
        );

        let deep = crate::test_support::world(cliff(3)?, 1);
        assert_eq!(
            plan_jump(&deep.map, policy, &spec, at(5.5, 10.6), at(5.5, 18.5))?,
            None,
            "three levels"
        );

        let structure = world
            .catalog
            .archetypes()
            .find(|a| {
                matches!(
                    a.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 2,
                        footprint_h: 2,
                        ..
                    }
                )
            })
            .map(|a| a.unit_type_id)
            .ok_or("a 2 × 2 structure")?;
        world.spawn_structure(structure, PlayerId(1), 5, 12)?;
        assert_eq!(
            plan_jump(&world.map, policy, &spec, at(5.5, 10.6), at(5.5, 18.5))?,
            None,
            "into a structure"
        );
        Ok(())
    }

    /// Amendment 22 (c) of plan `2026-12-20-cleanroom-movement` (B-426): a straight one-level
    /// seam lands both ways (up and down); a seam whose upper landing a structure covers does
    /// not, and one away from it still does.
    #[test]
    fn a_seam_lands_both_ways_unless_a_landing_is_refused() -> TestResult {
        use sim_map::fields::CliffSeam;
        let mut world = crate::test_support::world(cliff(1)?, 1);
        let (kind, spec) = jumper(&world)?;
        let id = world.spawn_unit(kind, PlayerId(0), at(5.5, 10.6))?;
        let policy = policy_of(&world, id)?;
        let seam = |x: u32| CliffSeam {
            cell: (x, 11),
            neighbour: (x, 12),
        };
        assert!(seam_lands_both_ways(&world.map, policy, &spec, seam(5))?);
        let structure = world
            .catalog
            .archetypes()
            .find(|a| {
                matches!(
                    a.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 2,
                        footprint_h: 2,
                        ..
                    }
                )
            })
            .map(|a| a.unit_type_id)
            .ok_or("a 2 × 2 structure")?;
        world.spawn_structure(structure, PlayerId(1), 5, 12)?;
        assert!(
            !seam_lands_both_ways(&world.map, policy, &spec, seam(5))?,
            "the upper landing is under a structure"
        );
        assert!(seam_lands_both_ways(&world.map, policy, &spec, seam(12))?);
        Ok(())
    }

    /// Amendment 18 (A18-5) of plan `2026-12-20-cleanroom-movement`: the clean-room entry,
    /// handed the point a funnel leg ends at, begins the same jump as the funnel pipelines' entry
    /// reading that leg, and a non-jumper or a unit already in a jump begins none.
    #[test]
    fn a_jump_toward_a_point_equals_the_jump_along_a_leg_to_it() -> TestResult {
        let goal = at(5.5, 18.5);
        let start = |funnel: bool| -> Result<SimWorld, Box<dyn std::error::Error>> {
            let mut world = crate::test_support::world(cliff(1)?, 1);
            let (kind, _) = jumper(&world)?;
            let id = world.spawn_unit(kind, PlayerId(0), at(5.5, 10.6))?;
            let entity = world.entities.get_mut(&id).ok_or("jumper")?;
            entity
                .order_queue
                .push_back(UnitOrder::Move { target: goal });
            if funnel {
                entity.current_funnel_waypoints = vec![goal];
            }
            Ok(world)
        };
        let mut leg = start(true)?;
        let id = *leg.entities.keys().next().ok_or("jumper")?;
        let entry = leg.motion_entry(id)?;
        assert!(leg.try_begin_cliff_jump(entry)?, "the funnel leg jumps");
        let mut toward = start(false)?;
        let policy = policy_of(&toward, id)?;
        assert!(toward.try_begin_cliff_jump_toward(id, policy, goal)?);
        let (a, b) = (&leg.entities[&id], &toward.entities[&id]);
        assert_eq!((a.cliff_jump, a.position), (b.cliff_jump, b.position));
        assert!(
            !toward.try_begin_cliff_jump_toward(id, policy, goal)?,
            "already in a jump"
        );
        let walker = MotionPolicy {
            jumps: false,
            ..policy
        };
        let mut idle = start(false)?;
        assert!(
            !idle.try_begin_cliff_jump_toward(id, walker, goal)?,
            "not a jumper"
        );
        Ok(())
    }

    /// Amendment 1 C-3: while a jump is airborne its landing disc refuses a structure's site on
    /// the truth, with the occupied-site error naming the jumper; not in the move-out, not
    /// under a player's knowledge, and not a site clear of the disc.
    #[test]
    fn an_airborne_jump_reserves_its_landing_against_structures() -> TestResult {
        let mut world = crate::test_support::world(cliff(1)?, 1);
        let (kind, _) = jumper(&world)?;
        let id = world.spawn_unit(kind, PlayerId(0), at(5.5, 10.6))?;
        let structure = world
            .catalog
            .archetypes()
            .find(|a| {
                matches!(
                    a.shape,
                    ShapeKind::BuildingDome {
                        footprint_w: 2,
                        footprint_h: 2,
                        ..
                    }
                )
            })
            .ok_or("a 2 × 2 structure")?
            .clone();
        let site = world.site_of(structure.unit_type_id, 5, 12)?;
        let far = world.site_of(structure.unit_type_id, 15, 15)?;
        world.entities.get_mut(&id).ok_or("jumper")?.cliff_jump = Some(CliffJump {
            phase: CliffJumpPhase::Flight,
            ticks_left: 3,
            launch: at(5.5, 10.6),
            land: at(5.5, 12.425),
        });
        let refused = Err(BuildRejection::Blocked(
            PlacementFailureReason::OccupiedByStructure(id),
        ));
        assert_eq!(
            world.check_site(PlayerId(1), &structure, site, Knowledge::Full),
            refused
        );
        assert_eq!(
            world.check_site(PlayerId(1), &structure, site, Knowledge::Player),
            Ok(())
        );
        assert_eq!(
            world.check_site(PlayerId(1), &structure, far, Knowledge::Full),
            Ok(())
        );
        if let Some(jump) = world
            .entities
            .get_mut(&id)
            .and_then(|e| e.cliff_jump.as_mut())
        {
            jump.phase = CliffJumpPhase::MoveOut;
        }
        assert_eq!(
            world.check_site(PlayerId(1), &structure, site, Knowledge::Full),
            Ok(())
        );
        Ok(())
    }
}
