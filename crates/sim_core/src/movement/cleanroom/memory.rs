//! The per-unit state of the clean-room pipeline, `Entity::cleanroom` (plan
//! `2026-12-20-cleanroom-movement` §2.2 "Per-unit state", WP-C2).
//!
//! # Responsibility
//! Owns [`CleanroomMemory`], the state a unit carries from one tick to the next: the intent layer's mode (CR-§3.2), the steering layer's
//! commitment (side, episode origin, wall-forced flips and boxed time, CR-§3.3), the trap
//! back-off, the latched unreachable wait, the retarget clock, the assigned melee place, the
//! stall counter, the travel goal and group, the two follow inputs the next tick's snapshot reads
//! (intent direction and want-speed, CR-§3.3's "Follow" row), where and since when the unit
//! stands ([`Standing`], owner answer Q0265), and how far its `Move` has come ([`Progress`]). Every field is hashed by the world checksum (schema
//! 100), so two peers that disagree on any of it diverge at the next checkpoint.
//!
//! # How it fits
//! Every entity is created with [`CleanroomMemory::default`] (mode idle, nothing committed,
//! nothing assigned); the steering, intent and contact layers and the tick entry write it. This
//! module defines the data and its encoding only.
//! It is **pure**: no `SimWorld`, `Entity` or catalog (plan §2.3).
//!
//! # Units
//! Positions are world units ([`SimVec2`]); `intent_direction` is a unit vector or zero;
//! `want_speed` is world units per tick; every countdown is in ticks (25 per second).
//!
//! # Invariants
//! - No floats; every field is a fixed-point or integer value.
//! - `CleanroomMemory::default()` is the state of a unit the pipeline has not run on.

use sim_types::{EntityId, SimScalar, SimVec2};

/// The intent layer's mode (CR-§3.2: idle, move, attack (anchored), wait).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CleanroomMode {
    /// No goal: the unit stands and is a soft, pushable body to its friends.
    #[default]
    Idle,
    /// Walking toward a goal point.
    Move,
    /// Anchored: in range of a live target and attacking it; a hard body to its friends.
    Attack,
    /// Waiting: latched at an unreachable goal, trapped in a back-off, or standing in a
    /// standing row. A soft body; visible to the client as idle-waiting (plan D-10).
    Wait,
}

/// The side a steering commitment keeps (CR-§3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitSide {
    /// Pass the blocking bodies on the unit's left (counter-clockwise from the desired
    /// direction).
    Left,
    /// Pass them on its right (clockwise).
    Right,
}

/// One detour episode around hard bodies (CR-§3.3, the Bug rule; prototype `ep`): the side is
/// kept until the unit is nearer its goal than where the block began; a return to that point,
/// two side changes, or 1.4 s boxed in traps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Episode {
    /// Where the block began, world units.
    pub origin: SimVec2,
    /// The remaining route distance when the block began, world units.
    pub block_remaining: SimScalar,
    /// Whether the unit has been more than 2.5 world units from `origin` since.
    pub far: bool,
    /// Side changes during this episode; two trap the unit.
    pub flips: u8,
    /// Ticks the unit has stood boxed in by hard bodies during this episode; more than 35
    /// trap it.
    pub boxed_ticks: u16,
    /// The route ordinal of the order the episode belongs to (`Entity::active_route_ordinal`);
    /// another order ends the episode.
    pub ordinal: u32,
    /// The attack target the episode belongs to, if any; another target ends it.
    pub target: Option<EntityId>,
}

/// The goal of a `Move` or `AttackMove` order as the group's spot assignment gave it (CR-§3.2,
/// "group destination spots"; prototype `order()` and `spots()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TravelGoal {
    /// The route ordinal of the order this goal belongs to.
    pub ordinal: u32,
    /// The unit's own stopping point, world units (the commanded point, a formation offset of
    /// it, or a hex-lattice spot around it).
    pub spot: SimVec2,
    /// The group's arrival radius, world units: a unit stalled within it of its goal counts as
    /// arrived.
    pub arrival: SimScalar,
    /// Whether the spot is final: the group has come near its goal and every unit whose spot a
    /// friend held has been given a free place (`super::orders`).
    pub settled: bool,
}

/// The trap back-off (CR-§3.3): a trapped unit waits, and the wait doubles each time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrapBackoff {
    /// How many times the unit was trapped in a row, the running wait's included: a wait is the
    /// base wait doubled this many times (so the first is twice the base) plus a per-id offset.
    pub level: u8,
    /// Ticks left in the current wait; 0 when not waiting.
    pub ticks_left: u16,
}

/// The melee place the engagement field assigned to the unit (CR-§3.2, "Melee: one shared
/// field").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssignedPlace {
    /// The target the place belongs to.
    pub target: EntityId,
    /// The place's index in the engagement field that assigned it (attack places first, then
    /// the standing rows; plan Amendment 15, A15-3).
    pub index: u16,
    /// The row: 0 an attack place, 1 and up a standing place behind the attackers.
    pub row: u8,
}

/// A yield in progress (plan Amendment 23, B-425): the unit waits for one friend that stands
/// off with it, and only for that friend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YieldWait {
    /// The friend with precedence the unit yields to.
    pub friend: EntityId,
    /// Ticks waited in this yield so far, the current one included (1 on the tick it begins);
    /// bounded by `steer::YIELD_MAX_TICKS`.
    pub waited: u16,
}

/// Where a unit stands and since when (owner answer Q0265): of two overlapping enemies that both
/// stand, the one that arrived last backs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// Where the unit was after the contact phase of its last tick as a body, world units.
    pub at: SimVec2,
    /// The world tick on which it came to `at`, or on which it last wanted to move.
    pub since: u32,
}

/// How long an idle unit has been giving way to moving friends (`super::give_way`): it steps
/// aside for a bounded time and way, then refuses for a while, so nothing walks it across the map,
/// and in the end walks back to where it stood.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GiveWay {
    /// Ticks it gave way, less one for each tick since in which it did not.
    pub given: u16,
    /// Ticks left in which it refuses to give way; 0 when it gives way.
    pub refusing: u16,
    /// Where it stood before it first gave way, world units: it walks back there once the way is
    /// clear. `None` while it has nowhere to go back to.
    pub post: Option<SimVec2>,
    /// Ticks since it last gave way, while it has a post.
    pub quiet: u16,
    /// Ticks in which others held it up on its way back or it squeezed past them.
    pub stuck: u16,
}

/// How far a unit has come on its `Move`, and for how long it has come no further
/// (`super::patience`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The way left when the unit last made progress, world units along its route.
    pub mark: SimScalar,
    /// The way left on the last tick that counted, world units along its route.
    pub last: SimScalar,
    /// Ticks counted since the unit last made progress.
    pub ticks: u16,
}

/// The clean-room state a unit carries between ticks; hashed (since schema 98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanroomMemory {
    /// The intent layer's mode.
    pub mode: CleanroomMode,
    /// The direction the unit wanted to move last tick, a unit vector or zero: the follow input
    /// the next tick's snapshot gives its neighbours.
    pub intent_direction: SimVec2,
    /// The speed it wanted last tick, world units per tick: the second follow input.
    pub want_speed: SimScalar,
    /// The side a steering detour keeps, if any (CR-§3.3).
    pub side: Option<CommitSide>,
    /// Ticks the side stays committed after the block clears.
    pub side_ticks_left: u16,
    /// The detour episode around hard bodies, if any (the Bug rule).
    pub episode: Option<Episode>,
    /// The trap back-off.
    pub trap: TrapBackoff,
    /// Whether the unit is latched in an unreachable wait (CR-§3.2): it arrived at the nearest
    /// reachable point out of range and waits there without jitter.
    pub latched_wait: bool,
    /// Ticks until the next retarget check (CR-§3.2, "Retargeting until the first shot"); 0
    /// checks this tick.
    pub retarget_ticks: u16,
    /// The melee place assigned by the engagement field, if any.
    pub place: Option<AssignedPlace>,
    /// The stall counter (prototype `blocked`): up by one on a tick a moving unit made less than
    /// a quarter of its wanted speed, down by two otherwise, never below zero.
    pub blocked: u16,
    /// The goal of the current `Move` or `AttackMove` order, once assigned.
    pub travel: Option<TravelGoal>,
    /// The route group of the current or last travel order (`RouteGroupId`), 0 for none.
    pub group: u32,
    /// Whether the unit arrived at the goal of its last travel order, or gave that order up where it
    /// stands, and has had no order since.
    pub arrived: bool,
    /// The yield the unit waited in last tick, if its wait was one (plan Amendment 23): `None`
    /// on every tick it did not yield, including a wait for its own reason.
    pub yielding: Option<YieldWait>,
    /// Where the unit stands and since when; `None` before its first tick as a body and while it
    /// passes through units (a ghost meets nobody, so it arrives when it becomes a body again).
    pub standing: Option<Standing>,
    /// How long the unit has been giving way to moving friends; the default for a unit that is
    /// not idle.
    pub give_way: GiveWay,
    /// How far the unit has come on its `Move`; `None` before the first tick that counts and under
    /// any other order.
    pub progress: Option<Progress>,
}

impl CleanroomMemory {
    /// What a new order ends: the trap back-off, the stall count and the progress, which measure
    /// how the last order's way went, and the place it gave way from, which the player no longer
    /// means. (A detour episode carries its order's ordinal and target itself.)
    pub fn begin_order(&mut self) {
        self.trap = TrapBackoff::default();
        self.blocked = 0;
        self.progress = None;
        self.give_way = GiveWay::default();
    }

    /// The world tick on which the unit arrived where it is: `tick` itself while it wants to move
    /// or when it is not where it last stood (it was created, unloaded, carried or pushed there),
    /// else the tick it has stood there since. `position` is in world units.
    #[must_use]
    pub fn arrival(&self, position: SimVec2, moving: bool, tick: u32) -> u32 {
        match self.standing {
            Some(standing) if !moving && standing.at == position => standing.since,
            _ => tick,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_memory_is_idle_and_holds_nothing() {
        let memory = CleanroomMemory::default();
        assert_eq!(memory.mode, CleanroomMode::Idle);
        assert_eq!(memory.intent_direction, SimVec2::ZERO);
        assert_eq!(memory.want_speed, SimScalar::ZERO);
        assert!(memory.side.is_none());
        assert_eq!(memory.side_ticks_left, 0);
        assert!(memory.episode.is_none());
        assert_eq!(memory.blocked, 0);
        assert!(memory.travel.is_none());
        assert_eq!(memory.group, 0);
        assert!(!memory.arrived);
        assert_eq!(memory.trap, TrapBackoff::default());
        assert!(!memory.latched_wait);
        assert_eq!(memory.retarget_ticks, 0);
        assert!(memory.place.is_none());
        assert!(memory.yielding.is_none());
        assert!(memory.standing.is_none());
        assert_eq!(memory.give_way, GiveWay::default());
        assert!(memory.progress.is_none());
    }

    #[test]
    fn a_unit_arrives_when_it_moves_or_is_moved_and_keeps_its_tick_while_it_stands() {
        let at = SimVec2::from_i32(3, 4);
        let mut memory = CleanroomMemory::default();
        assert_eq!(memory.arrival(at, false, 7), 7, "a new body arrives now");
        memory.standing = Some(Standing { at, since: 7 });
        assert_eq!(memory.arrival(at, false, 90), 7, "it has stood since");
        assert_eq!(memory.arrival(at, true, 90), 90, "it wants to move");
        let elsewhere = SimVec2::from_i32(3, 5);
        assert_eq!(memory.arrival(elsewhere, false, 90), 90, "it was carried");
    }
}
