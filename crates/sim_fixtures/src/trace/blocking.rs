//! Blocking metrics: how often attackers are stuck behind their own side, and how often units
//! flip direction from one tick to the next.
//!
//! # Responsibility
//! [`BlockingMeter`] watches a [`SimWorld`] after every tick and counts, per owner:
//! - **blocked attacker ticks** ([`BlockingMetrics::blocked_attacker_ticks`]): ticks a unit holds a
//!   living target, is outside its weapon's band against it, and has a friendly body that will not
//!   step aside within [`BLOCKER_REACH`] of its edge, on the side toward the target;
//! - **reversals** ([`BlockingMetrics::reversals`]): ticks whose achieved velocity points against
//!   the previous tick's (cosine below [`REVERSAL_COSINE`], both steps longer than
//!   [`REVERSAL_MIN_STEP`]) while the unit's order, target and goal are unchanged (a chased target
//!   that moved changes the goal) and no enemy touches the unit. This is invariant D-1.4 of plan
//!   `2026-11-09-friendly-blocking`, which the waiting rule makes hold. Each reversal is either
//!   **proposal-caused** ([`BlockingMetrics::proposal_reversals`]), when the steps the unit
//!   proposed on the two ticks (`SimWorld::proposed_step`) reverse by the same test, or
//!   **contact-caused** ([`BlockingMetrics::contact_reversals`]), when only the collision phase's
//!   corrections made the achieved steps reverse (plan `2026-11-19-crowd-edge-steering` D-5);
//! - **stall give-ups** ([`BlockingMetrics::stall_giveups`]): the `NoProgress` and
//!   `PursuitAbandoned` route outcomes, orders given up because the unit stopped gaining ground.
//!
//! Every counted reversal is also kept as a [`ReversalEvent`] (tick, unit, position, both steps
//! and its class of plan `2026-11-19-crowd-edge-steering` §1.2, [`super::reversal_class`]), so a run's reversals can be attributed to units and places
//! ([`BlockingMeter::reversal_events`]; the route trace writes them as `reversals.csv`, plan
//! `2026-11-18-structure-contact` Amendment 1).
//!
//! [`attackers_in_range`] counts, for one owner, the armed mobile non-harvesters and how many of
//! them have a living target inside their weapon's band: the showcase acceptance of that plan (§7).
//!
//! # How it fits
//! The instrument of plan `2026-11-09-friendly-blocking` (WP1). The whole-matrix mode
//! ([`super::matrix`]) runs a meter on every battle and writes its totals as extra `matrix.csv`
//! columns; the route trace ([`super::route`]) reports it per owner for a scenario such as the
//! showcase; and `crates/sim_core/tests/second_line_tests.rs` asserts on it. A friend "will not
//! step aside" unless it is idle (no order, or `Idle`), standing still, and pushable: the push table
//! of plan D-4, read from outside the simulation. Positions are converted to `f64` for
//! measurement only; nothing flows back into the simulation.
//!
//! # Invariants
//! - The meter only reads the world; observing a battle does not change it.
//! - A unit's first observed tick never counts a reversal: it has no previous step.
//! - Counts are per owner slot and never decrease.

use super::reversal_class::{
    classify, crosses_line, FriendTrack, ReversalClass, ReversalClassCounts, ReversalFacts,
    RouteMark, UnitTrack,
};
use super::{attack_target, in_band, to_f64, Reach};
use sim_core::movement::RouteOutcomeKind;
use sim_core::{Entity, SimWorld, UnitArchetype};
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2, UnitOrder};
use std::collections::BTreeMap;

/// Gap between body edges, world units, within which a friend counts as blocking an attacker:
/// the plan's "within its radius plus 0.1".
pub const BLOCKER_REACH: f64 = 0.1;

/// Cosine between consecutive steps below which the second step counts as a reversal (D-1.4).
pub const REVERSAL_COSINE: f64 = -0.3;

/// Steps no longer than this, world units per tick, are standing still and never reverse.
pub const REVERSAL_MIN_STEP: f64 = 0.005;

/// Gap between body edges, world units, within which an enemy counts as touching a unit.
pub const ENEMY_TOUCH_GAP: f64 = 0.05;

/// Achieved step, world units per tick, up to which a unit counts as standing: the simulation's
/// own `sim_core::movement::tuning::STANDING_DRIFT` (1/64), which is not exported, named here for
/// measurement (plan `2026-11-19-crowd-edge-steering` D-6). Contact nudges a waiting body in a
/// crowd by a few thousandths of a unit per tick, while a walking one moves a tenth or more.
pub const STANDING_DRIFT: f64 = 1.0 / 64.0;

/// One owner's blocking counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockingMetrics {
    /// Unit-ticks spent out of range of a held target with a non-yielding friend in the way.
    pub blocked_attacker_ticks: u32,
    /// Unit-ticks whose step reversed the previous one under an unchanged order (D-1.4): the
    /// sum of [`Self::proposal_reversals`] and [`Self::contact_reversals`].
    pub reversals: u32,
    /// Reversals whose proposed steps reverse as well: the unit's own motion rule turned it.
    pub proposal_reversals: u32,
    /// Reversals whose proposed steps do not reverse: collision's corrections turned it.
    pub contact_reversals: u32,
    /// Orders given up for lack of progress (`NoProgress`, `PursuitAbandoned`).
    pub stall_giveups: u32,
}

impl BlockingMetrics {
    /// The sum of `self` and `other`, counter by counter, saturating.
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self {
            blocked_attacker_ticks: self
                .blocked_attacker_ticks
                .saturating_add(other.blocked_attacker_ticks),
            reversals: self.reversals.saturating_add(other.reversals),
            proposal_reversals: self
                .proposal_reversals
                .saturating_add(other.proposal_reversals),
            contact_reversals: self
                .contact_reversals
                .saturating_add(other.contact_reversals),
            stall_giveups: self.stall_giveups.saturating_add(other.stall_giveups),
        }
    }
}

/// What a unit was asked to do on one tick: if this changes, a change of direction is expected.
#[derive(Debug, Clone, PartialEq)]
struct Intent {
    order: Option<UnitOrder>,
    target: Option<EntityId>,
    goal: Option<SimVec2>,
}

impl Intent {
    fn of(entity: &Entity) -> Self {
        Self {
            order: entity.order_queue.front().cloned(),
            target: entity.current_target,
            goal: entity.task.goal,
        }
    }
}

/// One counted reversal (D-1.4): the unit whose step reversed its previous one, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReversalEvent {
    /// The world's tick counter after the step that reversed (`SimWorld::current_tick`).
    pub tick: u32,
    /// The unit.
    pub entity: EntityId,
    /// Its owner slot.
    pub owner: u8,
    /// Its position after the step, world units.
    pub position: (f64, f64),
    /// Its previous step, world units per tick.
    pub before: (f64, f64),
    /// The step that reversed it, world units per tick.
    pub now: (f64, f64),
    /// Whether the unit's proposed steps reversed too ([`BlockingMetrics::proposal_reversals`]).
    pub proposal: bool,
    /// Its class ([`super::reversal_class`]); [`ReversalClass::Contact`] iff `proposal` is false.
    pub class: ReversalClass,
}

/// A unit's last observed step and intent.
#[derive(Debug, Clone)]
struct LastStep {
    velocity: (f64, f64),
    /// The step the unit proposed (`SimWorld::proposed_step`), if it proposed one.
    proposed: Option<(f64, f64)>,
    intent: Intent,
    /// Its centre after the step, world units.
    position: (f64, f64),
    /// Its funnel route after the step.
    route: RouteMark,
    /// Its next waypoint after the step, world units, if it has a route.
    next_waypoint: Option<(f64, f64)>,
    /// The surround walk's distance walked after the step (`MovementMemory::flank_walked`).
    flank_walked: SimScalar,
    /// Whether the surround walk stepped on this tick: active after it, or its distance changed.
    walked: bool,
    /// Its owner slot.
    owner: u8,
    /// Its collision radius, world units.
    radius: f64,
    /// What steering saw of it when this tick started: its state after the tick before, if
    /// observed.
    start: Option<TickStart>,
}

/// A unit as steering saw it at the start of a tick: the tick-start snapshot every pipeline
/// decides its step from.
#[derive(Debug, Clone, Copy)]
struct TickStart {
    /// Its centre, world units.
    position: (f64, f64),
    /// Its next waypoint, world units, if it had a route.
    next_waypoint: Option<(f64, f64)>,
}

impl LastStep {
    /// The step `entity` (`id`, of archetype `arch`) took on the tick `world` has just stepped;
    /// `last` is its step of the tick before, if observed.
    fn of(
        world: &SimWorld,
        id: EntityId,
        entity: &Entity,
        arch: &UnitArchetype,
        last: Option<&Self>,
    ) -> Self {
        let memory = &entity.movement;
        Self {
            velocity: (to_f64(entity.velocity.x), to_f64(entity.velocity.y)),
            proposed: world
                .proposed_step(id)
                .map(|step| (to_f64(step.x), to_f64(step.y))),
            intent: Intent::of(entity),
            position: (to_f64(entity.position.x), to_f64(entity.position.y)),
            route: RouteMark::of(&entity.current_funnel_waypoints),
            next_waypoint: entity
                .current_funnel_waypoints
                .first()
                .map(|point| (to_f64(point.x), to_f64(point.y))),
            flank_walked: memory.flank_walked,
            walked: memory.flank_active
                || last.is_some_and(|last| last.flank_walked != memory.flank_walked),
            owner: entity.owner.0,
            radius: to_f64(arch.collision_radius),
            start: last.map(|last| TickStart {
                position: last.position,
                next_waypoint: last.next_waypoint,
            }),
        }
    }
}

/// Counts the blocking metrics of a battle, one [`Self::observe`] per tick.
#[derive(Debug, Clone, Default)]
pub struct BlockingMeter {
    /// Each mobile unit's last observed step.
    last: BTreeMap<EntityId, LastStep>,
    /// Counters per owner slot.
    owners: BTreeMap<u8, BlockingMetrics>,
    /// Reversals per unit.
    unit_reversals: BTreeMap<EntityId, u32>,
    /// Every counted reversal, in the order counted (tick, then entity).
    events: Vec<ReversalEvent>,
    /// Reversals per owner slot and class.
    classes: BTreeMap<u8, ReversalClassCounts>,
}

impl BlockingMeter {
    /// A meter that has seen nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts the tick `world` has just stepped. Call once after every `SimWorld::step`.
    pub fn observe(&mut self, world: &SimWorld) {
        for outcome in world.route_outcomes() {
            if matches!(
                outcome.kind,
                RouteOutcomeKind::NoProgress | RouteOutcomeKind::PursuitAbandoned { .. }
            ) {
                if let Some(entity) = world.entities.get(&outcome.entity) {
                    self.owner(entity.owner).stall_giveups += 1;
                }
            }
        }
        let mut seen = BTreeMap::new();
        for (&id, entity) in &world.entities {
            if !entity.is_alive() || entity.is_immobile || entity.is_loaded_in_transport() {
                continue;
            }
            let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
                continue;
            };
            let last = self.last.get(&id);
            let now = LastStep::of(world, id, entity, arch, last);
            if let Some(last) = last {
                if last.intent == now.intent
                    && is_reversal(last.velocity, now.velocity)
                    && !excused(world, entity, arch)
                {
                    let event = self.reversal_event(world, entity, last, &now);
                    self.count_reversal(event);
                }
            }
            if is_blocked_attacker(world, entity, arch) {
                self.owner(entity.owner).blocked_attacker_ticks += 1;
            }
            seen.insert(id, now);
        }
        self.last = seen;
    }

    /// The reversal of `entity` from its step `last` to its step `now`, with its class.
    fn reversal_event(
        &self,
        world: &SimWorld,
        entity: &Entity,
        last: &LastStep,
        now: &LastStep,
    ) -> ReversalEvent {
        let proposal = last
            .proposed
            .zip(now.proposed)
            .is_some_and(|(before, after)| is_reversal(before, after));
        let facts = ReversalFacts {
            proposal,
            route_adopted: now.route.adopted_after(last.route),
            walked: last.walked || now.walked,
            crossing: proposal && self.friend_crossed(entity.id, last),
        };
        ReversalEvent {
            tick: world.current_tick,
            entity: entity.id,
            owner: entity.owner.0,
            position: now.position,
            before: last.velocity,
            now: now.velocity,
            proposal,
            class: classify(facts),
        }
    }

    /// Whether a friend of the unit `id` crossed its line between the starts of the two ticks
    /// of a reversal ([`crosses_line`]): the tick-start snapshots the two steps were decided
    /// from. `last` is the unit's step on the earlier tick; the later tick started from the
    /// state it left, which the meter holds for every unit. The line is the way to the unit's
    /// next waypoint at the earlier start (steering's reference, which it bends), or without a
    /// route the step it proposed (or took) on the earlier tick.
    fn friend_crossed(&self, id: EntityId, last: &LastStep) -> bool {
        let Some(start) = last.start else {
            return false;
        };
        let unit = UnitTrack {
            before: start.position,
            now: last.position,
            line: start.next_waypoint.map_or_else(
                || last.proposed.unwrap_or(last.velocity),
                |point| (point.0 - start.position.0, point.1 - start.position.1),
            ),
        };
        self.last.iter().any(|(&friend_id, friend)| {
            let Some(friend_start) = friend.start else {
                return false;
            };
            friend_id != id
                && friend.owner == last.owner
                && crosses_line(
                    unit,
                    FriendTrack {
                        before: friend_start.position,
                        now: friend.position,
                        step: friend.velocity,
                        edge_gap: (friend.position.0 - last.position.0)
                            .hypot(friend.position.1 - last.position.1)
                            - friend.radius
                            - last.radius,
                    },
                )
        })
    }

    /// The counters of `owner`; zero for an owner never seen.
    #[must_use]
    pub fn of_owner(&self, owner: PlayerId) -> BlockingMetrics {
        self.owners.get(&owner.0).copied().unwrap_or_default()
    }

    /// The counters of every owner, summed.
    #[must_use]
    pub fn total(&self) -> BlockingMetrics {
        self.owners
            .values()
            .fold(BlockingMetrics::default(), |sum, owner| sum.plus(*owner))
    }

    /// Reversals counted for the unit `id`.
    #[must_use]
    pub fn reversals_of(&self, id: EntityId) -> u32 {
        self.unit_reversals.get(&id).copied().unwrap_or(0)
    }

    /// Every counted reversal, in the order counted (tick, then entity).
    #[must_use]
    pub fn reversal_events(&self) -> &[ReversalEvent] {
        &self.events
    }

    /// The reversals of `owner` per class; zero for an owner never seen.
    #[must_use]
    pub fn classes_of_owner(&self, owner: PlayerId) -> ReversalClassCounts {
        self.classes.get(&owner.0).copied().unwrap_or_default()
    }

    /// The reversals of every owner per class, summed.
    #[must_use]
    pub fn class_total(&self) -> ReversalClassCounts {
        self.classes
            .values()
            .fold(ReversalClassCounts::default(), |sum, owner| {
                sum.plus(*owner)
            })
    }

    /// Counts `event` for its owner and unit, by its class, and logs it.
    fn count_reversal(&mut self, event: ReversalEvent) {
        let metrics = self.owner(PlayerId(event.owner));
        metrics.reversals += 1;
        if event.proposal {
            metrics.proposal_reversals += 1;
        } else {
            metrics.contact_reversals += 1;
        }
        *self.unit_reversals.entry(event.entity).or_default() += 1;
        self.classes
            .entry(event.owner)
            .or_default()
            .count(event.class);
        self.events.push(event);
    }

    fn owner(&mut self, owner: PlayerId) -> &mut BlockingMetrics {
        self.owners.entry(owner.0).or_default()
    }
}

/// Whether the step `now` reverses the step `before` (both world units per tick).
#[must_use]
pub fn is_reversal(before: (f64, f64), now: (f64, f64)) -> bool {
    let (a, b) = (before.0.hypot(before.1), now.0.hypot(now.1));
    if a <= REVERSAL_MIN_STEP || b <= REVERSAL_MIN_STEP {
        return false;
    }
    (before.0 * now.0 + before.1 * now.1) / (a * b) < REVERSAL_COSINE
}

/// The gap between the edges of two bodies, world units; negative when they overlap.
fn edge_gap(world: &SimWorld, a: &Entity, a_arch: &UnitArchetype, b: &Entity) -> Option<f64> {
    let b_arch = world.catalog.get(b.unit_type_id).ok()?;
    let centres = to_f64(a.position.distance(b.position));
    Some(centres - to_f64(a_arch.collision_radius) - to_f64(b_arch.collision_radius))
}

/// Whether a living enemy touches `entity`, or the target it attacks moved this tick: either
/// makes a change of direction expected, so D-1.4 does not count it ("no enemy touches it", "goal
/// unchanged": a chase's goal is its target's centre).
fn excused(world: &SimWorld, entity: &Entity, arch: &UnitArchetype) -> bool {
    let target_moved = attack_target(entity)
        .and_then(|id| world.entities.get(&id))
        .is_some_and(|target| target.velocity != SimVec2::ZERO);
    target_moved
        || world.entities.values().any(|other| {
            other.is_alive()
                && other.owner != entity.owner
                && !other.is_loaded_in_transport()
                && edge_gap(world, entity, arch, other).is_some_and(|gap| gap <= ENEMY_TOUCH_GAP)
        })
}

/// Whether `friend` steps aside for a unit walking into it: idle, standing still and pushable.
fn yields(friend: &Entity) -> bool {
    matches!(friend.order_queue.front(), None | Some(UnitOrder::Idle))
        && friend.velocity == SimVec2::ZERO
        && !friend.cannot_be_pushed()
}

/// Whether `entity` holds a living target outside its weapon's band, with a friendly body that
/// will not yield within [`BLOCKER_REACH`] of its edge on the side toward the target.
fn is_blocked_attacker(world: &SimWorld, entity: &Entity, arch: &UnitArchetype) -> bool {
    let Some(target) = attack_target(entity)
        .and_then(|id| world.entities.get(&id))
        .filter(|target| target.is_alive())
    else {
        return false;
    };
    if in_band(world, entity, arch, target, Reach::Band) {
        return false;
    }
    let toward = target.position - entity.position;
    world.entities.values().any(|friend| {
        friend.id != entity.id
            && friend.owner == entity.owner
            && friend.is_alive()
            && !friend.is_loaded_in_transport()
            && !yields(friend)
            && {
                let offset = friend.position - entity.position;
                to_f64(offset.x) * to_f64(toward.x) + to_f64(offset.y) * to_f64(toward.y) > 0.0
            }
            && edge_gap(world, entity, arch, friend).is_some_and(|gap| gap <= BLOCKER_REACH)
    })
}

/// Armed mobile units of `owner` that are not harvesters, and how many of them have a living
/// target inside their weapon's band: `(in_range, attackers)`.
#[must_use]
pub fn attackers_in_range(world: &SimWorld, owner: PlayerId) -> (u32, u32) {
    let mut counts = (0, 0);
    for entity in world.entities.values() {
        if entity.owner != owner || !entity.is_alive() || entity.is_immobile {
            continue;
        }
        let Ok(arch) = world.catalog.get(entity.unit_type_id) else {
            continue;
        };
        let armed =
            arch.weapon.is_some() || arch.ground_weapon.is_some() || arch.air_weapon.is_some();
        if !armed || arch.capabilities.harvester.is_some() {
            continue;
        }
        counts.1 += 1;
        let in_range = attack_target(entity)
            .and_then(|id| world.entities.get(&id))
            .filter(|target| target.is_alive())
            .is_some_and(|target| in_band(world, entity, arch, target, Reach::Band));
        counts.0 += u32::from(in_range);
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::SimScalar;

    #[test]
    fn opposite_steps_reverse_and_small_or_sideways_ones_do_not() {
        assert!(is_reversal((0.02, 0.0), (-0.02, 0.001)));
        assert!(is_reversal((0.0192, -0.0215), (-0.0192, 0.0215)));
        // A quarter turn is a turn, not a reversal.
        assert!(!is_reversal((0.02, 0.0), (0.0, 0.02)));
        // Standing still on either tick is never a reversal.
        assert!(!is_reversal((0.004, 0.0), (-0.02, 0.0)));
        assert!(!is_reversal((0.02, 0.0), (0.0, 0.0)));
        // The threshold sits at a cosine of -0.3, about 107 degrees.
        assert!(!is_reversal((1.0, 0.0), (-0.29, 0.957)));
        assert!(is_reversal((1.0, 0.0), (-0.31, 0.951)));
    }

    /// Each counted reversal is logged once, with the tick, the unit, its owner, its position and
    /// both steps; the log agrees with the per-unit and per-owner counters. The meter reads the
    /// world only, so the steps are written straight into the unit's achieved velocity.
    #[test]
    fn every_counted_reversal_is_logged_with_its_unit_and_place(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_map::{CliffLevel, GameMap, MapCell};
        use sim_types::MoverType;
        let map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::world(map, 7);
        let kind = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
            })
            .map(|a| a.unit_type_id)
            .ok_or("a mobile ground unit")?;
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let id = world.spawn_unit(kind, PlayerId(1), at(8.0, 8.0))?;
        let mut meter = BlockingMeter::new();
        for (tick, step) in [(1, 0.125), (2, -0.125), (3, -0.125), (4, 0.125)] {
            world.current_tick = tick;
            world.entities.get_mut(&id).ok_or("spawned")?.velocity = at(step, 0.0);
            meter.observe(&world);
        }
        let events = meter.reversal_events();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(
            events[0],
            ReversalEvent {
                tick: 2,
                entity: id,
                owner: 1,
                position: (8.0, 8.0),
                before: (0.125, 0.0),
                now: (-0.125, 0.0),
                proposal: false,
                class: ReversalClass::Contact,
            }
        );
        assert_eq!(events[1].tick, 4);
        assert_eq!(meter.reversals_of(id), 2);
        assert_eq!(meter.of_owner(PlayerId(1)).reversals, 2);
        Ok(())
    }

    /// Plan `2026-11-19-crowd-edge-steering` D-5: a reversal whose proposed steps reverse as well
    /// is proposal-caused; one whose proposals keep their direction, or that has no proposal (no
    /// movement phase ran), is contact-caused; `reversals` is their sum. The unit walks a `Move`
    /// east, is set down beyond its goal and walks back west under the same order: its proposals
    /// reverse. Then its achieved step alone is reversed while it keeps proposing west. Only the
    /// Horizon pipeline records proposals (`SimWorld::proposed_step`), so the test plays it.
    #[test]
    fn reversals_are_split_into_proposal_and_contact_caused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_map::{CliffLevel, GameMap, MapCell};
        use sim_types::MoverType;
        let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::horizon_world(map, 7);
        let kind = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && !a.is_immobile_by_default()
            })
            .map(|a| a.unit_type_id)
            .ok_or("a mobile ground unit")?;
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let id = world.spawn_unit(kind, PlayerId(0), at(8.0, 16.0))?;
        let order = UnitOrder::Move {
            target: at(16.0, 16.0),
        };
        world.try_issue_movement(PlayerId(0), &[id], &order, false)?;
        let mut meter = BlockingMeter::new();
        let walk = |world: &mut SimWorld, meter: &mut BlockingMeter| {
            world.current_tick += 1;
            world.step_movement_and_steering();
            meter.observe(world);
        };
        walk(&mut world, &mut meter);
        let east = world.proposed_step(id).ok_or("a proposal")?;
        assert!(east.x > SimScalar::ZERO, "{east:?}");
        let unit = world.entities.get_mut(&id).ok_or("spawned")?;
        unit.position = at(24.0, 16.0);
        unit.current_funnel_waypoints.clear();
        walk(&mut world, &mut meter);
        let west = world.proposed_step(id).ok_or("a proposal")?;
        assert!(west.x < SimScalar::ZERO, "{west:?}");
        let metrics = meter.of_owner(PlayerId(0));
        assert_eq!(
            (metrics.proposal_reversals, metrics.contact_reversals),
            (1, 0)
        );
        // Still proposing west, the unit is turned east by what happened after the proposal.
        walk(&mut world, &mut meter);
        let unit = world.entities.get_mut(&id).ok_or("spawned")?;
        unit.velocity = at(0.1, 0.0);
        meter.observe(&world);
        let metrics = meter.of_owner(PlayerId(0));
        assert_eq!(
            (metrics.proposal_reversals, metrics.contact_reversals),
            (1, 1)
        );
        assert_eq!(metrics.reversals, 2);
        let events = meter.reversal_events();
        assert_eq!(
            events.iter().map(|e| e.proposal).collect::<Vec<_>>(),
            [true, false]
        );
        Ok(())
    }

    /// A proposal reversal is classed by what happened around it ([`super::super::reversal_class`]):
    /// with a moving friend that crosses the unit's line ahead between the two tick starts it is
    /// R-E with a crossing friend; with the same friend staying on one side it is R-E's
    /// remainder. The unit walks a `Move` east and is set down beyond its goal at the end of its
    /// first tick, so its proposals reverse under one order; the friend is placed by hand before
    /// the meter looks, so the tick-start snapshots are known. It plays the Horizon pipeline, as
    /// [`reversals_are_split_into_proposal_and_contact_caused`] does.
    #[test]
    fn proposal_reversals_are_classed_by_a_crossing_friend(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use sim_map::{CliffLevel, GameMap, MapCell};
        use sim_types::MoverType;
        let at = |x: f64, y: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
        let class_with =
            |friend_now: (f64, f64)| -> Result<ReversalClass, Box<dyn std::error::Error>> {
                let map = GameMap::new(40, 32, MapCell::default_ground(CliffLevel(0)))?;
                let mut world = crate::horizon_world(map, 7);
                let kind = world
                    .catalog
                    .archetypes()
                    .find(|a| {
                        a.default_locomotion.mover_type == MoverType::Ground
                            && a.default_locomotion.max_speed > SimScalar::ZERO
                            && !a.is_immobile_by_default()
                    })
                    .map(|a| a.unit_type_id)
                    .ok_or("a mobile ground unit")?;
                let id = world.spawn_unit(kind, PlayerId(0), at(8.0, 16.0))?;
                // Ahead of the unit, right of its eastward line, walking north.
                let friend = world.spawn_unit(kind, PlayerId(0), at(10.0, 15.9))?;
                world.entities.get_mut(&friend).ok_or("friend")?.velocity = at(0.0, 0.1);
                let order = UnitOrder::Move {
                    target: at(16.0, 16.0),
                };
                world.try_issue_movement(PlayerId(0), &[id], &order, false)?;
                let mut meter = BlockingMeter::new();
                meter.observe(&world);
                world.current_tick += 1;
                world.step_movement_and_steering();
                let body = world.entities.get_mut(&friend).ok_or("friend")?;
                body.position = at(friend_now.0, friend_now.1);
                body.velocity = at(0.0, 0.1);
                let unit = world.entities.get_mut(&id).ok_or("spawned")?;
                unit.position = at(24.0, 16.0);
                unit.current_funnel_waypoints.clear();
                meter.observe(&world);
                world.current_tick += 1;
                world.step_movement_and_steering();
                meter.observe(&world);
                let events = meter.reversal_events();
                let event = events.first().ok_or("one reversal")?;
                assert!(event.proposal, "{events:?}");
                assert_eq!(meter.class_total().total(), 1);
                Ok(event.class)
            };
        // Ahead of the unit's new place, on the old line's left: it crossed.
        assert_eq!(class_with((25.0, 16.1))?, ReversalClass::CrossingBody);
        // Still on the right: no crossing.
        assert_eq!(class_with((25.0, 15.9))?, ReversalClass::OtherProposal);
        Ok(())
    }

    #[test]
    fn metrics_add_counter_by_counter_and_saturate() {
        let a = BlockingMetrics {
            blocked_attacker_ticks: 1,
            reversals: 2,
            proposal_reversals: 1,
            contact_reversals: 1,
            stall_giveups: 3,
        };
        let b = BlockingMetrics {
            blocked_attacker_ticks: u32::MAX,
            reversals: 5,
            proposal_reversals: 0,
            contact_reversals: 5,
            stall_giveups: 0,
        };
        assert_eq!(
            a.plus(b),
            BlockingMetrics {
                blocked_attacker_ticks: u32::MAX,
                reversals: 7,
                proposal_reversals: 1,
                contact_reversals: 6,
                stall_giveups: 3,
            }
        );
    }
}
