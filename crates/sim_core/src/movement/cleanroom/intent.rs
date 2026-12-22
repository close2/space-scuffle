//! Layer 2's world-bound half (plan `2026-12-20-cleanroom-movement` WP-C7, Amendment 15; design
//! CR-§3.2; prototype `sim.js` `think()`, `pursue()`, `seek()`, `pursue2()`, `meleeFields()`).
//!
//! # Responsibility
//! - [`Engagement`] keeps the melee engagement fields ([`super::engagement`]) between ticks, one
//!   per **seek key** (player, unit type, and the target of an explicit attack, or of a chase
//!   whose unit has just abandoned another target by its leash (A25-3), or "any" for an
//!   acquired one), rebuilt every [`FIELD_PERIOD_TICKS`] or after [`FIELD_STALE_TICKS`] when
//!   someone anchored, released or died, or a target moved. A rebuild runs one assignment round
//!   per tick while the previous field stays in use ([`Engagement::maintain`]).
//! - [`seek`] decides a melee unit's tick from its field: walk down the field to its place
//!   (aiming at the place on the target's predicted position, lead ≤ 1 s, once the line is
//!   clear), anchor when in range and near an attack place ([`PLACE_REACHED`]), stand on a standing place,
//!   or, with no place yet, queue calmly toward the target. The unit's target becomes the target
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
//! - Keys, seekers, targets and bodies are visited in ascending order; no float, no clock.
//! - A field never outlives a tick without seekers.

use std::collections::BTreeMap;

use sim_map::fields::WallDistanceField;
use sim_types::{
    CollisionClass, EntityId, MoverType, PlayerId, SimAngle, SimScalar, SimVec2, UnitOrder,
    UnitTypeId,
};

use super::engagement::{
    half_width, ring_radius, AnchoredArc, EngagementField, FieldInput, FieldTarget, HardBody,
    Seeker, FIELD_PERIOD_TICKS, FIELD_STALE_TICKS, TARGET_REACH,
};
use super::fixed::{length, milli, mul_toward_zero, normalize_or_fallback};
use super::memory::CleanroomMode;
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

/// A queued seeker within this of its target's reach plus twice its radius waits (prototype
/// 1.2), world units.
pub const QUEUE_NEAR: SimScalar = milli(1200);

/// A queued seeker that waited last tick keeps waiting within its reach plus this (prototype 8),
/// world units.
pub const QUEUE_KEPT: SimScalar = SimScalar::from_i32(8);

/// A queued seeker stalled more than this many ticks waits (prototype 4).
pub const QUEUE_STALL_TICKS: u16 = 4;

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
    slots: BTreeMap<SeekKey, FieldSlot>,
    phases: BTreeMap<EntityId, SimAngle>,
    seekers: BTreeMap<SeekKey, Vec<Seeker>>,
    dirty: bool,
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
    /// The seekers' collision class: only bodies of that class are targets.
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

    /// Records `seeker` as looking for a place under `key` this tick (its field is kept and
    /// rebuilt from the next tick on).
    pub(crate) fn record(&mut self, key: SeekKey, seeker: Seeker) {
        self.seekers.entry(key).or_default().push(seeker);
    }

    /// The field `id` uses under `key`: the field in progress once one of its finished rounds
    /// assigned `id` a place (that assignment is final), else the field in use (A15-2).
    pub(crate) fn field_for(&self, key: &SeekKey, id: EntityId) -> Option<&EngagementField> {
        let slot = self.slots.get(key)?;
        slot.building
            .as_ref()
            .filter(|f| f.has_ticket(id))
            .or(slot.active.as_ref())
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
        self.slots.retain(|key, _| seekers.contains_key(key));
        let tick = u64::from(world.current_tick);
        for (key, list) in &mut seekers {
            list.sort_unstable_by_key(|s| s.id);
            list.dedup_by_key(|s| s.id);
            let Some(first) = list.first().map(|s| s.id) else {
                continue;
            };
            let Some(walls) = walls_for(world, snapshot, route, walls, key, first) else {
                continue;
            };
            self.maintain_key(world, snapshot, *key, list, walls, tick)?;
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

    fn maintain_key(
        &mut self,
        world: &SimWorld,
        snapshot: &CleanroomSnapshot,
        key: SeekKey,
        seekers: &[Seeker],
        walls: FieldWalls<'_>,
        tick: u64,
    ) -> Result<(), CleanroomError> {
        let slot = self.slots.entry(key).or_default();
        slot.stale |= self.dirty;
        if slot.building.is_none() {
            let rebuild = slot.active.as_ref().is_none_or(|f| {
                let age = tick.saturating_sub(f.started());
                let stale =
                    slot.stale || f.targets_moved(|id| snapshot.body(id).map(|b| b.position));
                age >= FIELD_PERIOD_TICKS || (stale && age >= FIELD_STALE_TICKS)
            });
            if rebuild {
                let field = start_field(world, snapshot, key, seekers, walls, &mut self.phases)?;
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

/// Starts the build of `key`'s field from the tick-start state.
fn start_field(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    key: SeekKey,
    seekers: &[Seeker],
    walls: FieldWalls<'_>,
    phases: &mut BTreeMap<EntityId, SimAngle>,
) -> Result<EngagementField, CleanroomError> {
    let (radius, range, scan) = seekers
        .first()
        .and_then(|s| seeker_reach(world, s.id))
        .unwrap_or((SimScalar::ONE, SimScalar::ZERO, SimScalar::ZERO));
    let mut targets = field_targets(world, snapshot, key, seekers, scan, walls.class);
    let first = seekers.first().map_or(SimVec2::ZERO, |s| s.position);
    for target in &mut targets {
        let offset = first - target.position;
        target.phase = *phases
            .entry(target.id)
            .or_insert_with(|| SimAngle::atan2(offset.y, offset.x));
    }
    let (hard, anchored) = hard_bodies(world, snapshot, key.owner, &targets)?;
    let input = FieldInput {
        seekers,
        radius,
        clearance: walls.clearance,
        range,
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

/// The field's candidate targets: the explicit target, or every enemy body whose edge is within
/// the scan range plus [`TARGET_REACH`] of a seeker (prototype `buildMF`).
fn field_targets(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    key: SeekKey,
    seekers: &[Seeker],
    scan: SimScalar,
    class: CollisionClass,
) -> Vec<FieldTarget> {
    let target = |id: EntityId, position: SimVec2, radius: SimScalar| FieldTarget {
        id,
        position,
        radius,
        phase: SimAngle::ZERO,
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
    let reach = scan + TARGET_REACH;
    snapshot
        .bodies()
        .iter()
        .filter(|o| o.owner != key.owner && o.class.touches(class))
        .filter(|o| {
            seekers
                .iter()
                .any(|s| length(o.position - s.position) - o.radius <= reach)
        })
        .map(|o| target(o.id, o.position, o.radius))
        .collect()
}

/// The hard bodies for `owner`'s field (enemies, holders, anchored attackers) and the arcs of
/// the melee attackers anchored on the targets.
fn hard_bodies(
    world: &SimWorld,
    snapshot: &CleanroomSnapshot,
    owner: PlayerId,
    targets: &[FieldTarget],
) -> Result<(Vec<HardBody>, Vec<AnchoredArc>), CleanroomError> {
    let mut hard = Vec::new();
    let mut anchored = Vec::new();
    for o in snapshot.bodies() {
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
        let Some(band) = weapon_band(world, o.id, t.id)?.filter(|band| band.melee) else {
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
    /// Its position at the start of the tick.
    pub position: SimVec2,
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
    /// Stand and wait; `reset_stall` clears the stall counter (prototype `blocked = 0`).
    Wait {
        /// The target of the place, if one is assigned.
        target: Option<EntityId>,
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
    /// No place: route toward the target and never detour round bodies.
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
        entity
            .is_alive()
            .then_some((a, entity.position, entity.velocity))
    });
    let Some((answer, at, velocity)) = placed else {
        return Ok(queue(unit, target));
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
                target: Some(place_target),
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

/// No place for the unit right now: queue calmly (prototype `seek()` tail).
fn queue(unit: &SeekUnit, target: &SeekTarget) -> SeekOutcome {
    let reach = target.radius + unit.body.radius + unit.range;
    let distance = length(target.position - unit.body.position);
    let near = reach + unit.body.radius + unit.body.radius + QUEUE_NEAR;
    let kept = unit.previous == CleanroomMode::Wait && distance <= reach + QUEUE_KEPT;
    if distance <= near || unit.blocked > QUEUE_STALL_TICKS || kept {
        return SeekOutcome::Wait {
            target: None,
            reset_stall: true,
        };
    }
    SeekOutcome::Queue
}
