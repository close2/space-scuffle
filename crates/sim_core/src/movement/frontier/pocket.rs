//! Rule `D-H7h` (plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 9, §13.5,
//! B-268): a pocket of a target's engagement ring that the walker cannot enter is not offered.
//!
//! # Responsibility
//! The frontier offers a pursuer the free arcs of its target's engagement ring, and every queued
//! pursuer of one ring is offered the same few points. When the only arc left is a **pocket**, a
//! free arc with terrain at one end and the shadow of a **settled friend** `B` at the other, and
//! no walker can get into it while `B` holds, the whole queue used to be sent at it and pressed
//! itself against the wall (B-268, `deep-queue` seed 655). [`SimWorld::close_unreachable_pockets`]
//! removes such a pocket from the arcs offered, so the ring reads full and the queue stands
//! behind the settled attacker, as `Solver` and `StarCraft` II units outside the concave do.
//!
//! A pocket with middle point `M` on the ring is **reachable** when any of three clauses holds,
//! with `ρ` the closest a walker may pass `B` under the contact rules (their radius sum less the
//! horizon pass's moving bound between friends, [`friend_moving_bound`]):
//! 1. **direct:** the pursuer's straight walk to `M` keeps its centre at least `ρ` from `B` and
//!    its terrain disc sweeps it (the pursuer already stands in the pocket's mouth);
//! 2. **from outside:** the terrain disc sweeps from `M` out along its bearing to the standby
//!    radius, where queued units stand;
//! 3. **past `B`:** a [`RingWalk`] round `B` at radius `ρ`, from `M`'s bearing seen from `B` to
//!    `B`'s back (its bearing from the target), stays on the walker's ground.
//!
//! `B` is a friend of the pursuer anchored at the tick start (attacking in its band, holding
//! position, or immobile) whose ring shadow is its disc's own (`concave::blocking_interval`).
//! A melee packing chord (a small melee ring, where friends pack closer than their discs allow)
//! seals nothing: that ring already presumes pursuers press in beside the friend, so the passing
//! distance `ρ` is not its rule.
//!
//! `B`'s possible nudge is not counted: an attacker yields to allies only within its band and
//! only when pressed (owner, 2026-11-29), so a pocket that opens only by pressing it is a slot it
//! holds, and the queue waits behind it.
//!
//! # How it fits
//! `SimWorld::offered_engagement_arcs` (the parent module) calls the rule on every ring it
//! builds, cached or not, after `D-H7f` has located the ring's terrain arcs. Each body interval
//! of the ring carries a tag, the index in this tick's steering list of the friend that cast it
//! when that friend can seal (`None` for any other body), so a pocket's `B` is read from the interval that bounds
//! the arc, not searched for. A pocket the rule removes leaves the pursuer's other arcs as they
//! were; with none left the existing rules apply unchanged (the pursuer stands, keeps its order,
//! accrues no stall, and spills over if its target was acquired automatically).
//!
//! # Invariants
//! - Reads only the tick-start snapshot (steering list, attack bands), the static map and the
//!   catalog's contact rules; a choice between bodies goes to the lowest id, so the verdict does
//!   not depend on the order pursuers are processed in (`PermDiff == 0`).
//! - Only ground pursuers, and only free arcs that are not the whole ring, are judged. Enemies
//!   are never `B`: a pocket beside an enemy is not a queue behind an ally (§13.5, P10).
//! - No constant of its own: `ρ` comes from the catalog's `moving_overlap_permille` and the
//!   horizon pass's share of it, the standby radius from `FRONTIER_STANDBY_OFFSET`.
//! - Clauses 2 and 3 depend on the ring, the arc and `B`, not on the pursuer, and are cached per
//!   ring-cache slot for the tick; the cached verdict is the computed one bit for bit.
//! - Q32.32 world units and `SimAngle` binary units throughout; no float.

use super::{FrontierQuery, RingArcs, TargetSpec};
use crate::movement::concave::{
    slot_point, wrap_binary_angle, ArcInterval, FreeArc, FULL_TURN, HALF_TURN,
};
use crate::movement::math::{
    checked_dot, checked_vec_add, checked_vec_scale, checked_vec_sub, distance,
};
use crate::movement::ring::{angle_from, disc_sweeps, RingWalk};
use crate::movement::solver::horizon_pass::friend_moving_bound;
use crate::movement::tuning::FRONTIER_STANDBY_OFFSET;
use crate::movement::{MotionPolicy, MovementLayer, MovementMathError};
use crate::steering::SteeringObstacle;
use crate::SimWorld;
use sim_map::{Pathfinder, SimMap};
use sim_types::{EntityId, SimAngle, SimScalar, SimVec2};

/// This tick's verdict of clauses 2 and 3 for one pocket: whether `arc` of the ring in cache
/// slot `slot`, sealed by the settled friend `body`, opens from outside or past `body`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PocketVerdict {
    slot: usize,
    arc: FreeArc,
    body: EntityId,
    open: bool,
}

/// Whether `interval` ends just before the binary angle `angle`: its last blocked angle is
/// `angle - 1`, so it bounds a free arc starting at `angle`.
fn ends_just_before(interval: ArcInterval, angle: u16) -> bool {
    interval.half < HALF_TURN
        && interval
            .centre
            .raw()
            .wrapping_add(interval.half)
            .wrapping_add(1)
            == angle
}

/// Whether `interval` begins at the binary angle `angle`, so it bounds a free arc ending (its
/// exclusive end) at `angle`.
fn begins_at(interval: ArcInterval, angle: u16) -> bool {
    interval.half < HALF_TURN && interval.centre.raw().wrapping_sub(interval.half) == angle
}

/// The settled friend that makes `arc` a pocket, if it is one: one end of `arc` is bounded by a
/// terrain interval (`intervals[terrain_from..]`) and the other, not by terrain, by the shadow
/// of a settled friend (a body interval whose tag names it in `obstacles`). Of several such
/// friends the lowest id is taken.
fn pocket_body(
    arc: FreeArc,
    intervals: &[ArcInterval],
    terrain_from: usize,
    tags: &[Option<usize>],
    obstacles: &[SteeringObstacle],
) -> Option<SteeringObstacle> {
    let start = wrap_binary_angle(arc.start).raw();
    let end = wrap_binary_angle(arc.end).raw();
    let terrain = &intervals[terrain_from..];
    let terrain_at_start = terrain.iter().any(|&iv| ends_just_before(iv, start));
    let terrain_at_end = terrain.iter().any(|&iv| begins_at(iv, end));
    let body_at_start = match (terrain_at_start, terrain_at_end) {
        (false, true) => true,
        (true, false) => false,
        _ => return None,
    };
    intervals[..terrain_from]
        .iter()
        .zip(tags)
        .filter_map(|(&iv, &tag)| {
            let bounds = if body_at_start {
                ends_just_before(iv, start)
            } else {
                begins_at(iv, end)
            };
            tag.filter(|_| bounds)
                .and_then(|index| obstacles.get(index))
        })
        .min_by_key(|body| body.id)
        .copied()
}

/// Clause 1: whether a walker of `policy` going straight from `from` to the pocket point `mid`
/// keeps its centre at least `rho` from `body_pos` and its terrain disc sweeps the segment.
fn walks_straight_in(
    (map, pathfinder): (&SimMap, &mut Pathfinder),
    policy: MotionPolicy,
    from: SimVec2,
    mid: SimVec2,
    (body_pos, rho): (SimVec2, SimScalar),
) -> Result<bool, MovementMathError> {
    let len = distance(from, mid)?;
    let clear_of_body = if len <= SimScalar::EPSILON {
        distance(body_pos, mid)? >= rho
    } else {
        let seg = checked_vec_sub(mid, from)?;
        let dir = SimVec2::new(seg.x / len, seg.y / len);
        let along = checked_dot(checked_vec_sub(body_pos, from)?, dir)?
            .max(SimScalar::ZERO)
            .min(len);
        let nearest = checked_vec_add(from, checked_vec_scale(dir, along)?)?;
        distance(body_pos, nearest)? >= rho
    };
    Ok(clear_of_body && disc_sweeps(map, pathfinder, policy, from, mid))
}

/// Clause 2: whether the terrain disc of `policy` sweeps from the pocket point `mid` (middle
/// angle `mid_angle` of `spec`'s ring) out along its bearing to the standby radius
/// `r_eng + 2·r + FRONTIER_STANDBY_OFFSET`, where queued units stand.
fn opens_from_outside(
    (map, pathfinder): (&SimMap, &mut Pathfinder),
    policy: MotionPolicy,
    spec: &TargetSpec,
    (mid_angle, mid): (SimAngle, SimVec2),
) -> Result<bool, MovementMathError> {
    let standby = spec
        .r_eng
        .saturating_add(policy.radius * SimScalar::from_i32(2))
        .saturating_add(FRONTIER_STANDBY_OFFSET);
    let outer = slot_point(spec.pred, standby, mid_angle)?;
    Ok(disc_sweeps(map, pathfinder, policy, mid, outer))
}

/// Clause 3: whether a walker of `policy` can walk round the settled friend at `body_pos` at
/// radius `rho`, from the pocket point `mid`'s bearing seen from it to its back (its bearing
/// from `spec`'s predicted centre), on its own ground ([`RingWalk`]).
fn opens_past_body(
    (map, pathfinder): (&SimMap, &mut Pathfinder),
    policy: MotionPolicy,
    spec: &TargetSpec,
    mid: SimVec2,
    (body_pos, rho): (SimVec2, SimScalar),
) -> Result<bool, MovementMathError> {
    let from = angle_from(body_pos, mid);
    let back = angle_from(spec.pred, body_pos);
    RingWalk::new(body_pos, rho, from, policy.radius).reaches(
        i32::from(from.diff(back)),
        map,
        pathfinder,
        policy,
    )
}

impl SimWorld {
    /// Removes from `arcs`' free arcs every pocket `query`'s pursuer cannot enter (rule `D-H7h`,
    /// see the module documentation). `intervals` and `tags` are the ring's blocked intervals and
    /// body tags that `arcs` was built from.
    ///
    /// # Errors
    /// An unrepresentable distance or point of the ring's geometry.
    pub(super) fn close_unreachable_pockets(
        &mut self,
        query: &FrontierQuery,
        spec: &TargetSpec,
        arcs: &mut RingArcs,
        intervals: &[ArcInterval],
        tags: &[Option<usize>],
    ) -> Result<(), MovementMathError> {
        let policy = query.entry.policy;
        let terrain_from = arcs.terrain_from;
        if policy.layer != MovementLayer::Ground
            || arcs.free.is_empty()
            || arcs.free.total_free_units() >= FULL_TURN
            || terrain_from == 0
            || terrain_from == intervals.len()
        {
            return Ok(());
        }
        let class = policy.class.index();
        let permille = self
            .catalog
            .movement_rules()
            .contact()
            .moving_overlap_permille;
        let mut closed = 0_u64;
        for (index, &arc) in arcs.free.as_slice().iter().enumerate() {
            let Some(body) = pocket_body(
                arc,
                intervals,
                terrain_from,
                tags,
                &self.movement.obstacles[class],
            ) else {
                continue;
            };
            let r_sum = body.radius.saturating_add(policy.radius);
            let rho = r_sum - friend_moving_bound(r_sum, permille);
            let mid_angle = wrap_binary_angle(arc.start + arc.width() / 2);
            let mid = slot_point(spec.pred, spec.r_eng, mid_angle)?;
            let open =
                self.pocket_opens(arcs.slot, policy, spec, arc, (mid_angle, mid), body, rho)?
                    || walks_straight_in(
                        (&self.map, &mut self.pathfinder),
                        policy,
                        query.position,
                        mid,
                        (body.pos, rho),
                    )?;
            if !open {
                closed |= 1_u64 << index;
            }
        }
        if closed != 0 {
            arcs.free = arcs.free.without(closed);
        }
        Ok(())
    }

    /// Clauses 2 and 3 for the pocket `arc` sealed by `body`, read from this tick's verdicts of
    /// ring-cache slot `slot` when one is recorded, else computed (and recorded when the ring
    /// came from the cache).
    // PERFORMANCE RATIONALE:
    // Why: Every queued pursuer of a ring is offered the same pocket, and in `deep-queue` up to
    //      59 of them ask about it each tick; clause 2's sweep and clause 3's ring walk (a
    //      `disc_sweeps` per half radius of arc) do not depend on the pursuer.
    // What: Record each verdict with its ring's cache slot, arc and body in
    //      `MovementWorkspace::frontier_pocket_verdicts`, cleared with the ring cache each tick,
    //      and reuse it for every later pursuer of that ring whose pocket is the same arc and body.
    // Trade-off: A retained `Vec` and a linear scan of this tick's verdicts (a handful). The key
    //      holds everything the clauses read (the slot's key fixes the ring and the walker's
    //      policy), so a reused verdict is the computed one;
    //      `the_pocket_verdict_is_bit_identical_cached_and_uncached` checks it.
    #[expect(
        clippy::too_many_arguments,
        reason = "the pocket's ring, arc, point and body, passed by value without a carrier struct"
    )]
    fn pocket_opens(
        &mut self,
        slot: Option<usize>,
        policy: MotionPolicy,
        spec: &TargetSpec,
        arc: FreeArc,
        mid: (SimAngle, SimVec2),
        body: SteeringObstacle,
        rho: SimScalar,
    ) -> Result<bool, MovementMathError> {
        if let Some(slot) = slot {
            if let Some(verdict) = self
                .movement
                .frontier_pocket_verdicts
                .iter()
                .find(|v| v.slot == slot && v.arc == arc && v.body == body.id)
            {
                return Ok(verdict.open);
            }
        }
        let open = opens_from_outside((&self.map, &mut self.pathfinder), policy, spec, mid)?
            || opens_past_body(
                (&self.map, &mut self.pathfinder),
                policy,
                spec,
                mid.1,
                (body.pos, rho),
            )?;
        if let Some(slot) = slot {
            self.movement.frontier_pocket_verdicts.push(PocketVerdict {
                slot,
                arc,
                body: body.id,
                open,
            });
        }
        Ok(open)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use super::super::*;
    use super::{
        begins_at, ends_just_before, friend_moving_bound, opens_from_outside, opens_past_body,
        pocket_body, walks_straight_in,
    };
    use crate::movement::concave::FreeArc;
    use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerCommand, Tick, TickBundle, UnitOrder, UnitTypeId};
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    fn at(x_thousandths: i32, y_thousandths: i32) -> SimVec2 {
        SimVec2::new(
            SimScalar::from_i32(x_thousandths) / SimScalar::from_i32(1_000),
            SimScalar::from_i32(y_thousandths) / SimScalar::from_i32(1_000),
        )
    }

    /// Sizes of a pocket scene, sixty-fourths of a world unit: the attackers' radius and weapon
    /// reach, and the target's radius.
    #[derive(Clone, Copy)]
    struct Sizes {
        unit: i32,
        reach: i32,
        target: i32,
    }

    /// The `deep-queue` seed-655 sizes (§13.2.2): attackers of radius 0.375 reaching 0.75, a
    /// pillar of radius 3, so the ring's radius is 4.105.
    const SEED_655: Sizes = Sizes {
        unit: 24,
        reach: 48,
        target: 192,
    };

    /// The `deep-queue` seed-11 sizes (§13.4, P8's failure): attackers of radius 0.875 reaching
    /// 0.75, a pillar of radius 2, so the ring's radius is 3.605.
    const SEED_11: Sizes = Sizes {
        unit: 56,
        reach: 48,
        target: 128,
    };

    fn sixty_fourths(value: i32) -> SimScalar {
        SimScalar::from_i32(value) / SimScalar::from_i32(64)
    }

    /// A `w × h` world whose ground is the cells for which `open(x, y)` holds, with the two
    /// lowest-id shipped mobile ground ranged archetypes re-sized to `sizes`: the first as the
    /// attackers, the second as the target (no slug is named, charter §3.3).
    fn pocket_world(
        (w, h): (u32, u32),
        open: impl Fn(u32, u32) -> bool,
        sizes: Sizes,
    ) -> Result<(SimWorld, UnitTypeId, UnitTypeId), Box<dyn Error>> {
        let mut map = GameMap::new(w, h, MapCell::default_ground(CliffLevel(1)))?;
        for y in 0..h {
            for x in 0..w {
                if !open(x, y) {
                    map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
                }
            }
        }
        let mut world = crate::test_support::world(map, 0xB268_2026);
        let mut kinds = world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, sim_types::ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| !w.melee && w.max_range >= SimScalar::from_i32(4))
            })
            .map(|a| a.unit_type_id)
            .collect::<Vec<_>>();
        kinds.sort_unstable();
        let (&attacker, &target) = (
            kinds.first().ok_or("an attacker archetype")?,
            kinds.get(1).ok_or("a target archetype")?,
        );
        for (kind, radius) in [(attacker, sizes.unit), (target, sizes.target)] {
            let arch = world.catalog.get_mut(kind)?;
            let radius = sixty_fourths(radius);
            arch.collision_radius = radius;
            arch.separation_radius = radius;
            arch.default_locomotion.terrain_radius = radius;
            for weapon in [arch.weapon.as_mut(), arch.ground_weapon.as_mut()]
                .into_iter()
                .flatten()
            {
                weapon.min_range = SimScalar::ZERO;
                weapon.max_range = sixty_fourths(sizes.reach);
            }
        }
        Ok((world, attacker, target))
    }

    /// The 64 × 16 map of `deep-queue` with a corridor of `rows` cells centred on y = 8.
    fn corridor(rows: u32) -> impl Fn(u32, u32) -> bool {
        let low = 8 - rows / 2;
        move |_, y| (low..low + rows).contains(&y)
    }

    /// Spawns `kind` for `owner` at `pos` with an attack order on `target` and no velocity: at
    /// the next tick start it is anchored in combat when it stands in its band (a settled
    /// attacker), and otherwise a pursuer.
    fn attacker_at(
        world: &mut SimWorld,
        kind: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
        target: EntityId,
    ) -> Result<EntityId, Box<dyn Error>> {
        let id = world.spawn_unit(kind, owner, pos)?;
        world
            .entities
            .get_mut(&id)
            .ok_or("the spawned unit")?
            .order_queue
            .push_back(UnitOrder::attack(target));
        Ok(id)
    }

    /// The frontier query of `chaser` against `target` at the tick start, ordered explicitly.
    fn query_of(
        world: &mut SimWorld,
        chaser: EntityId,
        target: EntityId,
    ) -> Result<FrontierQuery, Box<dyn Error>> {
        world.prepare_movement_snapshot_for_tests();
        Ok(FrontierQuery {
            entry: world.motion_entry(chaser)?,
            owner: PlayerId(0),
            position: world.tick_start_position(chaser),
            current_target: target,
            origin: AttackOrigin::Explicit,
            leash: None,
            kept_slot: None,
            prev_velocity: SimVec2::ZERO,
            side_pref: 0,
        })
    }

    /// The front of `deep-queue` seed 655 at tick 30 under `WP15b` (§13.2.2): the pillar at
    /// (50, 8), and the seven attackers standing in band, the north one (`sealer`) at
    /// (46.387, 9.949) by the wall. `sealer_at` and `sealer_owner` replace that one.
    struct Front {
        world: SimWorld,
        attacker: UnitTypeId,
        target: EntityId,
        sealer: EntityId,
    }

    fn seed_655_front(sealer_at: SimVec2, sealer_owner: PlayerId) -> Result<Front, Box<dyn Error>> {
        let (mut world, attacker, pillar) = pocket_world((64, 16), corridor(6), SEED_655)?;
        let target = world.spawn_unit(pillar, PlayerId(1), at(50_000, 8_000))?;
        for (x, y) in [
            (46_435, 6_176),
            (46_063, 6_851),
            (46_066, 7_658),
            (45_916, 8_422),
            (46_100, 9_221),
            (46_782, 5_450),
        ] {
            attacker_at(&mut world, attacker, PlayerId(0), at(x, y), target)?;
        }
        let sealer = if sealer_owner == PlayerId(0) {
            attacker_at(&mut world, attacker, sealer_owner, sealer_at, target)?
        } else {
            world.spawn_unit(attacker, sealer_owner, sealer_at)?
        };
        Ok(Front {
            world,
            attacker,
            target,
            sealer,
        })
    }

    /// Where the seed-655 sealer stands: on its own bearing point of the ring, 0.676 below the
    /// line y = 10.625 that a centre of radius 0.375 may not cross.
    fn seed_655_sealer() -> SimVec2 {
        at(46_387, 9_949)
    }

    /// Whether `aim` sends the pursuer to the corner pocket by the north wall of the seed-655
    /// ring (a ring point above y = 10.4 west of the pillar).
    fn aims_at_north_pocket(aim: FrontierAim, target: EntityId) -> bool {
        match aim {
            FrontierAim::Gap {
                target: t,
                ring_point,
                ..
            }
            | FrontierAim::Straight {
                target: t,
                ring_point,
            } => t == target && ring_point.y > at(0, 10_400).y && ring_point.x < at(48_000, 0).x,
            FrontierAim::Stand { .. } => false,
        }
    }

    /// §13.7 test 1: a queued pursuer of the seed-655 ring, whose only reachable free arc is the
    /// corner pocket between the north wall and the settled in-band attacker standing 0.676 from
    /// the wall line (nearer than a walker's passing distance of 0.72), is told to stand. Before
    /// `D-H7h` it was aimed `Gap` at the pocket.
    #[test]
    fn a_corner_pocket_sealed_by_a_settled_attacker_is_not_offered() -> TestResult {
        let Front {
            mut world,
            attacker,
            target,
            ..
        } = seed_655_front(seed_655_sealer(), PlayerId(0))?;
        let pursuer = attacker_at(&mut world, attacker, PlayerId(0), at(42_568, 8_299), target)?;
        let query = query_of(&mut world, pursuer, target)?;
        let aim = world.frontier_aim(query)?;
        assert!(
            matches!(aim, FrontierAim::Stand { target: t } if t == target),
            "{aim:?}"
        );
        Ok(())
    }

    /// §13.7 test 3: with the sealer moved along the ring to stand one passing distance plus
    /// 0.01 (0.73) below the wall line, a walker can pass it into the pocket, and the queued
    /// pursuer is aimed at the pocket (guards against over-closing; green before and after).
    #[test]
    fn a_pocket_reachable_past_its_body_is_offered() -> TestResult {
        // On the ring of radius 4.105 round (50, 8) at y = 10.625 - 0.73 = 9.895.
        let Front {
            mut world,
            attacker,
            target,
            ..
        } = seed_655_front(at(46_359, 9_895), PlayerId(0))?;
        let pursuer = attacker_at(&mut world, attacker, PlayerId(0), at(42_568, 8_299), target)?;
        let query = query_of(&mut world, pursuer, target)?;
        let aim = world.frontier_aim(query)?;
        assert!(aims_at_north_pocket(aim, target), "{aim:?}");
        Ok(())
    }

    /// §13.7 test 4: the `w = 4, r = 0.875` geometry of `deep-queue` seed 11 (P8's failure,
    /// §13.4): a pursuer already in the corner pocket's mouth, whose straight walk to the
    /// pocket's point passes the settled attacker beside it, is aimed at the pocket (rule
    /// `D-H7h` clause 1; green before, red under P8).
    #[test]
    fn a_pursuer_in_the_pockets_mouth_is_offered_it() -> TestResult {
        let (mut world, attacker, pillar) = pocket_world((64, 16), corridor(4), SEED_11)?;
        let target = world.spawn_unit(pillar, PlayerId(1), at(52_000, 8_000))?;
        attacker_at(&mut world, attacker, PlayerId(0), at(48_482, 7_222), target)?;
        let pursuer = attacker_at(&mut world, attacker, PlayerId(0), at(48_098, 8_896), target)?;
        let query = query_of(&mut world, pursuer, target)?;
        let aim = world.frontier_aim(query)?;
        let in_pocket = match aim {
            FrontierAim::Gap { ring_point, .. } | FrontierAim::Straight { ring_point, .. } => {
                ring_point.y > at(0, 8_800).y && ring_point.x < at(49_000, 0).x
            }
            FrontierAim::Stand { .. } => false,
        };
        assert!(in_pocket, "{aim:?}");
        Ok(())
    }

    /// §13.7 test 6: test 1's geometry with the in-band body by the wall an enemy standing there:
    /// enemies are not settled bodies of `D-H7h`, so the pocket stays offered (P10's failure;
    /// green before and after).
    #[test]
    fn a_pocket_beside_an_enemy_is_offered() -> TestResult {
        let Front {
            mut world,
            attacker,
            target,
            ..
        } = seed_655_front(seed_655_sealer(), PlayerId(1))?;
        let pursuer = attacker_at(&mut world, attacker, PlayerId(0), at(42_568, 8_299), target)?;
        let query = query_of(&mut world, pursuer, target)?;
        let aim = world.frontier_aim(query)?;
        assert!(aims_at_north_pocket(aim, target), "{aim:?}");
        Ok(())
    }

    /// The `corridor` sizes of plan §37.2 (B-318, `corridor` seed 314): attackers of radius
    /// 0.375 reaching 0.25, a pillar of radius 2, so a ring member stands within 2.625 of the
    /// pillar's centre.
    const CORRIDOR_314: Sizes = Sizes {
        unit: 24,
        reach: 16,
        target: 128,
    };

    /// The ring members' distance from the pillar's centre in the corner-slot front, world
    /// units: inside their band (2.625).
    const CORNER_RING_DISTANCE: f64 = 2.55;

    /// The point at `distance` from the corner-slot pillar (49, 8), west of it, whose y is `y`
    /// (world units), rounded to a thousandth.
    fn ring_place(distance: f64, y: f64) -> SimVec2 {
        let dx = (distance * distance - (y - 8.0) * (y - 8.0)).sqrt();
        #[allow(clippy::cast_possible_truncation)]
        let thousandths = |v: f64| (v * 1_000.0).round() as i32;
        at(thousandths(49.0 - dx), thousandths(y))
    }

    /// §37.9 test 1's front (B-318's geometry, `corridor` seed 314, §37.2): a corridor four
    /// cells wide (open for 6 ≤ y < 10), the pillar at (49, 8), and four settled attackers in
    /// their band on its west side. The south one, `friend`, stands 1.211 from the south wall,
    /// against the 1.125 a walker needs to pass between it and the wall (slack 0.086), so the
    /// corner place south of it is a pocket open by `D-H7h`'s clause 3 alone.
    struct CornerFront {
        world: SimWorld,
        attacker: UnitTypeId,
        target: EntityId,
        friend: EntityId,
    }

    fn corner_slot_front() -> Result<CornerFront, Box<dyn Error>> {
        let (mut world, attacker, pillar) = pocket_world((64, 16), corridor(4), CORRIDOR_314)?;
        let arch = world.catalog.get_mut(attacker)?;
        for weapon in [arch.weapon.as_mut(), arch.ground_weapon.as_mut()]
            .into_iter()
            .flatten()
        {
            weapon.melee = true;
        }
        let target = world.spawn_unit(pillar, PlayerId(1), at(49_000, 8_000))?;
        let friend = attacker_at(
            &mut world,
            attacker,
            PlayerId(0),
            ring_place(CORNER_RING_DISTANCE, 7.211),
            target,
        )?;
        for y in [7.99, 8.77, 9.55] {
            attacker_at(
                &mut world,
                attacker,
                PlayerId(0),
                ring_place(CORNER_RING_DISTANCE, y),
                target,
            )?;
        }
        Ok(CornerFront {
            world,
            attacker,
            target,
            friend,
        })
    }

    /// The tangent point, seen from `from`, of the circle of radius `rho` round `centre`, on
    /// the side of the line from `from` to `centre` on which `side_of` lies (plan §37.6 item 3;
    /// world units, measured in `f64` for the test's comparison only).
    fn tangent_toward(from: SimVec2, centre: SimVec2, rho: f64, side_of: SimVec2) -> (f64, f64) {
        let f = |v: SimVec2| (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()));
        let ((px, py), (bx, by), (sx, sy)) = (f(from), f(centre), f(side_of));
        let gap = (px - bx).hypot(py - by);
        let (ux, uy) = ((px - bx) / gap, (py - by) / gap);
        let (cosine, sine) = (rho / gap, (1.0 - (rho / gap).powi(2)).sqrt());
        let cross = |(qx, qy): (f64, f64)| (bx - px) * (qy - by) - (by - py) * (qx - bx);
        let want = cross((sx, sy)) > 0.0;
        [1.0, -1.0]
            .into_iter()
            .map(|s: f64| {
                (
                    bx + rho * (cosine * ux - s * sine * uy),
                    by + rho * (cosine * uy + s * sine * ux),
                )
            })
            .find(|&t| (cross(t) > 0.0) == want)
            .unwrap_or((bx, by))
    }

    /// §37.9 test 1 (rule `D-H17`, B-318): in the corner-slot front, a pursuer standing behind
    /// the south ring member (1.29 from it) is offered the corner place south of that friend,
    /// a pocket `D-H7h` keeps open by clause 3 alone (a walk round the friend at `ρ`). The
    /// `Gap` aim is the tangent point, seen from the pursuer, of the circle of radius `ρ` round
    /// the friend on the wall's side, and the ring point stays the pocket's. Before `D-H17` the
    /// aim was the ring point itself (46.90, 6.46), which no straight step reaches (§37.2).
    #[test]
    fn a_pocket_reachable_only_past_its_friend_is_aimed_round_that_friend() -> TestResult {
        let CornerFront {
            mut world,
            attacker,
            target,
            friend,
        } = corner_slot_front()?;
        let pursuer = attacker_at(&mut world, attacker, PlayerId(0), at(45_300, 7_400), target)?;
        let query = query_of(&mut world, pursuer, target)?;
        let (spec, _) = world
            .build_target_spec(&query, target)?
            .ok_or("a target spec")?;
        let mut scratch = fresh_scratch();
        let ring = world.cached_open_engagement_arcs(
            &query,
            &spec,
            &mut scratch.intervals,
            &mut scratch.tags,
            &mut scratch.arcs,
        )?;
        // The corner place: the free arc holding the bearing of (46.9, 6.45) from the pillar.
        let corner = angle_from(spec.pred, at(46_900, 6_450));
        let pocket = arc_holding(&ring, corner).ok_or("premise: the corner place is free")?;
        let class = query.entry.policy.class.index();
        let body = pocket_body(
            pocket,
            &scratch.intervals,
            ring.terrain_from,
            &scratch.tags,
            &world.movement.obstacles[class],
        )
        .ok_or("premise: the corner place is a pocket")?;
        assert_eq!(body.id, friend, "premise: the south ring member bounds it");
        let policy = query.entry.policy;
        let r_sum = body.radius.saturating_add(policy.radius);
        let permille = world
            .catalog
            .movement_rules()
            .contact()
            .moving_overlap_permille;
        let rho = r_sum - friend_moving_bound(r_sum, permille);
        let mid_angle = wrap_binary_angle(pocket.start + pocket.width() / 2);
        let mid = slot_point(spec.pred, spec.r_eng, mid_angle)?;
        let tables = (&world.map, &mut world.pathfinder);
        assert!(
            !walks_straight_in(tables, policy, query.position, mid, (body.pos, rho))?,
            "premise: clause 1 fails"
        );
        let tables = (&world.map, &mut world.pathfinder);
        assert!(
            !opens_from_outside(tables, policy, &spec, (mid_angle, mid))?,
            "premise: clause 2 fails"
        );
        let tables = (&world.map, &mut world.pathfinder);
        assert!(
            opens_past_body(tables, policy, &spec, mid, (body.pos, rho))?,
            "premise: clause 3 opens it"
        );
        let aim = world.frontier_aim(query)?;
        let FrontierAim::Gap {
            target: aimed,
            aim_point,
            ring_point,
        } = aim
        else {
            return Err(format!("a Gap aim at the corner place, got {aim:?}").into());
        };
        assert_eq!(aimed, target);
        assert!(
            arc_holding(&ring, angle_from(spec.pred, ring_point)) == Some(pocket),
            "the ring point stays the pocket's: {aim:?}"
        );
        let want = tangent_toward(
            query.position,
            body.pos,
            f64::from(rho.to_f32()),
            ring_point,
        );
        let got = (
            f64::from(aim_point.x.to_f32()),
            f64::from(aim_point.y.to_f32()),
        );
        assert!(
            (got.0 - want.0).hypot(got.1 - want.1) < 2e-3,
            "aim {got:?}, want the tangent point {want:?} round the friend (rho {rho:?}): {aim:?}"
        );
        Ok(())
    }

    /// The free arc of `arcs` holding `angle`, if any.
    fn arc_holding(arcs: &RingArcs, angle: SimAngle) -> Option<FreeArc> {
        arcs.free
            .as_slice()
            .iter()
            .copied()
            .find(|arc| arc.contains(angle))
    }

    fn fresh_scratch() -> RingScratch {
        RingScratch {
            intervals: Vec::new(),
            tags: Vec::new(),
            arcs: Vec::new(),
        }
    }

    /// §13.7 test 5 (clause 2): open ground with a target of radius 3 at (24, 16), its ring of
    /// radius 4.105, a settled attacker at the ring's top (24, 20.105), a rock cell [26, 27] ×
    /// [19, 20] beside the ring and a boulder cell [24, 25] × [21, 22] just over the attacker.
    /// The free arc between the rock's terrain interval and the attacker's shadow (about 66.7°
    /// to 79.2°) is a pocket: a pursuer at (21.5, 21) whose straight walk to its point passes
    /// the attacker (clause 1 fails) cannot walk round the attacker past the boulder (clause 3
    /// fails), but the pocket's radial way out to the standby radius is clear (clause 2), so it
    /// is offered.
    #[test]
    fn a_pocket_open_from_outside_is_offered() -> TestResult {
        let rocks = |x: u32, y: u32| !matches!((x, y), (26, 19) | (24, 21));
        let (mut world, attacker, pillar) = pocket_world((48, 32), rocks, SEED_655)?;
        let target = world.spawn_unit(pillar, PlayerId(1), at(24_000, 16_000))?;
        let settled = attacker_at(
            &mut world,
            attacker,
            PlayerId(0),
            at(24_000, 20_105),
            target,
        )?;
        let pursuer = attacker_at(
            &mut world,
            attacker,
            PlayerId(0),
            at(21_500, 21_000),
            target,
        )?;
        let query = query_of(&mut world, pursuer, target)?;
        let (spec, _) = world
            .build_target_spec(&query, target)?
            .ok_or("a target spec")?;
        let mut scratch = fresh_scratch();
        let ring = world.cached_open_engagement_arcs(
            &query,
            &spec,
            &mut scratch.intervals,
            &mut scratch.tags,
            &mut scratch.arcs,
        )?;
        let deg73 = wrap_binary_angle(73 * FULL_TURN / 360);
        let pocket = arc_holding(&ring, deg73).ok_or("premise: the ring is free at 73°")?;
        let class = query.entry.policy.class.index();
        let body = pocket_body(
            pocket,
            &scratch.intervals,
            ring.terrain_from,
            &scratch.tags,
            &world.movement.obstacles[class],
        )
        .ok_or("premise: the arc is a pocket")?;
        assert_eq!(body.id, settled, "premise: the settled attacker seals it");
        let policy = query.entry.policy;
        let r_sum = body.radius.saturating_add(policy.radius);
        let permille = world
            .catalog
            .movement_rules()
            .contact()
            .moving_overlap_permille;
        let rho = r_sum - friend_moving_bound(r_sum, permille);
        let mid_angle = wrap_binary_angle(pocket.start + pocket.width() / 2);
        let mid = slot_point(spec.pred, spec.r_eng, mid_angle)?;
        let tables = (&world.map, &mut world.pathfinder);
        assert!(
            !walks_straight_in(tables, policy, query.position, mid, (body.pos, rho))?,
            "premise: clause 1 fails"
        );
        let tables = (&world.map, &mut world.pathfinder);
        assert!(
            !opens_past_body(tables, policy, &spec, mid, (body.pos, rho))?,
            "premise: clause 3 fails"
        );
        let tables = (&world.map, &mut world.pathfinder);
        assert!(opens_from_outside(tables, policy, &spec, (mid_angle, mid))?);
        let offered = world.offered_engagement_arcs(&query, &spec, &mut fresh_scratch())?;
        assert_eq!(arc_holding(&offered, deg73), Some(pocket));
        Ok(())
    }

    /// §13.7 test 7 (the cache proof, extending the ring cache's bit-identity test): the
    /// seed-655 front with a queue of twelve pursuers behind it, played 60 ticks with the ring
    /// cache on and off, ends with the same checksum; the cached run records a pocket verdict
    /// sealed by the north attacker, so the cached path is exercised.
    #[test]
    fn the_pocket_verdict_is_bit_identical_cached_and_uncached() -> TestResult {
        let run = |cache_on: bool| -> Result<(u64, bool), Box<dyn Error>> {
            let Front {
                mut world,
                attacker,
                target,
                sealer,
            } = seed_655_front(seed_655_sealer(), PlayerId(0))?;
            world.set_ring_interval_cache(cache_on);
            for rank in 0..2_i32 {
                for file in 0..6_i32 {
                    let x = 43_625 - 1_000 * rank;
                    attacker_at(
                        &mut world,
                        attacker,
                        PlayerId(0),
                        at(x, 5_500 + 1_000 * file),
                        target,
                    )?;
                }
            }
            world.step(&TickBundle {
                tick: Tick(0),
                commands: vec![PlayerCommand {
                    player_id: PlayerId(1),
                    entities: vec![target],
                    order: UnitOrder::HoldPosition,
                    queue: false,
                }],
                state_checksum: None,
            });
            let mut sealed = false;
            for t in 1..60_u32 {
                world.step(&TickBundle {
                    tick: Tick(t),
                    commands: Vec::new(),
                    state_checksum: None,
                });
                assert_eq!(world.diagnostics(), [], "tick {t}");
                sealed |= world
                    .movement
                    .frontier_pocket_verdicts
                    .iter()
                    .any(|v| v.body == sealer && !v.open);
            }
            Ok((world.compute_checksum(), sealed))
        };
        let (cached, sealed) = run(true)?;
        assert!(sealed, "premise: the cached run records the sealed pocket");
        assert_eq!(cached, run(false)?.0);
        Ok(())
    }

    /// The end tests of a free arc read the interval's exact first and last blocked angles,
    /// across zero too, and an interval blocking the whole circle bounds no arc.
    #[test]
    fn an_interval_bounds_an_arc_at_its_exact_ends() {
        let iv = ArcInterval {
            centre: SimAngle::from_raw(100),
            half: 40,
        };
        assert!(ends_just_before(iv, 141));
        assert!(!ends_just_before(iv, 140));
        assert!(begins_at(iv, 60));
        assert!(!begins_at(iv, 61));
        let across = ArcInterval {
            centre: SimAngle::from_raw(10),
            half: 20,
        };
        assert!(begins_at(across, 65_526));
        assert!(ends_just_before(across, 31));
        let last = ArcInterval {
            centre: SimAngle::from_raw(65_530),
            half: 5,
        };
        assert!(ends_just_before(last, 0));
        let whole = ArcInterval {
            centre: SimAngle::ZERO,
            half: HALF_TURN,
        };
        assert!(!ends_just_before(whole, 0) && !begins_at(whole, 0));
    }

    /// A free arc is a pocket only with terrain at exactly one end and a settled friend's
    /// shadow at the other; an unsettled friend's or an enemy's shadow (tag `None`) is no
    /// seal, and of two settled friends bounding the same end the lower id is taken.
    #[test]
    fn a_pocket_needs_terrain_at_one_end_and_a_settled_friend_at_the_other() {
        let body = |id: u32| SteeringObstacle {
            id: EntityId(id),
            pos: SimVec2::ZERO,
            radius: SimScalar::ONE,
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored: true,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let obstacles = [body(9), body(4)];
        let shadow = ArcInterval {
            centre: SimAngle::from_raw(1_000),
            half: 100,
        };
        let wall = ArcInterval {
            centre: SimAngle::from_raw(1_500),
            half: 200,
        };
        // Free arc [1_101, 1_300): the shadow before it, the wall after it.
        let arc = FreeArc {
            start: 1_101,
            end: 1_300,
        };
        let intervals = [shadow, shadow, wall];
        let sealed = pocket_body(arc, &intervals, 2, &[Some(0), Some(1)], &obstacles);
        assert_eq!(sealed.map(|b| b.id), Some(EntityId(4)));
        assert!(pocket_body(arc, &intervals, 2, &[None, None], &obstacles).is_none());
        let walled = [wall, shadow, wall];
        assert!(pocket_body(arc, &walled[1..], 1, &[Some(0)], &obstacles).is_some());
        let both_terrain = [
            shadow,
            ArcInterval {
                centre: SimAngle::from_raw(1_000),
                half: 100,
            },
            wall,
        ];
        assert!(pocket_body(arc, &both_terrain, 1, &[Some(0)], &obstacles).is_none());
    }

    /// Only a settled friend casting its disc's own shadow can seal a pocket: a walking friend
    /// cannot, and neither can a settled one on a small melee ring, whose packing chord already
    /// presumes pursuers press in beside it (the scope prototype P11 was measured on).
    #[test]
    fn only_a_settled_friends_disc_shadow_seals() {
        let friend = |anchored: bool| SteeringObstacle {
            id: EntityId(3),
            pos: SimVec2::ZERO,
            radius: sixty_fourths(24),
            velocity: SimVec2::ZERO,
            owner: PlayerId(0),
            push_priority: 10,
            anchored,
            idle: false,
            settled_on: None,
            resting_on: None,
        };
        let actor_r = sixty_fourths(24);
        let ring = |r_eng: SimScalar, is_melee: bool| TargetSpec {
            id: EntityId(9),
            pos: SimVec2::ZERO,
            pred: SimVec2::ZERO,
            r_eng,
            inner_ring: None,
            is_melee,
            ground: true,
            foundation: false,
        };
        let ranged = ring(sixty_fourths(263), false);
        assert_eq!(seal_tag(&ranged, actor_r, &friend(true), 7), Some(7));
        assert_eq!(seal_tag(&ranged, actor_r, &friend(false), 7), None);
        // A melee ring narrower than twice the radius sum (0.75) packs by the chord.
        let packed = ring(sixty_fourths(80), true);
        assert_eq!(seal_tag(&packed, actor_r, &friend(true), 7), None);
        // A melee ring wide enough for disc shadows seals as a ranged one does.
        let wide = ring(sixty_fourths(200), true);
        assert_eq!(seal_tag(&wide, actor_r, &friend(true), 7), Some(7));
    }
}
