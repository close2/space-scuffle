//! Layer 2's world-bound half (plan `2026-12-20-cleanroom-movement` WP-C7, Amendment 15; design
//! CR-§3.2; prototype `sim.js` `think()`, `pursue()`, `seek()`, `pursue2()`, `meleeFields()`).
//!
//! # Responsibility
//! - [`Engagement`] keeps the melee engagement fields ([`super::engagement`]) between ticks, one
//!   per **seek key** (player, unit type, and the target of an explicit attack, or of a chase
//!   whose unit has just abandoned another target by its leash (A25-3), or "any" for an
//!   acquired one) and front ([`super::fronts`]: units too far apart for one window), rebuilt every [`FIELD_PERIOD_TICKS`] or after [`FIELD_STALE_TICKS`] when
//!   someone anchored, released or died, or a target moved. A rebuild runs one assignment round
//!   per tick while the previous field stays in use ([`Engagement::maintain`]).
//! - [`seek`] decides a melee unit's tick from its field: walk down the field to its place
//!   (aiming at the place on the target's predicted position, lead ≤ 1 s, once the line is
//!   clear), anchor when in range and near an attack place ([`PLACE_REACHED`]), stand on a standing place,
//!   or, with no place yet, queue: walk toward the target and stop behind the first body in the
//!   way (the tick entry's approach). The unit's target becomes the target
//!   its place belongs to.
//! - The leash (an acquired chase ends 21 units, `pursuit.acquire_leash_radius`, from where it
//!   began) is applied by the tick entry when it writes the decision back.
//!
//! Target choice itself (nearest enemy in acquisition range, retargeting until the first shot)
//! is the shared acquisition's (`target_acquisition`, its `Cleanroom` rule); a melee unit's
//! acquired target is then replaced by its place's target here.
//!
//! # The fields are not hashed (A15-3)
//! Like the route layer (A10-3), the fields, the ring phases and the tickets are a deterministic
//! function of the hashed history, advanced once per tick; the hashed memory records each unit's
//! assigned place (`CleanroomMemory::place`).
//!
//! # Invariants
//! - A place belongs only to an enemy the units may acquire (`SimWorld::may_acquire`), or to the
//!   explicit target: never to one their player cannot see. Those of the highest attack priority
//!   in a unit's scan range are offered to it first. A target that passes through units (a
//!   harvesting worker) gets places too; only bodies the seekers collide with take them away.
//! - Keys, fronts, seekers, targets and bodies are visited in ascending order; no float, no clock.
//! - A field never outlives a tick without seekers.

use std::collections::BTreeMap;

use sim_map::fields::{RadiusClass, RadiusClasses, WallDistanceField};
use sim_types::{
    CollisionClass, EntityId, MoverType, PlayerId, SimAngle, SimScalar, SimVec2, UnitOrder,
    UnitTypeId,
};

use super::barred::met_attributes;
use super::barrier::Barrier;
use super::engagement::{
    half_width, ring_radius, AnchoredArc, EngagementField, FieldInput, FieldTarget, HardBody,
    Seeker, FIELD_PERIOD_TICKS, FIELD_STALE_TICKS, MAX_WINDOW_SIDE, TARGET_REACH, WINDOW_MARGIN,
};
use super::fixed::{length, milli, mul_toward_zero, normalize_or_fallback};
use super::fronts::{self, FrontSpan};
use super::memory::CleanroomMode;
use super::openings::{self, Duty, FiringRing, Standing, Waiter};
use super::orders::weapon_band;
use super::route::RouteLayer;
use super::snapshot::{CleanroomSnapshot, SnapshotBody};
use super::CleanroomError;
use crate::world::SimWorld;

/// A melee unit anchors on its attack place within this distance (prototype 0.2) plus half its
/// weapon's range, world units: the ring of places lies at half the range, and a unit on either
/// side of it strikes as well. Without the range's share an ultralisk (range 1) whose target had
/// come closer than the ring walked backwards to its place, its hull turned away, and hardly ever
/// swung (B-444).
pub const PLACE_REACHED: SimScalar = milli(200);

/// A unit waiting on a standing place keeps waiting within this distance of it while its target
/// stands (prototype 0.7), world units.
pub const STANDING_KEPT: SimScalar = milli(700);

/// A target slower than this counts as standing (prototype 0.3 per second), world units per tick.
pub const TARGET_STANDING_SPEED: SimScalar = milli(12);

/// A seeker stalled this many ticks next to its attack place anchors where it is (prototype 8).
pub const ANCHOR_STALL_TICKS: u16 = 8;

/// A seeker stalled this many ticks next to its standing place stands there (prototype 6).
pub const STANDING_STALL_TICKS: u16 = 6;

/// The lead horizon of the final approach (prototype `lead` 1 s, plan §5.2 `LEAD_TICKS`), ticks.
pub const LEAD_TICKS: i64 = 25;

/// A unit waiting behind the friends at the nearest reachable point to an explicit target counts
/// as stalled within this distance of that point (prototype 8), world units.
pub const QUEUE_KEPT: SimScalar = SimScalar::from_i32(8);

/// How far inside its weapon's reach an anchoring seeker must stand (the prototype's 0.02
/// approach slack, moved inside the band, B-443): the weapon's band is exact, so a seeker
/// anchored beyond it would never strike. World units.
pub const ANCHOR_SLACK: SimScalar = milli(20);

/// Which field a seeker uses (module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SeekKey {
    /// The seekers' player.
    pub owner: PlayerId,
    /// Their unit type.
    pub unit_type: UnitTypeId,
    /// The target of an explicit attack, of an attack on a structure, or of an acquired chase
    /// while its unit's leash abandonment lasts (A25-3); `None` for other acquired chases (every enemy near).
    pub target: Option<EntityId>,
}

/// One key's fields.
#[derive(Debug, Default)]
struct FieldSlot {
    active: Option<EngagementField>,
    building: Option<EngagementField>,
    /// Someone anchored, released or died since the last build started (kept until the next
    /// build starts, so a build that takes several ticks loses no event; A15-2).
    stale: bool,
}

/// The engagement fields between ticks (module documentation).
#[derive(Debug, Default)]
pub(crate) struct Engagement {
    /// One slot per key and front, the fronts of a key counted from 0.
    slots: BTreeMap<(SeekKey, u16), FieldSlot>,
    phases: BTreeMap<EntityId, SimAngle>,
    seekers: BTreeMap<SeekKey, Vec<Seeker>>,
    dirty: bool,
    /// The standing barriers, stamped like hard bodies for the seekers they stop.
    barriers: Vec<Barrier>,
    previous_ids: Vec<EntityId>,
    work: u64,
}

/// What the walls of a build are.
#[derive(Debug, Clone, Copy)]
struct FieldWalls<'a> {
    /// The seekers' player's belief walls.
    belief: &'a WallDistanceField,
    /// The true walls.
    walls: &'a WallDistanceField,
    /// The seekers' terrain clearance, 1/64 world unit.
    clearance: i32,
    /// The seekers' collision class: only bodies that touch it are in their way.
    class: CollisionClass,
}

/// The walls and clearance for `key`'s build, from its first seeker's stance.
fn walls_for<'a>(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    route: &'a RouteLayer,
    walls: &'a WallDistanceField,
    key: &SeekKey,
    first: EntityId,
) -> Option<FieldWalls<'a>> {
    let entity = world.entities.get(&first)?;
    let arch = world.catalog.get(entity.unit_type_id).ok()?;
    let class = route
        .classes()
        .class_of(entity.locomotion(arch).terrain_radius)?;
    Some(FieldWalls {
        belief: route.walls(key.owner.0).ok()?,
        walls,
        clearance: class.clearance(),
        class: snapshot.body(first)?.class,
    })
}

impl Engagement {
    /// Marks every field stale (someone anchored or released an attack place).
    pub(crate) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Takes this tick's standing `barriers`; a change makes every field stale.
    pub(super) fn set_barriers(&mut self, barriers: &[Barrier]) {
        if self.barriers != barriers {
            self.barriers.clear();
            self.barriers.extend_from_slice(barriers);
            self.dirty = true;
        }
    }

    /// Records `seeker` as looking for a place under `key` this tick (its field is kept and
    /// rebuilt from the next tick on).
    pub(crate) fn record(&mut self, key: SeekKey, seeker: Seeker) {
        self.seekers.entry(key).or_default().push(seeker);
    }

    /// The field `id` uses under `key`: of the key's fields that assigned `id` a place the one
    /// started last. A field in progress counts once one of its finished rounds assigned `id` a
    /// place (that assignment is final), so it takes over from the one in use (A15-2).
    pub(crate) fn field_for(&self, key: &SeekKey, id: EntityId) -> Option<&EngagementField> {
        self.slots
            .range((*key, 0)..=(*key, u16::MAX))
            .flat_map(|(_, slot)| slot.active.iter().chain(&slot.building))
            .filter(|field| field.has_ticket(id))
            .max_by_key(|field| field.started())
    }

    /// Settled and stamped cells of every build so far (the throughput rows' cost measure).
    #[must_use]
    pub(crate) const fn work(&self) -> u64 {
        self.work
    }

    /// The upkeep at the start of a tick (module documentation): drops keys nobody sought last
    /// tick, advances or starts each remaining key's build by one round.
    ///
    /// # Errors
    /// An engagement or math error of a build.
    pub(crate) fn maintain(
        &mut self,
        world: &SimWorld,
        snapshot: &CleanroomSnapshot,
        route: &RouteLayer,
        walls: &WallDistanceField,
    ) -> Result<(), CleanroomError> {
        let ids: Vec<EntityId> = snapshot.bodies().iter().map(|b| b.id).collect();
        if self
            .previous_ids
            .iter()
            .any(|id| ids.binary_search(id).is_err())
        {
            self.dirty = true;
        }
        self.previous_ids = ids;
        let mut seekers = std::mem::take(&mut self.seekers);
        self.slots.retain(|(key, _), _| seekers.contains_key(key));
        for (&key, list) in &mut seekers {
            list.sort_unstable_by_key(|s| s.id);
            list.dedup_by_key(|s| s.id);
            let fronts = fronts::split(list.clone(), front_span(world, &key, list));
            self.keep_fronts(key, fronts.len());
            for (index, front) in (0..).zip(&fronts) {
                let Some(first) = front.first().map(|s| s.id) else {
                    continue;
                };
                let Some(walls) = walls_for(world, snapshot, route, walls, &key, first) else {
                    continue;
                };
                let front = Front {
                    key,
                    index,
                    seekers: front,
                    all: list,
                };
                self.maintain_front(world, snapshot, front, walls)?;
            }
        }
        seekers.clear();
        self.seekers = seekers;
        let alive = |id: &EntityId| {
            world
                .entities
                .get(id)
                .is_some_and(crate::entity::Entity::is_alive)
        };
        self.phases.retain(|id, _| alive(id));
        self.dirty = false;
        Ok(())
    }

    /// Drops the slots of `key` beyond its present `count` fronts; when the count changed, units
    /// changed fronts, so the slots left are stale.
    fn keep_fronts(&mut self, key: SeekKey, count: usize) {
        let slots = || (key, 0)..=(key, u16::MAX);
        if self.slots.range(slots()).count() == count {
            return;
        }
        self.slots
            .retain(|&(k, index), _| k != key || usize::from(index) < count);
        for (_, slot) in self.slots.range_mut(slots()) {
            slot.stale = true;
        }
    }

    fn maintain_front(
        &mut self,
        world: &SimWorld,
        snapshot: &CleanroomSnapshot,
        front: Front<'_>,
        walls: FieldWalls<'_>,
    ) -> Result<(), CleanroomError> {
        let key = front.key;
        let tick = u64::from(world.current_tick);
        let slot = self.slots.entry((key, front.index)).or_default();
        slot.stale |= self.dirty;
        if slot.building.is_none() {
            let rebuild = slot.active.as_ref().is_none_or(|f| {
                let age = tick.saturating_sub(f.started());
                let position = |id| {
                    let target = world.entities.get(&id)?;
                    holds_places(world, &key, target).then_some(target.position)
                };
                let stale = slot.stale || f.targets_moved(position);
                age >= FIELD_PERIOD_TICKS || (stale && age >= FIELD_STALE_TICKS)
            });
            if rebuild {
                let scene = (world, snapshot, self.barriers.as_slice());
                let field = start_field(scene, front, walls, &mut self.phases)?;
                slot.building = Some(field);
                slot.stale = false;
            }
        }
        if let Some(building) = slot.building.as_mut() {
            let before = building.work();
            let done = building.advance()?;
            self.work += building.work() - before;
            if done {
                slot.active = slot.building.take();
            }
        }
        Ok(())
    }
}

/// One front of a key's seekers.
#[derive(Debug, Clone, Copy)]
struct Front<'a> {
    key: SeekKey,
    /// Its index among the key's fronts.
    index: u16,
    /// Its seekers, ascending id.
    seekers: &'a [Seeker],
    /// The key's seekers of every front, ascending id.
    all: &'a [Seeker],
}

/// The largest extent of one front of `key`'s `seekers`: what the window leaves once the targets
/// its seekers may choose, on both sides, and the margin are inside. No limit along an axis on
/// which the window covers the map, nor for a field round one target, whose window follows the
/// target.
fn front_span(world: &SimWorld, key: &SeekKey, seekers: &[Seeker]) -> FrontSpan {
    let scan = seekers
        .first()
        .and_then(|s| seeker_reach(world, s.id))
        .map_or(SimScalar::ZERO, |(_, _, scan)| scan);
    let beside = scan + TARGET_REACH + SimScalar::from_i32(WINDOW_MARGIN + 1);
    let span = (SimScalar::from_i32(MAX_WINDOW_SIDE) - beside - beside).max(SimScalar::ONE);
    let along = |size: u32| {
        let covered = i32::try_from(size).is_ok_and(|size| size <= MAX_WINDOW_SIDE);
        (key.target.is_none() && !covered).then_some(span)
    };
    (along(world.map.width()), along(world.map.height()))
}

/// Whether places round `target` are good for the seekers of `key` now: their player sees it, or,
/// for the target they were ordered on, may still attack it.
fn holds_places(world: &SimWorld, key: &SeekKey, target: &crate::Entity) -> bool {
    if key.target.is_some() {
        world.is_entity_available_for_combat(key.owner, target.id)
    } else {
        world.is_weapon_target_available(key.owner, target.id)
    }
}

/// Starts the build of `front`'s field from the tick-start state, with the barriers standing.
fn start_field(
    (world, snapshot, barriers): (&SimWorld, &CleanroomSnapshot, &[Barrier]),
    front: Front<'_>,
    walls: FieldWalls<'_>,
    phases: &mut BTreeMap<EntityId, SimAngle>,
) -> Result<EngagementField, CleanroomError> {
    let seekers = front.seekers;
    let (radius, range, scan) = seekers
        .first()
        .and_then(|s| seeker_reach(world, s.id))
        .unwrap_or((SimScalar::ONE, SimScalar::ZERO, SimScalar::ZERO));
    let mut targets = field_targets(world, snapshot, front, scan);
    let first = seekers.first().map_or(SimVec2::ZERO, |s| s.position);
    for target in &mut targets {
        let offset = first - target.position;
        target.phase = *phases
            .entry(target.id)
            .or_insert_with(|| SimAngle::atan2(offset.y, offset.x));
    }
    let (mut hard, anchored) =
        hard_bodies(world, snapshot, (front.key.owner, walls.class), &targets)?;
    // The seekers share their type, so what stops the first stops all.
    let seeker = seekers.first().and_then(|s| world.entities.get(&s.id));
    if let Some(attributes) = seeker.and_then(|seeker| met_attributes(world, seeker)) {
        let stopping = barriers.iter().filter(|barrier| barrier.stops(attributes));
        hard.extend(stopping.map(|barrier| HardBody {
            id: EntityId(u32::MAX - barrier.id),
            position: barrier.centre,
            radius: barrier.radius,
            attacking: None,
        }));
    }
    let input = FieldInput {
        seekers,
        radius,
        clearance: walls.clearance,
        range,
        scan,
        targets: &targets,
        hard: &hard,
        anchored: &anchored,
        belief: walls.belief,
        walls: walls.walls,
        map_size: (
            i32::try_from(world.map.width()).unwrap_or(i32::MAX),
            i32::try_from(world.map.height()).unwrap_or(i32::MAX),
        ),
    };
    Ok(EngagementField::start(
        &input,
        u64::from(world.current_tick),
    )?)
}

/// The body radius, ground weapon range and acquisition scan range of `id` in its stance, world
/// units: a field's seekers share their type and owner, so its first seeker speaks for all.
fn seeker_reach(world: &SimWorld, id: EntityId) -> Option<(SimScalar, SimScalar, SimScalar)> {
    let entity = world.entities.get(&id)?;
    let arch = world.catalog.get(entity.unit_type_id).ok()?;
    let range = arch
        .weapon_in_stance(MoverType::Ground, entity.stance_weapons(arch))
        .map_or(SimScalar::ZERO, |weapon| {
            world.entity_weapon_range_of(entity, weapon, arch)
        });
    Some((arch.collision_radius, range, entity.scan_range(arch)))
}

/// The field's candidate targets, ascending id: the explicit target, or every enemy unit the
/// seekers may acquire whose edge is within the scan range plus [`TARGET_REACH`] of one of them
/// (prototype `buildMF`) and, of several fronts, which stands nearest to this one. Whether the
/// enemy is a body to them does not matter: they strike a ghost as well.
fn field_targets(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    front: Front<'_>,
    scan: SimScalar,
) -> Vec<FieldTarget> {
    let Front {
        key, seekers, all, ..
    } = front;
    let target = |id: EntityId, position: SimVec2, radius: SimScalar| FieldTarget {
        id,
        position,
        radius,
        phase: SimAngle::ZERO,
        rank: 0,
    };
    if let Some(id) = key.target {
        let Some(entity) = world.entities.get(&id).filter(|e| e.is_alive()) else {
            return Vec::new();
        };
        let radius = world
            .catalog
            .get(entity.unit_type_id)
            .map_or(SimScalar::ONE, |a| a.collision_radius);
        return vec![target(id, entity.position, radius)];
    }
    // The seekers share their type and owner, so the first speaks for all.
    let Some((seeker, arch)) = seekers
        .first()
        .and_then(|s| world.entities.get(&s.id))
        .and_then(|e| Some((e, world.catalog.get(e.unit_type_id).ok()?)))
    else {
        return Vec::new();
    };
    let lifted = world.acquire_lifted(seeker, arch);
    let reach = scan + TARGET_REACH;
    let nearest_is_ours = |at: SimVec2| {
        let nearest = all
            .iter()
            .min_by_key(|s| (length(at - s.position), s.id))
            .map(|s| s.id);
        nearest.is_some_and(|id| seekers.binary_search_by_key(&id, |s| s.id).is_ok())
    };
    let mut targets: Vec<FieldTarget> = snapshot
        .bodies()
        .iter()
        .chain(snapshot.ghosts())
        .filter(|o| o.owner != key.owner)
        .filter(|o| {
            seekers
                .iter()
                .any(|s| length(o.position - s.position) - o.radius <= reach)
        })
        .filter(|o| seekers.len() == all.len() || nearest_is_ours(o.position))
        .filter_map(|o| {
            let enemy = world.entities.get(&o.id)?;
            let admitted = world.may_acquire(seeker, arch, lifted, enemy);
            admitted.then(|| FieldTarget {
                rank: world.acquisition_rank(seeker, arch, enemy),
                ..target(o.id, o.position, o.radius)
            })
        })
        .collect();
    targets.sort_unstable_by_key(|t| t.id);
    targets
}

/// The hard bodies for the field of `owner`'s seekers of collision class `class` (enemies,
/// holders, anchored attackers), those the seekers collide with, and the arcs of the melee
/// attackers among them anchored on the targets.
fn hard_bodies(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    (owner, class): (PlayerId, CollisionClass),
    targets: &[FieldTarget],
) -> Result<(Vec<HardBody>, Vec<AnchoredArc>), CleanroomError> {
    let mut hard = Vec::new();
    let mut anchored = Vec::new();
    for o in snapshot.bodies().iter().filter(|o| o.class.touches(class)) {
        let attacking = o.mode == CleanroomMode::Attack;
        if o.owner == owner && !o.holding && !attacking {
            continue;
        }
        let target = attacking.then(|| attack_target(world, o.id)).flatten();
        hard.push(HardBody {
            id: o.id,
            position: o.position,
            radius: o.radius,
            attacking: target,
        });
        let Some(t) = target.and_then(|id| targets.iter().find(|t| t.id == id)) else {
            continue;
        };
        // An attacker whose range cannot be computed is reported where it decides; here it is a
        // body like any other, not a reason to give nobody a place.
        let band = weapon_band(world, o.id, t.id).ok().flatten();
        let Some(band) = band.filter(|band| band.melee) else {
            continue;
        };
        let offset = o.position - t.position;
        anchored.push(AnchoredArc {
            target: t.id,
            angle: SimAngle::atan2(offset.y, offset.x),
            half_width: half_width(o.radius, ring_radius(t.radius, o.radius, band.range))?,
        });
    }
    Ok((hard, anchored))
}

/// Units farther than this from the edge of their firing ring are still on their way: they take
/// no part in the sharing out of its openings, world units.
const RING_NEAR: SimScalar = SimScalar::from_i32(8);

/// The ranged ground units of one player and type that look for a place round one target, ordered
/// so that the shorter reach, which stands in front, chooses first.
type RingKey = (EntityId, PlayerId, SimScalar, UnitTypeId);

/// What every ranged ground unit does that is near its target and not yet in range
/// ([`openings`]): go to an opening of the firing ring, or stand behind it.
///
/// # Errors
/// A math error of the ring's geometry.
pub(crate) fn ring_duties(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    classes: &RadiusClasses,
    walls: &WallDistanceField,
) -> Result<BTreeMap<EntityId, Duty>, CleanroomError> {
    let mut rings: BTreeMap<RingKey, (FiringRing, Vec<Waiter>)> = BTreeMap::new();
    for body in snapshot.bodies() {
        if let Some((key, ring)) = ring_of(world, body) {
            let waiter = Waiter {
                id: body.id,
                position: body.position,
            };
            rings
                .entry(key)
                .or_insert((ring, Vec::new()))
                .1
                .push(waiter);
        }
    }
    let mut duties = BTreeMap::new();
    let mut taken: (Option<(EntityId, PlayerId)>, Vec<Standing>) = (None, Vec::new());
    for ((target, owner, _, unit_type), (ring, waiters)) in rings {
        let arch = world.catalog.get(unit_type);
        let locomotion = waiters.first().and_then(|w| {
            let entity = world.entities.get(&w.id)?;
            Some(entity.locomotion(arch.ok()?))
        });
        let class = locomotion.and_then(|l| classes.class_of(l.terrain_radius));
        let Some(clearance) = class.map(RadiusClass::clearance) else {
            continue;
        };
        if taken.0 != Some((target, owner)) {
            taken = (Some((target, owner)), Vec::new());
        }
        let mut standing = standing_near(snapshot, owner, target, &ring);
        standing.extend(&taken.1);
        let open = |at| walls.sample(at) >= clearance;
        for (id, duty) in openings::assign(&ring, &standing, &waiters, open)? {
            if let Duty::Go(way) = duty {
                taken.1.push(Standing {
                    position: way.place,
                    radius: ring.radius,
                });
            }
            duties.insert(id, duty);
        }
    }
    Ok(duties)
}

/// The firing ring `body` looks for a place on, if it is a ranged ground unit on its way to a
/// target near it.
fn ring_of(world: &SimWorld, body: &SnapshotBody) -> Option<(RingKey, FiringRing)> {
    if body.class == CollisionClass::AIR || body.holding || body.mode == CleanroomMode::Attack {
        return None;
    }
    let target = attack_target(world, body.id)?;
    if !world.is_entity_available_for_combat(body.owner, target) {
        return None;
    }
    let centre = world.entities.get(&target)?.position;
    // A unit whose range cannot be computed is reported where it decides.
    let band = weapon_band(world, body.id, target).ok().flatten()?;
    let distance = length(body.position - centre);
    if band.melee || distance <= band.reach || distance > band.reach + RING_NEAR {
        return None;
    }
    let unit_type = world.entities.get(&body.id)?.unit_type_id;
    let ring = FiringRing {
        centre,
        reach: band.reach,
        radius: body.radius,
    };
    Some(((target, body.owner, band.reach, unit_type), ring))
}

/// The bodies near `ring` that keep their place for `owner`'s units: enemies, attackers and units
/// on Hold Position.
fn standing_near(
    snapshot: &CleanroomSnapshot,
    owner: PlayerId,
    target: EntityId,
    ring: &FiringRing,
) -> Vec<Standing> {
    let stands =
        |o: &&SnapshotBody| o.owner != owner || o.holding || o.mode == CleanroomMode::Attack;
    let near = |o: &&SnapshotBody| {
        let offset = o.position - ring.centre;
        let reach = ring.reach + ring.radius + o.radius;
        offset.x.abs() < reach && offset.y.abs() < reach
    };
    snapshot
        .bodies()
        .iter()
        .filter(|o| o.id != target && o.class != CollisionClass::AIR)
        .filter(stands)
        .filter(near)
        .map(|o| Standing {
            position: o.position,
            radius: o.radius,
        })
        .collect()
}

/// The target of `id`'s front attack order.
pub(crate) fn attack_target(world: &SimWorld, id: EntityId) -> Option<EntityId> {
    match world.entities.get(&id)?.order_queue.front()? {
        UnitOrder::AttackTarget { target, .. } => Some(*target),
        _ => None,
    }
}

/// A melee seeker's inputs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SeekUnit {
    /// Its snapshot body.
    pub body: SnapshotBody,
    /// Its unit type.
    pub unit_type: UnitTypeId,
    /// Its weapon range, world units.
    pub range: SimScalar,
    /// Its greatest speed, world units per tick.
    pub max_speed: SimScalar,
    /// Its mode out of the previous tick.
    pub previous: CleanroomMode,
    /// Its stall counter.
    pub blocked: u16,
}

/// The pursued target as the seeker sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SeekTarget {
    /// The target.
    pub id: EntityId,
    /// Its body radius.
    pub radius: SimScalar,
    /// Whether the seeker uses a field with only this target: an explicit attack, an attack on a
    /// structure (no body, so not in the shared field), or an acquired chase while the unit's leash abandonment of another target lasts
    /// (plan Amendment 25, A25-3: no field may hand it a place on the abandoned target).
    pub own_field: bool,
}

/// What [`seek`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SeekOutcome {
    /// Anchor on this target now.
    Anchor(EntityId),
    /// Wait on a standing place; `reset_stall` clears the stall counter (prototype
    /// `blocked = 0`).
    Wait {
        /// The target of the place.
        target: EntityId,
        /// Whether the stall counter restarts.
        reset_stall: bool,
    },
    /// Walk down the field toward the place.
    Walk {
        /// The target of the place.
        target: EntityId,
        /// The direction, a unit vector.
        direction: SimVec2,
        /// The remaining distance, world units.
        remaining: SimScalar,
        /// The place, world units.
        goal: SimVec2,
        /// The field's key (steering treats its stamped cells as terrain).
        key: SeekKey,
        /// The place's index and row for the memory.
        place: (u16, u8),
    },
    /// No place: route toward the target, behind the bodies in the way, never round them.
    Queue,
}

/// A melee unit's decision from its field (prototype `seek()`; module documentation).
///
/// # Errors
/// A math error of the field query.
pub(crate) fn seek(
    engagement: &mut Engagement,
    world: &SimWorld,
    unit: &SeekUnit,
    target: &SeekTarget,
) -> Result<SeekOutcome, CleanroomError> {
    let key = SeekKey {
        owner: unit.body.owner,
        unit_type: unit.unit_type,
        target: target.own_field.then_some(target.id),
    };
    engagement.record(
        key,
        Seeker {
            id: unit.body.id,
            position: unit.body.position,
        },
    );
    let answer = match engagement.field_for(&key, unit.body.id) {
        Some(field) => field.query(unit.body.id, unit.body.position)?,
        None => None,
    };
    let placed = answer.and_then(|a| {
        let entity = world.entities.get(&a.place.target)?;
        holds_places(world, &key, entity).then_some((a, entity.position, entity.velocity))
    });
    let Some((answer, at, velocity)) = placed else {
        return Ok(SeekOutcome::Queue);
    };
    let place_target = answer.place.target;
    let radius = world
        .entities
        .get(&place_target)
        .and_then(|e| world.catalog.get(e.unit_type_id).ok())
        .map_or(target.radius, |a| a.collision_radius);
    let reach = radius + unit.body.radius + unit.range;
    let to_target = length(at - unit.body.position);
    let place = super::places::place_position(at, answer.place.ring_radius, answer.place.angle)?;
    let to_place = length(place - unit.body.position);
    if answer.place.row > 0 {
        let standing = length(velocity) < TARGET_STANDING_SPEED;
        let near = if unit.previous == CleanroomMode::Wait && standing {
            STANDING_KEPT
        } else {
            PLACE_REACHED
        };
        if to_place <= near || unit.blocked >= STANDING_STALL_TICKS {
            return Ok(SeekOutcome::Wait {
                target: place_target,
                reset_stall: unit.previous != CleanroomMode::Wait,
            });
        }
    } else if to_target <= reach.saturating_sub(ANCHOR_SLACK)
        && (to_place <= PLACE_REACHED + SimScalar::from_raw(unit.range.raw() / 2)
            || unit.blocked >= ANCHOR_STALL_TICKS)
    {
        return Ok(SeekOutcome::Anchor(place_target));
    }
    let (direction, remaining) = if answer.direct {
        let lead = lead_offset(unit, to_target, velocity)?;
        let aim = place + lead - unit.body.position;
        (normalize_or_fallback(aim, unit.body.id.0), length(aim))
    } else {
        (answer.direction, answer.distance)
    };
    Ok(SeekOutcome::Walk {
        target: place_target,
        direction,
        remaining,
        goal: place,
        key,
        place: (answer.index, answer.place.row),
    })
}

/// The target's displacement over the lead horizon `min(1 s, distance / speed)` (CR-§3.2
/// "Moving targets").
fn lead_offset(
    unit: &SeekUnit,
    distance: SimScalar,
    velocity: SimVec2,
) -> Result<SimVec2, CleanroomError> {
    if unit.max_speed <= SimScalar::ZERO {
        return Ok(SimVec2::ZERO);
    }
    let ticks_raw = (i128::from(distance.raw()) << 32) / i128::from(unit.max_speed.raw());
    let cap = i128::from(LEAD_TICKS) << 32;
    let ticks = SimScalar::from_raw(i64::try_from(ticks_raw.min(cap)).unwrap_or(i64::MAX));
    Ok(SimVec2::new(
        mul_toward_zero(velocity.x, ticks)?,
        mul_toward_zero(velocity.y, ticks)?,
    ))
}
