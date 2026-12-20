//! The per-unit state of the clean-room pipeline, `Entity::cleanroom` (plan
//! `2026-12-20-cleanroom-movement` §2.2 "Per-unit state", WP-C2).
//!
//! # Responsibility
//! Owns [`CleanroomMemory`], the state a unit carries from one tick to the next under
//! `MovementPipeline::Cleanroom`: the intent layer's mode (CR-§3.2), the steering layer's
//! commitment (side, episode origin, wall-forced flips and boxed time, CR-§3.3), the trap
//! back-off, the latched unreachable wait, the retarget clock, the assigned melee place, and the
//! two follow inputs the next tick's snapshot reads (intent direction and want-speed, CR-§3.3's
//! "Follow" row). Every field is hashed by the world checksum (schema 98), so two peers that
//! disagree on any of it diverge at the next checkpoint.
//!
//! # How it fits
//! Every entity is created with [`CleanroomMemory::default`] (mode idle, nothing committed,
//! nothing assigned); the other pipelines never read or write it, so it stays default under
//! them and adds only constant bytes to their checksums. The layers that write it arrive in
//! WP-C5 (steer) and WP-C7 (intent); this module defines the data and its encoding only.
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

/// What a commitment was made against (CR-§3.3: Bug-style for hard bodies, a short timer for
/// soft ones).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitKind {
    /// Hard bodies: kept until the unit is nearer its goal than where the block began.
    Hard,
    /// Soft bodies only: kept for a short timer.
    Soft,
}

/// A steering commitment: one detour episode (CR-§3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Commitment {
    /// The side kept.
    pub side: CommitSide,
    /// Hard (Bug rule) or soft (timer).
    pub kind: CommitKind,
    /// Where the block began, world units: the Bug rule releases the side once the unit is
    /// nearer its goal than this point was, and a return here traps it.
    pub origin: SimVec2,
    /// Side changes the walls forced during this episode; two trap the unit.
    pub wall_flips: u8,
    /// Ticks the unit has stood boxed in by hard bodies during this episode; 1.4 s traps it.
    pub boxed_ticks: u16,
    /// Soft commitments: ticks left on the timer; 0 for hard ones.
    pub soft_ticks_left: u16,
}

/// The trap back-off (CR-§3.3): a trapped unit waits, and the wait doubles each time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrapBackoff {
    /// How many times the unit was trapped in a row; the next wait is the base wait doubled
    /// this many times plus a per-id offset.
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
    /// The place's index on the target's ring, `0..K` (`places::place_count`).
    pub index: u16,
    /// The row: 0 an attack place, 1 and up a standing place behind the attackers.
    pub row: u8,
}

/// The clean-room state a unit carries between ticks; hashed (schema 98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanroomMemory {
    /// The intent layer's mode.
    pub mode: CleanroomMode,
    /// The direction the unit wanted to move last tick, a unit vector or zero: the follow input
    /// the next tick's snapshot gives its neighbours.
    pub intent_direction: SimVec2,
    /// The speed it wanted last tick, world units per tick: the second follow input.
    pub want_speed: SimScalar,
    /// The steering commitment of the current detour episode, if any.
    pub commitment: Option<Commitment>,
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
        assert!(memory.commitment.is_none());
        assert_eq!(memory.trap, TrapBackoff::default());
        assert!(!memory.latched_wait);
        assert_eq!(memory.retarget_ticks, 0);
        assert!(memory.place.is_none());
    }
}
