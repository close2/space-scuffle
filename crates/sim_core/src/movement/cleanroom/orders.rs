//! The order bridge of WP-C5: what each unit's current order asks of the clean-room layers,
//! and the group destination spots of a travel order (plan `2026-12-20-cleanroom-movement`
//! WP-C5, Amendment 10; design CR-§3.2; prototype `sim.js` `order()`, `spots()`, `think()`,
//! `goTo()`, `pursue()`).
//!
//! # Responsibility
//! - [`intent_of`] reads a unit's front order: none, Stop or Idle → stand (Stop is consumed); Hold Position → stand,
//!   immovable; `Move` / `AttackMove` → travel to the unit's spot; `AttackTarget` → pursue the
//!   target to weapon range and anchor in range (a target out of reach of every way is given up);
//!   `Follow` → follow the target (WP-C6; the tick decides rest, resume and end by the rules of
//!   the Rust follow order, plan `2026-11-26-follow-order` D-3 to D-5).
//!   Patrol is no order of the simulation: the prototype's patrol (plan Amendment 11 (b) item 5)
//!   is alternating group move orders, which the travel bridge already carries.
//!   A task order (harvest, return, build, construct, load, unload) → its leg, `Entity::task.goal`
//!   (travel alone to it, or stand when the economy set none; WP-C7b, A19-3); a cast or a mode
//!   switch → [`Intent::Cast`], whose approach, facing and start the movement phase's shared
//!   checks decide (`movement::locomotion::shared_gates`, A19-5); every order another phase acts
//!   on (production, research, rally, hangar, creep, morph, warp-in, autocast, channel cancel,
//!   stim, merge) → stand, keeping the order for its phase (A19-6). The match names every
//!   variant (A19-1), so a new order fails to compile until it is classified.
//! - [`assign_travel`] gives each unit of a route group its stopping spot once, when the group's
//!   order first becomes active: the commanded point plus the unit's formation offset when the
//!   group is compact, else a hex-lattice spot round the point (far side filled first), else the
//!   point itself; and the group's arrival radius. The lattice of a spot is that of the unit's
//!   own body: bodies of one size lie 2.2 radii apart whatever else is in the group
//!   (`lay_by_size`). The size whose bodies arrive first lies round the point, each later size
//!   in the free places beside those laid before it, on the side it comes from, so that a late
//!   body does not have to walk through the ones that rest. Air bodies and cliff walkers and jumpers,
//!   which the shared route groups leave out, are assigned together with every body of their
//!   owner given the same order on the same tick; an air body's spot takes no wall test (plan
//!   Amendment 18).
//! - Those spots are where the group would stand on empty ground. When its first unit comes
//!   within [`PLACES_FROM`] of the commanded point, the places become final (`settle_places`): a
//!   unit whose spot a friend holds, one that rests there or is on its way to a final place of
//!   its own, takes a free place at the edge of the crowd instead ([`super::free_places`]), so
//!   nobody walks into a crowd to push it apart. Friends hold places; enemies do not, nor do
//!   friends that are busy with anything but standing.
//! - A unit takes such a place only when it is nearer to its spot than to the unit itself: it then
//!   does most of what it was told. This is weighed once, on the tick of the order. A unit sent a
//!   short way onto its friends would be left standing where it is; it keeps its spot instead, the
//!   spot is final at once, and the friends on it make room ([`super::give_way`]). A spot that
//!   touches the place of a friend that will not make room, one on Hold Position or with a final
//!   place of its own, slides off it by the little that takes before any of this is asked.
//!
//! The rest of layer 2 — retargeting until the first shot, the leash, the melee engagement field
//! and its places, lead pursuit — is `super::intent` (WP-C7): a melee pursuit is turned into a
//! field seek by the tick entry. Follow, ability and economy orders are carried here (WP-C6, WP-C7b).
//!
//! # How it fits
//! World-bound: the tick entry ([`super::tick`]) calls [`assign_travel`] once per tick before any
//! unit decides, then [`intent_of`] per unit. Spots are hashed state (`CleanroomMemory::travel`).
//!
//! # Invariants
//! - A spot is assigned from tick-start positions only and is keyed by the order's route ordinal;
//!   it changes at most once while its order is active, when it becomes final.

use sim_map::fields::{sphere_trace, Trace, WallDistanceField};
use sim_types::{EntityId, SimScalar, SimVec2, UnitOrder};

use super::fixed::CleanroomMathError;
use super::fixed::{
    div_scalar_toward_zero, length, milli, mul_toward_zero, normalize_or_fallback, scale,
    shorter_than, shr_floor,
};
use super::free_places::{free_points, is_held, Holder, Search};
use super::give_way::CLEAR_MARGIN;
use super::memory::TravelGoal;
use super::steer::TravelKind;
use crate::movement::math::MovementMathError;
use crate::world::SimWorld;

/// A travel order ends this near its goal (prototype `stopAt` 0.08).
pub const TRAVEL_STOP: SimScalar = milli(80);

/// A pursuit stops this near the target's centre when it cannot reach weapon range (prototype
/// 0.03): the nearest reachable point.
pub const PURSUIT_STOP: SimScalar = milli(30);

/// Speed added to the remaining distance when braking into a goal, per tick (prototype
/// `+ 0.2` per second).
pub const ARRIVAL_SPEED_PAD: SimScalar = milli(8);

/// How near the commanded point the first unit of a group comes before the group's places become
/// final, world units: about three seconds' walk, near enough that what rests there then still
/// rests there when the group arrives, far enough that no unit has begun to steer round the crowd.
/// An unsourced value.
pub const PLACES_FROM: SimScalar = SimScalar::from_i32(10);

/// How often the spots of a group are parted from firm places and from each other at most
/// (`slide_spots`): a bound on the work, reached only where two firm places leave a gap no body
/// fits into.
const SLIDE_SWEEPS: usize = 24;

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
        /// The weapon it attacks the target with.
        band: WeaponBand,
    },
    /// Follow a unit.
    Follow {
        /// The unit followed.
        target: EntityId,
    },
    /// A task order's current leg (A19-3): travel alone to `goal`, world units, braking to rest
    /// there; stand while the economy has set no leg (`None`).
    Task {
        /// The leg's end, `Entity::task.goal`.
        goal: Option<SimVec2>,
    },
    /// A cast or mode switch at the front (A19-5): the shared checks decide its approach and
    /// start; reaching this intent means they left nothing to do, and the unit stands.
    Cast,
    /// An attack that cannot go on: its target is dead, gone, hidden or unseen
    /// (`SimWorld::is_entity_available_for_combat`), or no weapon of the unit's stance reaches its
    /// plane. The order ends, as the shipped pursuit's `end_attack` ends it, and the next order
    /// decides from the next tick (B-429).
    TargetGone,
}

impl Intent {
    /// Whether the intent walks the unit as the movement phase's `walking_goal` classifies the
    /// order (`Entity::order_walks`): travel, follow, a task leg with a goal and a cast walk; a
    /// pursuit is an attack (its own phase step), and every other intent stands.
    #[must_use]
    pub const fn walks(&self) -> bool {
        match self {
            Self::Travel { .. } | Self::Follow { .. } | Self::Cast => true,
            Self::Task { goal } => goal.is_some(),
            Self::Stand | Self::Hold | Self::Pursue { .. } | Self::TargetGone => false,
        }
    }
}

/// The intent of `id`'s front order (module documentation).
///
/// # Errors
/// A weapon range beyond Q32.32 ([`weapon_band`]).
pub fn intent_of(world: &SimWorld, id: EntityId) -> Result<Intent, MovementMathError> {
    let Some(entity) = world.entities.get(&id) else {
        return Ok(Intent::Stand);
    };
    if entity.waits_for_passengers() {
        return Ok(Intent::Stand);
    }
    Ok(match entity.order_queue.front() {
        // Every order another phase acts on stands and keeps its order for that phase (A19-6).
        None
        | Some(
            UnitOrder::Stop
            | UnitOrder::Idle
            | UnitOrder::UseStim
            | UnitOrder::Produce { .. }
            | UnitOrder::Research { .. }
            | UnitOrder::CancelProduction { .. }
            | UnitOrder::CancelConstruction
            | UnitOrder::SetRally { .. }
            | UnitOrder::HangarBuild
            | UnitOrder::HangarCancelLast
            | UnitOrder::SetHangarAutoBuild { .. }
            | UnitOrder::SetCreepGeneration { .. }
            | UnitOrder::Morph { .. }
            | UnitOrder::CancelMorph
            | UnitOrder::WarpIn { .. }
            | UnitOrder::SetAutocast { .. }
            | UnitOrder::CancelChannel
            | UnitOrder::Merge { .. }
            | UnitOrder::Surrender,
        ) => Intent::Stand,
        Some(UnitOrder::HoldPosition) => Intent::Hold,
        Some(UnitOrder::Move { target }) => Intent::Travel {
            kind: TravelKind::Move,
            target: *target,
        },
        Some(UnitOrder::AttackMove { target }) => Intent::Travel {
            kind: TravelKind::AttackMove,
            target: *target,
        },
        Some(UnitOrder::AttackTarget { target, .. }) => pursuit(world, id, *target)?,
        Some(UnitOrder::Follow { target, .. }) => Intent::Follow { target: *target },
        Some(
            UnitOrder::Harvest { .. }
            | UnitOrder::ReturnCargo
            | UnitOrder::Build { .. }
            | UnitOrder::Construct { .. }
            | UnitOrder::Load { .. }
            | UnitOrder::UnloadAll
            | UnitOrder::UnloadAt { .. }
            | UnitOrder::LoadUnit { .. }
            | UnitOrder::LoadAll,
        ) => Intent::Task {
            goal: entity.task.goal,
        },
        Some(UnitOrder::CastAbility { .. } | UnitOrder::SwitchMode { .. }) => Intent::Cast,
    })
}

/// The weapon a unit attacks one target with, and the centre distances it fires from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponBand {
    /// The weapon's range between body edges, world units: its owner's research and the unit's
    /// statuses applied (`SimWorld::entity_weapon_range`), as acquisition and the weapon step
    /// read it.
    pub range: SimScalar,
    /// The furthest centre distance it fires from: both radii and the range, world units.
    pub reach: SimScalar,
    /// The nearest centre distance it fires from, world units; 0 without a minimum range.
    pub nearest: SimScalar,
    /// Whether it is a melee weapon (5.0.14 `Options Melee`, `WeaponSpec::melee`).
    pub melee: bool,
    /// Whether it stops its unit without deceleration (5.0.14 `NoDeceleration`; plan
    /// `2026-12-03-slowing-and-no-deceleration` D-3).
    pub stops_without_deceleration: bool,
}

/// The weapon band of `id` against `target`: the weapon its stance (siege or mode weapon, else the
/// archetype's) uses on the target's combat plane; `None` when either is missing or no weapon
/// reaches that plane.
///
/// # Errors
/// [`MovementMathError::Unrepresentable`] when the range or the reach overflows, and
/// [`MovementMathError::InvalidDistance`] when research makes the range negative.
pub fn weapon_band(
    world: &SimWorld,
    id: EntityId,
    target: EntityId,
) -> Result<Option<WeaponBand>, MovementMathError> {
    let (Some(unit), Some(other)) = (world.entities.get(&id), world.entities.get(&target)) else {
        return Ok(None);
    };
    let (Ok(arch), Ok(other_arch)) = (
        world.catalog.get(unit.unit_type_id),
        world.catalog.get(other.unit_type_id),
    ) else {
        return Ok(None);
    };
    let plane = other.combat_plane(other_arch);
    let Some(weapon) = arch.weapon_in_stance(plane, unit.stance_weapons(arch)) else {
        return Ok(None);
    };
    let researched = world
        .weapon_research()
        .checked_range(arch, weapon, unit.owner)?;
    let range = unit
        .status_modifiers()
        .weapon_range(researched, weapon.melee);
    if range < SimScalar::ZERO || weapon.min_range < SimScalar::ZERO {
        return Err(MovementMathError::InvalidDistance);
    }
    let radii = arch.collision_radius + other_arch.collision_radius;
    let distance = |edge: SimScalar| {
        radii
            .checked_add(edge)
            .ok_or(MovementMathError::Unrepresentable)
    };
    Ok(Some(WeaponBand {
        range,
        reach: distance(range)?,
        nearest: if weapon.min_range > SimScalar::ZERO {
            distance(weapon.min_range)?
        } else {
            SimScalar::ZERO
        },
        melee: weapon.melee,
        stops_without_deceleration: weapon.stops_without_deceleration,
    }))
}

/// The pursuit of `target` by `id`, or [`Intent::TargetGone`] when the attack cannot go on.
fn pursuit(world: &SimWorld, id: EntityId, target: EntityId) -> Result<Intent, MovementMathError> {
    let Some(unit) = world.entities.get(&id) else {
        return Ok(Intent::Stand);
    };
    if !world.is_entity_available_for_combat(unit.owner, target) {
        return Ok(Intent::TargetGone);
    }
    Ok(
        match (world.entities.get(&target), weapon_band(world, id, target)?) {
            (Some(other), Some(band)) => Intent::Pursue {
                target,
                position: other.position,
                band,
            },
            _ => Intent::TargetGone,
        },
    )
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
    /// Its top speed on the tick of the order, world units per tick; zero when it cannot move.
    speed: SimScalar,
}

/// Gives every unit whose active travel order has no spot yet its spot (module
/// documentation). `walls` are the true walls; `clearance_of` maps a unit to its body radius and
/// terrain clearance in 1/64 world units, `None` as the clearance for an air body, whose spot
/// takes no wall test (plan Amendment 18, A18-2). Returns the units given a spot, in ascending id
/// (the tick reports a snapped goal once, on an order's first query; A19-9). A unit of them whose
/// spot is held and that is not sent far enough to take a free place keeps its spot for good; then
/// the places of every group that has come near its goal become final (module documentation).
///
/// # Errors
/// A [`CleanroomMathError`] for positions beyond the map's range.
pub fn assign_travel(
    world: &mut SimWorld,
    walls: &WallDistanceField,
    clearance_of: impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
) -> Result<Vec<EntityId>, CleanroomMathError> {
    let mut assigned = Vec::new();
    let pending: Vec<EntityId> = world
        .entities
        .values()
        .filter(|e| e.takes_part_in_movement() && needs_spot(e))
        .filter(|e| !world.map.structures().contains_key(&e.id))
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
        let members = group_members(world, id, &clearance_of, needs_spot);
        let goals = spots_for(&members, target, walls)?;
        for ((member, _), (spot, arrival, group)) in members.iter().zip(goals) {
            if let Some(entity) = world.entities.get_mut(&member.id) {
                entity.cleanroom.travel = Some(TravelGoal {
                    ordinal: member.ordinal,
                    spot,
                    arrival,
                    settled: false,
                });
                entity.cleanroom.group = group;
                entity.cleanroom.arrived = false;
                entity.cleanroom.begin_order();
                assigned.push(member.id);
            }
        }
        place_group(world, walls, &clearance_of, (id, target), Placing::Ordered)?;
    }
    assigned.sort_unstable();
    settle_places(world, walls, &clearance_of)?;
    Ok(assigned)
}

/// When a group's places are decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placing {
    /// On the tick of its order: only the units that keep a held spot are placed.
    Ordered,
    /// When its first unit has come near the commanded point: every unit left is placed.
    Near,
}

/// Makes final the places of every group one of whose units has come within [`PLACES_FROM`] of
/// the commanded point: a unit whose spot a friend holds takes a free place, the others keep
/// theirs. One pass over the entities, and for a group that is due one more for the holders and
/// one search of [`super::free_places`].
fn settle_places(
    world: &mut SimWorld,
    walls: &WallDistanceField,
    clearance_of: &impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
) -> Result<(), CleanroomMathError> {
    let due: Vec<(EntityId, SimVec2)> = world
        .entities
        .values()
        .filter(|e| e.takes_part_in_movement() && place_is_open(e))
        .filter_map(|e| Some((e.id, travel_target(world, e.id)?)))
        .filter(|&(id, target)| {
            world
                .entities
                .get(&id)
                .is_some_and(|e| shorter_than(e.position - target, PLACES_FROM))
        })
        .collect();
    for group in due {
        place_group(world, walls, clearance_of, group, Placing::Near)?;
    }
    Ok(())
}

/// Decides places of the group of `id`, sent to `target` (world units), among its units whose
/// place is still open. Their spots first slide off the firm places (`slide_spots`), then the
/// free places for the units whose spots are held are searched ([`super::free_places`]).
/// [`Placing::Near`] makes every unit's place final: the free place, or the spot when it is not
/// held. [`Placing::Ordered`] makes final only the spot of a unit whose free place is no nearer to
/// the spot than to the unit, so that going there would not be most of the ordered way; the
/// friends on a kept spot make room. One pass over the entities for the holders and one search.
fn place_group(
    world: &mut SimWorld,
    walls: &WallDistanceField,
    clearance_of: &impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
    (id, target): (EntityId, SimVec2),
    placing: Placing,
) -> Result<(), CleanroomMathError> {
    let Some(owner) = world.entities.get(&id).filter(|e| place_is_open(e)) else {
        return Ok(());
    };
    let owner = owner.owner;
    let members = group_members(world, id, clearance_of, place_is_open);
    let mut spots: Vec<SimVec2> = members
        .iter()
        .filter_map(|(m, _)| Some(world.entities.get(&m.id)?.cleanroom.travel?.spot))
        .collect();
    if spots.len() != members.len() {
        return Ok(());
    }
    let mut places = spots.clone();
    let mut held = vec![false; members.len()];
    for air in [false, true] {
        if !members.iter().any(|(m, _)| m.air == air) {
            continue;
        }
        let (holders, firm) = holders(world, owner, air, &members, clearance_of);
        slide_spots(&members, &mut spots, air, &firm)?;
        for (k, (m, _)) in members
            .iter()
            .enumerate()
            .filter(|(_, (m, _))| m.air == air)
        {
            places[k] = spots[k];
            held[k] = is_held(spots[k], m.radius, &holders);
        }
        free_spots(&members, &mut places, air, target, &holders, walls)?;
    }
    for (k, (member, _)) in members.iter().enumerate() {
        let most_of_the_way =
            shorter_than(places[k] - spots[k], length(places[k] - member.position));
        let place = match placing {
            Placing::Near => places[k],
            Placing::Ordered if held[k] && !most_of_the_way => spots[k],
            Placing::Ordered => continue,
        };
        let travel = world
            .entities
            .get_mut(&member.id)
            .and_then(|e| e.cleanroom.travel.as_mut());
        if let Some(travel) = travel {
            travel.spot = place;
            travel.settled = true;
        }
    }
    Ok(())
}

/// Whether `entity`'s active order is a travel order whose spot is not final yet.
fn place_is_open(entity: &crate::Entity) -> bool {
    matches!(
        entity.order_queue.front(),
        Some(UnitOrder::Move { .. } | UnitOrder::AttackMove { .. })
    ) && entity
        .cleanroom
        .travel
        .is_some_and(|t| t.ordinal == entity.active_route_ordinal() && !t.settled)
}

/// The places the friends of `owner` outside `members` hold, in the air or on the ground: where
/// a unit without an order or on Hold Position stands, or the place it gave way from and walks
/// back to, and the final place of a unit on its last travel order. Ascending id. With them, the
/// firm ones among them: the places of friends that will not make room, those on Hold Position
/// and those with a final place.
fn holders(
    world: &SimWorld,
    owner: sim_types::PlayerId,
    air: bool,
    members: &[(Member, u32)],
    clearance_of: &impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
) -> (Vec<Holder>, Vec<Holder>) {
    let held = |e: &crate::Entity| match e.order_queue.front() {
        None => Some((e.cleanroom.give_way.post.unwrap_or(e.position), false)),
        Some(UnitOrder::HoldPosition) => Some((e.position, true)),
        Some(UnitOrder::Move { .. } | UnitOrder::AttackMove { .. }) if e.order_queue.len() == 1 => {
            e.cleanroom
                .travel
                .filter(|t| t.settled && t.ordinal == e.active_route_ordinal())
                .map(|t| (t.spot, true))
        }
        _ => None,
    };
    let all: Vec<(Holder, bool)> = world
        .entities
        .values()
        .filter(|e| e.owner == owner && e.takes_part_in_movement())
        .filter(|e| !world.map.structures().contains_key(&e.id))
        .filter(|e| members.binary_search_by_key(&e.id, |(m, _)| m.id).is_err())
        .filter_map(|e| {
            let (at, firm) = held(e)?;
            let (radius, clearance) = clearance_of(world, e.id)?;
            (clearance.is_none() == air).then_some((Holder { at, radius }, firm))
        })
        .collect();
    let firm = all.iter().filter(|(_, firm)| *firm).map(|&(h, _)| h);
    (all.iter().map(|&(h, _)| h).collect(), firm.collect())
}

/// Slides the spots (in `spots`, in member order) of the air or ground members off the places
/// `firm` that they touch, by the little that takes, and a spot moved so off every other spot of
/// the group it now touches, the two by half each. Spots that touch no firm place stay. Fixed
/// order, at most [`SLIDE_SWEEPS`] sweeps.
fn slide_spots(
    members: &[(Member, u32)],
    spots: &mut [SimVec2],
    air: bool,
    firm: &[Holder],
) -> Result<(), CleanroomMathError> {
    if firm.is_empty() {
        return Ok(());
    }
    let layer: Vec<usize> = (0..members.len())
        .filter(|&k| members[k].0.air == air)
        .collect();
    let mut moved = vec![false; members.len()];
    for _ in 0..SLIDE_SWEEPS {
        let mut changed = false;
        for holder in firm {
            for &k in &layer {
                let (member, apart) = (members[k].0, holder.radius + members[k].0.radius);
                let off = spots[k] - holder.at;
                if shorter_than(off, apart) {
                    let lack = apart + CLEAR_MARGIN - length(off);
                    spots[k] += scale(normalize_or_fallback(off, member.id.0), lack)?;
                    (moved[k], changed) = (true, true);
                }
            }
        }
        for (n, &a) in layer.iter().enumerate() {
            for &b in &layer[n + 1..] {
                let apart = members[a].0.radius + members[b].0.radius;
                let off = spots[b] - spots[a];
                if (moved[a] || moved[b]) && shorter_than(off, apart) {
                    let key = members[a].0.id.0 ^ members[b].0.id.0;
                    let lack = apart + CLEAR_MARGIN - length(off);
                    let half = SimScalar::from_raw(lack.raw() / 2);
                    let out = normalize_or_fallback(off, key);
                    spots[a] -= scale(out, half)?;
                    spots[b] += scale(out, lack - half)?;
                    (moved[a], moved[b], changed) = (true, true, true);
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(())
}

/// Moves the spot (in `spots`, in member order) of every air or ground member that one of
/// `holders` holds to a free place round `target`; the spots that are free stay and are held in
/// their turn. When there are fewer free places than such members, every spot stays.
fn free_spots(
    members: &[(Member, u32)],
    spots: &mut [SimVec2],
    air: bool,
    target: SimVec2,
    holders: &[Holder],
    walls: &WallDistanceField,
) -> Result<(), CleanroomMathError> {
    let of_layer = || {
        members
            .iter()
            .zip(spots.iter())
            .filter(move |((m, _), _)| m.air == air)
    };
    let moved: Vec<usize> = (0..members.len())
        .filter(|&k| members[k].0.air == air && is_held(spots[k], members[k].0.radius, holders))
        .collect();
    if moved.is_empty() {
        return Ok(());
    }
    let mut taken = holders.to_vec();
    taken.extend(
        of_layer()
            .filter(|((m, _), &spot)| !is_held(spot, m.radius, holders))
            .map(|((m, _), &spot)| Holder {
                at: spot,
                radius: m.radius,
            }),
    );
    let group: Vec<(Member, u32)> = moved.iter().map(|&k| members[k]).collect();
    let dir = (target - extent(&group).0)
        .normalize()
        .unwrap_or(SimVec2::X_AXIS);
    if let Some(places) = lay_by_size(&group, target, dir, walls, &mut taken)? {
        for (&k, place) in moved.iter().zip(places) {
            spots[k] = place;
        }
    }
    Ok(())
}

/// The mean position (world units) and largest terrain clearance (1/64 world units) of
/// `members`.
fn extent(members: &[(Member, u32)]) -> (SimVec2, i32) {
    let count = i64::try_from(members.len()).unwrap_or(i64::MAX).max(1);
    let mut sum = SimVec2::ZERO;
    for (m, _) in members {
        sum += m.position;
    }
    let centre = SimVec2::new(
        SimScalar::from_raw(sum.x.raw() / count),
        SimScalar::from_raw(sum.y.raw() / count),
    );
    let clearance = members.iter().map(|(m, _)| m.clearance).max().unwrap_or(0);
    (centre, clearance)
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
/// `ready` (still without a spot, or without a final one); for a body the shared route groups leave out ([`routes_alone`]: air and
/// cliff-crossing bodies, plan Amendment 18), every such body of its owner whose identical front
/// order is `ready` on the same tick (given together); else `id` alone. In ascending id.
fn group_members(
    world: &SimWorld,
    id: EntityId,
    clearance_of: &impl Fn(&SimWorld, EntityId) -> Option<(SimScalar, Option<i32>)>,
    ready: fn(&crate::Entity) -> bool,
) -> Vec<(Member, u32)> {
    let member = |mid: EntityId, ordinal: u32| {
        let entity = world.entities.get(&mid)?;
        let (radius, clearance) = clearance_of(world, mid)?;
        let arch = world.catalog.get(entity.unit_type_id).ok()?;
        let research = world.stance_research();
        let stance = research.entity_motion(&world.catalog, entity, arch).ok();
        let speed =
            stance.and_then(|stance| world.effective_move_speed(entity, arch, &stance).ok());
        Some(Member {
            speed: speed.unwrap_or(SimScalar::ZERO),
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
                    && ready(e)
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
                e.takes_part_in_movement() && e.active_route_ordinal() == ordinal && ready(e);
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
    let dir = (target - centre).normalize().unwrap_or(SimVec2::X_AXIS);
    let mut laid = Vec::with_capacity(members.len());
    lay_by_size(members, target, dir, walls, &mut laid)
}

/// A place round `target` for each of `group`, in member order, clear of the bodies on `taken`,
/// which the places join; `None` when one size finds too few. Each body size has its own hex
/// lattice round `target`, 2.2 of its radii wide, so that bodies of one size lie as close as
/// in a group of them alone. The sizes are laid in the order of their arrival
/// ([`sizes_by_arrival`]): the first takes the lattice points nearest `target` when nothing is
/// taken yet, every other the free places beside what is taken ([`free_points`]), on the side
/// its bodies come from; a body that comes late so finds its place without walking through
/// those that rest. Within a size the places are matched column by column across `dir`, the
/// direction of travel ([`match_columns`]). An all-air size takes no wall test (A18-2).
fn lay_by_size(
    group: &[(Member, u32)],
    target: SimVec2,
    dir: SimVec2,
    walls: &WallDistanceField,
    taken: &mut Vec<Holder>,
) -> Result<Option<Vec<SimVec2>>, CleanroomMathError> {
    let mut places = vec![target; group.len()];
    for (radius, index) in sizes_by_arrival(group, target)? {
        let size: Vec<(Member, u32)> = index.iter().map(|&k| group[k]).collect();
        let (centre, clearance) = extent(&size);
        let walls = (!size.iter().all(|(m, _)| m.air)).then_some(walls);
        let spacing = mul_toward_zero(radius, milli(2200))?;
        let points = if taken.is_empty() {
            open_lattice_points(target, spacing, size.len(), walls, clearance)?
        } else {
            let search = Search {
                target,
                spacing,
                radius,
                toward: (centre - target).normalize().unwrap_or(SimVec2::ZERO),
                walls: walls.map(|walls| (walls, clearance)),
            };
            free_points(&search, taken, size.len())?
        };
        if points.len() < size.len() {
            return Ok(None);
        }
        taken.extend(points.iter().map(|&at| Holder { at, radius }));
        for (k, place) in index
            .into_iter()
            .zip(match_columns(&size, points, target, dir))
        {
            places[k] = place;
        }
    }
    Ok(Some(places))
}

/// A way that takes longer than any on a map, in the unit of [`sizes_by_arrival`]: a body
/// that cannot move.
const NEVER: i64 = i64::MAX / 65_536;

/// The body sizes of `group`: each distinct radius (world units) with the indices of its
/// members, in the order in which the sizes reach `target`. A size's time is the mean over its
/// bodies of the straight way over the top speed (1/65536 tick); of two sizes that come
/// together the larger is first.
fn sizes_by_arrival(
    group: &[(Member, u32)],
    target: SimVec2,
) -> Result<Vec<(SimScalar, Vec<usize>)>, CleanroomMathError> {
    let mut radii: Vec<SimScalar> = group.iter().map(|(m, _)| m.radius).collect();
    radii.sort_unstable_by(|a, b| b.cmp(a));
    radii.dedup();
    let mut sizes = Vec::with_capacity(radii.len());
    for radius in radii {
        let index: Vec<usize> = (0..group.len())
            .filter(|&k| group[k].0.radius == radius)
            .collect();
        let mut sum = 0i64;
        for &k in &index {
            let member = group[k].0;
            let ticks = if member.speed > SimScalar::ZERO {
                let way = length(member.position - target);
                shr_floor(div_scalar_toward_zero(way, member.speed)?.raw(), 16).min(NEVER)
            } else {
                NEVER
            };
            sum = sum.saturating_add(ticks);
        }
        let count = i64::try_from(index.len()).unwrap_or(i64::MAX).max(1);
        sizes.push((sum / count, radius, index));
    }
    // Stable: the radii are in descending order.
    sizes.sort_by_key(|&(ticks, _, _)| ticks);
    Ok(sizes
        .into_iter()
        .map(|(_, radius, index)| (radius, index))
        .collect())
}

/// Gives each of `members` one of as many `points` round `target`, column by column across the
/// direction of travel `dir` (a unit vector), the far side filled first (prototype `spots()`).
/// The result is in member order. World units.
fn match_columns(
    members: &[(Member, u32)],
    points: Vec<SimVec2>,
    target: SimVec2,
    dir: SimVec2,
) -> Vec<SimVec2> {
    let n = members.len();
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
    out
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
/// each clear of walls by `clearance + 0.1` and reachable from `target` by a disc of
/// `clearance` (1/64 world units; the largest among the bodies laid on them); every point
/// when `walls` is `None` (an all-air size).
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
    use crate::test_support::world;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{
        AttackOrigin, AutocastKey, FollowKind, ModeDirection, MoverType, PlayerId, RallyTarget,
        ResourceNodeId, UnitTypeId,
    };

    /// Plan Amendment 19, A19-1 and O-1: every order is classified, none is unsupported, and the
    /// clean-room intent walks exactly when the movement phase's `walking_goal` walks the unit
    /// (`Entity::order_walks`), with and without a task leg. `intent_of`'s match names every
    /// variant, so a new order fails to compile there until it is classified; this list
    /// mirrors `entity.rs`'s `every_order_walks_as_the_movement_phase_classifies_it`.
    #[test]
    fn every_order_walks_under_cleanroom_as_the_movement_phase_classifies_it(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = world(map, 3);
        let kind = world
            .catalog
            .archetypes()
            .find(|arch| {
                arch.default_locomotion.mover_type == MoverType::Ground
                    && arch.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|arch| arch.unit_type_id)
            .ok_or("the shipped catalog has a mobile ground unit")?;
        let unit = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(8, 8))?;
        let point = SimVec2::from_i32(4, 4);
        let other = EntityId(99);
        let orders = [
            UnitOrder::Idle,
            UnitOrder::Move { target: point },
            UnitOrder::AttackMove { target: point },
            UnitOrder::AttackTarget {
                target: other,
                origin: AttackOrigin::Explicit,
            },
            UnitOrder::HoldPosition,
            UnitOrder::Stop,
            UnitOrder::UseStim,
            UnitOrder::Produce {
                unit_type: UnitTypeId(0),
            },
            UnitOrder::Harvest {
                target: ResourceNodeId(0),
            },
            UnitOrder::ReturnCargo,
            UnitOrder::Build {
                structure_type: UnitTypeId(0),
                cell_x: 2,
                cell_y: 2,
            },
            UnitOrder::Construct { foundation: other },
            UnitOrder::CastAbility {
                ability_index: 0,
                target_pos: Some(point),
                target_entity: None,
            },
            UnitOrder::SwitchMode {
                ability_index: 0,
                direction: ModeDirection::Enter,
                target: None,
            },
            UnitOrder::CancelConstruction,
            UnitOrder::Research { upgrade: 0 },
            UnitOrder::CancelProduction { job_index: 0 },
            UnitOrder::Load { carrier: other },
            UnitOrder::UnloadAll,
            UnitOrder::UnloadAt { target: point },
            UnitOrder::LoadAll,
            UnitOrder::SetRally {
                target: RallyTarget::Point(point),
                slot: None,
            },
            UnitOrder::Follow {
                target: other,
                kind: FollowKind::Move,
            },
            UnitOrder::HangarBuild,
            UnitOrder::HangarCancelLast,
            UnitOrder::SetHangarAutoBuild { enabled: false },
            UnitOrder::LoadUnit { passenger: other },
            UnitOrder::SetCreepGeneration { on: true },
            UnitOrder::Morph {
                into: UnitTypeId(0),
            },
            UnitOrder::CancelMorph,
            UnitOrder::SetAutocast {
                ability: AutocastKey::AttackDash,
                on: true,
            },
            UnitOrder::WarpIn {
                product: UnitTypeId(0),
                point,
            },
            UnitOrder::CancelChannel,
            UnitOrder::Merge { partner: None },
        ];
        for order in orders {
            for task_goal in [false, true] {
                let entity = world.entities.get_mut(&unit).ok_or("unit")?;
                entity.order_queue = [order.clone()].into_iter().collect();
                entity.task.goal = task_goal.then_some(point);
                let walks = entity.order_walks();
                let intent = intent_of(&world, unit)?;
                assert_eq!(intent.walks(), walks, "{order:?}, task goal {task_goal}");
            }
        }
        Ok(())
    }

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

    /// A ground body of `radius` and top speed `speed` (thousandths) at (`x`, `y`).
    fn body(id: u32, (x, y): (i32, i32), radius: u32, speed: u32) -> (Member, u32) {
        let member = Member {
            id: EntityId(id),
            ordinal: 0,
            position: SimVec2::from_i32(x, y),
            radius: milli(radius),
            clearance: 24,
            air: false,
            speed: milli(speed),
        };
        (member, 0)
    }

    fn open_ground() -> Result<WallDistanceField, Box<dyn std::error::Error>> {
        let lattice = sim_map::fields::FineLattice::with_points(161, 161)?;
        Ok(WallDistanceField::build(&sim_map::fields::WallMask::open(
            lattice,
        )))
    }

    /// Twelve small bodies that come from the west, in two rows.
    fn small_bodies() -> Vec<(Member, u32)> {
        (0..12)
            .map(|k| {
                body(
                    k,
                    (
                        4 + i32::try_from(k / 2).unwrap_or(0),
                        19 + i32::try_from(k % 2).unwrap_or(0),
                    ),
                    375,
                    200,
                )
            })
            .collect()
    }

    #[test]
    fn sizes_are_laid_in_the_order_of_their_arrival() -> Result<(), CleanroomMathError> {
        let target = SimVec2::from_i32(20, 20);
        let order = |group: &[(Member, u32)]| -> Result<Vec<SimScalar>, CleanroomMathError> {
            let sizes = sizes_by_arrival(group, target)?;
            Ok(sizes.into_iter().map(|(radius, _)| radius).collect())
        };
        // 10 away at 0.2 a tick is there before 5 away at 0.05 a tick.
        let fast_far = [body(1, (10, 20), 375, 200), body(2, (15, 20), 875, 50)];
        assert_eq!(order(&fast_far)?, [milli(375), milli(875)]);
        let slow_near = [body(1, (15, 20), 375, 50), body(2, (10, 20), 875, 200)];
        assert_eq!(order(&slow_near)?, [milli(875), milli(375)]);
        // Together: the larger first. A body that cannot move: last.
        let together = [body(1, (10, 20), 375, 200), body(2, (10, 20), 875, 200)];
        assert_eq!(order(&together)?, [milli(875), milli(375)]);
        let stuck = [body(1, (19, 20), 875, 0), body(2, (2, 20), 375, 10)];
        assert_eq!(order(&stuck)?, [milli(375), milli(875)]);
        // One index list a size, every member in exactly one.
        let mixed = [fast_far[0], fast_far[1], body(3, (11, 20), 375, 200)];
        let sizes = sizes_by_arrival(&mixed, target)?;
        assert_eq!(sizes, [(milli(375), vec![0, 2]), (milli(875), vec![1])]);
        Ok(())
    }

    /// The fault of playtest 6: one big body in a group no longer spreads the small ones. They
    /// get the very places they get alone; the big bodies, which come later, lie beside them
    /// on the side they come from, and no two places overlap.
    #[test]
    fn small_bodies_keep_their_places_when_big_ones_come_with_them(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let walls = open_ground()?;
        let target = SimVec2::from_i32(20, 20);
        let centre = SimVec2::from_i32(6, 20);
        let alone = hex_spots(&small_bodies(), target, centre, &walls)?.ok_or("no places")?;
        // Bodies of one size: the lattice points nearest the point, 2.2 radii apart.
        assert!(alone.contains(&target));
        assert!(alone.iter().all(|&p| shorter_than(p - target, milli(1650))));
        let mut group = small_bodies();
        group.push(body(20, (1, 18), 875, 50));
        group.push(body(21, (1, 22), 875, 50));
        group.push(body(22, (2, 20), 500, 100));
        let places = hex_spots(&group, target, centre, &walls)?.ok_or("no places")?;
        let mut small: Vec<SimVec2> = places[..12].to_vec();
        let mut expected = alone.clone();
        small.sort_unstable_by_key(|p| (p.x, p.y));
        expected.sort_unstable_by_key(|p| (p.x, p.y));
        assert_eq!(small, expected);
        for (a, (first, _)) in group.iter().enumerate() {
            for (b, (second, _)) in group.iter().enumerate().skip(a + 1) {
                let apart = first.radius + second.radius;
                assert!(
                    !shorter_than(places[a] - places[b], apart),
                    "the places of {a} and {b} overlap: {:?} {:?}",
                    places[a],
                    places[b]
                );
            }
        }
        for late in &places[12..] {
            assert!(
                late.x < target.x,
                "a late body lies at {late:?}, beyond the point"
            );
            assert!(shorter_than(*late - target, SimScalar::from_i32(5)));
        }
        Ok(())
    }
}
