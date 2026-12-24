//! The world-bound half of the barriers ([`super::barrier`]): which stand, whom they block and
//! who ends them.
//!
//! # Responsibility
//! - [`Barred`], the tick's list of standing barriers (point-anchored persistents with a
//!   `BarrierSpec`) and of the ground bodies they meet, read from hashed state at the start of the
//!   movement phase and again at contact, so a barrier cast this tick already holds;
//! - who is met: every body on the ground layer, whoever owns it and also one that passes through
//!   units; never a flyer, a burrowed body, a unit in a cliff jump or a larva (5.0.14: none of
//!   them carries the barrier's collision flag);
//! - [`break_touched`]: a met body with an attribute of `broken_by` that touches a barrier ends it.
//!
//! # Invariants
//! - No state of its own: the persistents are hashed, everything here is read from them.
//! - Barriers ascend by id, bodies by entity id. No unit or ability is named (charter §3.3).

use sim_types::{AttributeFlags, CollisionClass, EntityId, SimScalar, SimVec2};

use super::barrier::{crosses, may_cross, BarredBody, Barrier};
use super::contact::ContactBody;
use super::memory::CleanroomMode;
use super::snapshot::SnapshotBody;
use super::steer::SteerUnit;
use crate::catalog::EffectNode;
use crate::effects::PersistentAnchor;
use crate::movement::{collision_class_of, MovementLayer};
use crate::world::SimWorld;

/// How far along its route a unit looks for a barrier in its way, world units.
const WAY_AHEAD: SimScalar = SimScalar::from_i32(6);

/// The standing barriers and the bodies they meet (module documentation).
#[derive(Debug, Default)]
pub(super) struct Barred {
    barriers: Vec<Barrier>,
    /// The bodies the barriers meet with their attributes, ascending id; empty without barriers.
    bodies: Vec<(EntityId, AttributeFlags)>,
}

impl Barred {
    /// Reads the barriers of `world` and the bodies they meet.
    pub(super) fn refresh(&mut self, world: &SimWorld) {
        self.barriers.clear();
        self.bodies.clear();
        let spells = world.catalog.spells();
        let standing = world.effects.persistents().iter().filter_map(|persistent| {
            let PersistentAnchor::Point(centre) = persistent.anchor else {
                return None;
            };
            let EffectNode::Persistent { barrier, .. } = spells.node(persistent.node)?.kind else {
                return None;
            };
            let spec = barrier?;
            Some(Barrier {
                id: persistent.id,
                centre,
                radius: spec.radius,
                push_per_tick: spec.push_per_tick,
                broken_by: spec.broken_by,
            })
        });
        self.barriers.extend(standing);
        if self.barriers.is_empty() {
            return;
        }
        let met = world.entities.values().filter_map(|entity| {
            met_attributes(world, entity).map(|attributes| (entity.id, attributes))
        });
        self.bodies.extend(met);
    }

    /// The standing barriers, ascending id.
    pub(super) fn barriers(&self) -> &[Barrier] {
        &self.barriers
    }

    /// The attributes of `id` if the barriers meet it.
    pub(super) fn attributes_of(&self, id: EntityId) -> Option<AttributeFlags> {
        let index = self.bodies.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        self.bodies.get(index).map(|(_, attributes)| *attributes)
    }

    /// Adds the barriers that stop `unit` to the bodies it steers round: hard, still, nobody's.
    pub(super) fn add_neighbours(&self, unit: &SteerUnit, neighbours: &mut Vec<SnapshotBody>) {
        let Some(attributes) = self.attributes_of(unit.id) else {
            return;
        };
        let stopping = self.barriers.iter().filter(|b| b.stops(attributes));
        neighbours.extend(stopping.map(|barrier| neighbour(barrier, unit.class)));
    }

    /// Whether a barrier stands in the way of `unit`, of body radius `radius` at `from`: on the
    /// straight line to `goal` or on the next stretch of its route along `direction`. Such a unit
    /// waits for the barrier to end, so the ticks it stands are no stall.
    pub(super) fn in_the_way(
        &self,
        (unit, radius): (EntityId, SimScalar),
        from: SimVec2,
        direction: SimVec2,
        goal: SimVec2,
    ) -> bool {
        let Some(attributes) = self.attributes_of(unit) else {
            return false;
        };
        let body = BarredBody {
            id: unit.0,
            radius,
            attributes,
        };
        let ahead = from + direction * WAY_AHEAD.min((goal - from).length());
        crosses(&self.barriers, &body, from, goal) || crosses(&self.barriers, &body, from, ahead)
    }

    /// Whether `unit`, of body radius `radius` at `from`, may be waiting for a barrier to end: its
    /// way to `goal`, `left` world units long along its route, can lead through one that stops it
    /// ([`may_cross`]). This holds for the unit at the barrier and for every unit queued behind
    /// it on the same way, however the way bends.
    pub(super) fn on_the_way(
        &self,
        (unit, radius): (EntityId, SimScalar),
        from: SimVec2,
        goal: SimVec2,
        left: SimScalar,
    ) -> bool {
        self.attributes_of(unit).is_some_and(|attributes| {
            let body = BarredBody {
                id: unit.0,
                radius,
                attributes,
            };
            may_cross(&self.barriers, &body, from, goal, left)
        })
    }
}

/// `entity`'s attributes if barriers meet it (module documentation).
pub(super) fn met_attributes(world: &SimWorld, entity: &crate::Entity) -> Option<AttributeFlags> {
    if !entity.takes_part_in_movement() || entity.is_cliff_jumping() {
        return None;
    }
    let arch = world.catalog.get(entity.unit_type_id).ok()?;
    let layer = MovementLayer::from_mover(entity.locomotion(arch).mover_type);
    if layer == MovementLayer::Air || arch.capabilities.larva_body.is_some() {
        return None;
    }
    let research = world.stance_research();
    let class = collision_class_of((&world.catalog, research), entity, arch, layer);
    let below = class == CollisionClass::BURROWED || entity.is_burrowed(arch);
    (!below).then_some(arch.attributes)
}

/// `barrier` as a neighbour of a unit of collision class `class`. Its id counts down from the
/// largest: entity ids count up from the smallest, so the two never meet, and steering reads an id
/// only to tell bodies apart.
const fn neighbour(barrier: &Barrier, class: CollisionClass) -> SnapshotBody {
    SnapshotBody {
        id: EntityId(u32::MAX - barrier.id),
        owner: sim_types::PlayerId::NEUTRAL,
        class,
        position: barrier.centre,
        velocity: SimVec2::ZERO,
        radius: barrier.radius,
        push_priority: 1,
        immovable: true,
        mode: CleanroomMode::Idle,
        intent_direction: SimVec2::ZERO,
        want_speed: SimScalar::ZERO,
        max_speed: SimScalar::ZERO,
        mobile: false,
        holding: false,
        blocked: 0,
        trapped: false,
        trap_ticks_left: 0,
        group: 0,
        sent_to: None,
        arrived: false,
        makes_way: false,
        held_up: false,
        gives_way: false,
        off_post: SimVec2::ZERO,
        hurries: false,
        last_step: SimVec2::ZERO,
        queues: false,
    }
}

/// Ends every barrier that one of `bodies` or `ghosts`, where its own motion of this tick brought it, touches
/// and breaks, and forgets it in `barred`: nobody is held by it any more this tick.
pub(super) fn break_touched(
    world: &mut SimWorld,
    barred: &mut Barred,
    (bodies, ghosts): (&[ContactBody], &[ContactBody]),
) {
    let broken = |barrier: &Barrier| {
        bodies.iter().chain(ghosts).any(|body| {
            body.barred
                .is_some_and(|attributes| !barrier.stops(attributes))
                && barrier.depth(body.position, body.radius) >= SimScalar::ZERO
        })
    };
    barred.barriers.retain(|barrier| {
        let ends = broken(barrier);
        if ends {
            world.effects.persistents.retain(|p| p.id != barrier.id);
        }
        !ends
    });
}
