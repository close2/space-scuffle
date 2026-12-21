//! The order bridge of WP-C5: what each unit's current order asks of the clean-room layers,
//! and the group destination spots of a travel order (plan `2026-12-20-cleanroom-movement`
//! WP-C5, Amendment 10; design CR-§3.2; prototype `sim.js` `order()`, `spots()`, `think()`,
//! `goTo()`, `pursue()`).
//!
//! # Responsibility
//! - [`intent_of`] reads a unit's front order: none, Stop or Idle → stand (Stop is consumed); Hold Position → stand,
//!   immovable; `Move` / `AttackMove` → travel to the unit's spot; `AttackTarget` → pursue the
//!   target to weapon range, anchor in range, or wait latched at the nearest reachable point;
//!   `Follow` → follow the target (WP-C6; the tick decides rest, resume and end by the rules of
//!   the Rust follow order, plan `2026-11-26-follow-order` D-3 to D-5).
//!   Patrol is no order of the simulation: the prototype's patrol (plan Amendment 11 (b) item 5)
//!   is alternating group move orders, which the travel bridge already carries.
//!   Every other order is not built under `Cleanroom` yet and is answered with an explicit
//!   [`Intent::Unsupported`] (reported, never silently dropped or handled by another pipeline).
//! - [`assign_travel`] gives each unit of a route group its stopping spot once, when the group's
//!   order first becomes active: the commanded point plus the unit's formation offset when the
//!   group is compact, else a hex-lattice spot round the point (far side filled first), else the
//!   point itself; and the group's arrival radius. Air bodies and cliff walkers and jumpers,
//!   which the shared route groups leave out, are assigned together with every body of their
//!   owner given the same order on the same tick; an air body's spot takes no wall test (plan
//!   Amendment 18).
//!
//! The rest of layer 2 — retargeting until the first shot, the leash, the melee engagement field
//! and its places, lead pursuit — is `super::intent` (WP-C7): a melee pursuit is turned into a
//! field seek by the tick entry. Follow is carried here (WP-C6, plan Amendment 13, A13-3); ability
//! and economy orders are WP-C7b (plan Amendment 15, A15-10).
//!
//! # How it fits
//! World-bound: the tick entry ([`super::tick`]) calls [`assign_travel`] once per tick before any
//! unit decides, then [`intent_of`] per unit. Spots are hashed state (`CleanroomMemory::travel`).
//!
//! # Invariants
//! - A spot is assigned from tick-start positions only and never changes while its order is
//!   active; it is keyed by the order's route ordinal.

use sim_map::fields::{sphere_trace, Trace, WallDistanceField};
use sim_types::{EntityId, SimScalar, SimVec2, UnitOrder};

use super::fixed::{length, milli, mul_toward_zero, CleanroomMathError};
use super::memory::TravelGoal;
use super::steer::TravelKind;
use crate::world::SimWorld;

/// A travel order ends this near its goal (prototype `stopAt` 0.08).
pub const TRAVEL_STOP: SimScalar = milli(80);

/// A pursuit stops this near the target's centre when it cannot reach weapon range (prototype
/// 0.03): the nearest reachable point.
pub const PURSUIT_STOP: SimScalar = milli(30);

/// Speed added to the remaining distance when braking into a goal, per tick (prototype
/// `+ 0.2` per second).
pub const ARRIVAL_SPEED_PAD: SimScalar = milli(8);

/// Tolerance of the in-range test while anchored and while approaching (prototype 0.12 and
/// 0.02).
pub const RANGE_SLACK_ANCHORED: SimScalar = milli(120);
/// See [`RANGE_SLACK_ANCHORED`].
pub const RANGE_SLACK_APPROACH: SimScalar = milli(20);

/// What a unit's order asks of the layers this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Stand: no order, Stop or Idle.
    Stand,
    /// Stand on Hold Position (immovable).
    Hold,
    /// Travel to a point.
    Travel {
        /// `Move` or `AttackMove`.
        kind: TravelKind,
        /// The commanded point (the group's field goal).
        target: SimVec2,
    },
    /// Pursue a live target.
    Pursue {
        /// The target.
        target: EntityId,
        /// Its position at the start of the tick.
        position: SimVec2,
        /// The centre distance at which the weapon reaches it (both radii and the range).
        reach: SimScalar,
    },
    /// Follow a unit.
    Follow {
        /// The unit followed.
        target: EntityId,
    },
    /// The order is not built under `Cleanroom` yet (its work package).
    Unsupported(&'static str),
}

/// The intent of `id`'s front order (module documentation).
#[must_use]
pub fn intent_of(world: &SimWorld, id: EntityId) -> Intent {
    let Some(entity) = world.entities.get(&id) else {
        return Intent::Stand;
    };
    match entity.order_queue.front() {
        None | Some(UnitOrder::Stop | UnitOrder::Idle) => Intent::Stand,
        Some(UnitOrder::HoldPosition) => Intent::Hold,
        Some(UnitOrder::Move { target }) => Intent::Travel {
            kind: TravelKind::Move,
            target: *target,
        },
        Some(UnitOrder::AttackMove { target }) => Intent::Travel {
            kind: TravelKind::AttackMove,
            target: *target,
        },
        Some(UnitOrder::AttackTarget { target, .. }) => pursuit(world, id, *target),
        Some(UnitOrder::Follow { target, .. }) => Intent::Follow { target: *target },
        Some(_) => Intent::Unsupported("WP-C7b"),
    }
}

/// The pursuit of `target` by `id`, or [`Intent::Stand`] when the target is gone.
fn pursuit(world: &SimWorld, id: EntityId, target: EntityId) -> Intent {
    let (Some(unit), Some(other)) = (
        world.entities.get(&id),
        world.entities.get(&target).filter(|e| e.is_alive()),
    ) else {
        return Intent::Stand;
    };
    let (Ok(arch), Ok(other_arch)) = (
        world.catalog.get(unit.unit_type_id),
        world.catalog.get(other.unit_type_id),
    ) else {
        return Intent::Stand;
    };
    let range = arch
        .weapon
        .as_ref()
        .map_or(SimScalar::ZERO, |w| w.max_range);
    Intent::Pursue {
        target,
        position: other.position,
        reach: arch.collision_radius + other_arch.collision_radius + range,
    }
}

/// One member of a group whose spot is being assigned.
#[derive(Debug, Clone, Copy)]
struct Member {
    id: EntityId,
    ordinal: u32,
    position: SimVec2,
    radius: SimScalar,
    clearance: i32,
    /// An air body: its spot takes no wall test (plan Amendment 18, A18-2).
    air: bool,
}

/// Gives every unit whose active travel order has no spot yet its spot (module
/// documentation). `walls` are the true walls; `clearance_of` maps a unit to its body radius and
/// terrain clearance in 1/64 world units, `None` as the clearance for an air body, whose spot
/// takes no wall test (plan Amendment 18, A18-2).
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range.
pub fn assign_travel(
    world: &mut SimWorld,
    walls: &WallDistanceField,
    clearance_of: impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
) -> Result<(), CleanroomMathError> {
    let pending: Vec<EntityId> = world
        .entities
        .values()
        .filter(|e| e.takes_part_in_movement() && needs_spot(e))
        .map(|e| e.id)
        .collect();
    for id in pending {
        let still_pending = world.entities.get(&id).is_some_and(needs_spot);
        if !still_pending {
            continue;
        }
        let Some(target) = travel_target(world, id) else {
            continue;
        };
        let members = group_members(world, id, &clearance_of);
        let goals = spots_for(&members, target, walls)?;
        for ((member, _), (spot, arrival, group)) in members.iter().zip(goals) {
            if let Some(entity) = world.entities.get_mut(&member.id) {
                entity.cleanroom.travel = Some(TravelGoal {
                    ordinal: member.ordinal,
                    spot,
                    arrival,
                });
                entity.cleanroom.group = group;
                entity.cleanroom.arrived = false;
            }
        }
    }
    Ok(())
}

/// Whether `entity`'s active order is a travel order without a spot for it.
fn needs_spot(entity: &crate::Entity) -> bool {
    matches!(
        entity.order_queue.front(),
        Some(UnitOrder::Move { .. } | UnitOrder::AttackMove { .. })
    ) && entity
        .cleanroom
        .travel
        .is_none_or(|t| t.ordinal != entity.active_route_ordinal())
}

fn travel_target(world: &SimWorld, id: EntityId) -> Option<SimVec2> {
    match world.entities.get(&id)?.order_queue.front()? {
        UnitOrder::Move { target } | UnitOrder::AttackMove { target } => Some(*target),
        _ => None,
    }
}

/// The members to assign together: `id`'s route group members whose group order is active and
/// still without a spot; for a body the shared route groups leave out ([`routes_alone`]: air and
/// cliff-crossing bodies, plan Amendment 18), every such body of its owner whose identical front
/// order is waiting for a spot on the same tick (given together); else `id` alone. In ascending
/// id.
fn group_members(
    world: &SimWorld,
    id: EntityId,
    clearance_of: &impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
) -> Vec<(Member, u32)> {
    let member = |mid: EntityId, ordinal: u32| {
        let entity = world.entities.get(&mid)?;
        let (radius, clearance) = clearance_of(world, mid)?;
        Some(Member {
            id: mid,
            ordinal,
            position: entity.position,
            radius,
            clearance: clearance.unwrap_or(0),
            air: clearance.is_none(),
        })
    };
    let Some(entity) = world.entities.get(&id) else {
        return Vec::new();
    };
    let active = entity.active_route_ordinal();
    let group = world
        .route_groups()
        .iter()
        .find(|g| g.ordinal_of(id) == Some(active));
    let Some(group) = group else {
        if !routes_alone(world, entity) {
            return member(id, active).map_or_else(Vec::new, |m| vec![(m, 0)]);
        }
        let order = entity.order_queue.front();
        return world
            .entities
            .values()
            .filter(|e| {
                e.owner == entity.owner
                    && e.takes_part_in_movement()
                    && needs_spot(e)
                    && e.order_queue.front() == order
                    && routes_alone(world, e)
            })
            .filter_map(|e| member(e.id, e.active_route_ordinal()))
            .map(|m| (m, 0))
            .collect();
    };
    group
        .members
        .iter()
        .filter_map(|&(mid, ordinal)| {
            let e = world.entities.get(&mid)?;
            let ready =
                e.takes_part_in_movement() && e.active_route_ordinal() == ordinal && needs_spot(e);
            ready.then(|| member(mid, ordinal)).flatten()
        })
        .map(|m| (m, group.id.0))
        .collect()
}

/// Whether the shared route groups leave `entity` out (`movement::groups`: only ground bodies
/// that route in the ground class join one): an air body or a cliff walker or jumper.
fn routes_alone(world: &SimWorld, entity: &crate::Entity) -> bool {
    crate::movement::MotionPolicy::resolve(
        &world.catalog,
        &world.map,
        world.stance_research(),
        entity,
    )
    .is_ok_and(|p| p.layer == crate::movement::MovementLayer::Air || !p.route_class.is_ground())
}

/// The spot, arrival radius and group of each member (prototype `order()` and `spots()`).
fn spots_for(
    members: &[(Member, u32)],
    target: SimVec2,
    walls: &WallDistanceField,
) -> Result<Vec<(SimVec2, SimScalar, u32)>, CleanroomMathError> {
    let n = members.len();
    let count = i32::try_from(n).unwrap_or(i32::MAX).max(1);
    let root_n = SimScalar::from_i32(count).sqrt().unwrap_or(SimScalar::ONE);
    let mut centre = SimVec2::ZERO;
    let mut radius_sum = SimScalar::ZERO;
    for (m, _) in members {
        centre += m.position;
        radius_sum += m.radius;
    }
    let centre = SimVec2::new(
        SimScalar::from_raw(centre.x.raw() / i64::from(count)),
        SimScalar::from_raw(centre.y.raw() / i64::from(count)),
    );
    let mean_radius = SimScalar::from_raw(radius_sum.raw() / i64::from(count));
    let arrival =
        mul_toward_zero(mul_toward_zero(mean_radius, root_n)?, milli(1400))? + SimScalar::HALF;
    let spread = members
        .iter()
        .map(|(m, _)| length(m.position - centre))
        .max()
        .unwrap_or(SimScalar::ZERO);
    let keep = n > 1 && spread < milli(2200) + mul_toward_zero(milli(450), root_n)?;
    let mut out: Vec<(SimVec2, SimScalar, u32)> =
        members.iter().map(|(_, g)| (target, arrival, *g)).collect();
    if keep {
        for ((m, _), slot) in members.iter().zip(out.iter_mut()) {
            let offset = target + (m.position - centre);
            let open = m.air
                || (walls.sample(offset) > m.clearance + 6
                    && clear(walls, target, offset, m.clearance));
            if open {
                slot.0 = offset;
            }
        }
    } else if n > 1 {
        if let Some(spots) = hex_spots(members, target, centre, walls)? {
            for (slot, spot) in out.iter_mut().zip(spots) {
                slot.0 = spot;
            }
        }
    }
    Ok(out)
}

/// Whether a disc of `clearance` fits from `from` to `to` on `walls`.
fn clear(walls: &WallDistanceField, from: SimVec2, to: SimVec2, clearance: i32) -> bool {
    sphere_trace(walls, from, to, clearance) == Trace::Clear
}

/// Distinct hex-lattice spots round `target` for a group that is not compact, matched to the
/// members column by column (prototype `spots()`); `None` when too few spots are open. The
/// result is in member order.
fn hex_spots(
    members: &[(Member, u32)],
    target: SimVec2,
    centre: SimVec2,
    walls: &WallDistanceField,
) -> Result<Option<Vec<SimVec2>>, CleanroomMathError> {
    let n = members.len();
    let largest = members
        .iter()
        .map(|(m, _)| m.radius)
        .max()
        .unwrap_or(SimScalar::ZERO);
    let clearance = members.iter().map(|(m, _)| m.clearance).max().unwrap_or(0);
    let spacing = mul_toward_zero(largest, milli(2200))?;
    // An all-air group's spots take no wall test (A18-2); a mixed group's do, for its ground
    // members.
    let walls = (!members.iter().all(|(m, _)| m.air)).then_some(walls);
    let points = open_lattice_points(target, spacing, n, walls, clearance)?;
    if points.len() < n {
        return Ok(None);
    }
    let dir = (target - centre).normalize().unwrap_or(SimVec2::X_AXIS);
    let lat = |p: SimVec2| dir.cross_2d(p - target);
    let alo = |p: SimVec2| (p - target).dot(dir);
    let mut units: Vec<usize> = (0..n).collect();
    units.sort_by_key(|&i| (lat(members[i].0.position), members[i].0.id));
    let mut spots = points;
    spots.sort_by_key(|&p| (lat(p), alo(p)));
    let columns = isqrt_round(n).max(1);
    let per = n.div_ceil(columns);
    let mut out = vec![target; n];
    for start in (0..n).step_by(per.max(1)) {
        let end = (start + per).min(n);
        let mut uu: Vec<usize> = units[start..end].to_vec();
        uu.sort_by_key(|&i| (-alo(members[i].0.position), members[i].0.id));
        let mut ss: Vec<SimVec2> = spots[start..end].to_vec();
        ss.sort_by_key(|&p| -alo(p));
        for (&i, &spot) in uu.iter().zip(&ss) {
            out[i] = spot;
        }
    }
    Ok(Some(out))
}

/// `round(√n)` for a member count.
fn isqrt_round(n: usize) -> usize {
    let mut r = 0usize;
    while (r + 1) * (r + 1) <= n {
        r += 1;
    }
    // r ≤ √n < r + 1; round up when n ≥ (r + ½)² = r² + r + ¼.
    if n > r * r + r {
        r + 1
    } else {
        r
    }
}

/// The first `n` open hex-lattice points round `target`, nearest first (ties by x, then y),
/// each clear of walls by `clearance + 0.1` and reachable from `target` by a disc of the
/// largest member's clearance; every point when `walls` is `None` (an all-air group).
fn open_lattice_points(
    target: SimVec2,
    spacing: SimScalar,
    n: usize,
    walls: Option<&WallDistanceField>,
    clearance: i32,
) -> Result<Vec<SimVec2>, CleanroomMathError> {
    let span = i32::try_from(isqrt_ceil(n) + 3).unwrap_or(i32::MAX);
    let row = mul_toward_zero(spacing, milli(866))?;
    let mut candidates: Vec<(SimScalar, SimScalar, SimScalar)> = Vec::new();
    for j in -span..=span {
        for i in -span..=span {
            let shift = if j & 1 == 1 {
                SimScalar::HALF
            } else {
                SimScalar::ZERO
            };
            let x = target.x + mul_toward_zero(SimScalar::from_i32(i) + shift, spacing)?;
            let y = target.y + mul_toward_zero(SimScalar::from_i32(j), row)?;
            let d = SimVec2::new(x, y) - target;
            candidates.push((d.length_sq(), x, y));
        }
    }
    candidates.sort_unstable();
    let mut out = Vec::with_capacity(n);
    for (_, x, y) in candidates {
        if out.len() >= n {
            break;
        }
        let p = SimVec2::new(x, y);
        let open = walls.is_none_or(|walls| {
            walls.sample(p) > clearance + 6 && clear(walls, target, p, clearance)
        });
        if open {
            out.push(p);
        }
    }
    Ok(out)
}

/// `⌈√n⌉` for a member count.
fn isqrt_ceil(n: usize) -> usize {
    let mut r = 0usize;
    while r * r < n {
        r += 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_roots_round_as_the_prototype() {
        assert_eq!(isqrt_round(1), 1);
        assert_eq!(isqrt_round(2), 1);
        assert_eq!(isqrt_round(3), 2);
        assert_eq!(isqrt_round(40), 6);
        assert_eq!(isqrt_round(42), 6);
        assert_eq!(isqrt_round(43), 7);
        assert_eq!(isqrt_ceil(1), 1);
        assert_eq!(isqrt_ceil(40), 7);
        assert_eq!(isqrt_ceil(49), 7);
    }
}
