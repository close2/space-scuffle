//! The previous-tick snapshot the clean-room layers 1–3 read (plan
//! `2026-12-20-cleanroom-movement` D-3, §2.2 "Neighbour scan", WP-C2).
//!
//! # Responsibility
//! Owns [`CleanroomSnapshot`]: one [`SnapshotBody`] per unit that takes part in movement and
//! collides, in ascending entity id, holding what a neighbour may know about it — position,
//! velocity, body radius, push priority, whether contact may move it at all, the follow inputs
//! of CR-§3.3 (mode, intent direction, want-speed, greatest speed) and the state its neighbours'
//! steering reads (stall counter, trap, group, arrival, Hold Position), all as its
//! [`CleanroomMemory`] and orders carried them out of the previous tick. Layers 1–3 read only
//! this snapshot and the unit's own state, so per-unit decisions do not depend on the order
//! units are visited in (CR-§3).
//!
//! # How it fits
//! The tick entry ([`super::step`]) rebuilds the snapshot at the start of the clean-room movement
//! phase, before any unit moves; it lives in the world's movement workspace and is not hashed
//! (it is a pure function of hashed entity state and the catalog). The state class of CR-§3.3
//! (hard, soft, follow) is derived from these fields by the steering layer (WP-C5); WP-C2 only
//! captures the inputs. The neighbour grid (`movement::grid::BodyGrid`) is reused over these
//! bodies from WP-C5 on.
//!
//! A unit that passes through units (a harvester on its mining walk, a hidden unit, a status that
//! suppresses collision; `Entity::passes_through_units`) is a **ghost** (A19-4, B-421 item 4): it
//! is kept in a separate list ([`CleanroomSnapshot::ghosts`]), decided and moved like any unit,
//! but no neighbour scan, arc or contact pair ever sees it.
//!
//! This file is **world-bound**: [`CleanroomSnapshot::rebuild`] reads the `SimWorld`; the body
//! record itself is plain data.
//!
//! # Invariants
//! - `bodies` is sorted by strictly ascending `id`.
//! - A body is present exactly when its entity takes part in movement, does not pass through
//!   units and is not a registered structure; a ghost exactly when it takes part, passes through
//!   units and is not a registered structure. `ghosts` is sorted by ascending `id` too; its collision class is the one the movement layer
//!   resolves (`movement::collision_class_of`).

use super::give_way::SQUEEZE_FROM;
use super::memory::CleanroomMode;
use super::CleanroomError;
use crate::entity::WeaponPhase;
use crate::movement::{collision_class_of, MovementLayer};
use crate::world::SimWorld;
use sim_types::{CollisionClass, EntityId, PlayerId, SimScalar, SimVec2, UnitOrder};

/// One unit as its neighbours see it at the start of the tick.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts a neighbour reads (CR-§3.3's classification), not a state machine"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotBody {
    /// The unit.
    pub id: EntityId,
    /// Its owner: friend or enemy is decided by comparing owners.
    pub owner: PlayerId,
    /// Its collision class as the movement layer resolves it; only bodies of one class meet.
    pub class: CollisionClass,
    /// Its position at the start of the tick, world units.
    pub position: SimVec2,
    /// Its velocity at the start of the tick, world units per tick.
    pub velocity: SimVec2,
    /// Its body radius against other units, world units (`UnitArchetype::collision_radius`).
    pub radius: SimScalar,
    /// Its push priority between equal states (D-ε2, `UnitArchetype::push_priority`).
    pub push_priority: u8,
    /// Whether contact may never move it (Hold Position, immobile or unpushable,
    /// `Entity::cannot_be_pushed`): mobility 0 in CR-§3.4.
    pub immovable: bool,
    /// Its mode out of the previous tick.
    pub mode: CleanroomMode,
    /// The direction it wanted to move last tick, a unit vector or zero.
    pub intent_direction: SimVec2,
    /// The speed it wanted last tick, world units per tick.
    pub want_speed: SimScalar,
    /// Its top speed this tick, world units per tick: the effective speed every movement
    /// pipeline reads (`SimWorld::effective_move_speed`: research, buffs, creep and slows;
    /// Amendment 17, B-415). CR-§3.3: a friend 15 % slower is passed, not followed.
    pub max_speed: SimScalar,
    /// Whether its stance can move at all: the stance's researched speed is positive (before
    /// buffs, creep and slows, so a slow that quantizes the speed to zero does not make it an
    /// immobile body).
    pub mobile: bool,
    /// Whether its current order is Hold Position (a hard body the route already avoids).
    pub holding: bool,
    /// Its stall counter out of the previous tick (`CleanroomMemory::blocked`).
    pub blocked: u16,
    /// Whether it is waiting out a trap back-off.
    pub trapped: bool,
    /// Ticks left in that back-off (adopted by a group member that touches it).
    pub trap_ticks_left: u16,
    /// The route group of its current or last travel order, 0 for none.
    pub group: u32,
    /// The point its current `Move` or `AttackMove` names, world units: friends sent to one point do
    /// not cross each other's way (`super::crossing`).
    pub sent_to: Option<SimVec2>,
    /// Whether it arrived at its last travel goal and has had no order since.
    pub arrived: bool,
    /// Whether it steps aside for a moving friend (`super::give_way`): it has nothing to do, is
    /// free to be moved and has not been giving way for too long. The tick clears it for a unit
    /// that decides to do anything but stand.
    pub gives_way: bool,
    /// How far it stands from the post it gave way from, world units; zero without one.
    pub off_post: SimVec2,
    /// Whether it made way last tick, and is not on its way back.
    pub makes_way: bool,
    /// Whether its way back has been held up for a while (`super::give_way::SQUEEZE_FROM`).
    pub held_up: bool,
    /// Whether it has only just begun to give way: it still goes ahead of a mover it cannot clear.
    pub hurries: bool,
    /// Its own motion of last tick, world units per tick: `velocity` without what others pushed.
    pub last_step: SimVec2,
    /// Whether it stands in a queue: it wants to go on this tick, and publishes that intent, but
    /// waited last tick for a body in its way (`steer::SteerUnit::no_detour`). False until the
    /// tick publishes the intents.
    pub queues: bool,
}

/// The previous-tick snapshot of every colliding unit, sorted by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanroomSnapshot {
    bodies: Vec<SnapshotBody>,
    ghosts: Vec<SnapshotBody>,
}

impl CleanroomSnapshot {
    /// The bodies, in ascending id.
    #[must_use]
    pub fn bodies(&self) -> &[SnapshotBody] {
        &self.bodies
    }

    /// The ghosts (module documentation), in ascending id: decided and moved, never a neighbour.
    #[must_use]
    pub fn ghosts(&self) -> &[SnapshotBody] {
        &self.ghosts
    }

    /// The bodies, mutable: the tick entry publishes each unit's intent of this tick into its
    /// body before steering reads it (ids and positions are left unchanged, so the order holds).
    pub(crate) fn bodies_mut(&mut self) -> &mut [SnapshotBody] {
        &mut self.bodies
    }

    /// The body of `id`, if it is in the snapshot.
    #[must_use]
    pub fn body(&self, id: EntityId) -> Option<&SnapshotBody> {
        self.bodies
            .binary_search_by_key(&id, |body| body.id)
            .ok()
            .and_then(|index| self.bodies.get(index))
    }

    /// Replaces the snapshot with the colliding units of `world`. A unit whose archetype or
    /// speed cannot be resolved is left out and its error pushed to `faults`: it stands as it is
    /// this tick and no other unit is held up by it.
    // PERFORMANCE RATIONALE:
    // Why: The snapshot is rebuilt every tick for every colliding unit.
    // What: Clear and refill one retained vector instead of allocating a new one.
    // Trade-off: The vector keeps its high-water capacity for the world's lifetime.
    pub fn rebuild(&mut self, world: &SimWorld, faults: &mut Vec<CleanroomError>) {
        self.bodies.clear();
        self.ghosts.clear();
        // The entity map iterates in ascending id, which is the snapshot's order.
        for entity in world.entities.values() {
            if !entity.takes_part_in_movement() {
                continue;
            }
            // A registered structure is no body (plan `2026-11-18-structure-contact` D-1): units
            // meet it through its footprint, as they meet terrain. It never moves.
            if world.map.structures().contains_key(&entity.id) {
                if !entity.is_immobile {
                    faults.push(CleanroomError::MobileFoundation(entity.id));
                }
                continue;
            }
            let body = match body_of(world, entity) {
                Ok(body) => body,
                Err(error) => {
                    faults.push(error);
                    continue;
                }
            };
            let list = if entity.passes_through_units() {
                &mut self.ghosts
            } else {
                &mut self.bodies
            };
            list.push(body);
        }
    }
}

/// Whether `entity` has nothing to do and may be moved: it can step aside for a friend and walk
/// back afterwards.
pub(super) fn free_to_step(entity: &crate::Entity) -> bool {
    entity.stands_idle()
        && entity.weapon_phase == WeaponPhase::Ready
        && entity.current_target.is_none()
        && !entity.cannot_be_pushed()
}

/// The snapshot body of `entity`.
fn body_of(world: &SimWorld, entity: &crate::Entity) -> Result<SnapshotBody, CleanroomError> {
    let research = world.stance_research();
    let archetype = world
        .catalog
        .get(entity.unit_type_id)
        .map_err(|_| CleanroomError::MissingArchetype(entity.id))?;
    let layer = MovementLayer::from_mover(entity.locomotion(archetype).mover_type);
    let class = collision_class_of((&world.catalog, research), entity, archetype, layer);
    let memory = &entity.cleanroom;
    let give_way = world.catalog.movement_rules().cleanroom();
    let stance = research.entity_motion(&world.catalog, entity, archetype)?;
    let max_speed = world.effective_move_speed(entity, archetype, &stance)?;
    Ok(SnapshotBody {
        id: entity.id,
        owner: entity.owner,
        class,
        position: entity.position,
        velocity: entity.velocity,
        radius: archetype.collision_radius,
        push_priority: archetype.push_priority,
        immovable: entity.cannot_be_pushed(),
        mode: memory.mode,
        intent_direction: memory.intent_direction,
        want_speed: memory.want_speed,
        max_speed,
        mobile: stance.max_speed > SimScalar::ZERO,
        holding: matches!(entity.order_queue.front(), Some(UnitOrder::HoldPosition)),
        blocked: memory.blocked,
        trapped: memory.trap.ticks_left > 0,
        trap_ticks_left: memory.trap.ticks_left,
        group: memory.group,
        sent_to: match entity.order_queue.front() {
            Some(UnitOrder::Move { target } | UnitOrder::AttackMove { target }) => Some(*target),
            _ => None,
        },
        arrived: memory.arrived,
        gives_way: free_to_step(entity) && memory.give_way.willing(),
        hurries: memory.give_way.given < give_way.give_way_ahead_ticks(),
        off_post: memory
            .give_way
            .post
            .map_or(SimVec2::ZERO, |post| entity.position - post),
        last_step: entity.own_velocity,
        makes_way: memory.give_way.post.is_some() && memory.give_way.quiet == 0,
        held_up: memory.give_way.stuck >= SQUEEZE_FROM,
        queues: false,
    })
}
